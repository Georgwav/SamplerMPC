//! The MIDI ports on the back: MIDI IN plays the pads and learns a controller's knobs,
//! SYNC chooses whose clock the beat follows, MIDI OUT sends the pads and the clock on.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{App, PADS_PER_BANK, Recording, Screen};
use crate::audio::engine::{Command, Report};
use crate::audio::midi::{self, Message, Order, Out, Target, Tempo, route};
use crate::project::model::PPQ;
use crate::project::store;

/// What a MIDI key held down is known by, apart from the pads and the piano roll.
const MIDI_KEYS: usize = 2000;

/// The device's knobs a controller can turn, in the order they are learned:
/// the three above the screen, then VOLUME.
const LEARNED: usize = 4;

/// The tempo is written no more often than this while it follows a clock.
const FOLLOW_EVERY: Duration = Duration::from_millis(100);

/// A note heard this soon after MIDI OUT sent it is MIDI OUT's own, come back.
const ECHO: Duration = Duration::from_millis(30);

/// What is kept of MIDI between runs.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// Per knob, the controller that turns it: channel and number.
    knobs: [Option<(u8, u8)>; LEARNED],
    /// The beat follows a MIDI clock instead of its own.
    follow: bool,
    /// Where MIDI OUT goes: None is off, "" other apps, else a port by name.
    out: Option<String>,
}

impl Saved {
    fn path() -> PathBuf {
        store::support().join("midi.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .filter(|_| !cfg!(test))
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_else(|| Self {
                out: Some(String::new()),
                ..Self::default()
            })
    }

    fn save(&self) {
        if cfg!(test) {
            return;
        }
        if let Ok(text) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::create_dir_all(store::support());
            // Written beside and swapped in, so a crash never leaves half a file.
            let part = Self::path().with_extension("part");
            if std::fs::write(&part, text).is_ok() {
                let _ = std::fs::rename(part, Self::path());
            }
        }
    }

    fn target(&self) -> Target {
        match self.out.as_deref() {
            None => Target::Off,
            Some("") => Target::Apps,
            Some(name) => Target::Port(name.to_owned()),
        }
    }
}

/// Everything MIDI beyond the notes.
#[derive(Default)]
pub struct Link {
    saved: Saved,
    out: Option<Out>,
    /// While learning, the knob the next controller turned will turn.
    learning: Option<usize>,
    tempo: Tempo,
    /// Pulses of the clock since it said Start, while it did.
    pulses: Option<u64>,
    /// How far behind the clock the beat is, in beats, smoothed.
    behind: f64,
    wrote: Option<Instant>,
    /// The tempo MIDI OUT was last told.
    told: f64,
    /// Seen to start by the clock, so only the clock stops it.
    started: bool,
    /// The notes each pad held by hand has sent.
    held: HashMap<u8, Vec<u8>>,
    /// When MIDI OUT last sent each note, to know it if a loop sends it straight back.
    sent: HashMap<u8, Instant>,
}

impl App {
    /// Opens MIDI out and what was learned before; MIDI in is opened by `listen_midi`.
    pub(super) fn open_midi_out(&mut self) {
        self.link.saved = Saved::load();
        let status = self
            .remote
            .as_ref()
            .map(|remote| Arc::clone(&remote.status));
        self.link.out = Out::open(status, self.rate, self.link.saved.target());
        if let Some(out) = &self.link.out {
            out.send(Order::Clock(!self.link.saved.follow));
        }
    }

    /// Takes in what came over MIDI since the last moment.
    pub(super) fn follow_midi(&mut self) {
        let heard: Vec<_> = self
            .midi_in
            .as_ref()
            .map(|midi| midi.heard().collect())
            .unwrap_or_default();
        for (at, message, played) in heard {
            self.already_played = played;
            self.heard(at, message);
            self.already_played = false;
        }
        self.route.store(self.route(), Relaxed);
        if self.link.saved.follow {
            self.follow_clock();
        }
        let tempo = self.sequence().tempo;
        if let Some(out) = &self.link.out
            && tempo != self.link.told
        {
            out.send(Order::Tempo(tempo));
            self.link.told = tempo;
        }
    }

    /// Whether a MIDI note may play its pad straight from the MIDI thread: only when
    /// pressing a pad would do nothing else that changes what is heard.
    fn route(&self) -> u32 {
        let special = self.copy
            || self.soloing
            || self.erase
            || self.mute
            || self.xy
            || self.levels
            || self.scale.is_some()
            || self.screen == Screen::Steps && !self.shift
            // The first hit starts the recording, so it must come after Play.
            || self.recording == Recording::Armed;
        let bank = (self.bank * PADS_PER_BANK) as u32 & route::BANK;
        let full = if self.full { route::FULL } else { 0 };
        bank | full | if special { 0 } else { route::PLAIN }
    }

