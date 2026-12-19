//! The Sounds tab: the project's sounds sorted into folders, heard and put on pads.

use std::sync::Arc;

use super::*;
use crate::app::Field;
use crate::audio::engine::{Clip, Command, Frame};
use crate::media::files::Audio;
use crate::project::model::{MAX_LAYERS, Origin, Pad, SoundId};
use crate::screen::os::{Browser, SoundRow};

/// The folders of the Sounds tab, and which sounds each holds.
const FOLDERS: [&str; 7] = ["All", "Kits", "Songs", "Parts", "Takes", "Files", "Library"];
/// The longest a sound plays when heard in Sounds.
const HEAR_SECONDS: usize = 20;

fn in_folder(folder: usize, origin: Origin) -> bool {
    match folder {
        1 => origin == Origin::Kit,
        2 => origin == Origin::Song,
        3 => matches!(origin, Origin::Stem { .. }),
        4 => origin == Origin::Take,
        5 => origin == Origin::File,
        // The Library holds sounds from outside the project.
        super::shelf::LIBRARY => false,
        _ => true,
    }
}

pub(super) fn pad_label(pad: usize) -> String {
    format!(
        "{}{:02}",
        char::from(b'A' + (pad / PADS_PER_BANK) as u8),
        pad % PADS_PER_BANK + 1
    )
}

/// The pads a sound is on, for its tag in the list: "A01 A06", the first `most` and how many
/// more. None when it is on no pad. The device and the touch screen both say it so.
pub(in crate::app) fn pads_of_sound(pads: &[Pad], id: SoundId, most: usize) -> Option<String> {
    let on: Vec<String> = (pads.iter().enumerate())
        .filter(|(_, pad)| pad.layers.iter().any(|layer| layer.sound == id))
        .map(|(at, _)| pad_label(at))
        .collect();
    let mut words = on.iter().take(most).cloned().collect::<Vec<_>>().join(" ");
    if on.len() > most {
        words += &format!(" +{}", on.len() - most);
    }
    (!on.is_empty()).then_some(words)
}

/// What the Sounds tab has open.
#[derive(Debug, Default)]
pub(in crate::app) struct Browse {
    folder: usize,
    from: usize,
    chosen: Option<SoundId>,
    /// Waiting to be read, then heard.
    hear: Option<SoundId>,
    /// Which order the list is in: a row of `SORTS`.
    sort: usize,
    /// The sound being heard, since when, how long it plays and how long it is.
    heard: Option<(SoundId, std::time::Instant, f32, f32)>,
}

/// The orders the list can be in.
const SORTS: [&str; 3] = ["Newest first", "A to Z", "Longest first"];

impl App {
    /// A new search shows its matches from the first, in both lists.
    pub(in crate::app) fn searched(&mut self) {
        self.browse.from = 0;
        (self.shelf.from, self.shelf.chosen) = (0, 0);
    }

    fn browse_ids(&self) -> Vec<SoundId> {
        let search = self.search.to_lowercase();
        // Newest first, as the device's SOUNDS lists them.
        let sounds = &self.project.sounds;
        let listed = self.project.listed();
        let mut found: Vec<_> = (listed.iter())
            .map(|id| (id, &sounds[id]))
            .filter(|(_, sound)| in_folder(self.browse.folder, sound.origin))
            .filter(|(_, sound)| sound.name.to_lowercase().contains(&search))
            .collect();
        match self.browse.sort {
            1 => found.sort_by_key(|(_, sound)| sound.name.to_lowercase()),
            2 => found.sort_by(|a, b| b.1.seconds().total_cmp(&a.1.seconds())),
            _ => {}
        }
        found.into_iter().map(|(id, _)| *id).collect()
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
        let plays = self.audition(&audio);
        let whole = audio.frames.len() as f32 / audio.rate as f32;
        self.browse.heard = Some((id, std::time::Instant::now(), plays, whole));
    }

