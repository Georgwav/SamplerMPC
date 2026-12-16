//! Effects you play live on everything the device sounds.

use super::engine::Frame;

/// Where the three master knobs stand. In the middle, and at 0 and 0, they do nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Master {
    /// Below a half it closes from the top, above a half from the bottom.
    pub filter: f32,
    pub echo: f32,
    pub crunch: f32,
    /// Frames between two echoes.
    pub delay: usize,
}

impl Default for Master {
    fn default() -> Self {
        Self {
            filter: 0.5,
            echo: 0.0,
            crunch: 0.0,
            delay: 16_000,
        }
    }
}

pub struct Chain {
    rate: f32,
    target: Master,
    now: Master,
    /// The filter's memory, per side.
    low: Frame,
    band: Frame,
    line: Vec<Frame>,
    at: usize,
    held: Frame,
    hold: f32,
    /// The echo's delay as it slides to the one asked for, so a new tempo never clicks.
    delay: f32,
    /// The filter as last worked out, kept while the knob stands still.
    shape: (f32, f32, f32),
}

/// How fast a delay slides to a new length: about a twentieth of a second.
const SLIDE: f32 = 0.05;

impl Chain {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            target: Master::default(),
            now: Master::default(),
            low: [0.0; 2],
            band: [0.0; 2],
            line: vec![[0.0; 2]; (rate * 2.0) as usize],
            at: 0,
            held: [0.0; 2],
            hold: 0.0,
            delay: Master::default().delay as f32,
            shape: (f32::NAN, 0.0, 0.0),
        }
    }

    pub fn set(&mut self, master: Master) {
        self.target = master;
        self.target.delay = master.delay.clamp(1, self.line.len() - 2);
    }

    pub fn process(&mut self, output: &mut [Frame]) {
        let glide = 1.0 - (-1.0 / (0.02 * self.rate)).exp();
        let slide = 1.0 - (-1.0 / (SLIDE * self.rate)).exp();
        for frame in output {
            for (now, target) in [
                (&mut self.now.filter, self.target.filter),
                (&mut self.now.echo, self.target.echo),
                (&mut self.now.crunch, self.target.crunch),
            ] {
                // Settles exactly, so a knob at rest costs nothing to work out again.
                *now = if (target - *now).abs() < 1e-5 {
                    target
                } else {
                    *now + (target - *now) * glide
                };
            }
            self.delay = slide_to(self.delay, self.target.delay as f32, slide);
            self.crunch(frame);
            self.filter(frame);
            self.echo(frame);
        }
    }

    fn crunch(&mut self, frame: &mut Frame) {
        let amount = self.now.crunch;
        if amount < 0.005 {
            return;
        }
        // Holds each sample longer, as an old converter would.
        self.hold += 1.0;
        let length = 1.0 + amount * amount * 14.0;
        if self.hold >= length {
            self.hold -= length;
            self.held = frame.map(|x| (x * (1.0 + amount * 3.0)).tanh());
        }
        let wet = (amount * 4.0).min(1.0);
        for (x, held) in frame.iter_mut().zip(self.held) {
            *x += (held * (1.0 - amount * 0.35) - *x) * wet;
        }
    }

    fn filter(&mut self, frame: &mut Frame) {
        let turn = self.now.filter * 2.0 - 1.0;
        if self.shape.0 != turn {
            let hertz = if turn < 0.0 {
                18_000.0 * 0.004f32.powf(-turn)
            } else {
                20.0 * 350f32.powf(turn)
            };
            let g = (std::f32::consts::PI * hertz.min(self.rate * 0.45) / self.rate).tan();
            self.shape = (turn, g, (turn.abs() * 20.0).min(1.0));
        }
        // Runs even when off, so it never starts with a click.
        let (_, g, wet) = self.shape;
        let damp = 0.9;
        for (side, x) in frame.iter_mut().enumerate() {
            let high =
                (*x - (damp + g) * self.band[side] - self.low[side]) / (1.0 + g * (g + damp));
            let band = g * high + self.band[side];
            let low = g * band + self.low[side];
            self.band[side] = g * high + band;
            self.low[side] = g * band + low;
            *x += (if turn < 0.0 { low } else { high } - *x) * wet;
        }
    }

    fn echo(&mut self, frame: &mut Frame) {
        let size = self.line.len();
        let old = read(&self.line, self.at, self.delay);
        let amount = self.now.echo;
        // What is in the line rings out after the knob is back at zero.
        let feed = amount.min(0.75);
        self.line[self.at] = [
            frame[0] * feed.sqrt() * 0.8 + old[1] * (0.35 + feed * 0.5),
            frame[1] * feed.sqrt() * 0.8 + old[0] * (0.35 + feed * 0.5),
        ];
        self.at = (self.at + 1) % size;
        frame
            .iter_mut()
            .zip(old)
            .for_each(|(x, old)| *x += old * 0.8);
    }
}

