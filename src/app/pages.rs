//! What each screen shows, and what its three knobs, the Select knob and clicks do.

use std::sync::Arc;

use super::library::QUIETEST;
use super::{App, Key, Recording, Screen};
use crate::audio::engine::Command;
use crate::audio::master::Master;
use crate::media::chop;
use crate::project::model::{
    Effect, EffectKind, Layer, LayerPick, Length, MAX_INSERTS, Origin, PADS, PADS_PER_BANK, PPQ,
    Pad, PadMode, SequenceId, SongStep, Stretch,
};
use crate::screen::{Body, Dial, Page, Spot, Strip};

const BARS: usize = 220;
const TAKE_BARS: [u32; 5] = [0, 1, 2, 4, 8];
/// Ways to cut a sound: at its hits, or into equal parts.
const PARTS: [usize; 6] = [0, 2, 4, 8, 16, 32];
/// Time signatures, the common ones first. None has more than sixteen steps a bar.
const METERS: [(u8, u8); 5] = [(4, 4), (3, 4), (6, 8), (7, 8), (2, 4)];
const PAD_PAGES: [(&str, [&str; 3]); 6] = [
    ("Play", ["Mode", "Group", "Warp"]),
    ("Shape", ["Fade in", "Fade out", "Gain"]),
    ("Tone", ["Filter", "Tilt", "Pan"]),
    ("Drive", ["Crunch", "Punch", "Fine"]),
    ("Air", ["Echo", "Chorus", "Space"]),
    ("Layers", ["Layer", "From", "Pick"]),
];

