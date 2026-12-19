//! The export sheet: what to write and how, then how far it has got and where it went.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::app::worker::{Export, Job};
use crate::audio::engine::Pattern;
use crate::media::files::Depth;
use crate::project::pattern;
use crate::screen::os::{ExportSpot, ExportView};

/// What the export sheet is set to. It keeps its choices from one export to the next.
#[derive(Debug)]
pub struct ExportChoice {
    pub open: bool,
    /// This sequence, even when there is a song.
    pub sequence_only: bool,
    /// A file for each pad played, beside the mix.
    pub pads: bool,
    pub depth: Depth,
    /// How many times the sequence plays; a song plays once.
    pub loops: u32,
    /// Someone chose how many times; until then the device picks a useful length itself.
    pub loops_picked: bool,
    running: Option<Arc<AtomicU32>>,
    /// The mix written last, and how many files with it.
    done: Option<(PathBuf, usize)>,
    /// How long the file written last plays, in seconds.
    seconds: f64,
}

impl Default for ExportChoice {
    fn default() -> Self {
        Self {
            open: false,
            sequence_only: false,
            pads: false,
            depth: Depth::default(),
            loops: 1,
            loops_picked: false,
            running: None,
            done: None,
            seconds: 0.0,
        }
    }
}

impl App {
    /// Shows the export sheet on the full-window screen.
    pub fn open_export(&mut self) {
        self.open_os();
        self.export_choice.open = true;
        self.export_choice.done = None;
        self.changed = true;
    }

    /// The song if there is one and it is chosen, or this sequence as many times as chosen.
    fn export_pattern(&self) -> Pattern {
        let song = (!self.export_choice.sequence_only)
            .then(|| pattern::song(&self.project, self.rate))
            .flatten();
        song.unwrap_or_else(|| {
            let once = pattern::sequence(&self.project, self.sequence(), self.rate, false, &[]);
            let loops = u64::from(self.export_choice.loops.max(1));
            let hits = (0..loops).flat_map(|round| {
                once.hits.iter().map(move |hit| crate::audio::engine::Hit {
                    frame: hit.frame + round * once.length,
                    ..*hit
                })
            });
            Pattern {
                hits: hits.collect(),
                length: once.length * loops,
                beat: once.beat,
            }
        })
    }

    /// Writes the mix, and each pad if chosen, as the sheet is set.
    pub fn export(&mut self) {
        if self.export_choice.running.is_some() {
            return;
        }
        let pattern = self.export_pattern();
        if pattern.hits.is_empty() {
            return self.say("Record something first, then export it");
        }
        // "A01 Kick": the pad first, so the files sort as the pads do.
        let names = self.pads().iter().enumerate().map(|(index, pad)| {
            let sound = pad
                .layers
                .first()
                .and_then(|layer| self.project.sounds.get(&layer.sound));
            let label = format!(
                "{}{:02}",
                char::from(b'A' + (index / PADS_PER_BANK) as u8),
                index % PADS_PER_BANK + 1
            );
            sound.map_or(label.clone(), |sound| format!("{label} {}", sound.name))
        });
        let progress = Arc::new(AtomicU32::new(0));
        let seconds = pattern.length as f64 / f64::from(self.rate);
        let export = Export {
            names: names.collect(),
            kit: Arc::clone(&self.kit),
            pattern,
            rate: self.rate,
            folder: self.folder.join("exports"),
            name: self.project.name.clone(),
            master: self.master,
            echo: self.echo_time(),
            pads: self.export_choice.pads,
            depth: self.export_choice.depth,
            progress: Arc::clone(&progress),
        };
        self.export_choice.running = Some(progress);
        self.export_choice.done = None;
        self.export_choice.seconds = seconds;
        self.worker.send(Job::Export(export));
        self.say("Exporting");
    }

    pub(in crate::app) fn exported(&mut self, result: Result<(PathBuf, usize), String>) {
        self.export_choice.running = None;
        match result {
            Ok((path, files)) => {
                let file = file_name(&path);
                let words = match files {
                    1 => format!("Exported {file}"),
                    _ => format!("Exported {file} and {} pad files", files - 1),
                };
                self.say(words);
                // Without the sheet open, the Finder shows it, as the menu always did.
                // From the device's own page, the screen says where it went instead.
                if self.reveal && !self.export_choice.open && self.screen != Screen::Export {
                    reveal(&path);
                }
                self.export_choice.done = Some((path, files));
            }
            Err(message) => self.say(message),
        }
    }

