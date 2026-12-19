//! The full-window screen: what it shows, and what its clicks and drags do.
//! What is shared by every tab lives here; each tab has its own module.

mod export;
mod grid;
mod main;
pub(super) mod mixer;
mod program;
mod project;
mod record;
mod sample;
mod shelf;
mod song;
mod sounds;

pub(super) use export::ExportChoice;
pub(super) use shelf::Shelf;
pub(super) use sounds::Browse;

use grid::KEY_HELD;

pub(super) use main::PadWaves;

use super::placing::Placing;
use super::{App, Key, PadRole, Recording, Screen};
use crate::project::model::{Length, PADS_PER_BANK, PPQ, PadMode, SoundId};
use crate::screen::Dial;
use crate::screen::os::{
    Chosen, Hit, Knob, PadCell, ProjectSpot, Sequence, Spot, Tab, TrackRow, Value, View,
};

/// How long a hit stays lit on the pads, in seconds.
const GLOW: f32 = 0.35;
const STEP: u32 = PPQ / 4;

fn knob(dial: &Dial) -> Knob {
    Knob {
        name: dial.name.to_owned(),
        value: dial.value.clone(),
        share: dial.share,
    }
}

/// The device's keys are printed in capitals: BACK, SHIFT, SOFT TO HARD.
fn names_a_key(sentence: &str) -> bool {
    sentence
        .split(|letter: char| !letter.is_ascii_alphabetic())
        .any(|word| word.len() > 1 && word.chars().all(|letter| letter.is_ascii_uppercase()))
}

/// A line of the device's banner for the touch screen: what it says of the pads, without
/// the sentences that name a key of the device, and then the key that is here.
fn without_keys(device: &str) -> String {
    device
        .split(". ")
        .filter(|sentence| !names_a_key(sentence))
        .chain(["Leave: off"])
        .collect::<Vec<_>>()
        .join(". ")
}

/// What was just said, as the touch screen's hint: without the sentences about what only the
/// device has, its SHIFT and SELECT, a BACK or Esc to press, pads that blink.
fn said_on_touch(said: &str) -> String {
    const DEVICE_ONLY: [&str; 5] = ["SHIFT", "SELECT", "BACK", "Esc", "link"];
    let device_only = |sentence: &str| DEVICE_ONLY.iter().any(|word| sentence.contains(word));
    if !device_only(said) {
        return said.to_owned();
    }
    said.split(". ")
        .filter(|sentence| !device_only(sentence))
        .collect::<Vec<_>>()
        .join(". ")
}

