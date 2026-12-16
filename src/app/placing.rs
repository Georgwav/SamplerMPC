//! Putting a sound or the parts of a chop on a pad of your choosing, and the modes that change
//! what the pads do, named while they are on so they are never on by surprise.

use super::App;
use crate::project::model::SoundId;

impl App {
    /// While a mode changes what the pads do: what is on, and how to leave it. Both screens
    /// show it as a strip that stays until it is left.
    pub(crate) fn banner(&self) -> Option<(String, String)> {
        None
    }

    /// Leaves whatever mode the banner names, as its leave key on the touch screen does.
    pub(crate) fn leave_mode(&mut self) {}

    /// A sound chosen from a list, to work on: the pad it is on, or onto the selected pad if
    /// that is empty, or else waiting for a press on the pad it should go on.
    pub(crate) fn pick_sound(&mut self, id: SoundId) {
        let _ = id;
    }
}
