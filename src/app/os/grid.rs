//! The Grid tab: the step grid of the sixteen pads, or the piano roll of one, and what painting on it does.

use super::*;
use crate::project::model::{Event, Sequence};
use crate::screen::os::{Grid, Keys};

/// Keys of the piano roll the grid shows at once.
pub(super) const KEYS: i8 = 16;
const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// The lowest and highest note the piano roll can show, from the sound itself.
const LOWEST: i32 = -36;
const HIGHEST: i32 = 36;
/// Rows of the piano roll are told apart from pad rows when let go.
pub(super) const KEY_HELD: usize = 1000;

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

impl App {
    /// Sixteenths in one beat: a dotted quarter in 6/8, 9/8 and 12/8.
    pub(super) fn beat_steps(&self) -> usize {
        match self.sequence().meter {
            (beats, 8) if beats % 3 == 0 => 6,
            (_, unit) => (16 / usize::from(unit).max(1)).max(1),
        }
    }

    fn per_page(&self) -> usize {
        let bar = self.bar_steps();
        (GRID_STEPS / bar).max(1) * bar
    }

    /// What the Grid tab shows of `sequence`. The grid follows the playhead from page to page.
    pub(super) fn os_grid(&mut self, sequence: &Sequence) -> Grid {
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
            lower: i32::from(low) > LOWEST,
            higher: i32::from(low) < HIGHEST - i32::from(KEYS),
        });
        Grid {
            from,
            steps,
            total,
            bar: self.bar_steps(),
            beat: self.beat_steps(),
            hits,
            now,
            lane,
            keys,
        }
    }

    /// A press on the Grid tab. True if it was one of its own.
    pub(super) fn grid_press(&mut self, hit: Hit, (x, y): (f32, f32)) -> bool {
        match hit.spot {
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
                self.os_notes = self.os_notes.map(|low| {
                    (i32::from(low) + by * 12).clamp(LOWEST, HIGHEST - i32::from(KEYS)) as i8
                });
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
            _ => return false,
        }
        true
    }

    /// A drag on the Grid tab. True if it was one of its own.
    pub(super) fn grid_drag(&mut self, hit: Hit, (x, y): (f32, f32)) -> bool {
        match hit.spot {
            Spot::Cells { .. } => {
                if let (Some(on), Some((row, step))) = (self.os_paint, hit.cell(x, y)) {
                    let (pad, tune) = self.cell_at(row);
                    if self.has_hit(pad, step, tune) != on {
                        self.set_hit(pad, step, tune, on);
                    }
                }
            }
            Spot::Lane { .. } => self.set_velocity(hit, x, y),
            _ => return false,
        }
        true
    }

    /// Which pad and, in the piano roll, which pitch a row of the grid stands for.
    fn cell_at(&self, row: usize) -> (usize, Option<i8>) {
        match self.os_notes {
            Some(low) => (self.selection.pad, Some(low + KEYS - 1 - row as i8)),
            None => (self.bank * PADS_PER_BANK + row, None),
        }
    }

    pub(super) fn has_hit(&self, pad: usize, step: usize, tune: Option<i8>) -> bool {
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
        // In the piano roll, only the notes shown.
        let notes = self.os_notes;
        let shown =
            move |tune: i8| notes.is_none_or(|low| (low..low.saturating_add(KEYS)).contains(&tune));
        self.edit_sequence("velocity", |sequence| {
            for event in &mut sequence.tracks[track].events {
                if event.pad == pad && (event.tick / STEP) as usize == step && shown(event.tune) {
                    event.velocity = velocity;
                }
            }
        });
    }
}
