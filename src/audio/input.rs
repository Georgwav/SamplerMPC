//! The way in from a microphone or an instrument.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, RingBuffer};

use super::engine::Frame;

/// Seconds of sound kept for the app to collect.
const KEPT: u32 = 4;

pub struct Input {
    pub rate: u32,
    sound: Consumer<Frame>,
    _stream: cpal::Stream,
}

/// The names of the inputs that can be recorded from, the computer's own choice first.
pub fn names() -> Vec<String> {
    let host = cpal::default_host();
    let first = host.default_input_device().map(|device| device.to_string());
    let mut names: Vec<String> = first.iter().cloned().collect();
    if let Ok(devices) = host.input_devices() {
        for name in devices.map(|device| device.to_string()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

impl Input {
    /// Opens the input with this name, or the computer's own choice if there is none by it.
    pub fn open(name: Option<&str>) -> Result<Self, String> {
        let none = || "No microphone found".to_owned();
        let host = cpal::default_host();
        let named = name.and_then(|name| {
            host.input_devices()
                .ok()?
                .find(|device| device.to_string() == name)
        });
        let device = named
            .or_else(|| host.default_input_device())
            .ok_or_else(none)?;
        let config = device.default_input_config().map_err(|_| none())?.config();
        let (rate, channels) = (config.sample_rate, usize::from(config.channels).max(1));
        // A ring, so the sound thread never waits on memory and never drops out.
        let (mut send, sound) = RingBuffer::new((rate * KEPT) as usize);
        let take = move |data: &[f32], _: &cpal::InputCallbackInfo| {
            for all in data.chunks_exact(channels) {
                let _ = send.push([all[0], *all.get(1).unwrap_or(&all[0])]);
            }
        };
        let stream = device
            .build_input_stream(config, take, |_| {}, None)
            .map_err(|_| "The microphone can't be used".to_owned())?;
        stream.play().map_err(|error| error.to_string())?;
        Ok(Self {
            rate,
            sound,
            _stream: stream,
        })
    }

    /// Everything heard since the last call.
    pub fn take(&mut self) -> Vec<Frame> {
        // Only what is there now: a source that keeps up would keep this loop going forever.
        let ready = self.sound.slots();
        (0..ready).filter_map(|_| self.sound.pop().ok()).collect()
    }
}
