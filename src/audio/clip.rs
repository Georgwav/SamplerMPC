//! Turns a layer's settings into finished audio, ahead of time, so a hit is never late.

use std::f64::consts::PI;

use signalsmith_stretch::Stretch as Stretcher;

use super::effects;
use super::engine::{Clip, Frame, HIGHER};
use crate::project::model::{Effect, Layer, Stretch};

/// How far a quiet sound is lifted, and to where.
const PEAK: f32 = 0.7;
const MOST_GAIN: f32 = 8.0;

/// The layer as it sounds at `rate`, effects and their tails included.
pub fn render(sound: &[Frame], source: u32, layer: &Layer, inserts: &[Effect], rate: u32) -> Clip {
    let end = (layer.end as usize).min(sound.len());
    let start = (layer.start as usize).min(end);
    let mut audio = sound[start..end].to_vec();
    if audio.is_empty() {
        return Clip::new(audio);
    }
    if layer.reverse {
        audio.reverse();
    }
    let semitones = f64::from(layer.semitones) + f64::from(layer.cents) / 100.0;
    let turn = f64::from(source) / f64::from(rate);
    let audio = match layer.stretch {
        Stretch::Vinyl => resample(&audio, turn * layer.speed * (semitones / 12.0).exp2()),
        Stretch::Warp => warp(resample(&audio, turn), rate, layer.speed, semitones),
    };
    with_higher(finish(audio, layer, inserts, rate), rate)
}

/// Longest sound, in seconds, that gets softer copies for playing higher: melodic
/// sounds are short, and the copies take three times the memory again.
const MOST_HIGHER: u32 = 6;
/// Copies made, half an octave apart: enough for three octaves up.
const COPIES: i32 = 6;

/// The audio as a clip, with copies to play higher from that never fold back down:
/// each is slower by half an octave more and keeps only what half an octave up
/// would still leave below the highest note there is.
pub fn with_higher(audio: Vec<Frame>, rate: u32) -> Clip {
    if audio.len() > (rate * MOST_HIGHER) as usize {
        return Clip::new(audio);
    }
    let top = 0.97 / HIGHER;
    let copies = (0..COPIES)
        .map(|copy| resample_below(&audio, HIGHER.powi(copy), top))
        .collect();
    Clip(audio, copies)
}

fn finish(mut audio: Vec<Frame>, layer: &Layer, inserts: &[Effect], rate: u32) -> Vec<Frame> {
    let mut gain = layer.gain;
    if layer.normalize {
        let peak = audio
            .iter()
            .flatten()
            .fold(0.0f32, |peak, x| peak.max(x.abs()));
        gain *= (PEAK / peak.max(1e-6)).min(MOST_GAIN);
    }
    let length = audio.len();
    let frames = |seconds: f32| ((seconds * rate as f32) as usize).clamp(1, length);
    let (fade_in, fade_out) = (frames(layer.fade_in), frames(layer.fade_out));
    for (index, frame) in audio.iter_mut().enumerate() {
        let rise = ((index + 1) as f32 / fade_in as f32).min(1.0);
        let fall = ((length - index) as f32 / fade_out as f32).min(1.0);
        let gain = gain * rise * fall;
        *frame = frame.map(|x| x * gain);
    }
    effects::apply(audio, inserts, rate)
}

/// Changes speed and pitch on their own.
fn warp(audio: Vec<Frame>, rate: u32, speed: f64, semitones: f64) -> Vec<Frame> {
    if (speed - 1.0).abs() < 1e-4 && semitones.abs() < 1e-3 {
        return audio;
    }
    let length = ((audio.len() as f64 / speed).round() as usize).max(1);
    let mut stretcher = Stretcher::preset_default(2, rate);
    stretcher.set_transpose_factor_semitones(semitones as f32, Some(8000.0 / rate as f32));
    let mut output = vec![Frame::default(); length];
    if !stretcher.exact(audio.as_flattened(), output.as_flattened_mut()) {
        // Too short to stretch: like a record instead.
        return resample(&audio, audio.len() as f64 / length as f64);
    }
    output
}

/// Reads the audio `step` frames at a time through a windowed sinc.
pub fn resample(audio: &[Frame], step: f64) -> Vec<Frame> {
    if (step - 1.0).abs() < 1e-9 {
        return audio.to_vec();
    }
    // Playing faster would fold the top back down, so it is taken off first.
    resample_below(audio, step, 0.97)
}

