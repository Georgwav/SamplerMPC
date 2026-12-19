//! Where each control sits across the device and how heavy its cap is: what its own small
//! sound depends on.

use glam::Vec3;

use crate::app::Key;

use super::camera::View;
use super::stage::{Control, GAIN, KNOBS, SETTINGS, Stage};

/// A cap is heavy when it covers this many times the usual key.
const HEAVY: f32 = 1.4;
/// Any window shape does to find the keys from above.
const ASPECT: f32 = 1.6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seat {
    /// From the device's left edge (-1) to its right (1).
    pub side: f32,
    /// A cap clearly bigger than the usual key, or one of the transport keys, which sit on
    /// firmer switches: lower and fuller under the finger.
    pub heavy: bool,
    /// How far its own pitch lies below (-1) or above (1) others of its kind: no two switches
    /// off the line sound quite alike, and each keeps its voice for good.
    pub tune: f32,
}

pub struct Seats(Vec<(Control, Seat)>);

impl Seats {
    pub fn new(stage: &Stage) -> Self {
        let pose = stage.pose(View::Top, ASPECT);
        let found: Vec<(Control, Vec3, Vec3)> = stage
            .names()
            .filter_map(|name| {
                let (min, max) = stage.extent(name)?;
                let control = if name.starts_with("key-") {
                    // A key is whatever the stage says is under the middle of its cap.
                    let middle = stage.find(name, &pose, ASPECT)?;
                    let under = stage.touch(&pose, ASPECT, middle)?.control;
                    matches!(under, Control::Key(_)).then_some(under)?
                } else if let Some(pad) = name.strip_prefix("pad-") {
                    Control::Pad(pad.parse().ok()?)
                } else if let Some(knob) = name.strip_prefix("knob-") {
                    Control::Knob(KNOBS.iter().position(|it| *it == knob)?)
                } else if let Some(setting) = name.strip_prefix("setting-") {
                    Control::Setting(SETTINGS.iter().position(|it| *it == setting)?)
                } else if name == "port-gain" {
                    Control::Knob(GAIN)
                } else if name == "fader-cap" {
                    Control::Fader
                } else {
                    return None;
                };
                Some((control, min, max))
            })
            .collect();
        let reach = found
            .iter()
            .map(|(_, min, max)| min.x.abs().max(max.x.abs()))
            .fold(1e-6, f32::max);
        let area = |min: &Vec3, max: &Vec3| (max.x - min.x) * (max.z - min.z);
        let mut keys: Vec<f32> = found
            .iter()
            .filter(|(control, ..)| matches!(control, Control::Key(_)))
            .map(|(_, min, max)| area(min, max))
            .collect();
        keys.sort_by(f32::total_cmp);
        let usual = keys.get(keys.len() / 2).copied().unwrap_or(f32::MAX);
        let seats = found
            .iter()
            .enumerate()
            .map(|(index, (control, min, max))| {
                let seat = Seat {
                    side: ((min.x + max.x) / 2.0 / reach).clamp(-1.0, 1.0),
                    heavy: match control {
                        Control::Key(Key::Record | Key::Stop | Key::Play) => true,
                        Control::Key(_) => area(min, max) > usual * HEAVY,
                        _ => false,
                    },
                    // Scattered evenly, the same at every start.
                    tune: (index as f32 * 0.618_034).fract() * 2.0 - 1.0,
                };
                (*control, seat)
            });
        Self(seats.collect())
    }

    /// Where a control sits; one the device does not have sits in the middle.
    pub fn of(&self, control: Control) -> Seat {
        let seat = self.0.iter().find(|(it, _)| *it == control);
        seat.map_or_else(Seat::default, |(_, seat)| *seat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::model::Model;

    fn seats() -> Seats {
        Seats::new(&Stage::new(&Model::load().unwrap()))
    }

    #[test]
    fn every_key_pad_knob_and_switch_has_a_seat() {
        let seats = seats();
        let count = |kind: fn(&Control) -> bool| seats.0.iter().filter(|(it, _)| kind(it)).count();
        assert_eq!(count(|it| matches!(it, Control::Pad(_))), 16);
        assert_eq!(count(|it| matches!(it, Control::Knob(_))), KNOBS.len());
        assert_eq!(
            count(|it| matches!(it, Control::Setting(_))),
            SETTINGS.len()
        );
        assert_eq!(count(|it| matches!(it, Control::Fader)), 1);
        let keys = count(|it| matches!(it, Control::Key(_)));
        let named = Stage::new(&Model::load().unwrap())
            .names()
            .filter(|name| name.starts_with("key-"))
            .count();
        assert_eq!(keys, named);
    }

    #[test]
    fn shift_and_the_transport_keys_are_heavy_caps_and_the_small_keys_are_not() {
        let seats = seats();
        for key in [Key::Shift, Key::Record, Key::Stop, Key::Play] {
            assert!(seats.of(Control::Key(key)).heavy, "{key:?}");
        }
        for key in [Key::Undo, Key::Bank, Key::Mute, Key::Tap] {
            assert!(!seats.of(Control::Key(key)).heavy, "{key:?}");
        }
        assert!(!seats.of(Control::Pad(0)).heavy);
    }

    #[test]
    fn pads_run_from_the_left_of_their_block_to_the_right() {
        let seats = seats();
        let row: Vec<f32> = (12..16)
            .map(|pad| seats.of(Control::Pad(pad)).side)
            .collect();
        assert!(row.windows(2).all(|pair| pair[0] < pair[1]), "{row:?}");
        assert!(seats.0.iter().all(|(_, seat)| seat.side.abs() <= 1.0));
        assert_eq!(seats.of(Control::Screen), Seat::default());
    }
}
