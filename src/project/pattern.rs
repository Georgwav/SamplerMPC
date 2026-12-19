//! Lays a sequence out in frames for the engine.

use super::model::{Event, PPQ, Pad, Project, Sequence, TrackKind};
use crate::audio::engine::{CLICK, CLICK_ACCENT, Hit, Pattern};

const SIXTEENTH: u32 = PPQ / 4;

/// Ticks moved to the nearest line of the grid.
pub fn quantize(tick: u32, grid: u32, length: u32) -> u32 {
    if grid == 0 {
        return tick % length;
    }
    (tick + grid / 2) / grid * grid % length
}

/// Where a tick really sounds: every second sixteenth comes later the more swing there is.
fn swung(tick: u32, swing: f64) -> f64 {
    let pair = f64::from(tick % (SIXTEENTH * 2)) / f64::from(SIXTEENTH * 2);
    let moved = if pair < 0.5 {
        pair * 2.0 * swing
    } else {
        swing + (pair - 0.5) * 2.0 * (1.0 - swing)
    };
    f64::from(tick - tick % (SIXTEENTH * 2)) + moved * f64::from(SIXTEENTH * 2)
}

/// Where a tick heard with swing sits on the straight grid: the opposite of `swung`.
pub fn unswung(tick: f64, swing: f64) -> f64 {
    let pair = f64::from(SIXTEENTH * 2);
    let start = (tick / pair).floor() * pair;
    let moved = (tick - start) / pair;
    let straight = if moved < swing {
        moved / (2.0 * swing)
    } else {
        0.5 + (moved - swing) / (2.0 * (1.0 - swing))
    };
    start + straight * pair
}

pub fn frames_per_tick(sequence: &Sequence, rate: u32) -> f64 {
    60.0 / sequence.tempo / f64::from(PPQ) * f64::from(rate)
}

/// `after` names events just played, and the clock before which they stay silent.
pub fn sequence(
    project: &Project,
    sequence: &Sequence,
    rate: u32,
    click: bool,
    after: &[(Event, u64)],
) -> Pattern {
    let per_tick = frames_per_tick(sequence, rate);
    let ticks = sequence.ticks();
    let mut hits = Vec::new();
    for track in sequence.tracks.iter().filter(|track| !track.mute) {
        let TrackKind::Drum(program) = track.kind;
        let pads: &[Pad] = project
            .programs
            .get(&program)
            .map_or(&[], |program| &program.pads);
        for event in &track.events {
            if event.tick >= ticks || pads.get(usize::from(event.pad)).is_none_or(|pad| pad.mute) {
                continue;
            }
            let fresh = after
                .iter()
                .find(|(new, _)| new.tick == event.tick && new.pad == event.pad);
            let ratchet = u32::from(event.ratchet.max(1));
            for part in 0..ratchet {
                let tick = event.tick + SIXTEENTH * part / ratchet;
                hits.push(Hit {
                    frame: (swung(tick, sequence.swing) * per_tick).round() as u64,
                    pad: event.pad,
                    velocity: event.velocity,
                    tune: event.tune,
                    length: (f64::from(event.length / ratchet) * per_tick) as u64,
                    after: fresh.map_or(0, |(_, clock)| *clock),
                    chance: event.chance,
                    gain: track.level.clamp(0.0, 1.0),
                    pan: track.pan.clamp(-1.0, 1.0),
                    shape: event.shape,
                });
            }
        }
    }
    if click {
        let beat = PPQ * 4 / u32::from(sequence.meter.1);
        for (index, tick) in (0..ticks).step_by(beat as usize).enumerate() {
            let first = index % usize::from(sequence.meter.0) == 0;
            hits.push(Hit {
                frame: (f64::from(tick) * per_tick).round() as u64,
                pad: if first { CLICK_ACCENT } else { CLICK },
                velocity: 127,
                tune: 0,
                length: 1,
                after: 0,
                chance: 100,
                gain: 1.0,
                pan: 0.0,
                shape: Default::default(),
            });
        }
    }
    hits.sort_by_key(|hit| hit.frame);
    Pattern {
        hits,
        length: ((f64::from(ticks) * per_tick).round() as u64).max(1),
        beat: per_tick * f64::from(PPQ),
    }
}

/// The whole song as one long pattern.
pub fn song(project: &Project, rate: u32) -> Option<Pattern> {
    let mut song = Pattern {
        hits: Vec::new(),
        length: 0,
        // A song's parts may each have their own tempo.
        beat: 0.0,
    };
    for step in &project.song {
        let Some(found) = project.sequences.iter().find(|one| one.id == step.sequence) else {
            continue;
        };
        let part = sequence(project, found, rate, false, &[]);
        for _ in 0..step.repeats {
            let from = song.length;
            song.hits.extend(part.hits.iter().map(|hit| Hit {
                frame: hit.frame + from,
                ..*hit
            }));
            song.length += part.length;
        }
    }
    (song.length > 0).then_some(song)
}