/// The echo every pad can send to. One line for all of them, so a tail rings on
/// when its pad is hit again; each repeat crosses sides and comes back darker.
pub struct Echo {
    line: Vec<Frame>,
    at: usize,
    delay: f32,
    target: usize,
    tone: Frame,
    slide: f32,
    /// Frames since anything could be heard went into the line.
    quiet: usize,
}

impl Echo {
    pub fn new(rate: f32) -> Self {
        Self {
            line: vec![[0.0; 2]; (rate * 2.0) as usize],
            at: 0,
            delay: rate * 0.375,
            target: (rate * 0.375) as usize,
            tone: [0.0; 2],
            quiet: usize::MAX,
            slide: 1.0 - (-1.0 / (SLIDE * rate)).exp(),
        }
    }

    pub fn set_delay(&mut self, frames: usize) {
        self.target = frames.clamp(1, self.line.len() - 2);
        // With nothing in the line there is nothing to click: the new time holds at once.
        if !self.ringing() {
            self.delay = self.target as f32;
        }
    }

    /// True while something sent to it can still be heard.
    pub fn ringing(&self) -> bool {
        // Anything still in the line comes out within one delay.
        self.quiet <= self.delay.ceil() as usize
    }

    /// Adds the echo of `sent` to `output`.
    pub fn process(&mut self, sent: &[Frame], output: &mut [Frame]) {
        let size = self.line.len();
        for (send, out) in sent.iter().zip(output) {
            self.delay = slide_to(self.delay, self.target as f32, self.slide);
            let old = read(&self.line, self.at, self.delay);
            for (tone, old) in self.tone.iter_mut().zip(old) {
                *tone += (old - *tone) * 0.35;
            }
            let new = [send[0] + self.tone[1] * 0.45, send[1] + self.tone[0] * 0.45];
            self.quiet = if new[0].abs().max(new[1].abs()) > AUDIBLE {
                0
            } else {
                self.quiet.saturating_add(1)
            };
            self.line[self.at] = new;
            self.at = (self.at + 1) % size;
            out[0] += old[0] * 0.7;
            out[1] += old[1] * 0.7;
        }
    }
}

/// Keeps everything the device plays under full level without distorting it: when the
/// pads add up to more than the ceiling, the whole mix is turned down for a moment,
/// fast enough to catch a hit and slow enough to let go without pumping. It looks at
/// nothing ahead, so it adds no delay; the soft clip after it rounds off whatever an
/// attack gets past it.
pub struct Limiter {
    gain: f32,
    catch: f32,
    let_go: f32,
}

/// Where the limiter holds the mix: just under where the soft clip starts to round off.
pub const CEILING: f32 = 0.79;

impl Limiter {
    pub fn new(rate: f32) -> Self {
        let over = |seconds: f32| 1.0 - (-1.0 / (seconds * rate)).exp();
        Self {
            gain: 1.0,
            catch: over(0.000_3),
            let_go: over(0.15),
        }
    }

    pub fn process(&mut self, audio: &mut [Frame]) {
        for frame in audio {
            let peak = frame[0].abs().max(frame[1].abs());
            let wanted = if peak > CEILING { CEILING / peak } else { 1.0 };
            let speed = if wanted < self.gain {
                self.catch
            } else {
                self.let_go
            };
            self.gain += (wanted - self.gain) * speed;
            // Lets go all the way, so a quiet mix passes untouched.
            if self.gain > 0.999 {
                self.gain = 1.0;
            }
            if self.gain < 1.0 {
                *frame = frame.map(|x| x * self.gain);
            }
        }
    }
}

/// Quieter than this, an echo is over: 80 dB down.
const AUDIBLE: f32 = 1e-4;

/// One step of a delay sliding to its new length, landing on it exactly.
fn slide_to(now: f32, target: f32, slide: f32) -> f32 {
    if (target - now).abs() < 0.01 {
        target
    } else {
        now + (target - now) * slide
    }
}

