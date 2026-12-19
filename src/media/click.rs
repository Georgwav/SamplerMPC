//! The metronome's tick, made here from a sine. The device ships no sounds of its own:
//! a new beat starts with empty pads, and every sound on them is one you brought.

use std::f32::consts::TAU;

use crate::audio::engine::Frame;

pub const RATE: u32 = 48_000;
const R: f32 = RATE as f32;

/// The metronome's tick, higher on the first beat of a bar.
pub fn click(accent: bool) -> Vec<Frame> {
    let hertz = if accent { 1760.0 } else { 1175.0 };
    let fall = |t: f32| (-t * 5.0 / 0.03).exp();
    (0..(0.04 * R) as usize)
        .map(|i| {
            let t = i as f32 / R;
            [(t * hertz * TAU).sin() * fall(t); 2]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tick_is_short_and_ends_quietly() {
        for accent in [false, true] {
            let tick = click(accent);
            assert_eq!(tick.len(), 1920);
            let peak = tick.iter().fold(0.0f32, |peak, x| peak.max(x[0].abs()));
            assert!(peak > 0.5 && peak <= 1.0, "{peak}");
            assert!(tick[tick.len() - 1][0].abs() < 0.01);
        }
    }
}