/// Where a song is at a frame: which sequence, by its place in the project, and which tick of it.
pub fn song_place(project: &Project, rate: u32, frame: u64) -> Option<(usize, u32)> {
    song_spot(project, rate, frame).map(|(_, index, tick)| (index, tick))
}

/// Which of the song's parts plays at this frame, by its place in the song.
pub fn song_part(project: &Project, rate: u32, frame: u64) -> Option<usize> {
    song_spot(project, rate, frame).map(|(part, _, _)| part)
}

/// The song's part, its sequence's place and the tick in it, at this frame.
fn song_spot(project: &Project, rate: u32, frame: u64) -> Option<(usize, usize, u32)> {
    let parts: Vec<(usize, usize, u64, f64)> = project
        .song
        .iter()
        .enumerate()
        .filter_map(|(part, step)| {
            let index = project
                .sequences
                .iter()
                .position(|one| one.id == step.sequence)?;
            let found = &project.sequences[index];
            let per_tick = frames_per_tick(found, rate);
            let length = ((f64::from(found.ticks()) * per_tick).round() as u64).max(1);
            Some((0..step.repeats).map(move |_| (part, index, length, per_tick)))
        })
        .flatten()
        .collect();
    let whole: u64 = parts.iter().map(|(_, _, length, _)| length).sum();
    if whole == 0 {
        return None;
    }
    let mut left = frame % whole;
    for (part, index, length, per_tick) in parts {
        if left < length {
            return Some((part, index, (left as f64 / per_tick + 1e-6) as u32));
        }
        left -= length;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::SongStep;

    fn event(tick: u32) -> Event {
        Event {
            tick,
            pad: 0,
            velocity: 100,
            tune: 0,
            length: 10,
            chance: 100,
            ratchet: 1,
            shape: Default::default(),
        }
    }

    #[test]
    fn hits_fall_on_the_beat_and_swing_moves_only_the_off_beats() {
        let mut project = Project::new("Test");
        project.sequences[0].tracks[0].events = vec![event(0), event(240), event(480), event(960)];
        let frames = |project: &Project| -> Vec<u64> {
            let pattern = sequence(project, &project.sequences[0], 48_000, false, &[]);
            assert_eq!(pattern.length, 96_000);
            pattern.hits.iter().map(|hit| hit.frame).collect()
        };
        assert_eq!(frames(&project), [0, 6000, 12_000, 24_000]);
        project.sequences[0].swing = 0.66;
        assert_eq!(frames(&project), [0, 7920, 12_000, 24_000]);
    }

    #[test]
    fn a_hit_played_with_swing_is_kept_where_it_sits_on_the_grid() {
        for swing in [0.5, 0.58, 0.66, 0.75] {
            for tick in [0, 100, 240, 300, 479, 480, 725] {
                let back = unswung(swung(tick, swing), swing);
                assert!((back - f64::from(tick)).abs() < 1e-6, "{tick} at {swing}");
            }
        }
    }

    #[test]
    fn late_hits_go_round_to_the_start() {
        assert_eq!(quantize(7600, 240, 7680), 0);
        assert_eq!(quantize(130, 240, 7680), 240);
        assert_eq!(quantize(131, 0, 7680), 131);
    }

    #[test]
    fn a_song_is_its_sequences_in_a_row() {
        let mut project = Project::new("Test");
        project.sequences[0].tracks[0].events = vec![event(0)];
        assert!(song(&project, 48_000).is_none());
        project.song = vec![SongStep {
            sequence: project.sequences[0].id,
            repeats: 3,
        }];
        let song = song(&project, 48_000).unwrap();
        assert_eq!(song.length, 288_000);
        assert_eq!(song.hits[2].frame, 192_000);
    }

    #[test]
    fn a_song_frame_names_its_sequence_and_tick() {
        let mut project = Project::new("song");
        let mut second = project.sequences[0].clone();
        second.id = crate::project::model::SequenceId(9);
        second.tempo = 60.0;
        project.sequences.push(second);
        project.song = vec![
            SongStep {
                sequence: project.sequences[0].id,
                repeats: 2,
            },
            SongStep {
                sequence: crate::project::model::SequenceId(9),
                repeats: 1,
            },
        ];
        // A bar at 120 is 2 s; at 60 it is 4 s.
        let rate = 1000;
        assert_eq!(song_place(&project, rate, 1000), Some((0, 960 * 2)));
        assert_eq!(song_place(&project, rate, 5000), Some((1, 960)));
        assert_eq!(song_place(&project, rate, 8000), Some((0, 0)));
    }
}