fn dial(name: &'static str, value: impl Into<String>, share: f64) -> Dial {
    Dial {
        name,
        value: value.into(),
        share: share as f32,
    }
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

/// Which of `count` choices a share of a turn stands for.
fn choice(share: f64, count: usize) -> usize {
    (share * (count - 1) as f64).round() as usize
}

fn share_of(index: usize, count: usize) -> f64 {
    index as f64 / (count - 1).max(1) as f64
}

fn neutral(kind: EffectKind) -> f32 {
    if matches!(kind, EffectKind::Filter | EffectKind::Eq) {
        0.5
    } else {
        0.0
    }
}

fn amount(pad: &Pad, kind: EffectKind) -> f32 {
    pad.inserts
        .iter()
        .find(|effect| effect.kind == kind)
        .map_or(neutral(kind), |one| one.amount)
}

impl App {
    // ---------- what the screen shows ----------

    pub fn page(&mut self) -> Page {
        let (title, body, hint) = match self.screen {
            Screen::Home => self.home(),
            Screen::Sounds => (
                "Sounds".into(),
                Body::List {
                    rows: self.sound_rows(),
                    at: self.row,
                },
                "Push SELECT for a pad, SHIFT + SELECT to add a layer",
            ),
            Screen::Sample => self.sample_page(),
            Screen::Projects => {
                let rows = self
                    .projects()
                    .into_iter()
                    .map(|(name, note, _)| (name, note));
                let body = Body::List {
                    rows: rows.collect(),
                    at: self.row,
                };
                (
                    "Projects".into(),
                    body,
                    "Push SELECT to open it. Everything saves itself",
                )
            }
            Screen::Master => (
                "Everything".into(),
                Body::Words {
                    big: "Live effects".into(),
                    small: "Turn the three knobs while it plays".into(),
                },
                "Double-click a knob to turn it off",
            ),
            Screen::Chop => {
                let (cuts, count) = self.cuts_shown();
                let body = match self.wave(true) {
                    Some(peaks) => Body::Wave {
                        peaks,
                        cuts,
                        at: self.play_share(),
                    },
                    None => self.nothing(),
                };
                (
                    format!("Chop into {count}"),
                    body,
                    "Push SELECT to put the parts on pads",
                )
            }
            Screen::Pad => {
                let rows = PAD_PAGES
                    .iter()
                    .map(|(name, values)| ((*name).to_owned(), values.join(", ")))
                    .collect();
                (
                    self.name(),
                    Body::List { rows, at: self.row },
                    "Turn SELECT for more settings",
                )
            }
            Screen::Steps => {
                let per = self.bar_steps();
                let bar = self.row / per;
                let steps = self.step_levels();
                let now = self.playing().then(|| self.step_now());
                let from = bar * per;
                let body = Body::Steps {
                    steps: steps.iter().skip(from).take(per).copied().collect(),
                    at: self.row - from,
                    now: now.and_then(|now| now.checked_sub(from)),
                };
                (
                    format!("{} bar {}", self.name(), bar + 1),
                    body,
                    "The pads are the 16 steps. SHIFT + pad picks a sound",
                )
            }
            Screen::Mix => {
                let from = self.bank * PADS_PER_BANK;
                let strips = self.pads()[from..from + PADS_PER_BANK]
                    .iter()
                    .map(|pad| Strip {
                        level: pad.level,
                        mute: pad.mute,
                        used: !pad.layers.is_empty(),
                    })
                    .collect();
                let at = self.selection.pad - from;
                (
                    self.name(),
                    Body::Strips { strips, at },
                    "Push SELECT to mute it",
                )
            }
            Screen::Song => {
                let mut rows: Vec<_> = self
                    .project
                    .sequences
                    .iter()
                    .map(|one| {
                        let times = self.times(one.id);
                        let note = if times > 0 {
                            format!("{times}x in song")
                        } else {
                            "not in song".into()
                        };
                        (one.name.clone(), note)
                    })
                    .collect();
                rows.push(("New sequence".into(), String::new()));
                rows.push(("Copy this sequence".into(), String::new()));
                (
                    "Song".into(),
                    Body::List { rows, at: self.row },
                    "PLAY plays the song. SHIFT + SONG exports it",
                )
            }
        };
        let hint = match (&self.message, self.recording) {
            (Some((message, _)), _) => message.clone(),
            (_, Recording::Armed) => "Play a pad to start recording".into(),
            (_, Recording::On) => "Recording. Press RECORD to stop, UNDO to take it back".into(),
            _ if self.copy => format!("Press a pad to copy {} to it", self.name()),
            _ if self.soloing => "Press a pad to hear only that one".into(),
            _ if self.mute => "Press the pads to mute".into(),
            _ if self.erase && self.shift => "Press a pad to clear its sound".into(),
            _ if self.erase => "Press a pad to erase its hits".into(),
            _ => hint.into(),
        };
        let bank = char::from(b'A' + self.bank as u8);
        Page {
            title,
            note: format!(
                "{bank}{:02} {:.0}",
                self.selection.pad % PADS_PER_BANK + 1,
                self.sequence().tempo
            ),
            body,
            dials: self.dials(),
            hint,
            light: self.light,
        }
    }

    fn name(&self) -> String {
        self.selection
            .sound_of(&self.project)
            .map_or("Empty pad".into(), |sound| sound.name.clone())
    }

    fn nothing(&self) -> Body {
        Body::Words {
            big: "Nothing here yet".into(),
            small: "Drop a sound on the device".into(),
        }
    }

    fn sample_page(&self) -> (String, Body, &'static str) {
        let from = if self.sample_self {
            "this device"
        } else {
            "the microphone"
        };
        match &self.take {
            Some(take) if take.started => (
                format!("Recording {:.1} s", take.seconds()),
                Body::Wave {
                    peaks: Arc::new(take.peaks(BARS)),
                    cuts: Vec::new(),
                    at: None,
                },
                "Push SELECT to stop",
            ),
            Some(_) => {
                let small = format!("Starts with the first sound from {from}");
                (
                    "Sample".into(),
                    Body::Words {
                        big: "Listening".into(),
                        small,
                    },
                    "Push SELECT to stop",
                )
            }
            None => {
                let small = format!("Records {from} onto the next empty pad");
                (
                    "Sample".into(),
                    Body::Words {
                        big: "Ready".into(),
                        small,
                    },
                    "Push SELECT to start",
                )
            }
        }
    }

    fn home(&mut self) -> (String, Body, &'static str) {
        if let Some(split) = self.splitting_here() {
            let body = Body::Progress {
                label: split.words.clone(),
                share: split.share,
            };
            return (self.name(), body, "Keep playing. Push SELECT to cancel");
        }
        let body = match self.wave(false) {
            Some(peaks) => Body::Wave {
                peaks,
                cuts: Vec::new(),
                at: self.play_share(),
            },
            None => self.nothing(),
        };
        let hint = match self.can_split() {
            Some(_) => "Push SELECT to split it into vocals, drums, bass and music",
            None => "Play the pads, or press RECORD",
        };
        (self.name(), body, hint)
    }

    /// How far into its sound the selected pad has played.
    fn play_share(&self) -> Option<f32> {
        let (pad, since) = self.played?;
        let clip = self.last.get(&(pad, self.selection.layer))?;
        let share = since.elapsed().as_secs_f32() * self.rate as f32 / clip.0.len().max(1) as f32;
        (pad == self.selection.pad && share < 1.0).then_some(share)
    }

    /// The outline of the selected layer, or of the whole sound it is cut from.
    fn wave(&mut self, whole: bool) -> Option<Arc<Vec<f32>>> {
        let layer = self.selection.layer_of(&self.project)?;
        let audio = self.audio.get(&layer.sound)?;
        let length = audio.frames.len() as u64;
        let (start, end) = if whole {
            (0, length)
        } else {
            (layer.start, layer.end.min(length))
        };
        let key = (layer.sound, start, end);
        if let Some((cached, peaks)) = &self.outline
            && *cached == key
        {
            return Some(Arc::clone(peaks));
        }
        let part = &audio.frames[start as usize..end as usize];
        let mut peaks: Vec<f32> = part
            .chunks((part.len() / BARS).max(1))
            .take(BARS)
            .map(|bar| {
                bar.iter()
                    .flatten()
                    .fold(0.0f32, |peak, x| peak.max(x.abs()))
            })
            .collect();
        let loudest = peaks.iter().copied().fold(0.001, f32::max);
        peaks.iter_mut().for_each(|peak| *peak /= loudest);
        let peaks = Arc::new(peaks);
        self.outline = Some((key, Arc::clone(&peaks)));
        Some(peaks)
    }

    fn step_now(&self) -> usize {
        let per_tick = crate::project::pattern::frames_per_tick(self.sequence(), self.rate);
        (self.position() as f64 / per_tick) as usize / (PPQ as usize / 4)
    }

    /// The step the sequence is on, so the screen is drawn again only when it moves.
    pub fn moving(&self) -> Option<usize> {
        match self.screen {
            Screen::Steps => self.playing().then(|| self.step_now()),
            Screen::Home | Screen::Chop => self
                .play_share()
                .map(|share| (share * BARS as f32) as usize),
            _ => None,
        }
    }

    fn times(&self, id: SequenceId) -> u32 {
        self.project
            .song
            .iter()
            .filter(|step| step.sequence == id)
            .map(|step| step.repeats)
            .sum()
    }

    fn sound_rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![("Add a file".to_owned(), "or drop it here".to_owned())];
        rows.extend(self.project.sounds.values().rev().map(|sound| {
            let kind = match sound.origin {
                Origin::Kit => "Kit",
                Origin::Song => "Song",
                Origin::Stem { .. } => "Stem",
                Origin::Take => "Take",
                Origin::File => "Sound",
            };
            (
                sound.name.clone(),
                format!("{kind}  {:.1} s", sound.seconds()),
            )
        }));
        rows
    }

    // ---------- chopping ----------

    fn cuts(&self) -> Vec<(usize, usize)> {
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return Vec::new();
        };
        let Some(audio) = self.audio.get(&layer.sound) else {
            return Vec::new();
        };
        let end = (layer.end as usize).min(audio.frames.len());
        let start = (layer.start as usize).min(end);
        if PARTS[self.parts] > 0 {
            return chop::equal(start, end, PARTS[self.parts]);
        }
        let mono: Vec<f32> = audio.frames[start..end]
            .iter()
            .map(|f| (f[0] + f[1]) / 2.0)
            .collect();
        let markers: Vec<usize> = chop::hits(&mono, audio.rate)
            .into_iter()
            .map(|hit| start + hit)
            .collect();
        chop::slices(&markers, start, end, audio.rate)
    }

    fn cuts_shown(&self) -> (Vec<f32>, usize) {
        let length = self
            .selection
            .sound_of(&self.project)
            .map_or(1, |sound| sound.frames.max(1));
        let cuts = self.cuts();
        let mut lines: Vec<f32> = cuts
            .iter()
            .map(|(start, _)| *start as f32 / length as f32)
            .collect();
        lines.extend(cuts.last().map(|(_, end)| *end as f32 / length as f32));
        (lines, cuts.len())
    }

    /// Puts every part on its own pad, in an empty bank if there is one.
    fn send_parts(&mut self) {
        let Some(layer) = self.selection.layer_of(&self.project).cloned() else {
            return;
        };
        let parts = self.cuts();
        let pads = self.pads();
        let empty = |pad: &usize| pads[*pad].layers.is_empty();
        let mut free: Vec<usize> = (0..PADS).filter(empty).collect();
        let banks = parts.len().div_ceil(PADS_PER_BANK);
        if let Some(bank) = (0..=8usize.saturating_sub(banks)).find(|bank| {
            (bank * PADS_PER_BANK..(bank + banks) * PADS_PER_BANK)
                .all(|pad| pads.get(pad).is_some_and(|pad| pad.layers.is_empty()))
        }) {
            free.retain(|pad| *pad >= bank * PADS_PER_BANK);
        }
        let placed = parts.len().min(free.len());
        let color = self.pad().map_or(0, |pad| pad.color);
        self.edit("chop", |project, selection| {
            for (&(start, end), &pad) in parts.iter().zip(&free) {
                let target = crate::project::model::Selection { pad, ..selection };
                if let Some(pad) = target.pad_mut(project) {
                    let part = Layer {
                        start: start as u64,
                        end: end as u64,
                        ..layer.clone()
                    };
                    *pad = Pad {
                        layers: vec![part],
                        choke: Some(2),
                        color,
                        ..Pad::default()
                    };
                }
            }
        });
        if let Some(first) = free.first().filter(|_| placed > 0) {
            self.select(*first);
            self.screen = Screen::Home;
        }
        self.say(match placed {
            0 => "No empty pads left".to_owned(),
            _ if placed < parts.len() => {
                format!("{placed} of {} parts fit on the pads", parts.len())
            }
            _ => format!("{placed} parts are on the pads"),
        });
    }

    // ---------- the three knobs ----------

    pub fn dials(&self) -> [Dial; 3] {
        let pad = self.pad().cloned().unwrap_or_default();
        let layer = self.selection.layer_of(&self.project);
        let sequence = self.sequence();
        if self.shift && !matches!(self.screen, Screen::Steps | Screen::Sounds) {
            return [
                dial(
                    "Tempo",
                    format!("{:.0}", sequence.tempo),
                    (sequence.tempo - 40.0) / 200.0,
                ),
                dial(
                    "Swing",
                    format!("{:.0}%", sequence.swing * 100.0),
                    (sequence.swing - 0.5) * 4.0,
                ),
                dial(
                    "Click",
                    if self.click { "On" } else { "Off" },
                    f64::from(u8::from(self.click)),
                ),
            ];
        }
        let bars = match sequence.length {
            Length::Bars(bars) => bars,
            Length::Free(_) => 1,
        };
        let bars_dial = dial("Bars", bars.to_string(), share_of(bars.ilog2() as usize, 5));
        match self.screen {
            Screen::Sample => {
                let start = match self.threshold {
                    quiet if quiet <= QUIETEST => "At once".to_owned(),
                    level => format!("{level:.0} dB"),
                };
                let bars = TAKE_BARS
                    .iter()
                    .position(|bars| *bars == self.take_bars)
                    .unwrap_or(0);
                let length = if bars == 0 {
                    "Free".into()
                } else {
                    format!("{} bars", self.take_bars)
                };
                [
                    dial(
                        "From",
                        if self.sample_self { "Device" } else { "Mic" },
                        f64::from(u8::from(self.sample_self)),
                    ),
                    dial("Start", start, f64::from(1.0 - self.threshold / QUIETEST)),
                    dial("Length", length, share_of(bars, TAKE_BARS.len())),
                ]
            }
            Screen::Master => {
                let Master {
                    filter,
                    echo,
                    crunch,
                    ..
                } = self.master;
                let turn = match filter {
                    _ if (filter - 0.5).abs() < 0.01 => "Off".to_owned(),
                    _ if filter < 0.5 => format!("Low {:.0}", filter * 200.0),
                    _ => format!("High {:.0}", (filter - 0.5) * 200.0),
                };
                [
                    dial("Filter", turn, filter.into()),
                    dial("Echo", percent(echo), echo.into()),
                    dial("Crunch", percent(crunch), crunch.into()),
                ]
            }
            Screen::Home | Screen::Sounds | Screen::Projects => {
                let space = amount(&pad, EffectKind::Space);
                let Some(layer) = layer else {
                    return ["Speed", "Pitch", "Space"].map(|name| dial(name, "-", 0.0));
                };
                [
                    dial(
                        "Speed",
                        format!("{:.2}x", layer.speed),
                        (layer.speed.log2() + 2.0) / 4.0,
                    ),
                    dial(
                        "Pitch",
                        format!("{:+}", layer.semitones),
                        (f64::from(layer.semitones) + 24.0) / 48.0,
                    ),
                    dial("Space", percent(space), space.into()),
                ]
            }
            Screen::Chop => {
                let length = self
                    .selection
                    .sound_of(&self.project)
                    .map_or(1, |one| one.frames.max(1));
                let rate = self
                    .selection
                    .sound_of(&self.project)
                    .map_or(1, |one| one.rate);
                let (start, end) = layer.map_or((0, 0), |layer| (layer.start, layer.end));
                let time = |frame: u64| format!("{:.2}", frame as f64 / f64::from(rate));
                let parts = match PARTS[self.parts] {
                    0 => "Hits".to_owned(),
                    parts => parts.to_string(),
                };
                [
                    dial("Start", time(start), start as f64 / length as f64),
                    dial("End", time(end), end as f64 / length as f64),
                    dial("Parts", parts, share_of(self.parts, PARTS.len())),
                ]
            }
            Screen::Pad => self.pad_dials(&pad, layer),
            Screen::Steps if self.shift => [
                bars_dial,
                dial(
                    "Swing",
                    format!("{:.0}%", sequence.swing * 100.0),
                    (sequence.swing - 0.5) * 4.0,
                ),
                dial(
                    "Tempo",
                    format!("{:.0}", sequence.tempo),
                    (sequence.tempo - 40.0) / 200.0,
                ),
            ],
            Screen::Steps => match self.step() {
                Some(step) => [
                    dial(
                        "Loud",
                        step.velocity.to_string(),
                        f64::from(step.velocity) / 127.0,
                    ),
                    dial(
                        "Chance",
                        format!("{}%", step.chance),
                        f64::from(step.chance) / 100.0,
                    ),
                    dial(
                        "Roll",
                        format!("{}x", step.ratchet),
                        share_of(usize::from(step.ratchet) - 1, 8),
                    ),
                ],
                None => ["Loud", "Chance", "Roll"].map(|name| dial(name, "-", 0.0)),
            },
            Screen::Mix => [
                dial("Level", percent(pad.level), pad.level.into()),
                dial("Pan", pan(pad.pan), f64::from(pad.pan + 1.0) / 2.0),
                dial("Echo", percent(pad.send), pad.send.into()),
            ],
            Screen::Song => {
                let times = self.times(sequence.id);
                [
                    dial(
                        "Tempo",
                        format!("{:.0}", sequence.tempo),
                        (sequence.tempo - 40.0) / 200.0,
                    ),
                    dial(
                        "Meter",
                        format!("{}/{}", sequence.meter.0, sequence.meter.1),
                        share_of(
                            METERS
                                .iter()
                                .position(|meter| *meter == sequence.meter)
                                .unwrap_or(0),
                            METERS.len(),
                        ),
                    ),
                    dial("In song", format!("{times}x"), f64::from(times) / 16.0),
                ]
            }
        }
    }

    fn pad_dials(&self, pad: &Pad, layer: Option<&Layer>) -> [Dial; 3] {
        let effect = |name, kind| {
            let amount = amount(pad, kind);
            let value = match kind {
                EffectKind::Filter | EffectKind::Eq if (amount - 0.5).abs() < 0.01 => "Off".into(),
                EffectKind::Filter if amount < 0.5 => format!("Low {:.0}", amount * 200.0),
                EffectKind::Filter => format!("High {:.0}", (amount - 0.5) * 200.0),
                EffectKind::Eq => format!("{:+.0}", (amount - 0.5) * 24.0),
                _ => percent(amount),
            };
            dial(name, value, amount.into())
        };
        let Some(layer) = layer else {
            return PAD_PAGES[self.row.min(PAD_PAGES.len() - 1)]
                .1
                .map(|name| dial(name, "-", 0.0));
        };
        let time = |name, seconds: f32| {
            dial(
                name,
                format!("{:.0} ms", seconds * 1000.0),
                f64::from(seconds / 2.0).sqrt(),
            )
        };
        match self.row {
            0 => {
                let (mode, at) = match pad.mode {
                    PadMode::OneShot => ("Once", 0),
                    PadMode::Hold => ("Hold", 1),
                    PadMode::Loop => ("Loop", 2),
                };
                let group = pad
                    .choke
                    .map_or("Off".to_owned(), |group| group.to_string());
                let vinyl = layer.stretch == Stretch::Vinyl;
                [
                    dial("Mode", mode, share_of(at, 3)),
                    dial("Group", group, f64::from(pad.choke.unwrap_or(0)) / 8.0),
                    dial(
                        "Warp",
                        if vinyl { "Vinyl" } else { "Warp" },
                        f64::from(u8::from(vinyl)),
                    ),
                ]
            }
            1 => [
                time("Fade in", layer.fade_in),
                time("Fade out", layer.fade_out),
                dial("Gain", percent(layer.gain), f64::from(layer.gain) / 2.0),
            ],
            2 => [
                effect("Filter", EffectKind::Filter),
                effect("Tilt", EffectKind::Eq),
                dial("Pan", pan(pad.pan), f64::from(pad.pan + 1.0) / 2.0),
            ],
            3 => [
                effect("Crunch", EffectKind::Crunch),
                effect("Punch", EffectKind::Punch),
                dial(
                    "Fine",
                    format!("{:+}", layer.cents),
                    (f64::from(layer.cents) + 50.0) / 100.0,
                ),
            ],
            4 => [
                effect("Echo", EffectKind::Echo),
                effect("Chorus", EffectKind::Chorus),
                effect("Space", EffectKind::Space),
            ],
            _ => {
                let cycle = pad.pick == LayerPick::Cycle;
                let (at, count) = (self.selection.layer, pad.layers.len());
                [
                    dial(
                        "Layer",
                        format!("{} of {count}", at + 1),
                        share_of(at, count),
                    ),
                    dial(
                        "From",
                        layer.velocity.0.to_string(),
                        f64::from(layer.velocity.0) / 127.0,
                    ),
                    dial(
                        "Pick",
                        if cycle { "In turn" } else { "By hit" },
                        f64::from(u8::from(cycle)),
                    ),
                ]
            }
        }
    }

    /// Turns one of the three knobs to a share of its range.
    pub fn set_dial(&mut self, index: usize, share: f64) {
        let share = share.clamp(0.0, 1.0);
        let tempo = (40.0 + share * 200.0).round();
        let swing = 0.5 + (share * 25.0).round() / 100.0;
        if self.shift && !matches!(self.screen, Screen::Steps | Screen::Sounds) {
            match index {
                0 => self.edit_sequence("tempo", |one| one.tempo = tempo),
                1 => self.edit_sequence("swing", |one| one.swing = swing),
                _ => {
                    self.click = share > 0.5;
                    self.send_pattern();
                    self.changed = true;
                }
            }
            return;
        }
        let bars = 1 << choice(share, 5);
        match (self.screen, index) {
            (Screen::Sample, 0) => {
                self.sample_self = share > 0.5;
                self.changed = true;
            }
            (Screen::Sample, 1) => {
                self.threshold = (QUIETEST * (1.0 - share as f32)).round();
                self.changed = true;
            }
            (Screen::Sample, _) => {
                self.take_bars = TAKE_BARS[choice(share, TAKE_BARS.len())];
                self.changed = true;
            }
            (Screen::Master, _) => {
                let amount = share as f32;
                match index {
                    0 => {
                        self.master.filter = if (amount - 0.5).abs() < 0.02 {
                            0.5
                        } else {
                            amount
                        }
                    }
                    1 => self.master.echo = amount,
                    _ => self.master.crunch = amount,
                }
                // Dotted eighths, the echo that always grooves.
                let beat = 60.0 / self.sequence().tempo * f64::from(self.rate);
                self.master.delay = (beat * 0.75) as usize;
                self.send(Command::Master(self.master));
                let value = [self.master.filter, self.master.echo, self.master.crunch];
                self.turned_master(index.min(2), value[index.min(2)]);
                self.changed = true;
            }
            (Screen::Home | Screen::Sounds | Screen::Projects, 0) => {
                // Catches on normal speed, so it is easy to get back to.
                let turn = share * 4.0 - 2.0;
                let speed = if turn.abs() < 0.04 { 1.0 } else { turn.exp2() };
                self.edit_layer("speed", |layer| layer.speed = speed);
            }
            (Screen::Home | Screen::Sounds | Screen::Projects, 1) => {
                let semitones = (share * 48.0 - 24.0).round() as i8;
                self.edit_layer("pitch", |layer| layer.semitones = semitones);
            }
            (Screen::Home | Screen::Sounds | Screen::Projects, _) => {
                self.set_effect(EffectKind::Space, share);
            }
            (Screen::Chop, 0 | 1) => {
                let length = self
                    .selection
                    .sound_of(&self.project)
                    .map_or(1, |one| one.frames);
                let frame = (share * length as f64) as u64;
                let least = 480.min(length);
                self.edit_layer("trim", |layer| {
                    if index == 0 {
                        layer.start = frame.min(layer.end.saturating_sub(least));
                    } else {
                        layer.end =
                            frame.clamp(layer.start + least, length.max(layer.start + least));
                    }
                });
            }
            (Screen::Chop, _) => {
                self.parts = choice(share, PARTS.len());
                self.changed = true;
            }
            (Screen::Pad, _) => self.set_pad_dial(index, share),
            (Screen::Steps, _) if self.shift => match index {
                0 => self.edit_sequence("bars", |one| one.length = Length::Bars(bars)),
                1 => self.edit_sequence("swing", |one| one.swing = swing),
                _ => self.edit_sequence("tempo", |one| one.tempo = tempo),
            },
            (Screen::Steps, 0) => {
                self.edit_step(|step| step.velocity = (share * 127.0).round().max(1.0) as u8);
            }
            (Screen::Steps, 1) => {
                self.edit_step(|step| step.chance = (share * 100.0).round() as u8)
            }
            (Screen::Steps, _) => self.edit_step(|step| step.ratchet = choice(share, 8) as u8 + 1),
            (Screen::Mix, 0) => self.set_level(share as f32),
            (Screen::Mix, 1) => self.set_pan(share),
            (Screen::Mix, _) => {
                let send = if share < 0.015 { 0.0 } else { share as f32 };
                self.edit_pad("echo", |pad| pad.send = send);
            }
            (Screen::Song, 0) => self.edit_sequence("tempo", |one| one.tempo = tempo),
            (Screen::Song, 1) => {
                let meter = METERS[choice(share, METERS.len())];
                self.edit_sequence("meter", |one| one.meter = meter);
            }
            (Screen::Song, _) => {
                let (id, repeats) = (self.sequence().id, (share * 16.0).round() as u32);
                self.edit("song", |project, _| {
                    project.song.retain(|step| step.sequence != id);
                    if repeats > 0 {
                        project.song.push(SongStep {
                            sequence: id,
                            repeats,
                        });
                    }
                    // The song follows the list, top to bottom.
                    let order: Vec<_> = project.sequences.iter().map(|one| one.id).collect();
                    project
                        .song
                        .sort_by_key(|step| order.iter().position(|id| *id == step.sequence));
                });
            }
        }
    }

    /// Turns a knob by one small step, for the keyboard.
    pub fn nudge(&mut self, index: usize, by: f64) {
        let dial = &self.dials()[index];
        let steps = match dial.name {
            "Pitch" => 48.0,
            "Parts" => PARTS.len() as f64 - 1.0,
            "Bars" => 4.0,
            "Mode" => 2.0,
            "Group" => 8.0,
            "Warp" | "Click" => 1.0,
            "Roll" => 7.0,
            "In song" => 16.0,
            "Tempo" => 200.0,
            "Swing" => 25.0,
            _ => 40.0,
        };
        let share = f64::from(dial.share) + by / steps;
        self.set_dial(index, share);
    }

    /// Puts one of the three knobs back where it started.
    pub fn reset_dial(&mut self, index: usize) {
        let share = match self.dials()[index].name {
            "Start" if self.screen == Screen::Sample => 1.0 / 3.0,
            "Speed" | "Pitch" | "Pan" | "Filter" | "Tilt" | "Fine" | "Gain" => 0.5,
            "Tempo" => 0.4,
            "Level" => 0.9,
            "Loud" => 100.0 / 127.0,
            "Chance" | "End" => 1.0,
            "Bars" => 0.25,
            "Fade in" | "Fade out" => 0.06,
            _ => 0.0,
        };
        self.set_dial(index, share);
    }

    fn set_pan(&mut self, share: f64) {
        let pan = share as f32 * 2.0 - 1.0;
        self.edit_pad("pan", |pad| {
            pad.pan = if pan.abs() < 0.05 { 0.0 } else { pan }
        });
    }

    fn set_pad_dial(&mut self, index: usize, share: f64) {
        let seconds = (share * share * 2.0) as f32;
        match (self.row, index) {
            (0, 0) => {
                let mode = [PadMode::OneShot, PadMode::Hold, PadMode::Loop][choice(share, 3)];
                self.edit_pad("mode", |pad| pad.mode = mode);
            }
            (0, 1) => {
                let group = choice(share, 9) as u8;
                self.edit_pad("group", |pad| pad.choke = (group > 0).then_some(group));
            }
            (0, _) => {
                let stretch = if share > 0.5 {
                    Stretch::Vinyl
                } else {
                    Stretch::Warp
                };
                self.edit_layer("warp", |layer| layer.stretch = stretch);
            }
            (1, 0) => self.edit_layer("fade in", |layer| layer.fade_in = seconds),
            (1, 1) => self.edit_layer("fade out", |layer| layer.fade_out = seconds),
            (1, _) => self.edit_layer("gain", |layer| layer.gain = share as f32 * 2.0),
            (2, 0) => self.set_effect(EffectKind::Filter, share),
            (2, 1) => self.set_effect(EffectKind::Eq, share),
            (2, _) => self.set_pan(share),
            (3, 0) => self.set_effect(EffectKind::Crunch, share),
            (3, 1) => self.set_effect(EffectKind::Punch, share),
            (3, _) => {
                let cents = (share * 100.0 - 50.0).round() as i8;
                self.edit_layer("fine", |layer| layer.cents = cents);
            }
            (4, 0) => self.set_effect(EffectKind::Echo, share),
            (4, 1) => self.set_effect(EffectKind::Chorus, share),
            (4, _) => self.set_effect(EffectKind::Space, share),
            (_, 0) => {
                let count = self.pad().map_or(1, |pad| pad.layers.len().max(1));
                self.selection.layer = choice(share, count);
                self.changed = true;
            }
            // Layers below take the softer hits.
            (_, 1) => {
                let from = (share * 126.0).round() as u8 + 1;
                self.edit_layer("from", |layer| {
                    layer.velocity.0 = from.min(layer.velocity.1)
                });
            }
            _ => {
                let pick = if share > 0.5 {
                    LayerPick::Cycle
                } else {
                    LayerPick::Velocity
                };
                self.edit_pad("pick", |pad| pad.pick = pick);
            }
        }
    }

    fn set_effect(&mut self, kind: EffectKind, share: f64) {
        let amount = share as f32;
        let off = (amount - neutral(kind)).abs() < 0.015;
        let full = self.pad().is_some_and(|pad| {
            pad.inserts.len() >= MAX_INSERTS && pad.inserts.iter().all(|one| one.kind != kind)
        });
        if full && !off {
            self.say("A pad holds four effects. Turn one off first");
            return;
        }
        let mix = match kind {
            EffectKind::Space => 0.12 + 0.48 * amount,
            EffectKind::Echo => 0.15 + 0.4 * amount,
            EffectKind::Chorus => 0.5,
            _ => 1.0,
        };
        self.edit_pad("effect", |pad| {
            let place = pad.inserts.iter().position(|one| one.kind == kind);
            let effect = Effect {
                kind,
                on: true,
                amount,
                mix,
                params: [0.0; 3],
            };
            match (place, off) {
                (Some(place), true) => drop(pad.inserts.remove(place)),
                (Some(place), false) => pad.inserts[place] = effect,
                (None, true) => {}
                (None, false) => pad.inserts.push(effect),
            }
        });
    }

    // ---------- the Select knob and the screen itself ----------

    /// How many things Select moves through here.
    fn count(&self) -> usize {
        match self.screen {
            Screen::Sounds => self.project.sounds.len() + 1,
            Screen::Projects => self.projects().len(),
            Screen::Pad => PAD_PAGES.len(),
            Screen::Steps => self.step_levels().len(),
            Screen::Song => self.project.sequences.len() + 2,
            _ => 0,
        }
    }

    pub fn turn_select(&mut self, steps: i32) {
        self.changed = true;
        if self.count() == 0 {
            let from = self.bank * PADS_PER_BANK;
            let pad = (self.selection.pad - from) as i32 + steps;
            self.select(from + pad.rem_euclid(PADS_PER_BANK as i32) as usize);
            return;
        }
        let last = self.count() as i32 - 1;
        self.move_to((self.row as i32 + steps).clamp(0, last) as usize);
    }

    fn move_to(&mut self, row: usize) {
        self.row = row;
        self.changed = true;
        if self.screen == Screen::Song && row < self.project.sequences.len() {
            self.selection.sequence = row;
            self.selection.track = 0;
            self.sync();
        }
    }

    /// Pushes Select. True if a file should be chosen.
    pub fn push_select(&mut self) -> bool {
        self.changed = true;
        match self.screen {
            Screen::Home if self.splitting_here().is_some() => self.cancel_split(),
            Screen::Home => match self.can_split() {
                Some(song) => self.start_split(song),
                None => self.preview(),
            },
            Screen::Pad => self.preview(),
            Screen::Projects => self.choose_project(self.row),
            Screen::Master => {}
            Screen::Sample => self.toggle_take(),
            Screen::Sounds if self.row == 0 => return true,
            Screen::Sounds => {
                let id = self.project.sounds.keys().rev().nth(self.row - 1).copied();
                if let Some(id) = id.filter(|_| self.shift) {
                    self.add_layer(id);
                } else if let Some(id) = id {
                    self.place(id);
                    self.say(format!(
                        "{} is on pad {}",
                        self.name(),
                        self.selection.pad % PADS_PER_BANK + 1
                    ));
                }
            }
            Screen::Chop => self.send_parts(),
            Screen::Steps => self.toggle_step(100),
            Screen::Mix => self.edit_pad("mute", |pad| pad.mute = !pad.mute),
            Screen::Song => {
                let count = self.project.sequences.len();
                if self.row >= count {
                    self.new_sequence(self.row > count);
                }
            }
        }
        false
    }

    fn new_sequence(&mut self, copy: bool) {
        let place = self.project.sequences.len();
        self.edit("sequence", |project, selection| {
            let mut sequence = project.sequences[selection.sequence].clone();
            sequence.id = SequenceId(project.new_id());
            sequence.name = format!("Sequence {}", place + 1);
            if !copy {
                sequence
                    .tracks
                    .iter_mut()
                    .for_each(|track| track.events.clear());
            }
            project.sequences.push(sequence);
        });
        self.move_to(place);
    }

    /// A click on the screen does what it lands on. True if a file should be chosen.
    pub fn click_screen(&mut self, x: f32, y: f32) -> bool {
        let page = self.page();
        match crate::screen::spot(&page, x, y) {
            Some(Spot::Title) if self.screen != Screen::Home => self.press(Key::Back),
            Some(Spot::Title) | None => {}
            Some(Spot::Item(item)) => match self.screen {
                Screen::Mix => {
                    self.select(self.bank * PADS_PER_BANK + item);
                }
                Screen::Steps => {
                    self.move_to(self.row / PADS_PER_BANK * PADS_PER_BANK + item);
                    self.toggle_step(100);
                }
                Screen::Pad => self.move_to(item),
                _ => {
                    self.move_to(item);
                    return self.push_select();
                }
            },
            Some(Spot::Along(share)) if self.screen == Screen::Chop => self.hear_part(share),
            Some(Spot::Along(_) | Spot::Hint) => return self.push_select(),
        }
        false
    }

    /// Plays the part of the sound under a click.
    fn hear_part(&mut self, share: f32) {
        let Some(layer) = self.selection.layer_of(&self.project).cloned() else {
            return;
        };
        let Some(audio) = self.audio.get(&layer.sound).cloned() else {
            return;
        };
        let frame = (share * audio.frames.len() as f32) as usize;
        if let Some((start, end)) = self
            .cuts()
            .into_iter()
            .find(|cut| (cut.0..cut.1).contains(&frame))
        {
            let part = Layer {
                start: start as u64,
                end: end as u64,
                speed: 1.0,
                semitones: 0,
                ..layer
            };
            let clip = crate::audio::clip::render(&audio.frames, audio.rate, &part, &[], self.rate);
            self.send(crate::audio::engine::Command::Preview(Arc::new(clip)));
        }
    }
}

fn pan(pan: f32) -> String {
    match pan {
        _ if pan.abs() < 0.01 => "Mid".into(),
        _ if pan < 0.0 => format!("L {:.0}", -pan * 100.0),
        _ => format!("R {:.0}", pan * 100.0),
    }
}
