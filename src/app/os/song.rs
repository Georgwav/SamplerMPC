//! The Song tab: what it shows of the song, and what its clicks do.

use super::*;
use crate::project::model::{Project, Sequence, SongStep, TrackKind};
use crate::project::pattern;
use crate::screen::os::{Miniature, SongPart, SongView};

/// The most pad rows a sequence's miniature shows: the busiest ones.
const MINI_ROWS: usize = 8;
/// The most hits in one of its rows; closer ones would be drawn as one anyway.
const MINI_HITS: usize = 64;

impl App {
    /// The song as the Song tab shows it.
    pub(super) fn os_song(&self) -> SongView {
        let seconds_of = |index: usize| self.project.sequences[index].seconds();
        let place = |id| self.project.sequences.iter().position(|one| one.id == id);
        let parts: Vec<SongPart> = self
            .project
            .song
            .iter()
            .filter_map(|step| {
                let index = place(step.sequence)?;
                Some(SongPart {
                    name: self.project.sequences[index].name.clone(),
                    sequence: index,
                    color: (index % 4) as u8,
                    repeats: step.repeats,
                    seconds: seconds_of(index),
                })
            })
            .collect();
        let whole: f64 = parts
            .iter()
            .map(|part| part.seconds * f64::from(part.repeats))
            .sum();
        let bars: u32 = self
            .project
            .song
            .iter()
            .filter_map(|step| {
                let one = &self.project.sequences[place(step.sequence)?];
                match one.length {
                    Length::Bars(bars) => Some(bars * step.repeats),
                    Length::Free(_) => None,
                }
            })
            .sum();
        let length = if parts.is_empty() {
            String::new()
        } else {
            let time = whole.round() as u32;
            format!(
                "{}, {}, {}:{:02}",
                plural(parts.len(), "part"),
                plural(bars as usize, "bar"),
                time / 60,
                time % 60
            )
        };
        let sequences = self
            .project
            .sequences
            .iter()
            .enumerate()
            .map(|(index, one)| {
                let length = match one.length {
                    Length::Bars(1) => "1 bar".to_owned(),
                    Length::Bars(bars) => format!("{bars} bars"),
                    Length::Free(seconds) => format!("{seconds:.1} s"),
                };
                (one.name.clone(), (index % 4) as u8, length)
            })
            .collect();
        let patterns = self
            .project
            .sequences
            .iter()
            .map(|one| miniature(&self.project, one))
            .collect();
        let at = (!parts.is_empty()).then(|| self.song_at.min(parts.len() - 1));
        SongView {
            now: (self.song && self.playing())
                .then(|| self.song_now())
                .flatten(),
            parts,
            at,
            sequences,
            patterns,
            shown: self.sequence().name.clone(),
            length,
            playing: self.song && self.playing(),
        }
    }

    /// Which part of the song is playing, and how far through it.
    pub(in crate::app) fn song_now(&self) -> Option<(usize, f32)> {
        let lengths: Vec<u64> = self
            .project
            .song
            .iter()
            .filter_map(|step| {
                let one = self
                    .project
                    .sequences
                    .iter()
                    .find(|one| one.id == step.sequence)?;
                let per_tick = pattern::frames_per_tick(one, self.rate);
                let pass = ((f64::from(one.ticks()) * per_tick).round() as u64).max(1);
                Some(pass * u64::from(step.repeats))
            })
            .collect();
        let whole: u64 = lengths.iter().sum();
        if whole == 0 {
            return None;
        }
        let mut left = self.position() % whole;
        for (index, length) in lengths.into_iter().enumerate() {
            if left < length {
                return Some((index, left as f32 / length as f32));
            }
            left -= length;
        }
        None
    }

    /// A press on the Song tab. True if it was one of its own.
    pub(super) fn song_press(&mut self, hit: Hit) -> bool {
        let count = self.project.song.len();
        let at = self.song_at.min(count.saturating_sub(1));
        match hit.spot {
            Spot::SongPart(index) => {
                self.song_at = index;
                // Its sequence is the one the other tabs show.
                let id = self.project.song.get(index).map(|step| step.sequence);
                if let Some(place) =
                    id.and_then(|id| self.project.sequences.iter().position(|one| one.id == id))
                    && !self.song
                {
                    self.show_sequence(place);
                    self.send_pattern();
                }
            }
            Spot::SongMove(by) if count > 0 => {
                let to = (at as i32 + by).clamp(0, count as i32 - 1) as usize;
                self.song_move(at, to);
            }
            Spot::SongRepeats(by) if count > 0 => {
                let repeats = self.project.song[at].repeats as i32 + by;
                self.song_repeats(at, repeats, "song repeats");
            }
            Spot::SongRemove if count > 0 => self.song_remove(at),
            Spot::SongAdd(index) => {
                if self.song_add(index).is_some() {
                    self.say(format!("Song: {}", self.song_numbers()));
                }
            }
            _ => return false,
        }
        true
    }

