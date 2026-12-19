//! Pages whose three knobs have more than one job. Everywhere it is the same: SELECT turns to a
//! row, the three knobs set that row, and a push does what the row is for, the way the PAD page
//! always worked. Values the touch screen's Program cards also hold are read and set through
//! those cards, so the device and the touch screen never disagree on a name or a range.

use super::pages::{PAD_PAGES, choice, dial, percent, share_of};
use super::{App, PADS_PER_BANK, PPQ, Screen};
use crate::project::model::{ECHO_TIMES, Length};
use crate::screen::Dial;
use crate::screen::os::{GridTool, NOTE_LENGTHS as LENGTHS, length_words};

/// The rows of the CHOP page, and what a push does on each.
pub(super) const CHOP_ROWS: [(&str, &str); 4] = [
    ("Chop", "Pads play slices. Push SELECT: put on pads"),
    ("Trim", "Push SELECT to hear it"),
    (
        "New sound",
        "Push SELECT to keep it as it sounds, then pick a pad",
    ),
    ("Cut", "Push SELECT to cut here, or to take the cut away"),
];
/// The rows of the MASTER page.
pub(super) const MASTER_ROWS: [(&str, &str); 3] = [
    ("Live", "Filter, echo and crunch on everything"),
    ("Moves", "Knob moves recorded with KNOB REC"),
    ("Echo", "How far apart the echoes are"),
];
/// The rows of the NOTES page.
pub(super) const NOTES_ROWS: [(&str, &str); 2] = [
    ("Notes", "Scale, key, octave"),
    ("Play", "Chords, arpeggio, repeat"),
];
/// The PAD page's last row, after the six the touch screen also shows as cards.
pub(super) const FEEL: (&str, &str) = ("Feel", "Start, Dynamics, Hits");

/// The touch screen's Notes and Timing cards, after the pad's own and its Pitch card.
const NOTES_CARD: usize = PAD_PAGES.len() + 1;
const TIMING_CARD: usize = PAD_PAGES.len() + 2;
/// How far the Fine knob moves a cut either side, as a share of the whole sound.
const FINE: f32 = 0.04;

