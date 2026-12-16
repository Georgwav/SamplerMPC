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
    running: Option<Arc<AtomicU32>>,
    /// The mix written last, and how many files with it.
    done: Option<(PathBuf, usize)>,
}

impl Default for ExportChoice {
    fn default() -> Self {
        Self {
            open: false,
            sequence_only: false,
            pads: false,
            depth: Depth::default(),
            loops: 1,
            running: None,
            done: None,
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
        self.worker.send(Job::Export(export));
        self.say("Exporting");
    }

    pub(in crate::app) fn exported(&mut self, result: Result<(PathBuf, usize), String>) {
        self.export_choice.running = None;
        match result {
            Ok((path, files)) => {
                let words = match files {
                    1 => "Exported the mix".to_owned(),
                    _ => format!("Exported the mix and {} pads", files - 1),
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

    /// Where the last export went, in words: "exports/<folder>".
    pub(in crate::app) fn export_done(&self) -> Option<String> {
        let (path, _) = self.export_choice.done.as_ref()?;
        let folder = path.parent()?.file_name()?.to_string_lossy();
        Some(format!("exports/{folder}"))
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
                let folder = path
                    .parent()
                    .and_then(|folder| folder.file_name())
                    .unwrap_or_default()
                    .to_string_lossy();
                let more = match files {
                    1 => String::new(),
                    _ => format!(" and {} pad files", files - 1),
                };
                format!("Mix.wav{more}, in exports/{folder}")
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
            ExportSpot::Loops(loops) if !busy => choice.loops = loops,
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
    let _ = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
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

    #[test]
    fn the_device_exports_from_the_last_row_of_song() {
        let mut app = app();
        // One hit on the first step, put in on the device.
        app.press(Key::Open(Screen::Steps));
        app.push_select();
        app.press(Key::Open(Screen::Song));
        app.turn_select(10);
        app.turn_select(-1);
        let crate::screen::Body::List { rows, at } = app.page().body else {
            panic!("Song is a list");
        };
        assert_eq!((rows[at].0.as_str(), at), ("Export", rows.len() - 2));
        app.push_select();
        assert_eq!(app.screen, Screen::Export);
        let names: Vec<_> = app.dials().iter().map(|dial| dial.name).collect();
        assert_eq!(names, ["What", "Files", "Times"]);
        app.set_dial(2, 1.0);
        assert_eq!(app.export_choice.loops, 8);
        app.set_dial(2, 0.0);
        app.push_select();
        assert!(app.exporting());
        for _ in 0..1000 {
            app.tick();
            if !app.exporting() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let done = app.export_done().expect("it says where it went");
        assert!(done.starts_with("exports/"));
        assert_eq!(app.page().title, "EXPORT");
        // BACK returns to the song, not all the way home.
        app.press(Key::Back);
        assert_eq!(app.screen, Screen::Song);
    }
}
