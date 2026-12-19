//! The sound of the device: pads, voices and the running sequence.
//!
//! `Engine::process` runs on the audio thread. It never locks, allocates or
//! frees: commands come in through a ring, and everything it is done with goes
//! back through another one to be freed elsewhere. Blocks are split where
//! events fall, so every hit starts on its exact frame.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};

use rtrb::{Consumer, Producer, RingBuffer};

use super::master::{Chain, Echo, Limiter, Master};
use crate::project::model::{LayerPick, PADS, PadMode, Shape};

pub type Frame = [f32; 2];

const VOICES: usize = 64;
/// Room for voices that were made to give way, while they fade.
const GIVING_WAY: usize = 16;
/// Seconds a cut-off voice takes to fade, so it never clicks.
const RELEASE: f32 = 0.008;
const COMMANDS: usize = 1024;
/// Hits waiting in the fast lane.
const FAST: usize = 256;
/// Notes held at once that the arpeggio walks through.
const NOTES: usize = 32;
const TOUCHES: usize = 12;
/// Frames rendered at a time, so the echo's input needs no growing.
const BUS: usize = 2048;
/// The kit holds two more pads than you can reach: the metronome's.
pub const CLICK: u8 = PADS as u8;
pub const CLICK_ACCENT: u8 = CLICK + 1;
const KIT: usize = PADS + 2;
/// What a preview plays on, apart from every pad.
const PREVIEW: u8 = u8::MAX;

/// A finished piece of audio, already stretched, faded and at the output's rate, and,
/// for a sound that may be played higher, softer copies of it to play higher from.
pub struct Clip(pub Vec<Frame>, pub Vec<Vec<Frame>>);

impl Clip {
    /// A clip that is only ever played at its own pitch, or is fine to sound harsh higher up.
    pub fn new(frames: Vec<Frame>) -> Self {
        Self(frames, Vec::new())
    }
}

/// How much faster each copy in a clip's second list is than the one before:
/// half an octave, so no copy is ever played more than that faster.
pub const HIGHER: f64 = std::f64::consts::SQRT_2;

#[derive(Clone)]
pub struct KitLayer {
    pub clip: Arc<Clip>,
    pub velocity: (u8, u8),
    pub gain: f32,
}

#[derive(Clone)]
pub struct KitPad {
    pub layers: Vec<KitLayer>,
    pub pick: LayerPick,
    pub mode: PadMode,
    pub choke: Option<u8>,
    /// Played by hand while the sequence runs, it waits for the next beat.
    pub snap: bool,
    /// Hit again, it rings on under the new hit instead of making way for it.
    pub ring: bool,
    /// How much softer a soft hit is, 0 to 1.
    pub dynamics: f32,
    pub level: f32,
    pub pan: f32,
    pub send: f32,
}

impl Default for KitPad {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            pick: LayerPick::default(),
            mode: PadMode::default(),
            choke: None,
            snap: false,
            ring: false,
            dynamics: 1.0,
            level: 1.0,
            pan: 0.0,
            send: 0.0,
        }
    }
}

/// Every pad as the engine plays it.
pub struct Kit(pub Vec<Option<KitPad>>);

/// Level and pan for a hit played by hand rather than from a track.
const LIVE: (f32, f32) = (1.0, 0.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Frames from the start of the pattern.
    pub frame: u64,
    pub pad: u8,
    pub velocity: u8,
    /// Semitones away from the pad's own pitch.
    pub tune: i8,
    /// Frames until it is let go; only pads that are held care.
    pub length: u64,
    /// Silent until the clock gets here, so a hit just played live is not heard twice.
    pub after: u64,
    /// Percent.
    pub chance: u8,
    /// The level of the track it comes from, 0 to 1.
    pub gain: f32,
    /// The track's pan, added to the pad's own: -1 left to 1 right.
    pub pan: f32,
    pub shape: Shape,
}

/// One sequence laid out in frames, its hits in order.
pub struct Pattern {
    pub hits: Vec<Hit>,
    pub length: u64,
    /// Frames in a beat, or 0 if the beat is not even. A new tempo keeps the place in
    /// the music, not in time, so a beat followed from outside never jumps.
    pub beat: f64,
}

pub enum Command {
    Kit(Arc<Kit>),
    /// Shapes the next hit sent, and that pad's repeats while it is held; any hit
    /// sent without one plays plain.
    Shape(Shape),
    Pattern(Arc<Pattern>),
    Hit {
        pad: u8,
        velocity: u8,
        tune: i8,
    },
    /// Lets go of one note of a pad.
    Release {
        pad: u8,
        tune: i8,
    },
    Play,
    /// Clicks `beats` beats `every` so many frames apart, the first one accented each `bar`
    /// beats, then plays from the start.
    CountIn {
        beats: u32,
        every: u64,
        bar: u32,
    },
    Stop,
    /// Cuts every voice, and the sequence with them.
    Silence,
    Volume(f32),
    /// Held pads play again on a grid; `every` 0 turns it off.
    Repeat(Repeat),
    /// Repeat plays the held notes one after another instead of together, in this order.
    Arp(Arp),
    /// Plays something once, whatever the pads do.
    Preview(Arc<Clip>),
    /// A sound of the device itself: heard, but never part of the music.
    Touch(Arc<Clip>),
    Master(Master),
    /// Passes everything played on to the app.
    Listen(bool),
    /// Frames between the shared echo's repeats.
    EchoTime(usize),
}

/// How held pads repeat: every so many frames, swung like the sequence.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Repeat {
    /// Frames between repeats; 0 is off.
    pub every: f64,
    /// Frames in two sixteenths, the pair swing works on.
    pub pair: f64,
    /// Where the second sixteenth of a pair falls, 0.5 for straight.
    pub swing: f64,
}

impl Repeat {
    /// Straight, with no swing.
    pub fn straight(every: f64) -> Self {
        Self {
            every,
            pair: 0.0,
            swing: 0.5,
        }
    }

    fn swings(&self) -> bool {
        self.pair >= 1.0 && (self.swing - 0.5).abs() > 1e-3 && self.swing > 0.0 && self.swing < 1.0
    }

    /// Where a straight frame sounds once swung: every second sixteenth comes later.
    fn swung(&self, straight: f64) -> f64 {
        if !self.swings() {
            return straight;
        }
        let into = straight.rem_euclid(self.pair) / self.pair;
        let moved = if into < 0.5 {
            into * 2.0 * self.swing
        } else {
            self.swing + (into - 0.5) * 2.0 * (1.0 - self.swing)
        };
        straight - straight.rem_euclid(self.pair) + moved * self.pair
    }

    /// The straight frame that sounds at a swung one.
    fn unswung(&self, swung: f64) -> f64 {
        if !self.swings() {
            return swung;
        }
        let into = swung.rem_euclid(self.pair) / self.pair;
        let moved = if into < self.swing {
            into / (2.0 * self.swing)
        } else {
            0.5 + (into - self.swing) / (2.0 * (1.0 - self.swing))
        };
        swung - swung.rem_euclid(self.pair) + moved * self.pair
    }

    /// Whether a repeat falls on frame `now`, and the frames to the next one after it.
    fn due(&self, now: u64) -> (bool, usize) {
        let at = |step: f64| self.swung(step * self.every).round() as u64;
        let mut step = (self.unswung(now as f64) / self.every).floor();
        while at(step) < now {
            step += 1.0;
        }
        if at(step) == now {
            (true, (at(step + 1.0) - now).max(1) as usize)
        } else {
            (false, (at(step) - now).max(1) as usize)
        }
    }
}

/// A hit as it was really played, for recording and for the lights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Report {
    Hit {
        pad: u8,
        velocity: u8,
        tune: i8,
        /// Played by hand, not by the sequence.
        live: bool,
        position: u64,
        clock: u64,
        shape: Shape,
    },
    Release {
        pad: u8,
        tune: i8,
        clock: u64,
    },
}

/// What the engine is doing right now, readable from anywhere.
pub struct Status {
    pub playing: AtomicBool,
    /// Frames into the pattern.
    pub position: AtomicU64,
    /// Frames since Play, or since the start.
    pub clock: AtomicU64,
    pub voices: AtomicU32,
    /// The shared echo still has something to say.
    pub ringing: AtomicBool,
    /// Frames between the engine playing something and the speakers sounding it.
    pub latency: AtomicU32,
    /// For the device's lights.
    peaks: [AtomicU32; 2],
    /// For the screen's meters, which read on their own clock.
    out_peaks: [AtomicU32; 2],
    /// The loudest each pad has been, after its level and pan.
    pad_peaks: [AtomicU32; PADS],
}