    pub(in crate::app) fn exporting(&self) -> bool {
        self.export_choice.running.is_some()
    }

    /// How far the export has got, while it runs.
    pub(in crate::app) fn export_share(&self) -> Option<f32> {
        let running = self.export_choice.running.as_ref()?;
        Some(running.load(Ordering::Relaxed) as f32 / 1000.0)
    }

    /// The file written last, how long it plays, and the folder it is in as people read it:
    /// ("Beat.wav", 16.0, "Music > SamplerMPC > Beat > exports").
    pub(in crate::app) fn export_done(&self) -> Option<(String, f64, String)> {
        let (path, _) = self.export_choice.done.as_ref()?;
        let place = place_words(path.parent()?);
        Some((file_name(path), self.export_choice.seconds, place))
    }

    /// How many times a loop is written when nobody chose: enough to fill 8 bars, the usual
    /// phrase. One bar alone is a two-second file; eight are long enough to hear and share.
    fn useful_loops(&self) -> u32 {
        const BARS: u32 = 8;
        const SECONDS: f64 = 16.0;
        let loops = match self.sequence().length {
            crate::project::model::Length::Bars(bars) => BARS.div_ceil(bars.max(1)),
            crate::project::model::Length::Free(seconds) => {
                (SECONDS / seconds.max(1.0)).ceil() as u32
            }
        };
        // The knob and the touch screen offer 1, 2, 4 and 8.
        loops.clamp(1, BARS).next_power_of_two()
    }

    /// A push on BEAT's Export row: the file is written right away, the song if there is one,
    /// or this sequence often enough to be worth hearing. EXPORT shows it and where it went.
    pub(in crate::app) fn export_from_device(&mut self) {
        self.open_device_export();
        if !self.export_choice.loops_picked {
            self.export_choice.loops = self.useful_loops();
        }
        // With nothing to write, the page says why in its own words. With a muted pad it
        // waits too: the page says the pad won't be in the file before the file is written.
        let muted = (self.pads().iter()).any(|pad| pad.mute && !pad.layers.is_empty());
        if !self.export_about().2 && !muted {
            self.export();
        }
    }

    /// A push on EXPORT: shows the file just written, or writes what the knobs now say.
    pub(in crate::app) fn push_export(&mut self) {
        if self.exporting() {
            return;
        }
        let Some((path, _)) = self.export_choice.done.clone() else {
            return self.export();
        };
        if self.reveal {
            reveal(&path);
        }
        let place = path.parent().map(place_words).unwrap_or_default();
        self.say(format!("{} is in {place}", file_name(&path)));
    }

    /// A knob on EXPORT was turned: what was written no longer matches, so a push writes again.
    pub(in crate::app) fn export_changed(&mut self) {
        self.export_choice.done = None;
        self.changed = true;
    }

    /// Whether there is a song to export, and how long what would be written lasts.
    pub(in crate::app) fn export_about(&self) -> (bool, f64, bool) {
        let has_song = pattern::song(&self.project, self.rate).is_some();
        let pattern = self.export_pattern();
        let seconds = pattern.length as f64 / f64::from(self.rate);
        (has_song, seconds, pattern.hits.is_empty())
    }

    /// Opens the device's own export page, with nothing written yet.
    pub(in crate::app) fn open_device_export(&mut self) {
        self.screen = Screen::Export;
        self.export_choice.done = None;
        // The page's own hint says what a push does; an older message would hide it.
        self.message = None;
        self.changed = true;
    }

