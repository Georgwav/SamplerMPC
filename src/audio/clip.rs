//! Turns a layer's settings into finished audio, ahead of time, so a hit is never late.

use std::f64::consts::PI;

use signalsmith_stretch::Stretch as Stretcher;

use super::effects;
use super::engine::{Clip, Frame, HIGHER};
use crate::project::model::{CUT_FADE, Effect, Layer, Stretch, WHOLE_FADE};

/// Where a sound's loudest point is put: low enough that a kick, a bass and a loop played
/// together still fit under full level.
const PEAK: f32 = 0.5;
/// The most a quiet sound is lifted: enough for a very quiet recording to sit with the rest.
const MOST_GAIN: f32 = 32.0;

/// The layer as it sounds at `rate`, effects and their tails included.
pub fn render(sound: &[Frame], source: u32, layer: &Layer, inserts: &[Effect], rate: u32) -> Clip {
    finished(render_once(sound, source, layer, inserts, rate), rate)
}

/// A rendered layer as the clip a pad plays: with its copies for playing higher, if it gets them.
pub fn finished(audio: Vec<Frame>, rate: u32) -> Clip {
    if audio.is_empty() {
        return Clip::new(audio);
    }
    with_higher(audio, rate)
}

/// Whether a rendered layer gets copies for playing higher: short, melodic-length sounds do.
pub fn gets_higher(audio: &[Frame], rate: u32) -> bool {
    !audio.is_empty() && audio.len() <= (rate * MOST_HIGHER) as usize
}

/// The layer as it sounds at `rate`, without the copies a pad needs to play it higher: for
/// hearing it once, as it is, which those copies would only make slow.
pub fn render_once(
    sound: &[Frame],
    source: u32,
    layer: &Layer,
    inserts: &[Effect],
    rate: u32,
) -> Vec<Frame> {
    let end = (layer.end as usize).min(sound.len());
    let start = (layer.start as usize).min(end);
    let mut audio = sound[start..end].to_vec();
    if audio.is_empty() {
        return audio;
    }
    if layer.reverse {
        audio.reverse();
    }
    let fade_in = fade_in(&audio, layer);
    let semitones = f64::from(layer.semitones) + f64::from(layer.cents) / 100.0;
    let turn = f64::from(source) / f64::from(rate);
    let audio = match layer.stretch {
        Stretch::Vinyl => resample(&audio, turn * layer.speed * (semitones / 12.0).exp2()),
        Stretch::Warp => warp(resample(&audio, turn), rate, layer.speed, semitones),
    };
    finish(audio, layer, fade_in, inserts, rate)
}

/// How long the layer fades in, in seconds. One never given a fade of its own gets a longer
/// one the louder it starts: a drum that begins at rest keeps all of its attack, and a
/// sound that begins in the middle of a wave, as a cut or a tightly trimmed bass note
/// does, does not tick.
fn fade_in(audio: &[Frame], layer: &Layer) -> f32 {
    if layer.fade_in.to_bits() != WHOLE_FADE.to_bits() {
        return layer.fade_in;
    }
    let loud = |frame: &Frame| frame[0].abs().max(frame[1].abs());
    let peak = audio.iter().map(loud).fold(0.0f32, f32::max);
    let first = audio.first().map_or(0.0, loud);
    if peak <= 0.0 {
        return WHOLE_FADE;
    }
    let share = ((first / peak - 0.1) / 0.9).clamp(0.0, 1.0);
    WHOLE_FADE + (CUT_FADE - WHOLE_FADE) * share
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
    if !gets_higher(&audio, rate) {
        return Clip::new(audio);
    }
    let top = 0.97 / HIGHER;
    let copies = (0..COPIES)
        .map(|copy| resample_below(&audio, HIGHER.powi(copy), top))
        .collect();
    Clip(audio, copies)
}