/// What the window has to do after a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Nothing,
    ChooseFile,
    /// Where the missing file of this sound is now.
    FindFile(SoundId),
    /// A folder of your own samples, for the Library.
    ChooseFolder,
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
        // The BPM being typed is on the screen that just closed.
        self.typing_tempo = None;
        // A name being typed is kept as typed, and keys play pads again. Sheets close too.
        self.finish_typing();
        self.project_sheet = None;
        self.fx_pick = None;
        if !self.exporting() {
            self.export_choice.open = false;
        }
        self.os_pointer = None;
        self.changed = true;
    }

    /// Something on the full-window screen moves by itself: a pad fading, a playhead.
    pub fn os_moving(&self) -> bool {
        // An armed RECORD or OVERDUB blinks.
        self.playing()
            || self.recording == Recording::Armed
            || self.play_share().is_some()
            || self
                .lit
                .values()
                .any(|(at, _)| at.elapsed().as_secs_f32() < GLOW)
    }

    pub fn os_view(&mut self) -> View {
        let tab = self.os.unwrap_or_default();
        // The Sample tab works on the sound waiting for a pad, so it opens on that one.
        if tab == Tab::Sample {
            self.sample_takes_waiting();
        }
        let sequence = self.sequence().clone();
        let grid = self.os_grid(&sequence);
        let first = self.bank * PADS_PER_BANK;
        let pads = self.pads().to_vec();
        let chosen_pad = self.pad().cloned().unwrap_or_default();
        let chosen_name = self.name();
        let role = self.pad_role();
        let cells = (first..first + PADS_PER_BANK)
            .map(|index| {
                let key = index - first;
                // Notes and 16 Levels: every pad plays the selected sound, its own way.
                let plays = match role {
                    PadRole::Notes(scale) => {
                        Some((crate::app::note_name(self.pad_note(scale, key)), None))
                    }
                    PadRole::Levels => {
                        let (_, name, fill) = self.levels_of.play(key, 100);
                        Some((name, Some(fill)))
                    }
                    _ => None,
                };
                if let Some((plays, level)) = plays {
                    return PadCell {
                        name: chosen_name.clone(),
                        color: chosen_pad.color,
                        used: !chosen_pad.layers.is_empty(),
                        mute: chosen_pad.mute,
                        lit: if self.held.contains_key(&key) {
                            1.0
                        } else {
                            0.0
                        },
                        plays: Some(plays),
                        level,
                        does: None,
                        // Every pad plays the one sound here: its outline would say nothing.
                        wave: Default::default(),
                    };
                }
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
                    plays: None,
                    level: None,
                    does: self.pad_does(role, index),
                    // Only the Main tab draws the pads' faces.
                    wave: if tab == Tab::Main {
                        self.pad_wave(index, pad.layers.first())
                    } else {
                        Default::default()
                    },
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
            (Some(layer), Tab::Sample) => self.os_sample(layer),
            _ => None,
        };
        // What was said on one tab is not about the next: it leaves with the tab it was first
        // shown on, however that tab was left.
        if let Some((_, said)) = &self.message {
            match self.hint_on {
                Some((shown, on)) if shown == *said => {
                    if on != tab {
                        self.message = None;
                    }
                }
                _ => self.hint_on = Some((*said, tab)),
            }
        }
        // Every tab explains itself: the line under it only says what just happened.
        let hint = self
            .message
            .as_ref()
            // The tempo's hint goes with the keys it names.
            .filter(|(hint, _)| {
                hint != crate::app::tempo::TOUCH_TEMPO_HINT || self.typing_tempo.is_some()
            })
            .map(|(message, _)| said_on_touch(message))
            .unwrap_or_default();
        View {
            tab,
            light: self.light,
            playing: self.playing(),
            armed: self.recording == Recording::Armed,
            recording: self.recording == Recording::On,
            overdub: self.overdub,
            blink: crate::app::blink(),
            shift: self.shift,
            tempo: sequence.tempo,
            click: self.click_light() > 0.5,
            undo: (!self.past.is_empty(), !self.future.is_empty()),
            counter: self.playing().then(|| self.counter()),
            typing: self.typed_tempo().map(str::to_owned),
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
                naming: match self.typing() {
                    Some((crate::app::Field::Sequence(_), words)) => Some(words.to_owned()),
                    _ => None,
                },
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
            repeat: self.repeat.map(|repeat| {
                let rate = crate::app::rate_words(repeat);
                if self.latch {
                    format!("{rate} kept")
                } else {
                    rate
                }
            }),
            full: self.full,
            banks: std::array::from_fn(|bank| {
                self.pads()
                    .iter()
                    .skip(bank * PADS_PER_BANK)
                    .take(PADS_PER_BANK)
                    .any(|pad| !pad.layers.is_empty())
            }),
            chosen,
            grid,
            sample,
            sound_list: self.os_sound_list(tab),
            rec: self.os_rec(),
            pointer: self.os_pointer,
            window: self.big_screen,
            progress: self.record_progress(),
            warn: self.replacing_hits(),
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
            out: if tab == Tab::Mixer {
                self.os_out()
            } else {
                Default::default()
            },
            recorded: std::array::from_fn(|knob| {
                self.sequence()
                    .moves
                    .iter()
                    .any(|one| usize::from(one.knob) == knob)
            }),
            echo_time: self.project.mix.echo_time,
            fx_picker: if tab == Tab::Mixer {
                self.os_fx_picker()
            } else {
                None
            },
            xy: self.xy.then_some([self.master.filter, self.master.echo]),
            browser: if tab == Tab::Sounds {
                self.os_browser()
            } else {
                Default::default()
            },
            song: if tab == Tab::Song {
                self.os_song()
            } else {
                Default::default()
            },
            export: self.os_export(),
            project: self.os_project(),
            project_name: self.project.name.clone(),
            saved: self.save_state(),
            banner: self.touch_banner(),
            placing: self.placing.is_some(),
        }
    }

    /// The mode banner in the touch screen's own words. The device's line names its keys and
    /// its blinking pads; here the banner's Leave key leaves, and the pads say what they do.
    pub(super) fn touch_banner(&self) -> Option<(String, String)> {
        let (what, device) = self.banner()?;
        if let Some(take) = &self.take {
            let leave = if take.started {
                "Stop or Leave: it ends, then tap a pad for it"
            } else {
                "It starts with the first sound. Leave: cancel"
            };
            return Some((what, leave.to_owned()));
        }
        let leave = match self.pad_role() {
            PadRole::Place => {
                let fresh = self.placing.as_ref().and_then(|one| self.fresh_for(one));
                match (fresh, &self.placing) {
                    (Some(fresh), _) if fresh.take => {
                        "Empty pads say Put it here. Leave: throw the take away".to_owned()
                    }
                    (Some(_), _) => "Empty pads say Put it here. Leave: it stays in Sounds".into(),
                    (None, Some(Placing::Sound(_))) => "Empty pads say Put it here; \
                        on a used pad it takes the sound's place. Leave: cancel"
                        .into(),
                    _ => "Empty pads say Put it here. Leave: cancel".into(),
                }
            }
            PadRole::Copy { .. } => "Tap the pad to copy it to. Leave: cancel".into(),
            PadRole::Solo => "Tap pads to hear only those. Leave: off".into(),
            PadRole::Mute => "Tap pads to mute them. Leave: off".into(),
            PadRole::Clear => match self.clear_asked() {
                Some(pad) => format!(
                    "Tap {} again to remove {}. Leave: cancel",
                    Self::label_of(pad),
                    self.sound_on(pad).unwrap_or_default()
                ),
                None => "Tap a pad twice to take its sound off. Leave: off".into(),
            },
            PadRole::EraseStep => "Tap a lit step to take it away. Leave: off".into(),
            PadRole::Erase if self.playing() => {
                "Hold a pad: erases as it passes. Leave: off".into()
            }
            PadRole::Erase => "Tap a pad: all its hits go. Leave: off".into(),
            PadRole::Pick => format!(
                "Tap the pad whose sound the pads play. Now: {}",
                self.name()
            ),
            PadRole::Put(_) | PadRole::Play if !self.solo.is_empty() => {
                "Only these are heard. Leave: every pad is heard again".into()
            }
            // Muted pads say Muted on their faces here, and that is no mode to leave.
            PadRole::Play
                if self.screen == Screen::Home
                    && (self.pads().iter()).any(|pad| pad.mute && !pad.layers.is_empty()) =>
            {
                return None;
            }
            PadRole::Put(_) | PadRole::Play => "Tap a pad again to stop it. Leave: all stop".into(),
            // Notes, Soft to hard, FX pads: what the pads do, and the key that ends it.
            _ => without_keys(&device),
        };
        Some((what, leave))
    }

    /// Where the playing sequence is, counted from one: "Bar 2  Beat 3".
    fn counter(&self) -> String {
        let (beats, unit) = self.sequence().meter;
        let sixteenths = self.step_now();
        let per_beat = (16 / usize::from(unit).max(1)).max(1);
        let beat = sixteenths / per_beat;
        let beats = usize::from(beats).max(1);
        format!("Bar {}  Beat {}", beat / beats + 1, beat % beats + 1)
    }

    /// A press on the full-window screen.
    pub fn os_press(&mut self, hit: Hit, (x, y): (f32, f32)) -> Ask {
        self.changed = true;
        // A press anywhere else keeps what was typed, as a field does.
        let typing_here = matches!(
            hit.spot,
            Spot::Search | Spot::Rename | Spot::RenameSequence | Spot::Project(ProjectSpot::Name)
        );
        if self.text.is_some() && !typing_here {
            self.finish_typing();
        }
        // A press off the open effect picker shuts it, as a tap beside a list does.
        let picking = matches!(
            hit.spot,
            Spot::StripEffects(_)
                | Spot::EffectPick(_)
                | Spot::EffectAmount
                | Spot::EffectDone
                | Spot::EffectCard
        );
        if !picking {
            self.fx_pick = None;
        }
        // So does one off the BPM being typed: a whole tempo is kept, anything less is dropped.
        if !matches!(
            hit.spot,
            Spot::Tempo | Spot::TempoNudge(_) | Spot::TempoSet(_) | Spot::TempoKeys
        ) {
            self.leave_typing_tempo();
        }
        if self.project_press(hit) || self.export_press(hit) {
            return Ask::Nothing;
        }
        // The mode banner's key, over every tab.
        if hit.spot == Spot::LeaveMode {
            self.leave_mode();
            return Ask::Nothing;
        }
        if self.os == Some(Tab::Sounds)
            && let Some(ask) = self.shelf_press(hit)
        {
            return ask;
        }
        if self.tab_press(hit, (x, y), true) {
            return Ask::Nothing;
        }
        match hit.spot {
            Spot::Tab(tab) => {
                // What the last page said is not about the next one.
                if self.os != Some(tab) {
                    self.message = None;
                }
                self.os = Some(tab);
            }
            Spot::Close => self.close_os(),
            // "Play song" while one sequence plays: the song starts, rather than all stopping.
            Spot::Play if self.os == Some(Tab::Song) && self.playing() && !self.song => {
                self.press(Key::Play);
                self.press(Key::Play);
            }
            Spot::Play => self.press(Key::Play),
            Spot::Stop => self.press(Key::Stop),
            Spot::Record => self.press(Key::Record),
            Spot::Overdub => self.press(Key::Overdub),
            Spot::Tempo => self.os_from = self.sequence().tempo,
            // A BPM a click, 0.1 BPM with SHIFT held.
            Spot::TempoBy(by) => self.hold_tempo(by),
            Spot::TempoNudge(by) => self.nudge_typed_tempo(by),
            Spot::TempoSet(tempo) => self.preset_tempo(tempo),
            Spot::Tap => self.press(Key::Tap),
            Spot::Click => self.press(Key::Click),
            Spot::Undo(back) => self.undo(back),
            Spot::Bars(by) => self.edit_sequence("bars", |one| {
                let bars = match one.length {
                    Length::Bars(bars) => bars as i32 + by,
                    // A free take goes to the whole bars nearest it, so nothing played is cut.
                    Length::Free(_) => {
                        let bar =
                            f64::from(one.meter.0) * 4.0 / f64::from(one.meter.1) * f64::from(PPQ);
                        (f64::from(one.ticks()) / bar).ceil().max(1.0) as i32
                    }
                };
                one.length = Length::Bars(bars.clamp(1, 64) as u32);
            }),
            Spot::TrackMute(track) => self.edit_sequence("track mute", |one| {
                if let Some(track) = one.tracks.get_mut(track) {
                    track.mute = !track.mute;
                }
            }),
            // The selected pad moves along, as with the BANK key.
            Spot::Bank(bank) => self.show_bank(bank),
            // Higher up on a pad is harder, as on the device.
            Spot::Pad(pad) | Spot::Row(pad) => {
                let velocity = crate::screen::os::pad_velocity(hit.up(y));
                let velocity = if matches!(hit.spot, Spot::Row(_)) {
                    100
                } else {
                    velocity
                };
                self.press_pad(pad, velocity);
            }
            Spot::Value(value) => self.set_value(value, hit.across(x)),
            Spot::AddFile => return Ask::ChooseFile,
            Spot::Export(_) => self.open_export(),
            Spot::Project(_) => self.open_project_sheet(false),
            Spot::FindFile => {
                if let Some(id) = self.browse_chosen() {
                    return Ask::FindFile(id);
                }
            }
            // Each tab answers its own.
            _ => {
                let _ = self.main_press(hit)
                    || self.song_press(hit)
                    || self.grid_press(hit, (x, y))
                    || self.sample_press(hit, x)
                    || self.record_press(hit);
            }
        }
        Ask::Nothing
    }

    /// A press or drag on the Program, Mixer or Sounds tab. True if it was one of theirs.
    fn tab_press(&mut self, hit: Hit, point: (f32, f32), first: bool) -> bool {
        self.program_press(hit, point, first)
            || self.mixer_press(hit, point, first)
            || self.sounds_press(hit, point, first)
    }

    /// The pointer moved while pressed; `by` is how far from where it went down, in points.
    pub fn os_drag(&mut self, hit: Hit, (x, y): (f32, f32), by: (f32, f32)) {
        if self.tab_press(hit, (x, y), false) {
            return;
        }
        match hit.spot {
            Spot::Tempo => {
                // About 9 points a BPM: a finger can land on the tempo it wants.
                let tempo = self.os_from + f64::from(by.0 - by.1) * 0.11;
                let tempo = (tempo * 2.0).round() / 2.0;
                self.set_tempo(tempo);
            }
            Spot::Value(value) => self.set_value(value, hit.across(x)),
            _ => {
                if !(self.grid_drag(hit, (x, y)) || self.sample_drag(hit, x)) {
                    return;
                }
            }
        }
        self.changed = true;
    }

    pub fn os_release(&mut self, hit: Hit) {
        match hit.spot {
            // A click on the BPM that didn't move it lets you type one.
            Spot::Tempo if self.os.is_some() && self.sequence().tempo == self.os_from => {
                self.start_typing_tempo();
                self.say(crate::app::tempo::TOUCH_TEMPO_HINT);
            }
            Spot::Pad(pad) | Spot::Row(pad) => self.release_pad(pad),
            Spot::Key(row) => self.release_pad(KEY_HELD + row),
            Spot::Xy => self.end_xy(),
            Spot::TempoBy(_) => self.tempo_held = None,
            _ => {}
        }
        self.os_paint = None;
        self.os_stretch = None;
        self.os_grab = None;
        self.last_edit = None;
        self.changed = true;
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
            Value::Fine => {
                let cents = (share * 100.0 - 50.0).round() as i8;
                self.edit_layer("fine", |layer| layer.cents = cents);
            }
            Value::Threshold => self.set_threshold(share),
            Value::Sense => {
                self.sense = share as f32;
                self.changed = true;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::Event;
    use crate::screen::os::draw;

    pub(super) fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-os-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let wake: crate::app::worker::Wake = std::sync::Arc::new(|| {});
        crate::app::test_kit::seed(&home);
        App::new(&home, None, 48_000, &wake)
    }

    fn find(app: &mut App, spot: impl Fn(&Spot) -> bool) -> Hit {
        let view = app.os_view();
        let (_, hits) = draw(&view, (1080, 800), 1.0);
        hits.into_iter()
            .find(|hit| spot(&hit.spot))
            .expect("the page shows it")
    }

    /// Opens `tab` and finds a spot drawn on it.
    pub(super) fn find_on(app: &mut App, tab: Tab, wanted: impl Fn(&Spot) -> bool) -> Hit {
        app.open_os();
        app.os = Some(tab);
        let (_, hits) = draw(&app.os_view(), (1270, 600), 1.2);
        hits.into_iter()
            .find(|hit| wanted(&hit.spot))
            .expect("the spot is drawn")
    }

    pub(super) fn middle(hit: Hit) -> (f32, f32) {
        let [x, y, w, h] = hit.rect;
        (x + w / 2.0, y + h / 2.0)
    }

    #[test]
    fn shift_repeat_keeps_a_pad_going_until_it_is_pressed_again() {
        use crate::app::Key;
        let mut app = app();
        app.press(Key::Shift);
        app.press(Key::Repeat);
        assert!(app.latch && app.repeat.is_some());
        app.press_pad(2, 100);
        app.release_pad(2);
        assert_eq!(app.latched.len(), 1);
        app.press_pad(2, 100);
        app.release_pad(2);
        assert!(app.latched.is_empty());
        app.press_pad(3, 100);
        app.release_pad(3);
        // Repeat off lets go of everything.
        while app.repeat.is_some() {
            app.press(Key::Repeat);
        }
        assert!(!app.latch && app.latched.is_empty());
    }

    #[test]
    fn the_pads_say_what_they_play_with_notes_or_levels_on() {
        use crate::app::Key;
        let mut app = app();
        assert!(app.os_view().pads.iter().all(|pad| pad.plays.is_none()));
        app.press(Key::Notes);
        let pads = app.os_view().pads;
        // Minor from C: the ninth pad is the sound as recorded, the pads below go down.
        assert_eq!(pads[8].plays.as_deref(), Some("C3"));
        assert_eq!(pads[10].plays.as_deref(), Some("D#3"));
        assert_eq!(pads[15].plays.as_deref(), Some("C4"));
        assert_eq!(pads[7].plays.as_deref(), Some("A#2"));
        assert_eq!(pads[1].plays.as_deref(), Some("C2"));
        app.press(Key::Levels);
        let pads = app.os_view().pads;
        assert_eq!(pads[0].plays.as_deref(), Some("Level 7"));
        assert_eq!(pads[15].level, Some(1.0));
        app.press(Key::Repeat);
        assert_eq!(app.os_view().repeat.as_deref(), Some("1/16"));
    }

    #[test]
    fn layers_split_soft_to_hard_without_gaps() {
        use crate::app::pages::PAD_PAGES;
        use crate::project::model::{Layer, Origin, Sound, SoundId};
        let mut app = app();
        let sound = Sound {
            name: String::new(),
            file: String::new(),
            frames: 100,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: Origin::File,
        };
        app.select(40);
        app.edit_pad("test", |pad| {
            pad.layers = vec![Layer::whole(SoundId(99), &sound); 3];
        });
        // All play together until split.
        let card = &app.os_cards()[5];
        assert_eq!(card.ranges, [(1, 127); 3]);
        app.os = Some(Tab::Program);
        app.set_card(5, 3, 1.0);
        let ranges = app.os_cards()[5].ranges.clone();
        assert_eq!(ranges, [(1, 42), (43, 84), (85, 127)]);
        // Moving where the second starts moves where the first ends.
        app.selection.layer = 1;
        app.set_pad_dial_at(PAD_PAGES.len() - 1, 1, 60.0 / 126.0);
        let ranges = app.os_cards()[5].ranges.clone();
        assert_eq!(ranges[0], (1, 60));
        assert_eq!(ranges[1], (61, 84));
        // Clicking a band picks its layer.
        let band = find_on(&mut app, Tab::Program, |spot| {
            *spot
                == Spot::Choose {
                    card: 5,
                    index: 0,
                    pick: 2,
                }
        });
        app.os_press(band, middle(band));
        assert_eq!(app.selection.layer, 2);
    }

    #[test]
    fn the_octave_moves_every_pad_and_its_name() {
        let mut app = app();
        app.press(crate::app::Key::Notes);
        app.set_card(crate::app::pages::PAD_PAGES.len() + 1, 4, 1.0);
        assert_eq!(app.octave, 2);
        assert_eq!(app.os_view().pads[8].plays.as_deref(), Some("C5"));
        assert_eq!(app.pad_note(0, 8), 24);
    }

    #[test]
    fn dynamics_is_set_on_the_shape_card() {
        let mut app = app();
        app.select(0);
        if app.selection.layer_of(&app.project).is_none() {
            return;
        }
        app.set_card(1, 3, 0.0);
        assert_eq!(app.pad().map(|pad| pad.dynamics), Some(0.0));
        assert_eq!(app.os_cards()[1].controls[3].value, "Off");
    }

    #[test]
    fn the_bank_keys_show_which_banks_have_sounds() {
        use crate::project::model::{Layer, Origin, Sound, SoundId};
        let mut app = app();
        let sound = Sound {
            name: String::new(),
            file: String::new(),
            frames: 100,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: Origin::File,
        };
        app.select(2 * PADS_PER_BANK + 5);
        app.edit_pad("test", |pad| {
            pad.layers = vec![Layer::whole(SoundId(99), &sound)]
        });
        let banks = app.os_view().banks;
        assert!(banks[2]);
        assert!(!banks[7]);
    }

    #[test]
    fn the_top_bar_clicks_and_takes_back_on_the_device_screen() {
        let mut app = app();
        // The click starts off, and its key turns it on and off again.
        assert!(!app.os_view().click);
        let click = find_on(&mut app, Tab::Main, |spot| *spot == Spot::Click);
        app.os_press(click, middle(click));
        assert!(app.os_view().click);
        app.os_press(click, middle(click));
        assert!(!app.os_view().click);
        // Undo is only a key once there is something to take back.
        let drawn = |app: &mut App, back: bool| {
            app.open_os();
            let (_, hits) = draw(&app.os_view(), (1270, 600), 1.2);
            hits.into_iter().find(|hit| hit.spot == Spot::Undo(back))
        };
        assert!(drawn(&mut app, true).is_none());
        let before = app.pad().map(|pad| pad.mode);
        app.os = Some(Tab::Main);
        let looped = find_on(&mut app, Tab::Main, |spot| *spot == Spot::Mode(2));
        app.os_press(looped, middle(looped));
        assert_ne!(app.pad().map(|pad| pad.mode), before);
        let undo = drawn(&mut app, true).expect("undo is a key now");
        app.os_press(undo, middle(undo));
        assert_eq!(app.pad().map(|pad| pad.mode), before);
        assert!(drawn(&mut app, false).is_some());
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
        app.os_drag(tempo, middle(tempo), (0.0, -90.0));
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
    fn no_tab_needs_a_line_of_help() {
        let mut app = app();
        app.open_os();
        for tab in [
            Tab::Main,
            Tab::Grid,
            Tab::Song,
            Tab::Sample,
            Tab::Program,
            Tab::Mixer,
            Tab::Sounds,
        ] {
            app.os = Some(tab);
            assert_eq!(app.os_view().hint, "", "{tab:?}");
        }
    }

    #[test]
    fn a_typed_tempo_shows_in_its_field() {
        let mut app = app();
        app.open_os();
        assert_eq!(app.os_view().typing, None);
        app.start_typing_tempo();
        app.type_tempo(crate::app::tempo::TypeKey::Digit(9));
        assert_eq!(app.os_view().typing.as_deref(), Some("9"));
        assert_eq!(app.os_view().hint, "");
    }

    #[test]
    fn typing_a_tempo_keeps_the_bpm_shown_and_a_tap_elsewhere_leaves_it() {
        let mut app = app();
        app.open_os();
        let was = app.sequence().tempo;
        let field = find(&mut app, |spot| *spot == Spot::Tempo);
        app.os_press(field, middle(field));
        app.os_release(field);
        // Nothing typed yet: the BPM is still there, selected, for what is typed to replace.
        let view = app.os_view();
        assert_eq!((view.typing.as_deref(), view.tempo), (Some(""), was));
        // Another tab: nothing was typed, so the tempo stays and the field is plain again.
        let grid = find(&mut app, |spot| *spot == Spot::Tab(Tab::Grid));
        app.os_press(grid, middle(grid));
        assert_eq!((app.typed_tempo(), app.sequence().tempo), (None, was));
        // A whole tempo typed is kept when the next tap lands elsewhere.
        app.os_press(field, middle(field));
        app.os_release(field);
        for digit in [9, 2] {
            app.type_tempo(crate::app::tempo::TypeKey::Digit(digit));
        }
        let bars = find(&mut app, |spot| *spot == Spot::Bars(1));
        app.os_press(bars, middle(bars));
        assert_eq!((app.typed_tempo(), app.sequence().tempo), (None, 92.0));
    }

    #[test]
    fn stop_on_the_top_bar_turns_overdub_off_as_the_key_does() {
        let mut app = app();
        app.open_os();
        let overdub = find(&mut app, |spot| *spot == Spot::Overdub);
        app.os_press(overdub, middle(overdub));
        assert!(app.os_view().overdub);
        let stop = find(&mut app, |spot| *spot == Spot::Stop);
        app.os_press(stop, middle(stop));
        assert!(!app.os_view().overdub);
        // The same on the device's own keys.
        app.press(Key::Overdub);
        app.press(Key::Play);
        app.press(Key::Stop);
        assert!(!app.os_view().overdub);
    }

    #[test]
    fn change_sound_opens_sounds_on_the_selected_pad() {
        let mut app = app();
        app.select(2);
        let change = find_on(&mut app, Tab::Main, |spot| *spot == Spot::ChangeSound);
        app.os_press(change, middle(change));
        assert_eq!(app.os, Some(Tab::Sounds));
        assert_eq!(app.os_view().browser.pad, "A03");
    }

    fn hit(app: &mut App, pad: u8, position: u64) {
        app.played(crate::audio::engine::Report::Hit {
            pad,
            velocity: 100,
            tune: 0,
            live: true,
            position,
            clock: 0,
            shape: Default::default(),
        });
    }

    #[test]
    fn recording_again_keeps_the_pads_not_played() {
        let mut app = app();
        let pads = |app: &App| -> Vec<(u8, u32)> {
            let mut all: Vec<_> = app.sequence().tracks[0]
                .events
                .iter()
                .map(|event| (event.pad, event.tick))
                .collect();
            all.sort_unstable();
            all
        };
        app.sequence_mut_for_test().tracks[0].events.clear();
        app.recording = Recording::On;
        app.start_pass();
        hit(&mut app, 0, 0);
        hit(&mut app, 1, 6000);
        // A second take plays only pad 1: pad 0 stays, pad 1 starts over.
        app.start_pass();
        hit(&mut app, 1, 12_000);
        assert_eq!(pads(&app), [(0, 0), (1, 480)]);
        // Overdub adds to what is there.
        app.recording = Recording::Off;
        app.overdub = true;
        hit(&mut app, 1, 24_000);
        assert_eq!(pads(&app), [(0, 0), (1, 480), (1, 960)]);
    }

    #[test]
    fn record_over_hits_warns_on_the_touch_screen_and_says_what_it_replaced() {
        let mut app = app();
        let events = &mut app.sequence_mut_for_test().tracks[0].events;
        events.clear();
        for (pad, tick) in [(2, 0), (2, 480), (2, 960), (1, 240)] {
            events.push(Event {
                tick,
                pad,
                velocity: 100,
                tune: 0,
                length: 120,
                chance: 100,
                ratchet: 1,
                shape: Default::default(),
            });
        }
        app.open_os();
        let record = find(&mut app, |spot| *spot == Spot::Record);
        app.os_press(record, middle(record));
        // Armed over a beat: the line the touch screen shows warns, in the accent colour.
        let view = app.os_view();
        let (_, words) = view.progress.expect("armed");
        assert!(
            words.contains("replace their old hits. OVERDUB keeps them"),
            "{words}"
        );
        assert!(view.warn);
        // The take plays two pads over: three hits of one, one of the other go.
        app.recording = Recording::On;
        app.start_pass();
        hit(&mut app, 2, 0);
        hit(&mut app, 1, 6000);
        assert!(app.os_view().warn);
        let now = std::time::Instant::now();
        app.record_pass = Some((now - std::time::Duration::from_secs(2), now));
        app.tick();
        let hint = app.os_view().hint;
        let (two, one) = (app.sound_on(2).unwrap(), app.sound_on(1).unwrap());
        assert_eq!(
            hint,
            format!("Replaced 4 hits on {two}, {one}. UNDO brings them back")
        );
        assert!(!app.os_view().warn);
    }

    #[test]
    fn overdub_never_warns_and_an_empty_sequence_just_waits() {
        let mut app = app();
        app.sequence_mut_for_test().tracks[0].events.clear();
        app.press(Key::Record);
        let (_, words) = app.record_progress().unwrap();
        assert!(
            words.starts_with("Waiting for your first hit, then"),
            "{words}"
        );
        assert!(!app.replacing_hits());
        app.press(Key::Stop);
        hit_on(&mut app);
        app.press(Key::Overdub);
        assert!(!app.replacing_hits());
    }

    pub(in crate::app::os) fn hit_on(app: &mut App) {
        app.sequence_mut_for_test().tracks[0].events.push(Event {
            tick: 0,
            pad: 0,
            velocity: 100,
            tune: 0,
            length: 120,
            chance: 100,
            ratchet: 1,
            shape: Default::default(),
        });
    }

    #[test]
    fn typing_a_tempo_shows_keys_to_set_it_by_touch() {
        let mut app = app();
        app.open_os();
        app.set_tempo(100.0);
        assert!(
            (draw(&app.os_view(), (1080, 800), 1.0).1.iter())
                .all(|hit| !matches!(hit.spot, Spot::TempoNudge(_) | Spot::TempoSet(_)))
        );
        let field = find(&mut app, |spot| *spot == Spot::Tempo);
        app.os_press(field, middle(field));
        app.os_release(field);
        // A step key moves the tempo and typing goes on, for another key or digits.
        let up = find(&mut app, |spot| *spot == Spot::TempoNudge(10));
        assert!(up.rect[3] >= 44.0, "big enough for a finger");
        app.os_press(up, middle(up));
        app.os_release(up);
        assert_eq!(app.sequence().tempo, 110.0);
        assert_eq!(app.typed_tempo(), Some(""));
        let down = find(&mut app, |spot| *spot == Spot::TempoNudge(-1));
        app.os_press(down, middle(down));
        assert_eq!(app.sequence().tempo, 109.0);
        // What was typed counts: 9 then 0 and -1 makes 89.
        app.type_tempo(crate::app::tempo::TypeKey::Digit(9));
        app.type_tempo(crate::app::tempo::TypeKey::Digit(0));
        app.os_press(down, middle(down));
        assert_eq!(app.sequence().tempo, 89.0);
        // A common tempo is set at once, and typing ends.
        let ninety = find(&mut app, |spot| *spot == Spot::TempoSet(90));
        app.os_press(ninety, middle(ninety));
        app.os_release(ninety);
        assert_eq!((app.sequence().tempo, app.typed_tempo()), (90.0, None));
        // The keyboard still works.
        app.start_typing_tempo();
        for digit in [1, 3, 5] {
            app.type_tempo(crate::app::tempo::TypeKey::Digit(digit));
        }
        app.type_tempo(crate::app::tempo::TypeKey::Done);
        assert_eq!(app.sequence().tempo, 135.0);
    }

    #[test]
    fn holding_the_tempo_plus_keeps_stepping_until_let_go() {
        let mut app = app();
        app.open_os();
        app.set_tempo(100.0);
        let more = find(&mut app, |spot| *spot == Spot::TempoBy(1));
        app.os_press(more, middle(more));
        assert_eq!(app.sequence().tempo, 101.0);
        assert!(app.next_wake().is_some());
        // Held well past the wait: it stepped on, by one and then by five.
        let (by, _, _) = app.tempo_held.unwrap();
        app.tempo_held = Some((
            by,
            std::time::Instant::now() - std::time::Duration::from_secs(2),
            0,
        ));
        app.tick();
        assert!(app.sequence().tempo > 120.0, "{}", app.sequence().tempo);
        app.os_release(more);
        let now = app.sequence().tempo;
        app.tick();
        assert_eq!(app.sequence().tempo, now);
        assert!(app.tempo_held.is_none());
    }

    #[test]
    fn a_six_eight_bar_is_two_beats_of_six() {
        let mut app = app();
        app.sequence_mut_for_test().meter = (6, 8);
        assert_eq!((app.bar_steps(), app.beat_steps()), (12, 6));
        app.sequence_mut_for_test().meter = (3, 4);
        assert_eq!((app.bar_steps(), app.beat_steps()), (12, 4));
    }

    #[test]
    fn a_free_take_becomes_whole_bars_without_losing_any() {
        let mut app = app();
        app.sequence_mut_for_test().length = Length::Free(4.5);
        let less = find_on(&mut app, Tab::Grid, |spot| *spot == Spot::Bars(-1));
        app.os_press(less, middle(less));
        assert_eq!(app.sequence().length, Length::Bars(3));
    }

    fn ticks_of(app: &App, pad: u8) -> Vec<u32> {
        let mut ticks: Vec<_> = app.sequence().tracks[0]
            .events
            .iter()
            .filter(|event| event.pad == pad)
            .map(|event| event.tick)
            .collect();
        ticks.sort_unstable();
        ticks
    }

    fn press_tool(app: &mut App, tool: crate::screen::os::GridTool) {
        let key = find_on(app, Tab::Grid, |spot| *spot == Spot::Tool(tool));
        app.os_press(key, middle(key));
    }

    #[test]
    fn the_edit_row_moves_fixes_and_doubles_the_pads_hits() {
        use crate::screen::os::GridTool;
        let mut app = app();
        app.sequence_mut_for_test().tracks[0].events.clear();
        app.sequence_mut_for_test().swing = 0.5;
        app.sequence_mut_for_test().length = Length::Bars(2);
        app.recording = Recording::On;
        app.start_pass();
        app.grid = 0;
        hit(&mut app, 0, 300);
        hit(&mut app, 0, 12_100);
        app.recording = Recording::Off;
        app.select(0);
        assert_eq!(ticks_of(&app, 0), [12, 484]);
        // Back to 1/16, then onto it.
        let snap = find_on(&mut app, Tab::Grid, |spot| *spot == Spot::Snap(1));
        app.os_press(snap, middle(snap));
        press_tool(&mut app, GridTool::FixTiming);
        assert_eq!(ticks_of(&app, 0), [0, 480]);
        press_tool(&mut app, GridTool::Later);
        assert_eq!(ticks_of(&app, 0), [240, 720]);
        press_tool(&mut app, GridTool::Earlier);
        press_tool(&mut app, GridTool::Earlier);
        assert_eq!(ticks_of(&app, 0), [240, 7440]);
        press_tool(&mut app, GridTool::Double);
        assert_eq!(app.sequence().length, Length::Bars(4));
        assert_eq!(ticks_of(&app, 0), [240, 7440, 7920, 15_120]);
        press_tool(&mut app, GridTool::Clear);
        assert!(ticks_of(&app, 0).is_empty());
    }

    #[test]
    fn a_finer_snap_shows_more_cells() {
        let mut app = app();
        app.open_os();
        app.os = Some(Tab::Grid);
        let sequence = app.sequence().clone();
        assert_eq!(app.os_grid(&sequence).total, 16);
        app.grid = PPQ / 8;
        assert_eq!(app.os_grid(&sequence).total, 32);
        app.grid = PPQ / 6;
        let grid = app.os_grid(&sequence);
        assert_eq!((grid.total, grid.bar, grid.beat), (24, 24, 6));
    }

    #[test]
    fn a_note_is_drawn_longer_by_dragging_right() {
        let mut app = app();
        app.select(4);
        app.open_os();
        app.os = Some(Tab::Grid);
        let notes = find(&mut app, |spot| *spot == Spot::Notes);
        app.os_press(notes, middle(notes));
        let cells = find(&mut app, |spot| matches!(spot, Spot::Cells { .. }));
        let [x, y, w, h] = cells.rect;
        let step = w / app.os_view().grid.steps as f32;
        let bottom = y + h - 2.0;
        let note = |app: &App| {
            app.sequence().tracks[0]
                .events
                .iter()
                .find(|event| event.pad == 4 && event.tune == 0 && event.tick == STEP)
                .map(|event| event.length)
        };
        app.os_press(cells, (x + step * 1.5, bottom));
        app.os_drag(cells, (x + step * 4.5, bottom), (step * 3.0, 0.0));
        app.os_release(cells);
        assert_eq!(note(&app), Some(STEP * 4));
        // Pressing where it runs on moves its end; pressing its start takes it away.
        app.os_press(cells, (x + step * 3.5, bottom));
        app.os_drag(cells, (x + step * 2.5, bottom), (-step, 0.0));
        app.os_release(cells);
        assert_eq!(note(&app), Some(STEP * 2));
        app.os_press(cells, (x + step * 1.5, bottom));
        app.os_release(cells);
        assert_eq!(note(&app), None);
    }

    #[test]
    fn the_lane_also_sets_chance_roll_and_length() {
        let mut app = app();
        app.open_os();
        app.os = Some(Tab::Grid);
        let cells = find(&mut app, |spot| matches!(spot, Spot::Cells { .. }));
        let [x, y, _, _] = cells.rect;
        if !app.has_hit(app.bank * PADS_PER_BANK, 0, None) {
            app.os_press(cells, (x + 1.0, y + 1.0));
            app.os_release(cells);
        }
        let first = |app: &App| {
            app.sequence().tracks[0]
                .events
                .iter()
                .find(|event| event.pad as usize == app.selection.pad && event.tick < STEP)
                .copied()
                .unwrap()
        };
        for (kind, share) in [(1, 0.5), (2, 0.5), (3, 0.5)] {
            let key = find(&mut app, |spot| *spot == Spot::LaneKind(kind));
            app.os_press(key, middle(key));
            let lane = find(&mut app, |spot| matches!(spot, Spot::Lane { .. }));
            let [lx, ly, _, lh] = lane.rect;
            // Where a bar that full has its handle, as drawn.
            let y = ly + lh - 2.0 - share * (lh - 18.0);
            assert!((crate::screen::os::lane_level(lane.rect, y) - share).abs() < 1e-4);
            app.os_press(lane, (lx + 1.0, y));
            app.os_release(lane);
        }
        let event = first(&app);
        assert!((45..=55).contains(&event.chance), "{}", event.chance);
        assert_eq!(event.ratchet, 4);
        // A tap on Length steps one length on, from a sixteenth to an eighth, and says so.
        assert_eq!(event.length, PPQ / 2);
        assert_eq!(app.message.as_ref().unwrap().0, "Length 1/8");
        let view = app.os_view();
        assert_eq!(view.grid.lane_kind, 3);
        assert_eq!(view.grid.marks[0][0].1, 4);
        assert_eq!(crate::screen::os::lane_words(3, view.grid.lane[0]), "1/8");
        // The hit shows how long it lasts: two cells of the grid.
        assert_eq!(view.grid.lengths[0][0], 2.0);
        // Dragged, it goes by height: halfway is a quarter note, as on the Length knob.
        let lane = find(&mut app, |spot| matches!(spot, Spot::Lane { .. }));
        let [lx, ly, _, lh] = lane.rect;
        app.os_drag(
            lane,
            (lx + 1.0, ly + lh - 2.0 - 0.5 * (lh - 18.0)),
            (0.0, -4.0),
        );
        assert_eq!(first(&app).length, PPQ);
        assert_eq!(
            crate::screen::os::lane_words(3, app.os_view().grid.lane[0]),
            "1/4"
        );
    }

    #[test]
    fn taps_on_the_length_lane_step_through_every_length_and_round() {
        let mut app = app();
        app.open_os();
        app.os = Some(Tab::Grid);
        let cells = find(&mut app, |spot| matches!(spot, Spot::Cells { .. }));
        let [x, y, _, _] = cells.rect;
        if !app.has_hit(app.bank * PADS_PER_BANK, 0, None) {
            app.os_press(cells, (x + 1.0, y + 1.0));
            app.os_release(cells);
        }
        let key = find(&mut app, |spot| *spot == Spot::LaneKind(3));
        app.os_press(key, middle(key));
        let lane = find(&mut app, |spot| matches!(spot, Spot::Lane { .. }));
        // Near the top, where a drag would make it a whole bar: a tap only steps one on.
        let (lx, ly) = (lane.rect[0] + 1.0, lane.rect[1] + 10.0);
        let mut seen = Vec::new();
        for _ in 0..crate::screen::os::NOTE_LENGTHS.len() {
            app.os_press(lane, (lx, ly));
            app.os_release(lane);
            seen.push(app.message.as_ref().unwrap().0.clone());
        }
        assert_eq!(
            seen,
            ["1/8", "3/16", "1/4", "3/8", "1/2", "3/4", "1 bar", "1/16"]
                .map(|one| format!("Length {one}"))
        );
    }

    #[test]
    fn play_while_armed_counts_in_before_it_records() {
        let mut app = app();
        app.press(Key::Record);
        assert_eq!(app.recording, Recording::Armed);
        app.press(Key::Play);
        assert_eq!(app.recording, Recording::On);
        assert!(app.counting_in());
        assert!(app.record_progress().unwrap().1.starts_with("Count-in"));
        let before = app.sequence().tracks[0].events.len();
        hit(&mut app, 3, 0);
        assert_eq!(app.sequence().tracks[0].events.len(), before);
    }

    #[test]
    fn a_sequence_is_renamed_copied_and_deleted_from_the_main_tab() {
        let mut app = app();
        let delete = |app: &mut App| {
            app.open_os();
            app.os = Some(Tab::Main);
            let (_, hits) = draw(&app.os_view(), (1080, 800), 1.0);
            hits.into_iter()
                .find(|hit| hit.spot == Spot::DeleteSequence)
        };
        // One sequence can't be deleted.
        assert!(delete(&mut app).is_none());
        let rename = find_on(&mut app, Tab::Main, |spot| *spot == Spot::RenameSequence);
        app.os_press(rename, middle(rename));
        assert!(app.os_view().sequence.naming.is_some());
        for _ in 0..20 {
            app.type_text(crate::app::TextKey::Erase);
        }
        app.type_text(crate::app::TextKey::Text("Verse".into()));
        app.type_text(crate::app::TextKey::Done);
        assert_eq!(app.sequence().name, "Verse");
        let copy = find_on(&mut app, Tab::Main, |spot| *spot == Spot::CopySequence);
        app.os_press(copy, middle(copy));
        assert_eq!(app.project.sequences.len(), 2);
        assert_eq!(app.sequence().name, "Verse copy");
        assert_eq!(
            app.sequence().tracks[0].events,
            app.project.sequences[0].tracks[0].events
        );
        app.project.song = vec![crate::project::model::SongStep {
            sequence: app.sequence().id,
            repeats: 2,
        }];
        app.show_sequence(0);
        let delete = delete(&mut app).expect("two can lose one");
        app.os_press(delete, middle(delete));
        assert_eq!(app.project.sequences.len(), 1);
        assert_eq!(app.sequence().name, "Verse copy");
        assert!(app.project.song.is_empty() || app.project.song[0].sequence == app.sequence().id);
        app.undo(true);
        assert_eq!(app.project.sequences.len(), 2);
    }

    #[test]
    fn swing_is_set_on_the_grid_and_off_beats_lean_with_it() {
        let mut app = app();
        app.sequence_mut_for_test().swing = 0.5;
        app.sequence_mut_for_test().tracks[0].events = vec![crate::project::model::Event {
            tick: STEP,
            pad: 0,
            velocity: 100,
            tune: 0,
            length: STEP,
            chance: 100,
            ratchet: 1,
            shape: Default::default(),
        }];
        let more = find_on(&mut app, Tab::Grid, |spot| *spot == Spot::SwingBy(1));
        for _ in 0..4 {
            app.os_press(more, middle(more));
        }
        assert!((app.sequence().swing - 0.58).abs() < 1e-9);
        let sequence = app.sequence().clone();
        let grid = app.os_grid(&sequence);
        assert!((grid.late[0][1] - 0.16).abs() < 1e-4, "{}", grid.late[0][1]);
        // Straight has no key to go lower.
        app.sequence_mut_for_test().swing = 0.5;
        let (_, hits) = draw(&app.os_view(), (1270, 600), 1.2);
        assert!(!hits.iter().any(|hit| hit.spot == Spot::SwingBy(-1)));
    }
}