    pub(super) fn os_export(&self) -> Option<ExportView> {
        let choice = &self.export_choice;
        if !choice.open {
            return None;
        }
        let has_song = pattern::song(&self.project, self.rate).is_some();
        let song = has_song && !choice.sequence_only;
        let pattern = self.export_pattern();
        let seconds = pattern.length as f64 / f64::from(self.rate);
        let length = format!("{}:{:02}", (seconds / 60.0) as u32, seconds as u32 % 60);
        let what = if song {
            "The song".to_owned()
        } else {
            self.sequence().name.clone()
        };
        let pads = if choice.pads {
            let played: std::collections::HashSet<u8> =
                pattern.hits.iter().map(|hit| hit.pad).collect();
            format!(" + {} pad files", played.len())
        } else {
            String::new()
        };
        let about = format!(
            "{what}  ·  {length}  ·  {} kHz{pads}",
            f64::from(self.rate) / 1000.0
        );
        Some(ExportView {
            song: has_song.then_some(song),
            pads: choice.pads,
            depth: Depth::ALL
                .iter()
                .position(|one| *one == choice.depth)
                .unwrap_or(1),
            loops: (!song).then_some(choice.loops),
            about,
            empty: pattern.hits.is_empty(),
            running: choice
                .running
                .as_ref()
                .map(|share| share.load(Ordering::Relaxed) as f32 / 1000.0),
            done: choice.done.as_ref().map(|(path, files)| {
                // "exports", or "exports/Beat" when the pads have files beside the mix.
                let folder = path.parent().map_or_else(String::new, |folder| {
                    let inside = folder.strip_prefix(&self.folder).unwrap_or(folder);
                    inside.to_string_lossy().replace('\\', "/")
                });
                let more = match files {
                    1 => String::new(),
                    _ => format!(" and {} pad files", files - 1),
                };
                format!("{}{more}, in {folder}", file_name(path))
            }),
        })
    }

    /// A press while the export sheet is open: it takes every press, so nothing behind it moves.
    pub(super) fn export_press(&mut self, hit: Hit) -> bool {
        if !self.export_choice.open {
            return false;
        }
        let Spot::Export(spot) = hit.spot else {
            return true;
        };
        let busy = self.export_choice.running.is_some();
        let choice = &mut self.export_choice;
        match spot {
            ExportSpot::Close if !busy => choice.open = false,
            ExportSpot::Song(song) if !busy => choice.sequence_only = !song,
            ExportSpot::Pads(pads) if !busy => choice.pads = pads,
            ExportSpot::Depth(depth) if !busy => {
                choice.depth = Depth::ALL.get(depth).copied().unwrap_or_default();
            }
            ExportSpot::Loops(loops) if !busy => {
                choice.loops = loops;
                choice.loops_picked = true;
            }
            ExportSpot::Go if !busy => {
                // Another export: the last one's result makes room.
                self.export();
            }
            ExportSpot::Reveal => {
                if let Some((path, _)) = &choice.done {
                    reveal(path);
                }
            }
            _ => {}
        }
        self.changed = true;
        true
    }
}

/// Shows a file in the Finder.
fn reveal(path: &std::path::Path) {
    crate::platform::reveal(path);
}

