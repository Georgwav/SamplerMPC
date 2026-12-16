//! The Sample tab: the selected pad's sound to trim, chop and shape, and what its clicks do.

use super::*;
use crate::app::pages::PARTS;
use crate::project::model::Layer;
use crate::screen::os::Sample;

impl App {
    /// What the Sample tab shows of the selected pad's sound.
    pub(super) fn os_sample(&mut self, layer: &Layer) -> Option<Sample> {
        self.wave(true).map(|peaks| {
            let length = self
                .selection
                .sound_of(&self.project)
                .map_or(1, |sound| sound.frames.max(1)) as f32;
            let (start, end) = (layer.start as f32 / length, layer.end as f32 / length);
            let (cuts, parts) = self.cuts_shown();
            Sample {
                name: self.name(),
                seconds: self
                    .selection
                    .sound_of(&self.project)
                    .map_or(0.0, |sound| sound.seconds()),
                peaks,
                start,
                end,
                cuts,
                parts,
                chop: self.parts,
                reverse: layer.reverse,
                normalize: layer.normalize,
                gain: layer.gain,
                semitones: layer.semitones,
                fade_in: layer.fade_in,
                fade_out: layer.fade_out,
                at: self.play_share().map(|share| start + share * (end - start)),
            }
        })
    }

    /// A press on the Sample tab. True if it was one of its own.
    pub(super) fn sample_press(&mut self, hit: Hit, x: f32) -> bool {
        match hit.spot {
            Spot::Wave => self.hear_part(hit.across(x)),
            Spot::Trim { end, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.trim(end, along.across(x).into());
            }
            Spot::Chop(way) => self.parts = way.min(PARTS.len() - 1),
            Spot::SendParts => self.send_parts(),
            Spot::Reverse => self.edit_layer("reverse", |layer| layer.reverse = !layer.reverse),
            Spot::Normalize => {
                self.edit_layer("normalise", |layer| layer.normalize = !layer.normalize);
            }
            Spot::Preview => self.preview(),
            _ => return false,
        }
        true
    }

    /// A drag on the Sample tab. True if it was one of its own.
    pub(super) fn sample_drag(&mut self, hit: Hit, x: f32) -> bool {
        match hit.spot {
            Spot::Trim { end, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.trim(end, along.across(x).into());
            }
            _ => return false,
        }
        true
    }
}