/// The line `delay` frames behind `at`, between frames when the delay is sliding.
fn read(line: &[Frame], at: usize, delay: f32) -> Frame {
    let size = line.len();
    let whole = delay as usize;
    let between = delay - whole as f32;
    let near = line[(at + size - whole) % size];
    if between == 0.0 {
        return near;
    }
    let far = line[(at + size - whole - 1) % size];
    [0, 1].map(|side: usize| near[side] + (far[side] - near[side]) * between)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32) -> Vec<Frame> {
        (0..24_000)
            .map(|i| [(i as f32 / 48_000.0 * hertz * std::f32::consts::TAU).sin() * 0.5; 2])
            .collect()
    }

    fn loud(audio: &[Frame]) -> f32 {
        audio[12_000..]
            .iter()
            .fold(0.0, |peak, frame| peak.max(frame[0].abs()))
    }

    fn through(master: Master, hertz: f32) -> f32 {
        let mut chain = Chain::new(48_000.0);
        chain.set(master);
        let mut audio = tone(hertz);
        chain.process(&mut audio);
        assert!(
            audio
                .iter()
                .flatten()
                .all(|x| x.is_finite() && x.abs() < 2.0)
        );
        loud(&audio)
    }

    #[test]
    fn off_changes_nothing() {
        let mut chain = Chain::new(48_000.0);
        let mut audio = tone(440.0);
        chain.process(&mut audio);
        assert_eq!(audio, tone(440.0));
    }

    #[test]
    fn filters_from_both_ends() {
        let filter = |filter| Master {
            filter,
            ..Master::default()
        };
        assert!(through(filter(0.1), 5000.0) < 0.05 && through(filter(0.1), 60.0) > 0.4);
        assert!(through(filter(0.9), 60.0) < 0.05 && through(filter(0.9), 15_000.0) > 0.4);
    }

    #[test]
    fn echoes_fade_away() {
        let mut chain = Chain::new(48_000.0);
        chain.set(Master {
            echo: 1.0,
            delay: 4800,
            ..Master::default()
        });
        chain.process(&mut tone(440.0));
        let mut rest = vec![[0.0; 2]; 48_000 * 8];
        chain.process(&mut rest);
        assert!(rest[..4800].iter().any(|x| x[0].abs() > 0.1));
        assert!(rest[48_000 * 7..].iter().all(|x| x[0].abs() < 0.01));
    }

    /// The largest jump from one sample to the next.
    fn steepest(audio: &[Frame]) -> f32 {
        audio
            .windows(2)
            .map(|pair| (pair[1][0] - pair[0][0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_new_delay_slides_in_without_a_click() {
        let mut echo = Echo::new(48_000.0);
        echo.set_delay(4800);
        let sent = tone(220.0);
        let mut out = vec![[0.0; 2]; sent.len()];
        echo.process(&sent[..12_000], &mut out[..12_000]);
        echo.set_delay(9000);
        echo.process(&sent[12_000..], &mut out[12_000..]);
        // A 220 Hz tone at this level never moves more than this between samples.
        let smooth = 0.5 * 220.0 * std::f32::consts::TAU / 48_000.0 * 3.0;
        assert!(
            steepest(&out[6000..]) < smooth,
            "{}",
            steepest(&out[6000..])
        );

        let mut chain = Chain::new(48_000.0);
        let set = |delay| Master {
            echo: 0.6,
            delay,
            ..Master::default()
        };
        chain.set(set(4800));
        let mut audio = tone(220.0);
        chain.process(&mut audio[..12_000]);
        chain.set(set(9000));
        chain.process(&mut audio[12_000..]);
        assert!(steepest(&audio[12_000..]) < smooth * 2.0);
    }

    #[test]
    fn the_echo_says_when_it_has_rung_out() {
        let mut echo = Echo::new(48_000.0);
        echo.set_delay(4800);
        assert!(!echo.ringing());
        let mut out = vec![[0.0; 2]; 100];
        echo.process(&[[0.5; 2]; 100], &mut out);
        assert!(echo.ringing());
        let mut rest = vec![[0.0; 2]; 48_000 * 4];
        echo.process(&vec![[0.0; 2]; rest.len()], &mut rest);
        assert!(!echo.ringing());
    }

    #[test]
    fn the_limiter_holds_a_loud_mix_without_bending_its_shape() {
        let peak = |audio: &[Frame]| audio.iter().fold(0.0f32, |p, f| p.max(f[0].abs()));
        let mut limiter = Limiter::new(48_000.0);
        let big: Vec<Frame> = tone(220.0).iter().map(|f| f.map(|x| x * 4.0)).collect();
        let mut out = big.clone();
        limiter.process(&mut out);
        let settled = &out[4800..];
        assert!(peak(settled) <= CEILING * 1.02, "{}", peak(settled));
        // Turned down evenly: what comes out is the tone, only quieter.
        let ratio = peak(settled) / 2.0;
        let bent = settled
            .iter()
            .zip(&big[4800..])
            .map(|(out, x)| (out[0] - x[0] * ratio).abs())
            .fold(0.0, f32::max);
        assert!(bent < 0.03, "{bent}");
        let mut quiet = tone(220.0);
        limiter.process(&mut vec![[0.0; 2]; 96_000]);
        limiter.process(&mut quiet);
        assert!(quiet == tone(220.0));
    }
}