    /// Plays audio as it is, from the start, for at most `HEAR_SECONDS`. Gives back how long.
    pub(super) fn audition(&mut self, audio: &Arc<Audio>) -> f32 {
        let frames = &audio.frames[..audio.frames.len().min(audio.rate as usize * HEAR_SECONDS)];
        // On the device's SOUNDS the knobs set how it is heard, and it goes on a pad that way.
        let (semitones, speed) = self.pending.hear;
        if self.screen == crate::app::Screen::Sounds && (semitones, speed) != (0, 1.0) {
            let sound = crate::project::model::Sound {
                name: String::new(),
                file: String::new(),
                frames: frames.len() as u64,
                rate: audio.rate,
                bpm: None,
                key: None,
                origin: Origin::File,
            };
            let layer = crate::project::model::Layer {
                speed,
                semitones,
                normalize: false,
                ..crate::project::model::Layer::whole(SoundId(0), &sound)
            };
            // Stretching takes a while: it is made away from the screen, which stays quick.
            self.send(Command::Preview(Arc::new(Clip::new(Vec::new()))));
            self.preview_ticket += 1;
            self.worker.send(crate::app::worker::Job::Preview {
                ticket: self.preview_ticket,
                audio: Arc::clone(audio),
                frames: frames.len(),
                layer,
                rate: self.rate,
            });
            return frames.len() as f32 / audio.rate as f32 / speed as f32;
        }
        let Some(&last) = frames.last() else {
            return 0.0;
        };
        let step = f64::from(audio.rate) / f64::from(self.rate);
        let count = (frames.len() as f64 / step) as usize;
        let clip: Vec<Frame> = (0..count)
            .map(|index| {
                let at = index as f64 * step;
                let low = at as usize;
                let (a, b) = (frames[low], frames.get(low + 1).copied().unwrap_or(last));
                let t = (at - low as f64) as f32;
                // A broken number in a file must not reach the echo, which never recovers.
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
                    .map(|x| if x.is_finite() { x } else { 0.0 })
            })
            .collect();
        self.hear(Arc::new(Clip::new(clip)));
        frames.len() as f32 / audio.rate as f32
    }

    pub(super) fn browse_folder(&self) -> usize {
        self.browse.folder
    }

    /// Stops a sound being heard.
    fn stop_hearing(&mut self) {
        self.browse.heard = None;
        self.hear(Arc::new(Clip::new(Vec::new())));
    }

    /// How far through the sound being heard it is, while it is.
    fn hearing(&self) -> Option<(SoundId, f32)> {
        let (id, since, plays, whole) = self.browse.heard?;
        let gone = since.elapsed().as_secs_f32();
        (gone < plays).then(|| (id, gone / whole.max(0.001)))
    }

