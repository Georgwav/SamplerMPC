//! The full-window screen: what it shows, and what its clicks and drags do.

use super::pages::{METERS, PARTS};
use super::{App, Key, Recording, Screen};
use crate::project::model::{Event, Length, PADS_PER_BANK, PPQ, PadMode};
use crate::screen::os::{
    Chosen, Grid, Hit, Keys, PadCell, Sample, Sequence, Spot, Tab, TrackRow, Value, View,
};

/// Keys of the piano roll the grid shows at once.
const KEYS: i8 = 16;
const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// Rows of the piano roll are told apart from pad rows when let go.
const KEY_HELD: usize = 1000;

/// A pitch as a note name, the sound itself counted as C3.
fn note_name(tune: i8) -> String {
    format!(
        "{}{}",
        NOTE_NAMES[tune.rem_euclid(12) as usize],
        3 + tune.div_euclid(12)
    )
}

/// Most steps the grid shows at once: four bars of sixteenths.
const GRID_STEPS: usize = 64;
/// How long a hit stays lit on the pads, in seconds.
const GLOW: f32 = 0.35;
const STEP: u32 = PPQ / 4;

/// What the window has to do after a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Nothing,
    ChooseFile,
}

impl App {
    pub fn open_os(&mut self) {
        self.os = Some(self.os.unwrap_or_default());
        // The device's own pages would change what the pads do behind it.
        self.screen = Screen::Home;
        self.changed = true;
    }

    pub fn close_os(&mut self) {
        self.os = None;
        self.os_pointer = None;
        self.changed = true;
    }

    /// Something on the full-window screen moves by itself: a pad fading, a playhead.
    pub fn os_moving(&self) -> bool {
        self.playing()
            || self.play_share().is_some()
            || self
                .lit
                .values()
                .any(|(at, _)| at.elapsed().as_secs_f32() < GLOW)
    }

    fn per_page(&self) -> usize {
        let bar = self.bar_steps();
        (GRID_STEPS / bar).max(1) * bar
    }

