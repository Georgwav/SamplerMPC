//! Recording from the Sample tab: what it shows of a take, and what its clicks do.

use super::*;
use crate::app::library::QUIETEST;
use crate::screen::os::{Rec, RecState};

impl App {
    /// The inputs there are, read once and again whenever a take starts.
    pub(in crate::app) fn input_names(&mut self) -> Vec<String> {
        self.inputs
            .get_or_insert_with(crate::audio::input::names)
            .clone()
    }

    /// What the Sample tab shows of recording: the choices, and the take while it runs.
    pub(super) fn os_rec(&mut self) -> Rec {
        let inputs = if self.os == Some(Tab::Sample) {
            self.input_names()
        } else {
            Vec::new()
        };
        let input = self
            .input_name
            .as_ref()
            .and_then(|name| inputs.iter().position(|one| one == name))
            .unwrap_or(0);
        let mut rec = Rec {
            device: self.sample_self,
            threshold: self.threshold,
            bars: self.take_bars,
            inputs,
            input,
            ..Rec::default()
        };
        if let Some(take) = &self.take {
            rec.state = if take.started {
                RecState::Recording
            } else {
                RecState::Listening
            };
            rec.level = take.level;
            rec.seconds = take.seconds();
            rec.peaks = std::sync::Arc::new(take.peaks(400));
            rec.share = take.share();
        }
        rec
    }

    /// A press on the recording choices. True if it was one of theirs.
    pub(super) fn record_press(&mut self, hit: Hit) -> bool {
        match hit.spot {
            Spot::RecToggle => {
                if self.take.is_none() {
                    // Plugged in since: read the inputs again.
                    self.inputs = None;
                }
                self.toggle_take();
            }
            Spot::RecFrom(index) => {
                self.sample_self = false;
                self.input_name = self.input_names().get(index).cloned();
            }
            Spot::RecDevice => self.sample_self = true,
            Spot::RecLength(bars) => self.take_bars = bars,
            _ => return false,
        }
        self.changed = true;
        true
    }

    /// The Starts slider: from at once, at the left, to only a loud sound.
    pub(super) fn set_threshold(&mut self, share: f64) {
        // Plus zero, so the top reads "0 dB", not "-0 dB".
        self.threshold = (QUIETEST * (1.0 - share as f32)).round() + 0.0;
        self.changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_choices_change_what_a_take_does() {
        let mut app = super::super::tests::app();
        let press = |app: &mut App, spot| {
            assert!(app.record_press(Hit {
                rect: [0.0; 4],
                spot
            }));
        };
        press(&mut app, Spot::RecDevice);
        assert!(app.os_rec().device);
        press(&mut app, Spot::RecLength(4));
        assert_eq!(app.os_rec().bars, 4);
        app.set_threshold(0.0);
        assert_eq!(app.os_rec().threshold, QUIETEST);
        app.set_threshold(0.5);
        assert_eq!(app.os_rec().threshold, -30.0);
        assert_eq!(app.os_rec().state, RecState::Ready);
    }
}
