//! MIDI in and out. Notes 36 to 51 play the sixteen pads, a controller's knobs can be
//! learned for the device's, MIDI clock in sets the tempo and starts and stops, and
//! MIDI OUT sends what plays and the clock to other apps and gear. CoreMIDI does it on
//! macOS, midir (ALSA on Linux, Windows MIDI on Windows) everywhere else.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
#[cfg(not(target_os = "macos"))]
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::engine::{Command, Status};

/// A note pressed or let go: on, note, velocity.
pub type Note = (bool, u8, u8);

/// What other apps see the device as, both as a source of MIDI and in the clock it sends.
pub const NAME: &str = "SamplerMPC";

/// Clock pulses per beat.
pub const PULSES: f64 = 24.0;

/// The note the first pad plays and is played by.
const FIRST_NOTE: u8 = 36;

/// Sent and read on channel 10, where drums live, as status bytes.
const NOTE_ON: u8 = 0x99;
const NOTE_OFF: u8 = 0x89;
const CLOCK: u8 = 0xF8;
const START: u8 = 0xFA;
const CONTINUE: u8 = 0xFB;
const STOP: u8 = 0xFC;

/// One whole message, as far as the device cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    Note(Note),
    /// A knob or fader of a controller: channel 0 to 15, controller number, value 0 to 127.
    Control(u8, u8, u8),
    Clock,
    Start,
    Continue,
    Stop,
}

/// Turns a stream of bytes into messages: running status, clock bytes in the middle
/// of other messages, and system exclusive dumps are all handled.
#[derive(Default)]
pub struct Parser {
    status: u8,
    data: [u8; 2],
    have: usize,
    sysex: bool,
}

impl Parser {
    pub fn feed(&mut self, byte: u8) -> Option<Message> {
        if byte >= 0xF8 {
            // Real time: may come anywhere, and changes nothing else.
            return match byte {
                CLOCK => Some(Message::Clock),
                START => Some(Message::Start),
                CONTINUE => Some(Message::Continue),
                STOP => Some(Message::Stop),
                _ => None,
            };
        }
        if byte >= 0x80 {
            self.sysex = byte == 0xF0;
            // System common messages end running status.
            self.status = if byte < 0xF0 { byte } else { 0 };
            self.have = 0;
            return None;
        }
        if self.sysex || self.status == 0 {
            return None;
        }
        self.data[self.have] = byte;
        self.have += 1;
        let wanted = match self.status & 0xF0 {
            0xC0 | 0xD0 => 1,
            _ => 2,
        };
        if self.have < wanted {
            return None;
        }
        self.have = 0;
        let [first, second] = self.data;
        match self.status & 0xF0 {
            0x90 => Some(Message::Note((second > 0, first, second))),
            0x80 => Some(Message::Note((false, first, second))),
            0xB0 => Some(Message::Control(self.status & 0x0F, first, second)),
            _ => None,
        }
    }
}

/// A note on or off from a raw message, on any channel; a note on with no velocity is an off.
pub fn note(message: &[u8]) -> Option<Note> {
    let mut parser = Parser::default();
    match message.iter().find_map(|byte| parser.feed(*byte)) {
        Some(Message::Note(note)) => Some(note),
        _ => None,
    }
}

/// The pad a note plays, if any.
pub fn pad(note: u8) -> Option<usize> {
    (FIRST_NOTE..FIRST_NOTE + 16)
        .contains(&note)
        .then(|| usize::from(note - FIRST_NOTE))
}

/// The note a pad of the program sends: 36 for the first, one up for each after it.
pub fn pad_note(pad: u8, tune: i8) -> Option<u8> {
    let note = i32::from(FIRST_NOTE) + i32::from(pad) + i32::from(tune);
    u8::try_from(note).ok().filter(|note| *note < 128)
}

// ---------- in ----------

/// A way for MIDI notes to play the pads at once, from the MIDI thread itself, when
/// a press would do nothing but play: the app keeps `route` up to date.
pub struct Lane {
    pub hits: rtrb::Producer<Command>,
    pub route: Arc<AtomicU32>,
}

