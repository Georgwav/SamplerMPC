//! Setting the tempo by number: typing a BPM, and stepping it by whole or tenths of a BPM.

use std::time::{Duration, Instant};

use super::{App, Screen};
use crate::project::model::{Origin, SoundId};

/// The slowest and fastest tempo a sequence can have.
pub const SLOWEST: f64 = 40.0;
/// What the touch screen's footer says while a BPM is typed there: its own keys, not the
/// computer's, and only while typing lasts.
pub const TOUCH_TEMPO_HINT: &str = "Type a tempo or tap a key under it. Tap outside: done";
pub const FASTEST: f64 = 240.0;

/// A held tempo minus or plus: the wait before it repeats, how often it then steps,
/// and how many single steps before it moves five at a time.
const HOLD_WAIT: Duration = Duration::from_millis(400);
const HOLD_EVERY: Duration = Duration::from_millis(90);
const HOLD_SLOW_STEPS: u32 = 10;

/// A key pressed while a BPM is being typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeKey {
    Digit(u8),
    Point,
    Erase,
    Done,
    Cancel,
}

/// A tempo as people read it: "120", or "120.5" when it has a fraction.
pub fn bpm_words(tempo: f64) -> String {
    if (tempo - tempo.round()).abs() < 0.05 {
        format!("{tempo:.0}")
    } else {
        format!("{tempo:.1}")
    }
}

/// Keeps a tempo in range, to 0.1 BPM.
fn tidy(tempo: f64) -> f64 {
    (tempo.clamp(SLOWEST, FASTEST) * 10.0).round() / 10.0
}

impl App {
    /// Sets the tempo, kept in range and to 0.1 BPM.
    pub fn set_tempo(&mut self, tempo: f64) {
        if self.following_clock() {
            self.say("SYNC follows the MIDI clock, so its tempo is used");
            return;
        }
        let tempo = tidy(tempo);
        let was = self.sequence().tempo;
        if tempo != was {
            self.edit_sequence("tempo", |one| one.tempo = tempo);
            self.stretch_pass(was / tempo);
        }
        self.changed = true;
    }

    /// The tempo changed while a take runs: what is left of it is as many beats as before,
    /// so it still ends where the sequence comes round.
    fn stretch_pass(&mut self, by: f64) {
        let Some((start, end)) = self.record_pass else {
            return;
        };
        let now = Instant::now();
        if now < start || end <= start {
            return;
        }
        let whole = (end - start).as_secs_f64();
        let done = (now - start).as_secs_f64();
        let stretched = whole * by;
        let start = now
            .checked_sub(Duration::from_secs_f64(done * by))
            .unwrap_or(start);
        self.record_pass = Some((start, start + Duration::from_secs_f64(stretched)));
    }

    /// A loop just went on a pad. With nothing recorded yet the beat takes the loop's tempo,
    /// as its own UNDO step; with hits it stays, and MATCH is named. Said after what was said
    /// about the pad.
    pub(super) fn follow_loop(&mut self, id: SoundId) {
        let Some(sound) = self.project.sounds.get(&id) else {
            return;
        };
        // Takes and the kit are no loops, whatever beat they seem to have.
        let Some(bpm) = sound
            .bpm
            .filter(|_| !matches!(sound.origin, Origin::Take | Origin::Kit))
        else {
            return;
        };
        let (bpm, tempo) = (tidy(bpm), self.sequence().tempo);
        if (bpm - tempo).abs() < 0.05 || self.following_clock() {
            return;
        }
        let empty = (self.project.sequences.iter())
            .all(|one| one.tracks.iter().all(|track| track.events.is_empty()));
        let said = self
            .message
            .as_ref()
            .map_or_else(String::new, |(words, _)| {
                let words = words.trim_end_matches(". Play it, or press RECORD to record it");
                format!("{words}. ")
            });
        if empty {
            self.edit("loop tempo", |project, _| {
                for sequence in &mut project.sequences {
                    sequence.tempo = bpm;
                }
            });
            self.say(format!(
                "{said}Beat set to {} BPM, the loop's tempo. UNDO: {} again",
                bpm_words(bpm),
                bpm_words(tempo)
            ));
        } else if (crate::media::tempo::fit_speed(bpm, tempo) - 1.0).abs() > 0.005 {
            self.say(format!(
                "{said}Loop is {} BPM, the beat {}. SHIFT + TAP TEMPO (MATCH) fits it",
                bpm_words(bpm),
                bpm_words(tempo)
            ));
        }
    }

