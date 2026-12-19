//! The Main tab: the sequence, the selected pad and the sixteen pads, and what their clicks do.

use super::*;
use crate::app::Field;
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
