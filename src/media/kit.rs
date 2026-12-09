//! The starter kit: sixteen sounds made here from sines and noise, so the first
//! click on a fresh device already plays.

use std::f32::consts::TAU;

use crate::audio::effects::{Biquad, filter};
use crate::audio::engine::Frame;

pub const RATE: u32 = 48_000;
const R: f32 = RATE as f32;

pub struct KitSound {
    pub name: &'static str,
    pub audio: Vec<Frame>,
    /// Pads of one group cut each other off.
    pub choke: Option<u8>,
    pub color: u8,
}

/// Bottom row first, as the pads are numbered.
pub fn starter() -> Vec<KitSound> {
    let sound = |name, color, audio| KitSound {
        name,
        audio,
        choke: None,
        color,
    };
    let hat = |name, audio| KitSound {
        name,
        audio,
        choke: Some(1),
        color: 2,
    };
    vec![
        sound("Kick", 0, kick(48.0, 190.0, 0.42, 1.6)),
        sound("Snare", 1, snare(0.2, 190.0)),
        hat("Hat", metal(0.045, 8200.0)),
        hat("Open hat", metal(0.38, 7400.0)),
        sound("Deep kick", 0, kick(41.0, 120.0, 0.7, 1.1)),
        sound("Clap", 1, clap()),
        sound("Rim", 1, rim()),
        sound("Shaker", 2, shaker()),
        sound("808", 0, bass(43.65)),
        sound("Low tom", 3, kick(82.0, 150.0, 0.4, 1.0)),
        sound("High tom", 3, kick(135.0, 230.0, 0.3, 1.0)),
        sound("Crash", 2, metal(1.7, 5200.0)),
        sound("Keys", 3, chord(&[174.61, 207.65, 261.63, 311.13], 1.6)),
        sound("Pluck", 3, chord(&[349.23], 0.7)),
        sound("Vinyl", 2, vinyl()),
        sound("Perc", 3, perc()),
    ]
}

/// The metronome's tick, higher on the first beat of a bar.
pub fn click(accent: bool) -> Vec<Frame> {
    let hertz = if accent { 1760.0 } else { 1175.0 };
    make(0.04, |t| (t * hertz * TAU).sin() * fall(t, 0.03))
}

fn make(seconds: f32, wave: impl FnMut(f32) -> f32) -> Vec<Frame> {
    let mut wave = wave;
    (0..(seconds * R) as usize)
        .map(|i| [wave(i as f32 / R); 2])
        .collect()
}