fn finish(
    mut audio: Vec<Frame>,
    layer: &Layer,
    fade_in: f32,
    inserts: &[Effect],
    rate: u32,
) -> Vec<Frame> {
    let mut gain = layer.gain;
    if layer.normalize {
        let peak = audio
            .iter()
            .flatten()
            .fold(0.0f32, |peak, x| peak.max(x.abs()));
        gain *= (PEAK / peak.max(1e-6)).min(MOST_GAIN);
    }
    let length = audio.len();
    let frames = |seconds: f32| ((seconds * rate as f32) as usize).max(1).min(length);
    let (fade_in, fade_out) = (frames(fade_in), frames(layer.fade_out));
    for (index, frame) in audio.iter_mut().enumerate() {
        let rise = ((index + 1) as f32 / fade_in as f32).min(1.0);
        let fall = ((length - index) as f32 / fade_out as f32).min(1.0);
        let gain = gain * rise * fall;
        *frame = frame.map(|x| x * gain);
    }
    let mut audio = effects::apply(audio, inserts, rate);
    // Whatever went wrong on the way, a frame the engine can't play becomes silence.
    if !all_finite(&audio) {
        for x in audio.as_flattened_mut() {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
    }
    audio
}

fn all_finite(audio: &[Frame]) -> bool {
    audio.as_flattened().iter().all(|x| x.is_finite())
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
    let stretched = stretcher.exact(audio.as_flattened(), output.as_flattened_mut());
    // A short sound slowed down a lot can come back broken, and one broken frame would
    // silence everything that plays after it.
    if !stretched || !all_finite(&output) {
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
    let cutoff = (1.0 / step).min(1.0) * top;
    let reach = REACH / cutoff;
    let kernel = Kernel::new(cutoff, reach);
    let length = (audio.len() as f64 / step).round() as usize;
    (0..length)
        .map(|index| {
            let at = index as f64 * step;
            let from = (at - reach).ceil().max(0.0) as usize;
            let to = ((at + reach).floor() as usize + 1).min(audio.len());
            let mut sum = [0.0f64; 2];
            for (offset, frame) in audio[from.min(to)..to].iter().enumerate() {
                let weight = kernel.at((from + offset) as f64 - at);
                sum[0] += f64::from(frame[0]) * weight;
                sum[1] += f64::from(frame[1]) * weight;
            }
            sum.map(|x| x as f32)
        })
        .collect()
}

/// The windowed sinc, worked out once at fine steps: a sine per tap made long sounds
/// slow to tune.
struct Kernel {
    table: Vec<f64>,
    reach: f64,
}

impl Kernel {
    /// Table points per frame; read between them in a straight line.
    const FINE: f64 = 512.0;

    fn new(cutoff: f64, reach: f64) -> Self {
        let points = (reach * Self::FINE).ceil() as usize + 2;
        let table = (0..points)
            .map(|point| {
                let x = point as f64 / Self::FINE;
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
                sinc * window * cutoff
            })
            .collect();
        Self { table, reach }
    }

    fn at(&self, x: f64) -> f64 {
        let x = x.abs();
        if x > self.reach {
            return 0.0;
        }
        let place = x * Self::FINE;
        let index = place as usize;
        let between = place - index as f64;
        let (a, b) = (self.table[index], self.table[index + 1]);
        a + (b - a) * between
    }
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

    #[test]
    fn a_short_sound_slowed_right_down_stays_playable() {
        // 58 ms slowed to under a third once came back from the stretcher as NaN.
        let audio = tone(440.0, 48_000, 0.0577);
        let slowed = warp(audio, 48_000, 0.298, 7.0);
        assert!(!slowed.is_empty());
        assert!(slowed.as_flattened().iter().all(|x| x.is_finite()));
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
    fn the_kernel_table_matches_the_sinc_it_stands_for() {
        let (cutoff, reach) = (0.8, 20.0);
        let kernel = Kernel::new(cutoff, reach);
        for step in 0..4000 {
            let x = -21.0 + f64::from(step) * 0.0105;
            let exact = if x.abs() > reach {
                0.0
            } else {
                let angle = PI * x * cutoff;
                let sinc = if angle.abs() < 1e-9 {
                    1.0
                } else {
                    angle.sin() / angle
                };
                sinc * (PI * x / reach / 2.0).cos().powi(2) * cutoff
            };
            assert!((kernel.at(x) - exact).abs() < 1e-5, "{x}");
        }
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

    fn loudness(audio: &[Frame]) -> f32 {
        (audio.iter().map(|f| f[0] * f[0]).sum::<f32>() / audio.len().max(1) as f32).sqrt()
    }

    /// A drum that starts from rest: a click of noise dying away over a low thump.
    fn drum() -> Vec<Frame> {
        let mut seed = 7u32;
        (0..12_000)
            .map(|frame| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 8) as f32 / 8_388_608.0 - 1.0;
                let time = frame as f32 / 48_000.0;
                let thump = (time * 60.0 * 2.0 * PI as f32).sin() * (-time * 12.0).exp();
                let click = (-time * 400.0).exp() * (1.0 - (-time * 20_000.0).exp());
                [0.6 * thump + 0.4 * noise * click; 2]
            })
            .collect()
    }

    #[test]
    fn a_whole_drum_keeps_its_attack() {
        let audio = drum();
        let clip = render(&audio, 48_000, &layer(audio.len(), 48_000), &[], 48_000);
        let peak = audio.iter().fold(0.0f32, |peak, f| peak.max(f[0].abs()));
        let source: Vec<Frame> = audio.iter().map(|f| f.map(|x| x * PEAK / peak)).collect();
        // The first millisecond is within 2 dB of the file's own; it was 14 dB under.
        let kept = loudness(&clip.0[..48]) / loudness(&source[..48]);
        assert!(20.0 * kept.log10() > -2.0, "{}", 20.0 * kept.log10());
        // And it still does not start with a jump.
        assert!(clip.0[0][0].abs() < 0.1 * PEAK);
    }

    #[test]
    fn a_part_from_inside_a_sound_still_fades_in_over_its_cut() {
        let audio = tone(100.0, 48_000, 1.0);
        let mut part = layer(audio.len(), 48_000);
        // A quarter of the way up the wave: the cut would click without the longer fade.
        (part.start, part.normalize) = (24_120, false);
        let clip = render(&audio, 48_000, &part, &[], 48_000);
        let rise = |frame: usize| clip.0[frame][0] / audio[24_120 + frame][0];
        assert!((rise(95) - 0.5).abs() < 0.01 && (rise(200) - 1.0).abs() < 0.001);
        // Backwards it is the end that the sound starts from.
        (part.start, part.end, part.reverse) = (0, 24_120, true);
        let clip = render(&audio, 48_000, &part, &[], 48_000);
        assert!((clip.0[95][0] / audio[24_119 - 95][0] - 0.5).abs() < 0.01);
        // A fade set by hand is kept as it was set.
        part.fade_in = 0.001;
        let clip = render(&audio, 48_000, &part, &[], 48_000);
        assert!((clip.0[95][0] / audio[24_119 - 95][0] - 1.0).abs() < 0.001);
    }

    #[test]
    fn a_very_quiet_recording_is_lifted_all_the_way() {
        let quiet: Vec<Frame> = tone(440.0, 48_000, 0.5)
            .iter()
            .map(|f| f.map(|x| x * 0.05))
            .collect();
        let clip = render(&quiet, 48_000, &layer(quiet.len(), 48_000), &[], 48_000);
        let peak = clip.0.iter().fold(0.0f32, |peak, f| peak.max(f[0].abs()));
        assert!((peak - PEAK).abs() < 0.01, "{peak}");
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
