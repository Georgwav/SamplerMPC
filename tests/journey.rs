//! Plays the device from the first click to opening the project again, without a window.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use samplermpc::app::{App, Key, Screen};
use samplermpc::audio::engine::{Engine, engine};
use samplermpc::media::files;
use samplermpc::screen::Body;

const RATE: u32 = 48_000;

struct Player {
    app: App,
    engine: Engine,
    home: PathBuf,
}

impl Player {
    fn new(name: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("samplermpc-journey-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Self::open(home)
    }

    fn open(home: PathBuf) -> Self {
        let (remote, engine) = engine(RATE);
        samplermpc::app::test_kit::seed(&home);
        let app = App::new(&home, Some(remote), RATE, &(Arc::new(|| {}) as Arc<_>));
        let mut player = Self { app, engine, home };
        player.until(|player| {
            player.app.press_pad(15, 127);
            let heard = player.run(0.01) > 0.01;
            player.app.release_pad(15);
            heard
        });
        player.app.press(Key::Stop);
        player.run(0.5);
        player.app.select(0);
        player
    }

    /// Lets time pass; returns the loudest moment.
    fn run(&mut self, seconds: f64) -> f32 {
        let mut block = [[0.0; 2]; 128];
        let mut peak = 0.0f32;
        for _ in 0..(seconds * f64::from(RATE) / 128.0) as usize {
            self.engine.process(&mut block);
            peak = block
                .iter()
                .flatten()
                .fold(peak, |peak, x| peak.max(x.abs()));
        }
        self.app.tick();
        peak
    }

    #[track_caller]
    fn until(&mut self, done: impl Fn(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            let page = self.app.page();
            let late = start.elapsed() > Duration::from_secs(180);
            assert!(!late, "waited too long at {:?}", (page.title, page.hint));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn tap(&mut self, pad: usize) -> f32 {
        self.app.press_pad(pad, 110);
        let peak = self.run(0.05);
        self.app.release_pad(pad);
        peak
    }

    fn events(&self) -> Vec<(u32, u8)> {
        let mut events: Vec<_> = self.app.sequence().tracks[0]
            .events
            .iter()
            .map(|one| (one.tick, one.pad))
            .collect();
        events.sort_unstable();
        events
    }
}

#[test]
fn record_a_beat_undo_it_and_find_it_again() {
    let mut player = Player::new("beat");
    for pad in 0..16 {
        assert!(player.tap(pad) > 0.02, "pad {pad} is silent");
        player.run(0.1);
    }
    player.app.press(Key::Stop);
    player.run(2.5);
    player.app.press(Key::Record);
    assert!(player.run(0.2) < 0.01, "it waits for the first pad");
    player.tap(0);
    player.run(0.45);
    player.tap(1);
    player.run(0.45);
    player.tap(0);
    player.app.press(Key::Record);
    assert_eq!(player.events(), [(0, 0), (960, 1), (1920, 0)]);
    // It plays back by itself: past the end and round again.
    player.run(2.9);
    assert!(player.run(0.2) > 0.1);
    player.app.press(Key::Stop);
    player.app.press(Key::Undo);
    assert!(player.events().is_empty());
    player.app.press(Key::Shift);
    player.app.press(Key::Undo);
    assert_eq!(player.events().len(), 3);
    player.app.save();
    let again = Player::open(player.home.clone());
    assert_eq!(again.events(), player.events());
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn master_knob_moves_are_recorded_played_back_and_erased() {
    let mut player = Player::new("moves");
    player.app.press(Key::Shift);
    player.app.press(Key::Open(Screen::Mix));
    assert_eq!(player.app.page().dials[0].name, "Filter");
    player.app.press(Key::Auto);
    player.app.press(Key::Record);
    player.tap(0);
    player.app.set_dial(0, 0.1);
    player.run(1.0);
    player.app.set_dial(0, 0.9);
    player.run(0.2);
    player.app.press(Key::Record);
    let moves = player.app.sequence().moves.clone();
    assert!(moves.len() >= 2, "{moves:?}");
    // A hand on the knob wins for a moment, then the recording takes it back.
    player.app.set_dial(0, 0.5);
    assert_eq!(player.app.page().dials[0].value, "Off");
    std::thread::sleep(Duration::from_millis(450));
    player.run(0.1);
    assert_ne!(player.app.page().dials[0].value, "Off");
    player.app.press(Key::Erase);
    player.app.set_dial(0, 0.5);
    player.app.press(Key::Erase);
    assert!(player.app.sequence().moves.is_empty());
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn the_whole_mix_opens_where_it_was_left() {
    let mut player = Player::new("whole-mix");
    player.app.press(Key::Shift);
    player.app.press(Key::Open(Screen::Mix));
    player.app.set_dial(2, 0.4);
    let crunch = player.app.page().dials[2].value.clone();
    assert_ne!(crunch, "0%");
    player.app.save();
    let mut again = Player::open(player.home.clone());
    again.app.press(Key::Shift);
    again.app.press(Key::Open(Screen::Mix));
    assert_eq!(again.app.page().dials[2].value, crunch);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn add_a_loop_and_chop_it_onto_pads() {
    let mut player = Player::new("chop");
    let file = player.home.join("My loop.wav");
    let hits: Vec<[f32; 2]> = (0..RATE as usize * 2)
        .map(|frame| {
            let t = (frame % 24_000) as f32 / RATE as f32;
            [(t * 900.0).sin() * (-t * 30.0).exp(); 2]
        })
        .collect();
    files::write(&file, &hits, RATE).unwrap();
    player.app.add_file(file);
    // It waits for a pad: the kit fills bank A, so it goes on the first of the next one.
    player.until(|player| {
        player.run(0.01);
        player
            .app
            .page()
            .banner
            .is_some_and(|(what, _)| what == "Press a pad: My loop")
    });
    assert_eq!(player.app.bank(), 1, "bank A is full: the pads show bank B");
    player.app.press_pad(0, 100);
    assert_eq!(player.app.page().title, "My loop");
    assert_eq!(player.app.selection.pad, 16);
    player.app.press(Key::Open(Screen::Chop));
    assert_eq!(player.app.page().title, "CHOP");
    assert_eq!(player.app.page().subject, "4 slices");
    // Push puts them on the next pad pressed: here the first of bank C, empty.
    player.app.push_select();
    assert!(player.app.page().banner.is_some());
    player.app.press(Key::Bank);
    player.app.press_pad(0, 100);
    assert!(player.app.page().banner.is_none());
    assert_eq!(player.app.selection.pad, 32);
    player.until(|player| player.tap(3) > 0.1);
    player.app.press(Key::Undo);
    // The loop played once when it went on its pad: it has ended by now.
    player.run(2.5);
    assert_eq!(player.tap(2), 0.0);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn knobs_always_change_the_sound_on_screen() {
    let mut player = Player::new("knobs");
    player.tap(4);
    player.app.set_dial(1, 1.0);
    assert_eq!(player.app.page().dials[1].value, "+24");
    // The turned value shows big for a moment, then the page comes back.
    let popup = player
        .app
        .page()
        .popup
        .expect("a turned knob shows its value");
    assert_eq!(
        (popup.name.as_str(), popup.value.as_str()),
        ("Pitch", "+24 semitones")
    );
    player.app.popup = None;
    assert!(player.app.page().popup.is_none());
    player.tap(5);
    let page = player.app.page();
    assert_eq!(
        (page.title.as_str(), page.dials[1].value.as_str()),
        ("Clap", "+0")
    );
    player.app.reset_dial(1);
    player.tap(4);
    assert_eq!(player.app.page().dials[1].value, "+24");
    player.app.reset_dial(1);
    assert_eq!(player.app.page().dials[1].value, "+0");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn every_screen_opens_closes_and_takes_every_click() {
    let mut player = Player::new("screens");
    for screen in [
        Screen::Sounds,
        Screen::Sample,
        Screen::Chop,
        Screen::Pad,
        Screen::Steps,
        Screen::Mix,
        Screen::Song,
    ] {
        player.app.press(Key::Open(screen));
        assert_eq!(player.app.screen, screen);
        let page = player.app.page();
        assert!(!page.title.is_empty() && !page.hint.is_empty());
        for turn in [0.0, 0.3, 0.7, 1.0] {
            (0..3).for_each(|dial| player.app.set_dial(dial, turn));
        }
        for spot in 0..60 {
            player.app.screen = screen;
            player.app.turn_select(1);
            player
                .app
                .click_screen((spot % 10) as f32 / 9.0, (spot / 10) as f32 / 5.0);
            player.app.page();
        }
        player.app.screen = screen;
        player.app.press(Key::Back);
        assert_eq!(player.app.screen, Screen::Home);
    }
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn steps_are_drawn_with_the_pads() {
    let mut player = Player::new("steps");
    player.tap(1);
    player.app.press(Key::Open(Screen::Steps));
    for pad in [4, 12] {
        player.app.press_pad(pad, 100);
        player.app.release_pad(pad);
    }
    assert_eq!(player.events(), [(960, 1), (2880, 1)]);
    let Body::Steps { steps, .. } = player.app.page().body else {
        panic!()
    };
    assert!(steps[4] > 0.5 && steps[12] > 0.5 && steps[5] == 0.0);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_bar_of_three_four_has_twelve_steps() {
    let mut player = Player::new("meter");
    player.tap(1);
    player.app.press(Key::Open(Screen::Song));
    player.app.set_dial(1, 0.25);
    assert_eq!(player.app.page().dials[1].value, "3/4");
    assert_eq!(player.app.sequence().ticks(), 3 * 960);
    player.app.press(Key::Open(Screen::Steps));
    // The thirteenth pad is past the end of the bar and writes nothing.
    for pad in [11, 12] {
        player.app.press_pad(pad, 100);
        player.app.release_pad(pad);
    }
    assert_eq!(player.events(), [(2640, 1)]);
    let Body::Steps { steps, .. } = player.app.page().body else {
        panic!()
    };
    assert_eq!(steps.len(), 12);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn the_device_samples_itself() {
    let mut player = Player::new("sample");
    player.app.press(Key::Open(Screen::Sample));
    // Someone with a file who pressed SAMPLE is told where files go.
    assert!(
        player
            .app
            .page()
            .hint
            .contains("Have a file? Drag it onto the window")
    );
    player.app.set_dial(0, 1.0);
    player.app.push_select();
    player.run(0.3);
    let Body::Meter { big, small, .. } = player.app.page().body else {
        panic!("SAMPLE shows the input's meter while it listens")
    };
    assert_eq!(
        (big.as_str(), small.as_str()),
        ("Listening", "Starts with the first sound from this device")
    );
    player.tap(0);
    player.run(0.4);
    assert!(
        player.app.page().subject.starts_with("Recording 0.4"),
        "{}",
        player.app.page().subject
    );
    player.app.push_select();
    // The take waits for the pad pressed.
    player.until(|player| {
        player.run(0.01);
        player
            .app
            .page()
            .banner
            .is_some_and(|(what, _)| what == "Press a pad: Take")
    });
    player.app.press_pad(0, 100);
    assert_eq!(player.app.selection.pad, 16);
    let sound = player.app.selection.sound_of(&player.app.project);
    assert_eq!(sound.unwrap().name, "Take");
    player.run(1.0);
    player.until(|player| player.tap(0) > 0.1);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// A short tone, as a file.
fn tone_file(path: &std::path::Path) {
    let tone: Vec<_> = (0..4800)
        .map(|i| [(i as f32 * 0.05).sin() * 0.5; 2])
        .collect();
    files::write(path, &tone, RATE).unwrap();
}

/// Every pad in use but `empty`.
fn fill_pads(player: &mut Player, empty: impl Fn(usize) -> bool) {
    let kick = pad_of(player, 0);
    for program in player.app.project.programs.values_mut() {
        for (index, pad) in program.pads.iter_mut().enumerate() {
            *pad = if empty(index) {
                Default::default()
            } else {
                kick.clone()
            };
        }
    }
}

fn drop_and_wait(player: &mut Player, paths: Vec<PathBuf>, done: &str) {
    player.app.add_files(paths);
    player.until(|player| {
        player.run(0.01);
        player.app.page().hint.starts_with(done)
    });
}

#[test]
fn a_dropped_folder_of_drums_is_a_kit_on_the_first_empty_bank() {
    let mut player = Player::new("kit");
    let drums = player.home.join("My Drums");
    std::fs::create_dir_all(&drums).unwrap();
    for name in ["Snare", "Open Hat", "Kick", "Hat", "Clap", "808"] {
        tone_file(&drums.join(format!("{name}.wav")));
    }
    std::fs::write(drums.join("broken.wav"), b"not a sound").unwrap();
    // Without the broken file it says UNDO too.
    let clean = player.home.join("Clean");
    std::fs::create_dir_all(&clean).unwrap();
    for name in ["Snare", "Open Hat", "Kick", "Hat", "Clap", "808"] {
        tone_file(&clean.join(format!("{name}.wav")));
    }
    let sounds = player.app.project.sounds.len();
    let undo_before = player.app.project.clone();
    drop_and_wait(&mut player, vec![drums], "My Drums");
    // Said whole on the hint line: the pad map (hold SHIFT) names the rest.
    let hint = player.app.page().hint;
    assert_eq!(
        hint,
        "My Drums on bank B: Kick on 1. SHIFT shows every pad (1 could not be read)"
    );
    assert!(samplermpc::screen::fits_said(&hint), "{hint}");
    assert_eq!(player.app.project.sounds.len(), sounds + 6);
    // Bank A keeps the starter kit; bank B has them from pad 1 as a drum machine would, kick
    // first, and shows.
    assert_eq!(player.app.bank(), 1);
    assert_eq!(player.app.selection.pad, 16);
    let name_on = |player: &Player, pad: usize| {
        let layer = pad_of(player, pad).layers.first().cloned();
        layer.map(|layer| player.app.project.sounds[&layer.sound].name.clone())
    };
    let kit: Vec<_> = (16..22).filter_map(|pad| name_on(&player, pad)).collect();
    assert_eq!(kit, ["Kick", "Snare", "Clap", "Hat", "Open Hat", "808"]);
    assert!(pad_of(&player, 22).layers.is_empty());
    player.until(|player| player.tap(0) > 0.02);
    // SOUNDS lists the newest first: the six read as on the pads.
    let listed: Vec<_> = (player.app.project.listed().iter().take(6))
        .map(|id| player.app.project.sounds[id].name.clone())
        .collect();
    assert_eq!(listed, kit);
    // One UNDO takes them all off the pads and out of SOUNDS.
    player.app.press(Key::Undo);
    assert_eq!(player.app.project.sounds, undo_before.sounds);
    assert_eq!(player.app.project.programs, undo_before.programs);
    drop_and_wait(&mut player, vec![clean], "Clean");
    let hint = player.app.page().hint;
    assert_eq!(
        hint,
        "Clean on bank B: Kick on 1. SHIFT shows every pad. UNDO takes them off"
    );
    assert!(samplermpc::screen::fits_said(&hint), "{hint}");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_kit_takes_a_run_of_empty_pads_or_stays_in_sounds() {
    let mut player = Player::new("kit-room");
    let pack = player.home.join("Pack");
    std::fs::create_dir_all(&pack).unwrap();
    for name in ["c", "a", "b"] {
        tone_file(&pack.join(format!("{name}.wav")));
    }
    // No empty bank, but pads 7-9 of bank C are free.
    fill_pads(&mut player, |pad| {
        (38..41).contains(&pad) || pad % 5 == 0 && pad > 47
    });
    drop_and_wait(&mut player, vec![pack.clone()], "Pack");
    assert_eq!(
        player.app.page().hint,
        "Pack on bank C: a on 7, b on 8, c on 9. UNDO takes them off"
    );
    assert_eq!(player.app.bank(), 2);
    // No three empty pads in a row anywhere: SOUNDS only, and it says so.
    fill_pads(&mut player, |pad| pad % 2 == 1);
    let pads = player.app.project.programs.clone();
    drop_and_wait(&mut player, vec![pack], "Added");
    assert_eq!(
        player.app.page().hint,
        "Added 3 sounds. No 3 empty pads in a row: they are in SOUNDS, under Files"
    );
    assert_eq!(player.app.project.programs, pads);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_dropped_sample_pack_goes_into_sounds_not_onto_pads() {
    let mut player = Player::new("pack");
    let pack = player.home.join("Pack");
    std::fs::create_dir_all(pack.join("Drums")).unwrap();
    for at in 0..17 {
        tone_file(&pack.join(format!("Drums/hit {at}.wav")));
    }
    let sounds = player.app.project.sounds.len();
    drop_and_wait(&mut player, vec![pack], "Added");
    assert_eq!(
        player.app.page().hint,
        "Added 17 sounds. They are in SOUNDS, under Files"
    );
    assert_eq!(player.app.project.sounds.len(), sounds + 17);
    // Bank B stays empty: nothing was put on a pad.
    assert_eq!(player.app.selection.pad, 0);
    assert!(
        player
            .app
            .project
            .programs
            .values()
            .all(|program| { program.pads[16..].iter().all(|pad| pad.layers.is_empty()) })
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// One sound dropped waits for a pad: the pads show a bank with empty ones, and with none
/// left a press replaces, which UNDO gives back.
#[test]
fn one_dropped_sound_shows_a_bank_with_empty_pads() {
    let mut player = Player::new("one-drop");
    let file = player.home.join("Loop.wav");
    std::fs::create_dir_all(&player.home).unwrap();
    tone_file(&file);
    player.app.add_files(vec![file.clone()]);
    player.until(|player| {
        player.run(0.01);
        player.app.page().banner.is_some()
    });
    let (what, leave) = player.app.page().banner.unwrap();
    assert_eq!(what, "Press a pad: Loop");
    assert!(
        leave.starts_with("Blinking pads on bank B are empty"),
        "{leave}"
    );
    assert!(!leave.contains("BACK"), "{leave}");
    assert_eq!(player.app.bank(), 1);
    player.app.press(Key::Back);
    assert!(player.app.page().banner.is_none(), "BACK still cancels");
    // Every pad used: a press replaces, and one UNDO gives the old sound back.
    fill_pads(&mut player, |_| false);
    let before = player.app.project.clone();
    player.app.add_files(vec![file]);
    player.until(|player| {
        player.run(0.01);
        player.app.page().banner.is_some()
    });
    let (_, leave) = player.app.page().banner.unwrap();
    assert!(
        leave.starts_with("Every pad is used: press a pad to replace its sound"),
        "{leave}"
    );
    player.app.press_pad(2, 100);
    assert!(player.app.page().banner.is_none());
    assert!(player.app.page().hint.contains("UNDO"));
    player.app.press(Key::Undo);
    assert_eq!(player.app.project.programs, before.programs);
    assert_eq!(player.app.project.sounds, before.sounds);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// CHOP while a dropped sound waits: it goes on the first empty pad and CHOP opens on it.
/// Another page key keeps it in SOUNDS only.
#[test]
fn chop_while_a_dropped_sound_waits_chops_that_sound() {
    let mut player = Player::new("drop-chop");
    let file = player.home.join("Soul Loop.wav");
    std::fs::create_dir_all(&player.home).unwrap();
    tone_file(&file);
    let wait = |player: &mut Player| {
        player.until(|player| {
            player.run(0.01);
            player.app.page().banner.is_some()
        })
    };
    let a09 = pad_of(&player, 8);
    player.app.add_files(vec![file.clone()]);
    wait(&mut player);
    player.app.press(Key::Open(Screen::Chop));
    assert_eq!(player.app.screen, Screen::Chop);
    assert_eq!(player.app.selection.pad, 16);
    let sound = player.app.selection.sound_of(&player.app.project);
    assert_eq!(sound.unwrap().name, "Soul Loop");
    assert_eq!(
        player.app.page().hint,
        "Soul Loop is on pad B01. Push SELECT to put its slices on pads"
    );
    assert!(player.app.page().banner.is_none());
    assert_eq!(pad_of(&player, 8), a09, "the starter kit is untouched");
    // One UNDO takes it off the pad and out of SOUNDS.
    let sounds = player.app.project.sounds.len();
    player.app.press(Key::Undo);
    assert_eq!(player.app.project.sounds.len(), sounds - 1);
    assert!(pad_of(&player, 16).layers.is_empty());
    // STEPS while one waits: it stays in SOUNDS, on no pad, and STEPS opens.
    player.app.press(Key::Open(Screen::Chop));
    player.app.add_files(vec![file]);
    wait(&mut player);
    player.app.press(Key::Open(Screen::Steps));
    assert_eq!(player.app.screen, Screen::Steps);
    assert!(player.app.page().banner.is_none());
    assert_eq!(
        player.app.page().hint,
        "Soul Loop stays in SOUNDS, on no pad"
    );
    assert_eq!(player.app.project.sounds.len(), sounds);
    assert!(pad_of(&player, 16).layers.is_empty());
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_missing_file_is_noticed_and_found_again() {
    let mut player = Player::new("missing");
    let tone: Vec<_> = (0..9600)
        .map(|i| [(i as f32 * 0.05).sin() * 0.5; 2])
        .collect();
    let file = player.home.join("Bell.wav");
    files::write(&file, &tone, RATE).unwrap();
    player.app.add_file(file.clone());
    player.until(|player| {
        player.run(0.01);
        player.app.page().hint.contains("is in SOUNDS")
    });
    player.app.save();
    let home = player.home.clone();
    drop(player);
    std::fs::remove_file(home.join("Beat/audio/Bell.wav")).unwrap();
    let mut player = Player::open(home);
    assert_eq!(
        player.app.page().hint,
        "1 sound is missing. Find it in SOUNDS"
    );
    let (&id, _) = player
        .app
        .project
        .sounds
        .iter()
        .find(|(_, sound)| sound.name == "Bell")
        .unwrap();
    player.app.find_file(id, file);
    player.until(|player| {
        player.run(0.01);
        player.app.page().hint == "Bell is back"
    });
    assert!(
        player
            .home
            .join("Beat")
            .join(&player.app.project.sounds[&id].file)
            .is_file()
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_project_is_renamed_and_copied_with_its_folder() {
    use samplermpc::app::TextKey;
    let mut player = Player::new("rename");
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(3, 100);
    player.app.open_project_sheet(true);
    player.app.type_text(TextKey::Text("Night drive".into()));
    player.app.type_text(TextKey::Done);
    assert_eq!(player.app.project.name, "Night drive");
    assert!(player.home.join("Night drive/project.json").is_file());
    assert!(!player.home.join("Beat").exists());
    let events = player.events();
    player.app.duplicate_project();
    assert_eq!(player.app.project.name, "Night drive copy");
    assert_eq!(player.events(), events);
    assert!(player.home.join("Night drive copy/project.json").is_file());
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn export_writes_the_mix_and_every_pad() {
    let mut player = Player::new("export");
    player.tap(0);
    player.app.press(Key::Open(Screen::Steps));
    (0..3).for_each(|beat| player.app.press_pad(beat * 4, 120));
    player.app.export_choice.pads = true;
    player.app.export();
    let folder = player.home.join("Beat/exports/Beat");
    player.until(|player| {
        player.run(0.01);
        player.app.page().hint.starts_with("Exported")
    });
    let mix = files::read(&folder.join("Beat.wav")).unwrap();
    let kick = files::read(&folder.join("A01 Kick.wav")).unwrap();
    // A new beat is one bar: at 120 that is two seconds.
    assert!(mix.frames.len() >= RATE as usize * 2 && mix.frames == kick.frames);
    assert!(mix.frames[..4800].iter().any(|frame| frame[0].abs() > 0.2));
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn projects_stay_apart() {
    let mut player = Player::new("projects");
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(3, 100);
    assert_eq!(player.app.projects()[0].0, "New project");
    player.app.choose_project(0);
    assert_eq!(player.app.project.name, "Beat 2");
    assert!(player.events().is_empty());
    // A new beat brings no sounds of its own: its pads are empty and silent.
    assert!(player.tap(0) < 0.01);
    assert_eq!(
        player.app.page().hint,
        "This pad is empty. SOUNDS puts one on it"
    );
    let beat = player.app.projects().iter().position(|row| row.0 == "Beat");
    player.app.choose_project(beat.unwrap());
    assert_eq!(
        (player.app.project.name.as_str(), player.events().len()),
        ("Beat", 1)
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn copy_solo_layers_and_chords() {
    let mut player = Player::new("more");
    player.tap(0);
    player.app.press(Key::Copy);
    player.app.press_pad(5, 100);
    assert_eq!(
        (player.app.selection.pad, player.app.page().title.as_str()),
        (5, "Kick")
    );
    player.app.press(Key::Shift);
    player.app.press(Key::Mute);
    player.app.press_pad(1, 100);
    player.run(1.0);
    player.app.press(Key::Mute);
    player.app.press(Key::Back);
    player.app.press(Key::Open(Screen::Sounds));
    player.app.turn_select(1);
    player.app.set_shift(true);
    player.app.push_select();
    player.app.set_shift(false);
    player.app.press(Key::Open(Screen::Pad));
    player.app.turn_select(5);
    assert_eq!(player.app.page().dials[0].value, "2 of 2");
    player.app.press(Key::Shift);
    player.app.press(Key::Notes);
    player.app.press(Key::Record);
    player.app.press_pad(0, 100);
    player.run(0.1);
    assert_eq!(player.events().len(), 3, "a chord is three notes");
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// Needs the splitter's download, so it only runs when asked: `cargo test -- --ignored`
#[test]
#[ignore = "downloads the splitter"]
fn split_a_song_play_its_parts() {
    let Some(song) = std::env::var_os("SONG") else {
        panic!("set SONG to a file")
    };
    let mut player = Player::new("split");
    player.app.program = env!("CARGO_BIN_EXE_samplermpc").into();
    player.app.add_file(song.into());
    let see = |words: &'static str| {
        move |player: &mut Player| {
            player.run(0.01);
            player.app.page().hint.contains(words)
        }
    };
    player.until(see("is in SOUNDS"));
    player.app.press(Key::Bank);
    player.app.press_pad(0, 100);
    player.app.push_select();
    assert!(matches!(player.app.page().body, Body::Progress { .. }));
    player.app.push_select();
    player.until(see("stopped"));
    player.app.push_select();
    player.until(see("Vocals, drums, bass and music: pads B02 to B05"));
    for pad in 1..5 {
        player.until(|player| {
            player.tap(pad);
            let heard = player.run(45.0) > 0.01;
            player.app.press(Key::Stop);
            player.run(0.1);
            heard
        });
    }
    player.until(see("cleaner"));
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn the_extra_keys_do_their_jobs() {
    let mut player = Player::new("extra");
    let lit = |player: &Player, name: &str| {
        player
            .app
            .lights()
            .iter()
            .any(|(light, level)| *light == name && *level > 0.5)
    };
    // Resting the pointer on a control says what it does.
    player
        .app
        .set_help(Some("TC: what recorded hits snap to".into()));
    assert_eq!(player.app.page().hint, "TC: what recorded hits snap to");
    player.app.set_help(None);
    assert_ne!(player.app.page().hint, "TC: what recorded hits snap to");
    // TC shows its timing, then goes round them and back to as played.
    assert!(lit(&player, "led-tc"));
    for _ in 0..4 {
        player.app.press(Key::Tc);
    }
    assert!(!lit(&player, "led-tc"));
    // SHIFT + TC (SWING) opens TEMPO with SELECT on Swing, and changes nothing by itself.
    player.app.press(Key::Shift);
    player.app.press(Key::Tc);
    assert_eq!(player.app.sequence().swing, 0.5);
    assert!(player.app.swing_selected());
    player.app.press(Key::Back);
    // Full level and 16 levels take turns.
    player.app.press(Key::Full);
    player.app.press(Key::Levels);
    assert!(!lit(&player, "led-full") && lit(&player, "led-levels"));
    // SEQ makes a copy with Shift and goes round without.
    player.app.press(Key::Shift);
    player.app.press(Key::Seq);
    assert_eq!(player.app.selection.sequence, 1);
    player.app.press(Key::Seq);
    assert_eq!(player.app.selection.sequence, 0);
    // The click is off until its key is pressed, and lit means heard; it and copy light
    // while on.
    assert!(!lit(&player, "led-click"));
    player.app.press(Key::Click);
    assert!(lit(&player, "led-click"));
    player.app.press(Key::Copy);
    assert!(lit(&player, "led-click") && lit(&player, "led-copy"));
    player.app.press(Key::Copy);
    player.app.press(Key::Click);
    assert!(!lit(&player, "led-click"));
    // The XY pad moves the master filter and echo while held, then lets them go.
    player.app.press(Key::Fx);
    player.app.press_pad(15, 100);
    assert!(player.events().is_empty());
    // MASTER FX is looked at without its key: a page key would leave FX PADS.
    let page = |player: &mut Player| {
        let was = player.app.screen;
        player.app.screen = Screen::Master;
        let dials = player.app.page().dials.clone();
        player.app.screen = was;
        (dials[0].share, dials[1].share)
    };
    let held = page(&mut player);
    player.app.release_pad(15);
    let free = page(&mut player);
    assert!(held.0 > 0.8 && held.1 > 0.7, "{held:?}");
    assert!((free.0 - 0.5).abs() < 0.01 && free.1 < 0.01, "{free:?}");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn chop_cut_by_hand_and_save_an_edit_from_the_device() {
    let mut player = Player::new("chop-rows");
    let file = player.home.join("Break.wav");
    let hits: Vec<[f32; 2]> = (0..RATE as usize * 2)
        .map(|frame| {
            let t = (frame % 24_000) as f32 / RATE as f32;
            [(t * 900.0).sin() * (-t * 30.0).exp(); 2]
        })
        .collect();
    files::write(&file, &hits, RATE).unwrap();
    player.app.add_file(file);
    player.until(|player| {
        player.run(0.01);
        player.app.page().banner.is_some()
    });
    player.app.press(Key::Bank);
    player.app.press_pad(0, 100);
    assert_eq!(player.app.page().title, "Break");
    player.app.press(Key::Open(Screen::Chop));
    let parts = |player: &mut Player| {
        let subject = player.app.page().subject;
        subject.split(' ').next().unwrap().parse::<usize>().unwrap()
    };
    let row = |player: &mut Player| {
        let (names, at) = player.app.page().rows.unwrap();
        names[at].clone()
    };
    let found = parts(&mut player);
    // Every row names its knobs; SELECT turns to the Cut row.
    player.app.turn_select(3);
    assert_eq!(row(&mut player), "Cut");
    let names: Vec<_> = player.app.page().dials.iter().map(|one| one.name).collect();
    assert_eq!(names, ["Place", "Fine", "Cuts"]);
    // A cut between two hits, then away again.
    player.app.set_dial(0, 0.37);
    player.app.push_select();
    assert_eq!(parts(&mut player), found + 1);
    player.app.push_select();
    assert_eq!(parts(&mut player), found);
    // The Sound row reverses it, and saves it as a sound of its own.
    player.app.turn_select(-1);
    assert_eq!(row(&mut player), "New sound");
    player.app.set_dial(0, 1.0);
    let sounds = player.app.project.sounds.len();
    player.app.push_select();
    player.until(|player| {
        player.run(0.01);
        player.app.project.sounds.len() > sounds
    });
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// Goat's first real try (Dec 2026): two samples chopped, laid next to each other on empty pads
/// of your choosing, pitched down with NOTES, crunched, looped, and an 808 under it.
#[test]
fn two_chops_on_pads_you_choose_pitched_crunched_and_looped_with_an_808() {
    let mut player = Player::new("goat");
    for (name, pitch) in [("Vocal", 600.0), ("Keys", 300.0)] {
        let file = player.home.join(format!("{name}.wav"));
        let audio: Vec<[f32; 2]> = (0..RATE as usize * 2)
            .map(|frame| {
                let t = (frame % 24_000) as f32 / RATE as f32;
                [(t * pitch).sin() * (-t * 20.0).exp(); 2]
            })
            .collect();
        files::write(&file, &audio, RATE).unwrap();
        player.app.add_file(file);
        player.until(|player| {
            player.run(0.01);
            player.app.page().banner.is_some()
        });
        // Bank A holds the kit: the pads show bank B, and the two files go on B1 and B2.
        assert_eq!(player.app.bank(), 1);
        player.app.press_pad(usize::from(name == "Keys"), 100);
        assert_eq!(player.app.page().title, name);
    }
    // Bank A holds the kit; the two files went on B1 and B2.
    for (from, to) in [(16, 32), (17, 36)] {
        player.app.select(from);
        player.app.press(Key::Open(Screen::Chop));
        player.app.push_select();
        let page = player.app.page();
        let (what, _) = page.banner.expect("it asks for a pad");
        assert!(what.starts_with("Press a pad"), "{what}");
        // Bank C is empty: the pad pressed gets the first part, the empty ones after it the rest.
        player.app.press(Key::Bank);
        player.app.press_pad(to - 32, 100);
        assert_eq!(player.app.selection.pad, to);
        assert!(player.app.page().banner.is_none());
        player.app.press(Key::Stop);
    }
    // NOTES: pad 9 plays it as it is, the pads under it go down.
    player.app.select(32);
    // A chop is prepared in the background, so the first presses may be silent.
    player.until(|player| player.tap(0) > 0.05);
    player.app.press(Key::Notes);
    let (what, _) = player.app.page().banner.expect("NOTES is named while on");
    assert!(what.starts_with("Notes"), "{what}");
    player.until(|player| player.tap(8) > 0.05);
    player.until(|player| player.tap(0) > 0.05);
    player.run(0.6);
    player.app.press(Key::Notes);
    assert!(player.app.page().banner.is_none());
    // Crunch on the PAD page's Drive row.
    player.app.press(Key::Open(Screen::Pad));
    player.app.turn_select(3);
    player.app.set_dial(0, 0.7);
    assert_eq!(player.app.page().dials[0].name, "Crunch");
    assert_ne!(player.app.page().dials[0].value, "0%");
    player.app.press(Key::Back);
    // A loop of the two chops, then an 808 from bank A under it.
    player.app.press(Key::Stop);
    player.run(2.5);
    player.app.press(Key::Record);
    player.tap(0);
    player.run(0.45);
    player.tap(4);
    player.run(0.45);
    player.app.press(Key::Record);
    let pads: Vec<u8> = player.events().iter().map(|one| one.1).collect();
    assert!(pads.contains(&32) && pads.contains(&36), "{pads:?}");
    player.app.press(Key::Stop);
    player.app.select(8);
    player.run(0.3);
    // OVERDUB plays and records over what is there.
    player.app.press(Key::Overdub);
    player.run(0.3);
    let heard = player.tap(8);
    player.run(0.3);
    assert!(heard > 0.05, "the 808 sounds");
    player.app.press(Key::Stop);
    let pads: Vec<u8> = player.events().iter().map(|one| one.1).collect();
    assert!(
        pads.contains(&8) && pads.contains(&32) && pads.contains(&36),
        "{pads:?}"
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// One mode has the pads at a time, and the device, its lights and the touch screen all say
/// which, with how to leave it; BACK leaves it before anything else.
#[test]
fn the_pads_follow_one_mode_and_both_screens_name_it() {
    let mut player = Player::new("modes");
    let said = |player: &mut Player| player.app.page().hint;
    player.app.press(Key::Notes);
    player.app.press(Key::Fx);
    assert!(said(&mut player).contains("Notes are off"));
    let (what, _) = player.app.page().banner.expect("FX PADS is named");
    assert!(what.starts_with("FX"), "{what}");
    player.app.press(Key::Mute);
    let device = player.app.page().banner;
    player.app.open_os();
    let touch = player.app.os_view();
    // Both screens name the mode; the touch screen ends it with its own Leave key, not a
    // key of the device.
    let (named, by_touch) = touch.banner.clone().expect("the touch screen names it too");
    assert_eq!(Some(&named), device.as_ref().map(|(what, _)| what));
    assert_eq!(by_touch, "Tap pads to mute them. Leave: off");
    let (what, leave) = device.expect("MUTE is named");
    assert_eq!(what, "Mute");
    assert!(leave.contains("MUTE again: off"), "{leave}");
    assert_eq!(touch.pads[2].does.as_deref(), Some("Mute it"));
    // A click on the touch pad mutes it, as the banner says.
    player.app.press_pad(2, 100);
    assert!(player.app.os_view().pads[2].mute);
    player.app.close_os();
    player.app.press(Key::Back);
    // MUTE is off; the muted pad stays named so it isn't forgotten.
    let (what, _) = player.app.page().banner.expect("the muted pad is named");
    assert!(what.starts_with("Muted: "), "{what}");
    assert_eq!(said(&mut player), "Mute keys off. Still muted: A03");
    player.app.press(Key::Mute);
    player.app.press_pad(2, 100);
    player.app.press(Key::Mute);
    assert!(player.app.page().banner.is_none());
    // At HOME, BACK leaves NOTES before it stops anything.
    player.app.press(Key::Notes);
    player.app.press(Key::Back);
    assert_eq!(player.app.screen, Screen::Home);
    assert!(
        player.app.page().banner.is_some(),
        "leaving the NOTES page keeps NOTES"
    );
    player.app.press(Key::Back);
    assert!(player.app.page().banner.is_none());
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// ERASE on STEPS takes the step away, COPY copies the pad it was pressed on even past BANK,
/// and SHIFT + ERASE clears a pad, as its print says.
#[test]
fn erase_copy_and_clear_act_on_what_the_pads_show() {
    let mut player = Player::new("edits");
    player.app.select(4);
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 100);
    player.app.select(0);
    player.app.press_pad(0, 100);
    player.app.press_pad(4, 100);
    assert_eq!(player.events().len(), 3);
    player.app.press(Key::Erase);
    let (what, _) = player.app.page().banner.expect("ERASE is named on STEPS");
    assert!(what.starts_with("Erase steps"), "{what}");
    player.app.press_pad(4, 100);
    assert_eq!(
        player.events(),
        vec![(0, 0), (0, 4)],
        "only the kick's step 5 went"
    );
    player.app.press(Key::Erase);
    player.app.press(Key::Back);
    // COPY the kick, then BANK: it is still the kick that is copied.
    player.app.press(Key::Copy);
    player.app.press(Key::Bank);
    player.app.press_pad(4, 100);
    assert_eq!(player.app.selection.pad, 20);
    assert_eq!(player.app.page().title, "Kick");
    // SHIFT tapped, then ERASE: CLEAR PAD, for one pad, pressed twice.
    player.app.press(Key::Shift);
    player.app.press(Key::Erase);
    player.app.press_pad(4, 100);
    assert!(player.app.os_view().pads[4].used, "one press only asks");
    player.app.press_pad(4, 100);
    assert!(!player.app.os_view().pads[4].used);
    assert!(player.app.page().banner.is_none());
    std::fs::remove_dir_all(&player.home).unwrap();
}

fn light(app: &App, name: &str) -> f32 {
    app.lights()
        .into_iter()
        .find(|(one, _)| *one == name)
        .map_or(0.0, |(_, level)| level)
}

#[test]
fn overdub_from_stop_arms_counts_in_and_says_how_to_leave() {
    let mut player = Player::new("overdub-arms");
    player.app.press(Key::Overdub);
    // Armed, like RECORD: nothing plays yet, and it says how to start and how to leave.
    player.run(0.2);
    assert!(!player.app.playing(), "OVERDUB waits for a pad or PLAY");
    assert!(player.app.page().hint.contains("OVERDUB again: off"));
    let (_, waiting) = player.app.record_progress().expect("it is armed");
    assert!(waiting.contains("PLAY to count in"), "{waiting}");
    assert_eq!(light(&player.app, "led-record"), 0.0, "RECORD stays dark");
    // PLAY counts in first, then it adds, and says so for as long as it runs.
    player.app.press(Key::Play);
    let (_, count) = player.app.record_progress().expect("counting in");
    assert!(count.starts_with("Count-in"), "{count}");
    player.until(|player| {
        player.run(0.1);
        player.app.playing()
            && player
                .app
                .record_progress()
                .is_some_and(|(_, words)| words.starts_with("Overdub:"))
    });
    assert_eq!(light(&player.app, "led-overdub"), 1.0);
    // RECORD while overdubbing ends the overdub; no replace take starts under it.
    player.app.press(Key::Record);
    assert!(player.app.page().hint.starts_with("Overdub off"));
    assert_eq!(light(&player.app, "led-overdub"), 0.0);
    assert_eq!(light(&player.app, "led-record"), 0.0);
    assert!(player.app.record_progress().is_none());
    player.app.press(Key::Stop);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn the_touch_screen_has_overdub_and_its_record_does_what_the_key_does() {
    use samplermpc::screen::os::{Spot, draw};
    let mut player = Player::new("overdub-touch");
    player.app.open_os();
    let find = |app: &mut App, spot: Spot| {
        let (_, hits) = draw(&app.os_view(), (1270, 600), 1.2);
        hits.into_iter()
            .find(|hit| hit.spot == spot)
            .expect("the top bar shows it")
    };
    let middle = |rect: [f32; 4]| (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    let overdub = find(&mut player.app, Spot::Overdub);
    player.app.os_press(overdub, middle(overdub.rect));
    let view = player.app.os_view();
    assert!(view.overdub && view.armed && !view.recording);
    // A pad starts it.
    player.tap(0);
    player.until(|player| {
        player.run(0.05);
        player.app.playing()
    });
    assert!(player.app.os_view().overdub);
    // The Record button while overdubbing ends it, as RECORD does.
    let record = find(&mut player.app, Spot::Record);
    player.app.os_press(record, middle(record.rect));
    let view = player.app.os_view();
    assert!(!view.overdub && !view.recording && !view.armed);
    player.app.press(Key::Stop);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn record_says_it_replaces_before_and_when_it_does() {
    let mut player = Player::new("record-replaces");
    player.app.press(Key::Overdub);
    player.tap(0);
    player.run(0.3);
    player.app.press(Key::Stop);
    player.run(0.2);
    assert!(
        player.events().iter().any(|one| one.1 == 0),
        "a hit to lose"
    );
    player.app.press(Key::Record);
    assert!(
        player.app.page().hint.contains("replace their old hits"),
        "{}",
        player.app.page().hint
    );
    player.tap(0);
    player.until(|player| {
        player.run(0.05);
        player.app.page().hint.contains("old hits make way")
    });
    assert!(player.app.page().hint.contains("UNDO brings them back"));
    // Stopped, it says how many hits went and from which sound.
    player.app.press(Key::Stop);
    let hint = player.app.page().hint;
    assert!(
        hint.starts_with("Replaced 1 hit on") && hint.ends_with("UNDO brings them back"),
        "{hint}"
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn record_on_steps_says_play_starts_it() {
    let mut player = Player::new("record-steps");
    player.app.press(Key::Open(Screen::Steps));
    player.app.press(Key::Record);
    // RECORD leaves STEPS, so the pads play and a hit starts the take.
    let (_, words) = player.app.record_progress().expect("armed");
    assert!(words.starts_with("Waiting for your first hit"), "{words}");
    player.app.press(Key::Stop);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn record_while_the_song_plays_says_what_to_do() {
    let mut player = Player::new("record-song");
    player.app.press(Key::Open(Screen::Song));
    // SONG opens on the row that adds the sequence: a push puts it in the song.
    player.app.push_select();
    assert!(!player.app.project.song.is_empty());
    player.app.press(Key::Play);
    player.until(|player| {
        player.run(0.05);
        player.app.playing()
    });
    player.app.press(Key::Record);
    assert!(player.app.page().hint.starts_with("The song plays"));
    assert!(player.app.record_progress().is_none(), "nothing armed");
    player.app.press(Key::Overdub);
    assert!(player.app.record_progress().is_none(), "nothing armed");
    assert!(player.app.playing(), "the song goes on");
    player.app.press(Key::Stop);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn shift_and_the_third_knob_is_bars_on_every_page() {
    let mut player = Player::new("shift-bars");
    for screen in [Screen::Home, Screen::Steps, Screen::Pad, Screen::Mix] {
        player.app.screen = screen;
        player.app.set_shift(true);
        let names: Vec<_> = player.app.dials().iter().map(|dial| dial.name).collect();
        assert_eq!(names, ["Tempo", "Swing", "Bars"], "{screen:?}");
        player.app.set_shift(false);
    }
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// The pad `pad` of the 128 in the program that plays.
fn pad_of(player: &Player, pad: usize) -> samplermpc::project::model::Pad {
    let at = samplermpc::project::model::Selection {
        pad,
        ..player.app.selection
    };
    at.pad_of(&player.app.project).cloned().unwrap_or_default()
}

fn light_of(player: &Player, name: &str) -> f32 {
    let lights = player.app.lights();
    lights.iter().find(|(one, _)| *one == name).unwrap().1
}

/// A take is a mode: shown on every page, ended by STOP, kept by a pad press or thrown away
/// by BACK, and REC on SAMPLE is the key that records it.
#[test]
fn a_take_is_always_shown_and_kept_or_thrown_away_on_purpose() {
    let mut player = Player::new("take-mode");
    let sounds = player.app.project.sounds.len();
    let audio = player.home.join("Beat/audio");
    let files = |audio: &std::path::Path| std::fs::read_dir(audio).unwrap().count();
    let before = files(&audio);
    player.app.press(Key::Open(Screen::Sample));
    assert!(player.app.page().hint.starts_with("RECORD or push SELECT"));
    assert!(matches!(player.app.page().body, Body::Meter { .. }));
    // From this device, starting at once.
    player.app.set_dial(0, 1.0);
    player.app.set_dial(1, 0.0);
    // REC on SAMPLE records a sample, not the sequence.
    player.app.press(Key::Record);
    let (what, _) = player.app.page().banner.expect("the take is named");
    assert!(what.starts_with("Sampling"), "{what}");
    assert_eq!(light_of(&player, "led-record"), 1.0);
    // Another page: it is still shown, and the SAMPLE key stays lit.
    player.app.press(Key::Open(Screen::Mix));
    let (what, _) = player.app.page().banner.expect("still named on MIX");
    assert!(what.starts_with("Sampling"), "{what}");
    assert_eq!(light_of(&player, "led-sample"), 1.0);
    player.tap(0);
    player.run(0.3);
    // STOP ends it, keeping what was heard: it waits for a pad.
    player.app.press(Key::Stop);
    player.until(|player| {
        player.run(0.01);
        player
            .app
            .page()
            .banner
            .is_some_and(|(what, _)| what == "Press a pad: Take")
    });
    assert_eq!(player.app.screen, Screen::Mix, "no jump to another page");
    assert_eq!(player.app.project.sounds.len(), sounds + 1);
    // BACK throws the take away, file and all.
    player.app.press(Key::Back);
    assert!(player.app.page().banner.is_none());
    let hint = player.app.page().hint;
    assert_eq!(player.app.project.sounds.len(), sounds, "{hint}");
    let names: Vec<_> = std::fs::read_dir(&audio)
        .unwrap()
        .map(|one| one.unwrap().file_name())
        .collect();
    assert_eq!(files(&audio), before, "{names:?} {hint}");
    // REC, REC, REC on SAMPLE: record, stop, keep on the next empty pad. One UNDO takes it back.
    player.app.press(Key::Open(Screen::Sample));
    player.app.press(Key::Record);
    player.tap(1);
    player.run(0.3);
    player.app.press(Key::Record);
    player.until(|player| {
        player.run(0.01);
        player.app.page().banner.is_some()
    });
    player.app.press(Key::Record);
    assert!(player.app.page().banner.is_none());
    assert_eq!(player.app.selection.pad, 16);
    assert!(!pad_of(&player, 16).layers.is_empty());
    player.app.press(Key::Undo);
    assert_eq!(player.app.project.sounds.len(), sounds);
    assert!(pad_of(&player, 16).layers.is_empty());
    // BACK while it only listens: nothing is kept.
    player.app.set_dial(1, 1.0);
    player.app.press(Key::Record);
    player.app.press(Key::Back);
    assert!(player.app.page().banner.is_none());
    assert_eq!(player.app.project.sounds.len(), sounds);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// REC GAIN shows its value, and SAMPLE names it.
#[test]
fn rec_gain_is_shown_where_you_sample() {
    let mut player = Player::new("rec-gain");
    player.app.press(Key::Open(Screen::Sample));
    player.app.set_gain(0.75);
    let popup = player.app.page().popup.expect("REC GAIN pops up");
    assert_eq!(
        (popup.name.as_str(), popup.value.as_str()),
        ("Rec gain", "+12 dB")
    );
    assert_eq!(player.app.page().subject, "Rec gain +12 dB");
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// On CHOP the pads play the parts and never change the sound being chopped; the Parts knob
/// never throws away cuts made by hand without a push; a new sound plays as it was saved.
#[test]
fn chop_pads_play_parts_and_hand_cuts_are_kept_until_you_say() {
    let mut player = Player::new("chop-pads");
    let file = player.home.join("Loop.wav");
    let hits: Vec<[f32; 2]> = (0..RATE as usize * 2)
        .map(|frame| {
            let t = (frame % 24_000) as f32 / RATE as f32;
            [(t * 900.0).sin() * (-t * 30.0).exp() * 0.3; 2]
        })
        .collect();
    files::write(&file, &hits, RATE).unwrap();
    player.app.add_file(file);
    player.until(|player| {
        player.run(0.01);
        player.app.page().banner.is_some()
    });
    player.app.press_pad(0, 100);
    player.app.press(Key::Open(Screen::Chop));
    // Four equal parts: pads 1 to 4 play them, the rest stay dark.
    player.app.set_dial(0, 2.5 / 8.0);
    assert_eq!(player.app.page().subject, "4 slices");
    player.app.press_pad(2, 100);
    player.app.release_pad(2);
    assert_eq!(
        player.app.selection.pad, 16,
        "still chopping the same sound"
    );
    assert_eq!(player.app.page().dials[2].value, "3 of 4");
    assert!(player.app.pad_light(2).1 > 0.5);
    assert!(player.app.pad_light(1).1 > 0.0);
    assert_eq!(player.app.pad_light(9).1, 0.0);
    // A cut by hand, then a stray turn of Parts: the cuts stay until a push.
    player.app.turn_select(3);
    player.app.set_dial(0, 0.6);
    player.app.push_select();
    assert_eq!(player.app.page().subject, "5 slices");
    player.app.turn_select(-3);
    assert_eq!(player.app.page().dials[0].value, "By hand");
    assert_eq!(player.app.page().dials[1].value, "-");
    player.app.set_dial(0, 3.5 / 8.0);
    assert_eq!(
        player.app.page().subject,
        "5 slices",
        "the cuts by hand stay"
    );
    assert_eq!(player.app.page().dials[0].value, "8?");
    player.app.push_select();
    assert_eq!(player.app.page().subject, "8 slices");
    // New sound: saved as it sounds, onto the pad pressed, not normalised again.
    player.app.turn_select(2);
    player.app.set_dial(2, 0.25);
    let sounds = player.app.project.sounds.len();
    player.app.push_select();
    player.until(|player| {
        player.run(0.01);
        player.app.project.sounds.len() > sounds
    });
    assert!(player.app.page().banner.is_some());
    player.app.press_pad(5, 100);
    assert_eq!(player.app.selection.pad, 21);
    let layer = pad_of(&player, 21).layers[0].clone();
    assert!(!layer.normalize);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// On SOUNDS the knobs change how the sound under SELECT is heard, not the selected pad, and
/// it goes onto a pad that way; on a pad in use only the sound changes.
#[test]
fn sounds_knobs_shape_what_you_hear_and_a_used_pad_keeps_its_mix() {
    let mut player = Player::new("sounds-knobs");
    let kept = pad_of(&player, 0).layers[0].semitones;
    player.app.press(Key::Open(Screen::Sounds));
    player.app.turn_select(1);
    player.app.set_dial(1, 0.25);
    assert_eq!(player.app.page().dials[1].value, "-12");
    assert_eq!(
        pad_of(&player, 0).layers[0].semitones,
        kept,
        "A01 is not touched"
    );
    // An empty pad: the sound goes there as it was heard.
    player.app.press(Key::Bank);
    player.app.press_pad(3, 100);
    assert_eq!(pad_of(&player, 19).layers[0].semitones, -12);
    assert_eq!(
        player.app.screen,
        Screen::Sounds,
        "SOUNDS stays for the next one"
    );
    // A used pad keeps its level: only the sound changes.
    player.app.set_dial(1, 0.5);
    player.app.select(1);
    player.app.set_level(0.3);
    let old = pad_of(&player, 1).layers[0].sound;
    // The kit reads in pad order: two rows on is A03's sound.
    player.app.turn_select(2);
    player.app.push_select();
    let (_, leave) = player.app.page().banner.expect("it waits for a pad");
    assert!(leave.contains("replace"), "{leave}");
    player.app.press_pad(1, 100);
    let pad = pad_of(&player, 1);
    assert_ne!(pad.layers[0].sound, old);
    assert!((pad.level - 0.3).abs() < 1e-6, "{}", pad.level);
    assert!(
        player.app.page().hint.contains("replaced"),
        "{}",
        player.app.page().hint
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn build_a_song_on_the_device_in_any_order() {
    let mut player = Player::new("song-device");
    // SHIFT + NEXT SEQ, printed NEW: an empty sequence, and one UNDO takes it away.
    player.app.press(Key::Shift);
    player.app.press(Key::Seq);
    assert_eq!(player.app.project.sequences.len(), 2);
    assert_eq!(player.app.selection.sequence, 1);
    assert!(player.events().is_empty());
    assert!(player.app.page().hint.contains("new and empty"));
    player.app.press(Key::Undo);
    assert_eq!(player.app.project.sequences.len(), 1);
    assert_eq!(player.app.page().hint, "Undone: new sequence");
    player.app.press(Key::Redo);
    assert_eq!(player.app.project.sequences.len(), 2);
    // SONG with no parts: PLAY says what it plays instead.
    player.app.press(Key::Open(Screen::Song));
    player.app.press(Key::Play);
    assert!(player.app.page().hint.contains("no parts yet"));
    player.app.press(Key::Stop);
    // A row for each sequence adds it at the end; SELECT stays, so pushes add it again.
    let ids: Vec<_> = player
        .app
        .project
        .sequences
        .iter()
        .map(|one| one.id)
        .collect();
    player.app.turn_select(-50);
    let Body::List { rows, at } = player.app.page().body else {
        panic!("SONG is a list")
    };
    assert_eq!((rows[at].0.as_str(), at), ("Add Sequence 1 to the song", 0));
    player.app.push_select();
    player.app.push_select();
    player.app.turn_select(1);
    player.app.push_select();
    player.app.turn_select(-1);
    player.app.push_select();
    let song = |player: &Player| -> Vec<(usize, u32)> {
        let place = |id| ids.iter().position(|one| *one == id).unwrap();
        (player.app.project.song.iter())
            .map(|step| (place(step.sequence), step.repeats))
            .collect()
    };
    assert_eq!(song(&player), [(0, 1), (0, 1), (1, 1), (0, 1)]);
    assert_eq!(
        player.app.page().hint,
        "Sequence 1 added as part 4. PLAY plays the song"
    );
    assert_eq!(player.app.page().subject, "plays 1 1 2 1");
    // Turning over the rows points; it never changes the sequence the pads play.
    let playing = player.app.selection.sequence;
    player.app.turn_select(1);
    player.app.turn_select(1);
    player.app.turn_select(-1);
    assert_eq!(player.app.selection.sequence, playing);
    // The parts are under the rows that add and make; on a part, knob 1 sets how many times it plays.
    player.app.turn_select(-50);
    player.app.turn_select(4);
    let Body::List { rows, .. } = player.app.page().body else {
        panic!()
    };
    assert_eq!(rows[4].0, "Part 1: Sequence 1");
    player.app.set_dial(0, 1.0 / 63.0);
    assert_eq!(player.app.page().dials[0].value, "2x");
    player.app.turn_select(3);
    player.app.press(Key::Erase);
    player.app.push_select();
    assert_eq!(song(&player), [(0, 2), (0, 1), (1, 1)]);
    // On a part: knob 2 moves it, knob 3 picks its sequence, by number.
    player.app.turn_select(-1);
    player.app.set_dial(1, 0.0);
    assert_eq!(song(&player), [(1, 1), (0, 2), (0, 1)]);
    player.app.set_dial(2, 0.0);
    assert_eq!(player.app.page().dials[2].value, "1");
    assert_eq!(song(&player), [(0, 1), (0, 2), (0, 1)]);
    player.app.press(Key::Undo);
    assert_eq!(song(&player), [(1, 1), (0, 2), (0, 1)]);
    // ERASE + push takes the part out; UNDO puts it back and says what.
    player.app.press(Key::Erase);
    player.app.push_select();
    assert_eq!(song(&player).len(), 2);
    player.app.press(Key::Undo);
    assert_eq!(song(&player).len(), 3);
    assert!(player.app.page().hint.starts_with("Undone: song order"));
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_new_beat_asks_first_and_starts_with_no_mode_on() {
    let mut player = Player::new("beats-flow");
    let was = player.app.project.name.clone();
    player.app.press(Key::Erase);
    player.app.press(Key::Open(Screen::Song));
    player.app.turn_select(50);
    player.app.push_select();
    assert_eq!(player.app.screen, Screen::Beats);
    // The open beat says so rather than doing nothing.
    let Body::List { rows, .. } = player.app.page().body else {
        panic!("BEAT is a list")
    };
    let open = rows.iter().position(|row| row.1 == "open now").unwrap();
    player.app.turn_select(open as i32);
    player.app.push_select();
    assert_eq!(player.app.page().hint, "This beat is already open");
    player.app.turn_select(-50);
    player.app.turn_select(1);
    player.app.push_select();
    assert_eq!(player.app.project.name, was, "it asks first");
    player.app.push_select();
    assert_ne!(player.app.project.name, was);
    let erasing =
        (player.app.lights().iter()).any(|(light, level)| *light == "led-erase" && *level > 0.5);
    assert!(!erasing, "ERASE ended with the old beat");
    // SHIFT + SOFT TO HARD picks what the 16 levels change, named as printed.
    player.app.press(Key::Shift);
    player.app.press(Key::Levels);
    let (title, leave) = player.app.page().banner.unwrap();
    assert!(
        title.starts_with("Soft to hard:") && title.ends_with("Loudness"),
        "{title}"
    );
    assert!(leave.contains("SOFT TO HARD"), "{leave}");
    player.app.press(Key::Shift);
    player.app.press(Key::Levels);
    assert!(player.app.page().banner.unwrap().0.ends_with("Pitch"));
    player.app.press(Key::Levels);
    // SHIFT + knob 3 on EXPORT sets the bit depth.
    player.app.screen = Screen::Export;
    player.app.press(Key::Shift);
    assert_eq!(player.app.page().dials[2].name, "Quality");
    player.app.set_dial(2, 0.0);
    assert_eq!(player.app.page().dials[2].value, "16-bit");
    player.app.press(Key::Back);
    player.app.press(Key::Back);
    // With the touch screen up, a page key opens its tab there.
    player.app.open_os();
    player.app.press(Key::Open(Screen::Song));
    assert_eq!(player.app.os, Some(samplermpc::screen::os::Tab::Song));
    assert_eq!(player.app.screen, Screen::Home);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// A 2-bar loop at 90 BPM, named so: a hit on every beat.
fn soul_loop(player: &Player) -> PathBuf {
    let file = player.home.join("Soul Loop 90bpm.wav");
    let beat = RATE as usize * 60 / 90;
    let frames: Vec<[f32; 2]> = (0..beat * 8)
        .map(|frame| {
            let t = (frame % beat) as f32 / RATE as f32;
            [(t * 700.0).sin() * (-t * 20.0).exp() * 0.5; 2]
        })
        .collect();
    std::fs::create_dir_all(&player.home).unwrap();
    files::write(&file, &frames, RATE).unwrap();
    file
}

/// Drops the loop and puts it on pad B1.
fn loop_on_b1(player: &mut Player) {
    let file = soul_loop(player);
    player.app.add_file(file);
    player.until(|player| {
        player.run(0.01);
        player.app.page().banner.is_some()
    });
    // Bank A holds the kit, so the pads already show bank B.
    player.app.press_pad(0, 100);
    assert_eq!(player.app.page().title, "Soul Loop 90bpm");
}

/// Chops are told apart by number everywhere they are named, and keep it through UNDO and a
/// save; CHOP says a push puts them on pads, and draws one cut fewer than it has parts.
#[test]
fn chops_are_named_by_number_and_the_chop_page_says_how_to_keep_them() {
    let mut player = Player::new("chop-names");
    loop_on_b1(&mut player);
    player.app.press(Key::Open(Screen::Chop));
    player.app.set_dial(0, 2.5 / 8.0);
    let page = player.app.page();
    assert_eq!(page.subject, "4 slices");
    assert!(
        page.hint
            .starts_with("Pads play slices. Push SELECT: put on pads"),
        "{}",
        page.hint
    );
    let Body::Wave { cuts, .. } = &page.body else {
        panic!("CHOP shows the wave");
    };
    assert_eq!(cuts.len(), 3, "4 parts, 3 cuts between them");
    player.app.push_select();
    let (what, _) = player.app.page().banner.expect("it waits for a pad");
    assert_eq!(what, "Press a pad: 4 slices, on 4 pads");
    player.app.press_pad(1, 100);
    assert!(
        player
            .app
            .page()
            .hint
            .starts_with("4 slices are on pads B02 to B05"),
        "{}",
        player.app.page().hint
    );
    for (pad, name) in [(1, "Soul Loop 90bpm 1"), (3, "Soul Loop 90bpm 3")] {
        player.app.press_pad(pad, 100);
        player.app.release_pad(pad);
        assert_eq!(player.app.page().title, name);
    }
    player.app.press(Key::Open(Screen::Steps));
    assert!(
        player.app.page().subject.starts_with("Soul Loop 90bpm 3,"),
        "{}",
        player.app.page().subject
    );
    player.app.press(Key::Open(Screen::Mix));
    assert_eq!(player.app.page().subject, "Soul Loop 90bpm 3");
    player.app.press(Key::Back);
    // The touch screen: the pads and the Mixer strips.
    player.app.open_os();
    let view = player.app.os_view();
    assert_eq!(view.pads[2].name, "Soul Loop 90bpm 2");
    player.app.press(Key::Open(Screen::Mix));
    let view = player.app.os_view();
    assert_eq!(view.strips[4].name, "Soul Loop 90bpm 4");
    player.app.close_os();
    // UNDO takes them off, REDO brings them back by name; a save keeps the names.
    player.app.press(Key::Undo);
    assert!(pad_of(&player, 18).layers.is_empty());
    player.app.press(Key::Redo);
    assert_eq!(
        player.app.project.pad_name(&pad_of(&player, 18)).as_deref(),
        Some("Soul Loop 90bpm 2")
    );
    player.app.save();
    let again = Player::open(player.home.clone());
    assert_eq!(
        again.app.project.pad_name(&pad_of(&again, 20)).as_deref(),
        Some("Soul Loop 90bpm 4")
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// 32 parts of the loop on B1 take two banks: bank C shows, as B has no room for sixteen in a
/// row. Said while it waits, and when they are on.
#[test]
fn chops_past_the_bank_say_where_they_went() {
    let mut player = Player::new("chop-spill");
    loop_on_b1(&mut player);
    player.app.press(Key::Open(Screen::Chop));
    player.app.set_dial(0, 5.5 / 8.0);
    assert_eq!(player.app.page().subject, "32 slices");
    player.app.push_select();
    let page = player.app.page();
    assert_eq!(page.banner.unwrap().0, "Press a pad: 32 slices, on 32 pads");
    assert_eq!(player.app.bank(), 2);
    assert_eq!(
        page.hint,
        "Bank C has room: press a blinking pad for slice 1 of 32, on into the next bank"
    );
    player.app.press_pad(0, 100);
    assert_eq!(
        player.app.page().hint,
        "32 slices are on pads C01 to D16. Press BANK for bank D"
    );
    assert_eq!(
        player.app.project.pad_name(&pad_of(&player, 63)).as_deref(),
        Some("Soul Loop 90bpm 32")
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// A loop on a beat with nothing recorded sets the beat's tempo, as its own UNDO step; once
/// there are hits, the tempo stays and MATCH is named. Its chops carry the tempo too.
#[test]
fn a_loop_sets_the_tempo_of_an_empty_beat() {
    let mut player = Player::new("loop-tempo");
    assert_eq!(player.app.sequence().tempo, 120.0);
    loop_on_b1(&mut player);
    assert_eq!(player.app.sequence().tempo, 90.0);
    assert_eq!(
        player.app.page().hint,
        "Soul Loop 90bpm is on pad B01. Beat set to 90 BPM, the loop's tempo. UNDO: 120 again"
    );
    player.app.press(Key::Undo);
    assert_eq!(player.app.sequence().tempo, 120.0);
    assert!(!pad_of(&player, 16).layers.is_empty(), "the loop stays");
    // Its chops, on an empty beat, set it again.
    player.app.select(16);
    player.app.press(Key::Open(Screen::Chop));
    player.app.set_dial(0, 2.5 / 8.0);
    player.app.push_select();
    player.app.press_pad(1, 100);
    assert_eq!(player.app.sequence().tempo, 90.0);
    assert!(
        player.app.page().hint.contains("Beat set to 90 BPM"),
        "{}",
        player.app.page().hint
    );
    std::fs::remove_dir_all(&player.home).unwrap();

    // With hits recorded, the beat keeps its tempo.
    let mut player = Player::new("loop-tempo-hits");
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 100);
    player.app.press(Key::Back);
    loop_on_b1(&mut player);
    assert_eq!(player.app.sequence().tempo, 120.0);
    assert!(
        player
            .app
            .page()
            .hint
            .ends_with("Loop is 90 BPM, the beat 120. SHIFT + TAP TEMPO (MATCH) fits it"),
        "{}",
        player.app.page().hint
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// Lets time pass for a while; the loudest moment.
fn listen(player: &mut Player, seconds: f64) -> f32 {
    let start = Instant::now();
    let mut peak = 0.0f32;
    while start.elapsed() < Duration::from_secs_f64(seconds) {
        peak = peak.max(player.run(0.01));
        std::thread::sleep(Duration::from_millis(2));
    }
    peak
}

/// The press that puts a sound or its chops on a pad plays it, and records nothing.
#[test]
fn the_press_that_places_a_sound_plays_it() {
    let mut player = Player::new("place-heard");
    let file = soul_loop(&player);
    player.app.add_file(file);
    player.until(|player| {
        player.run(0.01);
        player.app.page().banner.is_some()
    });
    player.app.press_pad(0, 100);
    player.app.release_pad(0);
    assert!(listen(&mut player, 1.0) > 0.02, "the loop is heard");
    player.app.press(Key::Stop);
    player.run(1.0);
    player.app.press(Key::Open(Screen::Chop));
    player.app.set_dial(0, 2.5 / 8.0);
    player.app.push_select();
    player.app.press_pad(1, 100);
    player.app.release_pad(1);
    assert!(listen(&mut player, 1.0) > 0.02, "part 1 is heard");
    assert!(player.events().is_empty(), "placing records nothing");
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// Parts waiting for a pad never land on a used one at the first press; UNDO stops the wait
/// and takes nothing else back.
#[test]
fn parts_ask_before_a_used_pad_and_undo_stops_the_wait() {
    let mut player = Player::new("parts-used");
    loop_on_b1(&mut player);
    assert_eq!(player.app.sequence().tempo, 90.0);
    player.app.press(Key::Open(Screen::Chop));
    player.app.set_dial(0, 2.5 / 8.0);
    player.app.push_select();
    assert_eq!(player.app.bank(), 1, "bank B has room for four");
    player.app.press_pad(0, 100);
    assert_eq!(
        player.app.page().hint,
        "B01 has Soul Loop 90bpm. Press it again to replace it, or press a blinking pad"
    );
    // Only the empty pads light, blinking, as for a single sound: B01 with the loop is dark.
    for pad in 0..16 {
        let empty = pad_of(&player, 16 + pad).layers.is_empty();
        let lit = player.app.pad_light(pad).1 > 0.05;
        assert_eq!(lit, empty, "pad {}", pad + 1);
    }
    assert_eq!(pad_of(&player, 16).layers[0].part, None, "the loop stays");
    assert!(player.app.page().banner.is_some(), "the parts still wait");
    // UNDO first stops the wait; the next one undoes as ever.
    player.app.press(Key::Undo);
    assert_eq!(player.app.page().hint, "Nothing was put on a pad");
    assert!(player.app.page().banner.is_none());
    assert_eq!(player.app.sequence().tempo, 90.0);
    player.app.press(Key::Undo);
    assert_eq!(player.app.sequence().tempo, 120.0);
    // Pressed twice, the used pad takes them, and UNDO gives the loop back.
    player.app.push_select();
    player.app.press_pad(0, 100);
    player.app.press_pad(0, 100);
    assert_eq!(pad_of(&player, 16).layers[0].part, Some(1));
    assert_eq!(pad_of(&player, 19).layers[0].part, Some(4));
    // The tempo the chops set, then the chops.
    player.app.press(Key::Undo);
    player.app.press(Key::Undo);
    assert_eq!(pad_of(&player, 16).layers[0].part, None);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// The Parts knob: every way has as much of the turn, a knob position always gives the same
/// way, and clicks go in order.
#[test]
fn the_parts_knob_is_even_and_predictable() {
    let mut player = Player::new("parts-knob");
    loop_on_b1(&mut player);
    player.app.press(Key::Open(Screen::Chop));
    fn parts(player: &mut Player) -> String {
        player.app.page().dials[0].value.clone()
    }
    assert_eq!(parts(&mut player), "Hits");
    player.app.nudge(0, 1.0);
    assert_eq!(parts(&mut player), "2", "the clicks go in order");
    player.app.nudge(0, 1.0);
    player.app.nudge(0, 1.0);
    assert_eq!(parts(&mut player), "8");
    assert_eq!(player.app.page().subject, "8 slices");
    player.app.nudge(0, -1.0);
    player.app.nudge(0, -1.0);
    player.app.nudge(0, -1.0);
    assert_eq!(parts(&mut player), "Hits");
    let at = |player: &mut Player, share: f64| {
        player.app.set_dial(0, share);
        parts(player)
    };
    let turned: Vec<_> = (0..8)
        .map(|way| at(&mut player, (way as f64 + 0.5) / 8.0))
        .collect();
    assert_eq!(turned, ["Hits", "2", "4", "8", "16", "32", "Beats", "Bars"]);
    assert_eq!(at(&mut player, 0.5), "16");
    assert_eq!(at(&mut player, 1.0), "Bars");
    // The same position from Hits gives the same way, every time.
    for share in [0.2, 0.3, 0.45] {
        let first = at(&mut player, share);
        at(&mut player, 0.0);
        assert_eq!(at(&mut player, share), first, "at {share}");
    }
    assert_eq!(at(&mut player, 0.0), "Hits");
    assert_eq!(at(&mut player, 0.2), "2");
    assert_eq!(at(&mut player, 0.3), "4");
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// SHIFT at HOME shows what is on every pad, laid out as the pads are, without getting in
/// the way of SHIFT + a key.
#[test]
fn holding_shift_shows_what_is_on_each_pad() {
    let mut player = Player::new("padmap");
    let hint = player.app.page().hint;
    assert!(
        hint.contains("Hold SHIFT") && samplermpc::screen::fits_hint(&hint),
        "{hint}"
    );
    player.app.set_shift(true);
    let page = player.app.page();
    assert_eq!(page.title, "BANK A");
    let Body::Pads { names, at } = page.body else {
        panic!("SHIFT shows the pads, not {:?}", page.body);
    };
    let touch = player.app.os_view();
    let shown: Vec<_> = touch.pads.iter().map(|pad| pad.name.clone()).collect();
    assert_eq!(names, shown, "pad 1 first, named as the pads are");
    assert_eq!(at, Some(0));
    // A pad pressed while SHIFT is held plays and is marked.
    player.tap(2);
    assert!(matches!(
        player.app.page().body,
        Body::Pads { at: Some(2), .. }
    ));
    player.app.set_shift(false);
    let page = player.app.page();
    assert!(!matches!(page.body, Body::Pads { .. }));
    assert!(!page.hint.contains("SHIFT"), "said once: {}", page.hint);
    // An empty pad says so.
    player.app.press(Key::Bank);
    player.app.set_shift(true);
    let Body::Pads { names, .. } = player.app.page().body else {
        panic!("the empty bank is mapped too");
    };
    assert!(names.iter().all(String::is_empty));
    player.app.set_shift(false);
    player.app.press(Key::Shift);
    player.app.press(Key::Bank);
    // SHIFT tapped shows the map, and SHIFT + a key still does its own job.
    player.app.press(Key::Shift);
    assert!(matches!(player.app.page().body, Body::Pads { .. }));
    player.app.press(Key::Open(Screen::Song));
    assert!(
        player.app.page().hint.contains("saved"),
        "SHIFT + SONG saves"
    );
    assert!(!matches!(player.app.page().body, Body::Pads { .. }));
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// On SOUNDS a press on a pad in use puts the sound turned to there, and UNDO says what came
/// back. Layering is a push with SHIFT, said in full.
#[test]
fn sounds_put_on_a_used_pad_and_undo_brings_the_old_one_back() {
    let mut player = Player::new("replace");
    let names: Vec<_> = player
        .app
        .os_view()
        .pads
        .iter()
        .map(|pad| pad.name.clone())
        .collect();
    player.app.press(Key::Open(Screen::Sounds));
    player.app.turn_select(1);
    let Body::List { rows, at } = player.app.page().body else {
        panic!("SOUNDS lists the sounds");
    };
    let chosen = rows[at].0.clone();
    let hint = player.app.page().hint;
    assert!(
        hint.contains("SHIFT + push: add it as a layer of A01"),
        "{hint}"
    );
    assert!(samplermpc::screen::fits_hint(&hint), "said whole: {hint}");
    let pad = (0..16)
        .find(|pad| names[*pad] != chosen && !names[*pad].is_empty())
        .unwrap();
    let was = names[pad].clone();
    player.app.press_pad(pad, 100);
    assert_eq!(player.app.os_view().pads[pad].name, chosen);
    let said = player.app.page().hint;
    assert!(said.contains(&format!("replaced {was}")), "{said}");
    assert!(said.contains(&format!("UNDO brings {was} back")), "{said}");
    player.app.press(Key::Undo);
    assert_eq!(player.app.os_view().pads[pad].name, was);
    let said = player.app.page().hint;
    assert!(said.contains(&format!("{was} is back")), "{said}");
    // The pad that plays only that sound just plays it.
    player.app.press_pad(pad, 100);
    player.app.press_pad(pad, 100);
    assert_eq!(player.app.os_view().pads[pad].name, chosen);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// ERASE + a pad wipes its hits and says which; ERASE + SHIFT + a pad takes its sound off
/// only when the same pad is pressed again.
#[test]
fn erase_says_what_it_wiped_and_a_sound_needs_a_second_press() {
    let mut player = Player::new("erase");
    player.app.select(1);
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 100);
    player.app.press_pad(8, 100);
    player.app.press(Key::Back);
    let snare = player.app.os_view().pads[1].name.clone();
    player.app.press(Key::Erase);
    player.app.press_pad(1, 100);
    let said = player.app.page().hint;
    assert!(
        said.contains(&format!("Erased {snare}'s 2 hits on A02")),
        "{said}"
    );
    assert!(player.app.os_view().pads[1].used, "the sound stays");
    // SHIFT + pad asks first, naming the sound and the pad.
    player.app.set_shift(true);
    player.app.press_pad(1, 100);
    player.app.set_shift(false);
    assert!(player.app.os_view().pads[1].used);
    let said = player.app.page().hint;
    assert_eq!(said, format!("Press again to remove {snare} from pad A02"));
    let (_, leave) = player.app.page().banner.expect("the screen asks");
    assert!(leave.contains("A02 again"), "{leave}");
    player.app.press_pad(1, 100);
    assert!(
        !player.app.os_view().pads[1].used,
        "the second press takes it"
    );
    // A press on another pad, or a key between, never takes a sound.
    player.app.press(Key::Shift);
    player.app.press_pad(2, 100);
    player.app.press_pad(3, 100);
    assert!(player.app.os_view().pads[2].used && player.app.os_view().pads[3].used);
    player.app.press(Key::Undo);
    player.app.press_pad(3, 100);
    assert!(player.app.os_view().pads[3].used);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// A muted pad lights dimmer than one that plays, in MUTE and after; a soloed pad lights
/// bright, so MUTE and SOLO never look alike.
#[test]
fn a_muted_pad_lights_dimmer_than_a_playing_one() {
    let mut player = Player::new("mutelight");
    player.app.press(Key::Mute);
    player.app.press_pad(2, 100);
    let (muted, playing) = (player.app.pad_light(2), player.app.pad_light(3));
    assert!(muted.1 < playing.1, "{muted:?} {playing:?}");
    assert_eq!(light(&player.app, "led-mute"), 1.0, "MUTE lights steady");
    player.app.press(Key::Mute);
    player.app.select(2);
    let (muted, playing) = (player.app.pad_light(2), player.app.pad_light(3));
    assert!(
        muted.1 < playing.1,
        "selected and muted, still dimmer: {muted:?} {playing:?}"
    );
    player.app.press(Key::Shift);
    player.app.press(Key::Mute);
    player.app.press_pad(5, 100);
    let soloed = player.app.pad_light(5);
    assert!(
        soloed.1 > playing.1 && soloed.1 > muted.1 * 3.0,
        "{soloed:?}"
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn tap_tempo_opens_the_tempo_page_where_select_sets_it() {
    let mut player = Player::new("tap-tempo");
    player.app.press(Key::Open(Screen::Steps));
    for _ in 0..4 {
        player.app.press(Key::Tap);
        std::thread::sleep(Duration::from_millis(400));
    }
    assert_eq!(player.app.screen, Screen::Tempo, "TAP shows the tempo");
    let hint = player.app.page().hint;
    assert!(hint.starts_with("Tempo ") && hint.contains("BPM"), "{hint}");
    // Turning SELECT goes on from the tapped tempo, a whole BPM a click.
    let tapped = player.app.sequence().tempo;
    player.app.turn_select(-3);
    assert_eq!(player.app.sequence().tempo, tapped.round() - 3.0);
    // SHIFT + TAP (MATCH) names what changes: the sound, not the tempo.
    player.app.press(Key::Shift);
    player.app.press(Key::Tap);
    let hint = player.app.page().hint;
    assert!(
        hint.contains("UNDO: as it was")
            || hint.starts_with("No tempo found")
            || hint.contains("MATCH fits a loop"),
        "{hint}"
    );
    // SHIFT + METRONOME still opens and closes it, and so does a click on the BPM.
    player.app.press(Key::Back);
    assert_eq!(player.app.screen, Screen::Home);
    player.app.press(Key::Shift);
    player.app.press(Key::Click);
    assert_eq!(player.app.screen, Screen::Tempo);
    player.app.press(Key::Shift);
    player.app.press(Key::Click);
    assert_eq!(player.app.screen, Screen::Home);
    player.app.click_screen(0.8, 0.05);
    assert_eq!(
        player.app.screen,
        Screen::Tempo,
        "the BPM on the screen opens TEMPO"
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn the_tempo_page_steps_whole_bpm_tenths_with_shift_and_sets_the_count_in() {
    let mut player = Player::new("tempo-page");
    player.app.press(Key::Shift);
    player.app.press(Key::Click);
    let page = player.app.page();
    assert!(page.hint.contains("(SHIFT: 0.1)"), "{}", page.hint);
    assert!(
        page.hint.contains("SHIFT + push: count-in"),
        "{}",
        page.hint
    );
    assert!(!page.hint.contains("arrow") && !page.hint.contains("Type"));
    let tempo = player.app.sequence().tempo;
    player.app.turn_select(-28);
    assert_eq!(player.app.sequence().tempo, tempo - 28.0);
    player.app.set_shift(true);
    player.app.turn_select(3);
    player.app.set_shift(false);
    assert!((player.app.sequence().tempo - (tempo - 27.7)).abs() < 0.01);
    // SHIFT + push sets the count-in, and the page says so.
    player.app.set_shift(true);
    player.app.push_select();
    player.app.set_shift(false);
    let Body::Words { small, .. } = player.app.page().body else {
        panic!("TEMPO shows the BPM in words");
    };
    assert!(small.contains("count-in 1 bar"), "{small}");
    // A plain push confirms: done, back HOME.
    player.app.push_select();
    assert_eq!(player.app.screen, Screen::Home);
    player.app.press(Key::Record);
    let (_, words) = player.app.record_progress().expect("it counts in");
    assert!(words.starts_with("Count-in"), "{words}");
    player.app.press(Key::Stop);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn snap_shows_first_and_fixes_recorded_hits_from_the_device() {
    let mut player = Player::new("snap-fix");
    // Snap off: show it, then 1/16 triplet, 1/32, off.
    for _ in 0..4 {
        player.app.press(Key::Tc);
    }
    assert!(player.app.page().hint.starts_with("Snap off"));
    player.app.press(Key::Record);
    player.tap(0);
    player.run(0.37);
    player.tap(0);
    player.app.press(Key::Record);
    player.app.press(Key::Stop);
    let off_grid = |player: &Player| player.events().iter().any(|(tick, _)| tick % 240 != 0);
    assert!(off_grid(&player), "{:?}", player.events());
    // The first press only shows the snap; then 1/8, then 1/16.
    player.app.press(Key::Tc);
    assert!(player.app.page().hint.starts_with("Snap off"));
    player.app.press(Key::Tc);
    player.app.press(Key::Tc);
    let hint = player.app.page().hint;
    assert!(
        hint.starts_with("Snap 1/16.") && hint.contains("Push SELECT"),
        "{hint}"
    );
    player.app.push_select();
    assert!(!off_grid(&player), "{:?}", player.events());
    player.app.press(Key::Undo);
    assert!(off_grid(&player), "UNDO puts them back");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn the_pan_knob_turns_both_ways_and_rests_at_mid() {
    let mut player = Player::new("pan");
    player.app.press(Key::Open(Screen::Mix));
    assert_eq!(player.app.page().dials[1].name, "Pan");
    player.app.nudge(1, 1.0);
    assert_eq!(player.app.page().dials[1].value, "R 2");
    player.app.nudge(1, 1.0);
    assert_eq!(player.app.page().dials[1].value, "R 4");
    for _ in 0..3 {
        player.app.nudge(1, -1.0);
    }
    assert_eq!(player.app.page().dials[1].value, "L 2");
    player.app.nudge(1, 1.0);
    assert_eq!(player.app.page().dials[1].value, "Mid");
    // The knob's big value goes with the page it was turned on.
    assert!(player.app.page().popup.is_some());
    player.app.press(Key::Open(Screen::Steps));
    assert!(player.app.page().popup.is_none());
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn steps_sit_like_the_pads_and_show_the_whole_beat() {
    let mut player = Player::new("steps-beat");
    // A new beat is one bar.
    assert_eq!(
        player.app.sequence().length,
        samplermpc::project::model::Length::Bars(1)
    );
    // The kick on steps 1 and 9, then the snare (pad 2) on 5.
    player.app.press(Key::Open(Screen::Steps));
    for pad in [0, 8] {
        player.app.press_pad(pad, 100);
        player.app.release_pad(pad);
    }
    player.app.select(1);
    player.app.press_pad(4, 100);
    player.app.release_pad(4);
    let page = player.app.page();
    let Body::Steps { steps, others, .. } = &page.body else {
        panic!()
    };
    assert!(steps[4] > 0.0 && steps[0] == 0.0, "the snare's own hits");
    assert_eq!(
        (others[0], others[8], others[4]),
        (1, 1, 0),
        "the kick shows"
    );
    // Step 1 is drawn bottom left and 13 top left, where those pads are.
    let size = samplermpc::screen::SIZE;
    let (wide, tall) = (size.0 as f32, size.1 as f32);
    let spot = |x: f32, y: f32| samplermpc::screen::spot(&page, x / wide, y / tall);
    let low_left = spot(100.0, 360.0);
    let high_left = spot(100.0, 125.0);
    let high_right = spot(wide - 100.0, 125.0);
    assert_eq!(
        (low_left, high_left, high_right),
        (
            Some(samplermpc::screen::Spot::Item(0)),
            Some(samplermpc::screen::Spot::Item(12)),
            Some(samplermpc::screen::Spot::Item(15)),
        )
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn copy_on_steps_copies_the_bar_and_select_turns_to_it() {
    let mut player = Player::new("steps-bars");
    player.app.press(Key::Open(Screen::Steps));
    assert!(player.app.page().subject.ends_with("bar 1 of 1"));
    player.app.press_pad(0, 100);
    player.app.press_pad(10, 100);
    // COPY on a one-bar beat: bar 1 onto a new bar 2, and bar 2 shows. The pad keeps its sound.
    let kick = pad_of(&player, 0);
    player.app.press(Key::Copy);
    assert!(
        player.app.page().banner.is_none(),
        "COPY on STEPS waits for no pad"
    );
    assert_eq!(pad_of(&player, 0), kick);
    assert!(player.app.page().hint.starts_with("Bar 1 copied"));
    assert!(player.app.page().subject.ends_with("bar 2 of 2"));
    assert_eq!(player.events(), [(0, 0), (2400, 0), (3840, 0), (6240, 0)]);
    // The last bar of two: COPY says how to grow the beat instead.
    player.app.press(Key::Copy);
    assert_eq!(player.app.sequence().ticks(), 2 * 3840);
    assert!(player.app.page().hint.contains("SHIFT + COPY"));
    // On bar 2, pad 2 changes bar 2 only; COPY from bar 1 brings bar 1 back over it.
    player.app.press_pad(1, 100);
    assert_eq!(player.events().len(), 5);
    // SHIFT + SELECT turns a whole bar; plain SELECT past step 16 goes on to the next bar.
    player.app.press(Key::Shift);
    player.app.turn_select(-1);
    assert!(player.app.page().subject.ends_with("bar 1 of 2"));
    player.app.press(Key::Copy);
    assert_eq!(player.events().len(), 4, "bar 1 copied over bar 2");
    player.app.press(Key::Undo);
    assert_eq!(player.events().len(), 5);
    player.app.press(Key::Shift);
    player.app.turn_select(-1);
    player.app.turn_select(14);
    let subject = player.app.page().subject;
    assert!(subject.ends_with("bar 1 of 2"), "{subject}");
    player.app.turn_select(1);
    let subject = player.app.page().subject;
    assert!(subject.ends_with("bar 2 of 2"), "{subject}");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn record_or_overdub_on_steps_goes_home_so_the_pads_play() {
    for key in [Key::Record, Key::Overdub] {
        let mut player = Player::new("steps-live");
        player.app.press(Key::Open(Screen::Steps));
        player.app.press(key);
        assert_eq!(player.app.screen, Screen::Home);
        let hint = player.app.page().hint;
        // RECORD on an empty beat, with the click off, names the key that gives one.
        let names = if key == Key::Record {
            "METRONOME"
        } else {
            "OVERDUB"
        };
        assert!(
            hint.starts_with("Left STEPS. ") && hint.contains(names),
            "{hint}"
        );
        player.app.press(Key::Stop);
        std::fs::remove_dir_all(&player.home).unwrap();
    }
}

#[test]
fn save_shows_the_beat_page_with_new_open_and_export() {
    let mut player = Player::new("save-beat");
    player.tap(0);
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 120);
    // SHIFT + SONG, printed SAVE: saved, and everything done with the beat is on one page.
    player.app.press(Key::Shift);
    player.app.press(Key::Open(Screen::Song));
    let page = player.app.page();
    assert_eq!((page.title.as_str(), page.saved), ("BEAT", "Saved"));
    assert!(page.hint.starts_with(&format!(
        "{} is saved. Turn SELECT to Export",
        player.app.project.name
    )));
    let Body::List { rows, at } = page.body else {
        panic!("BEAT is a list")
    };
    let names: Vec<_> = rows.iter().map(|row| row.0.as_str()).collect();
    assert_eq!(&names[..3], ["Saved", "New beat", "Export a sound file"]);
    assert_eq!(at, 0);
    // A push on Saved saves again; Export is two turns down.
    player.app.push_select();
    assert!(player.app.page().hint.ends_with("is saved"));
    player.app.turn_select(2);
    player.app.push_select();
    assert_eq!(player.app.page().title, "EXPORT");
    player.app.push_select();
    player.until(|player| {
        player.run(0.01);
        player.app.page().hint.starts_with("Exported")
    });
    // BACK: to BEAT, then to the page SAVE was pressed on.
    player.app.press(Key::Back);
    assert_eq!(player.app.page().title, "BEAT");
    player.app.press(Key::Back);
    assert_eq!(player.app.screen, Screen::Steps);
    // A second beat, then the first is opened again from the same page.
    let first = player.app.project.name.clone();
    player.app.press(Key::Shift);
    player.app.press(Key::Open(Screen::Song));
    player.app.turn_select(1);
    player.app.push_select();
    player.app.push_select();
    assert_ne!(player.app.project.name, first);
    player.app.press(Key::Shift);
    player.app.press(Key::Open(Screen::Song));
    let Body::List { rows, .. } = player.app.page().body else {
        panic!("BEAT is a list")
    };
    let at = rows.iter().position(|row| row.0 == first).expect("listed");
    assert_eq!(rows[at].1, "push: open");
    player.app.turn_select(at as i32);
    player.app.push_select();
    assert_eq!(player.app.project.name, first);
    // SONG keeps a row that leads to BEAT.
    player.app.press(Key::Open(Screen::Song));
    player.app.turn_select(50);
    let Body::List { rows, at } = player.app.page().body else {
        panic!("SONG is a list")
    };
    assert_eq!(rows[at].0, "Save or export");
    player.app.push_select();
    assert_eq!(player.app.screen, Screen::Beats);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_new_sequence_becomes_a_variation_with_one_push() {
    let mut player = Player::new("variation");
    player.tap(0);
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 120);
    player.app.press_pad(8, 120);
    let hits = player.events();
    assert_eq!(hits.len(), 2);
    player.app.press(Key::Shift);
    player.app.press(Key::Seq);
    assert!(player.events().is_empty());
    let hint = player.app.page().hint;
    assert!(
        hint.contains("Push SELECT to copy Sequence 1 instead"),
        "{hint}"
    );
    player.app.push_select();
    // The push turns the new empty sequence into the copy: still two, named by number.
    assert_eq!(player.app.project.sequences.len(), 2);
    assert_eq!(player.app.sequence().name, "Sequence 2");
    assert!(
        player
            .app
            .page()
            .hint
            .starts_with("Sequence 2 is now a copy of Sequence 1")
    );
    assert_eq!(player.events(), hits, "every hit is copied");
    // SONG lists the two, and nothing that reads as a third.
    player.app.press(Key::Open(Screen::Song));
    let Body::List { rows, at } = player.app.page().body else {
        panic!("SONG is a list")
    };
    assert_eq!(
        rows[at].0, "Add Sequence 1 to the song",
        "an empty song opens on the first sequence, where songs start"
    );
    let named: Vec<_> = rows.iter().map(|row| row.0.as_str()).collect();
    assert_eq!(
        named[..4],
        [
            "Add Sequence 1 to the song",
            "Add Sequence 2 to the song",
            "Make a copy of Sequence 2",
            "Make a new, empty sequence",
        ]
    );
    player.app.press(Key::Open(Screen::Steps));
    // The push did not also put a step in, and one UNDO takes the whole sequence away.
    player.app.press(Key::Undo);
    assert_eq!(player.app.project.sequences.len(), 1);
    assert_eq!(player.app.page().hint, "Undone: new sequence");
    // Once something else is pressed, a push on SELECT does what it always does.
    player.app.press(Key::Shift);
    player.app.press(Key::Seq);
    player.app.press(Key::Click);
    player.app.push_select();
    assert_eq!(player.app.sequence().name, "Sequence 2");
    assert_eq!(player.events().len(), 1, "the push put a step in");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_mixer_effect_is_picked_in_place_and_the_mixer_stays() {
    use samplermpc::screen::os::{Spot, Tab, draw};
    let mut player = Player::new("mixer-effect");
    player.app.open_os();
    player.app.os = Some(Tab::Mixer);
    let find = |app: &mut App, spot: Spot| {
        let (_, hits) = draw(&app.os_view(), (1440, 900), 1.0);
        hits.into_iter()
            .find(|hit| hit.spot == spot)
            .expect("the Mixer shows it")
    };
    let middle = |rect: [f32; 4]| (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    let tap = |player: &mut Player, spot: Spot| {
        let hit = find(&mut player.app, spot);
        player.app.os_press(hit, middle(hit.rect));
        player.app.os_release(hit);
    };
    // The cell opens a list of every effect, over the strips.
    tap(&mut player, Spot::StripEffects(0));
    let view = player.app.os_view();
    assert_eq!(view.tab, Tab::Mixer);
    assert!(view.fx_picker.is_some());
    // Reverb is picked by name, and is heard at once; the pad still plays.
    tap(&mut player, Spot::EffectPick(7));
    let view = player.app.os_view();
    assert_eq!(view.strips[0].effects, ["Space"]);
    assert!(view.hint.contains("Drag Amount"), "{}", view.hint);
    assert!(player.tap(0) > 0.01);
    // More of it, from the list's Amount: the device's PAD page shows the same.
    let amount = find(&mut player.app, Spot::EffectAmount);
    let [x, y, w, h] = amount.rect;
    player.app.os_press(amount, (x + w * 0.8, y + h / 2.0));
    player.app.os_release(amount);
    let (shown, _) = player.app.os_view().fx_picker.unwrap().amount.unwrap();
    assert_eq!(shown.value, "80%");
    player.app.close_os();
    player.app.press(Key::Open(Screen::Pad));
    player.app.turn_select(4);
    let dials = player.app.page().dials;
    assert_eq!((dials[2].name, dials[2].value.as_str()), ("Space", "80%"));
    // UNDO takes back one change at a time.
    player.app.press(Key::Back);
    player.app.open_os();
    player.app.os = Some(Tab::Mixer);
    player.app.press(Key::Undo);
    assert_eq!(player.app.os_view().strips[0].effects, ["Space"]);
    player.app.press(Key::Undo);
    assert!(player.app.os_view().strips[0].effects.is_empty());
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// BANK goes through the banks with sounds and one empty bank after them, around; SHIFT + BANK
/// the other way. Each says what the bank holds. While a sound waits for its pad, any bank.
#[test]
fn bank_goes_to_the_banks_in_use_and_one_empty_one() {
    let mut player = Player::new("bank-steps");
    // Bank A full, B pads 1-8, C pad 1; D to H empty.
    fill_pads(&mut player, |pad| !(pad < 24 || pad == 32));
    let kick = player.app.project.pad_name(&pad_of(&player, 0)).unwrap();
    player.app.select(0);
    let mut banks = Vec::new();
    let mut hints = Vec::new();
    for _ in 0..4 {
        player.app.press(Key::Bank);
        banks.push(player.app.bank());
        hints.push(player.app.page().hint);
    }
    assert_eq!(banks, [1, 2, 3, 0], "B, C, the empty D, around to A");
    assert_eq!(hints[0], format!("Bank B: {kick} 1-8"));
    assert_eq!(hints[1], format!("Bank C: {kick} on 1"));
    assert_eq!(hints[2], "Bank D is empty");
    assert_eq!(hints[3], format!("Bank A: {kick} 1-16"));
    // SHIFT + BANK goes back the same way.
    player.app.set_shift(true);
    player.app.press(Key::Bank);
    let back = player.app.bank();
    player.app.press(Key::Bank);
    player.app.set_shift(false);
    assert_eq!((back, player.app.bank()), (3, 2), "A back to D, then C");
    // The empty bank says where BANK goes.
    player.app.press(Key::Bank);
    let Body::Words { small, .. } = player.app.page().body else {
        panic!("bank D says it is empty");
    };
    assert_eq!(small, "BANK goes on to A, SHIFT + BANK back to C");
    // A sound waiting for its pad may go to any bank.
    player.app.press(Key::Open(Screen::Sounds));
    player.app.turn_select(1);
    player.app.push_select();
    assert!(player.app.page().banner.is_some(), "it waits for a pad");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..8 {
        player.app.press(Key::Bank);
        seen.insert(player.app.bank());
    }
    assert_eq!(seen.len(), 8, "every bank, {seen:?}");
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// "Blinking pads are empty" is said only when a pad shown is empty; else what to do.
#[test]
fn a_sound_waiting_says_which_pads_are_empty_only_when_some_are() {
    let mut player = Player::new("wait-words");
    let wait = |player: &mut Player| {
        player.app.press(Key::Open(Screen::Sounds));
        player.app.turn_select(1);
        player.app.push_select();
        assert!(player.app.page().banner.is_some(), "it waits for a pad");
        let hint = player.app.page().hint;
        player.app.press(Key::Undo);
        player.app.press(Key::Back);
        hint
    };
    // Bank A is the full starter kit; other banks have room.
    assert_eq!(
        wait(&mut player),
        "Press a pad to replace its sound, or BANK for empty pads"
    );
    // A05 empty: it blinks.
    fill_pads(&mut player, |pad| pad == 4);
    player.app.select(0);
    assert_eq!(
        wait(&mut player),
        "Press a pad to put it on. Blinking pads are empty"
    );
    fill_pads(&mut player, |_| false);
    player.app.select(0);
    assert_eq!(
        wait(&mut player),
        "Every pad is used: press a pad to replace its sound"
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn swing_from_snap_s_print_then_the_tempo_again() {
    let mut player = Player::new("swing");
    let tempo = player.app.sequence().tempo;
    // SHIFT + SNAP, printed SWING: TEMPO opens with SELECT on Swing, nothing changed yet.
    player.app.press(Key::Shift);
    player.app.press(Key::Tc);
    let page = player.app.page();
    assert_eq!(page.title, "TEMPO");
    assert_eq!(page.focus, Some(1));
    assert_eq!(player.app.sequence().swing, 0.5);
    player.app.turn_select(6);
    assert!((player.app.sequence().swing - 0.56).abs() < 1e-9);
    // SHIFT + METRONOME: SELECT on the tempo again, the swing kept.
    player.app.press(Key::Shift);
    player.app.press(Key::Click);
    player.app.turn_select(-3);
    assert_eq!(player.app.sequence().tempo, tempo - 3.0);
    assert!((player.app.sequence().swing - 0.56).abs() < 1e-9);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn song_shows_its_order_at_a_glance_and_its_rows_stay_put() {
    let mut player = Player::new("song-order");
    player.app.press(Key::Shift);
    player.app.press(Key::Seq);
    player.app.press(Key::Seq);
    player.app.press(Key::Open(Screen::Song));
    assert_eq!(player.app.page().subject, "is empty");
    let row = |player: &mut Player| {
        let Body::List { rows, at } = player.app.page().body else {
            panic!("SONG is a list")
        };
        rows[at].0.clone()
    };
    // 1 1 2 1: each push adds at the end, and the rows above the parts never move as the
    // song grows, so SELECT stays on what it was on and the rows to make one stay put.
    assert_eq!(row(&mut player), "Add Sequence 1 to the song");
    player.app.push_select();
    assert_eq!(row(&mut player), "Add Sequence 1 to the song");
    player.app.turn_select(2);
    assert_eq!(row(&mut player), "Make a copy of Sequence 1");
    player.app.turn_select(-2);
    player.app.push_select();
    player.app.turn_select(1);
    assert_eq!(row(&mut player), "Add Sequence 2 to the song");
    player.app.push_select();
    player.app.turn_select(-1);
    player.app.push_select();
    assert_eq!(player.app.page().subject, "plays 1 1 2 1");
    let Body::List { rows, .. } = player.app.page().body else {
        panic!()
    };
    assert_eq!(rows[0].1, "3x in song");
    assert_eq!(rows[2].0, "Make a copy of Sequence 1");
    assert_eq!(rows[3].0, "Make a new, empty sequence");
    assert_eq!(rows[4].0, "Part 1: Sequence 1");
    assert_eq!(rows[8].0, "Save or export");
    // Making one is worded as such, and SELECT goes to the row that adds it.
    player.app.turn_select(3);
    assert!(
        player
            .app
            .page()
            .hint
            .starts_with("Push: Sequence 3, empty")
    );
    player.app.push_select();
    assert_eq!(player.app.project.sequences.len(), 3);
    assert_eq!(row(&mut player), "Add Sequence 3 to the song");
    assert!(player.app.page().hint.ends_with("Push: add it to the song"));
    player.app.push_select();
    assert_eq!(player.app.page().subject, "plays 1 1 2 1 3");
    // The status names the sequence once there is more than one, and NEXT SEQ lights it.
    let page = player.app.page();
    assert!(page.note.starts_with("SEQ 3 · "), "{}", page.note);
    player.app.press(Key::Seq);
    let page = player.app.page();
    assert!(
        page.note.starts_with("SEQ 1 · ") && page.note_lit,
        "{}",
        page.note
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn export_takes_the_song_once_it_has_parts_and_says_where_it_went() {
    let mut player = Player::new("export-song");
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 120);
    player.app.press(Key::Open(Screen::Song));
    player.app.push_select();
    assert_eq!(player.app.project.song.len(), 1);
    // SONG's last row leads to BEAT, where one push on Export, the third row, writes the song.
    player.app.turn_select(50);
    player.app.push_select();
    player.app.turn_select(2);
    player.app.push_select();
    let page = player.app.page();
    assert_eq!(page.title, "EXPORT");
    assert_eq!(page.dials[0].value, "Song");
    player.until(|player| {
        player.run(0.01);
        matches!(player.app.page().body, Body::Words { .. })
    });
    let Body::Words { big, small } = player.app.page().body else {
        panic!("EXPORT says what it wrote")
    };
    assert!(big.starts_with("Beat.wav"), "{big}");
    assert!(
        small.starts_with("It is in ") && small.ends_with("exports"),
        "{small}"
    );
    assert!(player.home.join("Beat/exports/Beat.wav").is_file());
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn a_held_lit_step_is_changed_with_the_knobs_and_a_tap_takes_it_away() {
    let mut player = Player::new("steps-hold");
    player.app.press(Key::Open(Screen::Steps));
    // An empty step: the press puts the hit there, and letting go keeps it.
    player.app.press_pad(4, 100);
    player.app.release_pad(4);
    assert_eq!(player.events(), [(960, 0)]);
    // Held, a lit step stays and names its values; a knob turned while held keeps it.
    player.app.press_pad(4, 100);
    let hint = player.app.page().hint;
    assert!(
        hint.starts_with("Step 5: Strength 100, Chance 100%"),
        "{hint}"
    );
    assert!(samplermpc::screen::fits_hint(&hint), "said whole: {hint}");
    assert_eq!(player.events(), [(960, 0)], "holding never takes it away");
    for _ in 0..10 {
        player.app.nudge(0, -1.0);
    }
    player.app.release_pad(4);
    let step = player.app.sequence().tracks[0].events[0];
    assert!(step.velocity < 100, "softer: {}", step.velocity);
    assert_eq!(player.events(), [(960, 0)], "turned while held: kept");
    // A tap on a lit step, no knob turned: it goes, and UNDO brings it back.
    player.app.press_pad(4, 100);
    player.app.release_pad(4);
    assert!(player.events().is_empty());
    assert!(player.app.page().hint.contains("UNDO brings it back"));
    player.app.press(Key::Undo);
    assert_eq!(player.events(), [(960, 0)]);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn one_record_pass_stops_recording_and_keeps_the_beat_playing() {
    let mut player = Player::new("record-pass");
    player.app.press(Key::Record);
    let (_, words) = player.app.record_progress().expect("armed");
    assert!(words.starts_with("Waiting for your first hit"), "{words}");
    player.tap(0);
    let (_, words) = player.app.record_progress().expect("recording");
    assert!(words.starts_with("Recording bar 1 of 1"), "{words}");
    player.run(0.45);
    player.tap(1);
    // One pass of what is heard, however fast the clock on the wall goes: a bar of 120 BPM.
    // Half a second of it is gone already.
    let mut heard = 0.0;
    while player.app.record_progress().is_some() {
        player.run(0.05);
        heard += 0.05;
        assert!(heard < 1.7, "one pass, not more: {heard} s");
    }
    assert!(heard > 1.2, "a whole pass: {heard} s");
    let hint = player.app.page().hint;
    assert!(
        hint.starts_with("Recorded 2 hits. It keeps playing. UNDO"),
        "{hint}"
    );
    assert!(player.app.playing(), "the groove goes on");
    // It plays the take back, and records nothing more.
    player.run(2.2);
    assert!(player.app.playing());
    player.tap(2);
    player.run(0.1);
    assert_eq!(player.events().len(), 2, "{:?}", player.events());
    player.app.press(Key::Undo);
    assert!(player.events().is_empty());
    player.app.press(Key::Stop);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn erase_held_while_playing_takes_only_the_hits_that_pass() {
    let mut player = Player::new("erase-hold");
    player.app.press(Key::Open(Screen::Steps));
    for step in [0, 4, 8, 12] {
        player.app.press_pad(step, 100);
        player.app.release_pad(step);
    }
    player.app.press(Key::Open(Screen::Steps));
    player.app.press(Key::Play);
    player.run(0.1);
    player.app.press(Key::Erase);
    let (_, leave) = player.app.page().banner.expect("ERASE names itself");
    assert!(leave.starts_with("Hold a pad"), "{leave}");
    // Held for a little over a beat: one or two kicks pass under the playhead and go.
    player.app.press_pad(0, 100);
    player.run(0.6);
    player.app.release_pad(0);
    let left = player.events().len();
    assert!((2..4).contains(&left), "{:?}", player.events());
    let hint = player.app.page().hint;
    assert!(
        hint.starts_with("Erased ") && hint.contains("UNDO"),
        "{hint}"
    );
    player.app.press(Key::Undo);
    assert_eq!(player.events().len(), 4, "one UNDO brings the hold back");
    // Stopped, a press wipes the pad, and says so.
    player.app.press(Key::Stop);
    player.run(0.1);
    let (_, leave) = player.app.page().banner.expect("still erasing");
    assert!(leave.starts_with("Press a pad: all its hits go"), "{leave}");
    player.app.press_pad(0, 100);
    player.app.release_pad(0);
    assert!(player.events().is_empty());
    assert!(player.app.page().hint.contains("4 hits"));
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn copy_and_erase_end_on_a_page_key() {
    let mut player = Player::new("copy-leaves");
    player.app.press(Key::Copy);
    assert!(player.app.page().banner.is_some());
    player.app.press(Key::Open(Screen::Song));
    assert!(
        player.app.page().banner.is_none(),
        "COPY ends with the page"
    );
    player.app.press(Key::Open(Screen::Mix));
    assert!(player.app.page().banner.is_none());
    // ERASE too: armed on one page, a push on SONG must not delete a sequence unasked.
    player.app.press(Key::Erase);
    player.app.press(Key::Open(Screen::Song));
    assert!(
        player.app.page().banner.is_none(),
        "ERASE ends with the page"
    );
    assert!(
        player.app.page().hint.contains("Erase is off"),
        "{}",
        player.app.page().hint
    );
    // Pressed on SONG itself, it stays for that page's push.
    player.app.press(Key::Erase);
    let (what, _) = player.app.page().banner.expect("ERASE on SONG");
    assert_eq!(what, "Erase");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn export_warns_of_muted_pads_and_next_seq_says_how_to_make_one() {
    let mut player = Player::new("export-muted");
    // One sequence: NEXT SEQ says how to make another instead of doing nothing.
    player.app.press(Key::Seq);
    assert!(player.app.page().hint.contains("SHIFT + NEXT SEQ"));
    // A hit, then the kick muted: EXPORT says it won't be in the file, and its own hint shows.
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 120);
    player.app.release_pad(0);
    player.app.select(1);
    player.app.press_pad(4, 120);
    player.app.release_pad(4);
    player.app.press(Key::Open(Screen::Steps));
    player.app.press(Key::Mute);
    player.app.press_pad(0, 120);
    player.app.press(Key::Mute);
    player.app.press(Key::Shift);
    player.app.press(Key::Open(Screen::Song));
    player.app.turn_select(2);
    player.app.push_select();
    let page = player.app.page();
    assert_eq!(page.title, "EXPORT");
    assert!(
        page.hint.starts_with("Push SELECT: write it"),
        "{}",
        page.hint
    );
    let Body::Words { small, .. } = page.body else {
        panic!("EXPORT says what it writes")
    };
    assert!(small.contains("1 pad is muted"), "{small}");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn copy_on_song_copies_the_sequence_and_a_song_reopens_on_the_shown_one() {
    let mut player = Player::new("song-copy");
    player.tap(0);
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 120);
    let hits = player.events();
    player.app.press(Key::Open(Screen::Song));
    let hint = player.app.page().hint;
    assert!(
        hint.starts_with("Push: Sequence 1 starts the song"),
        "{hint}"
    );
    player.app.push_select();
    // COPY on a page about sequences copies the sequence, as its row does.
    player.app.press(Key::Copy);
    assert_eq!(player.app.project.sequences.len(), 2);
    assert_eq!(player.app.sequence().name, "Sequence 2");
    assert_eq!(player.events(), hits, "every hit is copied");
    let hint = player.app.page().hint;
    assert!(
        hint.starts_with("Sequence 2 is a copy of Sequence 1. Push: add it"),
        "{hint}"
    );
    assert!(
        !player
            .app
            .page()
            .banner
            .is_some_and(|(top, _)| top.contains("Copy"))
    );
    player.app.push_select();
    assert_eq!(player.app.page().subject, "plays 1 2");
    // With parts in the song, SONG opens on the sequence the pads play.
    player.app.press(Key::Open(Screen::Song));
    player.app.press(Key::Open(Screen::Song));
    let Body::List { rows, at } = player.app.page().body else {
        panic!("SONG is a list")
    };
    assert_eq!(rows[at].0, "Add Sequence 2 to the song");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn one_click_of_space_turns_the_reverb_on() {
    let mut player = Player::new("space-click");
    assert_eq!(player.app.page().dials[2].name, "Space");
    player.app.nudge(2, 1.0);
    assert_eq!(player.app.page().dials[2].value, "1%");
    player.app.nudge(2, 5.0);
    assert_ne!(player.app.page().dials[2].value, "0%");
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn steps_follow_the_playing_bar_until_select_is_turned() {
    let mut player = Player::new("steps-follow");
    player.app.press(Key::Open(Screen::Steps));
    player.app.press_pad(0, 100);
    player.app.release_pad(0);
    // SHIFT + COPY: two bars, the second playing what the first does.
    player.app.press(Key::Shift);
    player.app.press(Key::Copy);
    assert!(player.app.page().subject.ends_with("bar 1 of 2"));
    player.app.press(Key::Play);
    // At 120 BPM a bar lasts 2 s: by 2.5 s the second bar plays, and STEPS shows it.
    player.until(|player| {
        player.run(0.05);
        player.app.page().subject.ends_with("bar 2 of 2")
    });
    player.app.press(Key::Stop);
    std::fs::remove_dir_all(&player.home).unwrap();
}

#[test]
fn the_song_page_names_the_part_that_plays() {
    let mut player = Player::new("song-playing");
    player.app.press(Key::Shift);
    player.app.press(Key::Seq);
    player.app.press(Key::Open(Screen::Song));
    // Sequence 1, then Sequence 2: the rows on top add them at the end.
    player.app.turn_select(-50);
    player.app.push_select();
    player.app.turn_select(1);
    player.app.push_select();
    player.app.press(Key::Play);
    let playing = |player: &mut Player| {
        let Body::List { rows, .. } = player.app.page().body else {
            panic!("SONG is a list");
        };
        rows.iter()
            .find(|(_, note)| note.ends_with("playing"))
            .map(|(name, _)| name.clone())
    };
    player.run(0.2);
    assert_eq!(playing(&mut player).as_deref(), Some("Part 1: Sequence 1"));
    // A bar at 120 BPM is 2 s; then the second part plays.
    player.until(|player| {
        player.run(0.05);
        playing(player).as_deref() == Some("Part 2: Sequence 2")
    });
    player.app.press(Key::Stop);
    assert_eq!(playing(&mut player), None);
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// SOUNDS lists the newest first, but sounds that came together keep their order: the starter
/// kit reads from A01, a dropped folder from its kick. Each row says the pads it is on, and
/// the touch screen agrees.
#[test]
fn sounds_lists_a_kit_in_pad_order_and_says_where_each_sound_is() {
    let mut player = Player::new("sounds-order");
    let rows = |player: &mut Player| {
        let page = player.app.page();
        let Body::List { rows, .. } = page.body else {
            panic!("SOUNDS lists the sounds, not {}: {}", page.title, page.hint);
        };
        rows
    };
    player.app.press(Key::Open(Screen::Sounds));
    let kick = player.app.os_view().pads[0].name.clone();
    let listed = rows(&mut player);
    assert_eq!(listed[1], (kick.clone(), "A01".to_owned()), "{listed:?}");
    assert_eq!(listed[2].1, "A02");
    // A sound on two pads says both.
    player.app.press(Key::Back);
    player.app.select(0);
    player.app.press(Key::Copy);
    player.app.press_pad(2, 100);
    player.app.press(Key::Copy);
    player.app.press(Key::Open(Screen::Sounds));
    assert_eq!(rows(&mut player)[1].1, "A01 A03");
    // A dropped folder comes first, in drum order from its kick, then the kit as it was.
    let drums = player.home.join("Drops");
    std::fs::create_dir_all(&drums).unwrap();
    for name in ["Snare", "Hat", "Kick"] {
        tone_file(&drums.join(format!("{name}.wav")));
    }
    drop_and_wait(&mut player, vec![drums], "Drops");
    if player.app.screen != Screen::Sounds {
        player.app.press(Key::Open(Screen::Sounds));
    }
    let listed = rows(&mut player);
    let names: Vec<&str> = listed[1..5].iter().map(|row| row.0.as_str()).collect();
    assert_eq!(names[..3], ["Kick", "Snare", "Hat"], "{listed:?}");
    assert_eq!(names[3], kick);
    assert!(listed[1].1.starts_with('B'), "{listed:?}");
    // The touch screen's Sounds tab lists them the same way.
    player.app.os = Some(samplermpc::screen::os::Tab::Sounds);
    let browser = player.app.os_view().browser.rows;
    player.app.os = None;
    let touch: Vec<&str> = browser.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(touch[..4], names[..]);
    assert_eq!(browser[3].pad.as_deref(), Some("A01 A03"));
    // Turning SELECT goes down the list as shown: the first row is the drop's kick.
    player.app.turn_select(1);
    assert!(player.app.page().subject.starts_with("On B"));
    std::fs::remove_dir_all(&player.home).unwrap();
}

/// SHIFT + push on SOUNDS adds the sound as a layer and is done: the next pad press plays the
/// pad with both layers, said to play together; nothing waits to replace it.
#[test]
fn a_sound_layered_from_sounds_leaves_the_pads_to_play() {
    let mut player = Player::new("layer-then-play");
    player.app.select(2);
    let snare = pad_of(&player, 2).layers[0].sound;
    player.app.press(Key::Open(Screen::Sounds));
    player.app.turn_select(1);
    let kick = pad_of(&player, 0).layers[0].sound;
    player.app.set_shift(true);
    player.app.push_select();
    player.app.set_shift(false);
    let said = player.app.page().hint;
    assert!(
        said.starts_with("Layer 2 of pad A03. Both play together"),
        "{said}"
    );
    assert!(
        player.app.page().banner.is_none(),
        "nothing waits for a pad"
    );
    assert!(samplermpc::screen::fits_said(&said), "{said}");
    let hint = player.app.page().hint;
    assert!(!hint.contains("it goes there"), "{hint}");
    let after = "Press A03 to hear its layers. Turn SELECT for more";
    assert!(samplermpc::screen::fits_hint(after), "{after}");
    // Pressed, A03 plays both and keeps both.
    player.app.press_pad(2, 100);
    player.app.release_pad(2);
    let layers: Vec<_> = pad_of(&player, 2)
        .layers
        .iter()
        .map(|one| one.sound)
        .collect();
    assert_eq!(layers, [snare, kick]);
    // The pad's Pick says it: together, every hit.
    player.app.press(Key::Open(Screen::Pad));
    player.app.turn_select(5);
    assert_eq!(player.app.page().dials[2].value, "Together");
    // Turned to again, a pad press puts the sound there once more.
    player.app.press(Key::Open(Screen::Sounds));
    player.app.turn_select(1);
    let hint = player.app.page().hint;
    assert!(hint.contains("it goes there"), "{hint}");
    // A pad that took turns with one layer plays a fresh second one with it.
    player.app.select(3);
    player
        .app
        .project
        .programs
        .values_mut()
        .for_each(|program| program.pads[3].pick = samplermpc::project::model::LayerPick::Cycle);
    player.app.set_shift(true);
    player.app.push_select();
    player.app.set_shift(false);
    assert_eq!(
        pad_of(&player, 3).pick,
        samplermpc::project::model::LayerPick::Velocity
    );
    std::fs::remove_dir_all(&player.home).unwrap();
}
