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
            }
            Spot::RenameSequence => match self.typing() {
                Some((Field::Sequence(_), _)) => self.finish_typing(),
                _ => self.start_typing(Field::Sequence(self.sequence().id)),
            },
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
            Spot::ClearPad => self.clear_pad(self.selection.pad),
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
}
