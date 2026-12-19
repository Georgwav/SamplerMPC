//! The Library folder of the Sounds tab: sounds from your other projects and your own samples
//! folder, heard where they are and brought into this project when used.

use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::app::worker::{Goes, Job};
use crate::media::files::{self, Audio};
use crate::project::model::Origin;
use crate::project::store;
use crate::screen::os::{Browser, SoundRow};

/// The Library's place among the folders.
pub(super) const LIBRARY: usize = 6;

/// A sound kept outside this project.
#[derive(Clone, Debug)]
pub(in crate::app) struct Shelved {
    pub name: String,
    pub path: PathBuf,
    /// The project it is in, or None for the samples folder.
    pub from: Option<String>,
    pub seconds: f64,
}

/// What the Library holds, as last looked.
#[derive(Default)]
pub(in crate::app) struct Shelf {
    pub sounds: Vec<Shelved>,
    pub chosen: usize,
    pub from: usize,
    /// The sound read to be heard, and which it is.
    pub heard: Option<(PathBuf, Arc<Audio>)>,
}

impl App {
    /// Looks through the other projects and the samples folder again.
    pub(in crate::app) fn fill_shelf(&mut self) {
        let mut found: Vec<Shelved> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for folder in store::all(&self.home) {
            if folder == self.folder {
                continue;
            }
            let Ok(project) = store::load(&folder) else {
                continue;
            };
            for sound in project.sounds.values() {
                // The kit older beats were given is not something you brought.
                if sound.origin == Origin::Kit || !seen.insert((sound.name.clone(), sound.frames)) {
                    continue;
                }
                let path = folder.join(&sound.file);
                if path.is_file() {
                    found.push(Shelved {
                        name: sound.name.clone(),
                        path,
                        from: Some(project.name.clone()),
                        seconds: sound.seconds(),
                    });
                }
            }
        }
        if let Some(samples) = &self.samples {
            for path in files::gather(std::slice::from_ref(samples)) {
                let name = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                found.push(Shelved {
                    name,
                    path,
                    from: None,
                    seconds: 0.0,
                });
            }
        }
        self.shelf.sounds = found;
        self.shelf.from = 0;
        self.shelf.chosen = 0;
    }

    /// The Library's sounds that fit the search.
    fn shelf_found(&self) -> Vec<usize> {
        let search = self.search.to_lowercase();
        let sounds = self.shelf.sounds.iter().enumerate();
        sounds
            .filter(|(_, one)| one.name.to_lowercase().contains(&search))
            .map(|(index, _)| index)
            .collect()
    }

    fn shelf_chosen(&self) -> Option<&Shelved> {
        let found = self.shelf_found();
        // The same row the list highlights: the last one when fewer are left.
        let at = found.get(self.shelf.chosen.min(found.len().checked_sub(1)?))?;
        self.shelf.sounds.get(*at)
    }

    pub(super) fn shelf_browser(&self, mut browser: Browser) -> Browser {
        let found = self.shelf_found();
        browser.library = true;
        browser.samples = self.samples.as_ref().map(|folder| short(folder));
        browser.rows = found
            .iter()
            .map(|at| {
                let one = &self.shelf.sounds[*at];
                SoundRow {
                    name: one.name.clone(),
                    kind: "File",
                    seconds: one.seconds,
                    from: Some(one.from.clone().unwrap_or_else(|| "Samples".to_owned())),
                    ..SoundRow::default()
                }
            })
            .collect();
        browser.from = self.shelf.from.min(found.len().saturating_sub(1));
        let Some(chosen) = self.shelf_chosen() else {
            return browser;
        };
        browser.chosen = Some(self.shelf.chosen.min(found.len() - 1));
        let from = match &chosen.from {
            Some(project) => format!("In {project}"),
            None => "In your samples folder".to_owned(),
        };
        browser.about = from;
        if let Some((path, audio)) = &self.shelf.heard
            && *path == chosen.path
        {
            let mono = audio.mono();
            let bars = 200;
            let size = mono.len().div_ceil(bars).max(1);
            let peaks = mono
                .chunks(size)
                .map(|bar| bar.iter().fold(0.0f32, |peak, x| peak.max(x.abs())))
                .collect();
            browser.peaks = Some(Arc::new(peaks));
        }
        browser.place = self.place_pad_empty().map(super::sounds::pad_label);
        browser
    }

