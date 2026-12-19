//! REPEAT is never on with only its light to say so: off its own page the banner names it, and
//! Repeat turned up on the NOTES page ends with Notes.

use super::*;

fn app() -> App {
    let home = std::env::temp_dir().join(format!(
        "sampler-repeat-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    let wake: worker::Wake = Arc::new(|| {});
    crate::app::test_kit::seed(&home);
    App::new(&home, None, 48_000, &wake)
}

/// NOTES on, then its Repeat knob turned up.
fn notes_with_repeat(app: &mut App) {
    app.press(Key::Notes);
    assert_eq!(app.screen, Screen::Notes);
    app.turn_select(1);
    app.set_dial(2, 0.9);
    assert!(app.repeat.is_some(), "the NOTES page's Repeat knob");
}

#[test]
fn repeat_off_its_page_is_in_the_banner() {
    let mut app = app();
    app.press(Key::Repeat);
    assert_eq!(app.screen, Screen::Repeat);
    assert!(app.banner().is_none(), "its own page says it");
    app.back();
    assert_eq!(app.screen, Screen::Home);
    let (what, leave) = app.banner().expect("Repeat is named at HOME");
    assert_eq!(what, format!("Repeat {}", rate_words(app.repeat.unwrap())));
    assert_eq!(leave, "Hold a pad: it repeats. REPEAT again: off");
    // On another page too, and on STEPS, where the pads are steps, it waits.
    app.press(Key::Open(Screen::Mix));
    assert!(app.banner().unwrap().0.starts_with("Repeat "));
    app.press(Key::Open(Screen::Steps));
    let (what, leave) = app.banner().unwrap();
    assert!(what.ends_with(" waits"), "{what}");
    assert!(leave.ends_with("REPEAT again: off"), "{leave}");
    // The banner's way out at HOME turns it off, and then nothing is shown.
    app.press(Key::Open(Screen::Home));
    app.back();
    assert!(app.repeat.is_none());
    assert!(app.banner().is_none());
    assert_eq!(app.page().hint, "Repeat is off");
}

#[test]
fn repeat_joins_the_banner_of_another_mode() {
    let mut app = app();
    app.press(Key::Repeat);
    app.press(Key::Fx);
    let rate = rate_words(app.repeat.unwrap());
    let (what, leave) = app.banner().unwrap();
    assert_eq!(what, format!("FX pads + Repeat {rate}"));
    assert!(leave.contains("FX PADS again: off"), "{leave}");
    app.press(Key::Fx);
    app.press(Key::Open(Screen::Home));
    app.press(Key::Mute);
    assert_eq!(app.banner().unwrap().0, format!("Mute + Repeat {rate}"));
    app.press(Key::Mute);
    // NOTES and SOFT TO HARD already say the rate in their second line: it is not said twice.
    app.press(Key::Notes);
    let (what, leave) = app.banner().unwrap();
    assert!(!what.contains("Repeat"), "{what}");
    assert!(leave.starts_with(&format!("Repeat {rate}. ")), "{leave}");
}

#[test]
fn repeat_from_the_notes_knob_ends_with_notes() {
    let mut app = app();
    notes_with_repeat(&mut app);
    app.back();
    app.press(Key::Notes);
    assert!(app.scale.is_none());
    assert!(app.repeat.is_none(), "Repeat went with Notes");
    assert!(!app.latch);
    assert!(app.banner().is_none());
    assert_eq!(app.page().hint, "Notes are off, and their Repeat");
    // The REPEAT key's own Repeat stays when Notes go.
    app.press(Key::Repeat);
    app.press(Key::Notes);
    app.press(Key::Notes);
    assert!(app.repeat.is_some(), "REPEAT was pressed for itself");
    assert!(app.banner().is_some() || app.screen == Screen::Repeat);
}

#[test]
fn the_notes_hint_stops_asking_for_repeat_once_it_is_up() {
    let mut app = app();
    app.press(Key::Notes);
    app.turn_select(1);
    app.set_dial(1, 0.9);
    assert!(app.page().hint.starts_with("Turn Repeat up"));
    app.set_dial(2, 0.9);
    assert!(app.repeat.is_some());
    let hint = app.page().hint;
    assert!(!hint.contains("Turn Repeat up"), "{hint}");
    assert!(hint.starts_with("Repeat is on"), "{hint}");
}
