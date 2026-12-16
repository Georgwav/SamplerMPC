//! The Sounds tab: the project's sounds sorted into folders, heard and put on pads.

use std::sync::Arc;

use super::*;
use crate::audio::engine::{Clip, Command, Frame};
use crate::project::model::{MAX_LAYERS, Origin, SoundId};
use crate::screen::os::{Browser, SoundRow};

/// The folders of the Sounds tab, and which sounds each holds.
const FOLDERS: [&str; 6] = ["All", "Kits", "Songs", "Parts", "Takes", "Files"];
/// The longest a sound plays when heard in Sounds.
const HEAR_SECONDS: usize = 20;

fn in_folder(folder: usize, origin: Origin) -> bool {
    match folder {
        1 => origin == Origin::Kit,
        2 => origin == Origin::Song,
        3 => matches!(origin, Origin::Stem { .. }),
        4 => origin == Origin::Take,
        5 => origin == Origin::File,
        _ => true,
    }
}

fn pad_label(pad: usize) -> String {
    format!(
        "{}{:02}",
        char::from(b'A' + (pad / PADS_PER_BANK) as u8),
        pad % PADS_PER_BANK + 1
    )
}

/// What the Sounds tab has open.
#[derive(Debug, Default)]
pub(in crate::app) struct Browse {
    folder: usize,
    from: usize,
    chosen: Option<SoundId>,
    /// Waiting to be read, then heard.
    hear: Option<SoundId>,
}

impl App {
    fn browse_ids(&self) -> Vec<SoundId> {
        self.project
            .sounds
            .iter()
            .rev()
            .filter(|(_, sound)| in_folder(self.browse.folder, sound.origin))
            .map(|(id, _)| *id)
            .collect()
    }

    /// The chosen sound: the one clicked, if it is in the open folder, or else the folder's first.
    pub(super) fn browse_chosen(&self) -> Option<SoundId> {
        let ids = self.browse_ids();
        self.browse
            .chosen
            .filter(|id| ids.contains(id))
            .or_else(|| ids.first().copied())
    }

    fn read_sound(&mut self, id: SoundId) {
        if self.audio.contains_key(&id) || !self.reading.insert(id) {
            return;
        }
        if let Some(sound) = self.project.sounds.get(&id) {
            let path = self.folder.join(&sound.file);
            self.worker
                .send(crate::app::worker::Job::Read { sound: id, path });
        }
    }

    /// Plays a sound as it is, from the start, without putting it on a pad.
    pub(in crate::app) fn hear_sound(&mut self, id: SoundId) {
        let Some(audio) = self.audio.get(&id).cloned() else {
            self.browse.hear = Some(id);
            self.read_sound(id);
            return;
        };
        self.browse.hear = None;
        let frames = &audio.frames[..audio.frames.len().min(audio.rate as usize * HEAR_SECONDS)];
        let Some(&last) = frames.last() else { return };
        let step = f64::from(audio.rate) / f64::from(self.rate);
        let count = (frames.len() as f64 / step) as usize;
        let clip: Vec<Frame> = (0..count)
            .map(|index| {
                let at = index as f64 * step;
                let low = at as usize;
                let (a, b) = (frames[low], frames.get(low + 1).copied().unwrap_or(last));
                let t = (at - low as f64) as f32;
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
            })
            .collect();
        self.send(Command::Preview(Arc::new(Clip(clip))));
    }

    /// A sound has been read: hear it if it was asked for.
    pub(in crate::app) fn sound_read(&mut self, id: SoundId) {
        if self.browse.hear == Some(id) {
            self.hear_sound(id);
        }
        self.changed = true;
    }

    pub(super) fn os_browser(&mut self) -> Browser {
        let ids = self.browse_ids();
        self.browse.from = self.browse.from.min(ids.len().saturating_sub(1));
        let pads = self.pads().to_vec();
        let pad_of = |id: SoundId| {
            pads.iter()
                .position(|pad| pad.layers.iter().any(|layer| layer.sound == id))
                .map(pad_label)
        };
        let rows = ids
            .iter()
            .map(|id| {
                let sound = &self.project.sounds[id];
                SoundRow {
                    name: sound.name.clone(),
                    kind: kind(sound.origin),
                    seconds: sound.seconds(),
                    pad: pad_of(*id),
                    missing: self.missing.contains(id),
                }
            })
            .collect();
        let folders = FOLDERS
            .iter()
            .enumerate()
            .map(|(folder, name)| {
                let count = self
                    .project
                    .sounds
                    .values()
                    .filter(|sound| in_folder(folder, sound.origin))
                    .count();
                (*name, count)
            })
            .collect();
        let chosen = self.browse_chosen();
        let mut browser = Browser {
            folders,
            folder: self.browse.folder,
            rows,
            from: self.browse.from,
            chosen: chosen.and_then(|id| ids.iter().position(|one| *one == id)),
            pad: pad_label(self.selection.pad),
            pad_full: self.pad().is_some_and(|pad| pad.layers.len() >= MAX_LAYERS),
            pad_is_chosen: self
                .pad()
                .is_some_and(|pad| pad.layers.len() == 1 && Some(pad.layers[0].sound) == chosen),
            ..Browser::default()
        };
        let Some(id) = chosen.filter(|id| self.project.sounds.contains_key(id)) else {
            return browser;
        };
        self.read_sound(id);
        browser.peaks = self.outline_of(id, 0, u64::MAX);
        if let Some((pad, on)) = self.place_pad(id) {
            browser.place = Some(pad_label(pad));
            browser.placed = on;
        }
        let sound = &self.project.sounds[&id];
        let seconds = sound.seconds();
        let mut about = vec![
            kind(sound.origin).to_owned(),
            if seconds >= 60.0 {
                format!("{}:{:02}", (seconds / 60.0) as u32, seconds as u32 % 60)
            } else {
                format!("{seconds:.1} s")
            },
        ];
        about.extend(sound.bpm.map(|bpm| format!("{bpm:.0} BPM")));
        about.extend(sound.key.clone());
        browser.about = about.join("  ·  ");
        let split = self
            .splitting
            .as_ref()
            .filter(|one| one.song == id && one.parts.is_none());
        browser.splitting = split.map(|one| (one.share, one.words.clone()));
        let parts_made = self
            .project
            .sounds
            .values()
            .any(|one| matches!(one.origin, Origin::Stem { song, .. } if song == id));
        browser.can_split = sound.origin == Origin::Song && !parts_made && split.is_none();
        browser
    }