impl Default for Status {
    fn default() -> Self {
        Self {
            playing: AtomicBool::new(false),
            position: AtomicU64::new(0),
            clock: AtomicU64::new(0),
            voices: AtomicU32::new(0),
            ringing: AtomicBool::new(false),
            latency: AtomicU32::new(0),
            peaks: Default::default(),
            out_peaks: Default::default(),
            pad_peaks: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }
}

/// Raises a shared peak to `peak` if it is louder.
fn raise(shared: &AtomicU32, peak: f32) {
    if peak > f32::from_bits(shared.load(Relaxed)) {
        shared.store(peak.to_bits(), Relaxed);
    }
}

impl Status {
    /// The loudest sample on each side since the last call.
    pub fn take_peaks(&self) -> [f32; 2] {
        [0, 1].map(|side: usize| f32::from_bits(self.peaks[side].swap(0, Relaxed)))
    }

    /// The loudest sample on each side, and from each pad, since the last call.
    pub fn take_meters(&self) -> ([f32; 2], [f32; PADS]) {
        let take = |shared: &AtomicU32| f32::from_bits(shared.swap(0, Relaxed));
        (
            [0, 1].map(|side: usize| take(&self.out_peaks[side])),
            std::array::from_fn(|pad| take(&self.pad_peaks[pad])),
        )
    }
}

enum Trash {
    Kit(#[allow(dead_code)] Arc<Kit>),
    Pattern(#[allow(dead_code)] Arc<Pattern>),
    Clip(#[allow(dead_code)] Arc<Clip>),
}

struct Voice {
    clip: Arc<Clip>,
    pad: u8,
    tune: i8,
    position: f64,
    /// Frames of the clip per frame of output.
    step: f64,
    /// Which copy it plays: 0 the clip itself, 1 on the softer ones from the second list.
    level: usize,
    gain: Frame,
    send: f32,
    looped: bool,
    held: bool,
    /// Frames until it lets go by itself.
    release_in: Option<u64>,
    /// 1 while it sounds; falls to 0 once let go.
    fade: f32,
    fading: bool,
    /// The loudest it has been since the meters last looked.
    peak: f32,
    /// Its own low-pass, as 16 Levels set it: how far it reaches, or 0 when open.
    tone: f32,
    low: Frame,
    band: Frame,
}

pub struct Engine {
    rate: f32,
    commands: Consumer<Command>,
    /// Hits sent straight from MIDI, never waiting on the window.
    fast: Consumer<Command>,
    trash: Producer<Trash>,
    reports: Producer<Report>,
    status: Arc<Status>,
    kit: Arc<Kit>,
    pattern: Arc<Pattern>,
    voices: Vec<Voice>,
    cycle: [u8; KIT],
    playing: bool,
    position: u64,
    next_hit: usize,
    clock: u64,
    repeat: Repeat,
    repeat_from: u64,
    /// While counting in: frames into it, how long it is, frames between clicks, and beats
    /// in a bar, whose first is accented.
    count_in: (u64, u64, u64, u32),
    luck: u32,
    touches: Vec<(Arc<Clip>, usize)>,
    master: Chain,
    limiter: Limiter,
    /// What the pads send to the echo, and the echo itself.
    bus: Vec<Frame>,
    echo: Echo,
    listening: bool,
    heard: Producer<Frame>,
    /// Velocity and tuning of every pad held down; velocity 0 is up.
    held: [(u8, i8); PADS],
    /// How each pad's hits played by hand are shaped, while it is held.
    shapes: [Shape; PADS],
    /// The shape the next hit sent takes.
    next_shape: Shape,
    /// Every note held down, as pad, velocity and tuning, lowest first.
    notes: Vec<(u8, u8, i8)>,
    arp: Arp,
    /// The note the arpeggio played last, and whether it is on its way down.
    arp_last: Option<(u8, i8)>,
    arp_falling: bool,
    /// Hits of pads that wait for the beat: pad, velocity, tuning, and whether
    /// they were let go before it came.
    waiting: Vec<(u8, u8, i8, bool)>,
    volume: f32,
    target_volume: f32,
}

/// Which way the arpeggio walks through the notes held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arp {
    /// Held notes repeat together.
    #[default]
    Off,
    Up,
    Down,
    /// Up to the top, then back down.
    UpDown,
    Random,
}

/// The app's end of the engine.
pub struct Remote {
    commands: Producer<Command>,
    fast: Option<Producer<Command>>,
    trash: Consumer<Trash>,
    reports: Consumer<Report>,
    heard: Consumer<Frame>,
    pub status: Arc<Status>,
}

impl Remote {
    /// False if the engine has stopped taking commands.
    pub fn send(&mut self, command: Command) -> bool {
        self.clean();
        self.commands.push(command).is_ok()
    }

    /// A second way in, for one other thread to send hits by: MIDI notes go straight in
    /// this way, instead of waiting for the window to finish drawing. Given out once.
    pub fn fast_lane(&mut self) -> Option<Producer<Command>> {
        self.fast.take()
    }

    /// The next thing that was played.
    pub fn report(&mut self) -> Option<Report> {
        self.reports.pop().ok()
    }

    /// What the device played since the last call, while it is listened to.
    pub fn heard(&mut self) -> Vec<Frame> {
        // Only what is there now: a source that keeps up would keep this loop going forever.
        let ready = self.heard.slots();
        (0..ready).filter_map(|_| self.heard.pop().ok()).collect()
    }

    /// Frees what the engine is done with.
    pub fn clean(&mut self) {
        while self.trash.pop().is_ok() {}
    }
}

pub fn engine(rate: u32) -> (Remote, Engine) {
    // Worked out here, so the first note played between frames never waits for it.
    LazyLock::force(&WEIGHTS);
    let (commands, incoming) = RingBuffer::new(COMMANDS);
    let (fast_in, fast) = RingBuffer::new(FAST);
    let (outgoing, trash) = RingBuffer::new(COMMANDS * 4);
    let (played, reports) = RingBuffer::new(COMMANDS * 4);
    let (heard, ears) = RingBuffer::new(rate as usize * 2);
    let status = Arc::new(Status::default());
    let engine = Engine {
        rate: rate as f32,
        commands: incoming,
        fast,
        trash: outgoing,
        reports: played,
        status: Arc::clone(&status),
        kit: Arc::new(Kit(Vec::new())),
        pattern: Arc::new(Pattern {
            hits: Vec::new(),
            length: u64::from(rate),
            beat: 0.0,
        }),
        voices: Vec::with_capacity(VOICES + GIVING_WAY),
        cycle: [0; KIT],
        playing: false,
        position: 0,
        next_hit: 0,
        clock: 0,
        repeat: Repeat::default(),
        repeat_from: 0,
        count_in: (0, 0, 1, 4),
        luck: 1,
        touches: Vec::with_capacity(TOUCHES),
        master: Chain::new(rate as f32),
        limiter: Limiter::new(rate as f32),
        bus: vec![[0.0; 2]; BUS],
        echo: Echo::new(rate as f32),
        listening: false,
        heard,
        held: [(0, 0); PADS],
        shapes: [Shape::default(); PADS],
        next_shape: Shape::default(),
        notes: Vec::with_capacity(NOTES),
        arp: Arp::Off,
        arp_last: None,
        arp_falling: false,
        waiting: Vec::with_capacity(NOTES),
        volume: 1.0,
        target_volume: 1.0,
    };
    (
        Remote {
            commands,
            fast: Some(fast_in),
            trash,
            reports,
            heard: ears,
            status,
        },
        engine,
    )
}

impl Engine {
    pub fn process(&mut self, output: &mut [Frame]) {
        output.fill([0.0; 2]);
        // Leaves commands waiting rather than risk freeing memory here.
        while self.trash.slots() > VOICES + GIVING_WAY {
            let Ok(command) = self.commands.pop() else {
                break;
            };
            self.apply(command);
        }
        while self.trash.slots() > VOICES + GIVING_WAY {
            let Ok(command) = self.fast.pop() else {
                break;
            };
            self.apply(command);
        }
        let mut done = 0;
        while done < output.len() {
            let mut block = (output.len() - done).min(self.repeat_held());
            if self.playing && self.count_in.0 < self.count_in.1 {
                block = block.min(self.count());
                self.render(&mut output[done..done + block]);
                done += block;
                self.clock += block as u64;
                self.count_in.0 += block as u64;
                continue;
            }
            if self.playing {
                block = block.min(self.start_due_hits());
                block = block.min(self.start_waiting());
            }
            self.render(&mut output[done..done + block]);
            done += block;
            self.clock += block as u64;
            if self.playing {
                self.position += block as u64;
            }
        }
        self.master.process(output);
        self.limiter.process(output);
        if self.listening {
            for frame in &*output {
                let _ = self.heard.push(frame.map(soft_clip));
            }
        }
        let glide = 1.0 - (-1.0 / (0.015 * self.rate)).exp();
        let mut peaks = [0.0f32; 2];
        for frame in &mut *output {
            self.volume += (self.target_volume - self.volume) * glide;
            for (sample, peak) in frame.iter_mut().zip(&mut peaks) {
                *sample = soft_clip(*sample * self.volume);
                *peak = peak.max(sample.abs());
            }
        }
        self.touch(output);
        for (side, peak) in peaks.into_iter().enumerate() {
            raise(&self.status.peaks[side], peak);
            raise(&self.status.out_peaks[side], peak);
        }
        for voice in &mut self.voices {
            if let Some(shared) = self.status.pad_peaks.get(usize::from(voice.pad)) {
                raise(shared, voice.peak);
            }
            voice.peak = 0.0;
        }
        self.status.playing.store(self.playing, Relaxed);
        self.status.position.store(self.position, Relaxed);
        self.status.clock.store(self.clock, Relaxed);
        self.status.voices.store(self.voices.len() as u32, Relaxed);
        self.status.ringing.store(self.echo.ringing(), Relaxed);
    }

    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// How many frames late everything comes out: the limiter hears that far ahead.
    pub fn latency(&self) -> usize {
        self.limiter.latency()
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Lets every sound go at once, while nothing can be heard anyway.
    pub fn quiet(&mut self) {
        while let Some(voice) = self.voices.pop() {
            self.discard(Trash::Clip(voice.clip));
        }
        while let Some((clip, _)) = self.touches.pop() {
            self.discard(Trash::Clip(clip));
        }
        self.limiter.clear();
        self.status.voices.store(0, Relaxed);
    }

    /// Takes in everything sent while nothing could be heard, without playing any of it.
    pub fn catch_up(&mut self) {
        // Hits are dropped, but a let-go still counts: nothing stays held.
        while let Ok(command) = self.fast.pop() {
            if matches!(command, Command::Release { .. }) {
                self.apply(command);
            }
        }
        while self.trash.slots() > VOICES + GIVING_WAY {
            let Ok(command) = self.commands.pop() else {
                break;
            };
            match command {
                Command::Hit { .. } => {}
                Command::Preview(clip) | Command::Touch(clip) => self.discard(Trash::Clip(clip)),
                other => self.apply(other),
            }
        }
    }

    fn touch(&mut self, output: &mut [Frame]) {
        if self.touches.is_empty() {
            return;
        }
        let mut index = 0;
        while index < self.touches.len() {
            let (clip, at) = &mut self.touches[index];
            for (out, frame) in output.iter_mut().zip(&clip.0[*at..]) {
                *out = [out[0] + frame[0], out[1] + frame[1]];
            }
            *at = (*at + output.len()).min(clip.0.len());
            if *at < clip.0.len() {
                index += 1;
            } else {
                let (clip, _) = self.touches.remove(index);
                self.discard(Trash::Clip(clip));
            }
        }
        // Over music already at full level a click must not break up.
        for out in output.iter_mut() {
            *out = [soft_clip(out[0]), soft_clip(out[1])];
        }
    }

    /// Plays held pads again if it is time; returns the frames until it next is.
    fn repeat_held(&mut self) -> usize {
        // During a count-in the sequence hasn't started, so there is no grid to repeat on.
        let counting = self.playing && self.count_in.0 < self.count_in.1;
        if self.repeat.every < 1.0 || self.notes.is_empty() || counting {
            return usize::MAX;
        }
        let now = if self.playing {
            self.position % self.pattern.length.max(1)
        } else {
            self.clock - self.repeat_from.min(self.clock)
        };
        // Free of the sequence, a straight grid from the first press.
        let (due, wait) = if self.playing {
            self.repeat.due(now)
        } else {
            Repeat::straight(self.repeat.every).due(now)
        };
        if due && self.arp != Arp::Off {
            let next = self.arp_next();
            let (pad, velocity, tune) = self.notes.get(next).copied().unwrap_or(self.notes[0]);
            self.arp_last = Some((pad, tune));
            self.hit(pad, velocity, tune, None, LIVE, self.shape_of(pad));
        } else if due {
            for pad in 0..PADS {
                let (velocity, tune) = self.held[pad];
                if velocity > 0 {
                    self.hit(pad as u8, velocity, tune, None, LIVE, self.shapes[pad]);
                }
            }
        }
        wait
    }

    /// Clicks the count-in when a click is due; returns the frames until the next one,
    /// or until the sequence starts after the last.
    fn count(&mut self) -> usize {
        let (into, length, every, bar) = self.count_in;
        let every = every.max(1);
        if into.is_multiple_of(every) {
            let beat = into / every;
            let pad = if beat.is_multiple_of(u64::from(bar.max(1))) {
                CLICK_ACCENT
            } else {
                CLICK
            };
            self.hit(pad, 127, 0, Some(1), LIVE, Shape::default());
        }
        let to_click = every - into % every;
        to_click.min(length - into).max(1) as usize
    }

    /// Starts the hits waiting for the beat once it comes; returns the frames until it does.
    fn start_waiting(&mut self) -> usize {
        let beat = self.pattern.beat;
        if self.waiting.is_empty() || beat < 1.0 {
            return usize::MAX;
        }
        let into = self.position as f64 % beat;
        if into >= 1.0 {
            return ((beat - into).ceil() as usize).max(1);
        }
        let short = (beat / 4.0) as u64;
        while let Some((pad, velocity, tune, let_go)) = self.waiting.pop() {
            self.hit(pad, velocity, tune, None, LIVE, self.shape_of(pad));
            // Let go before the beat: a held pad still sounds, for a sixteenth.
            if let_go {
                for voice in &mut self.voices {
                    if voice.pad == pad && voice.tune == tune && voice.held && !voice.fading {
                        voice.release_in = Some(short);
                    }
                }
            }
        }
        beat.ceil() as usize
    }

    /// Starts everything that falls on this very frame; returns the frames until the next event.
    fn start_due_hits(&mut self) -> usize {
        if self.position >= self.pattern.length {
            self.position = 0;
            self.next_hit = 0;
        }
        while let Some(&hit) = self.pattern.hits.get(self.next_hit) {
            if hit.frame > self.position {
                return (hit.frame.min(self.pattern.length) - self.position).max(1) as usize;
            }
            self.next_hit += 1;
            if self.clock >= hit.after && self.lucky(hit.chance) {
                self.hit(
                    hit.pad,
                    hit.velocity,
                    hit.tune,
                    Some(hit.length),
                    (hit.gain, hit.pan),
                    hit.shape,
                );
            }
        }
        (self.pattern.length - self.position).max(1) as usize
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Kit(kit) => {
                // A pad muted (or soloed away) goes quiet now, not when its sound ends.
                for voice in &mut self.voices {
                    let pad = kit.0.get(usize::from(voice.pad)).and_then(Option::as_ref);
                    voice.fading |= pad.is_some_and(|pad| pad.level <= 0.0);
                }
                let old = std::mem::replace(&mut self.kit, kit);
                self.discard(Trash::Kit(old));
            }
            Command::Pattern(pattern) => {
                let (old_beat, new_beat) = (self.pattern.beat, pattern.beat);
                let old = std::mem::replace(&mut self.pattern, pattern);
                self.discard(Trash::Pattern(old));
                if old_beat > 0.0 && new_beat > 0.0 && old_beat != new_beat {
                    self.position = (self.position as f64 * new_beat / old_beat).round() as u64;
                }
                // Carries on in time; nothing already played plays twice.
                self.position %= self.pattern.length.max(1);
                let position = self.position;
                self.next_hit = self
                    .pattern
                    .hits
                    .partition_point(|hit| hit.frame < position);
            }
            Command::Hit {
                pad,
                velocity,
                tune,
            } => {
                if self.notes.is_empty() {
                    self.repeat_from = self.clock;
                    self.arp_last = None;
                }
                if let Some(held) = self.held.get_mut(usize::from(pad)) {
                    *held = (velocity, tune);
                }
                let shape = std::mem::take(&mut self.next_shape);
                if let Some(kept) = self.shapes.get_mut(usize::from(pad)) {
                    *kept = shape;
                }
                self.notes.retain(|note| (note.0, note.2) != (pad, tune));
                if self.notes.len() < NOTES {
                    let at = self
                        .notes
                        .partition_point(|note| (note.0, note.2) < (pad, tune));
                    self.notes.insert(at, (pad, velocity, tune));
                }
                let snap = self
                    .kit
                    .0
                    .get(usize::from(pad))
                    .and_then(Option::as_ref)
                    .is_some_and(|sound| sound.snap);
                if self.repeat.every < 1.0 && snap && self.playing && self.pattern.beat >= 1.0 {
                    self.waiting.retain(|one| (one.0, one.2) != (pad, tune));
                    if self.waiting.len() < NOTES {
                        self.waiting.push((pad, velocity, tune, false));
                    }
                } else if self.repeat.every < 1.0 {
                    self.hit(pad, velocity, tune, None, LIVE, shape);
                }
            }
            Command::Release { pad, tune } => {
                for one in &mut self.waiting {
                    one.3 |= (one.0, one.2) == (pad, tune);
                }
                self.notes.retain(|note| (note.0, note.2) != (pad, tune));
                let still = self.notes.iter().find(|note| note.0 == pad);
                if let Some(held) = self.held.get_mut(usize::from(pad)) {
                    *held = still.map_or((0, 0), |note| (note.1, note.2));
                }
                let clock = self.clock;
                let _ = self.reports.push(Report::Release { pad, tune, clock });
                for voice in &mut self.voices {
                    if voice.pad == pad && voice.tune == tune && voice.held {
                        voice.fading = true;
                    }
                }
            }
            Command::Play => {
                self.playing = true;
                self.position = 0;
                self.next_hit = 0;
                self.clock = 0;
                self.repeat_from = 0;
                self.count_in = (0, 0, 1, 4);
            }
            Command::CountIn { beats, every, bar } => {
                self.apply(Command::Play);
                self.count_in = (0, u64::from(beats) * every, every.max(1), bar);
            }
            Command::Stop => {
                self.playing = false;
                self.waiting.clear();
                for voice in &mut self.voices {
                    voice.fading |= voice.looped || voice.held;
                }
            }
            Command::Touch(clip) => {
                if self.touches.len() < TOUCHES {
                    self.touches.push((clip, 0));
                } else {
                    self.discard(Trash::Clip(clip));
                }
            }
            Command::Master(master) => self.master.set(master),
            Command::Listen(on) => self.listening = on,
            Command::EchoTime(frames) => self.echo.set_delay(frames),
            Command::Repeat(repeat) => self.repeat = repeat,
            Command::Arp(way) => self.arp = way,
            Command::Preview(clip) => {
                for voice in &mut self.voices {
                    voice.fading |= voice.pad == PREVIEW;
                }
                self.make_room();
                self.voices.push(Voice {
                    clip,
                    pad: PREVIEW,
                    tune: 0,
                    position: 0.0,
                    step: 1.0,
                    level: 0,
                    gain: [0.9; 2],
                    send: 0.0,
                    looped: false,
                    held: false,
                    release_in: None,
                    fade: 1.0,
                    fading: false,
                    peak: 0.0,
                    tone: 0.0,
                    low: [0.0; 2],
                    band: [0.0; 2],
                });
            }
            Command::Silence => {
                self.playing = false;
                self.waiting.clear();
                self.voices.iter_mut().for_each(|voice| voice.fading = true);
            }
            Command::Volume(volume) => self.target_volume = volume,
            Command::Shape(shape) => self.next_shape = shape,
        }
    }

    /// How a pad's hits played by hand are shaped right now.
    fn shape_of(&self, pad: u8) -> Shape {
        self.shapes
            .get(usize::from(pad))
            .copied()
            .unwrap_or_default()
    }

    /// `track` is the level and pan of the track a sequenced hit comes from.
    fn hit(
        &mut self,
        pad: u8,
        velocity: u8,
        tune: i8,
        length: Option<u64>,
        track: (f32, f32),
        shape: Shape,
    ) {
        let kit = Arc::clone(&self.kit);
        if let Some(Some(sound)) = kit.0.get(usize::from(pad)) {
            self.start(pad, sound, velocity, tune, length, (track, shape));
        }
        if usize::from(pad) < PADS {
            let _ = self.reports.push(Report::Hit {
                pad,
                velocity,
                tune,
                live: length.is_none(),
                position: self.position,
                clock: self.clock,
                shape,
            });
        }
        // `self.kit` still holds the kit, so this drop never frees it here.
        drop(kit);
    }

    fn start(
        &mut self,
        pad: u8,
        sound: &KitPad,
        velocity: u8,
        tune: i8,
        length: Option<u64>,
        ((track_level, track_pan), shape): ((f32, f32), Shape),
    ) {
        let mut was_looping = false;
        for voice in &mut self.voices {
            if voice.pad == pad {
                // Different notes of one pad sound together, as a chord.
                // A loop always makes way, so a second press can stop it.
                if voice.tune == tune && (voice.looped || !sound.ring) {
                    was_looping |= voice.looped && !voice.fading;
                    voice.fading = true;
                }
            } else if let Some(group) = sound.choke {
                let other = self
                    .kit
                    .0
                    .get(usize::from(voice.pad))
                    .and_then(Option::as_ref);
                voice.fading |= other.is_some_and(|other| other.choke == Some(group));
            }
        }
        // A second press on a running loop stops it; the sequence only ever starts one.
        if was_looping && length.is_none() {
            return;
        }
        // Layers may have gone since the last hit; the turn stays among those left.
        let turn = usize::from(self.cycle[usize::from(pad)]) % sound.layers.len().max(1);
        self.cycle[usize::from(pad)] = ((turn + 1) % sound.layers.len().max(1)) as u8;
        // Equal power, so a sound keeps its loudness as it moves across.
        let angle = ((sound.pan + track_pan).clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
        for (index, layer) in sound.layers.iter().enumerate() {
            let chosen = match sound.pick {
                LayerPick::Velocity => (layer.velocity.0..=layer.velocity.1).contains(&velocity),
                LayerPick::Cycle => index == turn,
            };
            if !chosen || layer.clip.0.is_empty() {
                continue;
            }
            self.make_room();
            let soft = 1.0 - f32::from(velocity) / 127.0;
            let level = sound.level * track_level * layer.gain * (1.0 - sound.dynamics * soft);
            let side = |share: f32| level * share * std::f32::consts::SQRT_2;
            let looped = sound.mode == PadMode::Loop;
            let (copy, step) = higher(&layer.clip, (f64::from(tune) / 12.0).exp2(), looped);
            let mut release_in = length.filter(|_| sound.mode == PadMode::Hold);
            if shape.length < 1.0 && !looped {
                // Of what is left to play: the copy's frames, at the speed it plays them.
                let frames = match copy {
                    0 => layer.clip.0.len(),
                    copy => layer.clip.1[copy - 1].len(),
                };
                let gate = (frames as f64 / step * f64::from(shape.length.max(0.0))) as u64;
                release_in = Some(release_in.map_or(gate, |held| held.min(gate)));
            }
            self.voices.push(Voice {
                clip: Arc::clone(&layer.clip),
                pad,
                tune,
                position: 0.0,
                step,
                level: copy,
                gain: [side(angle.cos()), side(angle.sin())],
                send: sound.send,
                looped,
                held: sound.mode == PadMode::Hold,
                release_in,
                fade: 1.0,
                fading: false,
                peak: 0.0,
                tone: tone(shape.filter, self.rate),
                low: [0.0; 2],
                band: [0.0; 2],
            });
        }
    }

    /// Which held note the arpeggio plays next.
    fn arp_next(&mut self) -> usize {
        let count = self.notes.len();
        let Some(last) = self.arp_last else {
            self.arp_falling = false;
            return if self.arp == Arp::Down { count - 1 } else { 0 };
        };
        // The first note above the last one, and how many lie below it.
        let above = self.notes.partition_point(|note| (note.0, note.2) <= last);
        let below = self.notes.partition_point(|note| (note.0, note.2) < last);
        let up = |falling: &mut bool| {
            if above < count {
                above
            } else {
                *falling = true;
                below.saturating_sub(1)
            }
        };
        match self.arp {
            Arp::Down if below > 0 => below - 1,
            Arp::Down => count - 1,
            Arp::UpDown if self.arp_falling && below > 0 => below - 1,
            Arp::UpDown if self.arp_falling => {
                self.arp_falling = false;
                above.min(count - 1)
            }
            Arp::UpDown => up(&mut self.arp_falling),
            Arp::Random => {
                self.lucky(0);
                self.luck as usize % count
            }
            _ if above < count => above,
            _ => 0,
        }
    }

    fn lucky(&mut self, chance: u8) -> bool {
        self.luck ^= self.luck << 13;
        self.luck ^= self.luck >> 17;
        self.luck ^= self.luck << 5;
        self.luck % 100 < u32::from(chance)
    }

    /// Once every voice is busy, the oldest one still sounding fades away to make room,
    /// so it never stops with a click. Only if even the room for fading voices is full
    /// does the one closest to silence stop at once.
    fn make_room(&mut self) {
        let sounding = self.voices.iter().filter(|voice| !voice.fading).count();
        if sounding >= VOICES
            && let Some(old) = self.voices.iter_mut().find(|voice| !voice.fading)
        {
            old.fading = true;
        }
        if self.voices.len() >= VOICES + GIVING_WAY {
            let quietest = (0..self.voices.len())
                .min_by(|&a, &b| self.voices[a].fade.total_cmp(&self.voices[b].fade))
                .unwrap_or(0);
            let old = self.voices.remove(quietest);
            self.discard(Trash::Clip(old.clip));
        }
    }

    fn render(&mut self, output: &mut [Frame]) {
        let fall = 1.0 / (RELEASE * self.rate);
        for chunk in output.chunks_mut(BUS) {
            let bus = &mut self.bus[..chunk.len()];
            bus.fill([0.0; 2]);
            let mut index = 0;
            while index < self.voices.len() {
                if self.voices[index].render(chunk, &mut self.bus[..chunk.len()], fall) {
                    index += 1;
                } else {
                    let voice = self.voices.remove(index);
                    self.discard(Trash::Clip(voice.clip));
                }
            }
            self.echo.process(&self.bus[..chunk.len()], chunk);
        }
    }

    fn discard(&mut self, trash: Trash) {
        if let Err(rtrb::PushError::Full(trash)) = self.trash.push(trash) {
            // Never freed here: a leak is inaudible, a pause is not.
            std::mem::forget(trash);
        }
    }
}

/// How many frames around its place a voice weighs together when it reads between frames.
const TAPS: usize = 16;
/// How many of them lie before the place it reads.
const BEFORE: usize = TAPS / 2 - 1;
/// How many places between two frames have their weights worked out ahead; a place between
/// two of those blends its neighbours.
const PHASES: usize = 256;
/// How sharply the weights die away to the sides: this much keeps false tones about 90 dB
/// under the sound while everything the copies hold comes through at its full level.
const TAPER: f64 = 9.0;

/// The weights for reading between frames, worked out once before any sound plays, so a
/// bright sound played higher or lower stays as clean as it is at its own pitch.
static WEIGHTS: LazyLock<Vec<[f32; TAPS]>> = LazyLock::new(weights);

/// One row for each place between two frames, from on the first to on the second.
fn weights() -> Vec<[f32; TAPS]> {
    // How much a frame this far from the centre counts, 1 at the centre and falling to the edge.
    let bell = |x: f64| {
        let mut sum = 1.0;
        let mut term = 1.0;
        for k in 1..40 {
            term *= (x / (2.0 * f64::from(k))).powi(2);
            sum += term;
        }
        sum
    };
    let half = (TAPS / 2) as f64;
    (0..=PHASES)
        .map(|phase| {
            let between = phase as f64 / PHASES as f64;
            let row: [f64; TAPS] = std::array::from_fn(|tap| {
                let away = tap as f64 - BEFORE as f64 - between;
                let turn = away * std::f64::consts::PI;
                let wave = if turn == 0.0 { 1.0 } else { turn.sin() / turn };
                let edge = (1.0 - (away / half).powi(2)).max(0.0).sqrt();
                wave * bell(TAPER * edge) / bell(TAPER)
            });
            // Each row adds up to one, so a steady level stays exactly where it is.
            let sum: f64 = row.iter().sum();
            row.map(|weight| (weight / sum) as f32)
        })
        .collect()
}

/// Which copy of the clip to play `step` times faster, and how much faster to play it:
/// above its own pitch, the copy that leaves nothing too high to be played back.
/// A loop always plays the clip itself, so it keeps its exact length.
fn higher(clip: &Clip, step: f64, looped: bool) -> (usize, f64) {
    if step <= 1.0 + 1e-6 || looped || clip.1.is_empty() {
        return (0, step);
    }
    let copy = ((step.log2() * 2.0).floor() as usize + 1).min(clip.1.len());
    (copy, step / HIGHER.powi(copy as i32 - 1))
}

impl Voice {
    fn frames(&self) -> &[Frame] {
        match self.level {
            0 => &self.clip.0,
            copy => &self.clip.1[copy - 1],
        }
    }

    /// False once it has nothing left to play.
    fn render(&mut self, output: &mut [Frame], bus: &mut [Frame], fall: f32) -> bool {
        let weights: &[[f32; TAPS]] = &WEIGHTS;
        for (frame, send) in output.iter_mut().zip(bus) {
            let length = self.frames().len() as f64;
            if self.position >= length {
                if !self.looped || length == 0.0 {
                    return false;
                }
                // A loop shorter than one step wraps more than once.
                self.position %= length;
            }
            if let Some(left) = &mut self.release_in {
                self.fading |= *left == 0;
                *left = left.saturating_sub(1);
            }
            if self.fading {
                self.fade -= fall;
                if self.fade <= 0.0 {
                    return false;
                }
            }
            let mut source = self.source(weights);
            if self.tone > 0.0 {
                source = self.filter(source);
            }
            for side in 0..2 {
                let sound = source[side] * self.gain[side] * self.fade;
                self.peak = self.peak.max(sound.abs());
                frame[side] += sound;
                send[side] += sound * self.send;
            }
            self.position += self.step;
        }
        true
    }

    /// Its own low-pass, gentle and without a peak, as one filter of the master's kind.
    fn filter(&mut self, input: Frame) -> Frame {
        const DAMP: f32 = 1.4;
        let g = self.tone;
        [0, 1].map(|side: usize| {
            let high = (input[side] - (DAMP + g) * self.band[side] - self.low[side])
                / (1.0 + g * (g + DAMP));
            let band = g * high + self.band[side];
            let low = g * band + self.low[side];
            self.band[side] = g * high + band;
            self.low[side] = g * band + low;
            low
        })
    }

    /// The clip where the voice is. At its own pitch that is the frame itself, untouched; at
    /// another pitch it lies between frames and is weighed from the sixteen around it, which
    /// keeps bright sounds free of false tones. Past either end a loop reads on round the
    /// other end and anything else reads silence.
    fn source(&self, weights: &[[f32; TAPS]]) -> Frame {
        let clip = self.frames();
        let at = self.position as usize;
        let between = self.position.fract();
        // On a frame, or as good as: the frame itself, which also keeps a whole note cheap.
        if between < 1e-6 {
            return clip[at];
        }
        let place = between * PHASES as f64;
        let phase = (place as usize).min(PHASES - 1);
        let blend = (place - phase as f64) as f32;
        let (low, high) = (&weights[phase], &weights[phase + 1]);
        let mut edge = [[0.0; 2]; TAPS];
        let near: &[Frame] = match at
            .checked_sub(BEFORE)
            .and_then(|first| clip.get(first..first + TAPS))
        {
            Some(near) => near,
            None => {
                for (tap, frame) in edge.iter_mut().enumerate() {
                    let index = at as isize + tap as isize - BEFORE as isize;
                    if self.looped {
                        *frame = clip[index.rem_euclid(clip.len() as isize) as usize];
                    } else if let Some(found) =
                        usize::try_from(index).ok().and_then(|i| clip.get(i))
                    {
                        *frame = *found;
                    }
                }
                &edge
            }
        };
        // Four sums side by side, so the processor can add them at once.
        let mut sums = [[0.0f32; 4]; 2];
        let (groups, _) = near.as_chunks::<4>();
        let (lows, _) = low.as_chunks::<4>();
        let (highs, _) = high.as_chunks::<4>();
        for ((frames, low), high) in groups.iter().zip(lows).zip(highs) {
            for (lane, frame) in frames.iter().enumerate() {
                let weight = low[lane] + (high[lane] - low[lane]) * blend;
                sums[0][lane] += frame[0] * weight;
                sums[1][lane] += frame[1] * weight;
            }
        }
        sums.map(|sum| (sum[0] + sum[1]) + (sum[2] + sum[3]))
    }
}

/// A voice's low-pass reach for a filter amount from 16 Levels: 0 when open, and from
/// 120 Hz at the bottom up to 16 kHz just below open.
fn tone(filter: f32, rate: f32) -> f32 {
    if filter >= 0.999 {
        return 0.0;
    }
    let hertz = 120.0 * (16_000.0f32 / 120.0).powf(filter.clamp(0.0, 1.0));
    (std::f32::consts::PI * hertz.min(rate * 0.45) / rate).tan()
}

/// Untouched up to 0.9, then rounded off. The limiter holds the mix under that, so this
/// only ever works if MAIN VOLUME is sent above full: even then nothing cracks.
fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.9;
    if x.abs() <= KNEE {
        return x;
    }
    x.signum() * (KNEE + (1.0 - KNEE) * ((x.abs() - KNEE) / (1.0 - KNEE)).tanh())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::master::CEILING;

    const RATE: u32 = 48_000;

    fn pad(length: usize, mode: PadMode, choke: Option<u8>) -> Option<KitPad> {
        Some(KitPad {
            layers: vec![KitLayer {
                clip: Arc::new(Clip::new(vec![[0.5; 2]; length])),
                velocity: (1, 127),
                gain: 1.0,
            }],
            pick: LayerPick::Velocity,
            mode,
            choke,
            snap: false,
            ring: false,
            dynamics: 1.0,
            level: 1.0,
            pan: 0.0,
            send: 0.0,
        })
    }

    fn with(pads: Vec<Option<KitPad>>) -> (Remote, Engine) {
        let (mut remote, mut engine) = engine(RATE);
        // Hears nothing ahead, so every test finds a sound on the very frame it was played.
        engine.limiter = Limiter::hearing(RATE as f32, 0);
        assert!(remote.send(Command::Kit(Arc::new(Kit(pads)))));
        (remote, engine)
    }

    fn run(engine: &mut Engine, frames: usize, block: usize) -> Vec<f32> {
        let mut output = vec![[0.0; 2]; frames];
        output
            .chunks_mut(block)
            .for_each(|part| engine.process(part));
        output.iter().map(|frame| frame[0]).collect()
    }

    #[test]
    fn a_sent_pad_echoes_after_the_echo_time_and_a_dry_one_does_not() {
        for (send, echoes) in [(1.0, true), (0.0, false)] {
            let sent = pad(100, PadMode::OneShot, None).map(|pad| KitPad { send, ..pad });
            let (mut remote, mut engine) = with(vec![sent]);
            remote.send(Command::EchoTime(1000));
            remote.send(Command::Hit {
                pad: 0,
                velocity: 127,
                tune: 0,
            });
            let sound = run(&mut engine, 1200, 128);
            assert!(sound[300..1000].iter().all(|x| x.abs() < 1e-6));
            let late = sound[1000..1100].iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert_eq!(late > 0.05, echoes, "send {send}: {late}");
        }
    }

    #[test]
    fn a_hit_leaves_nothing_for_the_app_to_free() {
        let (mut remote, mut engine) = with(vec![pad(1000, PadMode::OneShot, None)]);
        run(&mut engine, 1, 1);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        run(&mut engine, 100, 100);
        assert_eq!(remote.trash.slots(), 0);
    }

    #[test]
    fn a_loop_shorter_than_one_step_keeps_playing() {
        let (mut remote, mut engine) = with(vec![pad(1, PadMode::Loop, None)]);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 24,
        });
        assert!(run(&mut engine, 500, 128)[499] > 0.4);
    }

