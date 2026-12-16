//! Finding hits and cutting a sound at them without clicks.

const ZERO_RADIUS: usize = 480;
const WINDOW: f64 = 0.01;
const MIN_GAP: usize = 9;
pub const MIN_SLICE: f64 = 0.05;

/// The nearest quiet upward zero crossing, so a cut there does not click.
pub fn snap_to_zero(data: &[f32], frame: usize) -> usize {
    if data.is_empty() {
        return frame;
    }
    let center = frame.min(data.len() - 1);
    let from = center.saturating_sub(ZERO_RADIUS).max(1);
    let to = (center + ZERO_RADIUS).min(data.len() - 1);
    let score = |index: usize| {
        let crossing = data[index - 1] <= 0.0 && data[index] >= 0.0;
        data[index].abs()
            + if crossing { 0.0 } else { 1.0 }
            + index.abs_diff(center) as f32 / (ZERO_RADIUS as f32 * 1000.0)
    };
    (from..=to)
        .min_by(|&a, &b| score(a).total_cmp(&score(b)))
        .unwrap_or(center)
}

/// The same, for stereo frames: looks only near `frame`, so it is cheap while dragging.
pub fn snap_frames(frames: &[[f32; 2]], frame: usize) -> usize {
    if frames.is_empty() {
        return frame;
    }
    let center = frame.min(frames.len() - 1);
    let from = center.saturating_sub(ZERO_RADIUS + 1);
    let to = (center + ZERO_RADIUS + 1).min(frames.len());
    let mono: Vec<f32> = frames[from..to]
        .iter()
        .map(|f| (f[0] + f[1]) / 2.0)
        .collect();
    from + snap_to_zero(&mono, center - from)
}

/// How readily a jump counts as a hit, 0 to 1, unless it is set.
pub const SENSE: f32 = 0.6;

/// Frames where hits start: windows that jump well above the recent average.
/// `sense` from 0 (only the biggest hits) to 1 (every small one).
pub fn hits(data: &[f32], rate: u32, sense: f32) -> Vec<usize> {
    let sense = sense.clamp(0.0, 1.0);
    // At SENSE these are 1.8 and 4%, as they always were.
    let jump = 3.0 - 2.0 * sense;
    let floor = 0.1 * (1.0 - sense);
    let window = ((f64::from(rate) * WINDOW).round() as usize).max(32);
    let energies: Vec<f32> = data
        .chunks(window)
        .map(|part| part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32)
        .collect();
    let loudest = energies.iter().copied().fold(0.0, f32::max);
    if loudest == 0.0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut average = 0.0;
    let mut last: Option<usize> = None;
    for (index, &energy) in energies.iter().enumerate() {
        let rested = last.is_none_or(|hit| index - hit >= MIN_GAP);
        if rested && energy > average * jump && energy > loudest * floor {
            found.push(index * window);
            last = Some(index);
        }
        average = average * 0.85 + energy * 0.15;
    }
    found
}

/// Back-to-back slices of `start..end`, cut at the markers. Too short ones join the one before.
pub fn slices(markers: &[usize], start: usize, end: usize, rate: u32) -> Vec<(usize, usize)> {
    let shortest = (MIN_SLICE * f64::from(rate)) as usize;
    let mut cuts = vec![start];
    let mut sorted = markers.to_vec();
    sorted.sort_unstable();
    for marker in sorted {
        if marker >= cuts[cuts.len() - 1] + shortest && marker + shortest <= end {
            cuts.push(marker);
        }
    }
    cuts.push(end);
    cuts.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

/// Parts `step` frames long from `start`, the last one shorter if it must be: by beats or bars.
pub fn every(start: usize, end: usize, step: usize) -> Vec<(usize, usize)> {
    let step = step.max(1);
    (start..end)
        .step_by(step)
        .map(|from| (from, (from + step).min(end)))
        .collect()
}

/// Equal parts, for chopping by count.
pub fn equal(start: usize, end: usize, parts: usize) -> Vec<(usize, usize)> {
    let at = |part: usize| start + (end - start) * part / parts.max(1);
    (0..parts).map(|part| (at(part), at(part + 1))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn beat(times: &[f64]) -> Vec<f32> {
        let mut data = vec![0.0; RATE as usize * 2];
        for time in times {
            let at = (time * f64::from(RATE)) as usize;
            for step in 0..4000.min(data.len() - at) {
                let t = step as f32 / RATE as f32;
                data[at + step] += (t * 200.0 * std::f32::consts::TAU).sin() * (-t * 40.0).exp();
            }
        }
        data
    }

    #[test]
    fn finds_every_hit() {
        let times = [0.1, 0.5, 0.9, 1.45];
        let found = hits(&beat(&times), RATE, SENSE);
        assert_eq!(found.len(), 4);
        for (frame, time) in found.iter().zip(times) {
            assert!((*frame as f64 / f64::from(RATE) - time).abs() < 0.02);
        }
        assert!(hits(&[0.0; 4800], RATE, SENSE).is_empty());
        // A quiet hit among loud ones is found only when listening closely.
        let mut data = beat(&[0.1, 0.9]);
        let soft = beat(&[0.5]);
        for (one, quiet) in data.iter_mut().zip(soft) {
            *one += quiet * 0.2;
        }
        assert_eq!(hits(&data, RATE, 0.0).len(), 2);
        assert_eq!(hits(&data, RATE, 1.0).len(), 3);
    }

    #[test]
    fn cuts_on_a_zero_crossing() {
        let data: Vec<f32> = (0..4800).map(|n| (n as f32 * 0.05).sin()).collect();
        assert!(data[snap_to_zero(&data, 1000)].abs() < 0.06);
        assert_eq!(snap_to_zero(&[], 7), 7);
        let stereo: Vec<[f32; 2]> = data.iter().map(|x| [*x, *x]).collect();
        let at = snap_frames(&stereo, 3000);
        assert!(at.abs_diff(3000) <= ZERO_RADIUS && data[at].abs() < 0.06);
        assert_eq!(snap_frames(&[], 7), 7);
    }

    #[test]
    fn slices_cover_everything_once() {
        let cut = slices(&[30_000, 10_000, 10_100, 47_900], 0, 48_000, RATE);
        assert_eq!(cut, [(0, 10_000), (10_000, 30_000), (30_000, 48_000)]);
        assert_eq!(equal(10, 110, 4), [(10, 35), (35, 60), (60, 85), (85, 110)]);
        assert_eq!(every(0, 250, 100), [(0, 100), (100, 200), (200, 250)]);
    }
}
