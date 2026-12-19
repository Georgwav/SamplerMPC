//! The small sounds of the device itself: keys, pads, knobs, and the body on the table.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use super::engine::Clip;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    KeyDown,
    KeyUp,
    /// A heavy cap, such as SHIFT or PLAY: lower and fuller than a small key.
    CapDown,
    CapUp,
    /// SELECT pushed in: a knob on its shaft, not a key.
    PushDown,
    PushUp,
    /// One of the small switches on the front wall.
    Switch,
    PadUp,
    Detent,
    /// The soft thud of silicone bottoming out, under the pad's own sound.
    PadDown,
    /// A smooth pot or the fader on its way: one grain of friction.
    Slide,
    /// A pot or the fader arriving at its end.
    Stop,
    /// The device put back on the table, on its rubber feet.
    Land,
    /// The feet coming off the table.
    Lift,
    /// A fingertip on the screen's glass.
    Glass,
    /// A socket on the back wall, touched: metal, small and hard.
    Jack,
}

/// How far a control at the very edge of the device leans to its side.
const LEAN: f32 = 0.25;
/// No two touches are alike: how far pitch, level and the brightness of the contact stray.
/// One switch keeps its pitch closely; it is the finger that varies.
const STRAY: (f32, f32, f32) = (0.012, 0.12, 0.2);
/// No two controls are alike either: how far one's pitch lies from the next one's, for good.
const TUNE: f32 = 0.05;

/// A strike and the friction with it; either may be silent.
struct Voice {
    /// Pitch of the body, how fast it dies, how bright the contact is, how loud.
    hertz: f32,
    fall: f32,
    contact: f32,
    level: f32,
    /// Friction: the band it fills in hertz, how long it lasts in seconds, how loud.
    rub: (f32, f32, f32, f32),
}

const NO_RUB: (f32, f32, f32, f32) = (0.0, 0.0, 0.0, 0.0);

fn strike(hertz: f32, fall: f32, contact: f32, level: f32) -> Voice {
    Voice {
        hertz,
        fall,
        contact,
        level,
        rub: NO_RUB,
    }
}

/// What a touch sounds like, done with this much force (0 to 1). Only pads, the smooth
/// controls and the body care how hard: a key's switch clicks the same however it is pressed.
fn voice(touch: Touch, force: f32) -> Voice {
    let force = force.clamp(0.0, 1.0);
    match touch {
        Touch::KeyDown => strike(310.0, 190.0, 0.5, 0.16),
        Touch::KeyUp => strike(460.0, 260.0, 0.4, 0.08),
        Touch::CapDown => strike(215.0, 150.0, 0.4, 0.17),
        Touch::CapUp => strike(320.0, 210.0, 0.3, 0.08),
        Touch::PushDown => strike(240.0, 190.0, 0.5, 0.14),
        Touch::PushUp => strike(350.0, 250.0, 0.4, 0.065),
        Touch::Switch => strike(700.0, 420.0, 0.6, 0.07),
        // Silicone coming back off its contact is all but silent, or every hit would knock twice.
        Touch::PadUp => strike(210.0, 200.0, 0.2, 0.035),
        Touch::Detent => strike(1450.0, 900.0, 0.6, 0.045),
        // A soft tap is quiet and dull; a hard hit is fuller, brighter and rings a little longer.
        Touch::PadDown => strike(
            130.0 + 20.0 * force,
            150.0 - 30.0 * force,
            0.03 + 0.13 * force,
            0.06 * (0.4 + 0.8 * force),
        ),
        Touch::Slide => Voice {
            rub: (2000.0, 6000.0, 0.09, 0.014 * (0.25 + 0.75 * force)),
            ..strike(0.0, 0.0, 0.0, 0.0)
        },
        Touch::Stop => strike(160.0, 190.0, 0.2, 0.045 * (0.15 + 0.85 * force)),
        Touch::Land => Voice {
            rub: (200.0, 900.0, 0.09, 0.018),
            ..strike(92.0, 95.0, 0.18, 0.07 * (0.5 + 0.5 * force))
        },
        Touch::Lift => Voice {
            rub: (150.0, 700.0, 0.11, 0.008),
            ..strike(120.0, 90.0, 0.08, 0.012)
        },
        // Skin on glass is a dull, short tap; a jack's sleeve is a bright tick.
        Touch::Glass => strike(420.0, 420.0, 0.15, 0.03),
        Touch::Jack => strike(1900.0, 520.0, 0.7, 0.05),
    }
}

/// Makes each touch afresh, so that no two are quite the same.
pub struct Touches {
    rate: u32,
    dice: Dice,
}