/// "Beat.wav": the name a person looks for.
fn file_name(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// A folder as a person walks to it: "Music > SamplerMPC > Beat > exports".
fn place_words(folder: &std::path::Path) -> String {
    let short = crate::platform::short(folder).replace('\\', "/");
    let steps = short.split('/').filter(|step| !matches!(*step, "" | "~"));
    steps.collect::<Vec<_>>().join(" > ")
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    #[test]
    fn the_sheet_takes_every_press_and_keeps_its_choices() {
        let mut app = app();
        app.open_export();
        assert!(app.os_export().is_some());
        let press = |app: &mut App, spot| {
            let hit = Hit {
                rect: [0.0; 4],
                spot,
            };
            app.export_press(hit)
        };
        assert!(press(&mut app, Spot::Export(ExportSpot::Pads(true))));
        assert!(press(&mut app, Spot::Export(ExportSpot::Depth(0))));
        assert!(press(&mut app, Spot::Export(ExportSpot::Loops(4))));
        // Something behind the sheet is not pressed.
        assert!(press(&mut app, Spot::Play));
        assert!(!app.playing());
        let view = app.os_export().unwrap();
        assert!(view.pads && view.depth == 0);
        assert!(press(&mut app, Spot::Export(ExportSpot::Close)));
        assert!(app.os_export().is_none());
        app.open_export();
        assert_eq!(app.export_choice.depth, Depth::Bits16);
        assert_eq!(app.export_choice.loops, 4);
    }

    /// Runs the app until the export is written.
    fn written(app: &mut App) {
        for _ in 0..1000 {
            app.tick();
            if !app.exporting() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the export did not finish");
    }

    /// One hit on the first step, then SHIFT + SONG and SELECT turned to Export.
    fn on_the_export_row(app: &mut App) {
        app.press(Key::Open(Screen::Steps));
        app.push_select();
        app.press(Key::Shift);
        app.press(Key::Open(Screen::Song));
        app.turn_select(2);
        let crate::screen::Body::List { rows, at } = app.page().body else {
            panic!("BEAT is a list");
        };
        assert_eq!(rows[at].0, "Export a sound file");
    }

    fn words(app: &mut App) -> (String, String) {
        match app.page().body {
            crate::screen::Body::Words { big, small } => (big, small),
            _ => panic!("EXPORT speaks in words"),
        }
    }

    #[test]
    fn one_push_on_beat_writes_a_file_named_after_the_beat() {
        let mut app = app();
        on_the_export_row(&mut app);
        let name = app.project.name.clone();
        assert!(app.page().hint.contains(&format!("{name}.wav")));
        // One push: it is on EXPORT and already writing, eight times round the one bar.
        app.push_select();
        assert_eq!(app.screen, Screen::Export);
        assert!(app.exporting());
        assert_eq!(app.export_choice.loops, 8);
        written(&mut app);
        let (file, seconds, place) = app.export_done().expect("it says what it wrote");
        assert_eq!(file, format!("{name}.wav"));
        assert!(app.folder.join("exports").join(&file).is_file());
        // A bar at 120 is two seconds: eight of them are sixteen.
        assert!((seconds - 16.0).abs() < 0.01, "{seconds}");
        assert!(
            place.ends_with("> exports") && !place.contains('/'),
            "{place}"
        );
        let (big, small) = words(&mut app);
        assert_eq!(big, format!("{name}.wav · 0:16"));
        assert_eq!(small, format!("It is in {place}"));
        assert!(app.page().hint.starts_with("Exported") || app.page().hint.starts_with("Push"));
        // BACK returns to BEAT, not all the way home.
        app.press(Key::Back);
        assert_eq!(app.screen, Screen::Beats);
    }

    #[test]
    fn a_push_shows_the_file_and_a_knob_makes_the_push_write_again() {
        let mut app = app();
        on_the_export_row(&mut app);
        app.push_select();
        written(&mut app);
        let names: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
        assert_eq!(names, ["Write", "Pad files", "Length"]);
        assert_eq!(app.dials()[2].value, "0:16");
        // Written: a push says where the file is and writes nothing more.
        app.push_select();
        assert!(!app.exporting());
        assert!(app.page().hint.contains("is in"), "{}", app.page().hint);
        // The third knob is the length, in minutes and seconds as it turns.
        app.set_dial(2, 0.0);
        assert_eq!(app.export_choice.loops, 1);
        assert_eq!(app.dials()[2].value, "0:02");
        assert!(app.export_done().is_none());
        assert!(words(&mut app).0.ends_with("0:02"));
        app.message = None;
        assert!(app.page().hint.starts_with("Push SELECT: write it"));
        app.push_select();
        assert!(app.exporting());
        written(&mut app);
        // The second file stands beside the first, and the chosen length is kept next time.
        let (file, seconds, _) = app.export_done().unwrap();
        assert_eq!(file, format!("{} 2.wav", app.project.name));
        assert!((seconds - 2.0).abs() < 0.01);
        app.press(Key::Back);
        app.push_select();
        assert_eq!(
            app.export_choice.loops, 1,
            "a chosen length is not picked again"
        );
        written(&mut app);
    }

    #[test]
    fn a_loop_is_written_until_it_fills_eight_bars() {
        let mut app = app();
        let loops = |app: &mut App, bars| {
            app.set_bars(bars);
            app.useful_loops()
        };
        assert_eq!(loops(&mut app, 1), 8);
        assert_eq!(loops(&mut app, 2), 4);
        assert_eq!(loops(&mut app, 4), 2);
        assert_eq!(loops(&mut app, 8), 1);
        assert_eq!(loops(&mut app, 16), 1);
    }

    #[test]
    fn export_with_nothing_to_write_says_why_and_writes_nothing() {
        let mut app = app();
        app.press(Key::Shift);
        app.press(Key::Open(Screen::Song));
        app.turn_select(2);
        app.push_select();
        assert_eq!(app.screen, Screen::Export);
        assert!(!app.exporting());
        let (big, small) = words(&mut app);
        assert_eq!(big, "Nothing to export");
        assert!(small.starts_with("No hits yet"), "{small}");
        assert!(!app.folder.join("exports").exists());
    }

    #[test]
    fn a_folder_is_said_as_the_steps_to_walk_there() {
        let folder = crate::platform::home().join("Music/SamplerMPC/Beat/exports");
        assert_eq!(place_words(&folder), "Music > SamplerMPC > Beat > exports");
    }
}
