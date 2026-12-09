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
}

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
        }
    }

    pub fn set(&mut self, master: Master) {
        self.target = master;
        self.now.delay = master.delay.clamp(1, self.line.len() - 1);
    }

    pub fn process(&mut self, output: &mut [Frame]) {
        let glide = 1.0 - (-1.0 / (0.02 * self.rate)).exp();
        for frame in output {
            for (now, target) in [
                (&mut self.now.filter, self.target.filter),
                (&mut self.now.echo, self.target.echo),
                (&mut self.now.crunch, self.target.crunch),
            ] {
                *now += (target - *now) * glide;
            }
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
        // Runs even when off, so it never starts with a click.
        let hertz = if turn < 0.0 {
            18_000.0 * 0.004f32.powf(-turn)
        } else {
            20.0 * 350f32.powf(turn)
        };
        let g = (std::f32::consts::PI * hertz.min(self.rate * 0.45) / self.rate).tan();
        let damp = 0.9;
        let wet = (turn.abs() * 20.0).min(1.0);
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
        let old = self.line[(self.at + size - self.now.delay) % size];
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
    delay: usize,
    tone: Frame,
}

impl Echo {
    pub fn new(rate: f32) -> Self {
        Self {
            line: vec![[0.0; 2]; (rate * 2.0) as usize],
            at: 0,
            delay: (rate * 0.375) as usize,
            tone: [0.0; 2],
        }
    }

    pub fn set_delay(&mut self, frames: usize) {
        self.delay = frames.clamp(1, self.line.len() - 1);
    }

    /// Adds the echo of `sent` to `output`.
    pub fn process(&mut self, sent: &[Frame], output: &mut [Frame]) {
        let size = self.line.len();
        for (send, out) in sent.iter().zip(output) {
            let old = self.line[(self.at + size - self.delay) % size];
            for side in 0..2 {
                self.tone[side] += (old[side] - self.tone[side]) * 0.35;
            }
            self.line[self.at] = [send[0] + self.tone[1] * 0.45, send[1] + self.tone[0] * 0.45];
            self.at = (self.at + 1) % size;
            out[0] += old[0] * 0.7;
            out[1] += old[1] * 0.7;
        }
    }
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
}
