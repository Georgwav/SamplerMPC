//! The Sample tab: the selected pad's sound to trim, chop and shape, and what its clicks do.

use super::*;
use crate::app::pages::PARTS;
use crate::project::model::{Layer, SoundId};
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
                chop: if self.marks.is_some() {
                    crate::screen::os::BY_HAND
                } else {
                    self.parts
                },
                sense: self.sense,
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
            Spot::Chop(way) => {
                self.parts = way.min(PARTS.len() - 1);
                self.marks = None;
            }
            Spot::CutAdd { wave } => {
                let along = Hit { rect: wave, ..hit };
                self.add_cut(along.across(x));
            }
            Spot::CutMove { .. } => {}
            Spot::CutRemove(index) => self.remove_cut(index),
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
            Spot::CutMove { index, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.move_cut(index, along.across(x));
            }
            Spot::Trim { end, wave } => {
                let along = Hit { rect: wave, ..hit };
                self.trim(end, along.across(x).into());
            }
            _ => return false,
        }
        true
    }
}

impl App {
    /// The cuts inside the part that plays, as frames of the sound, from wherever they came.
    fn inner_marks(&self) -> Vec<u64> {
        self.cuts()
            .iter()
            .skip(1)
            .map(|(start, _)| *start as u64)
            .collect()
    }

    /// A frame of the selected sound at a share of it, on a quiet zero crossing.
    fn frame_at(&self, share: f32) -> Option<(SoundId, u64, u64)> {
        let layer = self.selection.layer_of(&self.project)?;
        let audio = self.audio.get(&layer.sound)?;
        let frame = (share.clamp(0.0, 1.0) * audio.frames.len() as f32) as usize;
        let frame = crate::media::chop::snap_frames(&audio.frames, frame) as u64;
        let shortest = (crate::media::chop::MIN_SLICE * f64::from(audio.rate)) as u64;
        Some((layer.sound, frame, shortest))
    }

    fn set_marks(&mut self, sound: SoundId, mut marks: Vec<u64>) {
        marks.sort_unstable();
        self.marks = Some((sound, marks));
        self.changed = true;
    }

    /// A cut where the strip under the wave was clicked, unless it is too near another.
    fn add_cut(&mut self, share: f32) {
        let Some((sound, frame, shortest)) = self.frame_at(share) else {
            return;
        };
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return;
        };
        let (start, end) = (layer.start, layer.end);
        let mut marks = self.inner_marks();
        let roomy = frame >= start + shortest
            && frame + shortest <= end
            && marks.iter().all(|mark| mark.abs_diff(frame) >= shortest);
        if roomy {
            marks.push(frame);
            self.set_marks(sound, marks);
        }
    }

    /// Moves one cut, never past its neighbours.
    fn move_cut(&mut self, index: usize, share: f32) {
        let Some((sound, frame, shortest)) = self.frame_at(share) else {
            return;
        };
        let Some(layer) = self.selection.layer_of(&self.project) else {
            return;
        };
        let mut marks = self.inner_marks();
        if index >= marks.len() {
            return;
        }
        let before = index.checked_sub(1).map_or(layer.start, |one| marks[one]);
        let after = marks.get(index + 1).copied().unwrap_or(layer.end);
        let (low, high) = (before + shortest, after.saturating_sub(shortest));
        if low <= high {
            marks[index] = frame.clamp(low, high);
            self.set_marks(sound, marks);
        }
    }

    fn remove_cut(&mut self, index: usize) {
        let Some(sound) = self
            .selection
            .layer_of(&self.project)
            .map(|layer| layer.sound)
        else {
            return;
        };
        let mut marks = self.inner_marks();
        if index < marks.len() {
            marks.remove(index);
            self.set_marks(sound, marks);
        }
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
    use crate::project::model::Sound;

    /// An app with one second of a steady tone on the selected pad.
    pub(in crate::app) fn with_tone() -> App {
        let mut app = super::super::tests::app();
        let frames: Vec<[f32; 2]> = (0..48_000).map(|n| [(n as f32 * 0.05).sin(); 2]).collect();
        let audio = std::sync::Arc::new(crate::media::files::Audio {
            frames,
            rate: 48_000,
        });
        app.added(crate::app::worker::Added {
            origin: crate::project::model::Origin::File,
            name: "Tone".into(),
            file: "tone.wav".into(),
            audio,
        });
        app
    }

    #[test]
    fn cuts_are_added_moved_and_taken_away_by_hand() {
        let mut app = with_tone();
        app.parts = 3; // two parts
        assert_eq!(app.cuts().len(), 2);
        app.add_cut(0.25);
        assert_eq!(app.cuts().len(), 3);
        let first = app.cuts()[1].0;
        assert!(first.abs_diff(12_000) < 600, "{first}");
        // Never past the next cut.
        app.move_cut(0, 0.9);
        let moved = app.cuts()[1].0;
        assert!(moved < 24_000 && moved > 20_000, "{moved}");
        // Too near another: no new cut.
        app.add_cut(0.5);
        assert_eq!(app.cuts().len(), 3);
        app.remove_cut(0);
        assert_eq!(app.cuts().len(), 2);
        // A way of chopping clears what was done by hand.
        app.sample_press(
            Hit {
                rect: [0.0; 4],
                spot: Spot::Chop(4),
            },
            0.0,
        );
        assert_eq!(app.cuts().len(), 4);
    }

    #[test]
    fn chops_by_beats_and_bars_at_the_tempo() {
        let mut app = with_tone();
        app.edit_sequence("tempo", |one| one.tempo = 120.0);
        app.parts = 1; // beats: half a second each
        assert_eq!(app.cuts(), [(0, 24_000), (24_000, 48_000)]);
        app.parts = 2; // a 4/4 bar is two seconds: one part
        assert_eq!(app.cuts().len(), 1);
    }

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