/// What the app tells the MIDI thread through `Lane::route`.
pub mod route {
    /// A note on a pad only plays it, so the MIDI thread may play it itself.
    pub const PLAIN: u32 = 1 << 31;
    /// Every hit plays at full velocity.
    pub const FULL: u32 = 1 << 30;
    /// The lowest bits hold the first pad of the bank shown.
    pub const BANK: u32 = 0xFF;
}

/// A hit or release for `note` that the MIDI thread may play itself, as `route` stands.
pub fn fast(route: u32, (on, note, velocity): Note) -> Option<Command> {
    let pad = (route & route::BANK) as u8 + u8::try_from(self::pad(note)?).ok()?;
    if route & route::PLAIN == 0 {
        return None;
    }
    Some(if on {
        let full = route & route::FULL != 0;
        Command::Hit {
            pad,
            velocity: if full { 127 } else { velocity },
            tune: 0,
        }
    } else {
        Command::Release { pad, tune: 0 }
    })
}

pub struct Midi {
    pub names: Vec<String>,
    /// What came in, when, and whether it was already played on the way.
    heard: Receiver<(Instant, Message, bool)>,
    #[cfg(target_os = "macos")]
    _port: (coremidi::Client, coremidi::InputPort),
    /// One connection per input; each listens until dropped.
    #[cfg(not(target_os = "macos"))]
    _ports: Vec<midir::MidiInputConnection<()>>,
}

impl Midi {
    /// Listens to every MIDI input there is but the device's own; `wake` is called with each message.
    #[cfg(target_os = "macos")]
    #[allow(deprecated)] // the MIDI 1.0 port is all pads, keyboards and clocks need
    pub fn open(wake: impl Fn() + Send + 'static, lane: Option<Lane>) -> Option<Self> {
        let client = coremidi::Client::new(NAME).ok()?;
        let (send, heard) = channel();
        let mut parser = Parser::default();
        let mut lane = lane;
        let listen = move |packets: &coremidi::PacketList| {
            for packet in packets.iter() {
                // The moment it arrives is what a clock's tempo is measured by.
                let at = Instant::now();
                for byte in packet.data() {
                    if let Some(message) = parser.feed(*byte) {
                        let played = match (message, &mut lane) {
                            (Message::Note(note), Some(lane)) => {
                                fast(lane.route.load(Relaxed), note)
                                    .is_some_and(|hit| lane.hits.push(hit).is_ok())
                            }
                            _ => false,
                        };
                        let _ = send.send((at, message, played));
                        wake();
                    }
                }
            }
        };
        let port = client.input_port("pads", listen).ok()?;
        let mut names = Vec::new();
        for source in coremidi::Sources {
            let name = source.display_name().unwrap_or_default();
            // What the device sends itself would come straight back.
            if name != NAME && port.connect_source(&source).is_ok() {
                names.push(name);
            }
        }
        (!names.is_empty()).then_some(Self {
            names,
            heard,
            _port: (client, port),
        })
    }

    /// Listens to every MIDI input there is but the device's own; `wake` is called with each message.
    #[cfg(not(target_os = "macos"))]
    pub fn open(wake: impl Fn() + Send + 'static, lane: Option<Lane>) -> Option<Self> {
        let (send, heard) = channel();
        // Each input calls back on a thread of its own, so they take turns at the lane
        // and `wake`: one lock per message, and hardly ever a wait.
        let shared = Arc::new(Mutex::new((wake, lane)));
        let probe = midir::MidiInput::new(NAME).ok()?;
        let mut names = Vec::new();
        let mut ports = Vec::new();
        for port in probe.ports() {
            let Ok(name) = probe.port_name(&port) else {
                continue;
            };
            // What the device sends itself would come straight back.
            if own(&name) {
                continue;
            }
            let Ok(mut input) = midir::MidiInput::new(NAME) else {
                continue;
            };
            // The clock and Start and Stop are wanted; midir lets them through only when asked.
            input.ignore(midir::Ignore::None);
            let (shared, send) = (shared.clone(), send.clone());
            let mut parser = Parser::default();
            let listen = move |_: u64, bytes: &[u8], _: &mut ()| {
                // The moment it arrives is what a clock's tempo is measured by.
                let at = Instant::now();
                let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
                let (wake, lane) = &mut *shared;
                for byte in bytes {
                    if let Some(message) = parser.feed(*byte) {
                        let played = match (message, &mut *lane) {
                            (Message::Note(note), Some(lane)) => {
                                fast(lane.route.load(Relaxed), note)
                                    .is_some_and(|hit| lane.hits.push(hit).is_ok())
                            }
                            _ => false,
                        };
                        let _ = send.send((at, message, played));
                        wake();
                    }
                }
            };
            if let Ok(connection) = input.connect(&port, "pads", listen, ()) {
                names.push(name);
                ports.push(connection);
            }
        }
        (!names.is_empty()).then_some(Self {
            names,
            heard,
            _ports: ports,
        })
    }

