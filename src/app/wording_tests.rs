//! Words a tester's every-key audit asked for: a key that acts says what it did, by name.

use super::*;

fn app() -> App {
    let home = std::env::temp_dir().join(format!(
        "sampler-words-{}-{:?}",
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
fn preview_says_what_is_heard() {
    let mut app = app();
    app.select(0);
    let name = app.name();
    shift(&mut app, Key::Play);
    assert_eq!(
        app.page().hint,
        format!("Preview: {name} (A01). STOP ends it")
    );
    // On SOUNDS it is the row under SELECT that is heard and named, not the pad.
    app.press(Key::Open(Screen::Sounds));
    app.row = 2;
    let row = (app.project.sounds.values().rev().nth(1)).map(|one| one.name.clone());
    shift(&mut app, Key::Play);
    assert_eq!(
        app.page().hint,
        format!("Preview: {}. STOP ends it", row.unwrap())
    );
}

#[test]
fn match_on_a_single_hit_says_what_match_is_for() {
    let mut app = app();
    app.select(0);
    let name = app.name();
    shift(&mut app, Key::Tap);
    assert_eq!(
        app.page().hint,
        format!("{name} is a single hit: nothing to match. MATCH fits a loop to 120 BPM")
    );
}

#[test]
fn undo_names_the_step() {
    let mut app = app();
    app.select(0);
    let name = app.name();
    app.press(Key::Open(Screen::Steps));
    app.press_pad(4, 100);
    app.release_pad(4);
    app.undo(true);
    assert_eq!(
        app.page().hint,
        format!("Undone: {name} step 5 is off again")
    );
    app.undo(false);
    assert_eq!(
        app.page().hint,
        format!("Redone: {name} step 5 is on again")
    );
    assert_eq!(undo_words("double"), "bar copy");
}

#[test]
fn song_says_which_sequence_became_which_part() {
    let mut app = app();
    app.press(Key::Open(Screen::Song));
    app.push_select();
    app.push_select();
    assert_eq!(
        app.page().hint,
        "Sequence 1 added as part 2. PLAY plays the song"
    );
    app.turn_select(1);
    app.turn_select(-1);
    let hint = app.page().hint;
    assert!(hint.ends_with("ERASE + push: delete Sequence 1"), "{hint}");
}

/// The device ships no sounds: a new beat starts with empty pads, HOME says how sounds
/// get here, and an empty pad says so when it is pressed.
#[test]
fn a_new_beat_starts_empty_and_says_how_sounds_get_here() {
    let home = std::env::temp_dir().join(format!("sampler-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let wake: worker::Wake = Arc::new(|| {});
    let mut app = App::new(&home, None, 48_000, &wake);
    assert!(app.project.sounds.is_empty());
    assert!(app.pads().iter().all(|pad| pad.layers.is_empty()));
    assert!(!home.join("Beat/audio").read_dir().unwrap().any(|_| true));
    let page = app.page();
    assert!(matches!(&page.body, crate::screen::Body::Words { big, .. } if big == "No sounds yet"));
    assert!(page.hint.starts_with("Drag sounds onto the window"));
    app.press_pad(0, 100);
    assert_eq!(app.page().hint, "This pad is empty. SOUNDS puts one on it");
    drop(app);
    let _ = std::fs::remove_dir_all(&home);
}
