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