    /// The next empty pad, from the bank shown.
    fn place_pad_empty(&self) -> Option<usize> {
        let pads = self.pads();
        // As placing does: the selected pad first, when it is empty.
        if pads
            .get(self.selection.pad)
            .is_some_and(|pad| pad.layers.is_empty())
        {
            return Some(self.selection.pad);
        }
        let from = self.bank * PADS_PER_BANK;
        (0..crate::project::model::PADS)
            .map(|step| (from + step) % crate::project::model::PADS)
            .find(|&pad| pads[pad].layers.is_empty())
    }

    /// A sound from the Library has been read: hear it.
    pub(in crate::app) fn shelf_heard(&mut self, path: PathBuf, audio: Arc<Audio>) {
        self.audition(&audio);
        self.shelf.heard = Some((path, audio));
        self.changed = true;
    }

    /// A press on the Sounds tab while the Library is open. True if it was one of its own.
    pub(super) fn shelf_press(&mut self, hit: Hit) -> Option<Ask> {
        if self.browse_folder() != LIBRARY {
            return None;
        }
        match hit.spot {
            Spot::Sound(place) => {
                self.shelf.chosen = place;
                self.hear_shelved();
            }
            Spot::Hear => self.hear_shelved(),
            Spot::List(by) => {
                let last = self.shelf_found().len().saturating_sub(1) as i32;
                self.shelf.from = (self.shelf.from as i32 + by).clamp(0, last.max(0)) as usize;
            }
            Spot::Place => {
                // The key names the pad it goes on: that one, nothing else.
                if let Some(one) = self.shelf_chosen() {
                    let path = one.path.clone();
                    self.say(format!("Bringing in {}", one.name));
                    let to = self.place_pad_empty().map_or(Goes::Pad, Goes::At);
                    self.worker.send(Job::Add {
                        path,
                        folder: self.folder.clone(),
                        to,
                    });
                }
            }
            Spot::SamplesFolder => return Some(Ask::ChooseFolder),
            _ => return None,
        }
        self.changed = true;
        Some(Ask::Nothing)
    }

    fn hear_shelved(&mut self) {
        let Some(one) = self.shelf_chosen() else {
            return;
        };
        let path = one.path.clone();
        match &self.shelf.heard {
            Some((heard, audio)) if *heard == path => {
                let audio = Arc::clone(audio);
                self.audition(&audio);
            }
            _ => self.worker.send(Job::Hear { path }),
        }
    }

    /// The Library's sounds as the device's Sounds page lists them, after the project's own:
    /// a name and where it is kept.
    pub(in crate::app) fn shelf_rows(&self) -> Vec<(String, String)> {
        let rows = self.shelf.sounds.iter().map(|one| {
            let from = one.from.as_deref().unwrap_or("Samples folder");
            (one.name.clone(), format!("In {from}"))
        });
        rows.collect()
    }

    /// Hears a Library sound by its place in the whole Library, from the device.
    pub(in crate::app) fn hear_shelf_at(&mut self, at: usize) {
        let Some(one) = self.shelf.sounds.get(at) else {
            return;
        };
        let path = one.path.clone();
        match &self.shelf.heard {
            Some((heard, audio)) if *heard == path => {
                let audio = Arc::clone(audio);
                self.audition(&audio);
            }
            _ => self.worker.send(Job::Hear { path }),
        }
    }

    /// Brings a Library sound into this project, from the device: a push brings it in and then
    /// waits for the pad pressed.
    pub(in crate::app) fn bring_in_at(&mut self, at: usize) {
        self.bring_in(at, Goes::Pad);
    }

    /// Brings a Library sound into this project and onto the pad pressed.
    pub(in crate::app) fn bring_in_to(&mut self, at: usize, pad: usize) {
        self.bring_in(at, Goes::At(pad));
    }

