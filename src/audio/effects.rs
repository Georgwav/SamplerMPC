//! The effects a pad can carry, each with one main amount and a mix.

use std::f32::consts::PI;

use super::engine::Frame;
use crate::project::model::{Effect, EffectKind};

/// Longest tail an effect may add, in seconds.
const TAIL: f32 = 6.0;
const SILENCE: f32 = 0.000_3;

/// Runs the audio through every effect that is on, tails included.
pub fn apply(mut audio: Vec<Frame>, effects: &[Effect], rate: u32) -> Vec<Frame> {
    let rate = rate as f32;
    let dry = audio.len();
    for effect in effects
        .iter()
        .filter(|effect| effect.on && effect.mix > 0.0)
    {
        if matches!(effect.kind, EffectKind::Space | EffectKind::Echo) {
            audio.resize(audio.len() + (TAIL * rate) as usize, Frame::default());
        }
        let wet = run(&audio, effect, rate);
        // Equal power, so the loudness holds as it blends.
        let angle = effect.mix.clamp(0.0, 1.0) * PI / 2.0;
        let (wet_gain, dry_gain) = angle.sin_cos();
        for (frame, wet) in audio.iter_mut().zip(wet) {
            for (x, wet) in frame.iter_mut().zip(wet) {
                *x = *x * dry_gain + wet * wet_gain;
            }
        }
        let last = audio
            .iter()
            .rposition(|frame| frame.iter().any(|x| x.abs() > SILENCE));
        audio.truncate(last.map_or(0, |last| last + 1).max(dry));
    }
    audio
}

fn run(audio: &[Frame], effect: &Effect, rate: f32) -> Vec<Frame> {
    let amount = effect.amount.clamp(0.0, 1.0);
    match effect.kind {
        EffectKind::Space => space(audio, amount, rate),
        EffectKind::Echo => echo(audio, amount, effect.params[0], rate),
        EffectKind::Filter => {
            // Left of the middle takes the top off, right of it the bottom.
            let shape = if amount < 0.5 {
                Biquad::low_pass(150.0 * (20_000.0f32 / 150.0).powf(amount * 2.0), 0.9, rate)
            } else {
                Biquad::high_pass(20.0 * 400.0f32.powf(amount * 2.0 - 1.0), 0.9, rate)
            };
            filter(audio, &[shape])
        }
        EffectKind::Crunch => crunch(audio, amount),
        EffectKind::Punch => punch(audio, amount, rate),
        EffectKind::Eq => {
            let tilt = (amount - 0.5) * 12.0;
            let shapes = [
                Biquad::shelf(120.0, -tilt, false, rate),
                Biquad::shelf(6000.0, tilt, true, rate),
            ];
            filter(audio, &shapes)
        }
        EffectKind::Chorus => chorus(audio, amount, rate),
    }
}

/// A room built from eight delays that feed each other; bigger amounts ring longer.
fn space(audio: &[Frame], amount: f32, rate: f32) -> Vec<Frame> {
    const LINES: [f32; 8] = [
        0.0297, 0.0341, 0.0373, 0.0411, 0.0437, 0.0487, 0.0531, 0.0593,
    ];
    const SPREAD: [f32; 4] = [0.0047, 0.0036, 0.0127, 0.0093];
    let decay = 0.4 + 4.6 * amount;
    let size = 0.7 + 0.6 * amount;
    let mut spread: [Vec<Line>; 2] = [0.0, 0.0007].map(|side| {
        SPREAD
            .iter()
            .map(|time| Line::new((time + side) * rate))
            .collect()
    });
    let mut lines = LINES.map(|time| Line::new(time * size * rate));
    let keep = LINES.map(|time| 0.001f32.powf(time * size / decay));
    let mut damp = [0.0f32; 8];
    // Higher notes die first, as they do in a real room.
    let soft = 1.0 - (-2.0 * PI * (5200.0 - 1800.0 * amount) / rate).exp();
    audio
        .iter()
        .map(|frame| {
            let input = [0, 1].map(|side: usize| {
                spread[side].iter_mut().fold(frame[side], |x, line| {
                    let old = line.read();
                    let stored = x + old * 0.6;
                    line.write(stored);
                    old - stored * 0.6
                })
            });
            let mut out = [0.0f32; 8];
            for (index, line) in lines.iter().enumerate() {
                damp[index] += (line.read() * keep[index] - damp[index]) * soft;
                out[index] = damp[index];
            }
            let share = out.iter().sum::<f32>() / 4.0;
            for (index, line) in lines.iter_mut().enumerate() {
                line.write(input[index % 2] * 0.5 + out[index] - share);
            }
            [0, 1].map(|side: usize| {
                (out[side] - out[side + 2] + out[side + 4] - out[side + 6]) * 0.8
            })
        })
        .collect()
}

