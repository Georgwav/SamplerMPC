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
    fn keys_go_the_short_way() {
        assert_eq!(key_distance("C", "B"), Some(-1));
        assert_eq!(key_distance("A minor", "Eb"), Some(6));
        assert_eq!(key_distance("Cb", "B"), Some(0));
        assert_eq!(key_distance("?", "B"), None);
        assert_eq!(note_name(-1), "B");
    }
}