    /// One message from MIDI IN, which arrived `at`.
    fn heard(&mut self, at: Instant, message: Message) {
        match message {
            // MIDI OUT to a port that loops back (such as the IAC bus) would otherwise
            // play each note again, forever.
            // Only presses are dropped: a let-go always gets through, so nothing sticks.
            Message::Note((true, note, _))
                if self
                    .link
                    .saved
                    .out
                    .as_deref()
                    .is_some_and(|out| !out.is_empty())
                    && self
                        .link
                        .sent
                        .get(&note)
                        .is_some_and(|sent| at.saturating_duration_since(*sent) < ECHO) => {}
            // Pads 36 to 51 play the pads, unless Notes is on: then, as every other key,
            // they play the selected pad at that pitch, with 60 the sound as recorded.
            Message::Note((on, note, velocity)) => match midi::pad(note) {
                Some(pad) if self.scale.is_none() => {
                    if on {
                        self.press_pad(pad, velocity);
                    } else {
                        self.release_pad(pad);
                    }
                }
                _ => {
                    let key = MIDI_KEYS + usize::from(note);
                    if on {
                        let velocity = if self.full { 127 } else { velocity };
                        self.play_tune(key, note as i8 - 60, velocity);
                    } else if let Some(pad) =
                        midi::pad(note).filter(|pad| self.held.contains_key(pad))
                    {
                        // Pressed as a pad before Notes came on: it is let go as one.
                        self.release_pad(pad);
                    } else {
                        self.release_pad(key);
                    }
                }
            },
            Message::Control(channel, number, value) => self.controlled(channel, number, value),
            _ if !self.link.saved.follow => {}
            Message::Clock => {
                self.link.tempo.pulse(at);
                if let Some(pulses) = &mut self.link.pulses {
                    *pulses += 1;
                }
            }
            // Play always starts from the top, so Continue does too.
            Message::Start | Message::Continue => {
                if self.playing() {
                    self.stop();
                }
                self.song = self.screen == Screen::Song && !self.project.song.is_empty();
                self.send_pattern();
                self.send(Command::Play);
                self.link.pulses = Some(0);
                self.link.behind = 0.0;
                self.link.started = true;
                self.changed = true;
            }
            Message::Stop => {
                self.link.pulses = None;
                if self.link.started && self.playing() {
                    self.stop();
                }
                self.link.started = false;
            }
        }
    }

    /// Sets the tempo to the clock's, a touch faster or slower until the beat lines up with it.
    fn follow_clock(&mut self) {
        let Some(measured) = self.link.tempo.bpm() else {
            return;
        };
        let mut tempo = measured;
        let per_beat =
            crate::project::pattern::frames_per_tick(self.sequence(), self.rate) * f64::from(PPQ);
        if let (Some(pulses @ 1..), Some(last), true, false) = (
            self.link.pulses,
            self.link.tempo.last(),
            self.playing(),
            self.song,
        ) {
            // The clock's first pulse after Start is the downbeat.
            let pulse = 60.0 / measured / midi::PULSES;
            let since = (last.elapsed().as_secs_f64() / pulse).min(1.0);
            let clock = (pulses as f64 - 1.0 + since) / midi::PULSES;
            let ours = self.position() as f64 / per_beat;
            let length = f64::from(self.sequence().ticks()) / f64::from(PPQ);
            let behind = midi::wrap(clock - ours, length);
            self.link.behind += (behind - self.link.behind) * 0.2;
            tempo *= 1.0 + midi::catch_up(self.link.behind);
        }
        let tempo = ((tempo * 100.0).round() / 100.0).clamp(40.0, 240.0);
        let now = Instant::now();
        if (tempo - self.sequence().tempo).abs() >= 0.01
            && self
                .link
                .wrote
                .is_none_or(|wrote| now - wrote >= FOLLOW_EVERY)
        {
            self.link.wrote = Some(now);
            // The clock's tempo is not an edit: it would fill undo ten times a second.
            self.project.sequences[self.selection.sequence].tempo = tempo;
            self.sync();
            self.touched();
        }
    }

    /// A controller's knob moved: it turns the device knob it was learned for.
    fn controlled(&mut self, channel: u8, number: u8, value: u8) {
        let control = Some((channel, number));
        if let Some(knob) = self.link.learning {
            // A knob already learned this round is a knob still being turned.
            if self.link.saved.knobs[..knob].contains(&control) {
                return;
            }
            for one in &mut self.link.saved.knobs {
                if *one == control {
                    *one = None;
                }
            }
            self.link.saved.knobs[knob] = control;
            self.link.saved.save();
            self.learn(knob + 1);
            return;
        }
        let Some(knob) = self.link.saved.knobs.iter().position(|one| *one == control) else {
            return;
        };
        let share = f64::from(value) / 127.0;
        if knob < 3 {
            self.set_dial(knob, share);
        } else {
            self.set_volume(share as f32);
        }
        self.changed = true;
    }