    #[test]
    fn everything_comes_out_later_by_what_the_limiter_hears_ahead() {
        let (mut remote, mut engine) = engine(RATE);
        remote.send(Command::Kit(Arc::new(Kit(vec![pad(
            100,
            PadMode::OneShot,
            None,
        )]))));
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        let late = engine.latency();
        assert_eq!(late, 72);
        let sound = run(&mut engine, 300, 128);
        assert!(sound[..late].iter().all(|x| *x == 0.0));
        assert!((sound[late] - 0.5).abs() < 1e-3);
        assert!(sound[late + 99] > 0.4 && sound[late + 100] == 0.0);
    }

    #[test]
    fn many_loud_pads_at_once_never_come_out_over_the_ceiling() {
        let pads = (0..8).map(|_| pad(4000, PadMode::OneShot, None)).collect();
        let (mut remote, mut engine) = engine(RATE);
        remote.send(Command::Kit(Arc::new(Kit(pads))));
        run(&mut engine, 1000, 128);
        for pad in 0..8 {
            remote.send(Command::Hit {
                pad,
                velocity: 127,
                tune: 0,
            });
        }
        let sound = run(&mut engine, 6000, 128);
        let loudest = sound.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        assert!(
            loudest > CEILING * 0.99 && loudest <= CEILING + 1e-6,
            "{loudest}"
        );
        // The soft clip after the limiter has nothing left to round off.
        assert!(sound.iter().all(|x| soft_clip(*x) == *x));
    }