/// What each knob is on a row made of Program card values: its name, card and place.
type Mapped = [(&'static str, usize, usize); 3];

const NOTES_KNOBS: Mapped = [
    ("Scale", NOTES_CARD, 0),
    ("Key", NOTES_CARD, 1),
    ("Octave", NOTES_CARD, 4),
];
const PLAY_KNOBS: Mapped = [
    ("Chords", NOTES_CARD, 2),
    ("Arpeggio", NOTES_CARD, 3),
    ("Repeat", TIMING_CARD, 0),
];
const FEEL_KNOBS: Mapped = [("Start", 0, 3), ("Dynamics", 1, 3), ("Hits", 5, 3)];
const REPEAT_KNOBS: [(&str, usize, usize); 2] =
    [("Rate", TIMING_CARD, 0), ("Let go", TIMING_CARD, 1)];

/// Whether a way of chopping is into equal parts, by a count.
fn by_count(way: usize) -> bool {
    (1..=5).contains(&way)
}

/// A touch-screen value in a knob's room: triplets as "1/16T"; the Arpeggio's wait for
/// REPEAT is said on the NOTES hint instead.
fn knob_words(value: &str) -> String {
    value.replace(" triplet", "T").replace(" (on REPEAT)", "")
}

/// A way of chopping as the Parts knob names it.
fn way_name(way: usize) -> String {
    match super::pages::PARTS[way.min(super::pages::PARTS.len() - 1)] {
        0 => "Hits".to_owned(),
        super::pages::BY_BEAT => "Beats".to_owned(),
        super::pages::BY_BAR => "Bars".to_owned(),
        parts => parts.to_string(),
    }
}

/// How a way of chopping cuts, in words: "into 8 parts", "at the hits".
pub(super) fn way_words(way: usize) -> String {
    match super::pages::PARTS[way.min(super::pages::PARTS.len() - 1)] {
        0 => "at the hits".to_owned(),
        super::pages::BY_BEAT => "by the beat".to_owned(),
        super::pages::BY_BAR => "by the bar".to_owned(),
        parts => format!("into {parts} slices"),
    }
}

fn on_off(name: &'static str, on: bool) -> Dial {
    dial(name, if on { "On" } else { "Off" }, f64::from(u8::from(on)))
}

impl App {
    /// Opens a page of the device's own, unless the touch screen is up and shows it already.
    pub(super) fn open_own(&mut self, screen: Screen) {
        if self.os.is_none() {
            self.screen = screen;
            self.row = 0;
        }
    }

    /// Leaves a page whose key was just turned off.
    pub(super) fn leave(&mut self, screen: Screen) {
        if self.screen == screen {
            self.screen = Screen::Home;
            self.row = 0;
        }
    }

    /// SHIFT + COPY: the sequence twice as long, playing what was there twice.
    pub(super) fn double(&mut self) {
        match self.sequence().length {
            Length::Bars(bars) if bars <= 32 => self.grid_tool(GridTool::Double),
            Length::Bars(_) => self.say("It is as long as it can be"),
            Length::Free(_) => self.say("Give the sequence a length in bars first"),
        }
    }

    /// Rows SELECT turns through on pages that have them, by name and what they hold.
    pub(super) fn rows_here(&self) -> Option<&'static [(&'static str, &'static str)]> {
        match self.screen {
            Screen::Chop => Some(&CHOP_ROWS),
            Screen::Master => Some(&MASTER_ROWS),
            Screen::Notes => Some(&NOTES_ROWS),
            _ => None,
        }
    }

    /// The rows, named on the screen's hint line, and the one SELECT is on.
    pub(super) fn rows_shown(&self) -> Option<(Vec<String>, usize)> {
        // PAD and NOTES show their rows as the body already.
        if self.screen == Screen::Notes {
            return None;
        }
        let names: Vec<String> = self
            .rows_here()?
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        let at = self.row.min(names.len() - 1);
        Some((names, at))
    }

    /// The name of the row the knobs set, on a page with rows.
    #[cfg(test)]
    pub(super) fn row_name(&self) -> Option<&'static str> {
        let rows = self.rows_here()?;
        rows.get(self.row.min(rows.len() - 1))
            .map(|(name, _)| *name)
    }

    /// Three knobs made from values of the touch screen's Program cards.
    fn mapped(&self, knobs: &[(&'static str, usize, usize)]) -> Vec<Dial> {
        let cards = self.os_cards();
        knobs
            .iter()
            .map(|(name, card, index)| {
                match cards.get(*card).and_then(|card| card.controls.get(*index)) {
                    Some(control) if control.live => {
                        dial(name, knob_words(&control.value), f64::from(control.share))
                    }
                    _ => dial(name, "-", 0.0),
                }
            })
            .collect()
    }

    fn three(&self, knobs: &Mapped) -> [Dial; 3] {
        let mut dials = self.mapped(knobs).into_iter();
        [(); 3].map(|_| dials.next().unwrap_or_else(|| dial("", "", 0.0)))
    }

    /// An arpeggio is chosen, but it only plays while REPEAT is on.
    pub(super) fn arp_waits(&self) -> bool {
        self.os_cards()
            .get(NOTES_CARD)
            .and_then(|card| card.controls.get(3))
            .is_some_and(|control| control.value.ends_with("(on REPEAT)"))
    }

    pub(super) fn notes_dials(&self) -> [Dial; 3] {
        if self.row == 0 {
            self.three(&NOTES_KNOBS)
        } else {
            self.three(&PLAY_KNOBS)
        }
    }

    pub(super) fn set_notes_dial(&mut self, index: usize, share: f64) {
        let (_, card, at) = if self.row == 0 {
            NOTES_KNOBS[index.min(2)]
        } else {
            PLAY_KNOBS[index.min(2)]
        };
        self.set_card(card, at, share);
    }

    pub(super) fn feel_dials(&self) -> [Dial; 3] {
        self.three(&FEEL_KNOBS)
    }

    pub(super) fn set_feel_dial(&mut self, index: usize, share: f64) {
        let (_, card, at) = FEEL_KNOBS[index.min(2)];
        self.set_card(card, at, share);
    }

    pub(super) fn repeat_dials(&self) -> [Dial; 3] {
        let mut dials = self.mapped(&REPEAT_KNOBS).into_iter();
        let swing = self.sequence().swing;
        [
            dials.next().unwrap_or_else(|| dial("Rate", "-", 0.0)),
            dials.next().unwrap_or_else(|| dial("Let go", "-", 0.0)),
            dial(
                "Swing",
                format!("{:.0}%", swing * 100.0),
                (swing - 0.5) * 4.0,
            ),
        ]
    }

    pub(super) fn set_repeat_dial(&mut self, index: usize, share: f64) {
        match index {
            0 | 1 => {
                let (_, card, at) = REPEAT_KNOBS[index];
                if index == 0
                    && let Some(rate) = choice(share, super::REPEATS.len() + 1).checked_sub(1)
                {
                    self.kept_repeat = rate;
                }
                self.set_card(card, at, share);
            }
            _ => {
                let swing = 0.5 + (share * 25.0).round() / 100.0;
                self.edit_sequence("swing", |one| one.swing = swing);
            }
        }
    }

    // ---------- CHOP ----------

    /// The whole sound's length in frames, never 0.
    fn sound_frames(&self) -> u64 {
        self.selection
            .sound_of(&self.project)
            .map_or(1, |one| one.frames.max(1))
    }

    /// Where a cut by hand would go, as a share of the whole sound.
    pub(super) fn cut_share(&self) -> f32 {
        let (rough, fine) = self.cut_at;
        (rough + (fine - 0.5) * 2.0 * FINE).clamp(0.0, 1.0)
    }

    /// The cuts inside the part that plays, as shares of the whole sound.
    fn inner_cuts(&self) -> Vec<f32> {
        let length = self.sound_frames() as f32;
        self.cuts()
            .iter()
            .skip(1)
            .map(|(start, _)| *start as f32 / length)
            .collect()
    }

    pub(super) fn chop_dials(&self) -> [Dial; 3] {
        let layer = self.selection.layer_of(&self.project);
        let rate = self
            .selection
            .sound_of(&self.project)
            .map_or(1, |one| one.rate.max(1));
        let length = self.sound_frames();
        let time = |frame: u64| format!("{:.2}", frame as f64 / f64::from(rate));
        let Some(layer) = layer else {
            let names = match self.row {
                0 => ["Slices", "Sensitivity", "Slice"],
                1 => ["Start", "End", "Snap"],
                2 => ["Reverse", "Normalise", "Gain"],
                _ => ["Place", "Fine", "Cuts"],
            };
            return names.map(|name| dial(name, "-", 0.0));
        };
        match self.row {
            1 => [
                dial(
                    "Start",
                    time(layer.start),
                    layer.start as f64 / length as f64,
                ),
                dial("End", time(layer.end), layer.end as f64 / length as f64),
                on_off("Snap", self.snap),
            ],
            0 => {
                let parts = match self.chop_way_asked() {
                    Some(way) => format!("{}?", way_name(way)),
                    None if self.marks.is_some() => "By hand".to_owned(),
                    None => way_name(self.parts),
                };
                // Cuts by hand win: how sensitive the hits are means nothing then.
                let sense = if self.marks.is_some() {
                    dial("Sensitivity", "-", self.sense.into())
                } else {
                    dial("Sensitivity", percent(self.sense), self.sense.into())
                };
                let count = self.cuts().len().max(1);
                let at = self.part_at.min(count - 1);
                [
                    dial(
                        "Slices",
                        parts,
                        share_of(self.parts, super::pages::PARTS.len()),
                    ),
                    sense,
                    dial(
                        "Slice",
                        format!("{} of {count}", at + 1),
                        share_of(at, count),
                    ),
                ]
            }
            2 => [
                on_off("Reverse", layer.reverse),
                on_off("Normalise", layer.normalize),
                dial("Gain", percent(layer.gain), f64::from(layer.gain) / 2.0),
            ],
            _ => {
                let (rough, fine) = self.cut_at;
                let at = self.cut_share();
                let seconds = f64::from(at) * length as f64 / f64::from(rate);
                let cuts = self.inner_cuts();
                let near = cuts
                    .iter()
                    .position(|cut| (cut - at).abs() < 0.002)
                    .map_or_else(
                        || format!("{}", cuts.len()),
                        |one| format!("On {}", one + 1),
                    );
                [
                    dial("Place", format!("{seconds:.2}"), rough.into()),
                    dial(
                        "Fine",
                        format!("{:+.0}%", (fine - 0.5) * 200.0),
                        fine.into(),
                    ),
                    dial("Cuts", near, share_of(0, 2)),
                ]
            }
        }
    }

    pub(super) fn set_chop_dial(&mut self, index: usize, share: f64) {
        match (self.row, index) {
            (1, 0 | 1) => {
                // Snap pulls the trims to the beats, as it does on the touch screen.
                self.trim_snapped(index == 1, share as f32);
            }
            (1, _) => self.snap = share > 0.5,
            (0, 0) => {
                // Each way has as much of the knob's turn as the next.
                let count = super::pages::PARTS.len();
                let mut way = ((share * count as f64).floor() as usize).min(count - 1);
                // The first click on from the hits lands on 8 parts, the usual; 2 and 4 are
                // a click back from there.
                if !self.pending.counted && self.parts == 0 && way == 1 {
                    way = super::pages::FIRST_COUNT;
                }
                self.choose_chop_way(way, false);
            }
            (0, 1) => {
                self.sense = (share as f32 * 20.0).round() / 20.0;
                self.part_at = 0;
            }
            (0, _) => {
                let count = self.cuts().len().max(1);
                let at = choice(share, count);
                if at != self.part_at || count == 1 {
                    self.part_at = at;
                    self.hear_part_number(at);
                }
            }
            (2, 0) => {
                let on = share > 0.5;
                self.edit_layer("reverse", |layer| layer.reverse = on);
            }
            (2, 1) => {
                let on = share > 0.5;
                self.edit_layer("normalise", |layer| layer.normalize = on);
            }
            (2, _) => self.edit_layer("gain", |layer| layer.gain = share as f32 * 2.0),
            (_, 0) => self.cut_at.0 = share as f32,
            (_, 1) => self.cut_at.1 = share as f32,
            (_, _) => {
                // Turning it jumps from cut to cut, to move or take one away.
                let cuts = self.inner_cuts();
                if !cuts.is_empty() {
                    let at = cuts[choice(share, cuts.len())];
                    self.cut_at = (at, 0.5);
                }
            }
        }
        self.changed = true;
    }

    /// The way of chopping asked for over cuts made by hand, while the question stands.
    pub(super) fn chop_way_asked(&self) -> Option<usize> {
        let (way, at) = self.pending.chop_way?;
        (self.marks.is_some() && at.elapsed() < std::time::Duration::from_secs(20)).then_some(way)
    }

    /// A way of chopping, from the Parts knob or the touch screen's keys. Cuts made by hand
    /// are never thrown away by a stray turn: the first asks, and a push (or the same key
    /// again) replaces them.
    pub(super) fn choose_chop_way(&mut self, way: usize, sure: bool) {
        let asked = self.chop_way_asked();
        if self.marks.is_some() && !sure {
            let cuts = self.cuts().len().saturating_sub(1);
            self.pending.chop_way = Some((way, std::time::Instant::now()));
            if asked.is_none() {
                self.say(format!(
                    "Your {cuts} cuts by hand stay. Push SELECT to chop {} instead",
                    way_words(way)
                ));
            }
            return;
        }
        let replaced = self.marks.is_some();
        self.pending.chop_way = None;
        self.pending.counted |= by_count(way);
        self.parts = way;
        self.marks = None;
        self.part_at = 0;
        if replaced {
            self.say(format!("Chopped {} in place of your cuts", way_words(way)));
        }
    }

    /// On CHOP the pads play the parts of the sound being chopped, pad 1 the first, and pick
    /// no other pad. SHIFT + pad picks another sound to chop.
    pub(super) fn chop_pads(&self) -> bool {
        self.screen == Screen::Chop
            && !self.shift
            && self.placing.is_none()
            && !(self.copy || self.erase || self.mute || self.soloing || self.xy || self.levels)
            && self.scale.is_none()
            && self.selection.layer_of(&self.project).is_some()
    }

    /// A pad pressed on CHOP: its part plays, and the Part knob follows.
    pub(super) fn hear_part_pad(&mut self, pad: usize) {
        if pad < self.cuts().len() {
            self.part_at = pad;
            self.hear_part_number(pad);
        }
    }

    /// On CHOP, the pads with a part light in the sound's colour, the one last heard brightest.
    pub(super) fn chop_pad_light(&self, pad: usize) -> Option<(u8, f32)> {
        if !self.chop_pads() {
            return None;
        }
        let color = self.pad().map_or(3, |one| one.color);
        let count = self.cuts().len();
        Some(match pad {
            _ if pad >= count => (color, 0.0),
            _ if pad == self.part_at.min(count - 1) => (color, 0.9),
            _ => (color, 0.35),
        })
    }

    /// Plays one part of the chopped sound.
    fn hear_part_number(&mut self, part: usize) {
        let length = self.sound_frames() as f32;
        if let Some((start, end)) = self.cuts().get(part).copied() {
            self.hear_part((start + end) as f32 / 2.0 / length);
        }
    }

    /// Cuts the sound where the Place and Fine knobs point, or takes away the cut there.
    fn toggle_cut(&mut self) {
        let share = self.cut_share();
        let Some((_, frame, shortest)) = self.frame_at(share) else {
            return;
        };
        let near = self
            .cuts()
            .iter()
            .skip(1)
            .position(|(start, _)| (*start as u64).abs_diff(frame) < shortest);
        match near {
            Some(index) => {
                self.remove_cut(index);
                self.say("Cut taken away");
            }
            None => {
                let before = self.cuts().len();
                self.add_cut(share);
                if self.cuts().len() > before {
                    self.say(format!("Cut: {} slices", self.cuts().len()));
                } else {
                    self.say("Too near the edge or another cut");
                }
            }
        }
    }

    /// The push on the CHOP page: what its row is for.
    pub(super) fn push_chop(&mut self) {
        match self.row {
            0 if self.chop_way_asked().is_some() => {
                if let Some(way) = self.chop_way_asked() {
                    self.choose_chop_way(way, true);
                }
            }
            0 => self.send_parts(),
            1 => self.preview(),
            2 => self.keep_edit(),
            _ => self.toggle_cut(),
        }
    }

    /// What the CHOP wave marks: the part playing, or on the Cut row where a cut would go.
    pub(super) fn chop_marker(&self) -> Option<f32> {
        if self.row == 3 && self.selection.layer_of(&self.project).is_some() {
            Some(self.cut_share())
        } else {
            self.play_share()
        }
    }

    // ---------- MASTER ----------

    pub(super) fn master_row_dials(&self) -> [Dial; 3] {
        if self.row == 0 {
            return self.master_dials();
        }
        if self.row == 2 {
            let at = usize::from(self.project.mix.echo_time).min(ECHO_TIMES.len() - 1);
            return [
                dial("Time", ECHO_TIMES[at].0, share_of(at, ECHO_TIMES.len())),
                dial("", "", 0.0),
                dial("", "", 0.0),
            ];
        }
        let moves = &self.sequence().moves;
        ["Filter", "Echo", "Crunch"]
            .into_iter()
            .enumerate()
            .map(|(knob, name)| {
                let count = moves
                    .iter()
                    .filter(|one| usize::from(one.knob) == knob)
                    .count();
                match count {
                    0 => dial(name, "None", 0.0),
                    count => dial(name, format!("{count} moves"), 1.0),
                }
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap_or_else(|_| ["Filter", "Echo", "Crunch"].map(|name| dial(name, "-", 0.0)))
    }

    pub(super) fn set_master_row_dial(&mut self, index: usize, share: f64) {
        if self.row == 0 {
            return self.turn_master(index, share);
        }
        if self.row == 2 {
            if index == 0 {
                self.set_echo_time(choice(share, ECHO_TIMES.len()) as u8);
            } else {
                // The other two knobs have no name on this row, so no value to pop up.
                self.popup = None;
            }
            return;
        }
        // Turned all the way down, a knob's recorded moves are gone; UNDO brings them back.
        if share < 0.05 {
            let knob = index.min(2);
            let had = self
                .sequence()
                .moves
                .iter()
                .any(|one| usize::from(one.knob) == knob);
            if had {
                self.edit_sequence("moves", |one| {
                    one.moves.retain(|old| usize::from(old.knob) != knob)
                });
                self.say(format!(
                    "{} moves cleared",
                    ["Filter", "Echo", "Crunch"][knob]
                ));
            }
        }
    }

    pub(super) fn push_master(&mut self) {
        if self.row == 1 && !self.sequence().moves.is_empty() {
            self.edit_sequence("moves", |one| one.moves.clear());
            self.say("Knob moves cleared");
        }
    }

    // ---------- STEPS ----------

    /// SHIFT + push on STEPS: the selected pad's hits move onto SNAP's grid.
    pub(super) fn snap_hits(&mut self) {
        if self.grid == 0 {
            return self.say("Press SNAP to choose a grid first");
        }
        self.grid_tool(GridTool::FixTiming);
    }

    // ---------- SAMPLE ----------

    /// Where SAMPLE records from: one of the inputs, by name, or last the device itself.
    pub(super) fn source_dial(&self) -> Dial {
        let inputs = self.inputs.clone().unwrap_or_default();
        let count = inputs.len().max(1) + 1;
        let at = if self.sample_self {
            count - 1
        } else {
            self.input_name
                .as_ref()
                .and_then(|name| inputs.iter().position(|one| one == name))
                .unwrap_or(0)
        };
        let name = match inputs.get(at) {
            _ if self.sample_self => "Device".to_owned(),
            Some(input) => input.clone(),
            None => "Mic".to_owned(),
        };
        dial("From", name, share_of(at, count))
    }

    pub(super) fn set_from(&mut self, share: f64) {
        let inputs = self.input_names();
        let count = inputs.len().max(1) + 1;
        let at = choice(share, count);
        self.sample_self = at == count - 1;
        if !self.sample_self {
            self.input_name = inputs.get(at).cloned();
        }
    }

    // ---------- STEPS with NOTES on ----------

    /// The step under SELECT as a note: which, how long, how hard.
    pub(super) fn note_step_dials(&self) -> [Dial; 3] {
        let Some(step) = self.step() else {
            return ["Note", "Length", "Strength"].map(|name| dial(name, "-", 0.0));
        };
        let sixteenths = (step.length / (PPQ / 4)).max(1);
        let at = LENGTHS
            .iter()
            .position(|one| *one >= sixteenths)
            .unwrap_or(LENGTHS.len() - 1);
        [
            dial(
                "Note",
                super::note_name(step.tune),
                (f64::from(step.tune) + 24.0) / 48.0,
            ),
            dial(
                "Length",
                length_words(sixteenths),
                share_of(at, LENGTHS.len()),
            ),
            dial(
                "Strength",
                step.velocity.to_string(),
                f64::from(step.velocity) / 127.0,
            ),
        ]
    }

    pub(super) fn set_note_step_dial(&mut self, index: usize, share: f64) {
        match index {
            0 => {
                let tune = (share * 48.0 - 24.0).round() as i8;
                self.edit_step(|step| step.tune = tune);
                if let Some(step) = self.step().copied() {
                    let key = self.selection.pad % PADS_PER_BANK;
                    // The note heard before goes, so turning never stacks up held notes.
                    self.release_pad(key);
                    self.play_tune(key, step.tune, step.velocity);
                }
            }
            1 => {
                let length = LENGTHS[choice(share, LENGTHS.len())] * (PPQ / 4);
                self.edit_step(|step| step.length = length);
            }
            _ => self.edit_step(|step| step.velocity = (share * 127.0).round().max(1.0) as u8),
        }
    }

    /// How many steps a knob has from one end to the other, for the arrow keys.
    pub(super) fn dial_steps(&self, name: &str) -> Option<f64> {
        let count = |card: usize, index: usize| {
            self.os_cards()
                .get(card)
                .and_then(|card| card.controls.get(index))
                .map(|control| control.options.len().max(2) as f64 - 1.0)
        };
        match name {
            "Scale" => count(NOTES_CARD, 0),
            "Key" => count(NOTES_CARD, 1),
            "Octave" => count(NOTES_CARD, 4),
            "Chords" => count(NOTES_CARD, 2),
            "Arpeggio" => count(NOTES_CARD, 3),
            "Repeat" | "Rate" => count(TIMING_CARD, 0),
            "Let go" | "Start" | "Hits" | "Snap" | "Reverse" | "Normalise" => Some(1.0),
            "Dynamics" | "Sensitivity" => Some(20.0),
            "Slice" => Some(self.cuts().len().max(2) as f64 - 1.0),
            "Cuts" => Some(self.inner_cuts().len().max(2) as f64 - 1.0),
            "From" => Some(
                self.inputs
                    .as_ref()
                    .map_or(1.0, |all| all.len().max(1) as f64),
            ),
            "Note" => Some(48.0),
            "Length" => Some(LENGTHS.len() as f64 - 1.0),
            "Place" => Some(100.0),
            "Fine" => Some(50.0),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Key;

    /// A fresh project: the starter kit on bank A, pad 1 selected.
    fn app_with_sound() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-rows-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let wake: crate::app::worker::Wake = std::sync::Arc::new(|| {});
        App::new(&home, None, 48_000, &wake)
    }

    #[test]
    fn notes_opens_its_page_and_comes_back_on_the_same_scale() {
        let mut app = app_with_sound();
        app.press(Key::Notes);
        assert_eq!(app.screen, Screen::Notes);
        assert_eq!(app.scale, Some(0));
        // Scale is a knob: any of them is one turn away, and back again.
        app.set_dial(0, 1.0);
        let last = app.scale;
        assert!(last.is_some_and(|scale| scale > 3));
        app.set_dial(1, share_of(2, 12)); // Key: D
        assert_eq!(app.root, 2);
        app.press(Key::Notes);
        assert_eq!(app.scale, None);
        assert_eq!(app.screen, Screen::Home);
        app.press(Key::Notes);
        assert_eq!(app.scale, last);
    }

    #[test]
    fn the_play_row_sets_chords_and_arpeggio() {
        let mut app = app_with_sound();
        app.press(Key::Notes);
        app.turn_select(1);
        assert_eq!(app.row_name(), Some("Play"));
        let names: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
        assert_eq!(names, ["Chords", "Arpeggio", "Repeat"]);
        app.set_dial(0, 1.0);
        assert_eq!(app.chords, 3);
    }

    #[test]
    fn repeat_reaches_every_speed_and_remembers_it() {
        let mut app = app_with_sound();
        app.press(Key::Repeat);
        assert_eq!(app.screen, Screen::Repeat);
        assert_eq!(app.repeat, Some(3));
        for rate in 0..super::super::REPEATS.len() {
            app.set_dial(0, share_of(rate + 1, super::super::REPEATS.len() + 1));
            assert_eq!(app.repeat, Some(rate));
        }
        app.set_dial(1, 1.0);
        assert!(app.latch);
        app.press(Key::Repeat);
        assert_eq!(app.repeat, None);
        assert!(!app.latch);
        app.press(Key::Repeat);
        assert_eq!(app.repeat, Some(super::super::REPEATS.len() - 1));
    }

    #[test]
    fn repeat_held_while_playing_is_momentary_and_a_tap_stays_on() {
        let mut app = app_with_sound();
        // Held, pads played, let go: off again, like NOTE REPEAT.
        app.press(Key::Repeat);
        app.press_pad(0, 100);
        app.release_pad(0);
        app.let_go(Key::Repeat);
        assert_eq!(app.repeat, None);
        assert_ne!(app.screen, Screen::Repeat);
        // Pressed and let go alone: it stays on until pressed again.
        app.press(Key::Repeat);
        app.let_go(Key::Repeat);
        assert!(app.repeat.is_some());
        app.press_pad(0, 100);
        app.release_pad(0);
        assert!(app.repeat.is_some());
        app.press(Key::Repeat);
        app.let_go(Key::Repeat);
        assert_eq!(app.repeat, None);
        // LATCH keeps it on when REPEAT is let go.
        app.press(Key::Repeat);
        app.set_dial(1, 1.0);
        assert!(app.latch);
        app.press_pad(0, 100);
        app.release_pad(0);
        app.let_go(Key::Repeat);
        assert!(app.repeat.is_some());
    }

    #[test]
    fn the_feel_row_sets_start_dynamics_and_hits() {
        let mut app = app_with_sound();
        app.press(Key::Open(Screen::Pad));
        app.turn_select(10);
        assert_eq!(app.row, PAD_PAGES.len());
        app.set_dial(0, 1.0);
        app.set_dial(1, 0.5);
        assert!(app.pad().unwrap().snap);
        assert!((app.pad().unwrap().dynamics - 0.5).abs() < 0.01);
        let names: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
        assert_eq!(names, ["Start", "Dynamics", "Hits"]);
    }

    #[test]
    fn chop_rows_reverse_and_normalise() {
        let mut app = app_with_sound();
        app.press(Key::Open(Screen::Chop));
        assert_eq!(app.row_name(), Some("Chop"));
        app.turn_select(2);
        assert_eq!(app.row_name(), Some("New sound"));
        app.set_dial(0, 1.0);
        assert!(app.selection.layer_of(&app.project).unwrap().reverse);
        app.set_dial(1, 0.0);
        assert!(!app.selection.layer_of(&app.project).unwrap().normalize);
        app.turn_select(5);
        assert_eq!(app.row_name(), Some("Cut"));
    }

    #[test]
    fn master_moves_clear_one_knob_at_a_time() {
        let mut app = app_with_sound();
        app.edit_sequence("moves", |one| {
            for knob in 0..3 {
                one.moves.push(crate::project::model::Move {
                    tick: 0,
                    knob,
                    value: 0.5,
                });
            }
        });
        app.shift = true;
        app.press(Key::Open(Screen::Mix));
        assert_eq!(app.screen, Screen::Master);
        app.turn_select(1);
        assert_eq!(app.row_name(), Some("Moves"));
        app.set_dial(1, 0.0);
        let left: Vec<_> = app.sequence().moves.iter().map(|one| one.knob).collect();
        assert_eq!(left, [0, 2]);
        app.push_select();
        assert!(app.sequence().moves.is_empty());
    }

    #[test]
    fn erase_then_a_push_removes_a_sound_and_undo_brings_it_back() {
        let mut app = app_with_sound();
        let count = app.project.sounds.len();
        app.press(Key::Open(Screen::Sounds));
        app.turn_select(1);
        app.press(Key::Erase);
        // A sound on a pad: the first push names the pad, the second removes it.
        app.push_select();
        assert_eq!(app.project.sounds.len(), count);
        assert!(app.page().hint.contains("is on A"), "{}", app.page().hint);
        app.push_select();
        assert_eq!(app.project.sounds.len(), count - 1);
        assert!(
            app.page().hint.contains("taken off A"),
            "{}",
            app.page().hint
        );
        // ERASE stays on, as it does for pads; on the Library it removes nothing.
        assert!(app.erase);
        app.press(Key::Undo);
        assert_eq!(app.project.sounds.len(), count);
    }

    #[test]
    fn shift_copy_doubles_the_sequence() {
        let mut app = app_with_sound();
        app.edit_sequence("bars", |one| one.length = Length::Bars(1));
        app.press(Key::Shift);
        app.press(Key::Copy);
        assert_eq!(app.sequence().length, Length::Bars(2));
        assert!(!app.copy);
    }

    #[test]
    fn steps_with_notes_on_set_the_note_and_its_length() {
        let mut app = app_with_sound();
        app.press(Key::Notes);
        app.press(Key::Open(Screen::Steps));
        app.push_select();
        let names: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
        assert_eq!(names, ["Note", "Length", "Strength"]);
        app.set_dial(0, (7.0 + 24.0) / 48.0);
        app.set_dial(1, 1.0);
        let step = *app.step().unwrap();
        assert_eq!(step.tune, 7);
        assert_eq!(step.length, 16 * (PPQ / 4));
    }

    #[test]
    fn chop_knob_names_are_the_ones_for_the_row() {
        let mut app = app_with_sound();
        app.press(Key::Open(Screen::Chop));
        for (row, names) in [
            ["Slices", "Sensitivity", "Slice"],
            ["Start", "End", "Snap"],
            ["Reverse", "Normalise", "Gain"],
            ["Place", "Fine", "Cuts"],
        ]
        .into_iter()
        .enumerate()
        {
            app.row = row;
            let shown: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
            assert_eq!(shown, names);
            // Start, End, Slices and Gain step as they always did.
            for name in names
                .into_iter()
                .filter(|name| !["Start", "End", "Slices", "Gain"].contains(name))
            {
                assert!(app.dial_steps(name).is_some(), "{name}");
            }
        }
    }

    #[test]
    fn master_has_a_row_for_the_echo_time() {
        let mut app = app_with_sound();
        app.press(Key::Shift);
        app.press(Key::Open(Screen::Mix));
        assert_eq!(app.screen, Screen::Master);
        app.turn_select(2);
        assert_eq!(app.row_name(), Some("Echo"));
        assert_eq!(app.dials()[0].name, "Time");
        app.set_dial(0, 1.0);
        assert_eq!(app.project.mix.echo_time, 2);
        assert_eq!(app.dials()[0].value, "1/4");
    }

    #[test]
    fn shift_and_select_on_steps_snap_the_pads_hits() {
        let mut app = app_with_sound();
        app.press(Key::Open(Screen::Steps));
        // A hit a little late, as played by hand.
        let pad = app.selection.pad as u8;
        app.sequence_mut_for_test().tracks[0]
            .events
            .push(crate::project::model::Event {
                tick: 7,
                pad,
                velocity: 100,
                tune: 0,
                length: PPQ / 4,
                chance: 100,
                ratchet: 1,
                shape: Default::default(),
            });
        app.grid = 0;
        app.set_shift(true);
        app.push_select();
        assert!(
            app.sequence().tracks[0]
                .events
                .iter()
                .any(|one| one.tick == 7),
            "no grid, no move"
        );
        app.grid = PPQ / 4;
        app.push_select();
        let ticks: Vec<_> = app.sequence().tracks[0]
            .events
            .iter()
            .map(|one| one.tick)
            .collect();
        assert!(ticks.contains(&0) && !ticks.contains(&7), "{ticks:?}");
    }
}