    /// Pushing SELECT on the Tempo page: RECORD from stop clicks one bar first, or not.
    pub fn toggle_count_in(&mut self) {
        self.count_first = !self.count_first;
        self.say(if self.count_first {
            "Count-in 1 bar: RECORD clicks a bar, then records"
        } else {
            "Count-in off: RECORD waits for your first pad"
        });
    }

    /// SELECT turns Swing on the TEMPO page, after SHIFT + SNAP, rather than the tempo.
    pub fn swing_selected(&self) -> bool {
        self.swing_focus && self.screen == Screen::Tempo
    }

    /// Puts SELECT back on the tempo, on the TEMPO page.
    pub(super) fn select_tempo(&mut self) {
        self.screen = Screen::Tempo;
        self.swing_focus = false;
        self.say("SELECT turns the tempo again");
    }

    /// Steps the beat's swing by whole percents, from straight (50%) to 75%.
    pub fn step_swing(&mut self, by: i32) {
        let now = (self.sequence().swing * 100.0).round();
        let swing = (now + f64::from(by)).clamp(50.0, 75.0) / 100.0;
        self.edit_sequence("swing", |one| one.swing = swing);
        self.changed = true;
    }

    /// SELECT steps 0.1 BPM on the Tempo page while SHIFT is held.
    pub fn fine_tempo(&self) -> bool {
        self.shift
    }

    /// Steps the tempo up or down. Whole steps land on whole beats, so 120.4 goes to 121 or 120;
    /// fine steps move by 0.1 BPM.
    pub fn step_tempo(&mut self, by: i32, fine: bool) {
        let now = self.sequence().tempo;
        let tempo = if fine {
            now + f64::from(by) * 0.1
        } else if by > 0 {
            (now + 0.05).floor() + f64::from(by)
        } else {
            (now - 0.05).ceil() + f64::from(by)
        };
        self.set_tempo(tempo);
    }

    /// The touch screen's tempo minus or plus goes down: one step now, and more while held.
    pub fn hold_tempo(&mut self, by: i32) {
        self.step_tempo(by, self.shift);
        self.tempo_held = Some((by, Instant::now(), 0));
    }

    /// When the held minus or plus steps next: after a wait, then quickly.
    pub(super) fn next_tempo_step(&self) -> Option<Instant> {
        let (_, since, steps) = self.tempo_held?;
        Some(since + HOLD_WAIT + HOLD_EVERY * steps)
    }

    /// Held minus or plus: a BPM a step, and five once it has gone on a while.
    pub(super) fn follow_tempo_hold(&mut self) {
        if self.os.is_none() {
            self.tempo_held = None;
        }
        while let Some(due) = self.next_tempo_step()
            && Instant::now() >= due
            && let Some((by, since, steps)) = self.tempo_held
        {
            let fast = if steps >= HOLD_SLOW_STEPS { 5 } else { 1 };
            self.step_tempo(by * fast, self.shift);
            self.tempo_held = Some((by, since, steps + 1));
        }
    }

    /// Typing a BPM, a key under it moves the tempo: from what is typed, if it is a tempo,
    /// else from the tempo now. Typing goes on, so another key or digits can follow.
    pub fn nudge_typed_tempo(&mut self, by: i32) {
        self.leave_typing_tempo();
        self.step_tempo(by, false);
        self.start_typing_tempo();
    }

    /// Typing a BPM, a key under it with a common tempo sets it and stops typing.
    pub fn preset_tempo(&mut self, tempo: u16) {
        self.typing_tempo = None;
        self.set_tempo(f64::from(tempo));
    }

    /// What has been typed so far, while a BPM is being typed.
    pub fn typed_tempo(&self) -> Option<&str> {
        self.typing_tempo.as_deref()
    }

    /// Starts typing a BPM, with nothing typed yet.
    pub fn start_typing_tempo(&mut self) {
        self.typing_tempo = Some(String::new());
        self.changed = true;
    }

    /// Takes one key while a BPM is being typed.
    pub fn type_tempo(&mut self, key: TypeKey) {
        let Some(typed) = &mut self.typing_tempo else {
            return;
        };
        let (whole, tenth) = match typed.split_once('.') {
            Some((whole, tenth)) => (whole.len(), Some(tenth.len())),
            None => (typed.len(), None),
        };
        match key {
            // Three figures before the point and one after are all a tempo needs.
            TypeKey::Digit(digit) if tenth.map_or(whole < 3, |tenth| tenth < 1) => {
                typed.push(char::from(b'0' + digit.min(9)));
            }
            TypeKey::Point if tenth.is_none() => {
                if typed.is_empty() {
                    typed.push('0');
                }
                typed.push('.');
            }
            TypeKey::Erase => {
                typed.pop();
            }
            TypeKey::Done => self.finish_typing_tempo(),
            TypeKey::Cancel => self.typing_tempo = None,
            _ => {}
        }
        self.changed = true;
    }

