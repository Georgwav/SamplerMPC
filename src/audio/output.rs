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
        flush_tiny_numbers();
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

/// Treats numbers too small to hear as zero on this thread. Tails dying away in the
/// echoes and filters would otherwise reach sizes Intel chips work through very slowly,
/// and the sound would stutter just as it goes quiet.
#[cfg(target_arch = "x86_64")]
fn flush_tiny_numbers() {
    // Flush to zero, and treat tiny inputs as zero.
    const FLUSH: u32 = 0x8040;
    let mut control = 0u32;
    // SAFETY: only reads and sets this thread's floating point control register;
    // the two bits set change nothing but how tiny results are rounded.
    unsafe {
        std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut control, options(nostack));
        control |= FLUSH;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const control, options(nostack, readonly));
    }
}

/// Apple's own chips handle tiny numbers at full speed.
#[cfg(not(target_arch = "x86_64"))]
fn flush_tiny_numbers() {}
