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

/// Keeps everything the device plays under the ceiling without distorting it. It hears
/// the mix a moment before it lets it out, so by the time a loud hit comes out the whole
/// mix is already turned down for it, smoothly: nothing ever comes out over the ceiling,
/// and a mix that stays under it comes out exactly as it went in. After a loud moment
/// it waits a little, so a low bass note keeps its shape, then lets go slowly enough
/// not to pump.
pub struct Limiter {
    /// The mix on its way out, and how far it was turned down as each frame came in.
    line: Vec<Frame>,
    levels: Vec<u32>,
    at: usize,
    /// All of `levels` added up: their average is what the frame going out is turned by.
    sum: u64,
    lowest: Lowest,
    level: f32,
    /// Frames it waits before letting go, and how many of them are left.
    hold: u32,
    wait: u32,
    let_go: f32,
}

/// Where the limiter holds the mix: 1 dB under full level, which leaves room for the
/// peaks a speaker makes between two samples.
pub const CEILING: f32 = 0.89;

/// How far ahead the limiter hears, how long it waits after a loud moment, and how
/// long it takes to let go, in seconds. The wait spans half a wave of the lowest bass,
/// so a long 808 is turned down evenly instead of once a wave; after it, letting go is
/// quick, so what plays under a kick is back before the ear misses it.
const AHEAD: f32 = 0.001_5;
const HOLD: f32 = 0.02;
const LET_GO: f32 = 0.04;

/// Full level for `levels`: whole numbers, so their sum never drifts.
const WHOLE: u32 = 1 << 24;

impl Limiter {
    pub fn new(rate: f32) -> Self {
        Self::hearing(rate, (AHEAD * rate).round() as usize)
    }

    /// One that hears `ahead` frames before it lets them out.
    pub(super) fn hearing(rate: f32, ahead: usize) -> Self {
        let span = ahead + 1;
        Self {
            line: vec![[0.0; 2]; span],
            levels: vec![WHOLE; span],
            at: 0,
            sum: span as u64 * u64::from(WHOLE),
            lowest: Lowest::new(span),
            level: 1.0,
            hold: (HOLD * rate) as u32,
            wait: 0,
            let_go: 1.0 - (-1.0 / (LET_GO * rate)).exp(),
        }
    }

    /// How many frames late everything comes out.
    pub fn latency(&self) -> usize {
        self.line.len() - 1
    }

    /// Forgets what was on its way out, so nothing old plays when sound comes back.
    pub fn clear(&mut self) {
        self.line.fill([0.0; 2]);
        self.levels.fill(WHOLE);
        self.sum = self.levels.len() as u64 * u64::from(WHOLE);
        self.lowest = Lowest {
            first: 0,
            count: 0,
            now: 0,
            queue: std::mem::take(&mut self.lowest.queue),
        };
        self.level = 1.0;
        self.wait = 0;
    }

    pub fn process(&mut self, audio: &mut [Frame]) {
        let span = self.line.len();
        let full = (span as u64 * u64::from(WHOLE)) as f64;
        for frame in audio {
            // A frame that is no number at all plays as silence, so it never gets out.
            if !(frame[0].is_finite() && frame[1].is_finite()) {
                *frame = [0.0; 2];
            }
            let peak = frame[0].abs().max(frame[1].abs());
            let needed = if peak > CEILING { CEILING / peak } else { 1.0 };
            // Never above what any frame still on its way out needs.
            let lowest = self.lowest.push(needed);
            if lowest <= self.level {
                self.level = lowest;
                self.wait = self.hold;
            } else if self.wait > 0 {
                self.wait -= 1;
            } else {
                let risen = self.level + (1.0 - self.level) * self.let_go;
                // Lets go all the way, so a quiet mix passes untouched.
                self.level = if risen > 0.999 { 1.0 } else { risen }.min(lowest);
            }
            // The average of the levels since the frame going out came in: it slides to
            // each new level and is there, at the latest, as the frame that needs it leaves.
            let level = (self.level * WHOLE as f32) as u32;
            self.sum = self.sum + u64::from(level) - u64::from(self.levels[self.at]);
            self.levels[self.at] = level;
            self.line[self.at] = *frame;
            self.at = (self.at + 1) % span;
            let gain = (self.sum as f64 / full) as f32;
            *frame = self.line[self.at].map(|x| x * gain);
        }
    }
}

/// The lowest of the last few values given to it, found without going through them all.
struct Lowest {
    /// The values that can still be the lowest, oldest first and rising, each with when
    /// it came.
    queue: Vec<(f32, u32)>,
    first: usize,
    count: usize,
    now: u32,
}

