//! MUTE and SOLO pick pads only on the page they were pressed on, and ERASE while MUTE is on
//! hears every pad again in one press.

use super::*;

fn app() -> App {
    let home = std::env::temp_dir().join(format!(
        "sampler-mute-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    let wake: worker::Wake = Arc::new(|| {});
    crate::app::test_kit::seed(&home);
    App::new(&home, None, 48_000, &wake)
}

fn muted(app: &App) -> usize {
    app.pads().iter().filter(|pad| pad.mute).count()
}

fn hits(app: &App) -> usize {
    (app.sequence().tracks.iter())
        .map(|track| track.events.len())
        .sum()
}

#[test]
fn a_page_key_ends_mute_so_steps_places_steps() {
    let mut app = app();
    app.press(Key::Mute);
    app.press(Key::Open(Screen::Steps));
    assert_ne!(app.pad_role(), PadRole::Mute);
    assert_eq!(app.page().hint, "Mute is off");
    for pad in [0, 4, 8, 12] {
        app.press_pad(pad, 100);
    }
    assert_eq!(muted(&app), 0, "no pad was muted on STEPS");
    assert_eq!(hits(&app), 4, "the four steps were placed");
}

#[test]
fn a_page_key_keeps_what_is_muted_and_says_so() {
    let mut app = app();
    app.press(Key::Mute);
    app.press_pad(2, 100);
    app.press(Key::Open(Screen::Mix));
    assert_ne!(app.pad_role(), PadRole::Mute);
    assert_eq!(muted(&app), 1, "the muted pad stays muted");
    assert_eq!(app.page().hint, "Mute keys off. Still muted: A03");
}

#[test]
fn a_page_key_ends_solo_picking_and_keeps_the_solo() {
    let mut app = app();
    app.press(Key::Shift);
    app.press(Key::Mute);
    app.press_pad(1, 100);
    assert_eq!(app.pad_role(), PadRole::Solo);
    app.press(Key::Open(Screen::Steps));
    assert_ne!(app.pad_role(), PadRole::Solo);
    assert!(app.solo.contains(&1), "the soloed pad stays soloed");
    assert!(app.page().hint.starts_with("Solo keys off"));
    app.press_pad(0, 100);
    assert_eq!(hits(&app), 1, "the pad placed a step");
}

#[test]
fn erase_in_mute_hears_every_pad_again_in_one_press() {
    let mut app = app();
    app.press(Key::Mute);
    for pad in 0..7 {
        app.press_pad(pad, 100);
    }
    assert_eq!(muted(&app), 7);
    let (_, leave) = app.banner().expect("MUTE is named");
    assert_eq!(leave, "ERASE: all pads play again. MUTE again: off");
    app.press(Key::Erase);
    assert_eq!(muted(&app), 0);
    assert_eq!(app.page().hint, "All pads play again. Mute is off");
    assert_eq!(
        app.pad_role(),
        PadRole::Play,
        "neither MUTE nor ERASE is on"
    );
    // One step of UNDO brings all seven back.
    app.press(Key::Undo);
    assert_eq!(muted(&app), 7);
}

#[test]
fn home_names_the_two_presses_that_unmute_all() {
    let mut app = app();
    app.press(Key::Mute);
    app.press_pad(2, 100);
    app.press(Key::Mute);
    let (_, how) = app.banner().expect("the muted pad is named");
    assert_eq!(how, "MUTE, then a muted pad: hear it again");
    app.press(Key::Mute);
    app.press_pad(3, 100);
    app.press(Key::Mute);
    let (what, how) = app.banner().expect("the muted pads are named");
    assert_eq!(what, "Muted: A03 A04");
    assert_eq!(how, "MUTE, then ERASE: all pads play again");
    app.press(Key::Mute);
    app.press(Key::Erase);
    assert!(app.banner().is_none());
}

#[test]
fn erase_in_mute_with_nothing_muted_is_still_erase() {
    let mut app = app();
    app.press(Key::Mute);
    app.press(Key::Erase);
    assert_eq!(app.pad_role(), PadRole::Erase);
}