    pub fn os_view(&mut self) -> View {
        let tab = self.os.unwrap_or_default();
        let sequence = self.sequence().clone();
        let total = (sequence.ticks() / STEP).max(1) as usize;
        let per = self.per_page();
        let now = self.playing().then(|| self.step_now() % total);
        // The grid follows the playhead from page to page.
        if let Some(now) = now {
            self.grid_from = now / per * per;
        }
        if self.grid_from >= total {
            self.grid_from = 0;
        }
        let from = self.grid_from;
        let steps = per.min(total - from);
        let first = self.bank * PADS_PER_BANK;
        let mut hits = vec![vec![0.0f32; steps]; PADS_PER_BANK];
        let mut lane = vec![0.0f32; steps];
        let chosen_pad = self.selection.pad;
        for event in &sequence.tracks[self.selection.track].events {
            let (pad, step) = (usize::from(event.pad), (event.tick / STEP) as usize);
            if !(from..from + steps).contains(&step) {
                continue;
            }
            let level = f32::from(event.velocity) / 127.0;
            if pad == chosen_pad {
                lane[step - from] = lane[step - from].max(level);
            }
            let row = match self.os_notes {
                Some(low) if pad == chosen_pad => {
                    let row = i32::from(low) + i32::from(KEYS) - 1 - i32::from(event.tune);
                    (0..i32::from(KEYS)).contains(&row).then_some(row as usize)
                }
                Some(_) => None,
                None => (first..first + PADS_PER_BANK)
                    .contains(&pad)
                    .then(|| pad - first),
            };
            if let Some(row) = row {
                let cell = &mut hits[row][step - from];
                *cell = cell.max(level);
            }
        }
        let keys = self.os_notes.map(|low| Keys {
            names: (0..KEYS).rev().map(|row| note_name(low + row)).collect(),
            color: self.pad().map_or(0, |pad| pad.color),
        });
        let pads = self.pads().to_vec();
        let cells = (first..first + PADS_PER_BANK)
            .map(|index| {
                let pad = pads.get(index).cloned().unwrap_or_default();
                let name = pad
                    .layers
                    .first()
                    .and_then(|layer| self.project.sounds.get(&layer.sound))
                    .map_or_else(String::new, |sound| sound.name.clone());
                let lit = self.lit.get(&index).map_or(0.0, |(at, strength)| {
                    strength * (1.0 - at.elapsed().as_secs_f32() / GLOW).max(0.0)
                });
                PadCell {
                    name,
                    color: pad.color,
                    used: !pad.layers.is_empty(),
                    mute: pad.mute,
                    lit,
                }
            })
            .collect();
        let pad = self.pad().cloned().unwrap_or_default();
        let layer = self.selection.layer_of(&self.project).cloned();
        let label = format!(
            "{}{:02}",
            char::from(b'A' + (self.selection.pad / PADS_PER_BANK) as u8),
            self.selection.pad % PADS_PER_BANK + 1
        );
        let chosen = Chosen {
            label: label.clone(),
            name: self.name(),
            used: layer.is_some(),
            level: pad.level,
            pan: pad.pan,
            semitones: layer.as_ref().map_or(0, |layer| layer.semitones),
            mode: match pad.mode {
                PadMode::OneShot => "Once",
                PadMode::Hold => "Hold",
                PadMode::Loop => "Loop",
            },
            mute: pad.mute,
        };
        let sample = match (&layer, tab) {
            (Some(layer), Tab::Sample) => self.wave(true).map(|peaks| {
                let length = self
                    .selection
                    .sound_of(&self.project)
                    .map_or(1, |sound| sound.frames.max(1)) as f32;
                let (start, end) = (layer.start as f32 / length, layer.end as f32 / length);
                let (cuts, parts) = self.cuts_shown();
                Sample {
                    name: self.name(),
                    seconds: self
                        .selection
                        .sound_of(&self.project)
                        .map_or(0.0, |sound| sound.seconds()),
                    peaks,
                    start,
                    end,
                    cuts,
                    parts,
                    chop: self.parts,
                    reverse: layer.reverse,
                    normalize: layer.normalize,
                    gain: layer.gain,
                    semitones: layer.semitones,
                    fade_in: layer.fade_in,
                    fade_out: layer.fade_out,
                    at: self.play_share().map(|share| start + share * (end - start)),
                }
            }),
            _ => None,
        };
        let hint = match (self.typing_hint(), &self.message) {
            (Some(typing), _) => typing,
            (_, Some((message, _))) => message.clone(),
            _ => match tab {
                Tab::Main => "Click a pad to play it, higher up is harder. Click BPM to type the tempo, drag it to slide",
                Tab::Grid if self.os_notes.is_some() => "Click a square to add a note. Click a key at the left to hear it",
                Tab::Grid => "Click a square to add a hit, drag to paint several. Notes shows one pad as a piano roll",
                Tab::Sample => "Drag S and E to trim. Click the wave to hear that part",
                Tab::Program => "Drag any value. Notes and Timing work for every pad",
                Tab::Mixer => "Drag a fader up or down. M mutes a pad, S plays only that one",
                Tab::Sounds => "Click a sound to hear it, then put it on a pad",
            }
            .into(),
        };
        View {
            tab,
            light: self.light,
            playing: self.playing(),
            armed: self.recording == Recording::Armed,
            recording: self.recording == Recording::On || self.overdub,
            tempo: sequence.tempo,
            hint,
            sequence: Sequence {
                name: sequence.name.clone(),
                index: self.selection.sequence,
                count: self.project.sequences.len(),
                bars: match sequence.length {
                    Length::Bars(bars) => Some(bars),
                    Length::Free(_) => None,
                },
                meter: sequence.meter,
                swing: sequence.swing,
                seconds: sequence.seconds(),
            },
            tracks: sequence
                .tracks
                .iter()
                .map(|track| TrackRow {
                    name: track.name.clone(),
                    mute: track.mute,
                    level: track.level,
                    hits: track.events.len(),
                })
                .collect(),
            track: self.selection.track,
            bank: self.bank,
            pads: cells,
            pad: (self.selection.pad / PADS_PER_BANK == self.bank)
                .then_some(self.selection.pad % PADS_PER_BANK),
            chosen,
            grid: Grid {
                from,
                steps,
                total,
                bar: self.bar_steps(),
                beat: 4,
                hits,
                now,
                lane,
                keys,
            },
            sample,
            pointer: self.os_pointer,
            window: self.big_screen,
            progress: self.record_progress(),
            cards: if tab == Tab::Program {
                self.os_cards()
            } else {
                Vec::new()
            },
            strips: if tab == Tab::Mixer {
                self.os_strips()
            } else {
                Vec::new()
            },
            master: if tab == Tab::Mixer {
                self.os_master()
            } else {
                Vec::new()
            },
            browser: if tab == Tab::Sounds {
                self.os_browser()
            } else {
                Default::default()
            },
        }
    }

