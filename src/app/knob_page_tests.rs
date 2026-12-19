//! What the knob audit of the device asked for: SHIFT + knob is the red print (TEMPO, SWING,
//! BARS) on SOUNDS too, SOUNDS names its knobs for what they act on, and SONG's knobs change
//! nothing the red words do not name.

use super::*;

fn app() -> App {
    let home = std::env::temp_dir().join(format!(
        "sampler-knob-pages-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    let wake: worker::Wake = Arc::new(|| {});
    crate::app::test_kit::seed(&home);
    App::new(&home, None, 48_000, &wake)
}

fn names(app: &mut App) -> [&'static str; 3] {
    app.page().dials.map(|dial| dial.name)
}

#[test]
fn sounds_names_its_knobs_for_what_is_heard_and_rests_the_third() {
    let mut app = app();
    app.press(Key::Open(Screen::Sounds));
    app.turn_select(1);
    assert_eq!(names(&mut app), ["Hear speed", "Hear pitch", ""]);
    assert_eq!(app.page().dials[2].value, "", "no dial is drawn for it");
    app.set_dial(0, 0.8);
    let popup = app.page().popup.expect("the turned knob shows big");
    assert_eq!(popup.name, "Hear speed");
    // The third knob has no job here: it says nothing, and changes nothing.
    let pad = app.pad().cloned();
    app.set_dial(2, 0.4);
    assert!(app.page().popup.is_none(), "{:?}", app.page().popup);
    assert_eq!(app.pad().cloned(), pad);
    // A click of the first knob still goes back to normal speed, as SOUND SPEED does.
    app.reset_dial(0);
    assert_eq!(app.page().dials[0].value, "1x");
}

#[test]
fn shift_is_the_red_print_on_sounds_as_everywhere() {
    let mut app = app();
    app.press(Key::Open(Screen::Sounds));
    app.turn_select(1);
    let heard = app.pending.hear;
    app.press(Key::Shift);
    assert!(app.page().shift, "the names turn red with SHIFT");
    assert_eq!(names(&mut app), ["Tempo", "Swing", "Bars"]);
    app.set_dial(0, 0.3);
    assert_eq!(app.sequence().tempo, 100.0);
    let popup = app.page().popup.expect("the turned knob shows big");
    assert_eq!(
        (popup.name.as_str(), popup.value.as_str()),
        ("Tempo", "100")
    );
    app.press(Key::Shift);
    app.set_dial(1, 0.4);
    assert_eq!(app.sequence().swing, 0.6);
    app.press(Key::Shift);
    app.set_dial(2, 0.0);
    assert_eq!(app.sequence().length, Length::Bars(1));
    assert_eq!(app.pending.hear, heard, "the preview is not touched");
    assert_eq!(app.screen, Screen::Sounds);
}

#[test]
fn song_knobs_are_tempo_beats_per_bar_and_bars_and_say_what_they_did() {
    let mut app = app();
    app.press(Key::Open(Screen::Song));
    assert_eq!(names(&mut app), ["Tempo", "Beats per bar", "Bars"]);
    let was = app.sequence().length;
    // The beats in a bar are set here and nowhere else, and it says what changed.
    app.set_dial(1, 0.25);
    assert_eq!(app.sequence().meter, (3, 4));
    let hint = app.page().hint;
    assert!(
        hint.contains("3 beats in a bar") && hint.contains("UNDO"),
        "{hint}"
    );
    app.press(Key::Undo);
    assert_eq!(app.sequence().meter, (4, 4));
    // Swing is SHIFT's here, as on every page.
    app.set_shift(true);
    assert_eq!(names(&mut app), ["Tempo", "Swing", "Bars"]);
    app.set_shift(false);
    app.set_dial(2, 0.6);
    let now = app.sequence().length;
    assert_ne!(now, was);
    let hint = app.page().hint;
    let name = app.sequence().name.clone();
    assert!(hint.starts_with(&format!("{name}: ")), "{hint}");
    assert!(hint.contains("bars now") && hint.contains("UNDO"), "{hint}");
    app.press(Key::Undo);
    assert_eq!(app.sequence().length, was, "UNDO puts the bars back");
    // Shorter than the beat: it says the hits are kept, and still offers UNDO.
    app.set_dial(2, 0.0);
    if app.sequence().length != was {
        let hint = app.page().hint;
        assert!(hint.contains("UNDO"), "{hint}");
    }
}
