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
}

impl Default for Hand {
    fn default() -> Self {
        Self {
            orientation: Quat::IDENTITY,
            aim: Quat::IDENTITY,
            spin: Vec3::ZERO,
            grip: Grip::Rest,
            lift: Spring::default(),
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
            left -= f64::from(delta);
        }
        let lifting = self.lift.step(LIFT, dt, 1e-4);
        if self.spin.length() > 1e-3 || (self.grip != Grip::Free && self.error().length() > 1e-4) {
            return true;
        }
        if self.grip != Grip::Free {
            self.orientation = self.aim;
        }
        self.spin = Vec3::ZERO;
        lifting
    }

    /// How high its middle stands, for a device this size, so no corner touches the table.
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
        (HEIGHT.max(-lowest - half.y + CLEARANCE)) * self.lift.value as f32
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
    fn held_on_edge_it_stands_high_enough_to_clear_the_table() {
        let mut hand = Hand::default();
        hand.grab();
        hand.lift = Spring::at(1.0);
        hand.orientation = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let size = Vec3::new(0.25, 0.02, 0.25);
        assert!(hand.height(size) > 0.125);
    }
}
