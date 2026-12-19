//! What the every-key audit of the device asked for: a key never changes something without a
//! word on the screen, and a knob never changes something the page does not show.

use super::*;

fn app() -> App {
    let home = std::env::temp_dir().join(format!(
        "sampler-keys-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    let wake: worker::Wake = Arc::new(|| {});
    crate::app::test_kit::seed(&home);
    App::new(&home, None, 48_000, &wake)
}

fn shift(app: &mut App, key: Key) {
    app.press(Key::Shift);
    app.press(key);
}

#[test]
fn loop_says_what_the_pad_does_now() {
    let mut app = app();
    app.select(12);
    let name = app.name();
    shift(&mut app, Key::Open(Screen::Pad));
    assert_eq!(app.pad().unwrap().mode, PadMode::Loop);
    let hint = app.page().hint;
    assert!(hint.starts_with(&format!("{name} loops now")), "{hint}");
    assert!(
        hint.contains("A13") && hint.contains("SHIFT + PAD"),
        "{hint}"
    );
    shift(&mut app, Key::Open(Screen::Pad));
    assert_eq!(app.pad().unwrap().mode, PadMode::OneShot);
    assert!(app.page().hint.contains("plays once"));
    // An empty pad has nothing to loop, and says so instead of changing unseen.
    app.show_bank(7);
    shift(&mut app, Key::Open(Screen::Pad));
    let hint = app.page().hint;
    assert!(hint.starts_with("Nothing on H"), "{hint}");
}

#[test]
fn a_page_key_leaves_fx_pads() {
    let mut app = app();
    app.press(Key::Fx);
    assert!(app.xy);
    app.press(Key::Open(Screen::Steps));
    assert!(!app.xy, "FX PADS would hide the page that was asked for");
    assert_eq!(app.page().title, "STEPS");
    // The pads are the steps again.
    app.press_pad(4, 100);
    app.release_pad(4);
    assert!(app.has_hits(app.selection.pad));
}

#[test]
fn the_knobs_rest_on_beat() {
    let mut app = app();
    shift(&mut app, Key::Open(Screen::Song));
    assert_eq!(app.screen, Screen::Beats);
    assert!(app.dials().iter().all(|dial| dial.name.is_empty()));
    let was = app.project.clone();
    app.set_dial(0, 0.8);
    app.set_dial(1, 0.2);
    assert_eq!(app.project, was, "no pad is changed behind the list");
    assert!(app.popup.is_none());
    // Turning SELECT brings each row's own hint, not what was said on the way in.
    app.say("Beat is saved");
    app.turn_select(1);
    assert!(app.page().hint.starts_with("Push: a new beat"));
}

#[test]
fn select_picks_no_pad_where_no_pad_is_shown() {
    let mut app = app();
    app.select(0);
    for screen in [Screen::Export, Screen::Sample] {
        app.screen = screen;
        app.turn_select(5);
        assert_eq!(app.selection.pad, 0, "{screen:?}");
    }
}

#[test]
fn knob_rec_shows_the_knobs_it_records() {
    let mut app = app();
    shift(&mut app, Key::Auto);
    assert!(app.page().hint.starts_with("No knob moves to clear"));
    assert!(!app.auto);
    app.press(Key::Auto);
    assert!(app.auto);
    assert_eq!(app.screen, Screen::Master);
    let names: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
    assert_eq!(names, ["Filter", "Echo", "Crunch"]);
    let hint = app.page().hint;
    assert!(hint.contains("RECORD") && hint.contains("Filter"), "{hint}");
    // Its rows explain themselves, and the knobs with no name on Echo say nothing.
    app.turn_select(1);
    assert!(app.page().hint.starts_with("No knob moves yet"));
    app.turn_select(1);
    assert_eq!(app.page().hint, "Knob 1: how fast the echo repeats");
    app.set_dial(1, 0.5);
    assert!(app.popup.is_none());
}

#[test]
fn play_and_record_say_what_they_wait_for() {
    let mut app = app();
    app.press(Key::Play);
    assert!(app.page().hint.starts_with("Nothing to play yet"));
    app.press(Key::Stop);
    app.press(Key::Record);
    assert_eq!(app.recording, Recording::Armed);
    let hint = app.page().hint;
    assert!(hint.contains("starts on your first pad"), "{hint}");
    app.press(Key::Stop);
    // With a beat, PLAY has nothing to explain.
    app.press(Key::Open(Screen::Steps));
    app.press_pad(0, 100);
    app.release_pad(0);
    app.press(Key::Play);
    assert!(!app.page().hint.starts_with("Nothing to play"));
}
