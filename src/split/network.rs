//! Runs a song through the network, 7.8 seconds at a time.

use std::path::Path;
use std::sync::Arc;

#[cfg(target_os = "macos")]
use ort::ep::coreml::{ComputeUnits, ModelFormat};
use ort::session::Session;
use ort::value::Tensor;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::audio::engine::Frame;

pub const RATE: u32 = 44_100;
const SEGMENT: usize = 343_980;
const WINDOW: usize = 4096;
const HOP: usize = 1024;
const BINS: usize = WINDOW / 2;
const FRAMES: usize = 336;
const PAD: usize = HOP / 2 * 3;
const PADDED: usize = (FRAMES + 3) * HOP;
/// Neighbouring pieces share a quarter, which hides the seams.
const STRIDE: usize = SEGMENT / 4 * 3;

pub struct Network {
    session: Session,
    waves: Waves,
}

impl Network {
    pub fn open(folder: &Path) -> Result<Self, String> {
        let cache = folder.join("compiled");
        let open = || -> ort::Result<Session> {
            let builder = Session::builder()?;
            #[cfg(target_os = "macos")]
            let builder = builder.with_execution_providers([ort::ep::CoreML::default()
                .with_model_format(ModelFormat::MLProgram)
                .with_static_input_shapes(true)
                .with_compute_units(ComputeUnits::CPUAndGPU)
                .with_model_cache_dir(cache.display())
                .build()])?;
            { builder }.commit_from_file(folder.join("graph.onnx"))
        };
        std::fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
        let session = open().map_err(|error| format!("The splitter can't start: {error}"))?;
        trim(&cache, false);
        Ok(Self {
            session,
            waves: Waves::new(),
        })
    }

    /// Drums, bass, other and vocals, each as long as the song.
    pub fn split(
        &mut self,
        song: &[Frame],
        progress: impl Fn(f32),
    ) -> Result<[Vec<Frame>; 4], String> {
        let mono = song
            .iter()
            .map(|frame| f64::from(frame[0] + frame[1]) / 2.0);
        let count = song.len().max(2) as f64;
        let mean = mono.clone().sum::<f64>() / count;
        let spread = mono.map(|x| (x - mean).powi(2)).sum::<f64>() / (count - 1.0);
        let (mean, spread) = (mean as f32, spread.sqrt() as f32 + 1e-8);

        let mut parts = [(); 4].map(|()| vec![[0.0f32; 2]; song.len()]);
        let mut total = vec![0.0f32; song.len()];
        for offset in (0..song.len()).step_by(STRIDE) {
            progress(offset as f32 / song.len() as f32);
            let length = SEGMENT.min(song.len() - offset);
            // The last piece sits in the middle, with the song before it as a lead-in.
            let lead = (SEGMENT - length) / 2;
            let mix: Vec<f32> = (0..2)
                .flat_map(|side| {
                    (0..SEGMENT).map(move |i| {
                        (offset + i)
                            .checked_sub(lead)
                            .and_then(|at| song.get(at))
                            .map_or(0.0, |frame| (frame[side] - mean) / spread)
                    })
                })
                .collect();
            let found = self
                .piece(mix)
                .map_err(|error| format!("Splitting failed: {error}"))?;
            for i in 0..length {
                let weight = (i + 1).min(SEGMENT - i) as f32 / (SEGMENT / 2) as f32;
                total[offset + i] += weight;
                for (part, found) in parts.iter_mut().zip(found.chunks(SEGMENT * 2)) {
                    for side in 0..2 {
                        part[offset + i][side] += found[side * SEGMENT + lead + i] * weight;
                    }
                }
            }
        }
        for part in &mut parts {
            for (frame, total) in part.iter_mut().zip(&total) {
                *frame = frame.map(|x| x / total * spread);
            }
        }
        if parts.iter().flatten().flatten().any(|x| !x.is_finite()) {
            return Err("Splitting went wrong. Try again".into());
        }
        Ok(parts)
    }

    /// Four parts of two sides each, one after the other.
    fn piece(&mut self, mix: Vec<f32>) -> ort::Result<Vec<f32>> {
        let mut picture = Vec::with_capacity(4 * BINS * FRAMES);
        for side in mix.chunks(SEGMENT) {
            self.waves.forward(side, &mut picture);
        }
        let found = self.session.run(ort::inputs![
            "mix" => Tensor::from_array(([1, 2, SEGMENT], mix))?,
            "spec" => Tensor::from_array(([1, 4, BINS, FRAMES], picture))?,
        ])?;
        let mut sound = found["time"].try_extract_tensor::<f32>()?.1.to_vec();
        let pictures = found["spec_out"].try_extract_tensor::<f32>()?.1;
        for (side, picture) in sound
            .chunks_mut(SEGMENT)
            .zip(pictures.chunks(2 * BINS * FRAMES))
        {
            self.waves.backward(picture, side);
        }
        Ok(sound)
    }
}