    /// A press on the full-window screen.
    pub fn os_press(&mut self, hit: Hit, (x, y): (f32, f32)) -> Ask {
        self.changed = true;
        if self.tab_press(hit, (x, y), true) {
            return Ask::Nothing;
        }
        match hit.spot {
            Spot::Tab(tab) => self.os = Some(tab),
            Spot::Close => self.close_os(),
            Spot::Play => self.press(Key::Play),
            Spot::Stop => self.press(Key::Stop),
            Spot::Record => self.press(Key::Record),
            Spot::Tempo => self.os_from = self.sequence().tempo,
            // A beat a click, a tenth with SHIFT held.
            Spot::TempoBy(by) => self.step_tempo(by, self.shift),
            Spot::Tap => self.press(Key::Tap),
            Spot::Sequence(by) => {
                let last = self.project.sequences.len() as i32 - 1;
                let to = (self.selection.sequence as i32 + by).clamp(0, last) as usize;
                self.show_sequence(to);
            }
            Spot::NewSequence => {
                self.new_sequence(false);
                self.show_sequence(self.project.sequences.len() - 1);
                self.row = 0;
            }
            Spot::Bars(by) => self.edit_sequence("bars", |one| {
                one.length = match one.length {
                    Length::Bars(bars) => Length::Bars((bars as i32 + by).clamp(1, 64) as u32),
                    Length::Free(_) => Length::Bars(1),
                };
            }),
            Spot::Meter => {
                let now = METERS
                    .iter()
                    .position(|meter| *meter == self.sequence().meter);
                let meter = METERS[now.map_or(0, |now| (now + 1) % METERS.len())];
                self.edit_sequence("meter", |one| one.meter = meter);
            }
            Spot::Track(track) => {
                self.selection.track = track;
                self.sync();
            }
            Spot::TrackMute(track) => self.edit_sequence("track mute", |one| {
                if let Some(track) = one.tracks.get_mut(track) {
                    track.mute = !track.mute;
                }
            }),
            Spot::Bank(bank) => self.bank = bank,
            Spot::Mode(mode) => {
                let mode = [PadMode::OneShot, PadMode::Hold, PadMode::Loop][mode.min(2)];
                self.edit_pad("mode", |pad| pad.mode = mode);
            }
            Spot::Mute => self.edit_pad("mute", |pad| pad.mute = !pad.mute),
            // Higher up on a pad is harder, as on the device.
            Spot::Pad(pad) | Spot::Row(pad) => {
                let velocity = (52.0 + hit.up(y) * 75.0) as u8;
                let velocity = if matches!(hit.spot, Spot::Row(_)) {
                    100
                } else {
                    velocity
                };
                self.press_pad(pad, velocity);
            }
            Spot::Value(value) => self.set_value(value, hit.across(x)),
            Spot::Cells { .. } => {
                if let Some((row, step)) = hit.cell(x, y) {
                    let (pad, tune) = self.cell_at(row);
                    let on = !self.has_hit(pad, step, tune);
                    self.os_paint = Some(on);
                    self.select(pad);
                    self.set_hit(pad, step, tune, on);
                }
            }
            Spot::Notes => {
                self.os_notes = match self.os_notes {
                    Some(_) => None,
                    None => Some(0),
                };
            }
            Spot::Octave(by) => {
                self.os_notes = self
                    .os_notes
                    .map(|low| (i32::from(low) + by * 12).clamp(-36, 36 - i32::from(KEYS)) as i8);
            }
            Spot::Key(row) => {
                let tune = self.os_notes.unwrap_or(0) + KEYS - 1 - row as i8;
                self.play_tune(KEY_HELD + row, tune, 100);
            }
            Spot::Lane { .. } => self.set_velocity(hit, x, y),
            Spot::Page(by) => {
                let total = (self.sequence().ticks() / STEP).max(1) as i32;
                let per = self.per_page() as i32;
                let last = (total - 1) / per * per;
                self.grid_from = (self.grid_from as i32 + by * per).clamp(0, last) as usize;
            }
            Spot::Wave => self.hear_part(hit.across(x)),
            Spot::Trim { end, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.trim(end, along.across(x).into());
            }
            Spot::Chop(way) => self.parts = way.min(PARTS.len() - 1),
            Spot::SendParts => self.send_parts(),
            Spot::Reverse => self.edit_layer("reverse", |layer| layer.reverse = !layer.reverse),
            Spot::Normalize => {
                self.edit_layer("normalise", |layer| layer.normalize = !layer.normalize);
            }
            Spot::Preview => self.preview(),
            Spot::AddFile => return Ask::ChooseFile,
            // The Program, Mixer and Sounds tabs answer these.
            _ => {}
        }
        Ask::Nothing
    }

