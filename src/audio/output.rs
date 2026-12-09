//! The way out to the speakers.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::engine::{Engine, Frame, Remote, engine};

/// Frames per buffer: under 3 ms, so a pad answers at once.
const BUFFER: u32 = 128;

pub struct Output {
    pub remote: Remote,
    pub rate: u32,
    /// Sound stops when this is dropped.
    pub stream: cpal::Stream,
}

impl Output {
    pub fn open() -> Result<Self, Box<dyn std::error::Error>> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("No speakers found")?;
        let supported = device.default_output_config()?;
        let mut config = supported.config();
        let rate = config.sample_rate;
        config.buffer_size = cpal::BufferSize::Fixed(BUFFER);
        let open = |config: cpal::StreamConfig| {
            let (remote, engine) = engine(rate);
            let channels = usize::from(config.channels);
            device
                .build_output_stream(config, fill(engine, channels), |_| {}, None)
                .map(|stream| (remote, stream))
        };
        let (remote, stream) = open(config).or_else(|_| {
            config.buffer_size = cpal::BufferSize::Default;
            open(config)
        })?;
        stream.play()?;
        Ok(Self {
            remote,
            rate,
            stream,
        })
    }
}

fn fill(mut engine: Engine, channels: usize) -> impl FnMut(&mut [f32], &cpal::OutputCallbackInfo) {
    let mut block = vec![Frame::default(); 1024];
    move |output, _| {
        let room = block.len() * channels;
        for part in output.chunks_mut(room) {
            let frames = &mut block[..part.len() / channels];
            engine.process(frames);
            for (out, frame) in part.chunks_mut(channels).zip(frames) {
                out.fill(0.0);
                if let [only] = out {
                    *only = (frame[0] + frame[1]) / 2.0;
                } else {
                    out[..2].copy_from_slice(frame);
                }
            }
        }
    }
}
