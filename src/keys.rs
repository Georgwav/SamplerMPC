//! The computer keys that play the device, in one table, so the keyboard, the menu bar and the
//! hover help always agree on which letter does what.

use winit::keyboard::KeyCode;

use crate::app::{Key, Screen};
use crate::device::stage::{Control, SELECT, VOLUME};

/// Keys for the sixteen pads, by where they are on the keyboard, whatever is printed on them.
pub const PADS: [(KeyCode, &str); 16] = [
    (KeyCode::KeyZ, "Z"),
    (KeyCode::KeyX, "X"),
    (KeyCode::KeyC, "C"),
    (KeyCode::KeyV, "V"),
    (KeyCode::KeyA, "A"),
    (KeyCode::KeyS, "S"),
    (KeyCode::KeyD, "D"),
    (KeyCode::KeyF, "F"),
    (KeyCode::KeyQ, "Q"),
    (KeyCode::KeyW, "W"),
    (KeyCode::KeyE, "E"),
    (KeyCode::KeyR, "R"),
    (KeyCode::Digit1, "1"),
    (KeyCode::Digit2, "2"),
    (KeyCode::Digit3, "3"),
    (KeyCode::Digit4, "4"),
];

/// How hard a pad key plays: as a firm hit, or soft with Option (Alt off the Mac) held.
pub const HARD: u8 = 110;
pub const SOFT: u8 = 60;

/// The strength of a hit from a pad key.
pub fn velocity(soft: bool) -> u8 {
    if soft { SOFT } else { HARD }
}

/// One device key on the computer keyboard.
pub struct Shortcut {
    pub code: KeyCode,
    pub key: Key,
    /// What to press on the computer keyboard, the modifier included.
    pub label: &'static str,
    /// What the device key is called in the menu bar.
    pub name: &'static str,
    /// Whether Alt (Option on a Mac) must be held too. The keys that change what the pads do sit
    /// among the pad keys, so a stray press while drumming must not switch them on.
    pub alt: bool,
}

const fn one(code: KeyCode, key: Key, label: &'static str, name: &'static str) -> Shortcut {
    Shortcut {
        code,
        key,
        label,
        name,
        alt: false,
    }
}

/// A device key that changes what the pads do, so it needs Alt (Option on a Mac) held.
const fn held(code: KeyCode, key: Key, label: &'static str, name: &'static str) -> Shortcut {
    Shortcut {
        code,
        key,
        label,
        name,
        alt: true,
    }
}

/// The modifier the pad-mode keys need, as it is named on this computer.
pub const ALT: &str = if cfg!(target_os = "macos") {
    "Option"
} else {
    "Alt"
};

/// The label of a key that needs `ALT` held, as "Option H" on a Mac and "Alt H" elsewhere.
macro_rules! alt {
    ($letter:literal) => {
        if cfg!(target_os = "macos") {
            concat!("Option ", $letter)
        } else {
            concat!("Alt ", $letter)
        }
    };
}

/// The device keys, grouped as they are listed in the menu bar.
pub const GROUPS: [(&str, &[Shortcut]); 4] = [
    (
        "Transport",
        &[
            one(KeyCode::Space, Key::Play, "Space", "Play"),
            one(KeyCode::Tab, Key::Record, "Tab", "Record"),
            one(KeyCode::KeyY, Key::Overdub, "Y", "Overdub"),
            one(KeyCode::Period, Key::Stop, ".", "Stop"),
            one(KeyCode::KeyT, Key::Tap, "T", "Tap Tempo"),
            one(KeyCode::Backquote, Key::Click, "`", "Metronome"),
        ],
    ),
    (
        "Screens",
        &[
            one(KeyCode::KeyU, Key::Open(Screen::Sounds), "U", "Sounds"),
            one(KeyCode::KeyI, Key::Open(Screen::Sample), "I", "Sample"),
            one(KeyCode::KeyO, Key::Open(Screen::Chop), "O", "Chop"),
            one(KeyCode::KeyP, Key::Open(Screen::Pad), "P", "Pad"),
            one(KeyCode::KeyJ, Key::Open(Screen::Steps), "J", "Steps"),
            one(KeyCode::KeyK, Key::Open(Screen::Mix), "K", "Mix"),
            one(KeyCode::KeyL, Key::Open(Screen::Song), "L", "Song"),
            one(KeyCode::Escape, Key::Back, "Esc", "Back"),
        ],
    ),
    (
        "Pads",
        &[
            one(KeyCode::KeyB, Key::Bank, "B", "Next Bank"),
            held(KeyCode::KeyG, Key::Repeat, alt!("G"), "Repeat"),
            held(KeyCode::BracketLeft, Key::Fx, alt!("["), "FX Pads"),
            held(KeyCode::KeyH, Key::Levels, alt!("H"), "Soft to Hard"),
            held(KeyCode::KeyN, Key::Notes, alt!("N"), "Notes"),
            held(KeyCode::Semicolon, Key::Full, alt!(";"), "Always Hard"),
            held(KeyCode::KeyM, Key::Mute, alt!("M"), "Mute"),
            // Delete alone must not turn ERASE on by surprise: it eats hits pad by pad.
            held(KeyCode::Backspace, Key::Erase, alt!("Delete"), "Erase"),
            one(KeyCode::Slash, Key::Copy, "/", "Copy"),
        ],
    ),
    (
        "Sequence",
        &[
            one(KeyCode::Quote, Key::Tc, "'", "Snap"),
            one(KeyCode::Comma, Key::Seq, ",", "Next Sequence"),
            one(KeyCode::BracketRight, Key::Auto, "]", "Knob Rec"),
        ],
    ),
];