    /// The pointer moved while pressed; `by` is how far from where it went down, in points.
    pub fn os_drag(&mut self, hit: Hit, (x, y): (f32, f32), by: (f32, f32)) {
        if self.tab_press(hit, (x, y), false) {
            return;
        }
        match hit.spot {
            Spot::Tempo => {
                let tempo = self.os_from + f64::from(by.0 - by.1) * 0.2;
                let tempo = (tempo.clamp(40.0, 240.0) * 2.0).round() / 2.0;
                self.edit_sequence("tempo", |one| one.tempo = tempo);
            }
            Spot::Value(value) => self.set_value(value, hit.across(x)),
            Spot::Cells { .. } => {
                if let (Some(on), Some((row, step))) = (self.os_paint, hit.cell(x, y)) {
                    let (pad, tune) = self.cell_at(row);
                    if self.has_hit(pad, step, tune) != on {
                        self.set_hit(pad, step, tune, on);
                    }
                }
            }
            Spot::Lane { .. } => self.set_velocity(hit, x, y),
            Spot::Trim { end, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.trim(end, along.across(x).into());
            }
            _ => return,
        }
        self.changed = true;
    }

    pub fn os_release(&mut self, hit: Hit) {
        match hit.spot {
            // A click on the BPM that didn't move it lets you type one.
            Spot::Tempo if self.os.is_some() && self.sequence().tempo == self.os_from => {
                self.start_typing_tempo();
            }
            Spot::Pad(pad) | Spot::Row(pad) => self.release_pad(pad),
            Spot::Key(row) => self.release_pad(KEY_HELD + row),
            _ => {}
        }
        self.os_paint = None;
        self.last_edit = None;
        self.changed = true;
    }

    fn show_sequence(&mut self, index: usize) {
        self.selection.sequence = index;
        self.selection.track = 0;
        self.grid_from = 0;
        self.sync();
    }

    fn set_value(&mut self, value: Value, share: f32) {
        let share = f64::from(share);
        match value {
            Value::Level => self.set_level(share as f32),
            Value::Pan => self.set_pan(share),
            Value::Pitch => {
                let semitones = (share * 48.0 - 24.0).round() as i8;
                self.edit_layer("pitch", |layer| layer.semitones = semitones);
            }
            Value::Swing => {
                let swing = 0.5 + (share * 25.0).round() / 100.0;
                self.edit_sequence("swing", |one| one.swing = swing);
            }
            Value::Gain => self.edit_layer("gain", |layer| layer.gain = share as f32 * 2.0),
            Value::FadeIn | Value::FadeOut => {
                let seconds = (share * share * 2.0) as f32;
                let end = value == Value::FadeOut;
                self.edit_layer("fade", |layer| {
                    if end {
                        layer.fade_out = seconds;
                    } else {
                        layer.fade_in = seconds;
                    }
                });
            }
        }
    }

    /// Which pad and, in the piano roll, which pitch a row of the grid stands for.
    fn cell_at(&self, row: usize) -> (usize, Option<i8>) {
        match self.os_notes {
            Some(low) => (self.selection.pad, Some(low + KEYS - 1 - row as i8)),
            None => (self.bank * PADS_PER_BANK + row, None),
        }
    }

    fn has_hit(&self, pad: usize, step: usize, tune: Option<i8>) -> bool {
        self.sequence().tracks[self.selection.track]
            .events
            .iter()
            .any(|event| {
                usize::from(event.pad) == pad
                    && (event.tick / STEP) as usize == step
                    && tune.is_none_or(|tune| event.tune == tune)
            })
    }

