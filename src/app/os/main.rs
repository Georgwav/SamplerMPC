//! The Main tab: the sequence, the selected pad and the sixteen pads, and what their clicks do.

use super::*;
use crate::app::pages::METERS;
use crate::project::model::PadMode;

impl App {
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
            }
            Spot::RenameSequence if self.naming.is_none() => {
                self.naming = Some(self.sequence().name.clone());
            }
            Spot::RenameSequence => self.finish_naming(),
            Spot::CopySequence => {
                let name = self.sequence().name.clone();
                self.new_sequence(true);
                let last = self.project.sequences.len() - 1;
                let copy = format!("{name} copy");
                self.edit("rename", |project, _| project.sequences[last].name = copy);
                self.show_sequence(last);
                self.row = 0;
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
            _ => return false,
        }
        true
    }

    pub(super) fn show_sequence(&mut self, index: usize) {
        self.selection.sequence = index;
        self.selection.track = 0;
        self.grid_from = 0;
        self.sync();
    }

    /// Takes the selected sequence away, and its place in the song. UNDO brings it back.
    fn delete_sequence(&mut self) {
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
        self.say(format!("{name} is deleted. UNDO brings it back"));
    }

    /// While renaming: what has been typed so far.
    pub fn naming(&self) -> Option<&str> {
        self.naming.as_deref()
    }

    /// Takes one key while the sequence is being renamed.
    pub fn type_name(&mut self, key: NameKey) {
        let Some(name) = &mut self.naming else {
            return;
        };
        self.changed = true;
        match key {
            NameKey::Text(text) => {
                for letter in text.chars().filter(|letter| !letter.is_control()) {
                    if name.chars().count() < 24 {
                        name.push(letter);
                    }
                }
            }
            NameKey::Erase => {
                name.pop();
            }
            NameKey::Done => self.finish_naming(),
            NameKey::Cancel => self.naming = None,
        }
    }

    /// Keeps the name typed, unless nothing was.
    pub fn finish_naming(&mut self) {
        let Some(name) = self.naming.take() else {
            return;
        };
        self.changed = true;
        let name = name.trim().to_owned();
        if !name.is_empty() && name != self.sequence().name {
            self.edit_sequence("rename", |one| one.name = name);
        }
    }
}

/// A key pressed while a sequence is being renamed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameKey {
    Text(String),
    Erase,
    Done,
    Cancel,
}
