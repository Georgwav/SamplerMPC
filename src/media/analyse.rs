//! Finds a sound's tempo and key.

use realfft::RealFftPlanner;

use super::tempo::note_name;

const HOP: usize = 512;
const SLOWEST: f64 = 60.0;
const FASTEST: f64 = 200.0;
/// Seconds looked at; more only takes longer.
const ENOUGH: usize = 90;
/// How much each note belongs to a major and a minor key, from its root up.
const MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Beats per minute, to a tenth. `None` if there is no steady beat.
pub fn tempo(mono: &[f32], rate: u32) -> Option<f64> {
    let onsets = onsets(&mono[..mono.len().min(ENOUGH * rate as usize)]);
    let frames = f64::from(rate) / HOP as f64;
    let mean = onsets.iter().sum::<f32>() / onsets.len().max(1) as f32;
    let onsets: Vec<f32> = onsets.iter().map(|x| x - mean).collect();
    // Sixteen beats of the slowest tempo, if it is that long.
    let longest = ((frames * 60.0 / SLOWEST * 16.0) as usize + 2).min(onsets.len() / 2);
    if (longest as f64) < frames * 60.0 / FASTEST * 8.0 {
        return None;
    }
    let alike = |lag: usize| -> f64 {
        onsets
            .iter()
            .zip(&onsets[lag..])
            .map(|(a, b)| f64::from(a * b))
            .sum::<f64>()
            / (onsets.len() - lag) as f64
    };
    let whole = alike(0);
    let alike: Vec<f64> = (0..=longest).map(alike).collect();
    // Between two lags, for tempos that fall between them.
    let at = |lag: f64| {
        let (low, part) = (lag.floor() as usize, lag.fract());
        alike
            .get(low + 1)
            .map_or(0.0, |next| alike[low] * (1.0 - part) + next * part)
    };
    let score = |bpm: f64| {
        let beat = frames * 60.0 / bpm;
        let away = (bpm / 118.0).log2() / 0.8;
        // A true beat also repeats every two and four.
        (at(beat) + at(beat * 2.0) + at(beat * 4.0) * 1.5) * (-0.5 * away * away).exp()
    };
    let steps = ((FASTEST - SLOWEST) * 10.0) as u32;
    let best = (0..=steps)
        .map(|step| SLOWEST + f64::from(step) / 10.0)
        .max_by(|a, b| score(*a).total_cmp(&score(*b)))?;
    if whole <= 0.0 || score(best) < whole * 0.25 {
        return None;
    }
    // Small errors add up over many beats, so those show the exact tempo.
    let far = |bpm: f64| {
        let beat = frames * 60.0 / bpm;
        [4.0, 8.0, 16.0]
            .iter()
            .map(|beats| at(beat * beats))
            .sum::<f64>()
    };
    (-20..=20)
        .map(|step| ((best * 10.0).round() + f64::from(step)) / 10.0)
        .max_by(|a, b| far(*a).total_cmp(&far(*b)))
        // Most music is made at a whole number.
        .map(|bpm| {
            if (bpm - bpm.round()).abs() < 0.15 {
                bpm.round()
            } else {
                bpm
            }
        })
}

/// How much new sound starts in each short moment.
fn onsets(mono: &[f32]) -> Vec<f32> {
    let there = RealFftPlanner::<f32>::new().plan_fft_forward(HOP * 2);
    let mut bins = there.make_output_vec();
    let mut last = vec![0.0f32; bins.len()];
    mono.windows(HOP * 2)
        .step_by(HOP)
        .map(|part| {
            let mut part = part.to_vec();
            shape(&mut part);
            // The sizes always fit.
            let _ = there.process(&mut part, &mut bins);
            let mut new = 0.0;
            for (bin, last) in bins.iter().zip(&mut last) {
                let loud = (1.0 + 10.0 * bin.norm()).ln();
                new += (loud - *last).max(0.0);
                *last = loud;
            }
            new
        })
        .collect()
}

fn shape(part: &mut [f32]) {
    let turn = std::f32::consts::TAU / part.len() as f32;
    for (i, x) in part.iter_mut().enumerate() {
        *x *= 0.5 - 0.5 * (i as f32 * turn).cos();
    }
}

/// Like "F# minor".
pub fn key(mono: &[f32], rate: u32) -> Option<String> {
    const SIZE: usize = 8192;
    let mono = &mono[..mono.len().min(ENOUGH * rate as usize)];
    let there = RealFftPlanner::<f32>::new().plan_fft_forward(SIZE);
    let mut bins = there.make_output_vec();
    let mut notes = [0.0f32; 12];
    for part in mono.windows(SIZE).step_by(SIZE) {
        let mut part = part.to_vec();
        shape(&mut part);
        let _ = there.process(&mut part, &mut bins);
        for (bin, value) in bins.iter().enumerate() {
            let hertz = bin as f32 * rate as f32 / SIZE as f32;
            if (80.0..2000.0).contains(&hertz) {
                let note = (12.0 * (hertz / 440.0).log2()).round() as i32 + 9;
                notes[note.rem_euclid(12) as usize] += value.norm();
            }
        }
    }
    let total: f32 = notes.iter().sum();
    if total < 1.0 {
        return None;
    }
    let fits = |shape: &[f32; 12], root: usize| {
        let (mean, middle) = (total / 12.0, shape.iter().sum::<f32>() / 12.0);
        (0..12)
            .map(|i| (notes[(root + i) % 12] - mean) * (shape[i] - middle))
            .sum::<f32>()
            / shape
                .iter()
                .map(|x| (x - middle).powi(2))
                .sum::<f32>()
                .sqrt()
    };
    (0..12)
        .flat_map(|root| {
            [
                (root, "major", fits(&MAJOR, root)),
                (root, "minor", fits(&MINOR, root)),
            ]
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(root, mode, _)| format!("{} {mode}", note_name(root as i32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    fn beat(bpm: f64) -> Vec<f32> {
        let step = 60.0 / bpm / 2.0;
        (0..RATE as usize * 20)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                let (number, since) = ((t / step) as usize, (t % step) as f32);
                let hertz = [60.0, 6000.0, 1800.0, 6000.0][number % 4];
                let loud = [1.0, 0.2, 0.7, 0.2][number % 4];
                (since * hertz * std::f32::consts::TAU).sin() * (-since * 30.0).exp() * loud
            })
            .collect()
    }

    #[test]
    fn finds_tempos() {
        for bpm in [84.0, 97.5, 120.0, 128.0, 140.0] {
            let found = tempo(&beat(bpm), RATE).unwrap();
            assert!((found - bpm).abs() < 0.4, "{bpm} came out as {found}");
        }
        assert_eq!(tempo(&vec![0.0; RATE as usize * 20], RATE), None);
        assert_eq!(tempo(&[0.1; 2000], RATE), None);
    }

    #[test]
    fn finds_keys() {
        let chord = |notes: &[f32]| -> Vec<f32> {
            let one = |t: f32| {
                notes
                    .iter()
                    .map(|hertz| (t * hertz * std::f32::consts::TAU).sin())
                    .sum::<f32>()
            };
            (0..RATE * 2)
                .map(|i| one(i as f32 / RATE as f32) * 0.2)
                .collect()
        };
        assert_eq!(
            key(&chord(&[261.63, 329.63, 392.0]), RATE).unwrap(),
            "C major"
        );
        assert_eq!(
            key(&chord(&[220.0, 261.63, 329.63]), RATE).unwrap(),
            "A minor"
        );
        assert_eq!(key(&[0.0; 9000], RATE), None);
    }
}
