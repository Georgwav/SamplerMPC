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

    fn show_sequence(&mut self, index: usize) {
        self.selection.sequence = index;
        self.selection.track = 0;
        self.grid_from = 0;
        self.sync();
    }
}