    // ---------- the song's parts, the same from the Song tab and the SONG page ----------

    /// Moves the part at `at` to `to`, the others making room.
    pub(in crate::app) fn song_move(&mut self, at: usize, to: usize) {
        let count = self.project.song.len();
        if at >= count || to >= count || at == to {
            return;
        }
        self.edit("song", |project, _| {
            let step = project.song.remove(at);
            project.song.insert(to, step);
        });
        self.song_at = to;
        self.send_pattern();
    }

    /// How many times the part at `at` plays, 1 to 64.
    pub(in crate::app) fn song_repeats(&mut self, at: usize, repeats: i32, what: &'static str) {
        if at >= self.project.song.len() {
            return;
        }
        let repeats = repeats.clamp(1, 64) as u32;
        self.edit(what, |project, _| project.song[at].repeats = repeats);
        self.song_at = at;
        self.send_pattern();
    }

    /// Takes the part at `at` out of the song; its sequence stays.
    pub(in crate::app) fn song_remove(&mut self, at: usize) {
        if at >= self.project.song.len() {
            return;
        }
        self.edit("song", |project, _| {
            project.song.remove(at);
        });
        self.song_at = at.saturating_sub(1);
        if self.project.song.is_empty() && self.song {
            self.stop();
        }
        self.send_pattern();
    }

    /// Adds sequence `index` to the song, once, after the part last chosen. Where it went.
    pub(in crate::app) fn song_add(&mut self, index: usize) -> Option<usize> {
        let id = self.project.sequences.get(index)?.id;
        let count = self.project.song.len();
        let place = if count == 0 {
            0
        } else {
            self.song_at.min(count - 1) + 1
        };
        self.edit("song", |project, _| {
            project.song.insert(
                place,
                SongStep {
                    sequence: id,
                    repeats: 1,
                },
            );
        });
        self.song_at = place;
        self.send_pattern();
        Some(place)
    }

    /// Which sequence the part at `at` plays.
    pub(in crate::app) fn song_part_sequence(&mut self, at: usize, index: usize) {
        let Some(id) = self.project.sequences.get(index).map(|one| one.id) else {
            return;
        };
        if at >= self.project.song.len() {
            return;
        }
        self.edit("part sequence", |project, _| project.song[at].sequence = id);
        self.song_at = at;
        self.send_pattern();
    }
}

/// The hits of `sequence` in miniature: a row for each pad that plays, in the order the
/// Grid tab lists them, with where each hit falls along one pass. Only the busiest pads get
/// a row, and hits too close to tell apart at that size count as one.
fn miniature(project: &Project, sequence: &Sequence) -> Miniature {
    let ticks = sequence.ticks().max(1);
    let mut rows: Vec<((usize, u8), Vec<f32>)> = Vec::new();
    for (track, one) in sequence.tracks.iter().enumerate() {
        for event in &one.events {
            let key = (track, event.pad);
            let at = (event.tick % ticks) as f32 / ticks as f32;
            match rows.iter_mut().find(|(row, _)| *row == key) {
                Some((_, hits)) => hits.push(at),
                None => rows.push((key, vec![at])),
            }
        }
    }
    for (_, hits) in &mut rows {
        hits.sort_by(f32::total_cmp);
        let mut last = f32::MIN;
        hits.retain(|at| {
            let apart = *at - last >= 1.0 / MINI_HITS as f32;
            if apart {
                last = *at;
            }
            apart
        });
        hits.truncate(MINI_HITS);
    }
    // The busiest pads, then back in the order of the pads.
    rows.sort_by_key(|(key, hits)| (std::cmp::Reverse(hits.len()), *key));
    rows.truncate(MINI_ROWS);
    rows.sort_by_key(|(key, _)| *key);
    let color = |(track, pad): (usize, u8)| {
        let TrackKind::Drum(program) = sequence.tracks[track].kind;
        project
            .programs
            .get(&program)
            .and_then(|program| program.pads.get(usize::from(pad)))
            .map_or(0, |pad| pad.color)
    };
    Miniature {
        steps: (ticks / STEP).max(1),
        rows: rows
            .into_iter()
            .map(|(key, hits)| (color(key), hits))
            .collect(),
    }
}

