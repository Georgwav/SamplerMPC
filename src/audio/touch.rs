//! The small sounds of the device itself: keys, pads and detents.

use std::f32::consts::TAU;
use std::sync::Arc;

use super::engine::Clip;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    KeyDown,
    KeyUp,
    PadUp,
    Detent,
    /// The soft thud of silicone bottoming out, under the pad's own sound.
    PadDown,
}

pub struct Touches([Arc<Clip>; 5]);

impl Touches {
    pub fn new(rate: u32) -> Self {
        // Pitch of the body, how fast it dies, how bright the contact is, how loud.
        Self([
            make(rate, 310.0, 190.0, 0.5, 0.16),
            make(rate, 460.0, 260.0, 0.4, 0.08),
            make(rate, 210.0, 170.0, 0.25, 0.07),
            make(rate, 1450.0, 900.0, 0.6, 0.045),
            make(rate, 125.0, 95.0, 0.12, 0.06),
        ])
    }

    pub fn get(&self, touch: Touch) -> Arc<Clip> {
        Arc::clone(&self.0[touch as usize])
    }
}

/// A short contact, and the plastic ringing behind it.
fn make(rate: u32, hertz: f32, fall: f32, contact: f32, level: f32) -> Arc<Clip> {
    let mut state = 0x2545_F491u32;
    let mut smooth = 0.0;
    let frames = (rate as f32 * 0.045) as usize;
    let sound = (0..frames).map(|i| {
        let t = i as f32 / rate as f32;
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        smooth += (state as f32 / u32::MAX as f32 * 2.0 - 1.0 - smooth) * 0.45;
        let body = (t * hertz * TAU).sin() + 0.45 * (t * hertz * 2.76 * TAU).sin();
        let rise = (t * 4000.0).min(1.0);
        let x = body * (-t * fall).exp() * 0.6 + smooth * contact * (-t * fall * 5.0).exp() * 2.0;
        [x * rise * level; 2]
    });
    Arc::new(Clip::new(sound.collect()))
}
