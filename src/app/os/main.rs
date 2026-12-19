//! The Main tab: the sequence, the selected pad and the sixteen pads, and what their clicks do.

use super::*;
use crate::app::Field;
use crate::app::pages::METERS;
use crate::audio::engine::Frame;
use crate::project::model::{Layer, PadMode};
use std::collections::HashMap;
use std::sync::Arc;

/// How many points the small outline on a pad's face has.
const WAVE_POINTS: usize = 28;
/// How many frames are looked at for each point: enough for its shape, quick for any length.
const WAVE_PROBES: usize = 256;

/// What a pad's outline was made from: the audio itself, the frames of it the pad plays, and
/// whether it plays backwards.
type WaveOf = (usize, u64, u64, bool);

/// The small outlines on the pads' faces, by pad. Each is made once and kept until the pad's
/// sound, start or end changes, so drawing the pads never reads the audio again.
#[derive(Default)]
pub(in crate::app) struct PadWaves(HashMap<usize, (WaveOf, Arc<Vec<f32>>)>);

/// The outline of the frames a pad plays, as it is heard: the loudest of each of a few parts,
/// the loudest of all as 1.
fn small_outline(frames: &[Frame], reverse: bool) -> Vec<f32> {
    let points = WAVE_POINTS.min(frames.len());
    let mut wave: Vec<f32> = (0..points)
        .map(|point| {
            let part = &frames[point * frames.len() / points..(point + 1) * frames.len() / points];
            part.iter()
                .step_by((part.len() / WAVE_PROBES).max(1))
                .flatten()
                .fold(0.0f32, |peak, x| peak.max(x.abs()))
        })
        .collect();
    let loudest = wave.iter().copied().fold(0.001, f32::max);
    wave.iter_mut().for_each(|peak| *peak /= loudest);
    if reverse {
        wave.reverse();
    }
    wave
}

impl App {
    /// The small outline of what a pad plays, for its face. Empty for a pad with no sound, and
    /// until its audio has been read: the pads never wait for it.
    pub(super) fn pad_wave(&mut self, index: usize, layer: Option<&Layer>) -> Arc<Vec<f32>> {
        let Some(layer) = layer else {
            self.pad_waves.0.remove(&index);
            return Arc::default();
        };
        let Some(audio) = self.audio.get(&layer.sound) else {
            return Arc::default();
        };
        let end = layer.end.min(audio.frames.len() as u64);
        let start = layer.start.min(end);
        let of = (Arc::as_ptr(audio) as usize, start, end, layer.reverse);
        if let Some((kept, wave)) = self.pad_waves.0.get(&index)
            && *kept == of
        {
            return Arc::clone(wave);
        }
        let wave = Arc::new(small_outline(
            &audio.frames[start as usize..end as usize],
            layer.reverse,
        ));
        self.pad_waves.0.insert(index, (of, Arc::clone(&wave)));
        wave
    }

    /// A press on the Main tab. True if it was one of its own.
    pub(super) fn main_press(&mut self, hit: Hit) -> bool {
        match hit.spot {
            Spot::Sequence(by) => {
                let last = self.project.sequences.len() as i32 - 1;
                let to = (self.selection.sequence as i32 + by).clamp(0, last) as usize;
                self.show_sequence(to);
            }
            Spot::NewSequence => {
                self.new_sequence(false);
                self.show_sequence(self.project.sequences.len() - 1);
                self.row = 0;
                // The Song tab makes it to add: its key is there, named in the hint.
                if self.os == Some(Tab::Song) {
                    let name = self.sequence().name.clone();
                    self.say(format!(
                        "{name} is made. Tap + {name} to add it to the song"
                    ));
                }
            }
            Spot::RenameSequence => match self.typing() {
                Some((Field::Sequence(_), _)) => self.finish_typing(),
                _ => self.start_typing(Field::Sequence(self.sequence().id)),
            },
            Spot::CopySequence => {
                // Named "<name> copy" in the same edit, so one UNDO takes it away.
                let from = self.sequence().name.clone();
                self.new_sequence(true);
                let last = self.project.sequences.len() - 1;
                self.show_sequence(last);
                self.row = 0;
                if self.os == Some(Tab::Song) {
                    let name = self.sequence().name.clone();
                    self.say(format!(
                        "{name} is a copy of {from}. Tap + {name} to add it to the song"
                    ));
                }
            }
            Spot::DeleteSequence => self.delete_sequence(),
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
            Spot::Mode(mode) => {
                let mode = [PadMode::OneShot, PadMode::Hold, PadMode::Loop][mode.min(2)];
                self.edit_pad("mode", |pad| pad.mode = mode);
            }
            Spot::Mute => self.edit_pad("mute", |pad| pad.mute = !pad.mute),
            Spot::ClearPad => self.clear_pad(self.selection.pad),
            Spot::ChangeSound => self.os = Some(Tab::Sounds),
            _ => return false,
        }
        true
    }

    pub(in crate::app) fn show_sequence(&mut self, index: usize) {
        self.selection.sequence = index;
        self.selection.track = 0;
        self.grid_from = 0;
        self.sync();
    }

