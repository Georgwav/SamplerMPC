//! What each screen shows, and what its three knobs, the Select knob and clicks do.

use std::sync::Arc;

use super::library::QUIETEST;
use super::{App, Key, Recording, Screen, bpm_words};
use crate::audio::engine::Command;
use crate::audio::master::Master;
use crate::media::chop;
use crate::media::files::Depth;
use crate::project::model::{
    Effect, EffectKind, Layer, LayerPick, Length, MAX_INSERTS, Origin, PADS, PADS_PER_BANK, PPQ,
    Pad, PadMode, SequenceId, SoundId, Stretch,
};
use crate::screen::{Body, Dial, Page, Popup, Run, Spot, Strip, Transport};

const BARS: usize = 220;
/// How long a turned knob's value stays big on the screen.
/// The popup for the PAD LEVEL fader; 0-2 are the knobs, 3 the volume.
pub(super) const FADER: usize = 4;
/// The popup for the REC GAIN knob on the back.
pub(super) const GAIN: usize = 5;
pub(super) const POPUP: std::time::Duration = std::time::Duration::from_millis(1200);
const TAKE_BARS: [u32; 5] = [0, 1, 2, 4, 8];
/// Chops a part a beat long, at the sound's own tempo.
pub(super) const BY_BEAT: usize = usize::MAX;
/// Chops a part a bar long.
pub(super) const BY_BAR: usize = usize::MAX - 1;
/// Ways to cut a sound: at its hits, into equal parts, or by beats or bars.
pub(super) const PARTS: [usize; 8] = [0, 2, 4, 8, 16, 32, BY_BEAT, BY_BAR];
/// Where the Parts knob lands the first time it leaves the hits for a count: 8 parts.
pub(super) const FIRST_COUNT: usize = 3;
/// Time signatures, the common ones first. None has more than sixteen steps a bar.
pub(super) const METERS: [(u8, u8); 5] = [(4, 4), (3, 4), (6, 8), (7, 8), (2, 4)];
pub(super) const PAD_PAGES: [(&str, [&str; 3]); 6] = [
    ("Play", ["Mode", "Group", "Warp"]),
    ("Shape", ["Fade in", "Fade out", "Sound gain"]),
    ("Tone", ["Filter", "Tilt", "Pan"]),
    ("Drive", ["Crunch", "Punch", "Fine"]),
    ("Air", ["Echo", "Chorus", "Space"]),
    ("Layers", ["Layer", "From", "Pick"]),
];

/// The rows at the top of BEAT, always in the same place: save, a new beat, export.
const BEAT_HEAD: usize = 3;
/// The row of BEAT that opens EXPORT, where BACK from EXPORT lands.
pub(super) const BEAT_EXPORT_ROW: usize = 2;

/// The rows of BEAT after the beats to open: what can be done with the open one.
const BEAT_ACTIONS: [(&str, &str); 3] = [
    ("Rename this beat", "on the touch screen"),
    ("Make a copy", "and open it"),
    ("Move to the Trash", ""),
];

/// A new empty sequence that a push on SELECT can still make a copy of another.
#[derive(Clone, Copy, Debug)]
pub(super) struct CopyOffer {
    pub made: SequenceId,
    pub from: SequenceId,
    pub at: std::time::Instant,
}

/// What a row of the SONG page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SongRow {
    /// A part of the song, in the order it plays.
    Part(usize),
    /// Adds the shown sequence after the part last chosen.
    Add,
    Sequence(usize),
    New,
    Copy,
    /// Opens BEAT: save, new, open, export.
    Beat,
}

/// Whether a pad's layers take different hits, rather than all playing together.
pub(super) fn split(pad: &Pad) -> bool {
    pad.layers.iter().any(|layer| layer.velocity != (1, 127))
}

/// Shares soft to hard out between the layers in order: the first takes the softest hits.
pub(super) fn split_evenly(pad: &mut Pad) {
    let count = pad.layers.len().max(1) as u32;
    for (index, layer) in pad.layers.iter_mut().enumerate() {
        let index = index as u32;
        let from = 1 + index * 127 / count;
        let to = (index + 1) * 127 / count;
        layer.velocity = (from as u8, to as u8);
    }
}

pub(super) fn dial(name: &'static str, value: impl Into<String>, share: f64) -> Dial {
    Dial {
        name,
        value: value.into(),
        share: share as f32,
    }
}

/// A bank's letter, A to H.
fn bank_letter(bank: usize) -> char {
    char::from(b'A' + bank as u8)
}

pub(super) fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

/// Which of `count` choices a share of a turn stands for.
/// A speed as short as it reads: "1x", "1.5x", "0.75x".
fn times_words(speed: f64) -> String {
    let words = format!("{speed:.2}");
    format!("{}x", words.trim_end_matches('0').trim_end_matches('.'))
}

/// Bars run 1, 2, 4 … 64: seven choices on the Bars knob.
const BAR_CHOICES: usize = 7;

pub(super) fn choice(share: f64, count: usize) -> usize {
    (share * (count - 1) as f64).round() as usize
}

pub(super) fn share_of(index: usize, count: usize) -> f64 {
    index as f64 / (count - 1).max(1) as f64
}

fn neutral(kind: EffectKind) -> f32 {
    if matches!(kind, EffectKind::Filter | EffectKind::Eq) {
        0.5
    } else {
        0.0
    }
}