    /// A sound is being heard on the Sounds tab, so its playhead has to move.
    pub(in crate::app) fn previewing(&self) -> bool {
        self.os == Some(Tab::Sounds) && self.hearing().is_some()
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
        let pad_of = |id: SoundId| pads_of_sound(&pads, id, 3);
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
                    from: None,
                }
            })
            .collect();
        let folders = FOLDERS
            .iter()
            .enumerate()
            .map(|(folder, name)| {
                let count = match folder {
                    super::shelf::LIBRARY => self.shelf.sounds.len(),
                    _ => {
                        let sounds = self.project.sounds.values();
                        sounds
                            .filter(|sound| in_folder(folder, sound.origin))
                            .count()
                    }
                };
                (*name, count)
            })
            .collect();
        let chosen = self.browse_chosen();
        let typing = self.typing();
        let mut browser = Browser {
            search: match typing {
                Some((Field::Search, words)) => words.to_owned(),
                _ => self.search.clone(),
            },
            searching: matches!(typing, Some((Field::Search, _))),
            sort: SORTS[self.browse.sort % SORTS.len()],
            renaming: match typing {
                Some((Field::Sound(id), words)) if Some(id) == chosen => Some(words.to_owned()),
                _ => None,
            },
            folders,
            folder: self.browse.folder,
            rows,
            from: self.browse.from,
            chosen: chosen.and_then(|id| ids.iter().position(|one| *one == id)),
            pad: pad_label(self.selection.pad),
            pad_sound: self.sound_on(self.selection.pad),
            pad_full: self.pad().is_some_and(|pad| pad.layers.len() >= MAX_LAYERS),
            pad_is_chosen: self
                .pad()
                .is_some_and(|pad| pad.layers.len() == 1 && Some(pad.layers[0].sound) == chosen),
            ..Browser::default()
        };
        if self.browse.folder == super::shelf::LIBRARY {
            return self.shelf_browser(browser);
        }
        let Some(id) = chosen.filter(|id| self.project.sounds.contains_key(id)) else {
            return browser;
        };
        if self.removing_asked() == Some(id) {
            browser.removing = Some(self.pads_of(id).join(", "));
        }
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
        // Tempo and key take a moment: say so, so their absence is not a surprise.
        if self.analysing.contains(&id) {
            about.push("finding tempo and key".to_owned());
        }
        browser.about = about.join("  ·  ");
        browser.hearing = self
            .hearing()
            .filter(|(heard, _)| *heard == id)
            .map(|(_, share)| share);
        browser.cut = seconds > HEAR_SECONDS as f64;
        if browser.cut {
            browser.about += "  ·  Hear plays the first 20 s";
        }
        let split = self
            .splitting
            .as_ref()
            .filter(|one| one.song == id && one.parts.is_none());
        browser.splitting = split.map(|one| (one.share, one.words.clone()));
        browser.can_split = self.splittable(id) && split.is_none();
        browser
    }

    /// A press or drag on the Sounds tab. True if it was one of theirs.
    pub(super) fn sounds_press(&mut self, hit: Hit, _: (f32, f32), first: bool) -> bool {
        match hit.spot {
            Spot::Folder(folder) if first => {
                self.browse.folder = folder;
                self.browse.from = 0;
                if folder == super::shelf::LIBRARY {
                    self.fill_shelf();
                }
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
            Spot::Hear if first => match (self.browse_chosen(), self.hearing()) {
                (Some(id), Some((heard, _))) if heard == id => self.stop_hearing(),
                (Some(id), _) => self.hear_sound(id),
                _ => {}
            },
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
            Spot::Search if first => self.start_typing(Field::Search),
            Spot::SearchClear if first => {
                self.text = None;
                self.search.clear();
                self.searched();
            }
            Spot::Sort if first => self.browse.sort = (self.browse.sort + 1) % SORTS.len(),
            Spot::Rename if first => match (self.typing(), self.browse_chosen()) {
                (Some((Field::Sound(_), _)), _) => self.finish_typing(),
                (_, Some(id)) => self.start_typing(Field::Sound(id)),
                _ => {}
            },
            Spot::Remove if first => {
                if let Some(id) = self.browse_chosen() {
                    self.ask_remove_sound(id);
                }
            }
            Spot::Split if first => {
                let Some(id) = self.browse_chosen() else {
                    return true;
                };
                if self.splitting.as_ref().is_some_and(|one| one.song == id) {
                    self.cancel_split();
                } else if self.place(id) && self.splittable(id) {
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
            | Spot::Search
            | Spot::SearchClear
            | Spot::Sort
            | Spot::Rename
            | Spot::Remove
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
    use crate::app::TextKey;
    use crate::app::placing::Placing;

    #[test]
    fn a_tuned_sound_is_heard_without_holding_up_the_screen() {
        let mut app = app();
        app.screen = crate::app::Screen::Sounds;
        app.pending.hear = (7, 1.5);
        let wave = |at: usize| [(at as f32 * 0.03).sin() * 0.5; 2];
        let audio = Arc::new(Audio {
            frames: (0..44_100 * 20).map(wave).collect(),
            rate: 44_100,
        });
        let start = std::time::Instant::now();
        let plays = app.audition(&audio);
        // Stretching 20 seconds takes far longer than this: it happens on the worker.
        assert!(start.elapsed() < std::time::Duration::from_millis(150));
        assert!((plays - 20.0 / 1.5).abs() < 0.01);
        app.audition(&audio);
        let newest = app.preview_ticket;
        let mut made = Vec::new();
        let latest = |made: &Vec<(u64, usize)>| made.last().map(|one| one.0) == Some(newest);
        while start.elapsed() < std::time::Duration::from_secs(60) && !latest(&made) {
            std::thread::sleep(std::time::Duration::from_millis(10));
            while let Some(done) = app.worker.next() {
                if let crate::app::worker::Done::Preview(ticket, clip) = done {
                    made.push((ticket, clip.0.len()));
                }
            }
        }
        // The newer one is made, about as long as it plays; the app plays only that one.
        assert!(latest(&made), "{made:?}");
        let seconds = made[made.len() - 1].1 as f32 / app.rate as f32;
        assert!((seconds - plays).abs() < 0.1, "{seconds} {plays}");
    }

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
    fn every_sound_row_names_every_pad_it_is_on() {
        let mut app = app();
        let pads = app.pads().to_vec();
        let id = pads[5].layers[0].sound;
        let kick = pads[0].layers[0].sound;
        let row = |app: &mut App, id: SoundId| {
            let name = app.project.sounds[&id].name.clone();
            let browser = app.os_browser();
            browser
                .rows
                .into_iter()
                .find(|row| row.name == name)
                .unwrap()
        };
        assert_eq!(row(&mut app, id).pad.as_deref(), Some("A06"));
        // Pad 6's sound put on pad 1 too: its row names both, the one it pushed off none.
        app.put(Placing::Sound(id), 0);
        assert_eq!(row(&mut app, id).pad.as_deref(), Some("A01 A06"));
        assert_eq!(row(&mut app, kick).pad, None);
        // Past three pads it counts the rest.
        for pad in [1, 2, 3] {
            app.put(Placing::Sound(id), pad);
        }
        assert_eq!(row(&mut app, id).pad.as_deref(), Some("A01 A02 A03 +2"));
        // The tab says which pad its keys act on, and what is there.
        app.select(0);
        let browser = app.os_browser();
        assert_eq!(browser.pad, "A01");
        assert_eq!(
            browser.pad_sound,
            Some(app.project.sounds[&id].name.clone())
        );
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

    #[test]
    fn search_sort_rename_and_remove() {
        let mut app = app();
        assert!(app.project.sounds.len() > 3, "the starter kit is there");
        let press = |app: &mut App, spot: Spot| {
            let hit = find_on(app, Tab::Sounds, |one| *one == spot);
            app.os_press(hit, middle(hit));
        };
        // Typing filters as it goes, whatever the case.
        press(&mut app, Spot::Search);
        app.type_text(TextKey::Text("KICK".into()));
        let browser = app.os_browser();
        assert!(browser.searching && !browser.rows.is_empty());
        assert!(
            browser
                .rows
                .iter()
                .all(|row| row.name.to_lowercase().contains("kick"))
        );
        press(&mut app, Spot::SearchClear);
        assert_eq!(app.os_browser().rows.len(), app.project.sounds.len());
        // A to Z.
        press(&mut app, Spot::Sort);
        let names: Vec<_> = app
            .os_browser()
            .rows
            .iter()
            .map(|row| row.name.to_lowercase())
            .collect();
        assert!(names.is_sorted(), "{names:?}");
        // Renaming types into the name; Return keeps it.
        let id = app.browse_chosen().unwrap();
        press(&mut app, Spot::Rename);
        (0..40).for_each(|_| app.type_text(TextKey::Erase));
        app.type_text(TextKey::Text("Boom".into()));
        assert_eq!(app.os_browser().renaming.as_deref(), Some("Boom"));
        app.type_text(TextKey::Done);
        assert_eq!(app.project.sounds[&id].name, "Boom");
        // Removing takes it off its pads too; undo brings both back.
        let on_pads = |app: &App| {
            app.pads()
                .iter()
                .filter(|pad| pad.layers.iter().any(|one| one.sound == id))
                .count()
        };
        let before = on_pads(&app);
        // On pads, it asks first and names them.
        press(&mut app, Spot::Remove);
        assert!(app.project.sounds.contains_key(&id));
        let asks = app.os_browser().removing.unwrap();
        assert!(asks.starts_with('A'), "{asks}");
        press(&mut app, Spot::Remove);
        assert!(!app.project.sounds.contains_key(&id));
        assert_eq!(on_pads(&app), 0);
        app.undo(true);
        assert!(app.project.sounds.contains_key(&id));
        assert_eq!(on_pads(&app), before);
    }

    #[test]
    fn hear_turns_into_stop_while_it_plays() {
        let mut app = app();
        app.os = Some(Tab::Sounds);
        let id = app.browse_chosen().unwrap();
        // Hear as soon as it is read.
        app.hear_sound(id);
        for _ in 0..500 {
            if app.audio.contains_key(&id) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.tick();
        }
        app.hear_sound(id);
        assert!(app.os_browser().hearing.is_some());
        assert!(app.previewing());
        let hear = find_on(&mut app, Tab::Sounds, |spot| *spot == Spot::Hear);
        app.os_press(hear, middle(hear));
        assert!(app.os_browser().hearing.is_none());
    }
}