/// Every device key that has a computer key, in menu order.
pub fn all() -> impl Iterator<Item = &'static Shortcut> {
    GROUPS.iter().flat_map(|(_, keys)| keys.iter())
}

/// The device key on a computer key, whether or not its modifier is held.
pub fn shortcut(code: KeyCode) -> Option<&'static Shortcut> {
    all().find(|one| one.code == code)
}

/// The device key a computer key presses, with Alt (Option on a Mac) held or not. A key that
/// changes what the pads do presses nothing without it.
pub fn key(code: KeyCode, alt: bool) -> Option<Key> {
    shortcut(code)
        .filter(|one| alt || !one.alt)
        .map(|one| one.key)
}

/// The pad a computer key plays.
pub fn pad(code: KeyCode) -> Option<usize> {
    PADS.iter().position(|(key, _)| *key == code)
}

/// What to press on the computer keyboard for a control, if anything.
pub fn label(control: Control) -> Option<&'static str> {
    match control {
        Control::Key(Key::Shift) => Some("Shift"),
        Control::Key(Key::Undo) => Some(if cfg!(target_os = "macos") {
            "Cmd Z"
        } else {
            "Ctrl Z"
        }),
        Control::Key(Key::Redo) => Some(if cfg!(target_os = "macos") {
            "Shift Cmd Z"
        } else {
            "Shift Ctrl Z"
        }),
        Control::Key(key) => all().find(|one| one.key == key).map(|one| one.label),
        Control::Pad(pad) => PADS.get(pad).map(|(_, label)| *label),
        Control::Knob(0) => Some("5 / 6"),
        Control::Knob(1) => Some("7 / 8"),
        Control::Knob(2) => Some("9 / 0"),
        Control::Knob(VOLUME) => Some("- / ="),
        Control::Knob(SELECT) => Some("Arrows, Return"),
        _ => None,
    }
}

/// The hover line for a control: its computer key first, so it is never cut off.
pub fn hint(control: Control, help: &str) -> String {
    match label(control) {
        Some(label) => format!("[{label}] {help}"),
        None => help.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_computer_key_does_two_things() {
        let mut codes: Vec<_> = all().map(|one| one.code).collect();
        codes.extend(PADS.iter().map(|(code, _)| *code));
        // The knobs, VOLUME and SELECT have keys of their own too (see `label`).
        codes.extend([
            KeyCode::Digit5,
            KeyCode::Digit6,
            KeyCode::Digit7,
            KeyCode::Digit8,
            KeyCode::Digit9,
            KeyCode::Digit0,
            KeyCode::Minus,
            KeyCode::Equal,
            KeyCode::ArrowUp,
            KeyCode::ArrowDown,
            KeyCode::ArrowLeft,
            KeyCode::ArrowRight,
            KeyCode::Enter,
        ]);
        let count = codes.len();
        codes.sort_by_key(|code| format!("{code:?}"));
        codes.dedup();
        assert_eq!(codes.len(), count);
    }

    #[test]
    fn every_device_key_shows_its_computer_key() {
        for key in [
            Key::Open(Screen::Sounds),
            Key::Open(Screen::Sample),
            Key::Open(Screen::Chop),
            Key::Open(Screen::Pad),
            Key::Open(Screen::Steps),
            Key::Open(Screen::Mix),
            Key::Open(Screen::Song),
            Key::Undo,
            Key::Redo,
            Key::Tap,
            Key::Bank,
            Key::Repeat,
            Key::Levels,
            Key::Notes,
            Key::Mute,
            Key::Erase,
            Key::Record,
            Key::Overdub,
            Key::Stop,
            Key::Play,
            Key::Shift,
            Key::Back,
            Key::Fx,
            Key::Auto,
            Key::Full,
            Key::Tc,
            Key::Seq,
            Key::Copy,
            Key::Click,
        ] {
            assert!(label(Control::Key(key)).is_some(), "{key:?}");
        }
        for pad in 0..16 {
            assert!(label(Control::Pad(pad)).is_some());
        }
    }

    #[test]
    fn hover_line_starts_with_the_key() {
        assert_eq!(
            hint(
                Control::Key(Key::Open(Screen::Sounds)),
                "SOUNDS: everything"
            ),
            "[U] SOUNDS: everything"
        );
        assert_eq!(hint(Control::Fader, "PAD LEVEL"), "PAD LEVEL");
    }

    #[test]
    fn pad_modes_need_alt_so_drumming_cannot_switch_them() {
        assert_eq!(key(KeyCode::KeyH, false), None);
        assert_eq!(key(KeyCode::KeyH, true), Some(Key::Levels));
        assert_eq!(key(KeyCode::KeyN, false), None);
        assert_eq!(key(KeyCode::KeyN, true), Some(Key::Notes));
        for code in [KeyCode::KeyG, KeyCode::Semicolon, KeyCode::BracketLeft] {
            assert_eq!(key(code, false), None, "{code:?}");
            assert!(key(code, true).is_some(), "{code:?}");
        }
        assert_eq!(
            key(KeyCode::Backspace, false),
            None,
            "Delete alone erases nothing"
        );
        assert_eq!(key(KeyCode::Backspace, true), Some(Key::Erase));
        // Keys that only start or open things still need nothing held.
        assert_eq!(key(KeyCode::Space, false), Some(Key::Play));
        let levels = label(Control::Key(Key::Levels)).unwrap();
        assert_eq!(levels, format!("{ALT} H"));
    }
}