    /// Waits for a controller knob for the device's `knob`, or ends learning after the last.
    fn learn(&mut self, knob: usize) {
        if knob >= LEARNED {
            self.link.learning = None;
            self.say("MIDI IN  knobs learned");
            return;
        }
        self.link.learning = Some(knob);
        let name = if knob < 3 {
            format!("knob {} ({})", knob + 1, self.dials()[knob].name)
        } else {
            "VOLUME".to_owned()
        };
        self.say(format!("MIDI IN  turn a controller knob for {name}"));
    }

    /// A pad hit or let go also goes out of MIDI OUT.
    pub(super) fn send_midi(&mut self, report: &Report) {
        let Some(out) = &self.link.out else {
            return;
        };
        match *report {
            Report::Hit {
                pad,
                velocity,
                tune,
                live,
                ..
            } => {
                let Some(note) = midi::pad_note(pad, tune) else {
                    return;
                };
                // Hits of the sequence sound a sixteenth; pads held by hand until let go.
                let sixteenth = 15.0 / self.sequence().tempo.max(1.0);
                if live {
                    // Note repeat hits a held pad again and again: its note is held once.
                    let held = self.link.held.entry(pad).or_default();
                    if !held.contains(&note) {
                        held.push(note);
                    }
                }
                self.link.sent.insert(note, Instant::now());
                out.send(Order::Note {
                    note,
                    velocity,
                    gate: (!live).then(|| Duration::from_secs_f64(sixteenth)),
                });
            }
            // One note of a chord let go stops only that note.
            Report::Release { pad, tune, .. } => {
                let Some(held) = self.link.held.get_mut(&pad) else {
                    return;
                };
                let note = midi::pad_note(pad, tune);
                held.retain(|one| {
                    let stops = Some(*one) == note;
                    if stops {
                        out.send(Order::Release(*one));
                    }
                    !stops
                });
                if held.is_empty() {
                    self.link.held.remove(&pad);
                }
                if let Some(note) = note {
                    self.link.sent.insert(note, Instant::now());
                }
            }
        }
    }

    /// MIDI IN, SYNC or MIDI OUT on the back was clicked.
    pub(super) fn midi_port(&mut self, port: &str) {
        match port {
            "midi-in" => match self.midi.clone() {
                None => {
                    self.link.learning = None;
                    self.say("MIDI IN  nothing plugged in");
                }
                Some(names) if self.link.learning.is_some() => {
                    self.link.learning = None;
                    self.say(format!("MIDI IN  {names}"));
                }
                Some(_) => self.learn(0),
            },
            "sync" => {
                self.link.saved.follow = !self.link.saved.follow;
                self.link.saved.save();
                self.link.tempo.clear();
                self.link.pulses = None;
                self.link.started = false;
                if let Some(out) = &self.link.out {
                    out.send(Order::Clock(!self.link.saved.follow));
                }
                self.say(self.sync_words());
            }
            _ => self.next_out(),
        }
    }

    /// MIDI OUT goes to other apps, then each port of the computer in turn, then nowhere.
    fn next_out(&mut self) {
        let Some(out) = &self.link.out else {
            self.say("MIDI OUT  not available");
            return;
        };
        let mut all = vec![Some(String::new())];
        all.extend(midi::ports().into_iter().map(Some));
        all.push(None);
        let at = all.iter().position(|one| *one == self.link.saved.out);
        self.link.saved.out = all[at.map_or(0, |at| (at + 1) % all.len())].clone();
        self.link.saved.save();
        let target = self.link.saved.target();
        out.send(Order::To(target.clone()));
        self.link.held.clear();
        self.say(match target {
            Target::Off => "MIDI OUT  off".to_owned(),
            Target::Apps => format!("MIDI OUT  to other apps, as {}", midi::NAME),
            Target::Port(name) => format!("MIDI OUT  to {name}"),
        });
    }

    /// True while SYNC follows a clock that is running, so the tempo is the clock's.
    pub(super) fn following_clock(&self) -> bool {
        self.link.saved.follow && self.link.tempo.bpm().is_some()
    }