/// "1 part", "2 parts".
fn plural(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {one}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, find_on, middle};
    use super::*;
    use crate::project::model::Event;
    use crate::screen::os::Tab;

    fn press(app: &mut App, spot: Spot) {
        let key = find_on(app, Tab::Song, |found| *found == spot);
        app.os_press(key, middle(key));
    }

    /// A sequence of one bar with a hit on `pad` at each of `ticks`.
    fn hits_on(project: &mut Project, hits: &[(u8, u32)]) {
        let events = &mut project.sequences[0].tracks[0].events;
        events.extend(hits.iter().map(|(pad, tick)| Event {
            tick: *tick,
            pad: *pad,
            velocity: 100,
            tune: 0,
            length: STEP,
            chance: 100,
            ratchet: 1,
            shape: Default::default(),
        }));
    }

    #[test]
    fn a_miniature_has_a_row_for_each_pad_that_plays_with_its_hits_in_place() {
        let mut project = Project::new("Test");
        let bar = project.sequences[0].ticks();
        // Pad 3 on every beat, played in out of order; pad 1 once, half way.
        hits_on(
            &mut project,
            &[
                (2, bar / 2),
                (2, 0),
                (2, bar * 3 / 4),
                (2, bar / 4),
                (0, bar / 2),
            ],
        );
        let TrackKind::Drum(program) = project.sequences[0].tracks[0].kind;
        project.programs.get_mut(&program).unwrap().pads[2].color = 2;
        let small = miniature(&project, &project.sequences[0]);
        assert_eq!(small.steps, 16);
        assert_eq!(
            small.rows,
            [(0, vec![0.5]), (2, vec![0.0, 0.25, 0.5, 0.75])],
            "the top pad first, each row in its pad's colour"
        );
    }

    #[test]
    fn a_sequence_with_no_hits_has_an_empty_miniature() {
        let project = Project::new("Test");
        let small = miniature(&project, &project.sequences[0]);
        assert!(small.rows.is_empty());
        assert_eq!(small.steps, 16);
    }

    #[test]
    fn a_miniature_keeps_to_the_busiest_pads_and_a_few_hits_each() {
        let mut project = Project::new("Test");
        let bar = project.sequences[0].ticks();
        // Twelve pads: pad n plays n + 1 hits. Then one pad with a hit on every tick it can.
        let mut hits = Vec::new();
        for pad in 0..12u8 {
            hits.extend((0..=u32::from(pad)).map(|hit| (pad, hit * STEP)));
        }
        hits.extend((0..bar).step_by(4).map(|tick| (20u8, tick)));
        hits_on(&mut project, &hits);
        let small = miniature(&project, &project.sequences[0]);
        assert_eq!(small.rows.len(), MINI_ROWS);
        let counts: Vec<usize> = small.rows.iter().map(|(_, hits)| hits.len()).collect();
        assert_eq!(
            counts,
            [6, 7, 8, 9, 10, 11, 12, MINI_HITS],
            "the quiet pads left out"
        );
        for (_, hits) in &small.rows {
            assert!(hits.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(hits.iter().all(|at| (0.0..1.0).contains(at)));
        }
    }

    #[test]
    fn every_part_knows_which_miniature_is_its_own() {
        let mut app = app();
        app.new_sequence(false);
        crate::app::os::tests::hit_on(&mut app);
        press(&mut app, Spot::SongAdd(0));
        press(&mut app, Spot::SongAdd(1));
        let view = app.os_song();
        assert_eq!(view.patterns.len(), view.sequences.len());
        let rows = |part: usize| view.patterns[view.parts[part].sequence].rows.len();
        assert_eq!(
            (rows(0), rows(1)),
            (0, 1),
            "the empty one, then the one with a hit"
        );
    }

    fn order(app: &App) -> Vec<(usize, u32)> {
        app.project
            .song
            .iter()
            .map(|step| {
                let place = app
                    .project
                    .sequences
                    .iter()
                    .position(|one| one.id == step.sequence)
                    .unwrap();
                (place, step.repeats)
            })
            .collect()
    }

    #[test]
    fn a_song_is_built_from_parts_in_any_order() {
        let mut app = app();
        app.new_sequence(true);
        assert!(app.os_song().parts.is_empty());
        // A, B, then A again after the first part: A A B.
        press(&mut app, Spot::SongAdd(0));
        press(&mut app, Spot::SongAdd(1));
        press(&mut app, Spot::SongPart(0));
        press(&mut app, Spot::SongAdd(0));
        assert_eq!(order(&app), [(0, 1), (0, 1), (1, 1)]);
        press(&mut app, Spot::SongRepeats(1));
        press(&mut app, Spot::SongMove(1));
        assert_eq!(order(&app), [(0, 1), (1, 1), (0, 2)]);
        press(&mut app, Spot::SongRemove);
        assert_eq!(order(&app), [(0, 1), (1, 1)]);
        let view = app.os_song();
        assert_eq!(view.at, Some(1));
        assert!(
            view.length.starts_with("2 parts, 2 bars"),
            "{}",
            view.length
        );
        app.undo(true);
        assert_eq!(order(&app).len(), 3);
    }

    #[test]
    fn the_song_tab_makes_a_new_sequence_next_to_the_others() {
        let mut app = app();
        press(&mut app, Spot::NewSequence);
        assert_eq!(app.project.sequences.len(), 2);
        assert_eq!(app.selection.sequence, 1, "the new one is shown");
        assert!(
            app.sequence()
                .tracks
                .iter()
                .all(|track| track.events.is_empty())
        );
        // It is there to add at once, and one UNDO takes it away.
        press(&mut app, Spot::SongAdd(1));
        assert_eq!(order(&app), [(1, 1)]);
        app.undo(true);
        app.undo(true);
        assert_eq!(app.project.sequences.len(), 1);
    }

    #[test]
    fn the_add_keys_stay_put_so_a_second_tap_adds_again() {
        let mut app = app();
        app.new_sequence(false);
        let before = find_on(&mut app, Tab::Song, |spot| *spot == Spot::SongAdd(1));
        press(&mut app, Spot::SongAdd(1));
        let after = find_on(&mut app, Tab::Song, |spot| *spot == Spot::SongAdd(1));
        assert_eq!(before.rect, after.rect);
        app.os_press(after, middle(after));
        assert_eq!(order(&app), [(1, 1), (1, 1)]);
        assert_eq!(app.os_view().hint, "Song: 2 2");
    }

    #[test]
    fn one_part_of_one_bar_is_said_without_an_s() {
        let mut app = app();
        press(&mut app, Spot::SongAdd(0));
        let length = app.os_song().length;
        assert!(length.starts_with("1 part, 1 bar, "), "{length}");
    }

    #[test]
    fn the_song_tab_makes_a_copy_of_the_shown_sequence_to_add() {
        let mut app = app();
        crate::app::os::tests::hit_on(&mut app);
        let hit = find_on(&mut app, Tab::Song, |spot| *spot == Spot::CopySequence);
        let new = find_on(&mut app, Tab::Song, |spot| *spot == Spot::NewSequence);
        assert!(
            hit.rect[0] < new.rect[0],
            "the copy comes first, as on SONG"
        );
        app.os_press(hit, middle(hit));
        assert_eq!(app.project.sequences.len(), 2);
        assert_eq!(app.selection.sequence, 1, "the copy is shown");
        assert_eq!(app.sequence().tracks[0].events.len(), 1, "with its hits");
        assert_eq!(
            app.os_view().hint,
            "Sequence 2 is a copy of Sequence 1. Tap + Sequence 2 to add it to the song"
        );
        assert_eq!(app.os_song().shown, "Sequence 2");
        app.undo(true);
        assert_eq!(app.project.sequences.len(), 1, "one UNDO takes it away");
    }

    #[test]
    fn a_new_sequence_on_the_song_tab_says_how_to_add_it() {
        let mut app = app();
        press(&mut app, Spot::NewSequence);
        assert_eq!(
            app.os_view().hint,
            "Sequence 2 is made. Tap + Sequence 2 to add it to the song"
        );
    }

    #[test]
    fn a_part_that_can_not_move_further_can_not_be_pressed() {
        let mut app = app();
        press(&mut app, Spot::SongAdd(0));
        app.open_os();
        app.os = Some(Tab::Song);
        let (_, hits) = crate::screen::os::draw(&app.os_view(), (1270, 760), 1.0);
        let spots: Vec<_> = hits.into_iter().map(|hit| hit.spot).collect();
        assert!(!spots.contains(&Spot::SongMove(-1)) && !spots.contains(&Spot::SongMove(1)));
        assert!(!spots.contains(&Spot::SongRepeats(-1)) && spots.contains(&Spot::SongRepeats(1)));
    }

    #[test]
    fn quick_presses_on_the_song_are_each_one_undo() {
        let mut app = app();
        press(&mut app, Spot::SongAdd(0));
        press(&mut app, Spot::SongAdd(0));
        press(&mut app, Spot::SongRepeats(1));
        press(&mut app, Spot::SongRepeats(1));
        assert_eq!(order(&app), [(0, 1), (0, 3)]);
        app.undo(true);
        assert_eq!(order(&app), [(0, 1), (0, 2)]);
        assert_eq!(app.os_view().hint, "Undone: song repeats");
        app.undo(true);
        app.undo(true);
        assert_eq!(order(&app).len(), 1);
        assert_eq!(app.os_view().hint, "Undone: song order");
    }
}
