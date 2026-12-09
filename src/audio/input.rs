//! The way in from a microphone or an instrument.

use std::sync::mpsc::{Receiver, channel};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::engine::Frame;

pub struct Input {
    pub rate: u32,
    sound: Receiver<Vec<Frame>>,
    _stream: cpal::Stream,
}

impl Input {
    pub fn open() -> Result<Self, String> {
        let none = || "No microphone found".to_owned();
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(none)?;
        let config = device.default_input_config().map_err(|_| none())?.config();
        let (rate, channels) = (config.sample_rate, usize::from(config.channels).max(1));
        let (send, sound) = channel();
        let take = move |data: &[f32], _: &cpal::InputCallbackInfo| {
            let frame = |all: &[f32]| [all[0], *all.get(1).unwrap_or(&all[0])];
            let _ = send.send(data.chunks_exact(channels).map(frame).collect());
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
    pub fn take(&self) -> Vec<Frame> {
        self.sound.try_iter().flatten().collect()
    }
}