    /// Everything heard since the last call, when, and whether it was already played.
    pub fn heard(&self) -> impl Iterator<Item = (Instant, Message, bool)> + '_ {
        self.heard.try_iter()
    }

    pub fn notes(&self) -> impl Iterator<Item = Note> + '_ {
        self.heard().filter_map(|(_, message, _)| match message {
            Message::Note(note) => Some(note),
            _ => None,
        })
    }
}

/// Measures the tempo of an incoming clock from when its pulses arrived.
#[derive(Default)]
pub struct Tempo {
    pulses: Vec<Instant>,
}

impl Tempo {
    /// Two beats of pulses are averaged: steady, and quick to follow a change.
    const KEEP: usize = 48;

    pub fn pulse(&mut self, at: Instant) {
        // A pause of a second means the clock stopped; what came before is stale.
        if self
            .pulses
            .last()
            .is_some_and(|last| at.saturating_duration_since(*last) > Duration::from_secs(1))
        {
            self.pulses.clear();
        }
        self.pulses.push(at);
        if self.pulses.len() > Self::KEEP {
            self.pulses.remove(0);
        }
    }

    /// Beats per minute, once there is half a beat to go by.
    pub fn bpm(&self) -> Option<f64> {
        let (first, last) = (self.pulses.first()?, self.pulses.last()?);
        let gaps = self.pulses.len() - 1;
        if gaps < 12 {
            return None;
        }
        let pulse = (*last - *first).as_secs_f64() / gaps as f64;
        (pulse > 0.0).then(|| 60.0 / (pulse * PULSES))
    }

    pub fn last(&self) -> Option<Instant> {
        self.pulses.last().copied()
    }

    pub fn clear(&mut self) {
        self.pulses.clear();
    }
}

/// How much faster or slower to play to catch up with a clock, as a share of the tempo,
/// for being this many beats behind it. Tiny errors are left alone so the tempo stays put.
pub fn catch_up(behind: f64) -> f64 {
    if behind.abs() < 0.01 {
        0.0
    } else {
        // Closes the gap over about two beats, never more than 3% off.
        (behind / 2.0).clamp(-0.03, 0.03)
    }
}

/// `ahead` brought between half a loop back and half a loop on.
pub fn wrap(ahead: f64, length: f64) -> f64 {
    if length <= 0.0 {
        return ahead;
    }
    let ahead = ahead.rem_euclid(length);
    if ahead > length / 2.0 {
        ahead - length
    } else {
        ahead
    }
}

// ---------- out ----------

/// Where MIDI OUT goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Off,
    /// The device's own MIDI source, which every music app can pick as an input.
    Apps,
    /// A MIDI port of the computer, by name.
    Port(String),
}

/// What the app asks MIDI OUT to send.
pub enum Order {
    /// A pad hit; it lets go by itself after `gate`, or when its pad does.
    Note {
        note: u8,
        velocity: u8,
        gate: Option<Duration>,
    },
    /// A pad let go: every note it still holds stops.
    Release(u8),
    Tempo(f64),
    /// Whether the clock goes out with the notes.
    Clock(bool),
    To(Target),
}

/// The app's end of MIDI OUT; the sending happens on a thread of its own, on time.
pub struct Out {
    send: Sender<Order>,
}

