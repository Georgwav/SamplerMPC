//! Damped springs for everything on the device that moves.
//!
//! A spring continues from where it is and how fast it is going, so a new
//! target never makes anything jump: a pad tapped twice dips again from
//! wherever it was.

use serde::Deserialize;

/// Fixed inner step, so stiff springs stay stable at any frame rate.
pub const STEP: f64 = 0.001;
/// Longest frame gap simulated, so a stall does not fast-forward.
pub const MAX_FRAME: f64 = 0.1;

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Feel {
    pub stiffness: f64,
    pub damping: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
}

impl Spring {
    pub fn at(value: f64) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
        }
    }

    /// Moves on by `dt` seconds; false once it rests exactly on its target.
    pub fn step(&mut self, feel: Feel, dt: f64, rest: f64) -> bool {
        let mut left = dt.clamp(0.0, MAX_FRAME);
        while left > 0.0 {
            let step = left.min(STEP);
            let force = feel.stiffness * (self.target - self.value) - feel.damping * self.velocity;
            self.velocity += force * step;
            self.value += self.velocity * step;
            left -= step;
        }
        if (self.target - self.value).abs() > rest || self.velocity.abs() > rest * 10.0 {
            return true;
        }
        self.value = self.target;
        self.velocity = 0.0;
        false
    }
}

/// A key, pad or knob that goes down while held. Even the shortest tap reaches the bottom.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub spring: Spring,
    feel: Feel,
    depth: f64,
    kick: f64,
    minimum: f64,
    down_at: f64,
    release_at: Option<f64>,
    held: bool,
}

impl Press {
    pub fn new(feel: Feel, depth: f64, kick: f64, minimum: f64) -> Self {
        Self {
            spring: Spring::default(),
            feel,
            depth,
            kick,
            minimum,
            down_at: f64::NEG_INFINITY,
            release_at: None,
            held: false,
        }
    }

    pub fn press(&mut self, now: f64) {
        self.press_by(now, 1.0);
    }

    /// Goes down `share` of its full depth and speed: a soft hit gives a little, a hard one bottoms out.
    pub fn press_by(&mut self, now: f64, share: f64) {
        self.held = true;
        self.release_at = None;
        self.down_at = now;
        let depth = self.depth * share;
        self.spring.target = -depth;
        // Adds to the speed it has, never resets it: no jump on a fast double tap.
        self.spring.velocity =
            self.spring.velocity.min(0.0) - self.kick * depth * self.feel.stiffness.sqrt();
    }

    /// How far down it is, 0 at rest to 1 at full depth.
    pub fn down(&self) -> f64 {
        (-self.spring.value / self.depth).max(0.0)
    }

    pub fn release(&mut self, now: f64) {
        if self.held {
            self.held = false;
            self.release_at = Some(now.max(self.down_at + self.minimum));
        }
    }

    /// True while it still needs frames.
    pub fn step(&mut self, now: f64, dt: f64) -> bool {
        if self.release_at.is_some_and(|at| now >= at) {
            self.spring.target = 0.0;
            self.release_at = None;
        }
        self.spring.step(self.feel, dt, self.depth * 0.005) || self.release_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pad's feel and shortest tap.
    const FEEL: Feel = Feel {
        stiffness: 2200.0,
        damping: 54.0,
    };
    const TAP: f64 = 0.045;

    fn pad() -> Press {
        Press::new(FEEL, 1.0, 0.7, TAP)
    }

    #[test]
    fn settles_exactly_and_then_needs_no_frames() {
        let mut spring = Spring::at(0.0);
        spring.target = 1.0;
        let frames = (0..500)
            .take_while(|_| spring.step(FEEL, 1.0 / 60.0, 1e-4))
            .count();
        assert!(frames < 60);
        assert_eq!((spring.value, spring.velocity), (1.0, 0.0));
    }

    #[test]
    fn moves_the_same_at_any_frame_rate() {
        let run = |frames: u32| {
            let mut spring = Spring::at(0.0);
            spring.target = 1.0;
            (0..frames).for_each(|_| {
                spring.step(FEEL, 0.05 / f64::from(frames), 1e-9);
            });
            spring.value
        };
        assert!((run(5) - run(50)).abs() < 1e-6);
    }

    #[test]
    fn the_shortest_tap_still_dips_fully() {
        let mut press = pad();
        press.press(0.0);
        press.release(0.001);
        let lowest = (1..60)
            .map(|frame| {
                press.step(f64::from(frame) / 120.0, 1.0 / 120.0);
                press.spring.value
            })
            .fold(0.0, f64::min);
        assert!(lowest < -0.9, "{lowest}");
    }

    #[test]
    fn a_soft_hit_goes_less_deep_than_a_hard_one() {
        let lowest = |share| {
            let mut press = pad();
            press.press_by(0.0, share);
            (1..60)
                .map(|frame| {
                    press.step(f64::from(frame) / 120.0, 1.0 / 120.0);
                    press.spring.value
                })
                .fold(0.0, f64::min)
        };
        assert!(lowest(0.6) > lowest(1.0) + 0.2);
    }

    #[test]
    fn a_second_tap_never_jumps() {
        let mut press = pad();
        press.press(0.0);
        press.release(0.0);
        for frame in 1..8 {
            press.step(f64::from(frame) / 120.0, 1.0 / 120.0);
        }
        let before = press.spring.value;
        press.press(8.0 / 120.0);
        assert_eq!(press.spring.value, before);
    }
}
