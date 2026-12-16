//! The Sample tab: the selected pad's sound to trim, chop and shape, and what its clicks do.

use super::*;
use crate::app::pages::PARTS;
use crate::project::model::Layer;
use crate::screen::os::Sample;

impl App {
    /// What the Sample tab shows of the selected pad's sound.
    pub(super) fn os_sample(&mut self, layer: &Layer) -> Option<Sample> {
        self.wave(true).map(|peaks| {
            let whole = self
                .selection
                .sound_of(&self.project)
                .map_or(0.0, |sound| sound.seconds()) as f32;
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
                peaks: std::sync::Arc::new(as_heard(&peaks, layer, start, end, whole)),
                start,
                end,
                cuts,
                parts,
                chop: self.parts,
                reverse: layer.reverse,
                normalize: layer.normalize,
                gain: layer.gain,
                semitones: layer.semitones,
                cents: layer.cents,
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

/// The outline as the pad plays it: the part that plays is drawn reversed, faded and as loud
/// as it sounds, so every switch and slider shows on the wave.
fn as_heard(peaks: &[f32], layer: &Layer, start: f32, end: f32, whole: f32) -> Vec<f32> {
    let mut peaks = peaks.to_vec();
    let bars = peaks.len();
    let from = ((start * bars as f32).floor() as usize).min(bars);
    let to = ((end * bars as f32).ceil() as usize).clamp(from, bars);
    let part = &mut peaks[from..to];
    if part.is_empty() {
        return peaks;
    }
    if layer.reverse {
        part.reverse();
    }
    let mut gain = layer.gain;
    if layer.normalize {
        gain /= part.iter().copied().fold(0.001, f32::max);
    }
    // Seconds per bar of the outline.
    let length = (end - start) * whole;
    let seconds = length / part.len() as f32;
    for (index, peak) in part.iter_mut().enumerate() {
        let at = (index as f32 + 0.5) * seconds;
        let rise = (at / layer.fade_in.max(1e-6)).min(1.0);
        let fall = ((length - at) / layer.fade_out.max(1e-6)).min(1.0);
        *peak = (*peak * gain * rise * fall).clamp(0.0, 1.0);
    }
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::{Sound, SoundId};

    fn layer() -> Layer {
        let sound = Sound {
            name: String::new(),
            file: String::new(),
            frames: 48_000,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: crate::project::model::Origin::File,
        };
        Layer {
            normalize: false,
            fade_in: 0.0,
            fade_out: 0.0,
            ..Layer::whole(SoundId(1), &sound)
        }
    }

    #[test]
    fn the_wave_shows_reverse_gain_and_fades() {
        let peaks = [0.1, 0.2, 0.3, 0.4];
        let plain = as_heard(&peaks, &layer(), 0.0, 1.0, 1.0);
        assert_eq!(plain, peaks);
        let back = Layer {
            reverse: true,
            ..layer()
        };
        assert_eq!(as_heard(&peaks, &back, 0.5, 1.0, 1.0), [0.1, 0.2, 0.4, 0.3]);
        let loud = Layer {
            normalize: true,
            ..layer()
        };
        assert!((as_heard(&peaks, &loud, 0.0, 1.0, 1.0)[3] - 1.0).abs() < 1e-6);
        let faded = Layer {
            fade_in: 0.5,
            ..layer()
        };
        let shown = as_heard(&peaks, &faded, 0.0, 1.0, 1.0);
        assert!(shown[0] < 0.1 && (shown[3] - 0.4).abs() < 1e-6);
    }
}