    /// Takes the selected sequence away, and its place in the song. UNDO brings it back.
    pub(in crate::app) fn delete_sequence(&mut self) {
        if self.project.sequences.len() < 2 {
            return;
        }
        let at = self.selection.sequence;
        let name = self.sequence().name.clone();
        // The one after it takes its place, or the one before if it was the last.
        let next = at.min(self.project.sequences.len() - 2);
        // The first is there before and after, for anything that looks while it goes.
        self.selection.sequence = 0;
        self.edit("delete sequence", |project, _| {
            let gone = project.sequences.remove(at);
            project.song.retain(|step| step.sequence != gone.id);
        });
        self.show_sequence(next);
        self.send_pattern();
        self.say(format!("{name} is deleted. Undo brings it back"));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;
    use crate::screen::os::Tab;

    #[test]
    fn a_small_outline_follows_the_sound_and_turns_with_it() {
        // Loud at the start, fading to nothing: a drum hit.
        let frames: Vec<Frame> = (0..4_800).map(|n| [1.0 - n as f32 / 4_800.0; 2]).collect();
        let wave = small_outline(&frames, false);
        assert_eq!(wave.len(), WAVE_POINTS);
        assert!(
            (wave[0] - 1.0).abs() < 1e-6,
            "the loudest part is full height"
        );
        assert!(wave.windows(2).all(|pair| pair[0] >= pair[1]), "{wave:?}");
        let backwards = small_outline(&frames, true);
        assert!((backwards[WAVE_POINTS - 1] - 1.0).abs() < 1e-6);
        // A sound of a few frames has a point for each, and silence stays flat.
        assert_eq!(small_outline(&frames[..3], false).len(), 3);
        assert!(
            small_outline(&[[0.0; 2]; 64], false)
                .iter()
                .all(|peak| *peak == 0.0)
        );
    }

    #[test]
    fn a_pad_s_outline_is_made_once_and_only_on_the_main_tab() {
        let mut app = app();
        app.open_os();
        app.os = Some(Tab::Main);
        let first = app.os_view().pads[0].wave.clone();
        let again = app.os_view().pads[0].wave.clone();
        if !first.is_empty() {
            assert!(Arc::ptr_eq(&first, &again), "kept, not made again");
        }
        app.os = Some(Tab::Grid);
        assert!(app.os_view().pads.iter().all(|pad| pad.wave.is_empty()));
    }

    #[test]
    fn what_was_said_leaves_with_the_tab_it_was_said_on() {
        let mut app = app();
        app.open_os();
        app.os = Some(Tab::Main);
        app.say("Added 6 sounds");
        assert_eq!(app.os_view().hint, "Added 6 sounds");
        assert_eq!(
            app.os_view().hint,
            "Added 6 sounds",
            "it stays while the tab does"
        );
        app.os = Some(Tab::Grid);
        assert_eq!(app.os_view().hint, "");
        app.os = Some(Tab::Main);
        assert_eq!(app.os_view().hint, "", "and does not come back");
    }

    #[test]
    fn the_touch_screen_names_no_key_of_the_device() {
        assert_eq!(
            said_on_touch("Loop is in SOUNDS. BACK: it stays there"),
            "Loop is in SOUNDS"
        );
        assert_eq!(said_on_touch("Hit erased"), "Hit erased");
        assert_eq!(
            without_keys("Pads play Kick higher and lower. NOTES again: off"),
            "Pads play Kick higher and lower. Leave: off"
        );
        let mut app = app();
        app.open_os();
        app.press(Key::Mute);
        let (what, leave) = app.os_view().banner.expect("Mute is named");
        assert_eq!(what, "Mute");
        assert_eq!(leave, "Tap pads to mute them. Leave: off");
    }

    #[test]
    fn no_two_sequences_share_a_name_after_one_is_deleted() {
        let mut app = app();
        app.new_sequence(false);
        app.new_sequence(false);
        // Sequence 2 goes: the next new one is not a second "Sequence 3".
        app.selection.sequence = 1;
        app.delete_sequence();
        app.new_sequence(false);
        app.new_sequence(true);
        let names = |app: &App| -> Vec<String> {
            (app.project.sequences.iter())
                .map(|one| one.name.clone())
                .collect()
        };
        assert_eq!(
            names(&app),
            ["Sequence 1", "Sequence 3", "Sequence 4", "Sequence 5"]
        );
        // The copies of a named one are told apart too.
        app.project.sequences[0].name = "Verse".into();
        for _ in 0..2 {
            app.selection.sequence = 0;
            app.new_sequence(true);
        }
        assert_eq!(names(&app)[4..], ["Verse copy", "Verse copy 2"]);
    }

    #[test]
    fn a_lit_step_goes_off_even_if_the_next_step_is_pressed_before_it_is_let_go() {
        use crate::app::{Key, Screen};
        use crate::project::model::PPQ;
        let mut app = app();
        app.press(Key::Open(Screen::Steps));
        for pad in [0, 1] {
            app.press_pad(pad, 100);
            app.release_pad(pad);
        }
        // Two fingers: the lit first step is told "Let go: off", and the third goes down
        // before it is let go.
        app.press_pad(0, 100);
        app.press_pad(2, 100);
        app.release_pad(0);
        app.release_pad(2);
        let mut steps: Vec<u32> = (app.sequence().tracks[0].events.iter())
            .map(|event| event.tick / (PPQ / 4))
            .collect();
        steps.sort_unstable();
        assert_eq!(steps, [1, 2], "the first step went off, the others stay");
    }
}