    /// Stops typing because another key was pressed: sets what was typed only if it is
    /// already a tempo, so a stray digit never moves the tempo to the slowest.
    pub fn leave_typing_tempo(&mut self) {
        let in_range = self
            .typing_tempo
            .as_deref()
            .and_then(|typed| typed.trim_end_matches('.').parse::<f64>().ok())
            .is_some_and(|tempo| (SLOWEST..=FASTEST).contains(&tempo));
        if in_range {
            self.finish_typing_tempo();
        } else if self.typing_tempo.take().is_some() {
            self.changed = true;
        }
    }

    /// Sets what was typed, if it is a tempo, and stops typing.
    pub fn finish_typing_tempo(&mut self) {
        let Some(typed) = self.typing_tempo.take() else {
            return;
        };
        self.changed = true;
        let Ok(tempo) = typed.trim_end_matches('.').parse::<f64>() else {
            return;
        };
        if !(SLOWEST..=FASTEST).contains(&tempo) {
            self.say(format!(
                "The tempo goes from {SLOWEST:.0} to {FASTEST:.0} BPM, so it is {} now",
                bpm_words(tidy(tempo))
            ));
        }
        self.set_tempo(tempo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-tempo-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let wake: crate::app::worker::Wake = std::sync::Arc::new(|| {});
        crate::app::test_kit::seed(&home);
        App::new(&home, None, 48_000, &wake)
    }

    fn type_in(app: &mut App, keys: &str) {
        app.start_typing_tempo();
        for key in keys.chars() {
            let key = match key {
                '.' => TypeKey::Point,
                '<' => TypeKey::Erase,
                '\n' => TypeKey::Done,
                '!' => TypeKey::Cancel,
                digit => TypeKey::Digit(digit.to_digit(10).unwrap() as u8),
            };
            app.type_tempo(key);
        }
    }

    #[test]
    fn typing_a_bpm_sets_it() {
        let mut app = app();
        type_in(&mut app, "128\n");
        assert_eq!(app.sequence().tempo, 128.0);
        assert_eq!(app.typed_tempo(), None);
        type_in(&mut app, "93.5\n");
        assert_eq!(app.sequence().tempo, 93.5);
    }

    #[test]
    fn typing_keeps_to_a_tempo_shape() {
        let mut app = app();
        type_in(&mut app, "12345");
        assert_eq!(app.typed_tempo(), Some("123"));
        type_in(&mut app, "99.25");
        assert_eq!(app.typed_tempo(), Some("99.2"));
        type_in(&mut app, "1<9<<");
        assert_eq!(app.typed_tempo(), Some(""));
        type_in(&mut app, ".5");
        assert_eq!(app.typed_tempo(), Some("0.5"));
    }

    #[test]
    fn escape_and_nothing_typed_leave_the_tempo_alone() {
        let mut app = app();
        let was = app.sequence().tempo;
        type_in(&mut app, "150!");
        assert_eq!(app.sequence().tempo, was);
        assert_eq!(app.typed_tempo(), None);
        type_in(&mut app, "\n");
        assert_eq!(app.sequence().tempo, was);
    }

    #[test]
    fn a_tempo_out_of_range_is_kept_in_it() {
        let mut app = app();
        type_in(&mut app, "300\n");
        assert_eq!(app.sequence().tempo, FASTEST);
        type_in(&mut app, "12\n");
        assert_eq!(app.sequence().tempo, SLOWEST);
    }

    #[test]
    fn a_stray_digit_left_behind_never_moves_the_tempo() {
        let mut app = app();
        let was = app.sequence().tempo;
        type_in(&mut app, "1");
        app.leave_typing_tempo();
        assert_eq!(app.sequence().tempo, was);
        assert_eq!(app.typed_tempo(), None);
        type_in(&mut app, "97");
        app.leave_typing_tempo();
        assert_eq!(app.sequence().tempo, 97.0);
    }

    #[test]
    fn closing_the_screen_or_leaving_the_tempo_page_stops_typing() {
        let mut app = app();
        app.open_os();
        type_in(&mut app, "1");
        app.close_os();
        assert_eq!(app.typed_tempo(), None);
        app.screen = super::super::Screen::Tempo;
        type_in(&mut app, "1");
        app.screen = super::super::Screen::Home;
        app.tick();
        assert_eq!(app.typed_tempo(), None);
    }

    #[test]
    fn steps_are_whole_beats_and_fine_steps_tenths() {
        let mut app = app();
        app.set_tempo(120.4);
        app.step_tempo(1, false);
        assert_eq!(app.sequence().tempo, 121.0);
        app.step_tempo(1, true);
        assert_eq!(app.sequence().tempo, 121.1);
        app.step_tempo(-1, false);
        assert_eq!(app.sequence().tempo, 121.0);
        app.step_tempo(-1, false);
        assert_eq!(app.sequence().tempo, 120.0);
        app.step_tempo(-3, true);
        assert_eq!(app.sequence().tempo, 119.7);
        app.set_tempo(FASTEST);
        app.step_tempo(1, false);
        assert_eq!(app.sequence().tempo, FASTEST);
    }

    #[test]
    fn a_push_on_the_tempo_page_sets_the_count_in_and_a_click_on_the_bpm_starts_typing() {
        let mut app = app();
        app.screen = super::super::Screen::Tempo;
        // The device has no digits: SHIFT + push sets the count-in, never tenths or typing.
        app.shift = true;
        app.push_select();
        app.shift = false;
        assert_eq!(app.typed_tempo(), None);
        assert!(app.count_first && !app.fine_tempo());
        // A plain push is done: back HOME.
        app.push_select();
        assert_eq!(app.screen, super::super::Screen::Home);
        app.screen = super::super::Screen::Tempo;
        app.shift = true;
        assert!(app.fine_tempo(), "SHIFT + turn steps 0.1 BPM");
        app.shift = false;

        app.open_os();
        let view = app.os_view();
        let (_, hits) = crate::screen::os::draw(&view, (1080, 800), 1.0);
        let bpm = hits
            .into_iter()
            .find(|hit| hit.spot == crate::screen::os::Spot::Tempo)
            .expect("the main page shows the BPM");
        let [x, y, w, h] = bpm.rect;
        app.os_press(bpm, (x + w / 2.0, y + h / 2.0));
        app.os_release(bpm);
        assert_eq!(app.typed_tempo(), Some(""));
    }

    #[test]
    fn a_lit_metronome_ticks_with_play_and_record_and_starts_off() {
        let mut app = app();
        assert!(!app.click && !app.clicking(), "silent until asked for");
        app.recording = super::super::Recording::On;
        assert!(!app.clicking(), "off is off while recording too");
        app.recording = super::super::Recording::Off;
        // Lit means heard: under plain PLAY, while recording and while overdubbing.
        app.press(super::super::Key::Click);
        assert!(app.click && app.clicking());
        assert!(app.page().hint.contains("PLAY and RECORD"));
        app.overdub = true;
        assert!(app.clicking());
        // A song plays without it.
        app.song = true;
        assert!(!app.clicking());
    }

    #[test]
    fn a_new_tempo_mid_take_keeps_the_take_one_pass_long() {
        let mut app = app();
        app.set_tempo(120.0);
        let now = Instant::now();
        let whole = app.sequence().seconds();
        let start = now - Duration::from_secs_f64(whole / 2.0);
        app.record_pass = Some((start, start + Duration::from_secs_f64(whole)));
        app.set_tempo(60.0);
        let (start, end) = app.record_pass.unwrap();
        let left = (end - Instant::now()).as_secs_f64();
        assert!(
            (left - whole).abs() < 0.05,
            "half of a pass twice as long: {left}"
        );
        assert!(((end - start).as_secs_f64() - app.sequence().seconds()).abs() < 0.05);
    }

    #[test]
    fn a_tempo_reads_with_a_fraction_only_when_it_has_one() {
        assert_eq!(bpm_words(120.0), "120");
        assert_eq!(bpm_words(92.5), "92.5");
    }

    #[test]
    fn shift_and_metronome_open_the_tempo_page() {
        let mut app = app();
        let click = app.click;
        app.press(super::super::Key::Shift);
        app.press(super::super::Key::Click);
        assert_eq!(app.screen, super::super::Screen::Tempo);
        assert_eq!(app.click, click, "SHIFT leaves the click as it was");
        let names: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
        assert_eq!(names, ["Tempo", "Swing", "Bars"]);
    }
}
