//! What the knob audit of the small screen asked for: a knob that cannot act says why instead
//! of popping "= -", and the big popup spells a value out with its unit or in words.

use super::*;

fn app() -> App {
    let home = std::env::temp_dir().join(format!(
        "sampler-knob-units-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    let wake: worker::Wake = Arc::new(|| {});
    crate::app::test_kit::seed(&home);
    App::new(&home, None, 48_000, &wake)
}

fn popped(app: &mut App) -> (String, String) {
    let popup = app.page().popup.expect("a turned knob shows its value");
    (popup.name, popup.value)
}

#[test]
fn a_step_knob_with_no_step_says_what_to_do() {
    let mut app = app();
    app.press(Key::Open(Screen::Steps));
    assert_eq!(app.dials()[0].value, "-");
    app.set_dial(0, 0.7);
    assert!(app.page().popup.is_none(), "no \"Strength = -\"");
    let hint = app.page().hint;
    assert!(hint.starts_with("Strength: light a step first"), "{hint}");
}

#[test]
fn sense_says_it_needs_hits() {
    let mut app = app();
    app.select(12);
    app.press(Key::Open(Screen::Chop));
    app.row = 0;
    app.marks = None;
    app.parts = 5;
    app.set_dial(1, 0.3);
    assert!(app.page().popup.is_none());
    let hint = app.page().hint;
    assert!(hint.contains("Slices = Hits"), "{hint}");
    // At the hits it is a live knob again.
    app.parts = 0;
    app.set_dial(1, 0.3);
    assert_eq!(
        popped(&mut app),
        ("Sensitivity".to_owned(), "30%".to_owned())
    );
}

#[test]
fn pitch_and_fine_pop_up_with_their_unit() {
    let mut app = app();
    app.select(12);
    app.set_dial(1, 34.0 / 48.0);
    assert_eq!(app.dials()[1].value, "+10", "short under the knob");
    assert_eq!(
        popped(&mut app),
        ("Pitch".to_owned(), "+10 semitones".into())
    );
    app.set_dial(1, 25.0 / 48.0);
    assert_eq!(popped(&mut app).1, "+1 semitone");
    app.press(Key::Open(Screen::Pad));
    app.row = 3;
    app.set_dial(2, 0.57);
    assert_eq!(app.dials()[2].value, "+7");
    assert_eq!(popped(&mut app), ("Fine".to_owned(), "+7 cents".to_owned()));
}

#[test]
fn filter_tilt_and_warp_pop_up_in_words() {
    let mut app = app();
    app.select(12);
    app.press(Key::Open(Screen::Pad));
    app.row = 2;
    app.set_dial(0, 0.3);
    // The same plain words under the knob and in its popup.
    assert_eq!(app.dials()[0].value, "Darker 60");
    assert_eq!(popped(&mut app).1, "Darker 60");
    app.set_dial(0, 0.7);
    assert_eq!(popped(&mut app).1, "Brighter 40");
    app.set_dial(1, 1.0);
    assert_eq!(
        popped(&mut app),
        ("Tilt".to_owned(), "Brighter 12".to_owned())
    );
    app.set_dial(1, 0.0);
    assert_eq!(popped(&mut app).1, "Darker 12");
    app.row = 0;
    app.set_dial(2, 1.0);
    assert_eq!(app.dials()[2].value, "Vinyl");
    assert_eq!(
        popped(&mut app),
        ("Warp".to_owned(), "Like vinyl".to_owned())
    );
    app.set_dial(2, 0.0);
    assert_eq!(popped(&mut app).1, "Keeps pitch");
}

#[test]
fn swing_in_the_middle_is_off_and_sample_start_says_what_it_waits_for() {
    let mut app = app();
    app.press(Key::Open(Screen::Tempo));
    app.set_dial(1, 0.0);
    assert_eq!(popped(&mut app), ("Swing".to_owned(), "Off".to_owned()));
    app.set_dial(1, 1.0);
    assert_eq!(popped(&mut app).1, "75%");
    app.press(Key::Open(Screen::Sample));
    app.set_dial(1, 0.5);
    let (name, value) = popped(&mut app);
    assert_eq!(name, "Starts when louder than");
    assert!(value.ends_with(" dB"), "{value}");
    app.set_dial(1, 0.0);
    assert_eq!(
        popped(&mut app),
        ("Starts".to_owned(), "At once".to_owned())
    );
}