impl Touches {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            dice: Dice(0x2545_F491),
        }
    }

    /// The sound of one touch: done with this much force (0 to 1), this far to the left (-1)
    /// or right (1) of the middle of the device, by a control tuned this far below (-1) or
    /// above (1) its kind.
    pub fn get(&mut self, touch: Touch, force: f32, side: f32, tune: f32) -> Arc<Clip> {
        let mut voice = voice(touch, force);
        voice.hertz *= (1.0 + TUNE * tune.clamp(-1.0, 1.0)) * (1.0 + STRAY.0 * self.dice.roll());
        let level = 1.0 + STRAY.1 * self.dice.roll();
        voice.contact *= 1.0 + STRAY.2 * self.dice.roll();
        let mut sound = struck(self.rate, &voice);
        let rubbed = rubbed(self.rate, voice.rub, &mut self.dice);
        if sound.len() < rubbed.len() {
            sound.resize(rubbed.len(), 0.0);
        }
        for (sample, rub) in sound.iter_mut().zip(rubbed) {
            *sample += rub;
        }
        // The far side is a little quieter; the near side is never louder than the middle.
        let side = side.clamp(-1.0, 1.0) * LEAN;
        let (left, right) = (level * (1.0 - side.max(0.0)), level * (1.0 + side.min(0.0)));
        let frames = sound.into_iter().map(|x| [x * left, x * right]);
        Arc::new(Clip::new(frames.collect()))
    }
}

/// A small source of chance, good enough for sound.
struct Dice(u32);

impl Dice {
    /// From -1 to 1.
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// A short contact, and the plastic ringing behind it until it has died away. The contact
/// itself is the same grain each time, as one switch has one contact; only its pitch,
/// brightness and level stray.
fn struck(rate: u32, voice: &Voice) -> Vec<f32> {
    if voice.level <= 0.0 {
        return Vec::new();
    }
    let &Voice {
        hertz,
        fall,
        contact,
        level,
        ..
    } = voice;
    let mut dice = Dice(0x2545_F491);
    let mut smooth = 0.0;
    let frames = (rate as f32 * (8.0 / fall).min(0.2)) as usize;
    let sound = (0..frames).map(|i| {
        let t = i as f32 / rate as f32;
        smooth += (dice.roll() - smooth) * 0.45;
        let body = (t * hertz * TAU).sin() + 0.45 * (t * hertz * 2.76 * TAU).sin();
        let rise = (t * 4000.0).min(1.0);
        let x = body * (-t * fall).exp() * 0.6 + smooth * contact * (-t * fall * 5.0).exp() * 2.0;
        x * rise * level
    });
    sound.collect()
}

/// Friction: a breath of noise in a band, swelling and dying away without an edge.
fn rubbed(rate: u32, rub: (f32, f32, f32, f32), dice: &mut Dice) -> Vec<f32> {
    let (low, high, seconds, level) = rub;
    if level <= 0.0 {
        return Vec::new();
    }
    let ease = |hertz: f32| 1.0 - (-TAU * hertz / rate as f32).exp();
    let (above, below) = (ease(high), ease(low));
    let (mut first, mut fast, mut slow) = (0.0, 0.0, 0.0);
    let frames = (rate as f32 * seconds) as usize;
    let sound = (0..frames).map(|i| {
        first += (dice.roll() - first) * above;
        fast += (first - fast) * above;
        slow += (fast - slow) * below;
        // Two grains half a length apart cross over at even strength: friction, not a purr.
        let swell = (PI * i as f32 / frames as f32).sin();
        (fast - slow) * swell * level
    });
    sound.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Touch; 16] = [
        Touch::KeyDown,
        Touch::KeyUp,
        Touch::CapDown,
        Touch::CapUp,
        Touch::PushDown,
        Touch::PushUp,
        Touch::Switch,
        Touch::PadUp,
        Touch::Detent,
        Touch::PadDown,
        Touch::Slide,
        Touch::Stop,
        Touch::Land,
        Touch::Lift,
        Touch::Glass,
        Touch::Jack,
    ];

    fn peak(clip: &Clip) -> f32 {
        clip.0
            .iter()
            .flatten()
            .fold(0.0, |peak, x| peak.max(x.abs()))
    }

    fn energy(clip: &Clip, side: usize) -> f32 {
        clip.0.iter().map(|frame| frame[side] * frame[side]).sum()
    }

    /// How bright a sound is: how much of it changes from one frame to the next.
    fn brightness(clip: &Clip) -> f32 {
        let steps = clip
            .0
            .windows(2)
            .map(|pair| (pair[1][0] - pair[0][0]).powi(2));
        steps.sum::<f32>() / energy(clip, 0)
    }

    #[test]
    fn two_presses_of_the_same_key_never_sound_quite_the_same() {
        let mut touches = Touches::new(48_000);
        let first = touches.get(Touch::KeyDown, 1.0, 0.0, 0.0);
        let second = touches.get(Touch::KeyDown, 1.0, 0.0, 0.0);
        assert_ne!(first.0, second.0);
        // But they are the same key: neither is more than a couple of decibels off the other.
        let ratio = peak(&first) / peak(&second);
        assert!((0.7..1.4).contains(&ratio), "{ratio}");
    }

    /// How much of a sound lies at one pitch.
    fn at_pitch(clip: &Clip, hertz: f32, rate: f32) -> f32 {
        let (mut sine, mut cosine) = (0.0, 0.0);
        for (i, frame) in clip.0.iter().enumerate() {
            let turn = i as f32 / rate * hertz * TAU;
            sine += frame[0] * turn.sin();
            cosine += frame[0] * turn.cos();
        }
        sine * sine + cosine * cosine
    }