fn echo(audio: &[Frame], amount: f32, time: f32, rate: f32) -> Vec<Frame> {
    let time = if time > 0.0 { time } else { 0.25 };
    let mut lines = [Line::new(time * rate), Line::new(time * rate)];
    let soft = 1.0 - (-2.0 * PI * 4500.0 / rate).exp();
    let mut damp = [0.0f32; 2];
    audio
        .iter()
        .map(|frame| {
            let out = [lines[0].read(), lines[1].read()];
            for side in 0..2 {
                damp[side] += (out[side] - damp[side]) * soft;
            }
            for (side, line) in lines.iter_mut().enumerate() {
                // Every repeat comes back from the other side.
                line.write(frame[side] + damp[1 - side] * amount * 0.85);
            }
            out
        })
        .collect()
}

/// The most Punch may add to a sound's loudest point: enough to hit harder, not to jump out.
const PUNCH_RISE: f32 = 1.41;
/// The most Crunch turns a sound up to keep it as loud as it was.
const CRUNCH_LIFT: f32 = 1.41;

/// How loud the audio is over its whole length, and its loudest point.
fn level_and_peak(audio: &[Frame]) -> (f32, f32) {
    let (mut squares, mut peak) = (0.0f64, 0.0f32);
    for x in audio.as_flattened() {
        squares += f64::from(*x) * f64::from(*x);
        peak = peak.max(x.abs());
    }
    let count = audio.as_flattened().len().max(1);
    ((squares / count as f64).sqrt() as f32, peak)
}

/// Drives the sound into a soft clip, then puts it back as loud as it came in: turning
/// Crunch up makes a sound dirtier, not louder.
fn crunch(audio: &[Frame], amount: f32) -> Vec<Frame> {
    let drive = 1.0 + 30.0 * amount * amount;
    let mut wet: Vec<Frame> = audio
        .iter()
        .map(|frame| frame.map(|x| (x * drive).tanh()))
        .collect();
    let (dry, _) = level_and_peak(audio);
    let (driven, _) = level_and_peak(&wet);
    let trim = if dry > 1e-6 && driven > 1e-6 {
        (dry / driven).min(CRUNCH_LIFT)
    } else {
        1.0
    };
    for x in wet.as_flattened_mut() {
        *x *= trim;
    }
    wet
}

/// A fast compressor with the level put back, the loudest point held near where it was.
fn punch(audio: &[Frame], amount: f32, rate: f32) -> Vec<Frame> {
    let threshold = -8.0 - 22.0 * amount;
    let ratio = 2.0 + 10.0 * amount;
    let makeup = -threshold * (1.0 - 1.0 / ratio) * 0.5;
    let (attack, release) = ((-1.0 / (0.006 * rate)).exp(), (-1.0 / (0.12 * rate)).exp());
    let mut held = 0.0f32;
    let mut wet = audio
        .iter()
        .map(|frame| {
            let level = 20.0 * frame[0].abs().max(frame[1].abs()).max(1e-5).log10();
            let cut = (level - threshold).max(0.0) * (1.0 - 1.0 / ratio);
            let pace = if cut > held { attack } else { release };
            held = cut + (held - cut) * pace;
            let gain = 10f32.powf((makeup - held) / 20.0);
            frame.map(|x| x * gain)
        })
        .collect::<Vec<Frame>>();
    let (_, dry) = level_and_peak(audio);
    let (_, peak) = level_and_peak(&wet);
    if peak > dry * PUNCH_RISE && peak > 0.0 {
        let trim = dry * PUNCH_RISE / peak;
        for x in wet.as_flattened_mut() {
            *x *= trim;
        }
    }
    wet
}