impl Lowest {
    /// The lowest of the last `span` values.
    fn new(span: usize) -> Self {
        Self {
            queue: vec![(1.0, 0); span],
            first: 0,
            count: 0,
            now: 0,
        }
    }

    fn push(&mut self, value: f32) -> f32 {
        let span = self.queue.len();
        // The oldest goes once it is `span` values back.
        if self.count > 0 && self.now.wrapping_sub(self.queue[self.first].1) as usize >= span {
            self.first = (self.first + 1) % span;
            self.count -= 1;
        }
        // Nothing that came before a lower value can be the lowest again.
        while self.count > 0 && self.queue[(self.first + self.count - 1) % span].0 >= value {
            self.count -= 1;
        }
        self.queue[(self.first + self.count) % span] = (value, self.now);
        self.count += 1;
        self.now = self.now.wrapping_add(1);
        self.queue[self.first].0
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

    fn peak(audio: &[Frame]) -> f32 {
        audio
            .iter()
            .flatten()
            .fold(0.0, |peak, x| peak.max(x.abs()))
    }

    /// Noise between -1 and 1, the same every time.
    fn noise(frames: usize) -> Vec<Frame> {
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        };
        (0..frames).map(|_| [next(), next()]).collect()
    }

    /// Everything that could get past a limiter: steps, single spikes, loud sines low
    /// and high, bursts of noise, and a kick out of silence.
    fn hard_cases(rate: f32) -> Vec<Vec<Frame>> {
        let sine = |hertz: f32, level: f32| -> Vec<Frame> {
            (0..rate as usize / 2)
                .map(|i| [(i as f32 / rate * hertz * std::f32::consts::TAU).sin() * level; 2])
                .collect()
        };
        let mut step = vec![[0.0; 2]; 1000];
        step.extend(vec![[4.0, -3.0]; 3000]);
        step.extend(vec![[0.5; 2]; 3000]);
        step.extend(vec![[-9.0, 0.1]; 2000]);
        let mut spikes = vec![[0.0; 2]; 6000];
        for (at, level) in [(0, 8.0), (1, -8.0), (500, 30.0), (571, 2.0), (573, -40.0)] {
            spikes[at] = [level, level * 0.3];
        }
        let mut bursts = Vec::new();
        for level in [3.0, 0.9, 12.0, 1.5] {
            bursts.extend(noise(700).iter().map(|f| f.map(|x| x * level)));
            bursts.extend(vec![[0.0; 2]; 900]);
        }
        let mut kick = vec![[0.0; 2]; rate as usize / 4];
        kick.extend((0..rate as usize / 4).map(|i| {
            let t = i as f32 / rate;
            let phase = 50.0 * t - 4.0 * ((-30.0 * t).exp() - 1.0);
            [(phase * std::f32::consts::TAU).cos() * (-9.0 * t).exp() * 3.0; 2]
        }));
        vec![
            step,
            spikes,
            bursts,
            kick,
            sine(45.0, 4.0),
            sine(1000.0, 4.0),
            sine(15_000.0, 4.0),
            sine(rate / 2.0 - 1.0, 4.0),
        ]
    }

