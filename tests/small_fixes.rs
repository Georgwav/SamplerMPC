//! Small things the device screen must get right: what the title bar names while a song plays,
//! and a hint that does not outlive the pad it was about.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use samplermpc::app::{App, Key, Screen};
use samplermpc::audio::engine::{Engine, engine};

const RATE: u32 = 48_000;

struct Player {
    app: App,
    engine: Engine,
    home: PathBuf,
}

impl Player {
    fn new(name: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("samplermpc-small-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (remote, engine) = engine(RATE);
        samplermpc::app::test_kit::seed(&home);
        let app = App::new(&home, Some(remote), RATE, &(Arc::new(|| {}) as Arc<_>));
        let mut player = Self { app, engine, home };
        // The test kit loads in the background: wait until a pad sounds.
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
}

#[test]
fn the_title_bar_names_the_sequence_the_song_is_playing() {
    let mut player = Player::new("song-header");
    // A second sequence, then both in the song: Sequence 1, Sequence 2.
    player.app.press(Key::Shift);
    player.app.press(Key::Seq);
    player.app.press(Key::Open(Screen::Song));
    player.app.turn_select(-50);
    player.app.push_select();
    player.app.turn_select(1);
    player.app.push_select();
    let selected = player.app.page().note;
    assert!(selected.starts_with("SEQ "), "two sequences: {selected}");
    player.app.press(Key::Play);
    // Whichever is selected, the title bar follows the song: part 1, then part 2 (a bar at
    // 120 BPM is 2 s), then round to part 1 again.
    for playing in ["SEQ 1 ", "SEQ 2 ", "SEQ 1 "] {
        player.until(|player| {
            player.run(0.05);
            player.app.page().note.starts_with(playing)
        });
    }
    assert_eq!(player.app.page().subject, "plays 1 2");
    player.app.press(Key::Stop);
    player.run(0.1);
    let note = player.app.page().note;
    assert_eq!(note, selected, "stopped: the selected sequence again");
    std::fs::remove_dir_all(&player.home).unwrap();
}