fn chorus(audio: &[Frame], amount: f32, rate: f32) -> Vec<Frame> {
    let depth = (0.0005 + 0.006 * amount) * rate;
    let centre = 0.014 * rate;
    let at = |position: f32, side: usize| {
        let index = position.floor();
        let share = position - index;
        let read = |index: f32| {
            if index < 0.0 {
                0.0
            } else {
                audio.get(index as usize).map_or(0.0, |frame| frame[side])
            }
        };
        read(index) * (1.0 - share) + read(index + 1.0) * share
    };
    (0..audio.len())
        .map(|index| {
            let turn = (index as f32 / rate * 0.8).fract() * 2.0 * PI;
            [0, 1].map(|side: usize| {
                let sway = (turn + side as f32 * PI / 2.0).sin();
                at(index as f32 - centre - depth * sway, side)
            })
        })
        .collect()
}

struct Line {
    memory: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(frames: f32) -> Self {
        Self {
            memory: vec![0.0; (frames as usize).max(1)],
            at: 0,
        }
    }

    fn read(&self) -> f32 {
        self.memory[self.at]
    }

    fn write(&mut self, x: f32) {
        self.memory[self.at] = x;
        self.at = (self.at + 1) % self.memory.len();
    }
}

/// One filter shape (Audio EQ Cookbook).
#[derive(Clone, Copy)]
pub struct Biquad([f32; 5]);