    #[test]
    fn nothing_ever_comes_out_of_the_limiter_over_the_ceiling() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for (case, audio) in hard_cases(rate).into_iter().enumerate() {
                // One limiter for one case, and the same one for all of them in a row.
                for block in [1, 64, 509] {
                    let mut limiter = Limiter::new(rate);
                    let mut out = audio.clone();
                    out.chunks_mut(block).for_each(|part| limiter.process(part));
                    let mut rest = vec![[0.0; 2]; limiter.latency()];
                    limiter.process(&mut rest);
                    assert!(peak(&audio) > 1.0);
                    let over = peak(&out).max(peak(&rest));
                    assert!(over <= CEILING + 1e-6, "{rate} Hz, case {case}: {over}");
                }
            }
            let mut limiter = Limiter::new(rate);
            for mut audio in hard_cases(rate) {
                limiter.process(&mut audio);
                assert!(
                    peak(&audio) <= CEILING + 1e-6,
                    "{rate} Hz: {}",
                    peak(&audio)
                );
            }
        }
    }

    #[test]
    fn the_limiter_brings_the_loudest_peak_right_up_to_the_ceiling() {
        let mut limiter = Limiter::new(48_000.0);
        let mut audio = vec![[0.0; 2]; 2000];
        audio[100] = [-5.0, 1.0];
        limiter.process(&mut audio);
        let late = limiter.latency();
        assert!((audio[100 + late][0] + CEILING).abs() < 1e-5);
        assert!(
            (audio[100 + late][1] - CEILING / 5.0).abs() < 1e-5,
            "both sides turn down alike"
        );
    }

    #[test]
    fn a_mix_under_the_ceiling_comes_out_of_the_limiter_exactly_as_it_went_in() {
        assert_eq!(
            Limiter::new(48_000.0).latency(),
            72,
            "a millisecond and a half"
        );
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut limiter = Limiter::new(rate);
            let late = limiter.latency();
            let quiet: Vec<Frame> = noise(20_000)
                .iter()
                .map(|f| f.map(|x| x * CEILING))
                .collect();
            let mut out = quiet.clone();
            out.chunks_mut(100).for_each(|part| limiter.process(part));
            assert!(out[..late].iter().all(|frame| *frame == [0.0; 2]));
            assert!(out[late..] == quiet[..quiet.len() - late]);
            // And again once a loud moment is over.
            limiter.process(
                &mut noise(5000)
                    .iter()
                    .map(|f| f.map(|x| x * 6.0))
                    .collect::<Vec<_>>(),
            );
            limiter.process(&mut vec![[0.0; 2]; rate as usize]);
            let mut out = quiet.clone();
            limiter.process(&mut out);
            assert!(out[late..] == quiet[..quiet.len() - late], "{rate} Hz");
        }
    }

    #[test]
    fn a_frame_that_is_no_number_comes_out_of_the_limiter_as_silence() {
        let mut limiter = Limiter::new(48_000.0);
        let late = limiter.latency();
        let mut audio = vec![[0.25; 2]; 4000];
        audio[1000] = [f32::INFINITY, 0.25];
        audio[2000] = [0.25, f32::NAN];
        limiter.process(&mut audio);
        assert!(audio.iter().flatten().all(|x| x.is_finite()));
        assert!(audio[1000 + late] == [0.0; 2] && audio[2000 + late] == [0.0; 2]);
        // And everything around it plays on as it was.
        assert!(audio[1001 + late] == [0.25; 2] && audio[3999] == [0.25; 2]);
    }

    #[test]
    fn a_cleared_limiter_plays_nothing_old() {
        let mut limiter = Limiter::new(48_000.0);
        limiter.process(&mut vec![[3.0; 2]; 500]);
        limiter.clear();
        let mut after = vec![[0.5; 2]; 500];
        limiter.process(&mut after);
        let late = limiter.latency();
        assert!(after[..late].iter().all(|frame| *frame == [0.0; 2]));
        assert!(after[late..].iter().all(|frame| *frame == [0.5; 2]));
    }

    #[test]
    fn the_limiter_holds_a_loud_mix_without_bending_its_shape() {
        // A low bass note is the hardest: its waves are long enough to be followed.
        for hertz in [45.0, 220.0] {
            let mut limiter = Limiter::new(48_000.0);
            let late = limiter.latency();
            let big: Vec<Frame> = tone(hertz).iter().map(|f| f.map(|x| x * 4.0)).collect();
            let mut out = big.clone();
            limiter.process(&mut out);
            let settled = &out[4800 + late..];
            assert!(peak(settled) <= CEILING + 1e-6, "{}", peak(settled));
            assert!(peak(settled) > CEILING * 0.999, "{}", peak(settled));
            // Turned down evenly: what comes out is the tone, only quieter.
            let bent = settled
                .iter()
                .zip(&big[4800..])
                .map(|(out, x)| (out[0] - x[0] * CEILING / 2.0).abs())
                .fold(0.0, f32::max);
            assert!(bent < 0.002, "{hertz} Hz: {bent}");
        }
    }

    #[test]
    fn the_limiter_lets_go_soon_after_a_hit() {
        let mut limiter = Limiter::new(48_000.0);
        let mut audio = vec![[0.4; 2]; 48_000];
        audio[1000] = [2.0; 2];
        limiter.process(&mut audio);
        let late = limiter.latency();
        // Already turned down as the hit comes out, with no jump on the way there.
        assert!(audio[999 + late][0] < 0.4 * 0.5 && audio[1000 + late][0] <= CEILING + 1e-6);
        // From where the steady level has come out, the only steps are the hit's own.
        let steepest = audio[late..]
            .windows(2)
            .map(|pair| (pair[1][0] - pair[0][0]).abs());
        let jumps = steepest.filter(|jump| *jump > 0.01).count();
        assert_eq!(jumps, 2, "only the hit itself, up and down");
        // Half way back within a tenth of a second, all the way within one.
        assert!(audio[1000 + 4800][0] > 0.3, "{}", audio[1000 + 4800][0]);
        assert!(audio[47_000..].iter().all(|frame| *frame == [0.4; 2]));
    }
}