/// Building leaves a second copy of everything behind; only the finished one is used.
fn trim(folder: &Path, spare: bool) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            trim(&path, spare || entry.file_name() == "Data");
        } else if spare {
            // Empty rather than gone: it still looks for them.
            let _ = std::fs::write(path, []);
        }
    }
}

/// Turns sound into a picture of its pitches over time, and back.
struct Waves {
    window: Vec<f32>,
    /// What the overlapping windows add up to.
    sum: Vec<f32>,
    there: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
}

impl Waves {
    fn new() -> Self {
        let turn = std::f32::consts::TAU / WINDOW as f32;
        let window: Vec<f32> = (0..WINDOW)
            .map(|i| 0.5 - 0.5 * (i as f32 * turn).cos())
            .collect();
        let mut sum = vec![0.0; PADDED + WINDOW];
        for frame in 0..FRAMES + 4 {
            for (sum, window) in sum[frame * HOP..].iter_mut().zip(&window) {
                *sum += window * window;
            }
        }
        let mut planner = RealFftPlanner::new();
        let (there, back) = (
            planner.plan_fft_forward(WINDOW),
            planner.plan_fft_inverse(WINDOW),
        );
        Self {
            window,
            sum,
            there,
            back,
        }
    }

    /// Adds the real half of the picture, then the imaginary one.
    fn forward(&self, sound: &[f32], picture: &mut Vec<f32>) {
        let padded = mirror(sound, PAD, PADDED - PAD - SEGMENT);
        let padded = mirror(&padded, WINDOW / 2, WINDOW / 2);
        let start = picture.len();
        picture.resize(start + 2 * BINS * FRAMES, 0.0);
        let (real, imaginary) = picture[start..].split_at_mut(BINS * FRAMES);
        let mut bins = self.there.make_output_vec();
        let scale = 1.0 / (WINDOW as f32).sqrt();
        for frame in 0..FRAMES {
            let mut part: Vec<f32> = padded[(frame + 2) * HOP..]
                .iter()
                .zip(&self.window)
                .map(|(x, w)| x * w)
                .collect();
            // The sizes always fit.
            let _ = self.there.process(&mut part, &mut bins);
            for (bin, value) in bins[..BINS].iter().enumerate() {
                real[bin * FRAMES + frame] = value.re * scale;
                imaginary[bin * FRAMES + frame] = value.im * scale;
            }
        }
    }

    /// Adds the sound of a picture to `sound`.
    fn backward(&self, picture: &[f32], sound: &mut [f32]) {
        let (real, imaginary) = picture.split_at(BINS * FRAMES);
        let mut whole = vec![0.0; PADDED + WINDOW];
        let mut part = self.back.make_output_vec();
        let scale = 1.0 / (WINDOW as f32).sqrt();
        for frame in 0..FRAMES {
            let mut bins: Vec<Complex32> = (0..BINS)
                .map(|bin| bin * FRAMES + frame)
                .map(|at| Complex32::new(real[at], imaginary[at]) * scale)
                .chain([Complex32::ZERO])
                .collect();
            bins[0].im = 0.0;
            let _ = self.back.process(&mut bins, &mut part);
            let place = whole[(frame + 2) * HOP..].iter_mut();
            place
                .zip(part.iter().zip(&self.window))
                .for_each(|(to, (x, w))| *to += x * w);
        }
        let from = WINDOW / 2 + PAD;
        for (i, to) in sound.iter_mut().enumerate() {
            *to += whole[from + i] / self.sum[from + i];
        }
    }
}

/// Sound with its ends mirrored outwards.
fn mirror(sound: &[f32], before: usize, after: usize) -> Vec<f32> {
    let last = sound.len() - 1;
    let start = (1..=before).rev().map(|i| sound[i]);
    let end = (1..=after).map(|i| sound[last - i]);
    start.chain(sound.iter().copied()).chain(end).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_turns_back_into_its_sound() {
        let sound: Vec<f32> = (0..SEGMENT)
            .map(|i| (i as f32 * 0.05).sin() * 0.5)
            .collect();
        let waves = Waves::new();
        let mut picture = Vec::new();
        waves.forward(&sound, &mut picture);
        assert_eq!(picture.len(), 2 * BINS * FRAMES);
        let mut back = vec![0.0; SEGMENT];
        waves.backward(&picture, &mut back);
        let middle = WINDOW..SEGMENT - WINDOW;
        let worst = middle
            .map(|i| (sound[i] - back[i]).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-3, "{worst}");
    }
}