impl Biquad {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self([
            b[0] / a[0],
            b[1] / a[0],
            b[2] / a[0],
            a[1] / a[0],
            a[2] / a[0],
        ])
    }

    pub fn low_pass(hertz: f32, q: f32, rate: f32) -> Self {
        let (sin, cos) = (2.0 * PI * hertz.min(rate * 0.45) / rate).sin_cos();
        let alpha = sin / (2.0 * q);
        let side = (1.0 - cos) / 2.0;
        Self::new(
            [side, 1.0 - cos, side],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    pub fn high_pass(hertz: f32, q: f32, rate: f32) -> Self {
        let (sin, cos) = (2.0 * PI * hertz.min(rate * 0.45) / rate).sin_cos();
        let alpha = sin / (2.0 * q);
        let side = (1.0 + cos) / 2.0;
        Self::new(
            [side, -1.0 - cos, side],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    fn shelf(hertz: f32, decibels: f32, high: bool, rate: f32) -> Self {
        let (sin, cos) = (2.0 * PI * hertz / rate).sin_cos();
        let a = 10f32.powf(decibels / 40.0);
        let root = 2.0 * a.sqrt() * sin / std::f32::consts::SQRT_2;
        // The high shelf is the low one with the spectrum turned round.
        let cos = if high { -cos } else { cos };
        let turn = if high { -1.0 } else { 1.0 };
        Self::new(
            [
                a * ((a + 1.0) - (a - 1.0) * cos + root),
                turn * 2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                a * ((a + 1.0) - (a - 1.0) * cos - root),
            ],
            [
                (a + 1.0) + (a - 1.0) * cos + root,
                turn * -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                (a + 1.0) + (a - 1.0) * cos - root,
            ],
        )
    }
}

pub fn filter(audio: &[Frame], shapes: &[Biquad]) -> Vec<Frame> {
    let mut output = audio.to_vec();
    for Biquad([b0, b1, b2, a1, a2]) in shapes {
        let mut memory = [[0.0f32; 2]; 2];
        for frame in &mut output {
            for (x, [z1, z2]) in frame.iter_mut().zip(&mut memory) {
                let input = *x;
                let out = b0 * input + *z1;
                *z1 = b1 * input - a1 * out + *z2;
                *z2 = b2 * input - a2 * out;
                *x = out;
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(kind: EffectKind, amount: f32) -> Effect {
        Effect {
            kind,
            on: true,
            amount,
            mix: 1.0,
            params: [0.0; 3],
        }
    }

    fn tone(hertz: f32) -> Vec<Frame> {
        (0..24_000)
            .map(|i| [(i as f32 * hertz * 2.0 * PI / 48_000.0).sin() * 0.5; 2])
            .collect()
    }

    fn loudness(audio: &[Frame]) -> f32 {
        (audio.iter().map(|f| f[0] * f[0]).sum::<f32>() / audio.len() as f32).sqrt()
    }

    #[test]
    fn every_effect_stays_in_bounds_at_both_ends() {
        use EffectKind::*;
        for kind in [Space, Echo, Filter, Crunch, Punch, Eq, Chorus] {
            for amount in [0.0, 0.5, 1.0] {
                let out = apply(tone(220.0), &[effect(kind, amount)], 48_000);
                let peak = out
                    .iter()
                    .flatten()
                    .fold(0.0f32, |peak, x| peak.max(x.abs()));
                assert!(peak.is_finite() && peak < 2.5, "{kind:?} {amount}: {peak}");
                assert!(out.len() >= 24_000);
            }
        }
    }

    /// A low thump that dies away, or a short burst of hiss: a kick and a hat, near enough.
    fn drum(hat: bool) -> Vec<Frame> {
        let mut seed = 3u32;
        (0..if hat { 4_800 } else { 19_200 })
            .map(|i| {
                let time = i as f32 / 48_000.0;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = (seed >> 8) as f32 / 8_388_608.0 - 1.0;
                if hat {
                    [hiss * (-time * 60.0).exp() * 0.2; 2]
                } else {
                    [(time * 55.0 * 2.0 * PI).sin() * (-time * 9.0).exp() * 0.45; 2]
                }
            })
            .collect()
    }

    fn decibels(share: f32) -> f32 {
        20.0 * share.log10()
    }

    #[test]
    fn crunch_changes_the_sound_not_how_loud_it_is() {
        for hat in [false, true] {
            let dry = drum(hat);
            for amount in [0.1, 0.5, 1.0] {
                let wet = apply(dry.clone(), &[effect(EffectKind::Crunch, amount)], 48_000);
                let moved = decibels(loudness(&wet) / loudness(&dry));
                assert!(moved.abs() < 1.5, "hat {hat} at {amount}: {moved} dB");
                assert!(wet != dry);
            }
        }
    }

    #[test]
    fn punch_hits_harder_without_jumping_out() {
        for hat in [false, true] {
            let dry = drum(hat);
            for amount in [0.5, 1.0] {
                let wet = apply(dry.clone(), &[effect(EffectKind::Punch, amount)], 48_000);
                let (was, now) = (level_and_peak(&dry), level_and_peak(&wet));
                let rise = decibels(now.1 / was.1);
                assert!(rise < 3.1, "hat {hat} at {amount}: peak {rise} dB");
                // And about as loud as it was: the hit stands out, the level stays.
                let moved = decibels(now.0 / was.0);
                assert!(moved.abs() < 3.0, "hat {hat} at {amount}: {moved} dB");
            }
        }
    }

    #[test]
    fn the_filter_takes_the_top_or_the_bottom() {
        let run = |hertz, amount| {
            loudness(&apply(
                tone(hertz),
                &[effect(EffectKind::Filter, amount)],
                48_000,
            ))
        };
        assert!(run(5000.0, 0.1) < 0.02 && run(60.0, 0.1) > 0.3);
        assert!(run(5000.0, 0.8) > 0.3 && run(60.0, 0.8) < 0.02);
    }

    #[test]
    fn a_bigger_space_rings_longer() {
        let tail = |amount| {
            let mut hit = vec![Frame::default(); 100];
            hit[0] = [1.0; 2];
            apply(hit, &[effect(EffectKind::Space, amount)], 48_000).len()
        };
        assert!(tail(0.1) > 10_000 && tail(0.8) > tail(0.1) * 2);
    }

    #[test]
    fn the_echo_repeats_after_its_time() {
        let mut hit = vec![Frame::default(); 100];
        hit[0] = [1.0; 2];
        let mut echo = effect(EffectKind::Echo, 0.3);
        echo.params[0] = 0.375;
        let out = apply(hit, &[echo], 48_000);
        let first = out
            .iter()
            .skip(10)
            .position(|frame| frame[0].abs() > 0.05)
            .map(|at| at + 10);
        assert_eq!(first, Some(18_000));
    }

    #[test]
    fn eq_tilts_both_ways() {
        let run = |hertz, amount| {
            loudness(&apply(
                tone(hertz),
                &[effect(EffectKind::Eq, amount)],
                48_000,
            ))
        };
        assert!(run(50.0, 0.0) > 0.5 && run(12_000.0, 0.0) < 0.25);
        assert!(run(50.0, 1.0) < 0.25 && run(12_000.0, 1.0) > 0.5);
    }
}