    #[test]
    fn a_hit_sounds_from_the_first_frame() {
        let (mut remote, mut engine) = with(vec![pad(100, PadMode::OneShot, None)]);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        let sound = run(&mut engine, 200, 128);
        assert!((sound[0] - 0.5).abs() < 1e-3);
        assert!(sound[99] > 0.4 && sound[100] == 0.0);
    }

    #[test]
    fn sequenced_hits_land_on_their_exact_frame_at_any_block_size() {
        let hit = |frame| Hit {
            frame,
            pad: 0,
            velocity: 127,
            tune: 0,
            length: 10,
            after: 0,
            chance: 100,
            gain: 1.0,
            pan: 0.0,
            shape: Default::default(),
        };
        for block in [1, 64, 128, 777, 4096] {
            let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
            remote.send(Command::Pattern(Arc::new(Pattern {
                hits: vec![hit(0), hit(301), hit(999)],
                length: 1000,
                beat: 0.0,
            })));
            remote.send(Command::Play);
            let found: Vec<usize> = run(&mut engine, 2500, block)
                .iter()
                .enumerate()
                .filter(|(_, sample)| **sample > 0.1)
                .map(|(frame, _)| frame)
                .collect();
            assert_eq!(
                found,
                [0, 301, 999, 1000, 1301, 1999, 2000, 2301],
                "{block}"
            );
        }
    }