impl Out {
    /// Starts MIDI OUT; the clock follows the engine's `status`, which runs at `rate`.
    pub fn open(status: Option<Arc<Status>>, rate: u32, target: Target) -> Option<Self> {
        let (send, orders) = channel();
        let (ready, started) = channel();
        std::thread::Builder::new()
            .name("midi out".into())
            .spawn(move || {
                let Some(mut wire) = Wire::new(target) else {
                    let _ = ready.send(false);
                    return;
                };
                let _ = ready.send(true);
                let mut sender = Sending::new(status, rate);
                loop {
                    let mut wrote = Vec::new();
                    // Wakes often only while there is a clock or a note to send on time.
                    let wait = if sender.busy() {
                        Duration::from_micros(500)
                    } else {
                        Duration::from_millis(10)
                    };
                    match orders.recv_timeout(wait) {
                        Ok(Order::To(to)) => {
                            sender.all_off(Instant::now(), &mut |bytes| wrote.push(bytes.to_vec()));
                            for bytes in wrote.drain(..) {
                                wire.write(&bytes);
                            }
                            wire.aim(to);
                        }
                        Ok(order) => sender.order(order, Instant::now(), &mut |bytes| {
                            wrote.push(bytes.to_vec())
                        }),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        // The app quit: nothing is left sounding on the other end.
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            sender.all_off(Instant::now(), &mut |bytes| wrote.push(bytes.to_vec()));
                            for bytes in wrote {
                                wire.write(&bytes);
                            }
                            return;
                        }
                    }
                    sender.step(Instant::now(), &mut |bytes| wrote.push(bytes.to_vec()));
                    for bytes in wrote {
                        wire.write(&bytes);
                    }
                }
            })
            .ok()?;
        started.recv().ok()?.then_some(Self { send })
    }

    pub fn send(&self, order: Order) {
        let _ = self.send.send(order);
    }
}

/// Where MIDI OUT's bytes go: the device's own source for apps, or one port.
struct Wire {
    target: Target,
    #[cfg(target_os = "macos")]
    to: Option<coremidi::Destination>,
    #[cfg(target_os = "macos")]
    port: coremidi::OutputPort,
    #[cfg(target_os = "macos")]
    source: coremidi::VirtualSource,
    /// Last, so it goes after its port and source.
    #[cfg(target_os = "macos")]
    _client: coremidi::Client,
    #[cfg(not(target_os = "macos"))]
    to: Option<midir::MidiOutputConnection>,
    /// The device's own source. Windows has none: there `Target::Apps` sends nowhere,
    /// and other apps are reached through a loopback port picked as `Target::Port`.
    #[cfg(not(target_os = "macos"))]
    apps: Option<midir::MidiOutputConnection>,
}

