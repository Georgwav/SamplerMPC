//! Putting a sound or the parts of a chop on a pad of your choosing, and the modes that change
//! what the pads do, named while they are on so they are never on by surprise.

use super::{App, LevelsOf, ROOTS, SCALES, Screen};
use crate::project::model::{Layer, SoundId};
use crate::screen::os::Tab;

/// What the next press on a pad puts there.
#[derive(Clone, Debug)]
pub(crate) enum Placing {
    /// A sound of the project, whole.
    Sound(SoundId),
    /// The parts of a chopped sound: the first on the pad pressed, the rest after it.
    Parts {
        layer: Layer,
        parts: Vec<(usize, usize)>,
    },
}

impl App {
    /// Waits for a press on a pad, with the empty pads blinking. On the touch screen the pads
    /// come up, so there is something to press.
    pub(super) fn start_placing(&mut self, placing: Placing) {
        let words = match &placing {
            Placing::Parts { parts, .. } if parts.len() > 1 => {
                "Press the pad for part 1; the rest go on the empty pads after it".to_owned()
            }
            _ => "Press the pad to put it on. Lit pads are empty".to_owned(),
        };
        self.placing = Some(placing);
        if self.os.is_some() {
            self.os = Some(Tab::Main);
        }
        self.say(words);
        self.changed = true;
    }

    pub(super) fn cancel_placing(&mut self) {
        if self.leave_fresh() {
            return;
        }
        if self.placing.take().is_some() {
            self.say("Nothing was put on a pad");
        }
        self.changed = true;
    }

    /// What is waiting goes on pad `at`; on a pad in use it takes the place of what was there,
    /// which UNDO gives back.
    pub(super) fn put(&mut self, placing: Placing, at: usize) {
        match placing {
            Placing::Sound(id) => {
                let Some(sound) = self.project.sounds.get(&id) else {
                    return;
                };
                let pad = super::library::new_pad(id, sound);
                let was = self.pads().get(at).and_then(|pad| pad.layers.first());
                let was = was.and_then(|layer| self.project.sounds.get(&layer.sound));
                let was = was.map(|sound| sound.name.clone());
                self.select(at);
                // On a pad in use only the sound changes: its level, pan, effects and mode
                // stay, as the touch screen's Replace does.
                self.edit_pad("put", |old| {
                    if old.layers.is_empty() {
                        *old = pad;
                    } else {
                        old.layers = pad.layers;
                    }
                });
                self.settle_put(id);
                self.say(match was {
                    Some(was) => format!(
                        "{} replaced {was} on {}. UNDO: back",
                        self.name(),
                        self.pad_name()
                    ),
                    None => format!(
                        "{} is on pad {}. Play it, or press REC to record it",
                        self.name(),
                        self.pad_name()
                    ),
                });
            }
            Placing::Parts { layer, parts } => {
                self.put_parts(layer, &parts, at);
                self.screen = Screen::Home;
            }
        }
    }

    /// On SOUNDS, the sound SELECT is turned to, if it is one of the project's own: pressing an
    /// empty pad puts it there, no push needed.
    pub(super) fn sound_turned_to(&self) -> Option<SoundId> {
        if self.screen != Screen::Sounds || self.row == 0 || self.erase {
            return None;
        }
        self.project.sounds.keys().rev().nth(self.row - 1).copied()
    }

    /// While a mode changes what the pads do: what is on, and how to leave it. Both screens
    /// show it as a strip that stays until it is left.
    pub(crate) fn banner(&self) -> Option<(String, String)> {
        if let Some(take) = self.take_banner() {
            return Some(take);
        }
        if let Some(placing) = &self.placing {
            let what = match placing {
                Placing::Sound(id) => self
                    .project
                    .sounds
                    .get(id)
                    .map_or_else(String::new, |sound| sound.name.clone()),
                Placing::Parts { parts, .. } if parts.len() > 1 => format!("{} parts", parts.len()),
                Placing::Parts { .. } => "The part".to_owned(),
            };
            return Some((
                format!("Press a pad: {what}"),
                self.placing_leave().to_owned(),
            ));
        }
        if let Some(scale) = self.scale {
            return Some((
                format!("Notes: {} {}", ROOTS[self.root], SCALES[scale].0),
                "Pad 9 plays it as it is. NOTES again: off".to_owned(),
            ));
        }
        if self.levels {
            let how = match self.levels_of {
                LevelsOf::Pitch => "Pad 9 plays it as it is",
                LevelsOf::Loudness => "Softest on pad 1, hardest on 16",
                LevelsOf::Filter | LevelsOf::Length => "Pad 1 to 16, least to most",
            };
            return Some((
                format!("16 Levels: {}", self.levels_of.name()),
                format!("{how}. 16 LEVELS again: off"),
            ));
        }
        if self.xy {
            return Some((
                "FX pads".to_owned(),
                "The pads move the effects. FX PADS again: off".to_owned(),
            ));
        }
        None
    }

    /// Leaves whatever mode the banner names, as its leave key on the touch screen does.
    pub(crate) fn leave_mode(&mut self) {
        if self.take.is_some() {
            self.end_take();
        } else if self.placing.is_some() {
            self.cancel_placing();
        } else if let Some(scale) = self.scale {
            self.kept_scale = scale;
            self.scale = None;
            self.send(super::Command::Arp(super::Arp::Off));
            self.leave(Screen::Notes);
            self.say("Notes are off");
        } else if self.levels {
            self.levels = false;
            self.say("Levels are off");
        } else if self.xy {
            self.press(super::Key::Fx);
        }
        self.changed = true;
    }

    /// A sound chosen from a list, to work on: the pad it is on, or onto the selected pad if
    /// that is empty, or else waiting for a press on the pad it should go on.
    pub(crate) fn pick_sound(&mut self, id: SoundId) {
        let pads = self.pads();
        if let Some(pad) = pads
            .iter()
            .position(|pad| pad.layers.iter().any(|layer| layer.sound == id))
        {
            self.select(pad);
            self.say(format!("{} is on pad {}", self.name(), self.pad_name()));
        } else if pads
            .get(self.selection.pad)
            .is_some_and(|pad| pad.layers.is_empty())
        {
            let at = self.selection.pad;
            let tab = self.os;
            self.put(Placing::Sound(id), at);
            self.os = tab;
        } else {
            self.start_placing(Placing::Sound(id));
        }
        self.changed = true;
    }
}
