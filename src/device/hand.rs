//! The device held in the hand: lifted off the table and turned to look all round it.
//!
//! It turns like a real object with weight. While held it trails the hand on a
//! rotational spring. Let go, it keeps the spin it had and slows on friction.
//! Put down, it turns back flat the shortest way round and settles.

use glam::{Quat, Vec3};

use super::motion::{Feel, MAX_FRAME, STEP, Spring};

const HOLD: Feel = Feel {
    stiffness: 220.0,
    damping: 27.0,
};
const REST: Feel = Feel {
    stiffness: 60.0,
    damping: 14.0,
};
const LIFT: Feel = Feel {
    stiffness: 55.0,
    damping: 13.0,
};
/// The rubber feet under a kilo of aluminium: stiff, and back at rest within a sixth of a second.
const FEET: Feel = Feel {
    stiffness: 2000.0,
    damping: 68.0,
};
/// The most any blows together push into the feet: straight down (m/s) and as a tip (rad/s).
const PUSH_MOST: (f64, f64) = (0.06, 0.4);
/// How far past the table the hand aims as it lowers the device, as a share of the way down,
/// so it arrives with a little speed and the table stops it.
const LOWER_PAST: f64 = 0.12;
/// Turned further from flat than this (radians) it is held up; it comes down as it levels,
/// so it meets the table lying flat.
const LEVEL: f64 = 0.6;
/// How long the hand takes to take up the weight before the device really rises (s).
const TAKE_UP: f64 = 0.12;
const FRICTION: f32 = 1.6;
const MAX_SPIN: f32 = 14.0;
/// How high it rises in the hand, in metres, and the gap kept under its lowest corner.
const HEIGHT: f32 = 0.05;
const CLEARANCE: f32 = 0.012;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Held,
    Free,
    Rest,
}

#[derive(Clone, Copy, Debug)]
pub struct Hand {
    pub orientation: Quat,
    aim: Quat,
    spin: Vec3,
    pub grip: Grip,
    /// 0 on the table, 1 in the hand.
    pub lift: Spring,
    /// How much of its weight the hand has taken, 0 to 1.
    taken: f64,
    /// What the feet give on the table: how far it sinks (m, below zero is down) and how far
    /// it tips about x and z (radians).
    feet: [Spring; 3],
}

impl Default for Hand {
    fn default() -> Self {
        Self {
            orientation: Quat::IDENTITY,
            aim: Quat::IDENTITY,
            spin: Vec3::ZERO,
            grip: Grip::Rest,
            lift: Spring::default(),
            taken: 0.0,
            feet: [Spring::default(); 3],
        }
    }
}

impl Hand {
    /// Taken in the hand where it is now, even while it still spins.
    pub fn grab(&mut self) {
        self.grip = Grip::Held;
        self.aim = self.orientation;
        self.lift.target = 1.0;
    }

    /// Let go in the air: it keeps whatever spin it has.
    pub fn let_go(&mut self) {
        if self.grip == Grip::Held {
            self.grip = Grip::Free;
        }
    }

    pub fn put_down(&mut self) {
        self.grip = Grip::Rest;
        self.aim = Quat::IDENTITY;
        self.lift.target = 0.0;
    }

    pub fn up(&self) -> bool {
        self.grip != Grip::Rest
    }

    /// The hand turns it `angle` radians about an axis of the world.
    pub fn turn(&mut self, axis: Vec3, angle: f32) {
        if self.grip == Grip::Held && angle != 0.0 {
            self.aim = (Quat::from_axis_angle(axis, angle) * self.aim).normalize();
        }
    }

    /// A knock while it is in the hand, as a spin about an axis of the world: the hand gives a
    /// little and brings it back. On the table, or flying free, it changes nothing.
    pub fn nudge(&mut self, spin: Vec3) {
        if self.grip == Grip::Held {
            self.spin += spin;
        }
    }