/// An effect turned on this far, mixed in as its knob sets it.
pub(super) fn effect_of(kind: EffectKind, amount: f32) -> Effect {
    let mix = match kind {
        EffectKind::Space => 0.12 + 0.48 * amount,
        EffectKind::Echo => 0.15 + 0.4 * amount,
        EffectKind::Chorus => 0.5,
        _ => 1.0,
    };
    Effect {
        kind,
        on: true,
        amount,
        mix,
        params: [0.0; 3],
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
        let steps_hint: String;
        let song_hint: String;
        let mix_hint: String;
        let sounds_hint: String;
        let (title, body, hint) = match self.screen {
            Screen::Home => self.home(),
            Screen::Sounds => {
                sounds_hint = self.sounds_hint();
                (
                    "SOUNDS".into(),
                    Body::List {
                        rows: self.sound_rows(),
                        at: self.row,
                    },
                    sounds_hint.as_str(),
                )
            }
            Screen::Export => self.export_page(),
            Screen::Sample => self.sample_page(),
            Screen::Master => {
                let hint = if self.row == 0 {
                    "Effects on everything. SELECT: their moves, echo time. Volume: VOLUME knob"
                } else {
                    "Turn a knob down to clear its moves. Push SELECT: clear all"
                };
                let body = Body::Effects {
                    filter: self.master.filter,
                    echo: self.master.echo,
                    crunch: self.master.crunch,
                };
                ("MASTER FX".into(), body, hint)
            }
            Screen::Notes => {
                let summary = |knobs: [Dial; 3]| {
                    knobs
                        .iter()
                        .map(|dial| dial.value.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let row = self.row;
                self.row = 0;
                let notes = summary(self.notes_dials());
                self.row = 1;
                let play = summary(self.notes_dials());
                self.row = row;
                let rows = vec![("Notes".to_owned(), notes), ("Play".to_owned(), play)];
                (
                    "NOTES".into(),
                    Body::List { rows, at: self.row },
                    "Turn SELECT for a row; its three values are below. NOTES again: off",
                )
            }
            Screen::Repeat => {
                let every = self.repeat.map_or("Off".to_owned(), |rate| {
                    format!("Every {}", super::REPEATS[rate].0)
                });
                let small = if self.latch {
                    "Pads keep going once let go"
                } else {
                    "Hold a pad: it repeats in time"
                };
                (
                    "REPEAT".into(),
                    Body::Words {
                        big: every,
                        small: small.into(),
                    },
                    "Swing is the beat's, as on TEMPO. REPEAT again: off",
                )
            }
            Screen::Chop => {
                let (cuts, _) = self.cuts_shown();
                let body = match self.wave(true) {
                    Some(peaks) => Body::Wave {
                        peaks,
                        cuts,
                        at: self.chop_marker(),
                    },
                    None => self.nothing(),
                };
                let (_, hint) = super::rows::CHOP_ROWS[self.row.min(3)];
                ("CHOP".into(), body, hint)
            }
            Screen::Pad => {
                let (feel, values) = super::rows::FEEL;
                let cells = PAD_PAGES
                    .iter()
                    .map(|(name, values)| ((*name).to_owned(), values.join(", ")))
                    .chain(std::iter::once((feel.to_owned(), values.to_owned())))
                    .collect();
                (
                    "PAD".into(),
                    Body::Grid {
                        cells,
                        at: self.row,
                    },
                    "Turn SELECT to a box; its three values are on the knobs",
                )
            }
            Screen::Steps => {
                let per = self.bar_steps();
                let bar = self.row / per;
                let steps = self.step_levels();
                let now = self.playing().then(|| self.step_now());
                let from = bar * per;
                let bars = steps.len().div_ceil(per);
                let body = Body::Steps {
                    steps: steps.iter().skip(from).take(per).copied().collect(),
                    others: self
                        .others_at_steps()
                        .into_iter()
                        .skip(from)
                        .take(per)
                        .collect(),
                    at: self.row - from,
                    now: now.and_then(|now| now.checked_sub(from)),
                };
                // The pads are this bar's steps; SELECT turns on past the last into the next bar.
                steps_hint = if self.shift {
                    "Press a pad to pick its sound. Turn SELECT: a bar at a time".into()
                } else if self.step().is_some() {
                    "Push SELECT or its pad to take the hit away. SHIFT + pad picks the sound"
                        .into()
                } else if bar + 1 < bars {
                    format!(
                        "Pads are the steps. Turn SELECT past {per} to bar {}",
                        bar + 2
                    )
                } else if bars > 1 {
                    format!("Pads are the steps. Turn SELECT back to bar {bar}")
                } else {
                    "Pads are the steps. SHIFT + pad picks the sound. SHIFT + COPY: 2 bars".into()
                };
                ("STEPS".into(), body, steps_hint.as_str())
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
                // The pads may show another bank while a sound waits for one.
                let at = if self.selection.pad / PADS_PER_BANK == self.bank {
                    self.selection.pad - from
                } else {
                    PADS_PER_BANK
                };
                mix_hint = format!(
                    "SELECT or a pad picks a strip; push hears it. Main volume {}: VOLUME knob",
                    percent(self.volume)
                );
                ("MIX".into(), Body::Strips { strips, at }, mix_hint.as_str())
            }
            Screen::Tempo => {
                let sequence = self.sequence();
                let small = format!(
                    "{}, swing {:.0}%, click {}, count-in {}",
                    self.length_words(),
                    sequence.swing * 100.0,
                    if self.click { "on" } else { "off" },
                    if self.count_first { "1 bar" } else { "off" }
                );
                let (big, hint) = match self.typed_tempo() {
                    Some(typed) => (
                        format!("{typed}_ BPM"),
                        "Type the BPM. Enter sets it, Esc cancels",
                    ),
                    None => (
                        format!("{} BPM", bpm_words(sequence.tempo)),
                        "Turn SELECT: BPM. SHIFT+turn: 0.1 BPM. Push: count-in",
                    ),
                };
                ("TEMPO".into(), Body::Words { big, small }, hint)
            }
            Screen::Song => {
                let (rows, hint) = self.song_page();
                song_hint = hint;
                (
                    "SONG".into(),
                    Body::List { rows, at: self.row },
                    song_hint.as_str(),
                )
            }
            Screen::Beats => {
                let (rows, hint) = self.beats_page();
                song_hint = hint;
                (
                    "BEAT".into(),
                    Body::List { rows, at: self.row },
                    song_hint.as_str(),
                )
            }
        };
        // FX PADS takes the pads from every page, so it takes the screen too.
        let (title, body, hint) = if self.xy {
            let [filter, echo, _] = self.master_dials();
            let big = if self.xy_held.is_empty() {
                "Hold a pad".to_owned()
            } else {
                format!("Filter {}, echo {}", filter.value, echo.value)
            };
            let body = Body::Words {
                big,
                small: "Left to right: the filter. Higher up: more echo".into(),
            };
            let hint = "Let go and it springs back. FX PADS again: the pads play";
            ("FX PADS".to_owned(), body, hint)
        } else {
            (title, body, hint)
        };
        let hint = match (&self.message, self.recording) {
            (Some((message, _)), _) => message.clone(),
            _ if let Some(help) = &self.help => help.clone(),
            // Recording, armed or overdubbing: what it does and how it ends.
            _ if let Some((_, words)) = self.record_progress()
                && (self.recording != Recording::Off || self.screen != Screen::Steps) =>
            {
                words
            }
            // A key that took the pads over: the hint says what a press does, as the banner.
            _ if let Some(words) = self.pad_hint() => words,
            _ => hint.into(),
        };
        let bank = bank_letter(self.selection.pad / PADS_PER_BANK);
        let subject = if self.xy {
            String::new()
        } else {
            self.subject()
        };
        Page {
            title,
            subject,
            transport: self.transport(),
            note: format!(
                "{bank}{:02} · {} BPM",
                self.selection.pad % PADS_PER_BANK + 1,
                bpm_words(self.sequence().tempo)
            ),
            body,
            dials: self.dials(),
            said: self.message.is_some(),
            hint,
            rows: self.rows_shown(),
            shift: self.shift && !matches!(self.screen, Screen::Sounds),
            popup: self.popup(),
            light: self.light,
            back: self.screen != Screen::Home,
            saved: self.save_state(),
            zoomed: self.zoomed,
            pointer: self.pointer,
            banner: self.banner(),
        }
    }

    /// What the page is about, after its title.
    fn subject(&self) -> String {
        match self.screen {
            Screen::Home | Screen::Master | Screen::Tempo | Screen::Repeat => String::new(),
            Screen::Notes => self.name(),
            Screen::Sample => match &self.take {
                Some(take) if take.started => format!("Recording {:.1} s", take.seconds()),
                _ => format!("Rec gain {:+.0} dB", self.gain_db()),
            },
            Screen::Song => self.song_order(),
            Screen::Chop => match self.cuts().len() {
                1 => "1 slice".into(),
                parts => format!("{parts} slices"),
            },
            Screen::Steps => {
                let per = self.bar_steps();
                let bars = self.step_levels().len().div_ceil(per);
                let bar = self.row / per + 1;
                // With more than one sequence, it says which one the steps belong to.
                match self.project.sequences.len() {
                    1 => format!("{}, bar {bar} of {bars}", self.name()),
                    _ => format!(
                        "{}: {}, bar {bar} of {bars}",
                        self.sequence().name,
                        self.name()
                    ),
                }
            }
            Screen::Sounds => self.sounds_subject(),
            Screen::Beats => self.project.name.clone(),
            Screen::Export => String::new(),
            Screen::Pad | Screen::Mix => self.name(),
        }
    }

    /// Playing or recording, and the bar and beat while it runs.
    fn transport(&self) -> Transport {
        let state = match self.recording {
            Recording::Armed => Run::Armed,
            Recording::On => Run::Recording,
            Recording::Off if self.overdub && self.playing() => Run::Recording,
            Recording::Off if self.playing() => Run::Playing,
            Recording::Off => Run::Stopped,
        };
        let position = self.playing().then(|| {
            let step = self.step_now();
            let per = self.bar_steps().max(1);
            // Sixteenths in a beat: four in quarters, two in eighths.
            let beat = (16 / usize::from(self.sequence().meter.1.max(1))).max(1);
            format!("{}.{}", step / per + 1, step % per / beat + 1)
        });
        Transport { state, position }
    }

    /// The knob turned a moment ago, with its value.
    fn popup(&self) -> Option<Popup> {
        let (knob, _) = self.popup.filter(|(_, at)| at.elapsed() < POPUP)?;
        let (name, value, share) = match self.dials().get(knob) {
            Some(dial) => (dial.name.to_owned(), dial.value.clone(), dial.share),
            None if knob == FADER => (
                format!(
                    "Pad {}{:02} level",
                    bank_letter(self.selection.pad / PADS_PER_BANK),
                    self.selection.pad % PADS_PER_BANK + 1
                ),
                format!(
                    "{} (main volume {})",
                    percent(self.level()),
                    percent(self.volume)
                ),
                self.level(),
            ),
            None if knob == GAIN => (
                "Rec gain".to_owned(),
                format!("{:+.0} dB", self.gain_db()),
                self.gain,
            ),
            None => ("Main volume".to_owned(), percent(self.volume), self.volume),
        };
        Some(Popup {
            name,
            value,
            share,
            knob,
        })
    }

    pub(super) fn name(&self) -> String {
        self.selection
            .layer_of(&self.project)
            .and_then(|layer| self.project.layer_name(layer))
            .unwrap_or_else(|| "Empty pad".into())
    }

    fn nothing(&self) -> Body {
        Body::Words {
            big: "Nothing here yet".into(),
            small: "SOUNDS puts one on this pad".into(),
        }
    }

    fn sample_page(&self) -> (String, Body, &'static str) {
        let from = if self.sample_self {
            "this device"
        } else {
            "the microphone"
        };
        // The line the input has to cross to start, on the meter; none when it starts at once.
        let mark = (self.threshold > QUIETEST).then(|| 1.0 - self.threshold / QUIETEST);
        let meter = |big: &str, small: String| Body::Meter {
            big: big.into(),
            small,
            level: self.input_level(),
            mark,
        };
        let waiting = self
            .placing
            .as_ref()
            .and_then(|one| self.fresh_for(one))
            .is_some_and(|fresh| fresh.take);
        match &self.take {
            Some(take) if take.started => (
                "SAMPLE".into(),
                Body::Wave {
                    peaks: Arc::new(take.peaks(BARS)),
                    cuts: Vec::new(),
                    at: None,
                },
                "REC or push SELECT: stop. Then press a pad for it",
            ),
            Some(_) => (
                "SAMPLE".into(),
                meter(
                    "Listening",
                    format!("Starts with the first sound from {from}"),
                ),
                "REC, push SELECT or BACK: cancel",
            ),
            None if waiting => (
                "SAMPLE".into(),
                meter("Keep it?", "Press a pad for the take".into()),
                "Press a pad to keep it. REC: the next empty pad. UNDO: throw it away",
            ),
            None => (
                "SAMPLE".into(),
                meter(
                    "Ready",
                    format!("Records {from}, then you press a pad for it"),
                ),
                "REC or push SELECT to start. REC GAIN on the back sets the level",
            ),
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
        if let Some(map) = self.pad_map() {
            return map;
        }
        let hint = match self.can_split() {
            Some(_) => "Push SELECT to split it into vocals, drums, bass and music",
            None if !self.pad_map_seen => {
                "Play the pads. STEPS builds a beat. Hold SHIFT: what's on each pad"
            }
            None => "Play the pads. STEPS builds a beat, PLAY plays it",
        };
        if let Some(bank) = self.empty_bank() {
            return (format!("BANK {bank}"), self.empty_bank_body(bank), hint);
        }
        let body = match self.wave(false) {
            Some(peaks) => Body::Wave {
                peaks,
                cuts: Vec::new(),
                at: self.play_share(),
            },
            None => self.nothing(),
        };
        (self.name(), body, hint)
    }

    /// SHIFT at HOME, where a pad does nothing else with it: every pad of the bank by name, laid
    /// out as the pads are, so you know what a press plays before you press.
    fn pad_map(&mut self) -> Option<(String, Body, &'static str)> {
        if !self.shift || self.pad_role() != super::placing::PadRole::Play {
            return None;
        }
        self.pad_map_seen = true;
        let from = self.bank * PADS_PER_BANK;
        let names = (from..from + PADS_PER_BANK)
            .map(|pad| self.sound_on(pad).unwrap_or_default())
            .collect();
        let at = (self.selection.pad / PADS_PER_BANK == self.bank)
            .then_some(self.selection.pad % PADS_PER_BANK);
        let title = format!("BANK {}", bank_letter(self.bank));
        let hint = "What each pad plays. SHIFT + a key: the small name under it";
        Some((title, Body::Pads { names, at }, hint))
    }

    /// The letter of the bank the pads are on, when none of its pads has a sound but another
    /// bank's does: a bank of empty pads, not a project with nothing in it.
    fn empty_bank(&self) -> Option<char> {
        let from = self.bank * PADS_PER_BANK;
        let pads = self.pads();
        let empty = |pad: &Pad| pad.layers.is_empty();
        let here = pads.get(from..from + PADS_PER_BANK)?;
        (here.iter().all(empty) && !pads.iter().all(empty)).then(|| bank_letter(self.bank))
    }

    fn empty_bank_body(&self, bank: char) -> Body {
        let (on, back) = (self.next_bank(false), self.next_bank(true));
        Body::Words {
            big: format!("Bank {bank} is empty"),
            small: if on == back {
                format!("BANK goes back to {}", bank_letter(on))
            } else {
                format!(
                    "BANK goes on to {}, SHIFT + BANK back to {}",
                    bank_letter(on),
                    bank_letter(back)
                )
            },
        }
    }

    /// How far into its sound the selected pad has played.
    pub(super) fn play_share(&self) -> Option<f32> {
        let (pad, since) = self.played?;
        let clip = self.last.get(&(pad, self.selection.layer))?;
        let share = since.elapsed().as_secs_f32() * self.rate as f32 / clip.0.len().max(1) as f32;
        (pad == self.selection.pad && share < 1.0).then_some(share)
    }

    /// The outline of the selected layer, or of the whole sound it is cut from.
    pub(super) fn wave(&mut self, whole: bool) -> Option<Arc<Vec<f32>>> {
        let layer = self.selection.layer_of(&self.project)?;
        let audio = self.audio.get(&layer.sound)?;
        let length = audio.frames.len() as u64;
        let (start, end) = if whole {
            (0, length)
        } else {
            (layer.start, layer.end.min(length))
        };
        self.outline_of(layer.sound, start, end)
    }

    /// The outline of part of a sound, if it has been read; the last one is kept.
    pub(super) fn outline_of(
        &mut self,
        sound: SoundId,
        start: u64,
        end: u64,
    ) -> Option<Arc<Vec<f32>>> {
        let audio = self.audio.get(&sound)?;
        let end = end.min(audio.frames.len() as u64);
        let start = start.min(end);
        let key = (sound, start, end);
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

    pub(super) fn step_now(&self) -> usize {
        let per_tick = crate::project::pattern::frames_per_tick(self.sequence(), self.rate);
        (self.position() as f64 / per_tick) as usize / (PPQ as usize / 4)
    }

    /// The step the sequence is on, so the screen is drawn again only when it moves.
    pub fn moving(&self) -> Option<usize> {
        // The bar and beat in the title count on every page while it plays.
        let step = self.playing().then(|| self.step_now());
        let wave = match self.screen {
            Screen::Home | Screen::Chop => self
                .play_share()
                .map(|share| (share * BARS as f32) as usize),
            _ => None,
        };
        match (step, wave) {
            (None, None) => None,
            (step, wave) => Some(step.unwrap_or(0) * (BARS + 1) + wave.unwrap_or(BARS)),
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

    /// What to do with the row SELECT is on, short enough to be read whole.
    fn sounds_hint(&self) -> String {
        if self.row == 0 {
            "Push SELECT to add a sound file. Turn it to hear the sounds".into()
        } else if self.row > self.project.sounds.len() {
            "Press a pad: this sound comes in on it, in place of what was there".into()
        } else {
            format!(
                "Press a pad: it goes there. SHIFT + push: add it as a layer of {}",
                self.pad_name()
            )
        }
    }

    /// Where a push puts the sound under SELECT, so the page says it before you push.
    fn sounds_subject(&self) -> String {
        let label = |pad: usize| {
            let bank = bank_letter(pad / PADS_PER_BANK);
            format!("{bank}{:02}", pad % PADS_PER_BANK + 1)
        };
        let count = self.project.sounds.len();
        let target = match self.row {
            0 => return self.name(),
            row if row <= count => {
                let id = self.project.sounds.keys().rev().nth(row - 1).copied();
                id.and_then(|id| self.place_pad(id))
            }
            // From the Library, it lands where a new sound would.
            _ => self.place_pad(SoundId(u32::MAX)),
        };
        match target {
            Some((pad, true)) => format!("On {}", label(pad)),
            Some((pad, false)) => format!("To {}", label(pad)),
            None => "Every pad is full".into(),
        }
    }

    /// Writing the beat out: what will be written, then how far, then where it went.
    fn export_page(&self) -> (String, Body, &'static str) {
        if let Some(share) = self.export_share() {
            let body = Body::Progress {
                label: "Writing".into(),
                share,
            };
            return (
                "EXPORT".into(),
                body,
                "It keeps going if you leave this page",
            );
        }
        if let Some(folder) = self.export_done() {
            let body = Body::Words {
                big: "Exported".into(),
                small: format!("Mix.wav, in {folder}"),
            };
            return ("EXPORT".into(), body, "Push SELECT to write it again");
        }
        let (has_song, seconds, empty) = self.export_about();
        if empty {
            let body = Body::Words {
                big: "Nothing to export".into(),
                small: "Record a beat first".into(),
            };
            return ("EXPORT".into(), body, "SHIFT + SONG: back to BEAT");
        }
        let choice = &self.export_choice;
        let what = if has_song && !choice.sequence_only {
            "The song".to_owned()
        } else {
            self.sequence().name.clone()
        };
        let length = format!("{}:{:02}", (seconds / 60.0) as u32, seconds as u32 % 60);
        let files = if choice.pads {
            "Mix and a file per pad"
        } else {
            "One mixed file"
        };
        let body = Body::Words {
            big: format!("{what} · {length}"),
            small: format!("{files}, {}", depth_words(choice.depth)),
        };
        (
            "EXPORT".into(),
            body,
            "Push SELECT to write it. The knobs choose what; SHIFT + knob 3: bit depth",
        )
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
        // Then the Library: sounds of your other beats and your samples folder.
        rows.extend(self.shelf_rows());
        rows
    }

    // ---------- chopping ----------

    pub(super) fn cuts(&self) -> Vec<(usize, usize)> {
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return Vec::new();
        };
        let Some(audio) = self.audio.get(&layer.sound) else {
            return Vec::new();
        };
        let end = (layer.end as usize).min(audio.frames.len());
        let start = (layer.start as usize).min(end);
        // Cuts moved by hand win over any way of chopping.
        if let Some((sound, marks)) = &self.marks
            && *sound == layer.sound
        {
            let marks: Vec<usize> = marks.iter().map(|mark| *mark as usize).collect();
            return chop::slices(&marks, start, end, audio.rate);
        }
        let sequence = self.sequence();
        let tempo = self
            .selection
            .sound_of(&self.project)
            .and_then(|sound| sound.bpm)
            .unwrap_or(sequence.tempo)
            .max(1.0);
        let beat = f64::from(audio.rate) * 60.0 / tempo;
        let bar = beat * f64::from(sequence.meter.0) * 4.0 / f64::from(sequence.meter.1.max(1));
        let key = (
            layer.sound,
            start as u64,
            end as u64,
            self.parts,
            self.sense.to_bits(),
            bar.to_bits(),
        );
        if let Some((cached, parts)) = &*self.chopped.borrow()
            && *cached == key
        {
            return parts.to_vec();
        }
        let parts = match PARTS[self.parts] {
            BY_BEAT => chop::every(start, end, beat.round() as usize),
            BY_BAR => chop::every(start, end, bar.round() as usize),
            0 => {
                let mono: Vec<f32> = audio.frames[start..end]
                    .iter()
                    .map(|f| (f[0] + f[1]) / 2.0)
                    .collect();
                // Each cut on a quiet zero crossing, so no part starts with a click.
                let markers: Vec<usize> = chop::hits(&mono, audio.rate, self.sense)
                    .into_iter()
                    .map(|hit| chop::snap_frames(&audio.frames, start + hit).clamp(start, end))
                    .collect();
                chop::slices(&markers, start, end, audio.rate)
            }
            parts => chop::equal(start, end, parts),
        };
        *self.chopped.borrow_mut() = Some((key, Arc::new(parts.clone())));
        parts
    }

    pub(super) fn cuts_shown(&self) -> (Vec<f32>, usize) {
        let length = self
            .selection
            .sound_of(&self.project)
            .map_or(1, |sound| sound.frames.max(1));
        let cuts = self.cuts();
        // A line between each two parts, so 6 parts show 5 cuts. On the Trim row the two
        // ends show too, where the sound is trimmed.
        let trim = self.screen == Screen::Chop && self.row == 1;
        let ends = cuts.first().map(|(start, _)| *start).into_iter();
        let ends = ends.chain(cuts.last().map(|(_, end)| *end));
        let ends = ends.filter(|&frame| trim && frame > 0 && (frame as u64) < length);
        let mut lines: Vec<usize> = cuts.iter().skip(1).map(|(start, _)| *start).collect();
        lines.extend(ends);
        lines.sort_unstable();
        lines.dedup();
        let lines = lines
            .into_iter()
            .map(|frame| frame as f32 / length as f32)
            .collect();
        (lines, cuts.len())
    }

    /// Puts every part on its own pad: the next pad pressed takes the first, and the empty
    /// pads after it the rest. Until then the empty pads blink and both screens say so.
    pub(super) fn send_parts(&mut self) {
        let Some(layer) = self.selection.layer_of(&self.project).cloned() else {
            return;
        };
        let parts = self.cuts();
        if parts.is_empty() {
            return;
        }
        let count = parts.len();
        self.start_placing(super::placing::Placing::Parts { layer, parts });
        // The pads show a bank with room for them in a row, if the one shown has none.
        let pads = self.pads();
        let need = count.min(PADS_PER_BANK);
        let room = |bank: usize| {
            let from = bank * PADS_PER_BANK;
            (from..=from + PADS_PER_BANK - need).any(|start| {
                (start..start + need).all(|pad| pads.get(pad).is_some_and(|p| p.layers.is_empty()))
            })
        };
        let banks = pads.len() / PADS_PER_BANK;
        let bank = if room(self.bank) {
            None
        } else {
            (0..banks)
                .find(|&bank| room(bank))
                .or_else(|| self.first_empty_pad().map(|pad| pad / PADS_PER_BANK))
        };
        if let Some(bank) = bank.filter(|&bank| bank != self.bank) {
            self.bank = bank;
            let on = if count > PADS_PER_BANK {
                ", on into the next bank"
            } else {
                ""
            };
            self.say(format!(
                "Bank {} has room: press a blinking pad for slice 1 of {count}{on}",
                bank_letter(bank)
            ));
        }
    }

    /// The parts of a sound, the first on pad `at` and the rest on the empty pads after it.
    pub(super) fn put_parts(&mut self, layer: Layer, parts: &[(usize, usize)], at: usize) {
        let pads = self.pads();
        let free: Vec<usize> = std::iter::once(at)
            .chain(
                (1..PADS)
                    .map(|step| (at + step) % PADS)
                    .filter(|pad| pads[*pad].layers.is_empty()),
            )
            .collect();
        let placed = parts.len().min(free.len());
        let color = self.pad().map_or(0, |pad| pad.color);
        // Only the pads change: no new sequence, no other bank.
        self.edit("chop", |project, selection| {
            for (number, (&(start, end), &pad)) in parts.iter().zip(&free).enumerate() {
                let target = crate::project::model::Selection { pad, ..selection };
                if let Some(pad) = target.pad_mut(project) {
                    let part = Layer {
                        start: start as u64,
                        end: end as u64,
                        part: Some(number as u16 + 1),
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
        let pad = self.pad_name();
        let last = free
            .get(placed.saturating_sub(1))
            .map_or(pad.clone(), |&last| short_label(last));
        let words = match placed {
            0 => "No empty pads left".to_owned(),
            1 => format!("It is on pad {pad}. Play it, or press REC to record it"),
            _ if placed < parts.len() => {
                format!(
                    "{placed} of {} slices fit, on pads {pad} to {last}",
                    parts.len()
                )
            }
            _ => format!("{placed} slices are on pads {pad} to {last}"),
        };
        // Parts that go past the bank's last pad go on to the next bank: said, never a surprise.
        let banks = free[..placed]
            .iter()
            .map(|pad| pad / PADS_PER_BANK)
            .collect::<std::collections::BTreeSet<_>>();
        let words = if banks.len() > 1 {
            let more: Vec<String> = banks
                .iter()
                .skip(1)
                .map(|&bank| bank_letter(bank).to_string())
                .collect();
            format!("{words}. Press BANK for bank {}", more.join(", "))
        } else {
            words
        };
        self.say(words);
        if placed > 0 {
            self.follow_loop(layer.sound);
        }
    }

    // ---------- the three knobs ----------

    pub fn dials(&self) -> [Dial; 3] {
        let pad = self.pad().cloned().unwrap_or_default();
        let layer = self.selection.layer_of(&self.project);
        let sequence = self.sequence();
        let bars = match sequence.length {
            Length::Bars(bars) => bars,
            Length::Free(_) => 1,
        };
        let bars_dial = dial(
            "Bars",
            bars.to_string(),
            share_of(bars.ilog2() as usize, BAR_CHOICES),
        );
        // One SHIFT layer on every page: tempo, swing, bars. The click is METRONOME's. EXPORT
        // keeps SHIFT for its bit depth.
        if self.shift && !matches!(self.screen, Screen::Sounds | Screen::Export) {
            return self.tempo_dials(bars_dial);
        }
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
                    self.source_dial(),
                    dial("Start", start, f64::from(1.0 - self.threshold / QUIETEST)),
                    dial("Length", length, share_of(bars, TAKE_BARS.len())),
                ]
            }
            Screen::Master => self.master_row_dials(),
            Screen::Notes => self.notes_dials(),
            Screen::Repeat => {
                let mut dials = self.repeat_dials();
                // The touch screen's words for letting go are too long for a knob.
                if dials[1].value != "-" {
                    dials[1].value = if self.latch { "Goes on" } else { "Stops" }.into();
                }
                dials
            }
            Screen::Chop => self.chop_dials(),
            Screen::Pad if self.row == PAD_PAGES.len() => self.feel_dials(),
            Screen::Steps if !self.shift && self.scale.is_some() => self.note_step_dials(),
            Screen::Export => {
                let (has_song, _, _) = self.export_about();
                let choice = &self.export_choice;
                let song = has_song && !choice.sequence_only;
                let times = if song {
                    dial("Times", "Once", 0.0)
                } else {
                    dial(
                        "Times",
                        format!("{}x", choice.loops),
                        share_of(choice.loops.saturating_sub(1) as usize, 8),
                    )
                };
                // SHIFT turns the third knob to the bit depth the page shows.
                let third = if self.shift {
                    let at = Depth::ALL.iter().position(|one| *one == choice.depth);
                    dial(
                        "Bit depth",
                        depth_words(choice.depth),
                        share_of(at.unwrap_or(1), Depth::ALL.len()),
                    )
                } else {
                    times
                };
                let what = match (song, has_song) {
                    (true, _) => "Song",
                    (false, true) => "Sequence",
                    (false, false) => "Sequence (no song yet)",
                };
                [
                    dial("What", what, f64::from(u8::from(!song))),
                    dial(
                        "Files",
                        if choice.pads { "Mix + pads" } else { "Mix" },
                        f64::from(u8::from(choice.pads)),
                    ),
                    third,
                ]
            }
            // On SOUNDS the knobs change how the sound SELECT is on is heard, and it goes onto
            // a pad that way. The pad selected is not touched.
            Screen::Sounds => {
                let (semitones, speed) = self.pending.hear;
                [
                    dial(
                        "Sound speed",
                        times_words(speed),
                        (speed.log2() + 2.0) / 4.0,
                    ),
                    dial(
                        "Pitch",
                        format!("{semitones:+}"),
                        (f64::from(semitones) + 24.0) / 48.0,
                    ),
                    dial("Space", "-", 0.0),
                ]
            }
            Screen::Home | Screen::Beats => {
                let space = amount(&pad, EffectKind::Space);
                let Some(layer) = layer else {
                    return ["Sound speed", "Pitch", "Space"].map(|name| dial(name, "-", 0.0));
                };
                [
                    dial(
                        "Sound speed",
                        times_words(layer.speed),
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
            Screen::Pad => self.pad_dials(&pad, layer),
            Screen::Tempo => self.tempo_dials(bars_dial),
            Screen::Steps => match self.step() {
                Some(step) => [
                    dial(
                        "Strength",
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
                None => ["Strength", "Chance", "Roll"].map(|name| dial(name, "-", 0.0)),
            },
            Screen::Mix => [
                dial("Pad level", percent(pad.level), pad.level.into()),
                dial("Pan", pan(pad.pan), f64::from(pad.pan + 1.0) / 2.0),
                dial("To echo", percent(pad.send), pad.send.into()),
            ],
            Screen::Song => match self.song_row() {
                SongRow::Part(at) => {
                    let step = self.project.song[at];
                    let count = self.project.song.len();
                    let place = (self.project.sequences.iter())
                        .position(|one| one.id == step.sequence)
                        .unwrap_or(0);
                    [
                        dial(
                            "Repeats",
                            format!("{}x", step.repeats),
                            f64::from(step.repeats - 1) / 63.0,
                        ),
                        dial(
                            "Place",
                            format!("{} of {count}", at + 1),
                            share_of(at, count),
                        ),
                        dial(
                            "Sequence",
                            self.project.sequences[place].name.clone(),
                            share_of(place, self.project.sequences.len()),
                        ),
                    ]
                }
                _ => [
                    dial(
                        "Tempo",
                        bpm_words(sequence.tempo),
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
                    bars_dial,
                ],
            },
        }
    }

    /// Sets the sequence's length. Shorter, the hits past the end are kept for when it grows
    /// again, and it says so.
    fn set_bars(&mut self, bars: u32) {
        let was = self.sequence().length;
        if was == Length::Bars(bars) {
            return;
        }
        self.edit_sequence("bars", |one| one.length = Length::Bars(bars));
        let end = self.sequence().ticks();
        let hidden = self
            .sequence()
            .tracks
            .iter()
            .any(|track| track.events.iter().any(|event| event.tick >= end));
        if hidden {
            let now = self.length_words();
            self.say(format!("Now {now}. Hits after it are kept for more bars"));
        }
    }

    /// Tempo, swing and length: the Tempo page, and SHIFT on every page.
    fn tempo_dials(&self, bars_dial: Dial) -> [Dial; 3] {
        let sequence = self.sequence();
        [
            dial(
                "Tempo",
                bpm_words(sequence.tempo),
                (sequence.tempo - 40.0) / 200.0,
            ),
            dial(
                "Swing",
                format!("{:.0}%", sequence.swing * 100.0),
                (sequence.swing - 0.5) * 4.0,
            ),
            bars_dial,
        ]
    }

    /// The three live effects on everything: filter, echo, crunch.
    pub(super) fn master_dials(&self) -> [Dial; 3] {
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

    pub(super) fn turn_master(&mut self, index: usize, share: f64) {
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
        self.master.delay = self.echo_time();
        self.send(Command::Master(self.master));
        self.keep_mix();
        let value = [self.master.filter, self.master.echo, self.master.crunch];
        self.turned_master(index.min(2), value[index.min(2)]);
        self.changed = true;
    }

    fn pad_dials(&self, pad: &Pad, layer: Option<&Layer>) -> [Dial; 3] {
        self.pad_dials_at(pad, layer, self.row)
    }

    /// One page of a pad's values: what Play, Shape, Tone, Drive, Air or Layers show.
    pub(super) fn pad_dials_at(&self, pad: &Pad, layer: Option<&Layer>, row: usize) -> [Dial; 3] {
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
            return PAD_PAGES[row.min(PAD_PAGES.len() - 1)]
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
        match row {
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
                dial(
                    "Sound gain",
                    percent(layer.gain),
                    f64::from(layer.gain) / 2.0,
                ),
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
        self.popup = Some((index.min(2), std::time::Instant::now()));
        let tempo = (40.0 + share * 200.0).round();
        let swing = 0.5 + (share * 25.0).round() / 100.0;
        let bars = 1 << choice(share, BAR_CHOICES);
        if self.shift && !matches!(self.screen, Screen::Sounds | Screen::Export) {
            match index {
                0 => self.set_tempo(tempo),
                1 => self.edit_sequence("swing", |one| one.swing = swing),
                _ => self.set_bars(bars),
            }
            return;
        }
        match (self.screen, index) {
            (Screen::Sample, 0) => {
                self.set_from(share);
                self.changed = true;
            }
            (Screen::Sample, 1) => {
                // Plus zero, so the top reads "0 dB", not "-0 dB".
                self.threshold = (QUIETEST * (1.0 - share as f32)).round() + 0.0;
                self.changed = true;
            }
            (Screen::Sample, _) => {
                self.take_bars = TAKE_BARS[choice(share, TAKE_BARS.len())];
                self.changed = true;
            }
            (Screen::Master, _) => self.set_master_row_dial(index, share),
            (Screen::Notes, _) => self.set_notes_dial(index, share),
            (Screen::Repeat, _) => self.set_repeat_dial(index, share),
            (Screen::Pad, _) if self.row == PAD_PAGES.len() => self.set_feel_dial(index, share),
            (Screen::Steps, _) if !self.shift && self.scale.is_some() => {
                self.set_note_step_dial(index, share);
            }
            (Screen::Export, 0) => {
                self.export_choice.sequence_only = share > 0.5;
                if !self.export_about().0 {
                    self.say("There is no song yet: it writes this sequence. SONG makes one");
                }
                self.changed = true;
            }
            (Screen::Export, 2) if self.shift => {
                self.export_choice.depth = Depth::ALL[choice(share, Depth::ALL.len())];
                self.changed = true;
            }
            (Screen::Export, 1) => {
                self.export_choice.pads = share > 0.5;
                self.changed = true;
            }
            (Screen::Export, _) => {
                self.export_choice.loops = choice(share, 8) as u32 + 1;
                self.changed = true;
            }
            (Screen::Sounds, 0 | 1) => {
                if index == 0 {
                    let turn = share * 4.0 - 2.0;
                    self.pending.hear.1 = if turn.abs() < 0.04 { 1.0 } else { turn.exp2() };
                } else {
                    self.pending.hear.0 = (share * 48.0 - 24.0).round() as i8;
                }
                self.hear_row();
                self.changed = true;
            }
            (Screen::Sounds, _) => {}
            (Screen::Home | Screen::Beats, 0) => {
                // Catches on normal speed, so it is easy to get back to.
                let turn = share * 4.0 - 2.0;
                let speed = if turn.abs() < 0.04 { 1.0 } else { turn.exp2() };
                self.edit_layer("speed", |layer| layer.speed = speed);
            }
            (Screen::Home | Screen::Beats, 1) => {
                let semitones = (share * 48.0 - 24.0).round() as i8;
                self.edit_layer("pitch", |layer| layer.semitones = semitones);
            }
            (Screen::Home | Screen::Beats, _) => {
                self.set_effect(EffectKind::Space, share);
            }
            (Screen::Tempo, 0) => self.set_tempo(tempo),
            (Screen::Tempo, 1) => self.edit_sequence("swing", |one| one.swing = swing),
            (Screen::Tempo, _) => self.set_bars(bars),
            (Screen::Chop, _) => self.set_chop_dial(index, share),
            (Screen::Pad, _) => self.set_pad_dial(index, share),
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
            (Screen::Song, _) if let SongRow::Part(at) = self.song_row() => match index {
                0 => {
                    let repeats = 1 + (share * 63.0).round() as i32;
                    self.song_repeats(at, repeats, "part repeats");
                }
                1 => {
                    let to = choice(share, self.project.song.len());
                    self.song_move(at, to);
                    self.row = Self::part_row(self.song_at);
                }
                _ => {
                    let index = choice(share, self.project.sequences.len());
                    self.song_part_sequence(at, index);
                    self.show_part(at);
                }
            },
            (Screen::Song, 0) => self.set_tempo(tempo),
            (Screen::Song, 1) => {
                let meter = METERS[choice(share, METERS.len())];
                self.edit_sequence("meter", |one| one.meter = meter);
            }
            (Screen::Song, _) => self.edit_sequence("bars", |one| one.length = Length::Bars(bars)),
        }
    }

    /// Moves where the selected part starts or ends, as a share of its whole sound.
    pub(super) fn trim(&mut self, end: bool, share: f64) {
        let length = self
            .selection
            .sound_of(&self.project)
            .map_or(1, |one| one.frames);
        let mut frame = (share.clamp(0.0, 1.0) * length as f64) as u64;
        // On a quiet zero crossing, so the trimmed sound does not click.
        if let Some(audio) = self
            .selection
            .layer_of(&self.project)
            .and_then(|layer| self.audio.get(&layer.sound))
            && frame > 0
            && frame < length
        {
            frame = chop::snap_frames(&audio.frames, frame as usize) as u64;
        }
        let least = 480.min(length);
        self.edit_layer("trim", |layer| {
            if end {
                layer.end = frame.clamp(layer.start + least, length.max(layer.start + least));
            } else {
                layer.start = frame.min(layer.end.saturating_sub(least));
            }
        });
    }

    /// Turns a knob by one small step, for the keyboard.
    pub fn nudge(&mut self, index: usize, by: f64) {
        let dial = &self.dials()[index];
        if dial.name == "Tempo" {
            // A BPM a step; on the Tempo page SHIFT makes it 0.1 BPM.
            let fine = self.screen == Screen::Tempo && self.fine_tempo();
            return self.step_tempo(by.signum() as i32, fine);
        }
        let steps = match dial.name {
            name if let Some(steps) = self.dial_steps(name) => steps,
            "Pitch" => 48.0,
            "Slices" => PARTS.len() as f64 - 1.0,
            "Time" => 2.0,
            "Bars" => (BAR_CHOICES - 1) as f64,
            "Mode" => 2.0,
            "Group" => 8.0,
            "Warp" | "Click" | "What" | "Files" => 1.0,
            "Times" => 7.0,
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
            "Sound speed" | "Pitch" | "Pan" | "Filter" | "Tilt" | "Fine" | "Gain"
            | "Sound gain" => 0.5,
            "Tempo" => 0.4,
            "Pad level" => 0.9,
            "Strength" => 100.0 / 127.0,
            "Chance" | "End" => 1.0,
            "Bars" => share_of(1, BAR_CHOICES),
            "Fade in" | "Fade out" => 0.06,
            _ => 0.0,
        };
        self.set_dial(index, share);
    }

    pub(super) fn set_pan(&mut self, share: f64) {
        let pan = share as f32 * 2.0 - 1.0;
        self.edit_pad("pan", |pad| {
            // Rests at Mid near the middle, but a knob's step (1/20 of the way) still moves it.
            pad.pan = if pan.abs() < 0.025 { 0.0 } else { pan }
        });
    }

    fn set_pad_dial(&mut self, index: usize, share: f64) {
        self.set_pad_dial_at(self.row, index, share);
    }

    pub(super) fn set_pad_dial_at(&mut self, row: usize, index: usize, share: f64) {
        let seconds = (share * share * 2.0) as f32;
        match (row, index) {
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
            // Layers below take the softer hits. Split, the layer under this one ends
            // where this one starts, so no hit falls in a gap or plays two.
            (_, 1) => {
                let from = (share * 126.0).round() as u8 + 1;
                let at = self.selection.layer;
                self.edit_pad("from", |pad| {
                    if !split(pad) || at == 0 {
                        if let Some(layer) = pad.layers.get_mut(at) {
                            layer.velocity.0 = from.min(layer.velocity.1);
                        }
                        return;
                    }
                    let lowest = pad.layers[at - 1].velocity.0 + 1;
                    let from = from.clamp(lowest, pad.layers[at].velocity.1);
                    pad.layers[at].velocity.0 = from;
                    pad.layers[at - 1].velocity.1 = from - 1;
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
        self.edit_pad("effect", |pad| {
            let place = pad.inserts.iter().position(|one| one.kind == kind);
            let effect = effect_of(kind, amount);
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
    /// Keeps SELECT on a row that still exists after a list got shorter.
    pub(super) fn clamp_row(&mut self) {
        let count = self.count();
        if count > 0 && self.row >= count {
            self.row = count - 1;
        }
    }

    fn count(&self) -> usize {
        match self.screen {
            Screen::Pad => PAD_PAGES.len() + 1,
            Screen::Chop | Screen::Master | Screen::Notes => self.rows_here().map_or(0, <[_]>::len),
            Screen::Steps => self.step_levels().len(),
            Screen::Song => self.project.song.len() + 1 + self.project.sequences.len() + 3,
            Screen::Beats => BEAT_HEAD + self.projects().len() - 1 + BEAT_ACTIONS.len(),
            Screen::Sounds => self.project.sounds.len() + 1 + self.shelf.sounds.len(),
            _ => 0,
        }
    }

    pub fn turn_select(&mut self, steps: i32) {
        self.changed = true;
        self.copy_offer = None;
        if self.screen == Screen::Tempo {
            // SELECT steps the tempo here, a BPM a turn; with SHIFT held, 0.1 BPM.
            self.typing_tempo = None;
            return self.step_tempo(steps, self.fine_tempo());
        }
        // On STEPS, SHIFT + SELECT turns a whole bar at a time.
        let steps = if self.screen == Screen::Steps && self.shift {
            self.shift = self.shift_held;
            steps * self.bar_steps() as i32
        } else {
            steps
        };
        if self.count() == 0 {
            let from = self.bank * PADS_PER_BANK;
            let pad = (self.selection.pad % PADS_PER_BANK) as i32 + steps;
            self.select(from + pad.rem_euclid(PADS_PER_BANK as i32) as usize);
            return;
        }
        let last = self.count() as i32 - 1;
        self.move_to((self.row as i32 + steps).clamp(0, last) as usize);
        if self.screen == Screen::Sounds {
            self.hear_row();
        }
    }

    /// Plays the sound under SELECT on the Sounds page, without putting it anywhere.
    fn hear_row(&mut self) {
        // ERASE asked about another sound: turning away keeps it.
        self.pending.removing = None;
        let count = self.project.sounds.len();
        match self.row {
            0 => {}
            row if row <= count => {
                if let Some(id) = self.project.sounds.keys().rev().nth(row - 1).copied() {
                    self.hear_sound(id);
                }
            }
            row => self.hear_shelf_at(row - count - 1),
        }
    }

    fn move_to(&mut self, row: usize) {
        self.row = row;
        self.beats_ask = None;
        self.changed = true;
        if self.screen != Screen::Song {
            return;
        }
        match self.song_row() {
            SongRow::Sequence(index) => {
                self.selection.sequence = index;
                self.selection.track = 0;
                self.sync();
            }
            SongRow::Part(at) => self.show_part(at),
            _ => {}
        }
    }

    /// Pushes Select. True if a file should be chosen.
    pub fn push_select(&mut self) -> bool {
        let choose = self.push_select_here();
        // A tapped SHIFT works once, as it does with the keys.
        self.shift &= self.shift_held;
        choose
    }

    fn push_select_here(&mut self) -> bool {
        self.changed = true;
        if self.take_copy_offer() {
            return false;
        }
        // SNAP shows its value: a push snaps the selected pad's hits to it, as Fix timing.
        if self.snap_showing() && self.grid > 0 {
            self.snap_shown = None;
            self.grid_tool(crate::screen::os::GridTool::FixTiming);
            return false;
        }
        match self.screen {
            Screen::Home if self.splitting_here().is_some() => self.cancel_split(),
            Screen::Home => match self.can_split() {
                Some(song) => self.start_split(song),
                None => self.preview(),
            },
            Screen::Pad | Screen::Notes | Screen::Repeat => self.preview(),
            Screen::Master => self.push_master(),
            Screen::Beats => self.push_beats(),
            Screen::Export if !self.exporting() => self.export(),
            Screen::Export => {}
            Screen::Tempo => self.toggle_count_in(),
            Screen::Sample => self.toggle_take(),
            // ERASE removes sounds of this beat only: the Add and Library rows do nothing.
            Screen::Sounds if self.erase && self.row == 0 => {
                self.say("ERASE is on: turn to a sound of this beat to remove it");
            }
            Screen::Sounds if self.erase && self.row > self.project.sounds.len() => {
                self.say("Library sounds are not in this beat: nothing to remove");
            }
            Screen::Sounds if self.row == 0 => return true,
            Screen::Sounds if self.row > self.project.sounds.len() => {
                let at = self.row - self.project.sounds.len() - 1;
                // A push again on the Library sound just brought in: the next empty pad.
                let waiting = self.placing.as_ref().and_then(|one| self.fresh_for(one));
                let same = waiting.is_some_and(|fresh| {
                    let name = self.project.sounds.get(&fresh.id).map(|one| &one.name);
                    self.shelf.sounds.get(at).map(|one| &one.name) == name
                });
                match waiting.filter(|_| same) {
                    Some(fresh) => {
                        self.placing = None;
                        if self.place(fresh.id) {
                            self.settle_put(fresh.id);
                            self.say(format!("{} is on pad {}", self.name(), self.pad_name()));
                            self.follow_loop(fresh.id);
                        }
                    }
                    None => self.bring_in_at(at),
                }
            }
            Screen::Sounds => {
                let id = self.project.sounds.keys().rev().nth(self.row - 1).copied();
                if let Some(id) = id.filter(|_| self.erase) {
                    // ERASE, then a push on a sound: it leaves the project, asked first when it
                    // is on pads. UNDO brings it back. ERASE stays on, as it does for pads.
                    self.ask_remove_sound(id);
                    self.row = self.row.min(self.project.sounds.len());
                } else if let Some(id) = id.filter(|_| self.shift) {
                    self.add_layer(id);
                } else if let Some(id) = id {
                    // Push, then the pad it should go on. A second push: where it already is,
                    // or the next empty pad.
                    if matches!(self.placing, Some(super::placing::Placing::Sound(one)) if one == id)
                    {
                        self.placing = None;
                        let new = self.place_pad(id).is_some_and(|(_, on)| !on);
                        let put = self.place(id) && new;
                        if put {
                            self.settle_put(id);
                        }
                        self.say(format!("{} is on pad {}", self.name(), self.pad_name()));
                        if put {
                            self.follow_loop(id);
                        }
                    } else {
                        self.start_placing(super::placing::Placing::Sound(id));
                    }
                }
            }
            Screen::Chop => self.push_chop(),
            Screen::Steps if self.shift => self.snap_hits(),
            Screen::Steps => self.toggle_step(100),
            // A push hears the strip's pad; muting is MUTE's job, so it never happens by surprise.
            Screen::Mix => self.preview(),
            Screen::Song => self.push_song(),
        }
        false
    }

    /// A new sequence after the others: empty, or a copy of this one named after it.
    /// One step of undo either way.
    pub(super) fn new_sequence(&mut self, copy: bool) {
        let place = self.project.sequences.len();
        self.edit("sequence", |project, selection| {
            let mut sequence = project.sequences[selection.sequence].clone();
            sequence.id = SequenceId(project.new_id());
            if copy {
                sequence.name = format!("{} copy", sequence.name);
            } else {
                sequence.name = format!("Sequence {}", place + 1);
                sequence
                    .tracks
                    .iter_mut()
                    .for_each(|track| track.events.clear());
                sequence.moves.clear();
            }
            project.sequences.push(sequence);
        });
        if self.screen == Screen::Song {
            self.move_to(self.sequence_row(place));
        } else {
            self.selection.sequence = place;
            self.selection.track = 0;
            self.sync();
        }
    }

    /// Just after SHIFT + NEXT SEQ, a push on SELECT makes the new empty sequence a copy of
    /// the one it came after. It stays the same step of undo: one UNDO takes it all away.
    fn take_copy_offer(&mut self) -> bool {
        let Some(offer) = self.copy_offer.take() else {
            return false;
        };
        let last = self.project.sequences.len() - 1;
        let made = &self.project.sequences[last];
        // As long as the screen offers it.
        let still = offer.at.elapsed() < super::MESSAGE
            && made.id == offer.made
            && self.selection.sequence == last
            && made.tracks.iter().all(|track| track.events.is_empty());
        let Some(from) = self.sequence_place(offer.from).filter(|_| still) else {
            return false;
        };
        let mut copy = self.project.sequences[from].clone();
        copy.id = offer.made;
        copy.name = format!("{} copy", copy.name);
        self.project.sequences[last] = copy;
        self.touched();
        self.sync();
        self.send_pattern();
        self.say(format!(
            "{} is made, with every hit. UNDO takes it away",
            self.sequence().name
        ));
        true
    }

    // ---------- SONG ----------

    /// The row of the SONG page a part is on, under "Add a part".
    fn part_row(at: usize) -> usize {
        1 + at
    }

    /// The row of the SONG page a sequence is on, after "Add a part" and the song's parts.
    pub(super) fn sequence_row(&self, index: usize) -> usize {
        1 + self.project.song.len() + index
    }

    /// What the row SELECT is on does, on the SONG page.
    pub(super) fn song_row(&self) -> SongRow {
        let parts = self.project.song.len();
        let sequences = self.project.sequences.len();
        match self.row {
            0 => SongRow::Add,
            row if row <= parts => SongRow::Part(row - 1),
            row if row <= parts + sequences => SongRow::Sequence(row - parts - 1),
            row => match row - parts - 1 - sequences {
                0 => SongRow::New,
                1 => SongRow::Copy,
                _ => SongRow::Beat,
            },
        }
    }

    /// The song's order at a glance, by sequence number: "Order 1 1 [2] 1". The part playing
    /// is marked, or else the one SELECT is on.
    fn song_order(&self) -> String {
        if self.project.song.is_empty() {
            return "No parts yet".into();
        }
        let marked = if self.song && self.playing() {
            self.song_now().map(|(at, _)| at)
        } else if let SongRow::Part(at) = self.song_row() {
            Some(at)
        } else {
            None
        };
        let parts = self.project.song.iter().enumerate().map(|(at, step)| {
            let number = self
                .sequence_place(step.sequence)
                .map_or("?".to_owned(), |place| (place + 1).to_string());
            if marked == Some(at) {
                format!("[{number}]")
            } else {
                number
            }
        });
        format!("Order {}", parts.collect::<Vec<_>>().join(" "))
    }

    /// Where a sequence is in the list, by its id.
    fn sequence_place(&self, id: SequenceId) -> Option<usize> {
        self.project.sequences.iter().position(|one| one.id == id)
    }

    /// The SONG page's rows, and its hint for the row SELECT is on: "Add a part" on top, the
    /// song's parts in the order they play, the sequences, then what can be made from them.
    fn song_page(&self) -> (Vec<(String, String)>, String) {
        let shown = self.sequence().name.clone();
        let add = if self.project.song.is_empty() {
            format!("{shown} as part 1")
        } else {
            let after = self.song_at.min(self.project.song.len() - 1) + 1;
            format!("{shown} after part {after}")
        };
        let mut rows = vec![("Add a part".to_owned(), add)];
        rows.extend(self.project.song.iter().enumerate().map(|(at, step)| {
            let name = self
                .sequence_place(step.sequence)
                .map_or_else(String::new, |place| {
                    self.project.sequences[place].name.clone()
                });
            (
                format!("Part {}: {name}", at + 1),
                format!("{}x", step.repeats),
            )
        }));
        rows.extend(self.project.sequences.iter().map(|one| {
            let times = self.times(one.id);
            let note = if times > 0 {
                format!("{times}x in song")
            } else {
                "not in song".into()
            };
            (one.name.clone(), note)
        }));
        rows.push(("New sequence".into(), "empty".into()));
        rows.push(("Copy this sequence".into(), String::new()));
        rows.push(("Beat".into(), "save, new, open, export".into()));
        let hint = match self.song_row() {
            SongRow::Part(_) => {
                "Knobs: repeats, place, sequence. ERASE + push: take it out".to_owned()
            }
            SongRow::Add if self.project.song.is_empty() => {
                format!("Push: {shown} starts the song. PLAY plays this sequence until then")
            }
            SongRow::Add => format!("Push: {shown} goes in. PLAY plays the song"),
            SongRow::Sequence(_) => "Push: add it to the song. ERASE + push: delete it".to_owned(),
            SongRow::Beat => "Push: save, a new beat, open one, export. Or SHIFT + SONG".to_owned(),
            _ if self.project.song.is_empty() => {
                "Add a part first. PLAY plays this sequence".to_owned()
            }
            _ => "PLAY plays the song. Saved as you go".to_owned(),
        };
        (rows, hint)
    }

    /// The sequence a part plays becomes the one the pads edit, unless the song plays.
    fn show_part(&mut self, at: usize) {
        self.song_at = at;
        let place = (self.project.song.get(at)).and_then(|step| self.sequence_place(step.sequence));
        if let Some(place) = place
            && !self.song
            && place != self.selection.sequence
        {
            self.selection.sequence = place;
            self.selection.track = 0;
            self.sync();
        }
    }

    /// A push on the SONG page: each row says what it does in the hint.
    fn push_song(&mut self) {
        match self.song_row() {
            SongRow::Part(at) if self.erase => {
                let place = self.sequence_place(self.project.song[at].sequence);
                let name = place.map_or_else(String::new, |place| {
                    self.project.sequences[place].name.clone()
                });
                self.song_remove(at);
                self.erase = false;
                self.clamp_row();
                self.say(format!(
                    "Part {} ({name}) is out of the song. UNDO brings it back",
                    at + 1
                ));
            }
            SongRow::Part(at) => {
                self.show_part(at);
                let repeats = self.project.song[at].repeats;
                self.say(format!(
                    "Part {}: {}, {repeats}x. The pads edit it",
                    at + 1,
                    self.sequence().name
                ));
            }
            SongRow::Add => self.add_part(self.selection.sequence),
            SongRow::Sequence(_) if self.erase => {
                self.erase = false;
                if self.project.sequences.len() < 2 {
                    return self.say("The last sequence stays");
                }
                self.delete_sequence();
                self.row = self.sequence_row(self.selection.sequence);
            }
            SongRow::Sequence(index) => self.add_part(index),
            SongRow::New | SongRow::Copy => {
                let copy = self.song_row() == SongRow::Copy;
                self.new_sequence(copy);
                self.say(if copy {
                    format!("{} is made, with every hit", self.sequence().name)
                } else {
                    format!("{} is made, empty", self.sequence().name)
                });
            }
            SongRow::Beat => self.open_beat_page(),
        }
    }

    // ---------- BEAT ----------

    /// Opens BEAT on its top row, "Saved"; BACK goes back to the page it came from.
    pub(super) fn open_beat_page(&mut self) {
        if !matches!(self.screen, Screen::Beats | Screen::Export) {
            self.beat_from = self.screen;
        }
        self.screen = Screen::Beats;
        self.beats_ask = None;
        self.row = 0;
    }

    /// BEAT's rows: saved, a new beat and export on top where they are always found, the
    /// other beats to open, then what can be done with the open one.
    fn beats_page(&self) -> (Vec<(String, String)>, String) {
        let projects = self.projects();
        let others = projects.len() - 1;
        let asked = self.beats_ask == Some(self.row);
        let open = self.project.name.clone();
        let mut rows = vec![
            (self.save_state().to_owned(), open.clone()),
            ("New beat".to_owned(), "empty".to_owned()),
            ("Export".to_owned(), "as a sound file".to_owned()),
        ];
        rows.extend(
            (projects.into_iter().skip(1)).map(|(name, note, _)| match note.as_str() {
                "open" => (name, "open now".to_owned()),
                "" => (name, "push: open".to_owned()),
                _ => (name, note),
            }),
        );
        rows.extend(
            (BEAT_ACTIONS.iter()).map(|(name, note)| ((*name).to_owned(), (*note).to_owned())),
        );
        let actions = BEAT_HEAD + others;
        let hint = match self.row {
            0 => "It also saves by itself. Turn SELECT: new, open, export".into(),
            1 if asked => "PUSH again for a new, empty beat. Turn SELECT to keep this one".into(),
            1 => format!("Push: a new beat. {open} is saved and stays"),
            BEAT_EXPORT_ROW => "Push: write the song or this sequence as a sound file".into(),
            row if row < actions && rows[row].1 == "open now" => {
                "This beat is open. Its song is on SONG".into()
            }
            row if row < actions => "Push to open it. This one is saved as you go".into(),
            row if row == actions + 2 && asked => format!(
                "PUSH again: {open} goes to the {}. Turn SELECT to keep it",
                crate::platform::TRASH
            ),
            row if row == actions + 2 => format!(
                "Push, then push again: {open} goes to the {}",
                crate::platform::TRASH
            ),
            row if row == actions => "Push: type its new name, then Enter".into(),
            _ => format!("Push: a copy of {open}, opened"),
        };
        (rows, hint)
    }

    /// A push on BEAT. Making a new beat or throwing one away asks first.
    fn push_beats(&mut self) {
        let projects = self.projects();
        let actions = BEAT_HEAD + projects.len() - 1;
        let asked = self.beats_ask.take() == Some(self.row);
        match self.row {
            0 => {
                self.save();
                if !self.save_failed {
                    self.say(format!("{} is saved", self.project.name));
                }
            }
            1 if !asked => {
                self.beats_ask = Some(1);
                self.say("New beat? PUSH again. Turn SELECT to keep this one");
            }
            1 => {
                self.choose_project(0);
                self.say(format!("{} is new and empty", self.project.name));
            }
            BEAT_EXPORT_ROW => self.open_device_export(),
            row if row < actions && projects[row - BEAT_HEAD + 1].1 == "open" => {
                self.say("This beat is already open");
            }
            row if row < actions => self.choose_project(row - BEAT_HEAD + 1),
            row if row == actions => {
                self.open_project_sheet(true);
                self.say("Type the new name, then Enter");
            }
            row if row == actions + 1 => self.duplicate_project(),
            _ if !asked => {
                self.beats_ask = Some(self.row);
                self.say(format!(
                    "{} to the {}? PUSH again",
                    self.project.name,
                    crate::platform::TRASH
                ));
            }
            _ => self.trash_project(),
        }
    }

    /// Puts a sequence in the song and turns SELECT to its part, so its knobs are there.
    fn add_part(&mut self, index: usize) {
        let Some(at) = self.song_add(index) else {
            return;
        };
        self.row = Self::part_row(at);
        let name = self.project.sequences[index].name.clone();
        self.say(format!(
            "{name} is part {} of {}. Knob 1: how many times",
            at + 1,
            self.project.song.len()
        ));
    }

    /// A click on the screen does what it lands on. True if a file should be chosen.
    pub fn click_screen(&mut self, x: f32, y: f32) -> bool {
        let page = self.page();
        match crate::screen::spot(&page, x, y) {
            Some(Spot::Title) if self.screen != Screen::Home => self.press(Key::Back),
            Some(Spot::Note) => {
                self.screen = if self.screen == Screen::Tempo {
                    Screen::Home
                } else {
                    Screen::Tempo
                };
                self.changed = true;
            }
            // The window takes these: they move the camera or a value.
            Some(Spot::Title | Spot::Zoom | Spot::Dial(..)) | None => {}
            Some(Spot::Item(item)) => match self.screen {
                Screen::Mix => {
                    self.select(self.bank * PADS_PER_BANK + item);
                }
                Screen::Steps => {
                    let per = self.bar_steps().max(1);
                    self.move_to(self.row / per * per + item);
                    self.toggle_step(100);
                }
                Screen::Pad => self.move_to(item),
                // The map of the pads SHIFT shows: a click picks the pad.
                Screen::Home => self.select(self.bank * PADS_PER_BANK + item),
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
    pub(super) fn hear_part(&mut self, share: f32) {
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
            let clip =
                crate::audio::clip::render_once(&audio.frames, audio.rate, &part, &[], self.rate);
            self.hear(Arc::new(crate::audio::engine::Clip::new(clip)));
        }
    }
}

fn depth_words(depth: Depth) -> &'static str {
    match depth {
        Depth::Bits16 => "16-bit",
        Depth::Bits24 => "24-bit",
        Depth::Float32 => "32-bit float",
    }
}

fn pan(pan: f32) -> String {
    match pan {
        _ if pan.abs() < 0.01 => "Mid".into(),
        _ if pan < 0.0 => format!("L {:.0}", -pan * 100.0),
        _ => format!("R {:.0}", pan * 100.0),
    }
}

/// A pad as people say it: B1, C16.
pub(super) fn short_label(index: usize) -> String {
    App::label_of(index)
}