/// Like `resample`, keeping only what lies below `top` of the new rate's highest note,
/// where 1 is everything up to it.
pub fn resample_below(audio: &[Frame], step: f64, top: f64) -> Vec<Frame> {
    const REACH: f64 = 16.0;
    // Points of the kernel worked out per frame of the original; between them it is
    // drawn straight, far closer than anyone could hear.
    const FINE: f64 = 1024.0;
    let cutoff = (1.0 / step).min(1.0) * top;
    let reach = REACH / cutoff;
    let kernel: Vec<f32> = (0..=(reach * FINE).ceil() as usize + 1)
        .map(|index| {
            let x = index as f64 / FINE;
            if x > reach {
                return 0.0;
            }
            let angle = PI * x * cutoff;
            let sinc = if angle < 1e-9 {
                1.0
            } else {
                angle.sin() / angle
            };
            let window = (PI * x / reach / 2.0).cos().powi(2);
            (sinc * window * cutoff) as f32
        })
        .collect();
    let weight = |x: f64| {
        let at = x.abs() * FINE;
        let index = at as usize;
        let between = (at - index as f64) as f32;
        let (near, far) = (kernel[index], kernel[index + 1]);
        near + (far - near) * between
    };
    let length = (audio.len() as f64 / step).round() as usize;
    (0..length)
        .map(|index| {
            let at = index as f64 * step;
            let from = (at - reach).ceil().max(0.0) as usize;
            let to = ((at + reach).floor() as usize + 1).min(audio.len());
            let mut sum = [0.0f32; 2];
            for (offset, frame) in audio[from.min(to)..to].iter().enumerate() {
                let weight = weight((from + offset) as f64 - at);
                sum[0] += frame[0] * weight;
                sum[1] += frame[1] * weight;
            }
            sum
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::{Origin, Sound, SoundId};

    fn tone(hertz: f64, rate: u32, seconds: f64) -> Vec<Frame> {
        (0..(seconds * f64::from(rate)) as usize)
            .map(|frame| {
                let x = (frame as f64 * hertz * 2.0 * PI / f64::from(rate)).sin() as f32;
                [x * 0.5; 2]
            })
            .collect()
    }

    fn layer(frames: usize, rate: u32) -> Layer {
        Layer::whole(
            SoundId(1),
            &Sound {
                name: String::new(),
                file: String::new(),
                frames: frames as u64,
                rate,
                bpm: None,
                key: None,
                origin: Origin::File,
            },
        )
    }

    /// Counts upward crossings in the middle half.
    fn pitch(audio: &[Frame], rate: u32) -> f64 {
        let middle = &audio[audio.len() / 4..audio.len() * 3 / 4];
        let turns = middle
            .windows(2)
            .filter(|pair| pair[0][0] < 0.0 && pair[1][0] >= 0.0)
            .count();
        turns as f64 * f64::from(rate) / middle.len() as f64
    }

    #[test]
    fn another_rate_keeps_length_and_pitch() {
        let clip = render(
            &tone(440.0, 44_100, 1.0),
            44_100,
            &layer(44_100, 44_100),
            &[],
            48_000,
        );
        assert_eq!(clip.0.len(), 48_000);
        assert!((pitch(&clip.0, 48_000) - 440.0).abs() < 5.0);
    }

    #[test]
    fn warp_moves_speed_and_pitch_apart() {
        let audio = tone(440.0, 48_000, 2.0);
        let mut layer = layer(audio.len(), 48_000);
        layer.speed = 2.0;
        let fast = render(&audio, 48_000, &layer, &[], 48_000);
        assert_eq!(fast.0.len(), 48_000);
        assert!((pitch(&fast.0, 48_000) - 440.0).abs() < 8.0);
        layer.speed = 1.0;
        layer.semitones = 12;
        let high = render(&audio, 48_000, &layer, &[], 48_000);
        assert_eq!(high.0.len(), 96_000);
        assert!((pitch(&high.0, 48_000) - 880.0).abs() < 12.0);
    }

    #[test]
    fn vinyl_moves_them_together() {
        let audio = tone(440.0, 48_000, 1.0);
        let mut layer = layer(audio.len(), 48_000);
        layer.stretch = Stretch::Vinyl;
        layer.speed = 2.0;
        let clip = render(&audio, 48_000, &layer, &[], 48_000);
        assert_eq!(clip.0.len(), 24_000);
        assert!((pitch(&clip.0, 48_000) - 880.0).abs() < 10.0);
    }

    #[test]
    fn quiet_sounds_are_lifted_but_silence_stays_silent() {
        let quiet: Vec<Frame> = tone(440.0, 48_000, 0.5)
            .iter()
            .map(|f| f.map(|x| x * 0.4))
            .collect();
        let clip = render(&quiet, 48_000, &layer(quiet.len(), 48_000), &[], 48_000);
        let peak = clip
            .0
            .iter()
            .flatten()
            .fold(0.0f32, |peak, x| peak.max(x.abs()));
        assert!((peak - PEAK).abs() < 0.01);
        let silent = render(&[[0.0; 2]; 100], 48_000, &layer(100, 48_000), &[], 48_000);
        assert!(silent.0.iter().flatten().all(|x| *x == 0.0));
    }

    #[test]
    #[ignore = "a timing, run by hand"]
    fn resampling_a_minute_is_quick() {
        let audio = tone(440.0, 44_100, 60.0);
        let start = std::time::Instant::now();
        let out = resample(&audio, 44_100.0 / 48_000.0);
        println!("{} frames in {:?}", out.len(), start.elapsed());
    }
}
