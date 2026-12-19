//! Putting a sound or the parts of a chop on a pad of your choosing, and the modes that change
//! what the pads do, named while they are on so they are never on by surprise.

use super::{App, LevelsOf, ROOTS, SCALES, Screen};
use crate::project::model::{Layer, SoundId};
use crate::screen::os::Tab;

/// The keys that take the pads over. Only one is on at a time: turning one on turns the
/// others off, and says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    Fx,
    Notes,
    Levels,
    Mute,
    Solo,
    Erase,
    Copy,
}

/// What a press on a pad does right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadRole {
    /// A sound or the parts of a chop wait for the pad they go on.
    Place,
    /// COPY: the pad pressed takes a copy of pad `from`.
    Copy { from: usize },
    /// SHIFT + MUTE: the pads pressed are the only ones heard.
    Solo,
    /// MUTE: the pads pressed go quiet, or come back.
    Mute,
    /// SHIFT + ERASE, CLEAR PAD: the pad pressed loses its sound.
    Clear,
    /// ERASE on STEPS: the step pressed loses its hit.
    EraseStep,
    /// ERASE: the pad pressed loses its hits in the sequence.
    Erase,
    /// FX PADS: holding a pad moves the filter and echo.
    Fx,
    /// STEPS: the pads are the steps of the selected pad.
    Steps,
    /// NOTES or 16 LEVELS with SHIFT: the pad pressed is the sound they play.
    Pick,
    /// NOTES: each pad a note of the scale, of the selected sound.
    Notes(usize),
    /// 16 LEVELS: each pad a level of the selected sound.
    Levels,
    /// SOUNDS turned to a sound: the pad pressed takes it, in place of what was there.
    Put(SoundId),
    /// SOUNDS turned to a Library row: the pad pressed brings that sound in.
    Bring(usize),
    /// CHOP: pad N plays part N of the sound being chopped.
    Part,
    /// Each pad plays its own sound.
    Play,
}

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
            Placing::Parts { parts, .. } if parts.len() > super::PADS_PER_BANK => format!(
                "Press the pad for slice 1: the {} slices take {} empty pads from it, on into the next bank",
                parts.len(),
                parts.len()
            ),
            Placing::Parts { parts, .. } if parts.len() > 1 => format!(
                "Press the pad for slice 1: the {} slices take {} empty pads from it",
                parts.len(),
                parts.len()
            ),
            _ if self.empty_on_bank() => {
                "Press a pad to put it on. Blinking pads are empty".to_owned()
            }
            _ if self.first_empty_pad().is_some() => {
                "Press a pad to replace its sound, or BANK for empty pads".to_owned()
            }
            _ => "Every pad is used: press a pad to replace its sound".to_owned(),
        };
        // A sound brought in on another tab goes back there once it is on a pad, to work on it.
        self.placing_tab = match (&placing, self.os) {
            (Placing::Sound(_), Some(tab)) if tab != Tab::Main => Some(tab),
            _ => None,
        };
        self.placing = Some(placing);
        self.pending.replace_at = None;
        if self.os.is_some() {
            self.os = Some(Tab::Main);
        }
        self.say(words);
        self.changed = true;
    }

    /// A page key while something waits for its pad. CHOP, SAMPLE and PAD are about a sound
    /// just brought in: it goes on the first empty pad, selected, and the page opens on it. Any
    /// other page key leaves it in SOUNDS; what else waits is not put anywhere. True if the
    /// key did all there is to do.
    pub(super) fn page_key_while_placing(&mut self, screen: Screen) -> bool {
        let fresh = self.placing.as_ref().and_then(|one| self.fresh_for(one));
        let Some(fresh) = fresh else {
            self.cancel_placing();
            return false;
        };
        if !matches!(screen, Screen::Chop | Screen::Sample | Screen::Pad) {
            // Kept, a take too: only UNDO or BACK throw it away.
            if let Some(waiting) = &mut self.pending.fresh {
                waiting.take = false;
            }
            self.leave_fresh();
            return false;
        }
        let Some(at) = self.first_empty_pad() else {
            self.say("Every pad is used: press a pad to replace its sound");
            return true;
        };
        self.placing = None;
        self.put(Placing::Sound(fresh.id), at);
        let on = format!("{} is on pad {}", self.name(), self.pad_name());
        self.say(if screen == Screen::Chop {
            format!("{on}. Push SELECT to put its slices on pads")
        } else {
            on
        });
        // The page opens, or stays open: it is about this sound now.
        if self.os.is_none() && self.screen == screen {
            self.screen = Screen::Home;
        }
        false
    }

    /// A pad pressed while something waits for one. Parts never land on a used pad at the
    /// first press: it says what is there, and a second press on it replaces it. What lands
    /// plays, so the press is heard.
    pub(super) fn place_on(&mut self, index: usize) {
        if let (Some(Placing::Parts { .. }), Some(name)) = (&self.placing, self.sound_on(index))
            && self.pending.replace_at != Some(index)
        {
            self.pending.replace_at = Some(index);
            let or = if self.empty_on_bank() {
                "press a blinking pad"
            } else {
                "BANK for empty pads"
            };
            self.say(format!(
                "{} has {name}. Press it again to replace it, or {or}",
                super::pages::short_label(index)
            ));
            self.changed = true;
            return;
        }
        self.pending.replace_at = None;
        if let Some(placing) = self.placing.take() {
            self.put(placing, index);
            self.back_from_placing();
            self.hear_placed(index);
        }
    }

    /// The bank the pads show has an empty pad, one that blinks while something waits.
    pub(super) fn empty_on_bank(&self) -> bool {
        (self.pads().iter().skip(self.bank * super::PADS_PER_BANK))
            .take(super::PADS_PER_BANK)
            .any(|pad| pad.layers.is_empty())
    }

    /// Plays pad `index` once, as soon as its audio is ready: it may still be on its way.
    /// Only heard, never recorded.
    pub(super) fn hear_placed(&mut self, index: usize) {
        self.pending.audition = Some((index, std::time::Instant::now()));
        self.follow_audition();
    }

    /// The pad waiting to be heard plays once its audio is ready. A sound that takes longer
    /// than a moment is not played late, out of nowhere.
    pub(super) fn follow_audition(&mut self) {
        let Some((index, since)) = self.pending.audition else {
            return;
        };
        if since.elapsed() > std::time::Duration::from_millis(1500) {
            self.pending.audition = None;
        } else if let Some(clip) = self.last.get(&(index, 0)).cloned() {
            self.pending.audition = None;
            self.send(super::Command::Preview(clip));
        }
    }

    pub(super) fn cancel_placing(&mut self) {
        self.pending.replace_at = None;
        if self.leave_fresh() {
            self.back_from_placing();
            return;
        }
        if self.placing.take().is_some() {
            self.say("Nothing was put on a pad");
            self.back_from_placing();
        }
        self.changed = true;
    }

    /// The touch screen goes back to the tab a placed sound came from.
    pub(super) fn back_from_placing(&mut self) {
        if let Some(tab) = self.placing_tab.take()
            && self.os.is_some()
        {
            self.os = Some(tab);
        }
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
                let was = self.sound_on(at);
                self.select(at);
                self.ready_now = Some(at);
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
                    Some(was) if was != self.name() => format!(
                        "{} replaced {was} on {}. UNDO brings {was} back",
                        self.name(),
                        self.pad_name()
                    ),
                    _ => format!(
                        "{} is on pad {}. Play it, or press RECORD to record it",
                        self.name(),
                        self.pad_name()
                    ),
                });
                self.follow_loop(id);
            }
            Placing::Parts { layer, parts } => {
                self.put_parts(layer, &parts, at);
                self.screen = Screen::Home;
            }
        }
    }

    /// On SOUNDS, the sound SELECT is turned to, if it is one of the project's own: pressing a
    /// pad puts it there, no push needed. Not while a key has taken the pads over.
    pub(super) fn sound_turned_to(&self) -> Option<SoundId> {
        if self.screen != Screen::Sounds || self.row == 0 || self.taken().is_some() {
            return None;
        }
        // Just layered with SHIFT + push: the pads play, to hear it.
        self.listed_sound(self.row)
            .filter(|id| self.pending.layered != Some(*id))
    }

    /// The sound on a row of SOUNDS, counted from one, as the list shows them.
    pub(super) fn listed_sound(&self, row: usize) -> Option<SoundId> {
        self.project.listed().get(row.checked_sub(1)?).copied()
    }

    /// The key that has taken the pads over, if one has. Only one at a time.
    pub(super) fn taken(&self) -> Option<Takes> {
        if self.xy {
            Some(Takes::Fx)
        } else if self.scale.is_some() {
            Some(Takes::Notes)
        } else if self.levels {
            Some(Takes::Levels)
        } else if self.mute {
            Some(Takes::Mute)
        } else if self.soloing {
            Some(Takes::Solo)
        } else if self.erase {
            Some(Takes::Erase)
        } else if self.copy {
            Some(Takes::Copy)
        } else {
            None
        }
    }

    /// Turns off every key that takes the pads over but `keep`, and gives back the words that
    /// say so, as ". Notes are off", to put after the message of the key that was pressed.
    pub(super) fn take_pads(&mut self, keep: Takes) -> String {
        let mut off = Vec::new();
        if keep != Takes::Fx && self.xy {
            self.xy = false;
            self.end_xy();
            off.push("FX pads are off");
        }
        if keep != Takes::Notes
            && let Some(scale) = self.scale.take()
        {
            self.kept_scale = scale;
            self.send(super::Command::Arp(super::Arp::Off));
            self.leave(Screen::Notes);
            off.push("Notes are off");
        }
        if keep != Takes::Levels && self.levels {
            self.levels = false;
            off.push("Soft to hard is off");
        }
        if keep != Takes::Mute && self.mute {
            self.mute = false;
            off.push("Mute is off");
        }
        if keep != Takes::Solo && self.soloing {
            self.soloing = false;
            off.push("Solo is off");
        }
        if keep != Takes::Erase && self.erase {
            (self.erase, self.clearing) = (false, false);
            off.push("Erase is off");
        }
        if keep != Takes::Copy && self.copy {
            self.copy = false;
            off.push("Copy is off");
        }
        off.iter().map(|words| format!(". {words}")).collect()
    }

    /// Notes on, in the scale they had last, with whatever else had the pads turned off.
    pub(crate) fn notes_on(&mut self) {
        if self.scale.is_some() {
            return;
        }
        let off = self.take_pads(Takes::Notes);
        self.scale = Some(self.kept_scale);
        self.send(super::Command::Arp(self.arpeggio()));
        if !off.is_empty() {
            self.say(format!("Notes are on{off}"));
        }
    }

    /// 16 Levels on, with whatever else had the pads turned off. Always Hard goes off only when
    /// the levels are of loudness: with pitch, filter or length they play together.
    pub(crate) fn levels_on(&mut self) -> String {
        let mut off = if self.levels {
            String::new()
        } else {
            self.take_pads(Takes::Levels)
        };
        self.levels = true;
        if self.full && self.levels_of == LevelsOf::Loudness {
            self.full = false;
            off.push_str(". Always Hard is off");
        }
        off
    }

    /// What a press on a pad does right now. The press, the pad lights, the banner on both
    /// screens and BACK all ask this, so they never disagree.
    /// What SHIFT + SOFT TO HARD turns the 16 levels to next.
    pub(crate) fn next_levels(&self) -> LevelsOf {
        let now = LevelsOf::ALL.iter().position(|one| *one == self.levels_of);
        LevelsOf::ALL[now.map_or(0, |now| (now + 1) % LevelsOf::ALL.len())]
    }

    pub(crate) fn pad_role(&self) -> PadRole {
        let notes_or_levels = self.scale.is_some() || self.levels;
        // On STEPS, SHIFT + pad picks the sound to edit, as its hint says, even while ERASE is
        // on: ERASE's own SHIFT layer, CLEAR PAD, is SHIFT + ERASE there.
        let steps_pick = self.shift && self.screen == Screen::Steps && !self.clearing;
        let erasing = self.erase && !steps_pick;
        if self.placing.is_some() {
            PadRole::Place
        } else if self.copy {
            PadRole::Copy {
                from: self.copy_from,
            }
        } else if self.soloing {
            PadRole::Solo
        } else if self.mute {
            PadRole::Mute
        } else if erasing && (self.clearing || self.shift || self.clear_asked().is_some()) {
            PadRole::Clear
        } else if erasing && self.screen == Screen::Steps {
            PadRole::EraseStep
        } else if erasing {
            PadRole::Erase
        } else if self.xy {
            PadRole::Fx
        } else if self.screen == Screen::Steps && !self.shift {
            PadRole::Steps
        } else if notes_or_levels && self.shift {
            PadRole::Pick
        } else if let Some(scale) = self.scale {
            PadRole::Notes(scale)
        } else if self.levels {
            PadRole::Levels
        } else if let Some(id) = self.sound_turned_to().filter(|_| !self.shift) {
            PadRole::Put(id)
        } else if let Some(at) = self.shelf_turned_to().filter(|_| !self.shift) {
            PadRole::Bring(at)
        } else if self.chop_pads() {
            PadRole::Part
        } else {
            PadRole::Play
        }
    }

    /// A pad's name, as A05.
    pub(crate) fn label_of(index: usize) -> String {
        format!(
            "{}{:02}",
            char::from(b'A' + (index / super::PADS_PER_BANK) as u8),
            index % super::PADS_PER_BANK + 1
        )
    }

    /// The name of the sound on a pad, if it has one.
    pub(super) fn sound_on(&self, index: usize) -> Option<String> {
        self.project.pad_name(self.pads().get(index)?)
    }

    /// While a key changes what the pads do: what is on, and how to leave it. Both screens
    /// show it as a strip that stays until it is left. It names what the pads do now, never a
    /// mode they are not following.
    /// The pads with a sound that are muted, in every bank.
    fn muted_pads(&self) -> Vec<usize> {
        (self.pads().iter().enumerate())
            .filter(|(_, pad)| pad.mute && !pad.layers.is_empty())
            .map(|(index, _)| index)
            .collect()
    }

    /// The banner of whatever has the pads, with REPEAT named too while it is on and its own
    /// page is not what the screen shows: it is never on with only its light to say so.
    pub(crate) fn banner(&self) -> Option<(String, String)> {
        let mode = self.mode_banner();
        let repeat = self.repeat_words().trim_end_matches(". ").to_owned();
        // A take and a sound waiting for its pad keep their own words: they are short-lived.
        if repeat.is_empty() || self.take_banner().is_some() || self.placing.is_some() {
            return mode;
        }
        let steps = self.pad_role() == PadRole::Steps;
        match mode {
            // NOTES, SOFT TO HARD and a latch already say how fast it repeats.
            Some((what, leave)) if what.contains("Repeat") || leave.contains("Repeat") => {
                Some((what, leave))
            }
            Some(mode) if steps => Some(mode),
            Some((what, leave)) => Some((format!("{what} + {repeat}"), leave)),
            None if self.screen == Screen::Repeat => None,
            None if steps => Some((
                format!("{repeat} waits"),
                "The pads are steps here. REPEAT again: off".to_owned(),
            )),
            None => Some((
                repeat,
                "Hold a pad: it repeats. REPEAT again: off".to_owned(),
            )),
        }
    }

    fn mode_banner(&self) -> Option<(String, String)> {
        // A sample take runs on every page, so it is named before any pad mode.
        if let Some(take) = self.take_banner() {
            return Some(take);
        }
        // The device has no BACK key: the banner names the printed key that leaves, or the
        // "<" it keeps in sight on the screen.
        let off = |key: &str| format!("{key} again: off");
        let (what, leave) = match self.pad_role() {
            PadRole::Place => {
                let Some(placing) = &self.placing else {
                    return None;
                };
                let what = match placing {
                    Placing::Sound(id) => self
                        .project
                        .sounds
                        .get(id)
                        .map_or_else(String::new, |sound| sound.name.clone()),
                    Placing::Parts { parts, .. } if parts.len() > 1 => {
                        format!("{} slices, on {} pads", parts.len(), parts.len())
                    }
                    Placing::Parts { .. } => "The slice".to_owned(),
                };
                (format!("Press a pad: {what}"), self.placing_leave())
            }
            PadRole::Copy { from } => (
                format!(
                    "Copy {} {}",
                    Self::label_of(from),
                    self.sound_on(from).unwrap_or_default()
                ),
                "Press the pad to copy it to. COPY again: cancel".to_owned(),
            ),
            PadRole::Solo => (
                "Solo".to_owned(),
                "Press pads to hear only those. SHIFT + MUTE again: off".to_owned(),
            ),
            // With pads muted, the banner gives the one press that hears them all again.
            PadRole::Mute if !self.muted_pads().is_empty() => (
                "Mute".to_owned(),
                "ERASE: all pads play again. MUTE again: off".to_owned(),
            ),
            PadRole::Mute => (
                "Mute".to_owned(),
                "Press pads to mute them. MUTE again: off".to_owned(),
            ),
            PadRole::Clear => (
                "Clear pad".to_owned(),
                match self.clear_asked() {
                    Some(pad) => format!(
                        "Press {} again to remove {}. Any key: cancel",
                        Self::label_of(pad),
                        self.sound_on(pad).unwrap_or_default()
                    ),
                    None => "Press a pad twice to take its sound off. SHIFT + ERASE: off".into(),
                },
            ),
            PadRole::EraseStep => (
                "Erase steps".to_owned(),
                "Press a lit step to take it away. ERASE again: off".to_owned(),
            ),
            PadRole::Erase if self.screen == Screen::Sounds => (
                "Erase".to_owned(),
                "Press a pad to erase its hits, or push on a sound. ERASE again: off".to_owned(),
            ),
            PadRole::Erase if self.playing() && !self.song => (
                "Erase".to_owned(),
                "Hold a pad: erases as it passes. ERASE again: off".to_owned(),
            ),
            PadRole::Erase => (
                "Erase".to_owned(),
                "Press a pad: all its hits go. ERASE again: off".to_owned(),
            ),
            PadRole::Fx => (
                "FX pads".to_owned(),
                format!("The pads move the effects. {}", off("FX PADS")),
            ),
            // STEPS keeps its pads: Notes and Levels wait until it is left.
            PadRole::Steps if self.scale.is_some() => (
                "Steps · notes wait".to_owned(),
                "The pads are steps here. NOTES again: off".to_owned(),
            ),
            PadRole::Steps if self.levels => (
                "Steps · levels wait".to_owned(),
                "The pads are steps here. SOFT TO HARD again: off".to_owned(),
            ),
            PadRole::Steps => return None,
            PadRole::Pick => (
                "Pick a sound".to_owned(),
                format!(
                    "Press the pad whose sound the pads play. Now: {}",
                    self.name()
                ),
            ),
            PadRole::Notes(scale) => (
                format!(
                    "Notes: {}, {} {}",
                    self.name(),
                    ROOTS[self.root],
                    SCALES[scale].0
                ),
                format!(
                    "{}Pad 9 plays it as it is. {}",
                    self.repeat_words(),
                    off("NOTES")
                ),
            ),
            PadRole::Levels => {
                let how = match self.levels_of {
                    LevelsOf::Pitch => "Pad 9 plays it as it is",
                    LevelsOf::Loudness => "Softest on pad 1, hardest on 16",
                    LevelsOf::Filter | LevelsOf::Length => "Pad 1 to 16, least to most",
                };
                (
                    format!("Soft to hard: {} {}", self.name(), self.levels_of.name()),
                    // With REPEAT on, its rate takes the place of how the pads go.
                    format!(
                        "{}. {}. SHIFT + it: {}",
                        match self.repeat_words() {
                            words if words.is_empty() => how.to_owned(),
                            words => words.trim_end_matches(". ").to_owned(),
                        },
                        off("SOFT TO HARD"),
                        self.next_levels().name().to_lowercase()
                    ),
                )
            }
            PadRole::Put(_) | PadRole::Play if !self.solo.is_empty() => {
                let pads: Vec<_> = self.solo.iter().map(|&pad| Self::label_of(pad)).collect();
                (
                    format!("Solo on: {}", pads.join(" ")),
                    if self.screen == Screen::Home {
                        "Only these are heard. SHIFT + MUTE, then the pads: change it".to_owned()
                    } else {
                        "Only these are heard. SHIFT + MUTE: change it".to_owned()
                    },
                )
            }
            // Muted pads stay muted after MUTE is off: at HOME the banner keeps them in sight.
            PadRole::Play if self.screen == Screen::Home && !self.muted_pads().is_empty() => {
                let pads: Vec<_> = (self.muted_pads().into_iter())
                    .map(Self::label_of)
                    .collect();
                let what = match pads.len() {
                    1..=4 => format!("Muted: {}", pads.join(" ")),
                    many => format!("{many} pads muted"),
                };
                let how = match pads.len() {
                    1 => "MUTE, then a muted pad: hear it again",
                    _ => "MUTE, then ERASE: all pads play again",
                };
                (what, how.to_owned())
            }
            PadRole::Put(_) | PadRole::Play if self.latch && !self.latched.is_empty() => (
                self.repeat_words().trim_end_matches(". ").to_owned(),
                format!(
                    "Press a pad again to stop it. {}",
                    off("SHIFT + REPEAT").replace(": off", ": all off")
                ),
            ),
            PadRole::Put(_) | PadRole::Bring(_) | PadRole::Part | PadRole::Play => return None,
        };
        Some((what, leave))
    }

    /// What a press on a pad does, in the hint line, while COPY, MUTE, SOLO or ERASE is on.
    pub(super) fn pad_hint(&self) -> Option<String> {
        Some(match self.pad_role() {
            PadRole::Copy { .. } => format!("Press a pad to copy {} to it", self.name_of_copy()),
            PadRole::Solo => "Press pads to hear only those".into(),
            PadRole::Mute => "Press the pads to mute".into(),
            PadRole::Clear => match self.clear_asked() {
                Some(pad) => format!(
                    "Press again to remove {} from pad {}",
                    self.sound_on(pad).unwrap_or_default(),
                    Self::label_of(pad)
                ),
                None => "Press a pad twice to take its sound off".into(),
            },
            PadRole::EraseStep => "Press a lit step to take it away. ERASE again: off".into(),
            PadRole::Erase if self.screen == Screen::Sounds => {
                "Push SELECT on a sound to remove it, or press a pad to erase its hits".into()
            }
            PadRole::Erase => {
                "Hold a pad while it plays: erases as it passes. Stopped: a press wipes the pad"
                    .into()
            }
            _ => return None,
        })
    }

    fn name_of_copy(&self) -> String {
        self.sound_on(self.copy_from).unwrap_or_default()
    }

    /// On the touch screen's pads, while a key has them: what a press on pad `index` does, so
    /// they show the mode as the device's pad lights do.
    pub(crate) fn pad_does(&self, role: PadRole, index: usize) -> Option<String> {
        let used = self
            .pads()
            .get(index)
            .is_some_and(|pad| !pad.layers.is_empty());
        let muted = self.pads().get(index).is_some_and(|pad| pad.mute);
        let words = match role {
            PadRole::Copy { from } if from == index => "Copying this",
            PadRole::Copy { .. } => "Copy here",
            PadRole::Solo if self.solo.contains(&index) => "Solo",
            PadRole::Solo if used => "Solo it",
            PadRole::Mute if used && muted => "Muted: unmute",
            PadRole::Mute if used => "Mute it",
            PadRole::Erase if self.has_hits(index) => "Erase hits",
            PadRole::Clear if self.clear_asked() == Some(index) => "Again: take it off",
            PadRole::Clear if used => "Take it off",
            PadRole::Pick if used => "Pick it",
            _ => return None,
        };
        Some(words.to_owned())
    }

    /// With REPEAT on, a sentence on how often, and whether let-go pads keep going:
    /// "Repeat 1/16. ", or nothing.
    fn repeat_words(&self) -> String {
        match self.repeat {
            Some(repeat) if self.latch => format!("Repeat {} latched. ", super::rate_words(repeat)),
            Some(repeat) => format!("Repeat {}. ", super::rate_words(repeat)),
            None => String::new(),
        }
    }

    /// Turns one key that takes the pads off, and says so.
    pub(super) fn mode_off(&mut self, which: Takes) {
        match which {
            Takes::Copy => {
                self.copy = false;
                self.say("Copy is off. Nothing was copied");
            }
            Takes::Solo => {
                self.soloing = false;
                self.say(if self.solo.is_empty() {
                    "Solo is off"
                } else {
                    "Solo keys off. The soloed pads stay: SHIFT + MUTE changes them"
                });
                self.sync();
            }
            Takes::Mute => {
                self.mute = false;
                // Leaving the keys doesn't unmute anything, so it says which pads stay muted.
                let pads: Vec<_> = (self.muted_pads().into_iter())
                    .map(Self::label_of)
                    .collect();
                match pads.len() {
                    0 => self.say("Mute is off"),
                    1..=4 => self.say(format!("Mute keys off. Still muted: {}", pads.join(" "))),
                    many => self.say(format!("Mute keys off. {many} pads stay muted")),
                }
            }
            Takes::Erase => {
                (self.erase, self.clearing) = (false, false);
                self.say("Erase is off");
            }
            Takes::Fx => {
                self.xy = false;
                self.end_xy();
                self.say("The pads play again");
            }
            Takes::Notes => {
                if let Some(scale) = self.scale.take() {
                    self.kept_scale = scale;
                }
                self.send(super::Command::Arp(super::Arp::Off));
                self.leave(Screen::Notes);
                // Repeat turned up on the NOTES page goes with them.
                if self.repeat_by_notes && self.repeat.is_some() {
                    self.repeat_off();
                    self.say("Notes are off, and their Repeat");
                } else {
                    self.say("Notes are off");
                }
            }
            Takes::Levels => {
                self.levels = false;
                self.say("Soft to hard is off");
            }
        }
        self.changed = true;
    }

    /// Leaves whatever mode the banner names, as its leave key on the touch screen does, and
    /// BACK does too.
    pub(crate) fn leave_mode(&mut self) {
        if self.take.is_some() {
            self.end_take();
            return;
        }
        match self.pad_role() {
            PadRole::Place => self.cancel_placing(),
            PadRole::Put(_)
            | PadRole::Bring(_)
            | PadRole::Part
            | PadRole::Play
            | PadRole::Steps
                if self.taken().is_none() =>
            {
                if !self.solo.is_empty() {
                    self.solo.clear();
                    self.sync();
                    self.say("Every pad is heard again");
                } else if self.latch {
                    self.set_latch(false);
                    self.say("The latched pads stop");
                } else if self.repeat.is_some() && self.screen != Screen::Repeat {
                    // The banner named Repeat: leaving it turns Repeat off.
                    self.repeat_off();
                }
            }
            _ => {
                if let Some(which) = self.taken() {
                    self.mode_off(which);
                }
            }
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

#[cfg(test)]
mod pad_role_tests {
    use super::super::{App, Key, Screen, worker};
    use super::{LevelsOf, PadRole};
    use crate::project::model::Length;

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-roles-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        let wake: worker::Wake = std::sync::Arc::new(|| {});
        crate::app::test_kit::seed(&home);
        App::new(&home, None, 48_000, &wake)
    }

    fn said(app: &App) -> String {
        app.message
            .as_ref()
            .map(|(words, _)| words.clone())
            .unwrap_or_default()
    }

    /// Hits for pad `pad` on steps `steps`, put there on STEPS.
    fn steps(app: &mut App, pad: usize, steps: &[usize]) {
        app.select(pad);
        app.press(Key::Open(Screen::Steps));
        for &step in steps {
            app.press_pad(step, 100);
        }
        app.press(Key::Back);
    }

    /// The STEPS hint line, with nothing just said over it.
    fn steps_hint(app: &mut App) -> String {
        app.message = None;
        let hint = app.page().hint;
        assert!(crate::screen::fits_hint(&hint), "said whole: {hint}");
        hint
    }

    #[test]
    fn steps_hint_names_the_dots_the_next_bar_and_copy_onto_an_empty_bar() {
        let mut app = app();
        steps(&mut app, 0, &[0, 8]);
        app.select(1);
        app.press(Key::Open(Screen::Steps));
        let hint = steps_hint(&mut app);
        assert!(hint.contains("Dots: other sounds' hits"), "{hint}");
        // Grown to two bars, bar 2 starts empty: nothing is copied by itself.
        app.edit_sequence("bars", |one| one.length = Length::Bars(2));
        assert!(app.bar_empty(1));
        let hint = steps_hint(&mut app);
        assert!(hint.contains("Turn SELECT past 16: bar 2"), "{hint}");
        app.turn_select(16);
        let hint = steps_hint(&mut app);
        assert_eq!(hint, "Bar 2 is empty. COPY: bar 1 onto bar 2");
        // COPY there fills it from bar 1, every sound, and bar 2 stays shown.
        app.press(Key::Copy);
        assert!(
            said(&app).starts_with("Bar 1 copied to bar 2"),
            "{}",
            said(&app)
        );
        assert!(!app.bar_empty(1));
        assert_eq!(app.row / app.bar_steps(), 1);
        let hint = steps_hint(&mut app);
        assert!(hint.contains("Turn SELECT back: bar 1"), "{hint}");
        app.press(Key::Undo);
        assert!(app.bar_empty(1));
    }

    #[test]
    fn copy_onto_a_bar_with_hits_copies_only_the_sound_shown() {
        let mut app = app();
        steps(&mut app, 0, &[0, 8]);
        app.edit_sequence("bars", |one| one.length = Length::Bars(2));
        // Pad 1 plays something of its own in bar 2.
        steps(&mut app, 1, &[]);
        app.press(Key::Open(Screen::Steps));
        app.turn_select(16);
        app.press_pad(4, 100);
        app.press(Key::Back);
        // Back on pad 0, bar 1: COPY puts its bar 1 on bar 2 and leaves pad 1's hit there.
        app.select(0);
        app.press(Key::Open(Screen::Steps));
        app.press(Key::Copy);
        assert!(said(&app).contains("Only "), "{}", said(&app));
        assert_eq!(
            app.step_levels()
                .iter()
                .filter(|level| **level > 0.0)
                .count(),
            4
        );
        app.select(1);
        let levels = app.step_levels();
        assert!(levels[16 + 4] > 0.0, "pad 1's own bar 2 hit stays");
    }

    #[test]
    fn a_page_key_ends_erase_so_the_next_page_is_safe() {
        let mut app = app();
        app.press(Key::Erase);
        assert!(app.erase);
        app.press(Key::Open(Screen::Song));
        assert!(
            !app.erase,
            "SONG opens with ERASE off: a push there deletes nothing"
        );
    }

    #[test]
    fn erase_says_hold_while_playing_and_press_when_stopped() {
        let mut app = app();
        app.press(Key::Erase);
        app.message = None;
        let hint = app.page().hint;
        assert!(hint.starts_with("Hold a pad while it plays"), "{hint}");
        assert!(crate::screen::fits_hint(&hint), "said whole: {hint}");
        let (_, leave) = app.banner().unwrap();
        assert!(leave.contains("ERASE again: off"), "{leave}");
    }

    #[test]
    fn one_key_has_the_pads_at_a_time_and_says_what_went_off() {
        let mut app = app();
        app.press(Key::Notes);
        assert!(matches!(app.pad_role(), PadRole::Notes(_)));
        app.press(Key::Fx);
        assert_eq!(app.pad_role(), PadRole::Fx);
        assert!(app.scale.is_none());
        assert!(said(&app).contains("Notes are off"), "{}", said(&app));
        assert!(app.banner().unwrap().0.starts_with("FX"));
        app.press(Key::Mute);
        assert_eq!(app.pad_role(), PadRole::Mute);
        assert!(!app.xy && said(&app).contains("FX pads are off"));
        let (what, leave) = app.banner().expect("MUTE is named");
        assert_eq!(what, "Mute");
        assert!(leave.contains("MUTE again"), "{leave}");
        // The pads, the banner and the press all follow MUTE.
        app.press_pad(2, 100);
        assert!(app.pads()[2].mute);
        assert_eq!(
            app.pad_light(2),
            (super::super::MUTED_COLOR, super::super::MUTED)
        );
        app.press(Key::Back);
        assert_eq!(app.pad_role(), PadRole::Play);
        // MUTE is off, but the muted pad stays in sight at HOME.
        let (what, leave) = app.banner().expect("the muted pad is named");
        assert_eq!(what, format!("Muted: {}", App::label_of(2)));
        assert!(leave.starts_with("MUTE"), "{leave}");
    }

    #[test]
    fn notes_pads_light_the_sound_and_bank_keeps_it() {
        let mut app = app();
        app.select(0);
        let color = app.pad().unwrap().color;
        app.press(Key::Back);
        app.press(Key::Notes);
        let (what, _) = app.banner().unwrap();
        assert!(what.contains(&app.name()), "{what}");
        // Every pad plays the sound, so every pad is lit in its colour; pad 9 the brightest.
        assert!((0..16).all(|pad| app.pad_light(pad).0 == color && app.pad_light(pad).1 > 0.0));
        assert!(app.pad_light(8).1 > app.pad_light(9).1);
        app.press(Key::Bank);
        assert_eq!(app.selection.pad, 0, "BANK keeps the sound the notes play");
        assert_eq!(app.bank, 1);
        assert!(said(&app).contains("SHIFT"), "{}", said(&app));
        // SHIFT + a pad picks the sound.
        app.press(Key::Shift);
        app.press(Key::Bank);
        assert_eq!(app.bank, 0, "SHIFT + BANK goes back");
        app.press(Key::Shift);
        assert_eq!(app.pad_role(), PadRole::Pick);
        app.press_pad(3, 100);
        assert_eq!(app.selection.pad, 3);
        assert!(said(&app).starts_with("Notes now play"));
        assert!(matches!(app.pad_role(), PadRole::Notes(_)));
    }

    #[test]
    fn erase_on_steps_takes_the_step_not_another_pad() {
        let mut app = app();
        steps(&mut app, 4, &[0, 4]);
        steps(&mut app, 0, &[4, 8]);
        assert!(app.has_hits(4));
        app.press(Key::Open(Screen::Steps));
        app.press(Key::Erase);
        assert_eq!(app.pad_role(), PadRole::EraseStep);
        assert_eq!(app.pad_light(4), (0, 0.6), "the step with a hit lights red");
        assert_eq!(app.pad_light(5).1, 0.0);
        app.press_pad(4, 100);
        assert_eq!(app.selection.pad, 0, "still on the same sound");
        assert_eq!(
            app.step_levels()
                .iter()
                .filter(|level| **level > 0.0)
                .count(),
            1
        );
        assert!(app.has_hits(4), "pad A05 keeps its hits");
        assert!(said(&app).starts_with("Step 5"), "{}", said(&app));
    }

    #[test]
    fn copy_keeps_its_pad_past_bank_and_says_what_it_replaced() {
        let mut app = app();
        app.select(20);
        app.press(Key::Copy);
        assert!(!app.copy, "an empty pad is not copied");
        assert!(said(&app).contains("Pick a pad with a sound"));
        app.select(0);
        let kick = app.name();
        app.press(Key::Copy);
        assert_eq!(app.pad_role(), PadRole::Copy { from: 0 });
        assert!(app.banner().unwrap().0.contains(&kick));
        app.press_pad(0, 100);
        assert!(app.copy, "the same pad: press another");
        app.press(Key::Bank);
        app.press_pad(4, 100);
        assert_eq!(app.pads()[20].layers, app.pads()[0].layers);
        assert!(!app.copy);
        // Over a pad in use, it says what was there.
        app.select(1);
        app.press(Key::Copy);
        app.press_pad(2, 100);
        assert!(said(&app).contains("UNDO"), "{}", said(&app));
    }

    #[test]
    fn copy_on_sounds_copies_rather_than_putting_the_sound_turned_to() {
        let mut app = app();
        app.select(0);
        let layers = app.pads()[0].layers.clone();
        app.press(Key::Open(Screen::Sounds));
        app.turn_select(1);
        app.press(Key::Copy);
        app.bank = 1;
        app.press_pad(0, 100);
        assert_eq!(app.pads()[16].layers, layers);
        assert!(!app.copy);
    }

    #[test]
    fn shift_erase_is_clear_pad_and_goes_off_after_one() {
        let mut app = app();
        app.press(Key::Shift);
        app.press(Key::Erase);
        assert_eq!(app.pad_role(), PadRole::Clear);
        assert!(app.banner().unwrap().0.starts_with("Clear pad"));
        assert!(!app.pads()[2].layers.is_empty());
        app.press_pad(2, 100);
        assert!(!app.pads()[2].layers.is_empty(), "the first press asks");
        assert!(said(&app).starts_with("Press again"), "{}", said(&app));
        app.press_pad(2, 100);
        assert!(
            app.pads()[2].layers.is_empty(),
            "the tapped SHIFT was not lost"
        );
        assert!(!app.erase, "one pad, then it is off");
        assert!(said(&app).contains("UNDO"));
    }

    #[test]
    fn solos_stay_until_asked_and_are_shown() {
        let mut app = app();
        app.press(Key::Shift);
        app.press(Key::Mute);
        assert_eq!(app.pad_role(), PadRole::Solo);
        app.press_pad(2, 100);
        app.press(Key::Mute);
        assert_eq!(app.pad_role(), PadRole::Mute);
        app.press(Key::Back);
        assert!(app.solo.contains(&2), "leaving MUTE keeps the solo");
        let (what, leave) = app.banner().expect("solo is shown");
        assert!(what.contains("A03"), "{what}");
        assert!(leave.contains("SHIFT + MUTE"), "{leave}");
        assert!(app.pad_light(0).1 < app.pad_light(2).1);
        app.press(Key::Back);
        assert!(app.solo.is_empty());
        assert!(app.banner().is_none());
    }

    #[test]
    fn back_at_home_leaves_the_mode_before_stopping() {
        let mut app = app();
        app.press(Key::Levels);
        app.press(Key::Open(Screen::Pad));
        app.press(Key::Back);
        assert_eq!(app.screen, Screen::Home);
        assert!(app.levels, "leaving a page keeps the mode");
        assert!(app.banner().unwrap().1.contains("again: off"));
        app.press(Key::Back);
        assert!(!app.levels);
    }

    #[test]
    fn always_hard_only_ends_levels_of_loudness() {
        let mut app = app();
        app.levels_of = LevelsOf::Pitch;
        app.press(Key::Levels);
        app.press(Key::Full);
        assert!(app.levels && app.full, "pitch levels play at full strength");
        app.press(Key::Full);
        app.levels_of = LevelsOf::Loudness;
        app.press(Key::Full);
        assert!(!app.levels);
        assert!(said(&app).contains("Soft to hard is off"));
        // LEVELS keeps the scale Notes had, and leaves its page.
        app.press(Key::Notes);
        app.kept_scale = 0;
        app.scale = Some(5);
        app.press(Key::Levels);
        assert_eq!(app.kept_scale, 5);
        assert_ne!(app.screen, Screen::Notes);
        assert!(!app.full, "loudness levels end Always Hard");
        app.press(Key::Shift);
        app.press(Key::Notes);
        assert_eq!(
            app.scale,
            Some(5),
            "SHIFT + NOTES comes back in the same scale"
        );
        assert_eq!(app.screen, Screen::Notes);
    }

    #[test]
    fn latch_shows_and_rate_off_lets_go() {
        let mut app = app();
        app.press(Key::Shift);
        app.press(Key::Repeat);
        assert!(app.latch);
        assert_eq!(app.screen, Screen::Repeat, "the latch is on its page");
        app.press_pad(0, 100);
        app.release_pad(0);
        assert!(!app.latched.is_empty());
        app.press(Key::Back);
        let (what, _) = app.banner().expect("latched pads are named");
        assert!(what.contains("latched"), "{what}");
        // Rate turned to Off on the REPEAT page: as the REPEAT key, it lets go of them too.
        app.screen = Screen::Repeat;
        app.set_dial(0, 0.0);
        assert!(app.repeat.is_none());
        assert!(!app.latch && app.latched.is_empty());
    }

    #[test]
    fn steps_pause_notes_and_say_so() {
        let mut app = app();
        app.press(Key::Notes);
        app.press(Key::Open(Screen::Steps));
        assert_eq!(app.pad_role(), PadRole::Steps);
        let (what, _) = app.banner().unwrap();
        assert!(what.starts_with("Steps"), "{what}");
    }

    /// A sound placed from the touch screen's Sample tab lands on its pad, and the screen goes
    /// back to Sample to work on it. Cancelling goes back too.
    #[test]
    fn a_sound_placed_from_a_tab_goes_back_to_it() {
        use crate::screen::os::Tab;
        let mut app = app();
        let id = app.pads()[0].layers[0].sound;
        app.open_os();
        app.os = Some(Tab::Sample);
        app.start_placing(super::Placing::Sound(id));
        assert_eq!(app.os, Some(Tab::Main), "the pads come up to press one");
        app.press_pad(15, 100);
        assert_eq!(app.os, Some(Tab::Sample));
        app.start_placing(super::Placing::Sound(id));
        app.cancel_placing();
        assert_eq!(app.os, Some(Tab::Sample));
    }
}