impl Wire {
    #[cfg(target_os = "macos")]
    fn new(target: Target) -> Option<Self> {
        let client = coremidi::Client::new(NAME).ok()?;
        let port = client.output_port("out").ok()?;
        let source = client.virtual_source(NAME).ok()?;
        Some(Self {
            to: find(&target),
            target,
            port,
            source,
            _client: client,
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn new(target: Target) -> Option<Self> {
        // No MIDI on the computer at all: there is no MIDI OUT either.
        let output = midir::MidiOutput::new(NAME).ok()?;
        #[cfg(unix)]
        let apps = {
            use midir::ext::VirtualOutput;
            output.create_virtual(NAME).ok()
        };
        // Windows has no virtual ports: there, Apps sends nowhere.
        #[cfg(not(unix))]
        let apps = {
            let _ = output;
            None
        };
        Some(Self {
            to: find(&target),
            target,
            apps,
        })
    }

    /// Sends from now on to `target`, finding its port again.
    fn aim(&mut self, target: Target) {
        // Let go of the old port first: Windows opens a port only once at a time.
        self.to = None;
        self.to = find(&target);
        self.target = target;
    }

    fn write(&mut self, bytes: &[u8]) {
        #[cfg(target_os = "macos")]
        {
            let packet = coremidi::PacketBuffer::new(0, bytes);
            match &self.target {
                Target::Apps => {
                    let _ = self.source.received(&packet);
                }
                Target::Port(_) => {
                    if let Some(to) = &self.to {
                        let _ = self.port.send(to, &packet);
                    }
                }
                Target::Off => {}
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let to = match &self.target {
                Target::Apps => self.apps.as_mut(),
                Target::Port(_) => self.to.as_mut(),
                Target::Off => None,
            };
            if let Some(to) = to {
                let _ = to.send(bytes);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn find(target: &Target) -> Option<coremidi::Destination> {
    let Target::Port(name) = target else {
        return None;
    };
    coremidi::Destinations
        .into_iter()
        .find(|one| one.display_name().as_deref() == Some(name.as_str()))
}

#[cfg(not(target_os = "macos"))]
fn find(target: &Target) -> Option<midir::MidiOutputConnection> {
    let Target::Port(name) = target else {
        return None;
    };
    let output = midir::MidiOutput::new(NAME).ok()?;
    let port = output
        .ports()
        .into_iter()
        .find(|port| output.port_name(port).ok().as_deref() == Some(name.as_str()))?;
    output.connect(&port, "out").ok()
}

/// Whether a port is the device's own. ALSA names ports "client:port 128:0",
/// and every port of the device is under its client's name.
#[cfg(not(target_os = "macos"))]
fn own(name: &str) -> bool {
    name == NAME
        || name
            .strip_prefix(NAME)
            .is_some_and(|rest| rest.starts_with(':'))
}

/// The MIDI ports of the computer that MIDI OUT can go to.
pub fn ports() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        coremidi::Destinations
            .into_iter()
            .filter_map(|one| one.display_name())
            .collect()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let Ok(output) = midir::MidiOutput::new(NAME) else {
            return Vec::new();
        };
        output
            .ports()
            .iter()
            .filter_map(|port| output.port_name(port).ok())
            .filter(|name| !own(name))
            .collect()
    }
}

/// Everything MIDI OUT decides, apart from where the bytes go.
struct Sending {
    status: Option<Arc<Status>>,
    rate: f64,
    tempo: f64,
    clock_on: bool,
    /// The engine's clock as last read, when it was read, and how far it was thought to be since.
    read: Option<(u64, Instant)>,
    frames: f64,
    playing: bool,
    /// Pulses due since Play, counted in fractions, and how many went out.
    due: f64,
    sent: u64,
    /// Notes sounding and when they let go by themselves.
    sounding: Vec<(u8, Option<Instant>)>,
}

impl Sending {
    fn new(status: Option<Arc<Status>>, rate: u32) -> Self {
        Self {
            status,
            rate: f64::from(rate),
            tempo: 120.0,
            clock_on: true,
            read: None,
            frames: 0.0,
            playing: false,
            due: 0.0,
            sent: 0,
            sounding: Vec::new(),
        }
    }

    fn order(&mut self, order: Order, now: Instant, out: &mut impl FnMut(&[u8])) {
        match order {
            Order::Note {
                note,
                velocity,
                gate,
            } => {
                if let Some(at) = self.sounding.iter().position(|(one, _)| *one == note) {
                    self.sounding.remove(at);
                    out(&[NOTE_OFF, note, 0]);
                }
                out(&[NOTE_ON, note, velocity.max(1)]);
                self.sounding.push((note, gate.map(|gate| now + gate)));
            }
            Order::Release(note) => {
                let before = self.sounding.len();
                self.sounding.retain(|(one, _)| *one != note);
                if self.sounding.len() < before {
                    out(&[NOTE_OFF, note, 0]);
                }
            }
            Order::Tempo(tempo) => self.tempo = tempo.max(1.0),
            Order::Clock(on) => {
                if !on && self.clock_on && self.playing {
                    out(&[STOP]);
                }
                self.clock_on = on;
                // Turned on mid-sequence, others wait for the next Play to start.
                self.playing = on
                    && self
                        .status
                        .as_ref()
                        .is_some_and(|status| status.playing.load(Relaxed));
            }
            Order::To(_) => {}
        }
    }

    /// Something must go out on time soon: the clock, or a note's end.
    fn busy(&self) -> bool {
        self.playing
            || !self.sounding.is_empty()
            || self
                .status
                .as_ref()
                .is_some_and(|status| status.playing.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn all_off(&mut self, _: Instant, out: &mut impl FnMut(&[u8])) {
        for (note, _) in self.sounding.drain(..) {
            out(&[NOTE_OFF, note, 0]);
        }
        if self.playing && self.clock_on {
            out(&[STOP]);
        }
        self.playing = false;
    }

    /// Lets notes go whose time is up, and sends the clock up to now.
    fn step(&mut self, now: Instant, out: &mut impl FnMut(&[u8])) {
        self.sounding.retain(|(note, until)| {
            let over = until.is_some_and(|until| until <= now);
            if over {
                out(&[NOTE_OFF, *note, 0]);
            }
            !over
        });
        let Some(status) = &self.status else {
            return;
        };
        let (clock, playing) = (status.clock.load(Relaxed), status.playing.load(Relaxed));
        self.clock(now, clock, playing, out);
    }

    /// The engine said `clock` frames and `playing` just now.
    fn clock(&mut self, now: Instant, clock: u64, playing: bool, out: &mut impl FnMut(&[u8])) {
        if !self.clock_on {
            return;
        }
        // The engine tells its clock once per block; in between it is worked out.
        let restarted = match self.read {
            Some((last, _)) if clock < last => true,
            Some((last, _)) if clock == last => false,
            _ => {
                self.read = Some((clock, now));
                false
            }
        };
        if restarted {
            self.read = Some((clock, now));
            self.frames = clock as f64;
        }
        let (read, at) = self.read.unwrap_or((clock, now));
        let guess = read as f64 + now.saturating_duration_since(at).as_secs_f64() * self.rate;
        let start = playing && (!self.playing || restarted);
        let moved = (guess - self.frames).max(0.0);
        self.frames = self.frames.max(guess);
        let per_frame = self.tempo * PULSES / 60.0 / self.rate;
        if start {
            // Play starts the engine's clock at nothing; the first pulse is the downbeat.
            out(&[START]);
            self.due = self.frames.min(guess) * per_frame;
            self.sent = 0;
            out(&[CLOCK]);
            self.sent = 1;
        } else {
            self.due += moved * per_frame;
        }
        if !playing && self.playing {
            out(&[STOP]);
        }
        self.playing = playing;
        // Behind after a hiccup: catches up, but never floods.
        let mut burst = 0;
        while self.sent as f64 <= self.due && burst < 4 {
            out(&[CLOCK]);
            self.sent += 1;
            burst += 1;
        }
        if (self.sent as f64) < self.due {
            self.sent = self.due as u64 + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(bytes: &[u8]) -> Vec<Message> {
        let mut parser = Parser::default();
        bytes.iter().filter_map(|byte| parser.feed(*byte)).collect()
    }

    #[test]
    fn notes_on_any_channel_play_pads() {
        assert_eq!(note(&[0x99, 36, 100]), Some((true, 36, 100)));
        assert_eq!(note(&[0x90, 40, 0]), Some((false, 40, 0)));
        assert_eq!(note(&[0x83, 51, 64]), Some((false, 51, 64)));
        assert_eq!(note(&[0xB0, 1, 64]), None);
        assert_eq!(pad(36), Some(0));
        assert_eq!(pad(51), Some(15));
        assert_eq!(pad(52), None);
    }

    #[test]
    fn running_status_clock_and_sysex_are_read() {
        assert_eq!(
            parse(&[0x90, 36, 100, 37, 90, 0xF8, 38, 0, 0xB2, 74, 12, 75, 13]),
            [
                Message::Note((true, 36, 100)),
                Message::Note((true, 37, 90)),
                Message::Clock,
                Message::Note((false, 38, 0)),
                Message::Control(2, 74, 12),
                Message::Control(2, 75, 13),
            ]
        );
        // A clock byte in the middle of a note leaves the note whole.
        assert_eq!(
            parse(&[0x99, 36, 0xF8, 64]),
            [Message::Clock, Message::Note((true, 36, 64))]
        );
        assert_eq!(
            parse(&[0xF0, 1, 2, 3, 0xF7, 0xFA, 0xFB, 0xFC, 0xC0, 5, 0xB0, 1, 2]),
            [
                Message::Start,
                Message::Continue,
                Message::Stop,
                Message::Control(0, 1, 2)
            ]
        );
    }

    #[test]
    fn pads_send_notes_from_36() {
        assert_eq!(pad_note(0, 0), Some(36));
        assert_eq!(pad_note(15, 0), Some(51));
        assert_eq!(pad_note(0, -12), Some(24));
        assert_eq!(pad_note(100, 0), None);
    }

    #[test]
    fn the_tempo_of_a_clock_is_measured() {
        let mut tempo = Tempo::default();
        let start = Instant::now();
        let pulse = Duration::from_secs_f64(60.0 / 123.0 / 24.0);
        for at in 0..11 {
            tempo.pulse(start + pulse * at);
        }
        assert_eq!(tempo.bpm(), None);
        for at in 11..100 {
            tempo.pulse(start + pulse * at);
        }
        assert!((tempo.bpm().unwrap() - 123.0).abs() < 0.01);
        // After a long pause it starts over.
        tempo.pulse(start + pulse * 100 + Duration::from_secs(2));
        assert_eq!(tempo.bpm(), None);
    }

    #[test]
    fn falling_behind_speeds_up_a_little() {
        assert_eq!(catch_up(0.005), 0.0);
        assert!(catch_up(0.05) > 0.0);
        assert!(catch_up(-0.05) < 0.0);
        assert_eq!(catch_up(4.0), 0.03);
        assert!((wrap(3.9, 4.0) + 0.1).abs() < 1e-9);
        assert!((wrap(-0.1, 4.0) + 0.1).abs() < 1e-9);
        assert!((wrap(1.0, 4.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_clock_goes_out_24_times_a_beat() {
        let rate = 48_000;
        let mut sender = Sending::new(None, rate);
        sender.tempo = 120.0;
        let start = Instant::now();
        let mut sent = Vec::new();
        let mut out = |bytes: &[u8]| sent.push(bytes[0]);
        // Stopped: the clock still runs so others can find the tempo.
        sender.clock(start, 0, false, &mut out);
        // Play, then two seconds in blocks of 512 frames: four beats.
        let mut clock = 0u64;
        sender.clock(start, clock, true, &mut out);
        while clock < u64::from(rate) * 2 {
            clock += 512;
            let at = start + Duration::from_secs_f64(clock as f64 / f64::from(rate));
            sender.clock(at, clock, true, &mut out);
        }
        sender.clock(start + Duration::from_secs(2), clock, false, &mut out);
        let starts = sent.iter().filter(|byte| **byte == START).count();
        let pulses = sent
            .iter()
            .skip_while(|byte| **byte != START)
            .filter(|byte| **byte == CLOCK)
            .count();
        assert_eq!(starts, 1);
        assert!((96..=98).contains(&pulses), "{pulses}");
        assert_eq!(sent.last(), Some(&STOP));
    }

    #[test]
    fn notes_let_go_by_themselves() {
        let mut sender = Sending::new(None, 48_000);
        let now = Instant::now();
        let mut sent = Vec::new();
        let mut out = |bytes: &[u8]| sent.push(bytes.to_vec());
        sender.order(
            Order::Note {
                note: 36,
                velocity: 100,
                gate: Some(Duration::from_millis(50)),
            },
            now,
            &mut out,
        );
        sender.order(
            Order::Note {
                note: 38,
                velocity: 90,
                gate: None,
            },
            now,
            &mut out,
        );
        sender.step(now + Duration::from_millis(60), &mut out);
        sender.order(Order::Release(38), now, &mut out);
        sender.order(Order::Release(38), now, &mut out);
        assert_eq!(
            sent,
            [
                vec![NOTE_ON, 36, 100],
                vec![NOTE_ON, 38, 90],
                vec![NOTE_OFF, 36, 0],
                vec![NOTE_OFF, 38, 0],
            ]
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_devices_own_ports_are_left_out() {
        assert!(own("SamplerMPC"));
        assert!(own("SamplerMPC:SamplerMPC 128:0"));
        assert!(!own("SamplerMPC Pads"));
        assert!(!own("Midi Through:Midi Through Port-0 14:0"));
    }

    #[test]
    fn notes_take_the_fast_lane_only_when_a_press_just_plays() {
        let plain = route::PLAIN | 16;
        assert!(matches!(
            fast(plain, (true, 37, 90)),
            Some(Command::Hit {
                pad: 17,
                velocity: 90,
                tune: 0
            })
        ));
        assert!(matches!(
            fast(plain | route::FULL, (true, 36, 10)),
            Some(Command::Hit { velocity: 127, .. })
        ));
        assert!(matches!(
            fast(plain, (false, 36, 0)),
            Some(Command::Release { pad: 16, tune: 0 })
        ));
        assert!(fast(16, (true, 36, 90)).is_none());
        assert!(fast(plain, (true, 20, 90)).is_none());
    }
}