    fn set_hit(&mut self, pad: usize, step: usize, tune: Option<i8>, on: bool) {
        let (track, pad, step) = (self.selection.track, pad as u8, step as u32);
        self.edit_sequence("paint", |sequence| {
            let events = &mut sequence.tracks[track].events;
            let here = |event: &Event| {
                event.pad == pad
                    && event.tick / STEP == step
                    && tune.is_none_or(|tune| event.tune == tune)
            };
            if !on {
                events.retain(|event| !here(event));
            } else if !events.iter().any(here) {
                events.push(Event {
                    tick: step * STEP,
                    pad,
                    velocity: 100,
                    tune: tune.unwrap_or(0),
                    length: STEP,
                    chance: 100,
                    ratchet: 1,
                });
            }
        });
    }

    /// How hard the selected pad hits on the step under the pointer in the velocity lane.
    fn set_velocity(&mut self, hit: Hit, x: f32, y: f32) {
        let Some((_, step)) = hit.cell(x, y) else {
            return;
        };
        let velocity = (hit.up(y) * 126.0).round() as u8 + 1;
        let (track, pad) = (self.selection.track, self.selection.pad as u8);
        self.edit_sequence("velocity", |sequence| {
            for event in &mut sequence.tracks[track].events {
                if event.pad == pad && (event.tick / STEP) as usize == step {
                    event.velocity = velocity;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::os::draw;

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-os-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let wake: crate::app::worker::Wake = std::sync::Arc::new(|| {});
        App::new(&home, None, 48_000, &wake)
    }

    fn find(app: &mut App, spot: impl Fn(&Spot) -> bool) -> Hit {
        let view = app.os_view();
        let (_, hits) = draw(&view, (1080, 800), 1.0);
        hits.into_iter()
            .find(|hit| spot(&hit.spot))
            .expect("the page shows it")
    }

    fn middle(hit: Hit) -> (f32, f32) {
        let [x, y, w, h] = hit.rect;
        (x + w / 2.0, y + h / 2.0)
    }

    #[test]
    fn painting_the_grid_adds_hits_and_a_second_click_takes_them_away() {
        let mut app = app();
        app.open_os();
        app.os = Some(Tab::Grid);
        let cells = find(&mut app, |spot| matches!(spot, Spot::Cells { .. }));
        let [x, y, w, h] = cells.rect;
        let steps = app.os_view().grid.steps as f32;
        let (row_y, step_w) = (y + h / 16.0 * 5.5, w / steps);
        let pad = app.bank * PADS_PER_BANK + 5;
        let before = app.has_hit(pad, 2, None);
        app.os_press(cells, (x + step_w * 2.5, row_y));
        assert_ne!(app.has_hit(pad, 2, None), before);
        // Dragging along the row paints the same way.
        app.os_drag(cells, (x + step_w * 6.5, row_y), (0.0, 0.0));
        assert_eq!(app.has_hit(pad, 6, None), !before);
        app.os_release(cells);
        app.os_press(cells, (x + step_w * 2.5, row_y));
        assert_eq!(app.has_hit(pad, 2, None), before);
        app.os_release(cells);
    }

    #[test]
    fn the_lane_sets_how_hard_a_hit_is() {
        let mut app = app();
        app.open_os();
        app.os = Some(Tab::Grid);
        let cells = find(&mut app, |spot| matches!(spot, Spot::Cells { .. }));
        let [x, y, w, _] = cells.rect;
        if !app.has_hit(app.bank * PADS_PER_BANK, 0, None) {
            app.os_press(cells, (x + 1.0, y + 1.0));
            app.os_release(cells);
        }
        let lane = find(&mut app, |spot| matches!(spot, Spot::Lane { .. }));
        let [lx, ly, _, lh] = lane.rect;
        app.os_press(lane, (lx + 1.0, ly + lh * 0.75));
        let event = app.sequence().tracks[0]
            .events
            .iter()
            .find(|event| event.pad as usize == app.selection.pad && event.tick < STEP)
            .copied()
            .unwrap();
        assert!((25..=40).contains(&event.velocity), "{}", event.velocity);
        assert!(w > 0.0);
    }

    #[test]
    fn tempo_bars_and_meter_change_from_the_main_page() {
        let mut app = app();
        app.open_os();
        let tempo = find(&mut app, |spot| *spot == Spot::Tempo);
        let was = app.sequence().tempo;
        app.os_press(tempo, middle(tempo));
        app.os_drag(tempo, middle(tempo), (0.0, -50.0));
        assert!((app.sequence().tempo - (was + 10.0).min(240.0)).abs() < 0.6);
        let bars = |app: &App| match app.sequence().length {
            Length::Bars(bars) => bars,
            Length::Free(_) => 0,
        };
        let before = bars(&app);
        let more = find(&mut app, |spot| *spot == Spot::Bars(1));
        app.os_press(more, middle(more));
        assert_eq!(bars(&app), (before + 1).max(1));
        let meter = find(&mut app, |spot| *spot == Spot::Meter);
        let was = app.sequence().meter;
        app.os_press(meter, middle(meter));
        assert_ne!(app.sequence().meter, was);
    }

    #[test]
    fn tabs_switch_and_close_leaves() {
        let mut app = app();
        app.open_os();
        let grid = find(&mut app, |spot| *spot == Spot::Tab(Tab::Grid));
        app.os_press(grid, middle(grid));
        assert_eq!(app.os, Some(Tab::Grid));
        let close = find(&mut app, |spot| *spot == Spot::Close);
        app.os_press(close, middle(close));
        assert_eq!(app.os, None);
    }

    #[test]
    fn recording_says_how_long_and_stops_after_one_pass() {
        let mut app = app();
        app.press(Key::Record);
        let (_, words) = app.record_progress().expect("waiting to record");
        assert!(words.contains(&app.length_words()), "{words}");
        app.press_pad(0, 100);
        app.release_pad(0);
        assert_eq!(app.recording, Recording::On);
        let (_, words) = app.record_progress().expect("recording");
        assert!(words.starts_with("Recording bar 1 of"), "{words}");
        let now = std::time::Instant::now();
        app.record_pass = Some((now - std::time::Duration::from_secs(2), now));
        app.tick();
        assert_eq!(app.recording, Recording::Off);
        assert!(app.record_progress().is_none());
    }

    #[test]
    fn the_tempo_steps_by_one_beat() {
        let mut app = app();
        app.open_os();
        let was = app.sequence().tempo.round();
        let more = find(&mut app, |spot| *spot == Spot::TempoBy(1));
        app.os_press(more, middle(more));
        assert_eq!(app.sequence().tempo, (was + 1.0).min(240.0));
        let less = find(&mut app, |spot| *spot == Spot::TempoBy(-1));
        app.os_press(less, middle(less));
        app.os_press(less, middle(less));
        assert_eq!(app.sequence().tempo, (was - 1.0).max(40.0));
    }

    #[test]
    fn the_zoom_setting_chooses_where_the_touch_screen_opens() {
        let mut app = app();
        assert!(!app.setting(4));
        app.set_setting(4, true);
        assert!(app.big_screen && app.os_view().window);
    }

    #[test]
    fn the_piano_roll_writes_notes_of_the_selected_pad() {
        let mut app = app();
        app.select(4);
        app.open_os();
        app.os = Some(Tab::Grid);
        let notes = find(&mut app, |spot| *spot == Spot::Notes);
        app.os_press(notes, middle(notes));
        let view = app.os_view();
        let keys = view.grid.keys.expect("a piano roll");
        assert_eq!(
            (keys.names[0].as_str(), keys.names[15].as_str()),
            ("D#4", "C3")
        );
        let cells = find(&mut app, |spot| matches!(spot, Spot::Cells { .. }));
        let [x, y, w, h] = cells.rect;
        let steps = view.grid.steps as f32;
        // The bottom row, the second step: C3, the sound as it is.
        app.os_press(cells, (x + w / steps * 1.5, y + h - 2.0));
        app.os_release(cells);
        let found: Vec<_> = app.sequence().tracks[0]
            .events
            .iter()
            .filter(|event| event.pad == 4 && event.tick == STEP)
            .map(|event| event.tune)
            .collect();
        assert_eq!(found, [0]);
        let higher = find(&mut app, |spot| *spot == Spot::Octave(1));
        app.os_press(higher, middle(higher));
        assert_eq!(app.os_view().grid.keys.unwrap().names[15], "C4");
    }

    #[test]
    fn the_tour_goes_on_with_each_click_and_then_ends() {
        let mut app = app();
        app.tour = Some(0);
        assert!(app.page().title.starts_with("Welcome  1 of"));
        for _ in 0..super::super::pages::TOUR.len() {
            assert!(app.tour.is_some());
            app.click_screen(0.5, 0.5);
        }
        assert_eq!(app.tour, None);
        assert!(!app.page().title.starts_with("Welcome"));
    }
}
