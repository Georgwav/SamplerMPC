//! The way out to the speakers.
//!
//! The engine outlives any one stream: when the speakers go away (the last ones unplugged,
//! or none there at launch), the device keeps everything it was doing, quietly takes in
//! what the app sends, and plays on as soon as speakers come back. Moving between
//! speakers that are there, say from the laptop's to headphones, the system does itself.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, StreamConfig};

use super::engine::{Engine, Frame, Remote, engine};

/// Frames per buffer: under 3 ms, so a pad answers at once.
const BUFFER: u32 = 128;
/// The rate the device runs at when it starts with no speakers to ask.
const RATE: u32 = 48_000;
/// How often it looks for speakers while there are none.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// What has happened to the sound since the stream was built, told from any thread.
#[derive(Default)]
struct Health {
    lost: AtomicBool,
    /// Times the sound could not be made in time and broke up.
    dropouts: AtomicU32,
}

pub struct Output {
    pub rate: u32,
    engine: Arc<Mutex<Engine>>,
    health: Arc<Health>,
    stream: Option<cpal::Stream>,
    /// When to look for speakers again.
    next_look: Instant,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// The speakers came or went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speakers {
    Back,
    Lost,
}

impl Output {
    /// Opens the speakers if there are any; the sound starts once there are.
    /// `wake` is called from the sound system's thread when something about them changes.
    pub fn open(wake: Arc<dyn Fn() + Send + Sync>) -> (Remote, Self) {
        let rate = cpal::default_host()
            .default_output_device()
            .and_then(|device| device.default_output_config().ok())
            .map_or(RATE, |config| config.sample_rate());
        let (remote, engine) = engine(rate);
        let mut output = Self {
            rate,
            engine: Arc::new(Mutex::new(engine)),
            health: Arc::default(),
            stream: None,
            next_look: Instant::now(),
            wake,
        };
        output.connect();
        (remote, output)
    }

    /// Whether anything can be heard.
    pub fn sounding(&self) -> bool {
        self.stream.is_some()
    }

    /// Times the sound broke up since the last call.
    pub fn take_dropouts(&self) -> u32 {
        self.health.dropouts.swap(0, Relaxed)
    }

    /// When `check` next wants to run, if the speakers are gone.
    pub fn next_look(&self) -> Option<Instant> {
        self.stream.is_none().then_some(self.next_look)
    }

    /// Lets go of speakers that went away and looks for new ones. Cheap while all is well.
    pub fn check(&mut self) -> Option<Speakers> {
        if self.stream.is_some() && self.health.lost.swap(false, Relaxed) {
            self.stream = None;
            self.engine().quiet();
            self.next_look = Instant::now() + LOOK_AGAIN;
            return Some(Speakers::Lost);
        }
        if self.stream.is_some() || Instant::now() < self.next_look {
            return None;
        }
        // Keeps up with what the app sends, so nothing old plays when sound comes back.
        self.engine().catch_up();
        self.next_look = Instant::now() + LOOK_AGAIN;
        self.connect().then_some(Speakers::Back)
    }

    fn engine(&self) -> std::sync::MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Builds a stream to the speakers there are now; false if there are none.
    fn connect(&mut self) -> bool {
        let Some(device) = cpal::default_host().default_output_device() else {
            return false;
        };
        let Ok(supported) = device.default_output_config() else {
            return false;
        };
        let mut config: StreamConfig = supported.config();
        // The sounds are made at this rate, so the stream must run at it too.
        config.sample_rate = self.rate;
        config.buffer_size = cpal::BufferSize::Fixed(BUFFER);
        let open = |config: StreamConfig| {
            let health = Arc::clone(&self.health);
            let wake = Arc::clone(&self.wake);
            let heard = move |error: cpal::Error| match error.kind() {
                ErrorKind::Xrun => {
                    health.dropouts.fetch_add(1, Relaxed);
                }
                ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => {
                    health.lost.store(true, Relaxed);
                    wake();
                }
                // The system moved the sound to other speakers itself.
                _ => {}
            };
            let fill = fill(Arc::clone(&self.engine), usize::from(config.channels));
            device.build_output_stream(config, fill, heard, None)
        };
        let stream = open(config).or_else(|_| {
            config.buffer_size = cpal::BufferSize::Default;
            open(config)
        });
        let Ok(stream) = stream else { return false };
        if stream.play().is_err() {
            return false;
        }
        self.health.lost.store(false, Relaxed);
        self.stream = Some(stream);
        true
    }
}

fn fill(
    engine: Arc<Mutex<Engine>>,
    channels: usize,
) -> impl FnMut(&mut [f32], &cpal::OutputCallbackInfo) {
    let mut block = vec![Frame::default(); 1024];
    move |output, info| {
        flush_tiny_numbers();
        // Only this stream ever plays the engine, so this never waits. Should it ever
        // be busy, a moment of silence is better than a stall.
        let Ok(mut engine) = engine.try_lock() else {
            output.fill(0.0);
            return;
        };
        let stamp = info.timestamp();
        let wait = stamp.playback.saturating_duration_since(stamp.callback);
        let frames = wait.as_secs_f64() * f64::from(engine.rate());
        // What is heard is late by the way to the speakers and by what the limiter hears ahead.
        let late = frames as u32 + engine.latency() as u32;
        engine.status().latency.store(late, Relaxed);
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