    /// A push on the device where it stands on the table: `speed` straight down (m/s) and
    /// `tip` as a spin about x and z (rad/s). The feet give and bring it back. In the hand it
    /// changes nothing.
    pub fn push(&mut self, speed: f32, tip: Vec3) {
        if self.grip == Grip::Rest && self.lift.value == 0.0 {
            // Many blows at once are still one device on one table: the feet only give so far.
            let (down, round) = (PUSH_MOST.0, PUSH_MOST.1);
            self.feet[0].velocity = (self.feet[0].velocity - f64::from(speed)).max(-down);
            self.feet[1].velocity = (self.feet[1].velocity + f64::from(tip.x)).clamp(-round, round);
            self.feet[2].velocity = (self.feet[2].velocity + f64::from(tip.z)).clamp(-round, round);
        }
    }

    /// How it lies right now: turned by the hand, or tipped a hair on its feet.
    pub fn attitude(&self) -> Quat {
        self.orientation
            * Quat::from_rotation_x(self.feet[1].value as f32)
            * Quat::from_rotation_z(self.feet[2].value as f32)
    }

    /// Up or down by one small step. Going up, the hand first takes the weight, so it starts
    /// late and gently. Coming down it is lowered onto the table as it levels, and the table
    /// stops it: the speed it still has goes into the feet.
    fn carry(&mut self, step: f64) {
        let level = 1.0 - (f64::from(self.error().length()) / LEVEL).min(1.0);
        let lift = &mut self.lift;
        if self.grip != Grip::Rest {
            self.taken = (self.taken + step / TAKE_UP).min(1.0);
            let pull = LIFT.stiffness * self.taken * (1.0 - lift.value);
            lift.velocity += (pull - LIFT.damping * lift.velocity) * step;
            lift.value = (lift.value + lift.velocity * step).max(0.0);
            // Caught again just as it lands, the table still takes the speed it had.
            if lift.value <= 0.0 && lift.velocity < 0.0 {
                self.feet[0].velocity += lift.velocity * f64::from(HEIGHT);
                lift.velocity = 0.0;
            }
        } else if lift.value > 0.0 {
            // Still turned, it waits where it is; it never rises again on its way down.
            let aim = (1.0 - (1.0 + LOWER_PAST) * level).min(lift.value);
            let pull = LIFT.stiffness * (aim - lift.value);
            lift.velocity += (pull - LIFT.damping * lift.velocity) * step;
            lift.value += lift.velocity * step;
            if lift.value <= 0.0 {
                self.feet[0].velocity += lift.velocity * f64::from(HEIGHT);
                *lift = Spring::at(0.0);
                self.taken = 0.0;
            }
        }
    }

    /// The turn still to go, the shortest way round, as axis times angle.
    fn error(&self) -> Vec3 {
        let mut difference = self.aim * self.orientation.inverse();
        if difference.w < 0.0 {
            difference = -difference;
        }
        let (axis, angle) = difference.to_axis_angle();
        if angle < 1e-9 {
            Vec3::ZERO
        } else {
            axis * angle
        }
    }

    /// Moves on by `dt` seconds; false once it has come to rest.
    pub fn step(&mut self, dt: f64) -> bool {
        let mut left = dt.clamp(0.0, MAX_FRAME);
        while left > 0.0 {
            let delta = left.min(STEP) as f32;
            if self.grip == Grip::Free {
                self.spin *= (-FRICTION * delta).exp();
            } else {
                let spring = if self.grip == Grip::Held { HOLD } else { REST };
                let pull =
                    self.error() * spring.stiffness as f32 - self.spin * spring.damping as f32;
                self.spin += pull * delta;
            }
            self.spin = self.spin.clamp_length_max(MAX_SPIN);
            let angle = self.spin.length() * delta;
            if angle > 0.0 {
                self.orientation = (Quat::from_axis_angle(self.spin.normalize(), angle)
                    * self.orientation)
                    .normalize();
            }
            self.carry(f64::from(delta));
            left -= f64::from(delta);
        }
        let mut lifting = if self.grip == Grip::Rest {
            self.lift.value > 0.0
        } else {
            self.lift.step(LIFT, 0.0, 1e-4)
        };
        for (spring, rest) in self.feet.iter_mut().zip([1e-6, 1e-5, 1e-5]) {
            lifting |= spring.step(FEET, dt, rest);
        }
        if self.spin.length() > 1e-3 || (self.grip != Grip::Free && self.error().length() > 1e-4) {
            return true;
        }
        if self.grip != Grip::Free {
            self.orientation = self.aim;
        }
        self.spin = Vec3::ZERO;
        lifting
    }