    /// A press or drag on the Sounds tab. True if it was one of theirs.
    pub(super) fn sounds_press(&mut self, hit: Hit, _: (f32, f32), first: bool) -> bool {
        match hit.spot {
            Spot::Folder(folder) if first => {
                self.browse.folder = folder;
                self.browse.from = 0;
            }
            Spot::Sound(place) if first => {
                if let Some(id) = self.browse_ids().get(place).copied() {
                    self.browse.chosen = Some(id);
                    self.hear_sound(id);
                }
            }
            Spot::List(by) if first => {
                let last = self.browse_ids().len().saturating_sub(1) as i32;
                self.browse.from = (self.browse.from as i32 + by).clamp(0, last.max(0)) as usize;
            }
            Spot::Hear if first => {
                if let Some(id) = self.browse_chosen() {
                    self.hear_sound(id);
                }
            }
            Spot::Place if first => {
                if let Some(id) = self.browse_chosen()
                    && self.place(id)
                {
                    self.say(format!(
                        "{} is on pad {}",
                        self.name(),
                        pad_label(self.selection.pad)
                    ));
                }
            }
            Spot::Replace if first => {
                if let Some(id) = self.browse_chosen() {
                    self.replace_sound(id);
                }
            }
            Spot::AddLayer if first => {
                if let Some(id) = self.browse_chosen() {
                    self.add_layer(id);
                }
            }
            Spot::Split if first => {
                let Some(id) = self.browse_chosen() else {
                    return true;
                };
                if self.splitting.as_ref().is_some_and(|one| one.song == id) {
                    self.cancel_split();
                } else if self.place(id) && self.can_split() == Some(id) {
                    self.start_split(id);
                }
            }
            Spot::Folder(_)
            | Spot::Sound(_)
            | Spot::List(_)
            | Spot::Hear
            | Spot::Place
            | Spot::AddLayer
            | Spot::Replace
            | Spot::Split => {}
            _ => return false,
        }
        self.changed = true;
        true
    }
}

fn kind(origin: Origin) -> &'static str {
    match origin {
        Origin::Kit => "Kit",
        Origin::Song => "Song",
        Origin::Stem { .. } => "Part",
        Origin::Take => "Take",
        Origin::File => "File",
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, find_on, middle};
    use super::*;

    #[test]
    fn sounds_sorts_into_folders_and_a_click_chooses() {
        let mut app = app();
        let browser = app.os_browser();
        assert_eq!(browser.folders.len(), FOLDERS.len());
        assert_eq!(browser.folders[0].1, app.project.sounds.len());
        if browser.rows.is_empty() {
            return;
        }
        let row = find_on(&mut app, Tab::Sounds, |spot| *spot == Spot::Sound(0));
        app.os_press(row, middle(row));
        assert_eq!(app.os_browser().chosen, Some(0));
    }

    #[test]
    fn replace_puts_the_chosen_sound_on_the_selected_pad_alone() {
        let mut app = app();
        if app.os_browser().rows.len() < 2 {
            return;
        }
        // Choose a sound that is not the selected pad's.
        let row = find_on(&mut app, Tab::Sounds, |spot| *spot == Spot::Sound(0));
        app.os_press(row, middle(row));
        let id = app.browse_chosen().unwrap();
        if app
            .pad()
            .is_some_and(|pad| pad.layers.iter().any(|one| one.sound == id))
        {
            app.select(app.selection.pad + 1);
        }
        assert!(!app.os_browser().pad_is_chosen);
        let replace = find_on(&mut app, Tab::Sounds, |spot| *spot == Spot::Replace);
        app.os_press(replace, middle(replace));
        let layers = &app.pad().unwrap().layers;
        assert_eq!((layers.len(), layers[0].sound), (1, id));
        assert!(app.os_browser().pad_is_chosen);
    }

    #[test]
    fn a_folder_always_shows_a_chosen_sound_and_where_it_will_go() {
        let mut app = app();
        let browser = app.os_browser();
        if browser.rows.is_empty() {
            assert_eq!(browser.chosen, None);
            return;
        }
        // Nothing clicked yet: the first sound is shown, and Put on names a real pad.
        assert_eq!(browser.chosen, Some(0));
        let id = app.browse_chosen().unwrap();
        let (pad, on) = app.place_pad(id).unwrap();
        assert_eq!(browser.place, Some(pad_label(pad)));
        assert_eq!(browser.placed, on);
        // Putting it there makes the key say it is there.
        assert!(app.place(id));
        let browser = app.os_browser();
        assert_eq!(browser.place, Some(pad_label(pad)));
        assert!(browser.placed);
    }
}
