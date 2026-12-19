//! Tempo and key arithmetic.

pub const MIN_SPEED: f64 = 0.25;
pub const MAX_SPEED: f64 = 4.0;
/// The twelve note names, from C.
pub const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Speed that brings `source` to `target`. Half and double time count as a
/// match, so a 70 BPM loop fits a 140 BPM beat without sounding sped up.
pub fn fit_speed(source: f64, target: f64) -> f64 {
    let mut ratio = target / source;
    // A tempo of nothing, or no tempo at all, fits as it is.
    if !ratio.is_finite() || ratio <= 0.0 {
        return 1.0;
    }
    while ratio > 1.5 {
        ratio /= 2.0;
    }
    while ratio < 0.75 {
        ratio *= 2.0;
    }
    ratio
}

/// A tempo written in a file's name, as in "Soul Loop 90bpm", "Keys 92 BPM" or "loop_90_Am".
pub fn tempo_in_name(name: &str) -> Option<f64> {
    let lower = name.to_lowercase();
    let bytes = lower.as_bytes();
    let likely = |bpm: f64| (50.0..=250.0).contains(&bpm).then_some(bpm);
    let mut at = 0;
    while at < bytes.len() {
        if !bytes[at].is_ascii_digit() || (at > 0 && bytes[at - 1].is_ascii_alphanumeric()) {
            at += 1;
            continue;
        }
        let start = at;
        while at < bytes.len() && (bytes[at].is_ascii_digit() || bytes[at] == b'.') {
            at += 1;
        }
        let Ok(number) = lower[start..at].trim_end_matches('.').parse::<f64>() else {
            continue;
        };
        let rest = lower[at..].trim_start_matches([' ', '-', '_']);
        if rest.starts_with("bpm") {
            if let Some(bpm) = likely(number) {
                return Some(bpm);
            }
        } else if start > 0
            && bytes[start - 1] == b'_'
            && bytes
                .get(at)
                .is_none_or(|next| *next == b'_' || *next == b'.')
            && let Some(bpm) = likely(number)
        {
            return Some(bpm);
        }
    }
    None
}

/// 0 for C up to 11 for B, from names such as "C#", "Eb" or "A minor".
pub fn pitch_class(key: &str) -> Option<i32> {
    let mut letters = key.trim_start().chars();
    let base: i32 = match letters.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let shift = match letters.next() {
        Some('#') => 1,
        Some('b') => -1,
        _ => 0,
    };
    Some((base + shift).rem_euclid(12))
}

/// Semitones from one key to another, the shorter way round.
pub fn key_distance(from: &str, to: &str) -> Option<i32> {
    let distance = (pitch_class(to)? - pitch_class(from)?).rem_euclid(12);
    Some(if distance > 6 {
        distance - 12
    } else {
        distance
    })
}

pub fn note_name(semitones: i32) -> &'static str {
    NOTES[semitones.rem_euclid(12) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_tempo_fits_as_it_is() {
        assert_eq!(fit_speed(0.0, 120.0), 1.0);
        assert_eq!(fit_speed(-90.0, 120.0), 1.0);
        assert_eq!(fit_speed(f64::NAN, 120.0), 1.0);
    }

    #[test]
    fn half_and_double_time_match() {
        assert_eq!(fit_speed(70.0, 140.0), 1.0);
        assert_eq!(fit_speed(140.0, 70.0), 1.0);
        assert!((fit_speed(100.0, 120.0) - 1.2).abs() < 1e-9);
    }

    #[test]
    fn a_tempo_in_a_name_is_found() {
        assert_eq!(tempo_in_name("Soul Loop 90bpm"), Some(90.0));
        assert_eq!(tempo_in_name("Keys 92 BPM"), Some(92.0));
        assert_eq!(tempo_in_name("Drums-87.5-bpm"), Some(87.5));
        assert_eq!(tempo_in_name("loop_90_Am"), Some(90.0));
        assert_eq!(tempo_in_name("break_128"), Some(128.0));
        assert_eq!(tempo_in_name("Soul Loop 2"), None);
        assert_eq!(tempo_in_name("Track 128"), None);
        assert_eq!(tempo_in_name("808"), None);
        assert_eq!(tempo_in_name("TR808_kick_1"), None);
        assert_eq!(tempo_in_name("loop 4bpm"), None);
    }

    #[test]
    fn keys_go_the_short_way() {
        assert_eq!(key_distance("C", "B"), Some(-1));
        assert_eq!(key_distance("A minor", "Eb"), Some(6));
        assert_eq!(key_distance("Cb", "B"), Some(0));
        assert_eq!(key_distance("?", "B"), None);
        assert_eq!(note_name(-1), "B");
    }
}