    /// How high its middle stands, for a device this size, so no corner goes into the table.
    pub fn height(&self, size: Vec3) -> f32 {
        let half = size / 2.0;
        let lowest = (0..8)
            .map(|corner| {
                let sign = Vec3::new(
                    if corner & 1 == 0 { -1.0 } else { 1.0 },
                    if corner & 2 == 0 { -1.0 } else { 1.0 },
                    if corner & 4 == 0 { -1.0 } else { 1.0 },
                );
                (self.orientation * (half * sign)).y
            })
            .fold(f32::MAX, f32::min);
        let needed = -lowest - half.y;
        (HEIGHT.max(needed + CLEARANCE) * self.lift.value as f32).max(needed)
            + self.feet[0].value as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_down_after_a_flick_it_lies_flat_again() {
        let mut hand = Hand::default();
        hand.grab();
        hand.turn(Vec3::X, 2.5);
        for _ in 0..30 {
            hand.step(1.0 / 60.0);
        }
        hand.let_go();
        hand.put_down();
        let frames = (0..1200).take_while(|_| hand.step(1.0 / 60.0)).count();
        assert!(frames < 1200, "still moving");
        assert!(hand.orientation.angle_between(Quat::IDENTITY) < 1e-3);
        assert!(hand.lift.value.abs() < 1e-3);
    }

    #[test]
    fn a_knock_in_the_hand_dips_it_and_it_comes_back() {
        let mut hand = Hand::default();
        hand.nudge(Vec3::X);
        assert!(
            !hand.step(1.0 / 60.0),
            "a device on the table takes no knock"
        );
        hand.grab();
        hand.nudge(Vec3::X);
        hand.step(1.0 / 60.0);
        assert!(hand.orientation.angle_between(Quat::IDENTITY) > 1e-3);
        let frames = (0..600).take_while(|_| hand.step(1.0 / 60.0)).count();
        assert!(frames < 600, "still moving");
        assert!(hand.orientation.angle_between(Quat::IDENTITY) < 1e-3);
    }

    #[test]
    fn put_down_it_meets_the_table_at_speed_gives_once_and_ends_exactly_flat() {
        let size = Vec3::new(0.3, 0.03, 0.25);
        let mut hand = Hand::default();
        hand.grab();
        for _ in 0..240 {
            hand.step(1.0 / 120.0);
        }
        assert_eq!(hand.lift.value, 1.0);
        hand.put_down();
        let mut heights = Vec::new();
        while hand.step(1.0 / 120.0) {
            assert!(hand.lift.value >= 0.0, "the table stops it");
            heights.push(hand.height(size));
            assert!(heights.len() < 240, "about a second, as it always took");
        }
        let lowest = heights.iter().copied().fold(0.0, f32::min);
        assert!(
            (-0.001..-0.0001).contains(&lowest),
            "the feet give: {lowest}"
        );
        let landed = heights.iter().position(|height| *height <= 0.0).unwrap();
        let rebound = heights[landed..].iter().copied().fold(0.0, f32::max);
        assert!(rebound < 0.0001, "it does not bounce: {rebound}");
        assert_eq!(hand.height(size), 0.0);
        assert_eq!(hand.attitude(), Quat::IDENTITY);
    }

    #[test]
    fn put_down_turned_over_it_levels_before_it_lands_and_no_corner_goes_into_the_table() {
        let size = Vec3::new(0.3, 0.03, 0.25);
        let mut hand = Hand::default();
        hand.grab();
        hand.turn(Vec3::X, 2.8);
        for _ in 0..240 {
            hand.step(1.0 / 120.0);
        }
        hand.let_go();
        hand.put_down();
        let mut frames = 0;
        while hand.step(1.0 / 120.0) {
            frames += 1;
            let lowest = (0..8)
                .map(|corner| {
                    let sign = Vec3::new(
                        if corner & 1 == 0 { -1.0 } else { 1.0 },
                        if corner & 2 == 0 { -1.0 } else { 1.0 },
                        if corner & 4 == 0 { -1.0 } else { 1.0 },
                    );
                    hand.height(size) + size.y / 2.0 + (hand.orientation * (size / 2.0 * sign)).y
                })
                .fold(f32::MAX, f32::min);
            assert!(lowest > -0.001, "a corner is {lowest} m into the table");
            if hand.lift.value == 0.0 {
                let tilt = hand.orientation.angle_between(Quat::IDENTITY);
                assert!(tilt < 0.1, "it landed still turned {tilt}");
            }
            assert!(frames < 240, "two seconds at most");
        }
        assert_eq!(hand.height(size), 0.0);
        assert_eq!(hand.orientation, Quat::IDENTITY);
    }

    #[test]
    fn lifting_starts_late_as_the_weight_is_taken_up() {
        let mut hand = Hand::default();
        hand.grab();
        for _ in 0..6 {
            hand.step(1.0 / 120.0);
        }
        assert!(hand.lift.value > 0.0);
        assert!(hand.lift.value < 0.02, "{}", hand.lift.value);
        let frames = (0..600).take_while(|_| hand.step(1.0 / 120.0)).count();
        assert!(frames < 240, "{frames}");
        assert_eq!(hand.lift.value, 1.0);
    }

    #[test]
    fn a_push_on_the_table_dips_it_a_hair_and_it_comes_back_exactly() {
        let size = Vec3::new(0.3, 0.03, 0.25);
        let mut hand = Hand::default();
        hand.push(0.018, Vec3::new(0.1, 0.0, -0.1));
        let mut lowest = 0.0f32;
        let mut tipped = 0.0f32;
        let frames = (0..240)
            .take_while(|_| {
                let moving = hand.step(1.0 / 240.0);
                lowest = lowest.min(hand.height(size));
                tipped = tipped.max(hand.attitude().angle_between(Quat::IDENTITY));
                moving
            })
            .count();
        assert!(
            frames < 72,
            "at rest within three tenths of a second: {frames}"
        );
        assert!((-0.0004..-0.0001).contains(&lowest), "{lowest}");
        assert!(tipped > 0.0005 && tipped < 0.004, "{tipped}");
        assert_eq!(hand.height(size), 0.0);
        assert_eq!(hand.attitude(), Quat::IDENTITY);
        hand.grab();
        hand.lift = Spring::at(1.0);
        hand.push(0.018, Vec3::X);
        assert_eq!(
            hand.attitude(),
            hand.orientation,
            "in the hand the feet touch nothing"
        );
    }

    #[test]
    fn sixteen_pads_struck_at_once_still_sink_it_less_than_a_millimetre() {
        let size = Vec3::new(0.3, 0.03, 0.25);
        let mut hand = Hand::default();
        for _ in 0..16 {
            hand.push(0.018, Vec3::new(0.2, 0.0, 0.2));
        }
        let mut lowest = 0.0f32;
        let mut tipped = 0.0f32;
        while hand.step(1.0 / 240.0) {
            lowest = lowest.min(hand.height(size));
            tipped = tipped.max(hand.attitude().angle_between(Quat::IDENTITY));
        }
        assert!(lowest > -0.0008, "{lowest}");
        assert!(tipped < 0.01, "{tipped}");
        assert_eq!(hand.height(size), 0.0);
    }

    #[test]
    fn held_on_edge_it_stands_high_enough_to_clear_the_table() {
        let mut hand = Hand::default();
        hand.grab();
        hand.lift = Spring::at(1.0);
        hand.orientation = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let size = Vec3::new(0.25, 0.02, 0.25);
        assert!(hand.height(size) > 0.125);
    }
}