/// The same noise every time, between -1 and 1.
fn noise(seed: u32) -> impl FnMut() -> f32 {
    let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
    move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn fall(t: f32, time: f32) -> f32 {
    (-t * 5.0 / time).exp()
}

/// A sine that drops fast from `top` to `hertz`.
fn kick(hertz: f32, top: f32, length: f32, drive: f32) -> Vec<Frame> {
    let mut turn = 0.0;
    let mut dirt = noise(3);
    make(length * 1.4, move |t| {
        turn += (hertz + (top - hertz) * fall(t, 0.09) + top * 1.5 * fall(t, 0.012)) / R;
        let click = dirt() * fall(t, 0.006) * 0.25;
        ((turn * TAU).sin() * fall(t, length) * drive * 1.3 + click).tanh()
    })
}

fn snare(length: f32, hertz: f32) -> Vec<Frame> {
    let mut hiss = noise(7);
    let mut wires: Vec<Frame> = make(length * 1.6, |t| hiss() * fall(t, length));
    wires = filter(
        &wires,
        &[
            Biquad::high_pass(1500.0, 0.7, R),
            Biquad::low_pass(9500.0, 0.7, R),
        ],
    );
    let mut turn = 0.0;
    for (index, frame) in wires.iter_mut().enumerate() {
        let t = index as f32 / R;
        turn += hertz * (1.0 + 0.6 * fall(t, 0.03)) / R;
        let body = ((turn * TAU).sin() + 0.5 * (turn * 1.78 * TAU).sin()) * fall(t, 0.11);
        *frame = frame.map(|x| (x * 1.1 + body * 0.6).tanh());
    }
    wires
}

/// Six clashing squares and a little hiss: hats and cymbals.
fn metal(length: f32, cut: f32) -> Vec<Frame> {
    const CLASH: [f32; 6] = [2053.0, 3041.0, 3693.0, 5224.0, 5401.0, 8003.0];
    let mut hiss = noise(11);
    let raw = make(length * 1.5, |t| {
        let ring: f32 = CLASH
            .iter()
            .map(|hertz| (t * hertz * TAU).sin().signum())
            .sum();
        (ring * 0.13 + hiss() * 0.5) * fall(t, length)
    });
    filter(
        &raw,
        &[
            Biquad::high_pass(cut, 0.8, R),
            Biquad::high_pass(cut * 0.7, 0.8, R),
        ],
    )
}

fn clap() -> Vec<Frame> {
    let mut hiss = noise(19);
    let raw = make(0.4, |t| {
        let hands: f32 = [0.0, 0.011, 0.023]
            .iter()
            .filter(|at| t >= **at)
            .map(|at| fall(t - at, 0.012))
            .sum();
        let room = if t >= 0.034 {
            fall(t - 0.034, 0.17)
        } else {
            0.0
        };
        hiss() * (hands + room * 0.8)
    });
    filter(
        &raw,
        &[
            Biquad::high_pass(850.0, 0.9, R),
            Biquad::low_pass(5200.0, 0.8, R),
        ],
    )
}

fn rim() -> Vec<Frame> {
    make(0.09, |t| {
        let tone = (t * 1720.0 * TAU).sin() + 0.7 * (t * 540.0 * TAU).sin();
        (tone * fall(t, 0.035) * 1.4).tanh()
    })
}

fn shaker() -> Vec<Frame> {
    let mut grains = noise(23);
    let raw = make(0.14, |t| {
        grains() * (t / 0.035).min(1.0) * fall((t - 0.035).max(0.0), 0.07)
    });
    filter(&raw, &[Biquad::high_pass(5200.0, 0.9, R)])
}

fn bass(hertz: f32) -> Vec<Frame> {
    let mut turn = 0.0;
    make(1.9, move |t| {
        turn += hertz * (1.0 + 2.4 * fall(t, 0.07)) / R;
        ((turn * TAU).sin() * fall(t, 1.9) * 2.1).tanh() * ((1.9 - t) / 0.05).min(1.0)
    })
}

/// Soft electric keys: each note a sine bent by another, which fades faster.
fn chord(notes: &[f32], length: f32) -> Vec<Frame> {
    let raw = make(length * 1.3, |t| {
        let sum: f32 = notes
            .iter()
            .map(|hertz| {
                let bend = (t * hertz * 2.0 * TAU).sin() * 1.3 * fall(t, length * 0.4);
                let bell = (t * hertz * 7.0 * TAU).sin() * 0.25 * fall(t, 0.09);
                (t * hertz * TAU + bend + bell).sin()
            })
            .sum();
        sum / (notes.len() as f32).sqrt() * fall(t, length) * (t / 0.003).min(1.0)
    });
    // A slow drift between the sides.
    raw.iter()
        .enumerate()
        .map(|(index, frame)| {
            let sway = (index as f32 / R * 4.2 * TAU).sin() * 0.18;
            [frame[0] * (1.0 + sway), frame[1] * (1.0 - sway)]
        })
        .collect()
}

fn vinyl() -> Vec<Frame> {
    let (mut hiss, mut dust) = (noise(31), noise(37));
    let mut pop = 0.0;
    let raw = make(2.0, |_| {
        if dust() > 0.9994 {
            pop = 1.0;
        }
        pop *= 0.93;
        hiss() * 0.035 + pop * dust()
    });
    filter(
        &raw,
        &[
            Biquad::high_pass(400.0, 0.7, R),
            Biquad::low_pass(7000.0, 0.7, R),
        ],
    )
}

fn perc() -> Vec<Frame> {
    let mut turn = 0.0;
    make(0.3, move |t| {
        turn += 620.0 * (1.0 + 0.35 * fall(t, 0.04)) / R;
        ((turn * TAU).sin() + 0.4 * (turn * 2.41 * TAU).sin()) * fall(t, 0.16)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_clean_sounds() {
        let kit = starter();
        assert_eq!(kit.len(), 16);
        for sound in kit {
            let peak = sound
                .audio
                .iter()
                .flatten()
                .fold(0.0f32, |peak, x| peak.max(x.abs()));
            assert!(peak > 0.1 && peak < 4.0, "{}: {peak}", sound.name);
            let end = sound.audio[sound.audio.len() - 1][0].abs();
            assert!(end < 0.06, "{} ends at {end}", sound.name);
        }
    }
}