    #[test]
    fn each_control_keeps_a_pitch_of_its_own() {
        let mut touches = Touches::new(48_000);
        let body = voice(Touch::KeyDown, 1.0).hertz;
        let (below, above) = (body * (1.0 - TUNE), body * (1.0 + TUNE));
        for _ in 0..20 {
            let low = touches.get(Touch::KeyDown, 1.0, 0.0, -1.0);
            assert!(at_pitch(&low, below, 48_000.0) > at_pitch(&low, above, 48_000.0));
            let high = touches.get(Touch::KeyDown, 1.0, 0.0, 1.0);
            assert!(at_pitch(&high, above, 48_000.0) > at_pitch(&high, below, 48_000.0));
        }
    }

    #[test]
    fn a_hard_pad_hit_is_louder_and_brighter_than_a_soft_one() {
        let mut touches = Touches::new(48_000);
        for _ in 0..20 {
            let soft = touches.get(Touch::PadDown, 0.1, 0.0, 0.0);
            let hard = touches.get(Touch::PadDown, 1.0, 0.0, 0.0);
            assert!(energy(&hard, 0) > energy(&soft, 0) * 2.0);
            assert!(brightness(&hard) > brightness(&soft));
        }
    }

    #[test]
    fn a_key_on_the_left_leans_left_but_only_gently() {
        let mut touches = Touches::new(48_000);
        let left = touches.get(Touch::KeyDown, 1.0, -1.0, 0.0);
        let ratio = (energy(&left, 1) / energy(&left, 0)).sqrt();
        assert!((ratio - (1.0 - LEAN)).abs() < 1e-3, "{ratio}");
        let right = touches.get(Touch::KeyDown, 1.0, 0.6, 0.0);
        assert!(energy(&right, 1) > energy(&right, 0));
        let middle = touches.get(Touch::KeyDown, 1.0, 0.0, 0.0);
        assert_eq!(energy(&middle, 0), energy(&middle, 1));
    }

    #[test]
    fn no_touch_is_ever_louder_than_a_key_by_much_or_anywhere_near_full_scale() {
        let mut touches = Touches::new(48_000);
        let key = (0..50)
            .map(|_| peak(&touches.get(Touch::KeyDown, 1.0, 0.0, 0.0)))
            .fold(0.0, f32::max);
        for touch in ALL {
            for round in 0..50 {
                let force = round as f32 / 49.0;
                let clip = touches.get(touch, force, force * 2.0 - 1.0, 0.0);
                assert!(!clip.0.is_empty(), "{touch:?}");
                // Within 3 dB of the loudest key, and far from clipping.
                assert!(peak(&clip) < key * 1.41, "{touch:?}");
                assert!(peak(&clip) < 0.35, "{touch:?}");
            }
        }
    }

    #[test]
    fn a_heavy_cap_is_lower_than_a_small_key_and_a_wall_switch_is_higher() {
        let mut touches = Touches::new(48_000);
        let mut pitch = |touch| {
            (0..20)
                .map(|_| brightness(&touches.get(touch, 1.0, 0.0, 0.0)))
                .sum::<f32>()
                / 20.0
        };
        let (cap, key, switch) = (
            pitch(Touch::CapDown),
            pitch(Touch::KeyDown),
            pitch(Touch::Switch),
        );
        assert!(cap < key && key < switch, "{cap} {key} {switch}");
        let push = pitch(Touch::PushDown);
        assert!(push < key, "{push} {key}");
    }

    #[test]
    fn friction_and_the_body_on_the_table_sit_well_below_a_key_click() {
        let mut touches = Touches::new(48_000);
        let key = peak(&touches.get(Touch::KeyDown, 1.0, 0.0, 0.0));
        for _ in 0..50 {
            // Friction at its fastest is at least 20 dB under a key; lifting, 12 dB.
            assert!(peak(&touches.get(Touch::Slide, 1.0, 0.0, 0.0)) < key * 0.1);
            assert!(peak(&touches.get(Touch::Lift, 1.0, 0.0, 0.0)) < key * 0.25);
            assert!(peak(&touches.get(Touch::Land, 1.0, 0.0, 0.0)) < key * 0.5);
        }
        let slow = touches.get(Touch::Slide, 0.1, 0.0, 0.0);
        let fast = touches.get(Touch::Slide, 1.0, 0.0, 0.0);
        assert!(energy(&fast, 0) > energy(&slow, 0) * 2.0);
    }

    #[test]
    fn every_sound_starts_and_ends_at_rest() {
        let mut touches = Touches::new(44_100);
        for touch in ALL {
            let clip = touches.get(touch, 1.0, 0.0, 0.0);
            let loudest = peak(&clip);
            let last = clip.0.last().unwrap()[0].abs();
            assert!(clip.0[0][0].abs() < loudest * 0.05, "{touch:?}");
            assert!(
                last < loudest * 0.02,
                "{touch:?} ends at {last} of {loudest}"
            );
        }
    }
}