    fn sync_words(&self) -> String {
        if !self.link.saved.follow {
            let out = if self.link.out.is_some() {
                ", sent from MIDI OUT"
            } else {
                ""
            };
            return format!(
                "SYNC  own clock, {} BPM{out}",
                super::bpm_words(self.sequence().tempo)
            );
        }
        if self.midi_in.is_none() {
            return "SYNC  follows MIDI clock, but nothing is plugged in".to_owned();
        }
        match self.link.tempo.bpm() {
            Some(bpm) => format!("SYNC  follows MIDI clock, {bpm:.1} BPM"),
            None => "SYNC  follows MIDI clock, waiting for it".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::engine::engine;

    fn app() -> (App, crate::audio::engine::Engine) {
        let home = std::env::temp_dir().join(format!(
            "sampler-midi-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let wake: crate::app::worker::Wake = Arc::new(|| {});
        let (remote, engine) = engine(48_000);
        crate::app::test_kit::seed(&home);
        (App::new(&home, Some(remote), 48_000, &wake), engine)
    }

    #[test]
    fn a_keyboard_plays_the_selected_pad_at_its_pitch() {
        let (mut app, _) = app();
        let now = Instant::now();
        // Outside the pads' notes: the selected pad, middle C as recorded.
        app.heard(now, Message::Note((true, 64, 100)));
        assert_eq!(
            app.held.get(&(MIDI_KEYS + 64)),
            Some(&(app.selection.pad, vec![4]))
        );
        app.heard(now, Message::Note((false, 64, 0)));
        assert!(app.held.is_empty());
        // The pads' notes play pads, until Notes is on.
        app.heard(now, Message::Note((true, 37, 100)));
        assert!(app.held.contains_key(&1));
        app.heard(now, Message::Note((false, 37, 0)));
        app.press(crate::app::Key::Notes);
        app.heard(now, Message::Note((true, 48, 100)));
        assert_eq!(
            app.held.get(&(MIDI_KEYS + 48)).map(|held| held.1[0]),
            Some(-12)
        );
    }

    #[test]
    fn controller_knobs_are_learned_in_order() {
        let (mut app, _) = app();
        app.midi = Some("Knobs".into());
        app.midi_port("midi-in");
        assert_eq!(app.link.learning, Some(0));
        let now = Instant::now();
        // Turning one knob through several values learns it once.
        app.heard(now, Message::Control(0, 21, 10));
        app.heard(now, Message::Control(0, 21, 11));
        app.heard(now, Message::Control(0, 22, 0));
        app.heard(now, Message::Control(1, 22, 0));
        app.heard(now, Message::Control(0, 7, 0));
        assert_eq!(app.link.learning, None);
        assert_eq!(
            app.link.saved.knobs,
            [Some((0, 21)), Some((0, 22)), Some((1, 22)), Some((0, 7))]
        );
        app.heard(now, Message::Control(0, 7, 127));
        assert_eq!(app.volume, 1.0);
        app.heard(now, Message::Control(0, 7, 0));
        assert_eq!(app.volume, 0.0);
    }

    #[test]
    fn a_midi_clock_sets_the_tempo_and_starts_and_stops() {
        let (mut app, mut engine) = app();
        let start = Instant::now();
        let pulse = Duration::from_secs_f64(60.0 / 132.5 / 24.0);
        // Not followed until SYNC says so.
        for at in 0..48 {
            app.heard(start + pulse * at, Message::Clock);
        }
        app.heard(start, Message::Start);
        app.tick();
        assert!(!app.playing());
        app.midi_port("sync");
        assert!(app.link.saved.follow);
        app.heard(start, Message::Start);
        for at in 0..48 {
            app.heard(start + pulse * at, Message::Clock);
        }
        app.follow_clock();
        assert!(
            (app.sequence().tempo - 132.5).abs() < 0.5,
            "{}",
            app.sequence().tempo
        );
        engine.process(&mut [[0.0; 2]; 64]);
        assert!(app.playing());
        app.heard(start, Message::Stop);
        engine.process(&mut [[0.0; 2]; 64]);
        assert!(!app.playing());
    }

    #[test]
    fn learning_ends_when_nothing_is_plugged_in() {
        let (mut app, _) = app();
        app.midi = Some("Knobs".into());
        app.midi_port("midi-in");
        assert_eq!(app.link.learning, Some(0));
        app.midi = None;
        app.midi_port("midi-in");
        assert_eq!(app.link.learning, None);
    }

    #[test]
    fn a_followed_clock_leaves_undo_alone_and_wins_over_a_typed_tempo() {
        let (mut app, _) = app();
        app.midi_port("sync");
        let undo = app.past.len();
        let start = Instant::now();
        let pulse = Duration::from_secs_f64(60.0 / 100.0 / 24.0);
        for at in 0..48 {
            app.heard(start + pulse * at, Message::Clock);
        }
        app.follow_clock();
        assert!((app.sequence().tempo - 100.0).abs() < 0.5);
        assert_eq!(app.past.len(), undo);
        app.set_tempo(150.0);
        assert!((app.sequence().tempo - 100.0).abs() < 0.5);
    }

    #[test]
    fn midi_out_first_goes_to_other_apps() {
        let saved = Saved::load();
        assert_eq!(saved.target(), Target::Apps);
        let off = Saved {
            out: None,
            ..Saved::default()
        };
        assert_eq!(off.target(), Target::Off);
    }
}
