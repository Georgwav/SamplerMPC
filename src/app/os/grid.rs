//! The Grid tab: the step grid of the sixteen pads, or the piano roll of one, and what painting on it does.

use super::*;
use crate::app::TIMINGS;
use crate::project::model::PPQ;
use crate::project::model::{Event, Sequence};
use crate::screen::os::{
    Grid, GridTool, Keys, LANE_HELP, LANES, NOTE_LENGTHS, lane_level, lane_says, length_at,
    length_level,
};

/// Keys of the piano roll the grid shows at once.
pub(super) const KEYS: i8 = 16;
use crate::media::tempo::NOTES as NOTE_NAMES;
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

    /// Ticks in one cell of the grid: the snap, or a sixteenth when hits are left as played.
    pub(super) fn cell_ticks(&self) -> u32 {
        if self.grid == 0 { STEP } else { self.grid }
    }

    /// Cells in one bar and in one beat.
    fn bar_cells(&self) -> usize {
        let (beats, unit) = self.sequence().meter;
        let bar = u32::from(beats) * PPQ * 4 / u32::from(unit).max(1);
        (bar / self.cell_ticks()).max(1) as usize
    }

    fn beat_cells(&self) -> usize {
        (self.beat_steps() as u32 * STEP / self.cell_ticks()).max(1) as usize
    }

    fn per_page(&self) -> usize {
        let bar = self.bar_cells();
        (GRID_STEPS / bar).max(1) * bar
    }

    /// Where the snap is in the row of choices the Grid tab shows.
    fn snap_index(&self) -> usize {
        TIMINGS
            .iter()
            .position(|(_, ticks)| *ticks == self.grid)
            .unwrap_or(1)
    }

    /// What the Grid tab shows of `sequence`. The grid follows the playhead from page to page.
    pub(super) fn os_grid(&mut self, sequence: &Sequence) -> Grid {
        let cell = self.cell_ticks();
        let total = (sequence.ticks() / cell).max(1) as usize;
        let per = self.per_page();
        let now = self
            .playing()
            .then(|| (self.step_now() as u32 * STEP / cell) as usize % total);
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
        let mut late = vec![vec![0.0f32; steps]; PADS_PER_BANK];
        let mut marks = vec![vec![(1.0f32, 1u8); steps]; PADS_PER_BANK];
        let mut lengths = vec![vec![0.0f32; steps]; PADS_PER_BANK];
        let lane_kind = self.os_lane;
        let mut lane = vec![0.0f32; steps];
        let chosen_pad = self.selection.pad;
        let events = &sequence.tracks[self.selection.track].events;
        let pad_hits = events
            .iter()
            .filter(|event| usize::from(event.pad) == chosen_pad)
            .count();
        for event in events {
            let (pad, step) = (usize::from(event.pad), (event.tick / cell) as usize);
            if !(from..from + steps).contains(&step) {
                continue;
            }
            let level = f32::from(event.velocity) / 127.0;
            if pad == chosen_pad {
                let value = match lane_kind {
                    1 => f32::from(event.chance.max(1)) / 100.0,
                    2 => f32::from(event.ratchet.max(1)) / 8.0,
                    3 => length_level((event.length / (PPQ / 4)).max(1)),
                    _ => level,
                };
                lane[step - from] = lane[step - from].max(value);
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
                let here = &mut hits[row][step - from];
                if level >= *here {
                    // Swing plays every second sixteenth later; it shows that way too.
                    let swung = if cell == STEP && (event.tick / STEP) % 2 == 1 {
                        ((sequence.swing - 0.5) * 2.0) as f32
                    } else {
                        0.0
                    };
                    late[row][step - from] =
                        ((event.tick % cell) as f32 / cell as f32 + swung).min(1.0);
                    marks[row][step - from] = (f32::from(event.chance) / 100.0, event.ratchet);
                    lengths[row][step - from] = event.length as f32 / cell as f32;
                }
                *here = here.max(level);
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
            bar: self.bar_cells(),
            beat: self.beat_cells(),
            hits,
            now,
            lane,
            keys,
            late,
            snap: self.snap_index(),
            pad_hits,
            can_double: matches!(sequence.length, Length::Bars(bars) if bars <= 32),
            marks,
            lengths,
            lane_kind,
            swing: sequence.swing,
        }
    }

    /// A press on the Grid tab. True if it was one of its own.
    pub(super) fn grid_press(&mut self, hit: Hit, (x, y): (f32, f32)) -> bool {
        match hit.spot {
            Spot::Cells { .. } => {
                if let Some((row, step)) = hit.cell(x, y) {
                    let (pad, tune) = self.cell_at(row);
                    // ERASE on: a cell with a hit loses it, as a lit step does on the device,
                    // and a drag goes on erasing. Nothing is added.
                    if self.erase && !self.clearing {
                        self.select(pad);
                        if self.has_hit(pad, step, tune) {
                            self.set_hit(pad, step, tune, false);
                            self.say("Hit erased. ERASE again: off");
                        }
                        self.os_paint = Some((false, (row, step)));
                        return true;
                    }
                    // In the piano roll a note is drawn by dragging right, and pressing
                    // where it runs on drags its end.
                    if let Some(tune) = tune
                        && let Some(start) = self.note_over(step, tune)
                    {
                        let cell = self.cell_ticks();
                        if start / cell != step as u32 {
                            self.os_stretch = Some((start, tune));
                            self.stretch_to(step);
                            return true;
                        }
                    }
                    let on = !self.has_hit(pad, step, tune);
                    self.select(pad);
                    self.set_hit(pad, step, tune, on);
                    match tune {
                        Some(tune) if on => {
                            self.os_stretch = Some((step as u32 * self.cell_ticks(), tune));
                        }
                        _ => self.os_paint = Some((on, (row, step))),
                    }
                }
            }
            // The lane chosen says what it sets and how, in the line under the page.
            Spot::LaneKind(kind) => {
                self.os_lane = kind.min(LANES.len() - 1);
                self.say(LANE_HELP[self.os_lane]);
            }
            Spot::Notes => {
                self.os_notes = match self.os_notes {
                    Some(_) => None,
                    None => Some(0),
                };
            }
            Spot::Octave(by) => {
                self.os_notes = self.os_notes.map(|low| {
                    // Whole octaves only, so the keys always start on a C.
                    let top = (HIGHEST - i32::from(KEYS)).div_euclid(12) * 12;
                    (i32::from(low) + by * 12).clamp(LOWEST, top) as i8
                });
            }
            Spot::Key(row) => {
                let tune = self.os_notes.unwrap_or(0) + KEYS - 1 - row as i8;
                self.play_tune(KEY_HELD + row, tune, 100);
            }
            Spot::Lane { .. } => self.set_lane(hit, x, y, true),
            Spot::Snap(index) => {
                let index = index.min(TIMINGS.len() - 1);
                self.grid = TIMINGS[index].1;
                self.grid_from = 0;
                self.say(snap_says(index));
            }
            Spot::Tool(tool) => self.grid_tool(tool),
            Spot::SwingBy(by) => {
                let swing = ((self.sequence().swing * 100.0).round() + f64::from(by) * 2.0)
                    .clamp(50.0, 75.0)
                    / 100.0;
                self.edit_sequence("swing", |one| one.swing = swing);
            }
            Spot::Page(by) => {
                let total = (self.sequence().ticks() / self.cell_ticks()).max(1) as i32;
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
            Spot::Cells { .. } if self.os_stretch.is_some() => {
                if let Some((_, step)) = hit.cell(x, y) {
                    self.stretch_to(step);
                }
            }
            Spot::Cells { .. } => {
                if let (Some((on, last)), Some(now)) = (self.os_paint, hit.cell(x, y)) {
                    // Every cell between the last one and this, so a quick swipe leaves no
                    // gaps however few moves it sends.
                    for (row, step) in cells_between(last, now) {
                        let (pad, tune) = self.cell_at(row);
                        if self.has_hit(pad, step, tune) != on {
                            self.set_hit(pad, step, tune, on);
                        }
                    }
                    self.os_paint = Some((on, now));
                }
            }
            Spot::Lane { .. } => self.set_lane(hit, x, y, false),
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
        let cell = self.cell_ticks();
        self.sequence().tracks[self.selection.track]
            .events
            .iter()
            .any(|event| {
                usize::from(event.pad) == pad
                    && (event.tick / cell) as usize == step
                    && tune.is_none_or(|tune| event.tune == tune)
            })
    }

    fn set_hit(&mut self, pad: usize, step: usize, tune: Option<i8>, on: bool) {
        let (track, pad, step) = (self.selection.track, pad as u8, step as u32);
        let cell = self.cell_ticks();
        self.edit_sequence("paint", |sequence| {
            let events = &mut sequence.tracks[track].events;
            let here = |event: &Event| {
                event.pad == pad
                    && event.tick / cell == step
                    && tune.is_none_or(|tune| event.tune == tune)
            };
            if !on {
                events.retain(|event| !here(event));
            } else if !events.iter().any(here) {
                events.push(Event {
                    tick: step * cell,
                    pad,
                    velocity: 100,
                    tune: tune.unwrap_or(0),
                    length: STEP,
                    chance: 100,
                    ratchet: 1,
                    shape: Default::default(),
                });
            }
        });
    }

    /// The note of the selected pad at `tune` that sounds over a cell: where it starts.
    fn note_over(&self, step: usize, tune: i8) -> Option<u32> {
        let (cell, pad) = (self.cell_ticks(), self.selection.pad as u8);
        let at = step as u32 * cell;
        self.sequence().tracks[self.selection.track]
            .events
            .iter()
            .filter(|event| event.pad == pad && event.tune == tune)
            .find(|event| {
                let cells = event.length.div_ceil(cell).max(1);
                event.tick / cell * cell <= at && at < event.tick / cell * cell + cells * cell
            })
            .map(|event| event.tick)
    }

    /// The note being drawn now lasts up to and through the cell `step`.
    fn stretch_to(&mut self, step: usize) {
        let Some((start, tune)) = self.os_stretch else {
            return;
        };
        let (cell, track, pad) = (
            self.cell_ticks(),
            self.selection.track,
            self.selection.pad as u8,
        );
        let cells = (step as i64 - i64::from(start / cell) + 1).max(1) as u32;
        let length = cells * cell;
        self.edit_sequence("note length", |sequence| {
            for event in &mut sequence.tracks[track].events {
                if event.pad == pad && event.tune == tune && event.tick == start {
                    event.length = length;
                }
            }
        });
    }

    /// The lane under the pointer: how hard, how likely, how many times or how long the
    /// selected pad plays on that step. A tap on Length steps to the next length; a drag sets
    /// it by height.
    fn set_lane(&mut self, hit: Hit, x: f32, y: f32, tap: bool) {
        let up = lane_level(hit.rect, y);
        match self.os_lane {
            // A finger hides the bar it sets, so the line under the page says the value and
            // what it does to the hit.
            1 => {
                let chance = (up * 100.0).round().clamp(1.0, 100.0) as u8;
                if self.length_here(hit, x, y).is_some() {
                    self.set_on_step(hit, x, y, "chance", move |event| event.chance = chance);
                    self.say(lane_says(1, f32::from(chance) / 100.0));
                }
            }
            2 => {
                let ratchet = (up * 8.0).round().clamp(1.0, 8.0) as u8;
                if self.length_here(hit, x, y).is_some() {
                    self.set_on_step(hit, x, y, "roll", move |event| event.ratchet = ratchet);
                    self.say(lane_says(2, f32::from(ratchet) / 8.0));
                }
            }
            3 => {
                // Only where the selected pad has a hit.
                let Some(now) = self.length_here(hit, x, y) else {
                    return;
                };
                let sixteenths = if tap {
                    let at = NOTE_LENGTHS.iter().position(|one| *one > now);
                    NOTE_LENGTHS[at.unwrap_or(0)]
                } else {
                    length_at(up)
                };
                let length = sixteenths * (PPQ / 4);
                self.set_on_step(hit, x, y, "length", move |event| event.length = length);
                self.say(lane_says(3, length_level(sixteenths)));
            }
            _ => self.set_velocity(hit, x, y),
        }
    }

    /// How long, in sixteenths, the selected pad's hit lasts on the step under the pointer.
    fn length_here(&self, hit: Hit, x: f32, y: f32) -> Option<u32> {
        let (_, step) = hit.cell(x, y)?;
        let pad = self.selection.pad as u8;
        let notes = self.os_notes;
        let cell = self.cell_ticks();
        self.sequence().tracks[self.selection.track]
            .events
            .iter()
            .find(|event| {
                event.pad == pad
                    && (event.tick / cell) as usize == step
                    && notes.is_none_or(|low| (low..low.saturating_add(KEYS)).contains(&event.tune))
            })
            .map(|event| event.length / (PPQ / 4))
    }

    fn set_on_step(
        &mut self,
        hit: Hit,
        x: f32,
        y: f32,
        what: &'static str,
        change: impl Fn(&mut Event),
    ) {
        let Some((_, step)) = hit.cell(x, y) else {
            return;
        };
        let (track, pad) = (self.selection.track, self.selection.pad as u8);
        let notes = self.os_notes;
        let cell = self.cell_ticks();
        self.edit_sequence(what, |sequence| {
            for event in &mut sequence.tracks[track].events {
                let shown =
                    notes.is_none_or(|low| (low..low.saturating_add(KEYS)).contains(&event.tune));
                if event.pad == pad && (event.tick / cell) as usize == step && shown {
                    change(event);
                }
            }
        });
    }

    /// How hard the selected pad hits on the step under the pointer in the velocity lane.
    fn set_velocity(&mut self, hit: Hit, x: f32, y: f32) {
        let Some((_, step)) = hit.cell(x, y) else {
            return;
        };
        let velocity = (lane_level(hit.rect, y) * 126.0).round() as u8 + 1;
        let (track, pad) = (self.selection.track, self.selection.pad as u8);
        // In the piano roll, only the notes shown.
        let notes = self.os_notes;
        let cell = self.cell_ticks();
        let shown =
            move |tune: i8| notes.is_none_or(|low| (low..low.saturating_add(KEYS)).contains(&tune));
        let here = |event: &Event| {
            event.pad == pad && (event.tick / cell) as usize == step && shown(event.tune)
        };
        // Anywhere in the step's column: the hit there takes the strength, and the line
        // under the page says it, since a finger hides the bar it sets.
        if !self.sequence().tracks[track].events.iter().any(here) {
            self.say(format!("{} has no hit on this step", self.name()));
            return;
        }
        self.edit_sequence("strength", |sequence| {
            for event in &mut sequence.tracks[track].events {
                if here(event) {
                    event.velocity = velocity;
                }
            }
        });
        self.say(lane_says(0, f32::from(velocity) / 127.0));
    }

    /// A key of the edit row: the selected pad's hits, or the whole sequence for Double.
    /// Every pad's hits in the sequence move onto SNAP's grid, as one change UNDO takes back.
    pub(in crate::app) fn snap_every_hit(&mut self) {
        let (snap, ticks) = (self.grid, self.sequence().ticks().max(1));
        if snap == 0 {
            return;
        }
        self.edit_sequence("fix timing", |sequence| {
            for track in &mut sequence.tracks {
                snap_onto(&mut track.events, snap, ticks, |_| true);
            }
        });
        self.say("Every pad's hits are on the grid. Undo takes it back");
    }

    pub(in crate::app) fn grid_tool(&mut self, tool: GridTool) {
        let (track, pad) = (self.selection.track, self.selection.pad as u8);
        let (cell, snap) = (self.cell_ticks(), self.grid);
        let ticks = self.sequence().ticks().max(1);
        let name = self.pad_name();
        match tool {
            GridTool::Clear => {
                self.edit_sequence("clear row", |sequence| {
                    sequence.tracks[track]
                        .events
                        .retain(|event| event.pad != pad);
                });
                self.say(format!("{name}'s hits are gone from this sequence"));
            }
            GridTool::Earlier | GridTool::Later => {
                let by = if tool == GridTool::Later {
                    cell
                } else {
                    ticks - cell % ticks
                };
                self.edit_sequence("nudge", |sequence| {
                    for event in &mut sequence.tracks[track].events {
                        if event.pad == pad {
                            event.tick = (event.tick + by) % ticks;
                        }
                    }
                });
            }
            GridTool::FixTiming if snap > 0 => {
                self.edit_sequence("fix timing", |sequence| {
                    let events = &mut sequence.tracks[track].events;
                    snap_onto(events, snap, ticks, |event| event.pad == pad);
                });
                self.say(format!("{name}'s hits are on the grid"));
            }
            GridTool::FixTiming => {}
            GridTool::Double => {
                let Length::Bars(bars) = self.sequence().length else {
                    return;
                };
                if bars > 32 {
                    return;
                }
                self.edit_sequence("double", |sequence| {
                    for track in &mut sequence.tracks {
                        let copies: Vec<Event> = track
                            .events
                            .iter()
                            .filter(|event| event.tick < ticks)
                            .map(|event| Event {
                                tick: event.tick + ticks,
                                ..*event
                            })
                            .collect();
                        track.events.retain(|event| event.tick < ticks);
                        track.events.extend(copies);
                    }
                    let moves: Vec<_> = sequence
                        .moves
                        .iter()
                        .filter(|one| one.tick < ticks)
                        .map(|one| crate::project::model::Move {
                            tick: one.tick + ticks,
                            ..*one
                        })
                        .collect();
                    sequence.moves.retain(|one| one.tick < ticks);
                    sequence.moves.extend(moves);
                    sequence.length = Length::Bars(bars * 2);
                });
                let bars = bars * 2;
                self.say(if self.os.is_none() && self.screen == Screen::Steps {
                    format!("{bars} bars now. Turn SELECT past 16 to see them")
                } else if self.os.is_none() {
                    // The device's small screen has room for a few words.
                    format!("{bars} bars, playing what was there twice")
                } else if bars as usize * self.bar_cells() <= self.per_page() {
                    // The grid now shows twice the cells, each half as wide: it says why.
                    format!(
                        "Now {bars} bars: the same beat twice. The grid shows them all, so its cells are narrower"
                    )
                } else {
                    format!(
                        "Now {bars} bars: the same beat twice. Bars shown, at the top, moves through them"
                    )
                });
            }
        }
    }
}

/// What choosing a Snap says: the cells of the grid are that size now, so that is what a tap
/// or a swipe paints and where recorded hits land. `index` is its place in TIMINGS.
fn snap_says(index: usize) -> String {
    let (name, notes) = [
        ("1/8", "8th notes"),
        ("1/16", "16th notes"),
        ("1/16T", "16th triplets"),
        ("1/32", "32nd notes"),
    ]
    .get(index)
    .copied()
    .unwrap_or_default();
    if notes.is_empty() {
        return "Snap off: recorded hits stay as you played them. A tap or swipe paints 16th notes"
            .to_owned();
    }
    format!(
        "Snap {name}: each cell is one of the {notes}. A tap or swipe paints them; recording lands on them"
    )
}

/// Moves the hits `which` picks onto the nearest line of a `snap`-tick grid. Two hits pulled
/// onto the same line become one, the harder one.
fn snap_onto(events: &mut Vec<Event>, snap: u32, ticks: u32, which: impl Fn(&Event) -> bool) {
    for event in events.iter_mut().filter(|event| which(event)) {
        event.tick = crate::project::pattern::quantize(event.tick, snap, ticks);
    }
    events.sort_by_key(|event| (event.pad, event.tune, event.tick, u8::MAX - event.velocity));
    events.dedup_by_key(|event| (event.pad, event.tune, event.tick));
    events.sort_by_key(|event| event.tick);
}

/// The cells a straight line from one cell to another crosses, the first left out: what a
/// drag went over between two moves.
fn cells_between(from: (usize, usize), to: (usize, usize)) -> Vec<(usize, usize)> {
    let (rows, steps) = (to.0 as i64 - from.0 as i64, to.1 as i64 - from.1 as i64);
    let count = rows.abs().max(steps.abs());
    (1..=count)
        .map(|at| {
            let along = |start: usize, by: i64| {
                (start as f64 + by as f64 * at as f64 / count as f64).round() as usize
            };
            (along(from.0, rows), along(from.1, steps))
        })
        .collect()
}

#[cfg(test)]
mod erase_tests {
    use super::super::tests::{app, find_on};
    use super::*;

    /// With ERASE lit, a click on the grid takes a hit away and never adds one, as ERASE and
    /// a lit step do on the device.
    #[test]
    fn erase_on_the_grid_only_takes_hits_away() {
        let mut app = app();
        let cells = find_on(&mut app, Tab::Grid, |spot| {
            matches!(spot, Spot::Cells { .. })
        });
        let [x, y, w, h] = cells.rect;
        let steps = app.os_view().grid.steps as f32;
        let (row_y, step_w) = (y + h / 16.0 * 5.5, w / steps);
        let pad = app.bank * PADS_PER_BANK + 5;
        if !app.has_hit(pad, 2, None) {
            app.os_press(cells, (x + step_w * 2.5, row_y));
            app.os_release(cells);
        }
        assert!(app.has_hit(pad, 2, None));
        app.press(Key::Erase);
        app.os_press(cells, (x + step_w * 2.5, row_y));
        app.os_release(cells);
        assert!(!app.has_hit(pad, 2, None), "the hit is erased");
        app.os_press(cells, (x + step_w * 2.5, row_y));
        app.os_release(cells);
        assert!(!app.has_hit(pad, 2, None), "and not put back");
    }

    /// A quick swipe along a row lights every step it crosses, even when the pointer jumps
    /// several cells between two moves.
    #[test]
    fn a_swipe_along_a_row_paints_every_step_it_crosses() {
        let mut app = app();
        let cells = find_on(&mut app, Tab::Grid, |spot| {
            matches!(spot, Spot::Cells { .. })
        });
        let [x, y, w, h] = cells.rect;
        let steps = app.os_view().grid.steps;
        let (row_y, step_w) = (y + h / 16.0 * 7.5, w / steps as f32);
        let pad = app.bank * PADS_PER_BANK + 7;
        app.sequence_mut_for_test().tracks[0].events.clear();
        app.os_press(cells, (x + step_w * 0.5, row_y));
        for at in [3.5, 7.5, 15.5] {
            app.os_drag(cells, (x + step_w * at, row_y), (step_w * (at - 0.5), 0.0));
        }
        app.os_release(cells);
        for step in 0..16 {
            assert!(app.has_hit(pad, step, None), "step {step} is lit");
        }
        assert_eq!(cells_between((0, 0), (2, 4)).len(), 4);
    }

    /// A tap anywhere in a step's column of the Strength lane sets that hit, high or low,
    /// on the stem or beside it, and the line under the page says how strong.
    #[test]
    fn a_tap_anywhere_in_a_column_sets_its_strength_and_says_it() {
        let mut app = app();
        let events = &mut app.sequence_mut_for_test().tracks[0].events;
        events.clear();
        events.push(Event {
            tick: 2 * STEP,
            pad: 0,
            velocity: 100,
            tune: 0,
            length: STEP,
            chance: 100,
            ratchet: 1,
            shape: Default::default(),
        });
        app.select(0);
        let lane = find_on(&mut app, Tab::Grid, |spot| {
            matches!(spot, Spot::Lane { .. })
        });
        let [x, _, w, _] = lane.rect;
        let step_w = w / app.os_view().grid.steps as f32;
        let (floor, room) = (lane.rect[1] + lane.rect[3] - 2.0, lane.rect[3] - 20.0);
        // Near the column's left edge, well off the stem, at 40% of the way up.
        app.os_press(lane, (x + step_w * 2.1, floor - room * 0.4));
        app.os_release(lane);
        let velocity = app.sequence().tracks[0].events[0].velocity;
        assert!((49..=53).contains(&velocity), "{velocity}");
        let percent = (f32::from(velocity) / 127.0 * 100.0).round();
        assert_eq!(app.os_view().hint, format!("Strength {percent}%"));
        // A column with no hit of the pad says so, and changes nothing.
        app.os_press(lane, (x + step_w * 5.5, floor - room * 0.9));
        assert!(app.os_view().hint.contains("no hit on this step"));
        assert_eq!(app.sequence().tracks[0].events[0].velocity, velocity);
    }
}