    #[test]
    fn a_count_in_holds_the_sequence_back_by_its_beats() {
        for block in [1, 64, 333] {
            let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
            remote.send(Command::Pattern(Arc::new(Pattern {
                hits: vec![Hit {
                    frame: 0,
                    pad: 0,
                    velocity: 127,
                    tune: 0,
                    length: 10,
                    after: 0,
                    chance: 100,
                    gain: 1.0,
                    pan: 0.0,
                    shape: Default::default(),
                }],
                length: 1000,
                beat: 0.0,
            })));
            remote.send(Command::CountIn {
                beats: 4,
                every: 100,
                bar: 4,
            });
            let found: Vec<usize> = run(&mut engine, 2500, block)
                .iter()
                .enumerate()
                .filter(|(_, sample)| **sample > 0.1)
                .map(|(frame, _)| frame)
                .collect();
            assert_eq!(found, [400, 1400, 2400], "{block}");
        }
    }

    #[test]
    fn pads_of_a_group_cut_each_other_without_a_click() {
        let (mut remote, mut engine) = with(vec![
            pad(48_000, PadMode::OneShot, Some(1)),
            pad(1, PadMode::OneShot, Some(1)),
        ]);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        run(&mut engine, 128, 128);
        remote.send(Command::Hit {
            pad: 1,
            velocity: 127,
            tune: 0,
        });
        let sound = run(&mut engine, 1000, 128);
        let step = sound[1..]
            .windows(2)
            .map(|w| (w[0] - w[1]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.01, "{step}");
        assert_eq!(sound[999], 0.0);
    }

    #[test]
    fn hold_stops_on_release_and_a_loop_on_its_second_press() {
        let (mut remote, mut engine) = with(vec![
            pad(48_000, PadMode::Hold, None),
            pad(50, PadMode::Loop, None),
        ]);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        assert!(run(&mut engine, 1000, 128)[999] > 0.4);
        remote.send(Command::Release { pad: 0, tune: 0 });
        assert_eq!(run(&mut engine, 1000, 128)[999], 0.0);
        remote.send(Command::Hit {
            pad: 1,
            velocity: 127,
            tune: 0,
        });
        assert!(run(&mut engine, 5000, 128)[4999] > 0.4);
        remote.send(Command::Hit {
            pad: 1,
            velocity: 127,
            tune: 0,
        });
        assert_eq!(run(&mut engine, 1000, 128)[999], 0.0);
    }

    #[test]
    fn layers_follow_velocity() {
        let mut two = pad(10, PadMode::OneShot, None).unwrap();
        two.layers[0].velocity = (1, 63);
        two.layers.push(KitLayer {
            clip: Arc::new(Clip::new(vec![[-0.5; 2]; 10])),
            velocity: (64, 127),
            gain: 1.0,
        });
        let (mut remote, mut engine) = with(vec![Some(two)]);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 60,
            tune: 0,
        });
        assert!(run(&mut engine, 20, 20)[5] > 0.0);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 100,
            tune: 0,
        });
        assert!(run(&mut engine, 20, 20)[5] < 0.0);
    }

    #[test]
    fn many_loud_pads_never_go_over_full() {
        let (mut remote, mut engine) =
            with((0..16).map(|_| pad(4800, PadMode::OneShot, None)).collect());
        (0..16).for_each(|pad| {
            remote.send(Command::Hit {
                pad,
                velocity: 127,
                tune: 0,
            });
        });
        assert!(
            run(&mut engine, 4800, 128)
                .iter()
                .all(|sample| sample.abs() <= 1.0)
        );
    }

    #[test]
    fn a_track_turned_down_and_panned_plays_its_hits_that_way() {
        let both = |gain, pan| {
            let (mut remote, mut engine) = with(vec![pad(100, PadMode::OneShot, None)]);
            remote.send(Command::Pattern(Arc::new(Pattern {
                hits: vec![Hit {
                    frame: 0,
                    pad: 0,
                    velocity: 127,
                    tune: 0,
                    length: 10,
                    after: 0,
                    chance: 100,
                    gain,
                    pan,
                    shape: Default::default(),
                }],
                length: 1000,
                beat: 0.0,
            })));
            remote.send(Command::Play);
            let mut output = vec![[0.0; 2]; 50];
            engine.process(&mut output);
            output[20]
        };
        let [left, right] = both(1.0, 0.0);
        let [half, _] = both(0.5, 0.0);
        assert!((half - left * 0.5).abs() < 0.02, "{half} vs {left}");
        let [hard_left, quiet] = both(1.0, -1.0);
        assert!(hard_left > left && quiet.abs() < 1e-3 && (left - right).abs() < 1e-3);
    }

    #[test]
    fn the_meters_hear_each_pad_and_the_output() {
        let (mut remote, mut engine) = with(vec![None, pad(100, PadMode::OneShot, None)]);
        remote.send(Command::Hit {
            pad: 1,
            velocity: 127,
            tune: 0,
        });
        run(&mut engine, 50, 50);
        let (out, pads) = remote.status.take_meters();
        assert!(out[0] > 0.3 && pads[1] > 0.3 && pads[0] == 0.0);
        // Taken once; the device's own lights still get theirs.
        assert_eq!(remote.status.take_meters().1[1], 0.0);
        assert!(remote.status.take_peaks()[0] > 0.3);
    }

    #[test]
    fn a_hit_just_played_is_not_heard_twice() {
        let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
        remote.send(Command::Pattern(Arc::new(Pattern {
            hits: vec![Hit {
                frame: 500,
                pad: 0,
                velocity: 127,
                tune: 0,
                length: 1,
                after: 900,
                chance: 100,
                gain: 1.0,
                pan: 0.0,
                shape: Default::default(),
            }],
            length: 1000,
            beat: 0.0,
        })));
        remote.send(Command::Play);
        let sound = run(&mut engine, 2000, 64);
        assert_eq!((sound[500], sound[1500] > 0.4), (0.0, true));
    }

    #[test]
    fn a_new_tempo_keeps_the_place_in_the_beat() {
        let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
        let beats = |beat: f64| {
            Arc::new(Pattern {
                hits: Vec::new(),
                length: (beat * 4.0) as u64,
                beat,
            })
        };
        remote.send(Command::Pattern(beats(1000.0)));
        remote.send(Command::Play);
        run(&mut engine, 1500, 100);
        // A beat and a half in; twice as fast, it is still a beat and a half in.
        remote.send(Command::Pattern(beats(500.0)));
        run(&mut engine, 1, 1);
        assert_eq!(remote.status.position.load(Relaxed), 751);
    }

    #[test]
    fn the_arpeggio_plays_held_notes_in_turn_lowest_first() {
        let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
        remote.send(Command::Repeat(Repeat::straight(300.0)));
        remote.send(Command::Arp(Arp::Up));
        for tune in [7, 0, 4] {
            remote.send(Command::Hit {
                pad: 0,
                velocity: 100,
                tune,
            });
        }
        run(&mut engine, 1200, 128);
        remote.send(Command::Release { pad: 0, tune: 4 });
        run(&mut engine, 600, 128);
        let tunes: Vec<i8> = std::iter::from_fn(|| remote.report())
            .filter_map(|report| match report {
                Report::Hit { tune, .. } => Some(tune),
                Report::Release { .. } => None,
            })
            .collect();
        assert_eq!(tunes, [0, 4, 7, 0, 7, 0]);
    }

    fn arpeggio(way: Arp, blocks: usize) -> Vec<i8> {
        let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
        remote.send(Command::Repeat(Repeat::straight(300.0)));
        remote.send(Command::Arp(way));
        for tune in [7, 0, 4] {
            remote.send(Command::Hit {
                pad: 0,
                velocity: 100,
                tune,
            });
        }
        run(&mut engine, blocks * 128, 128);
        std::iter::from_fn(|| remote.report())
            .filter_map(|report| match report {
                Report::Hit { tune, .. } => Some(tune),
                Report::Release { .. } => None,
            })
            .collect()
    }

    #[test]
    fn the_arpeggio_walks_down_or_up_and_back() {
        assert_eq!(arpeggio(Arp::Down, 10), [7, 4, 0, 7, 4]);
        assert_eq!(arpeggio(Arp::UpDown, 15), [0, 4, 7, 4, 0, 4, 7]);
        let random = arpeggio(Arp::Random, 15);
        assert!(random.len() >= 6 && random.iter().all(|tune| [0, 4, 7].contains(tune)));
    }

    #[test]
    fn a_pad_set_to_the_beat_waits_for_it_while_the_sequence_plays() {
        let snapped = pad(100, PadMode::OneShot, None).map(|pad| KitPad { snap: true, ..pad });
        let (mut remote, mut engine) = with(vec![snapped]);
        remote.send(Command::Pattern(Arc::new(Pattern {
            hits: Vec::new(),
            length: 4000,
            beat: 1000.0,
        })));
        remote.send(Command::Play);
        run(&mut engine, 300, 100);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        let sound = run(&mut engine, 800, 64);
        // Silent until the beat at frame 1000, which is 700 frames on.
        assert!(sound[..700].iter().all(|x| x.abs() < 1e-6));
        assert!(sound[700] > 0.4);
        // Stopped, it plays at once again.
        remote.send(Command::Stop);
        run(&mut engine, 200, 100);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        assert!(run(&mut engine, 10, 10)[0] > 0.4);
    }

    #[test]
    fn held_pads_repeat_on_the_grid_and_are_reported() {
        let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
        remote.send(Command::Repeat(Repeat::straight(300.0)));
        remote.send(Command::Play);
        run(&mut engine, 100, 100);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        let sound = run(&mut engine, 900, 128);
        let found: Vec<usize> = (0..900).filter(|&frame| sound[frame] > 0.1).collect();
        assert_eq!(found, [200, 500, 800]);
        let first = std::iter::from_fn(|| remote.report()).next();
        assert!(matches!(
            first,
            Some(Report::Hit {
                position: 300,
                live: true,
                ..
            })
        ));
    }

    #[test]
    fn repeats_swing_like_the_sequence() {
        let (mut remote, mut engine) = with(vec![pad(1, PadMode::OneShot, None)]);
        remote.send(Command::Repeat(Repeat {
            every: 300.0,
            pair: 600.0,
            swing: 0.66,
        }));
        remote.send(Command::Play);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        let sound = run(&mut engine, 1300, 128);
        let found: Vec<usize> = (0..1300).filter(|&frame| sound[frame] > 0.1).collect();
        assert_eq!(found, [0, 396, 600, 996, 1200]);
    }

    #[test]
    fn a_triplet_repeat_keeps_its_place_without_drifting() {
        let repeat = Repeat::straight(1000.0 / 3.0);
        let (due, wait) = repeat.due(2000);
        assert!(due);
        assert_eq!(wait, 333);
        assert_eq!(repeat.due(2001), (false, 332));
    }

    #[test]
    fn with_no_dynamics_a_soft_hit_is_as_loud_as_a_hard_one() {
        for (dynamics, soft) in [(1.0, 0.25), (0.0, 0.5)] {
            let flat = pad(100, PadMode::OneShot, None).map(|pad| KitPad { dynamics, ..pad });
            let (mut remote, mut engine) = with(vec![flat]);
            remote.send(Command::Hit {
                pad: 0,
                velocity: 64,
                tune: 0,
            });
            let sound = run(&mut engine, 10, 10);
            assert!((sound[5] - soft).abs() < 0.01, "{dynamics}: {}", sound[5]);
        }
    }

    #[test]
    fn an_octave_up_plays_twice_as_fast() {
        let (mut remote, mut engine) = with(vec![pad(1000, PadMode::OneShot, None)]);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 12,
        });
        let sound = run(&mut engine, 1000, 128);
        assert!(sound[490] > 0.4 && sound[510] == 0.0);
    }

    #[test]
    fn a_voice_made_to_give_way_fades_instead_of_clicking() {
        let pads = (0..16)
            .map(|_| pad(48_000, PadMode::OneShot, None))
            .collect();
        let (mut remote, mut engine) = with(pads);
        // Different notes of a pad ring together, so this fills every voice.
        for tune in 0..VOICES as i8 {
            remote.send(Command::Hit {
                pad: (tune % 16) as u8,
                velocity: 2,
                tune,
            });
        }
        run(&mut engine, 128, 128);
        assert_eq!(remote.status.voices.load(Relaxed) as usize, VOICES);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 2,
            tune: -1,
        });
        let sound = run(&mut engine, 1000, 128);
        let step = sound
            .windows(2)
            .map(|w| (w[0] - w[1]).abs())
            .fold(0.0, f32::max);
        // One quiet voice, 2/127 of 0.5, comes in; nothing drops away at once.
        assert!(step < 0.01, "{step}");
        assert_eq!(remote.status.voices.load(Relaxed) as usize, VOICES);
    }

    #[test]
    fn what_is_sent_while_nothing_is_heard_is_taken_in_but_not_played() {
        let (mut remote, mut engine) = with(vec![pad(100, PadMode::OneShot, None)]);
        engine.catch_up();
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        remote.send(Command::Volume(0.5));
        engine.catch_up();
        assert!(run(&mut engine, 200, 128).iter().all(|x| *x == 0.0));
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune: 0,
        });
        let sound = run(&mut engine, 200, 128);
        // Plays now, and already on its way to the volume sent while it was quiet.
        assert!(sound[0] > 0.3 && sound[0] < 0.49, "{}", sound[0]);
        engine.quiet();
        assert_eq!(remote.status.voices.load(Relaxed), 0);
    }

    fn tone_pad(hertz: f32) -> Option<KitPad> {
        let tone = (0..RATE as usize)
            .map(|i| [(i as f32 / RATE as f32 * hertz * std::f32::consts::TAU).sin() * 0.5; 2])
            .collect();
        pad(1, PadMode::OneShot, None).map(|mut pad| {
            pad.layers[0].clip = Arc::new(crate::audio::clip::with_higher(tone, RATE));
            pad
        })
    }

    fn played(hertz: f32, tune: i8) -> Vec<f32> {
        let (mut remote, mut engine) = with(vec![tone_pad(hertz)]);
        remote.send(Command::Hit {
            pad: 0,
            velocity: 127,
            tune,
        });
        run(&mut engine, RATE as usize, 128)
    }

    #[test]
    fn played_higher_nothing_folds_back_down() {
        let peak = |sound: &[f32]| sound.iter().fold(0.0f32, |p, x| p.max(x.abs()));
        // An octave up, 15 kHz would be 30 kHz: too high to play, so it must be gone,
        // not heard as 18 kHz.
        for tune in [7, 12, 19, 30] {
            let high = played(15_000.0, tune);
            assert!(
                peak(&high[2000..10_000]) < 0.02,
                "{tune}: {}",
                peak(&high[2000..10_000])
            );
        }
        // What can still be played stays as loud, and an octave up is twice as fast.
        for tune in [1, 5, 12, 24] {
            let low = played(1_000.0, tune);
            assert!(
                peak(&low[2000..10_000]) > 0.45,
                "{tune}: {}",
                peak(&low[2000..10_000])
            );
        }
        let octave = played(1_000.0, 12);
        assert!(octave[23_000].abs() > 0.0 && octave[24_500] == 0.0);
    }

    /// How far under the loudest tone the strongest other one is, in dB.
    fn false_tone(sound: &[f32]) -> f64 {
        const N: usize = 4096;
        let turn = |i: usize| i as f64 / N as f64 * std::f64::consts::TAU;
        let turns: Vec<(f64, f64)> = (0..N).map(|i| turn(i).sin_cos()).collect();
        // Shaped so each tone stays in its own few bins.
        let shaped = sound[..N].iter().enumerate().map(|(i, x)| {
            let t = turn(i);
            let shape =
                0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
            f64::from(*x) * shape
        });
        let shaped: Vec<f64> = shaped.collect();
        let power = |bin: usize| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, x) in shaped.iter().enumerate() {
                let (sin, cos) = turns[i * bin % N];
                re += x * cos;
                im += x * sin;
            }
            re * re + im * im
        };
        let powers: Vec<f64> = (0..N / 2).map(power).collect();
        let loudest = |bins: &mut dyn Iterator<Item = usize>| {
            bins.fold((0, 0.0), |best, bin| {
                if powers[bin] > best.1 {
                    (bin, powers[bin])
                } else {
                    best
                }
            })
        };
        let (own, tone) = loudest(&mut (8..N / 2));
        let (_, other) = loudest(&mut (8..N / 2).filter(|bin| bin.abs_diff(own) > 12));
        10.0 * (other / tone).log10()
    }

    #[test]
    fn a_bright_tone_played_at_another_pitch_brings_no_false_tones() {
        for tune in [7, -12, -5, 3] {
            let sound = played(10_000.0, tune);
            let under = false_tone(&sound[4_800..]);
            assert!(under < -50.0, "{tune}: {under} dB");
        }
    }

    fn voice(clip: Vec<Frame>, step: f64, looped: bool) -> Voice {
        Voice {
            clip: Arc::new(Clip::new(clip)),
            pad: 0,
            tune: 0,
            position: 0.0,
            step,
            level: 0,
            gain: [1.0; 2],
            send: 0.0,
            looped,
            held: false,
            release_in: None,
            fade: 1.0,
            fading: false,
            peak: 0.0,
            tone: 0.0,
            low: [0.0; 2],
            band: [0.0; 2],
        }
    }

    #[test]
    fn at_its_own_pitch_a_voice_plays_the_clip_exactly() {
        let mut seed = 7u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        };
        let clip: Vec<Frame> = (0..1_000).map(|_| [noise(), noise()]).collect();
        let mut voice = voice(clip.clone(), 1.0, false);
        let mut output = vec![[0.0; 2]; 1_200];
        let mut bus = vec![[0.0; 2]; 1_200];
        assert!(!voice.render(&mut output, &mut bus, 0.0));
        let bits = |frames: &[Frame]| -> Vec<u32> {
            let samples = frames.as_flattened().iter();
            samples.map(|sample| sample.to_bits()).collect()
        };
        assert_eq!(bits(&output[..1_000]), bits(&clip));
        assert!(output[1_000..].iter().all(|frame| *frame == [0.0; 2]));
    }

    #[test]
    fn a_loop_read_between_frames_carries_on_smoothly_round_its_end() {
        // Ten whole waves, so the end runs straight into the start.
        let wave = |at: f64| (at / 48.0 * std::f64::consts::TAU).sin() * 0.5;
        let clip: Vec<Frame> = (0..480).map(|i| [wave(f64::from(i)) as f32; 2]).collect();
        let mut voice = voice(clip, 0.7, true);
        let mut output = vec![[0.0; 2]; 3_000];
        let mut bus = vec![[0.0; 2]; 3_000];
        assert!(voice.render(&mut output, &mut bus, 0.0));
        for (i, frame) in output.iter().enumerate() {
            let off = (f64::from(frame[0]) - wave(i as f64 * 0.7)).abs();
            assert!(off < 1e-4, "frame {i} is {off} off");
        }
    }

    #[test]
    fn past_its_ends_a_sound_played_once_reads_silence() {
        let mut voice = voice(vec![[0.5; 2]; 64], 0.5, false);
        let mut output = vec![[0.0; 2]; 200];
        let mut bus = vec![[0.0; 2]; 200];
        assert!(!voice.render(&mut output, &mut bus, 0.0));
        // Steady in the middle, where every frame around is there.
        for frame in &output[20..100] {
            assert!((frame[0] - 0.5).abs() < 1e-6, "{}", frame[0]);
        }
        // Half a frame before the end it is on its way down to the silence after it.
        let last = output[127][0];
        assert!(last > 0.1 && last < 0.4, "{last}");
        assert!(output[128..].iter().all(|frame| *frame == [0.0; 2]));
    }

    #[test]
    fn hits_sent_down_the_fast_lane_play_too() {
        let (mut remote, mut engine) = with(vec![pad(100, PadMode::OneShot, None)]);
        let mut lane = remote.fast_lane().unwrap();
        assert!(remote.fast_lane().is_none());
        run(&mut engine, 1, 1);
        assert!(
            lane.push(Command::Hit {
                pad: 0,
                velocity: 127,
                tune: 0,
            })
            .is_ok()
        );
        assert!((run(&mut engine, 128, 128)[0] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn a_pad_set_to_ring_on_is_not_cut_by_its_next_hit() {
        for (ring, rings_on) in [(false, false), (true, true)] {
            let sound = pad(48_000, PadMode::OneShot, None).map(|pad| KitPad { ring, ..pad });
            let (mut remote, mut engine) = with(vec![sound]);
            let hit = || Command::Hit {
                pad: 0,
                velocity: 127,
                tune: 0,
            };
            remote.send(hit());
            run(&mut engine, 1000, 128);
            remote.send(hit());
            run(&mut engine, 1000, 128);
            let both = remote.status.voices.load(Relaxed) == 2;
            assert_eq!(both, rings_on, "ring {ring}");
        }
    }

    #[test]
    fn a_shaped_hit_is_darker_or_shorter_and_the_next_one_plain() {
        let peak = |sound: &[f32]| sound.iter().fold(0.0f32, |p, x| p.max(x.abs()));
        let shaped = |shape: Shape| {
            let (mut remote, mut engine) = with(vec![tone_pad(8_000.0)]);
            remote.send(Command::Shape(shape));
            remote.send(Command::Hit {
                pad: 0,
                velocity: 127,
                tune: 0,
            });
            let first = run(&mut engine, RATE as usize, 128);
            remote.send(Command::Hit {
                pad: 0,
                velocity: 127,
                tune: 0,
            });
            (first, run(&mut engine, 4800, 128))
        };
        let (dark, then) = shaped(Shape {
            filter: 1.0 / 16.0,
            length: 1.0,
        });
        assert!(
            peak(&dark[2000..4800]) < 0.01,
            "{}",
            peak(&dark[2000..4800])
        );
        // An 8 kHz tone, read six times a cycle, peaks at 0.43 of its 0.5.
        assert!(peak(&then[2000..]) > 0.4, "{}", peak(&then[2000..]));
        let (short, _) = shaped(Shape {
            filter: 1.0,
            length: 0.25,
        });
        assert!(peak(&short[2000..11_000]) > 0.4);
        assert_eq!(peak(&short[13_000..]), 0.0);
    }
}