    fn bring_in(&mut self, at: usize, to: Goes) {
        let Some(one) = self.shelf.sounds.get(at).cloned() else {
            return;
        };
        self.say(format!("Bringing in {}", one.name));
        self.worker.send(Job::Add {
            path: one.path,
            folder: self.folder.clone(),
            to,
        });
    }

    /// On SOUNDS, the Library sound SELECT is turned to: pressing a pad brings it in onto
    /// that pad, as a sound of this beat does.
    pub(in crate::app) fn shelf_turned_to(&self) -> Option<usize> {
        let count = self.project.sounds.len();
        if self.screen != crate::app::Screen::Sounds || self.erase || self.row <= count {
            return None;
        }
        let at = self.row - count - 1;
        (at < self.shelf.sounds.len()).then_some(at)
    }

    /// Sets the folder of your own samples, shown in the Library.
    pub fn set_samples(&mut self, folder: Option<PathBuf>) {
        self.samples = folder;
        // The Library looks again when it is opened; if it is open, it looks now.
        if self.browse_folder() == LIBRARY {
            self.fill_shelf();
        }
        self.changed = true;
    }

    pub fn samples(&self) -> Option<&PathBuf> {
        self.samples.as_ref()
    }
}

/// A folder as people read it: from the home folder on.
fn short(folder: &std::path::Path) -> String {
    crate::platform::short(folder)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, find_on, middle};
    use super::*;
    use crate::project::model::{Project, Sound};

    #[test]
    fn the_library_shows_other_projects_and_brings_a_sound_in() {
        let mut app = app();
        // Another project beside this one, with a sound of its own.
        let other = app.home.join("Other beat");
        let _ = std::fs::remove_dir_all(&other);
        let mut project = Project::new("Other beat");
        let tone: Vec<_> = (0..4800)
            .map(|i| [(i as f32 * 0.05).sin() * 0.5; 2])
            .collect();
        std::fs::create_dir_all(other.join("audio")).unwrap();
        files::write(&other.join("audio/Bell.wav"), &tone, 48_000).unwrap();
        project.add_sound(Sound {
            name: "Bell".into(),
            file: "audio/Bell.wav".into(),
            frames: 4800,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: Origin::File,
        });
        store::save(&other, &project).unwrap();
        let library = find_on(&mut app, Tab::Sounds, |spot| *spot == Spot::Folder(LIBRARY));
        app.os_press(library, middle(library));
        let browser = app.os_browser();
        assert!(browser.library);
        let row = browser
            .rows
            .iter()
            .position(|row| row.name == "Bell")
            .unwrap();
        assert_eq!(browser.rows[row].from.as_deref(), Some("Other beat"));
        app.shelf.chosen = row;
        let sounds = app.project.sounds.len();
        let bring = find_on(&mut app, Tab::Sounds, |spot| *spot == Spot::Place);
        app.os_press(bring, middle(bring));
        for _ in 0..400 {
            app.tick();
            if app.project.sounds.len() > sounds {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (_, bell) = app.project.sounds.iter().next_back().unwrap();
        assert_eq!(bell.name, "Bell");
        // A copy, inside this project's own folder.
        assert!(app.folder.join(&bell.file).is_file());
        std::fs::remove_dir_all(&other).unwrap();
    }

    #[test]
    fn the_device_hears_a_sound_before_it_goes_on_a_pad() {
        let mut app = app();
        app.press(Key::Open(crate::app::Screen::Sounds));
        assert_eq!(app.page().title, "SOUNDS");
        app.turn_select(1);
        // A kit sound is on a pad already: the page says which, before any push.
        assert!(
            app.page().subject.starts_with("On A"),
            "{}",
            app.page().subject
        );
        let pads = app.pads().to_vec();
        app.push_select();
        assert_eq!(
            app.pads(),
            &pads[..],
            "pushing a sound that is on a pad changes no pad"
        );
        let crate::screen::Body::List { rows, .. } = app.page().body else {
            panic!("Sounds is a list");
        };
        assert_eq!(
            rows.len(),
            app.project.sounds.len() + 1 + app.shelf.sounds.len()
        );
    }
}
