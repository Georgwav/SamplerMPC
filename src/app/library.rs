//! Everything that brings sounds and projects in and out.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use super::worker::{Added, Goes, Job, Worker};
use super::{App, Recording, Screen, fresh};
use crate::audio::engine::{Command, Frame};
use crate::audio::input::Input;
use crate::project::model::{
    Layer, Length, MAX_LAYERS, Origin, PADS, PADS_PER_BANK, Pad, PadMode, Part, Project, Selection,
    Sound, SoundId,
};
use crate::project::{import, store};
use crate::split::{self, News, Split};

/// A song longer than this can be split.
const SONG: f64 = 20.0;
/// Shorter than this there is too little to take apart.
const SPLITTABLE: f64 = 4.0;
/// How long a take can be before a pad is hit: quieter than this is silence.
pub const QUIETEST: f32 = -60.0;

/// A song being taken apart.
pub(super) struct Splitting {
    pub song: SoundId,
    /// Its folder, from inside the project.
    inside: String,
    pub words: String,
    pub share: f32,
    pub parts: Option<[SoundId; 4]>,
    news: Receiver<News>,
    _split: Split,
}

/// Sound being recorded.
pub(super) struct Take {
    /// `None` while the device records itself.
    input: Option<Input>,
    rate: u32,
    frames: Vec<Frame>,
    pub started: bool,
    threshold: f32,
    limit: Option<usize>,
    /// How loud the input is now, 0 to 1: the loudest of what just came in, falling slowly.
    pub level: f32,
}

impl Take {
    /// How far through its set length, if it has one.
    pub fn share(&self) -> Option<f32> {
        self.limit
            .map(|limit| (self.frames.len() as f32 / limit.max(1) as f32).min(1.0))
    }

    pub fn seconds(&self) -> f32 {
        self.frames.len() as f32 / self.rate as f32
    }

    /// Its outline so far.
    pub fn peaks(&self, bars: usize) -> Vec<f32> {
        let whole = self.limit.unwrap_or(0).max(self.frames.len()).max(bars);
        self.frames
            .chunks(whole.div_ceil(bars))
            .map(|bar| {
                bar.iter()
                    .step_by(7)
                    .fold(0.0f32, |peak, x| peak.max(x[0].abs()).max(x[1].abs()))
            })
            .chain(std::iter::repeat(0.0))
            .take(bars)
            .collect()
    }
}

impl App {
    // ---------- sounds ----------

    pub(super) fn added(&mut self, to: Goes, result: Result<Added, String>) {
        let added = match (to, result) {
            (_, Ok(added)) => added,
            (Goes::Sounds, Err(_)) => {
                self.adding_failed += 1;
                return self.added_one_of_many();
            }
            (_, Err(message)) => return self.say(message),
        };
        match to {
            Goes::Sounds => {
                self.keep_sound(&added);
                self.added_one_of_many();
            }
            Goes::Pad => {
                let id = self.keep_sound(&added);
                if self.place(id) {
                    self.screen = Screen::Home;
                    self.say(format!("{} is on pad {}", added.name, self.pad_name()));
                }
            }
            Goes::Replace(id) => self.replaced(id, &added),
        }
    }

    /// Takes a sound out of the project and off every pad. Its file stays, so undo brings it back.
    pub(super) fn remove_sound(&mut self, id: SoundId) {
        let Some(name) = self.project.sounds.get(&id).map(|sound| sound.name.clone()) else {
            return;
        };
        self.edit("remove", |project, _| {
            project.sounds.remove(&id);
            for program in project.programs.values_mut() {
                for pad in &mut program.pads {
                    pad.layers.retain(|layer| layer.sound != id);
                }
            }
        });
        self.selection.layer = 0;
        self.missing.remove(&id);
        self.say(format!("{name} is removed. Undo brings it back"));
    }

    /// Names the project anew, and its folder with it.
    pub(super) fn rename_project(&mut self, name: &str) {
        if name == self.project.name {
            return;
        }
        // Both write into the folder as they go.
        if self.splitting.is_some() || self.exporting() {
            return self.say("Rename it once the split or export is done");
        }
        let folder = store::free_name(&self.home, name, "");
        let new = folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.save();
        if self.folder.exists()
            && let Err(error) = std::fs::rename(&self.folder, &folder)
        {
            return self.say(format!("Not renamed: {error}"));
        }
        self.folder = folder;
        self.project.name = new.clone();
        for project in self.past.iter_mut().chain(self.future.iter_mut()) {
            project.name = new.clone();
        }
        self.save();
        self.say(format!("The project is called {new}"));
    }

    /// Copies the project, sounds and all, and opens the copy.
    pub fn duplicate_project(&mut self) {
        if self.splitting.is_some() || self.exporting() {
            return self.say("Copy it once the split or export is done");
        }
        self.save();
        let copy = store::free_name(&self.home, &format!("{} copy", self.project.name), "");
        if let Err(error) = store::copy(&self.folder, &copy) {
            let _ = std::fs::remove_dir_all(&copy);
            return self.say(format!("Not copied: {error}"));
        }
        let name = copy
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut project = self.project.clone();
        project.name = name;
        self.open_project(copy, project);
    }

    /// Moves the project's folder to the Trash, and opens the one changed before it.
    pub(super) fn trash_project(&mut self) {
        if self.splitting.is_some() || self.exporting() {
            return self.say("Throw it away once the split or export is done");
        }
        let name = self.project.name.clone();
        if let Err(error) = store::trash(&self.folder) {
            return self.say(format!(
                "Not moved to the {}: {error}",
                crate::platform::TRASH
            ));
        }
        let next = store::latest(&self.home).and_then(|folder| {
            let project = store::load(&folder).ok()?;
            Some((folder, project))
        });
        let (folder, project) = next.unwrap_or_else(|| {
            let folder = store::free_name(&self.home, "Beat", "");
            let project = fresh(&folder);
            (folder, project)
        });
        // So opening the next one saves nothing back into the thrown-away folder.
        (self.folder, self.project) = (folder.clone(), project.clone());
        self.open_project(folder, project);
        self.say(format!(
            "{name} is in the {}. {} is open",
            crate::platform::TRASH,
            self.project.name
        ));
    }

    // ---------- missing files ----------

    /// Notes which sounds have no file where the project says, so they can be found again.
    pub(super) fn look_for_missing(&mut self) {
        let folder = &self.folder;
        self.missing = self
            .project
            .sounds
            .iter()
            .filter(|(_, sound)| !folder.join(&sound.file).is_file())
            .map(|(id, _)| *id)
            .collect();
        if !self.missing.is_empty() {
            let count = self.missing.len();
            let (sounds, them) = if count == 1 {
                ("sound is", "it")
            } else {
                ("sounds are", "them")
            };
            self.say(format!("{count} {sounds} missing. Find {them} in SOUNDS"));
        }
    }

    /// A file chosen for a missing sound: brought in, and any other missing ones beside it too.
    pub fn find_file(&mut self, id: SoundId, path: PathBuf) {
        let mut found = vec![(id, path.clone())];
        if let Some(beside) = path.parent() {
            for other in self.missing.iter().filter(|one| **one != id) {
                let Some(sound) = self.project.sounds.get(other) else {
                    continue;
                };
                let name = std::path::Path::new(&sound.file)
                    .file_name()
                    .unwrap_or_default();
                let there = beside.join(name);
                if there.is_file() {
                    found.push((*other, there));
                }
            }
        }
        self.say("Bringing it back");
        for (id, path) in found {
            self.worker.send(Job::Add {
                path,
                folder: self.folder.clone(),
                to: Goes::Replace(id),
            });
        }
    }

    /// A missing sound has its file again; every pad that used it plays it.
    fn replaced(&mut self, id: SoundId, added: &Added) {
        let frames = added.audio.frames.len() as u64;
        let (file, rate) = (added.file.clone(), added.audio.rate);
        self.edit("find file", |project, _| {
            if let Some(sound) = project.sounds.get_mut(&id) {
                (sound.file, sound.frames, sound.rate) = (file, frames, rate);
            }
        });
        self.missing.remove(&id);
        self.audio.insert(id, Arc::clone(&added.audio));
        self.reading.remove(&id);
        self.outline = None;
        let used = format!("\"sound\":{},", id.0);
        self.clips.retain(|key, _| !key.contains(&used));
        self.asked.retain(|key| !key.contains(&used));
        self.sync();
        let name = self
            .project
            .sounds
            .get(&id)
            .map_or("It", |sound| &sound.name);
        let words = match self.missing.len() {
            0 => format!("{name} is back"),
            left => format!("{name} is back. {left} still missing"),
        };
        self.say(words);
    }

    /// Counts a file of a drop of many in, and says so when the last one is.
    fn added_one_of_many(&mut self) {
        self.adding.0 += 1;
        let (done, all) = self.adding;
        if done < all {
            self.say(format!("Adding sounds: {done} of {all}"));
            return;
        }
        let failed = std::mem::take(&mut self.adding_failed);
        self.adding = (0, 0);
        let good = all - failed;
        let them = if good == 1 { "It is" } else { "They are" };
        let mut words = match good {
            0 => "None of those files could be read".to_owned(),
            1 => format!("Added 1 sound. {them} in SOUNDS, under Files"),
            _ => format!("Added {good} sounds. {them} in SOUNDS, under Files"),
        };
        if failed > 0 && good > 0 {
            words += &format!(" ({failed} could not be read)");
        }
        self.say(words);
    }

    /// Writes a new sound into the project and starts finding its tempo and key.
    fn keep_sound(&mut self, added: &Added) -> SoundId {
        let seconds = added.audio.frames.len() as f64 / f64::from(added.audio.rate);
        let origin = match added.origin {
            Origin::File if seconds > SONG => Origin::Song,
            origin => origin,
        };
        let sound = Sound {
            name: added.name.clone(),
            file: added.file.clone(),
            frames: added.audio.frames.len() as u64,
            rate: added.audio.rate,
            bpm: None,
            key: None,
            origin,
        };
        let mut id = SoundId(0);
        self.edit("add", |project, _| id = project.add_sound(sound));
        self.audio.insert(id, Arc::clone(&added.audio));
        self.analysing.insert(id);
        self.worker.send(Job::Analyse {
            sound: id,
            audio: Arc::clone(&added.audio),
        });
        id
    }

    /// Tempo and key arrive a moment after the sound; they are no step of undo.
    pub(super) fn analysed(&mut self, id: SoundId, bpm: Option<f64>, key: Option<String>) {
        self.analysing.remove(&id);
        let stacks = self.past.iter_mut().chain(self.future.iter_mut());
        for project in stacks.chain([&mut self.project]) {
            if let Some(sound) = project.sounds.get_mut(&id) {
                (sound.bpm, sound.key) = (bpm, key.clone());
            }
        }
        self.touched();
    }

    pub(super) fn pad_name(&self) -> String {
        let bank = char::from(b'A' + (self.selection.pad / PADS_PER_BANK) as u8);
        format!("{bank}{}", self.selection.pad % PADS_PER_BANK + 1)
    }

    /// The pad `place` would choose for a sound: the one it is on (true), or the next empty one.
    pub(super) fn place_pad(&self, id: SoundId) -> Option<(usize, bool)> {
        let pads = self.pads();
        let on = pads
            .iter()
            .position(|pad| pad.layers.iter().any(|layer| layer.sound == id));
        if let Some(pad) = on {
            return Some((pad, true));
        }
        // The pad you chose, if it is empty: recording on it puts the take there.
        if pads
            .get(self.selection.pad)
            .is_some_and(|pad| pad.layers.is_empty())
        {
            return Some((self.selection.pad, false));
        }
        let from = self.bank * PADS_PER_BANK;
        (0..PADS)
            .map(|step| (from + step) % PADS)
            .find(|&pad| pads[pad].layers.is_empty())
            .map(|pad| (pad, false))
    }

    /// Selects the pad a sound is on, or puts it on the next empty one. Never replaces a sound.
    pub(super) fn place(&mut self, id: SoundId) -> bool {
        let Some((pad, on)) = self.place_pad(id) else {
            self.say("All 128 pads are full");
            return false;
        };
        self.select(pad);
        if !on {
            let sound = &self.project.sounds[&id];
            let pad = new_pad(id, sound);
            self.edit_pad("add", |old| *old = pad);
        }
        true
    }

    /// Adds a sound to the selected pad, under what is there.
    pub(super) fn add_layer(&mut self, id: SoundId) {
        let layer = Layer::whole(id, &self.project.sounds[&id]);
        if self.pad().is_some_and(|pad| pad.layers.len() >= MAX_LAYERS) {
            self.say("A pad holds eight layers");
            return;
        }
        // Layers split soft to hard stay split, with room made for the new one at the top.
        self.edit_pad("layer", |pad| {
            let was_split = super::pages::split(pad);
            pad.layers.push(layer);
            if was_split {
                super::pages::split_evenly(pad);
            }
        });
        self.selection.layer = self.pad().map_or(0, |pad| pad.layers.len() - 1);
        self.say(format!(
            "Layer {} of pad {}",
            self.selection.layer + 1,
            self.pad_name()
        ));
    }

    /// Puts the sound on the selected pad in place of what it played: its only layer.
    pub(super) fn replace_sound(&mut self, id: SoundId) {
        let layer = Layer::whole(id, &self.project.sounds[&id]);
        self.edit_pad("replace", |pad| pad.layers = vec![layer]);
        self.selection.layer = 0;
        self.say(format!("Pad {} plays {}", self.pad_name(), self.name()));
    }

    // ---------- splitting ----------

    /// A sound the touch screen offers to split: anything played or recorded, a few seconds
    /// long or more, that is not a part itself and has not been split yet.
    pub(super) fn splittable(&self, id: SoundId) -> bool {
        let Some(sound) = self.project.sounds.get(&id) else {
            return false;
        };
        let is_part = |one: &Sound| matches!(one.origin, Origin::Stem { song, .. } if song == id);
        let done = self.project.sounds.values().any(is_part);
        let kind = matches!(sound.origin, Origin::File | Origin::Song | Origin::Take);
        kind && sound.seconds() >= SPLITTABLE && !done
    }

    /// The selected sound, if it is a song that has not been split yet.
    pub(super) fn can_split(&self) -> Option<SoundId> {
        let id = self.selection.layer_of(&self.project)?.sound;
        let sound = self.project.sounds.get(&id)?;
        let is_part = |one: &Sound| matches!(one.origin, Origin::Stem { song, .. } if song == id);
        let done = self.project.sounds.values().any(is_part);
        (sound.origin == Origin::Song && !done).then_some(id)
    }

    /// The split to show: the one of the selected song, until its parts are there.
    pub(super) fn splitting_here(&self) -> Option<&Splitting> {
        let sound = self.selection.layer_of(&self.project)?.sound;
        self.splitting
            .as_ref()
            .filter(|one| one.song == sound && one.parts.is_none())
    }

    pub(super) fn start_split(&mut self, song: SoundId) {
        let sound = &self.project.sounds[&song];
        let path = self.folder.join(&sound.file);
        let folder = store::free_name(
            &self.folder.join("audio"),
            &format!("{} parts", sound.name),
            "",
        );
        let name = folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (send, news) = channel();
        let wake = Arc::clone(&self.wake);
        let started = Split::start(&self.program, &path, &folder, move |one| {
            let _ = send.send(one);
            wake();
        });
        match started {
            Ok(split) => {
                self.splitting = Some(Splitting {
                    song,
                    inside: format!("audio/{name}"),
                    words: "Starting".into(),
                    share: 0.0,
                    parts: None,
                    news,
                    _split: split,
                });
                self.changed = true;
            }
            Err(message) => self.say(message),
        }
    }

    pub(super) fn cancel_split(&mut self) {
        self.splitting = None;
        self.say("Splitting stopped");
    }

    pub(super) fn follow_split(&mut self) {
        while let Some(news) = self
            .splitting
            .as_ref()
            .and_then(|one| one.news.try_recv().ok())
        {
            self.changed = true;
            let Some(splitting) = &mut self.splitting else {
                return;
            };
            match news {
                News::At(words, share) => (splitting.words, splitting.share) = (words, share),
                News::Ready(frames) => self.split_ready(frames),
                News::Better => {
                    let parts = splitting.parts;
                    self.splitting = None;
                    // The same sounds, only cleaner: read and prepare them again.
                    for id in parts.into_iter().flatten() {
                        self.audio.remove(&id);
                        self.reading.remove(&id);
                        self.outline = None;
                        let used = format!("\"sound\":{},", id.0);
                        self.clips.retain(|key, _| !key.contains(&used));
                        self.asked.retain(|key| !key.contains(&used));
                    }
                    self.sync();
                    self.say("Vocals, drums and bass are now cleaner");
                }
                News::Failed(message) => {
                    let had_parts = splitting.parts.is_some();
                    self.splitting = None;
                    // Without the second round the first one still stands.
                    if !had_parts {
                        self.say(message);
                    }
                }
            }
        }
    }

    /// Four parts on four empty pads, each starting and stopping with a press.
    fn split_ready(&mut self, frames: u64) {
        let Some(splitting) = &self.splitting else {
            return;
        };
        let (song, inside) = (splitting.song, splitting.inside.clone());

        let Some(whole) = self.project.sounds.get(&song).cloned() else {
            self.splitting = None;
            return;
        };

        let pads = self.pads();
        let home = self.selection.pad;
        let empty = (0..PADS).map(|step| (home + step) % PADS);
        let empty: Vec<usize> = empty
            .filter(|&pad| pads[pad].layers.is_empty())
            .take(4)
            .collect();
        let mut ids = [SoundId(0); 4];
        self.edit("split", |project, selection| {
            for (index, part) in [Part::Vocals, Part::Drums, Part::Bass, Part::Other]
                .iter()
                .enumerate()
            {
                let name = split::PARTS
                    .iter()
                    .find(|(one, _)| one == part)
                    .map_or("", |one| one.1);
                let sound = Sound {
                    name: format!("{name} - {}", whole.name),
                    file: format!("{inside}/{name}.wav"),
                    frames,
                    rate: 44_100,
                    bpm: whole.bpm,
                    key: whole.key.clone(),
                    origin: Origin::Stem { song, part: *part },
                };
                let id = project.add_sound(sound);
                ids[index] = id;
                let target = empty.get(index).map(|&pad| Selection { pad, ..selection });
                let new = new_pad(id, &project.sounds[&id]);
                if let Some(pad) = target.and_then(|target| target.pad_mut(project)) {
                    *pad = new;
                }
            }
        });
        if let Some(splitting) = &mut self.splitting {
            splitting.parts = Some(ids);
        }
        self.screen = Screen::Home;
        if let (Some(&first), Some(&last)) = (empty.first(), empty.last()) {
            self.select(last);
            let to = self.pad_name();
            self.select(first);
            self.say(format!(
                "Vocals, drums, bass and music: pads {} to {to}",
                self.pad_name()
            ));
        } else {
            self.say("The parts are in SOUNDS: all pads are full");
        }
    }

    // ---------- sampling ----------

    /// Starts a take, or ends the one that runs.
    pub(super) fn toggle_take(&mut self) {
        if self.take.is_some() {
            self.end_take();
            return;
        }
        let input = if self.sample_self {
            None
        } else {
            Some(Input::open(self.input_name.as_deref()))
        };
        let input = match input.transpose() {
            Ok(input) => input,
            Err(message) => return self.say(message),
        };
        let rate = input.as_ref().map_or(self.rate, |input| input.rate);
        let bar = self.sequence().seconds()
            / match self.sequence().length {
                Length::Bars(bars) => f64::from(bars),
                Length::Free(_) => 1.0,
            };
        self.send(Command::Listen(self.sample_self));
        self.take = Some(Take {
            input,
            rate,
            frames: Vec::new(),
            started: self.threshold <= QUIETEST,
            threshold: 10f32.powf(self.threshold / 20.0),
            limit: (self.take_bars > 0)
                .then(|| (bar * f64::from(self.take_bars) * f64::from(rate)).round() as usize),
            level: 0.0,
        });
        self.changed = true;
    }

    pub(super) fn follow_take(&mut self) {
        /// Seconds.
        const LONGEST_TAKE: f64 = 30.0 * 60.0;
        let Some(take) = &mut self.take else { return };
        let mut new = match &mut take.input {
            Some(input) => {
                // REC GAIN on the back: from -24 to +24 dB.
                let gain = 10f32.powf((self.gain - 0.5) * 48.0 / 20.0);
                let mut heard = input.take();
                for frame in &mut heard {
                    frame[0] *= gain;
                    frame[1] *= gain;
                }
                heard
            }
            None => self
                .remote
                .as_mut()
                .map(|remote| remote.heard())
                .unwrap_or_default(),
        };
        // The meter: the loudest of what came in, or a slow fall when it was quiet.
        let loudest = new.iter().fold(0.0f32, |peak, frame| {
            peak.max(frame[0].abs()).max(frame[1].abs())
        });
        if !new.is_empty() {
            let level = loudest.max(take.level * 0.8);
            self.changed |= (level - take.level).abs() > 0.002;
            take.level = level;
        }
        if !take.started {
            let loud = new
                .iter()
                .position(|frame| frame[0].abs().max(frame[1].abs()) > take.threshold);
            take.started = loud.is_some();
            // Keeps a few milliseconds before the first sound, so its attack is whole.
            new.drain(..loud.map_or(new.len(), |at| at.saturating_sub(96)));
        }
        self.changed |= !new.is_empty();
        take.frames.append(&mut new);
        // A take with no bar count still ends: half an hour of stereo is about 700 MB.
        let longest = (LONGEST_TAKE * f64::from(take.rate)) as usize;
        let limit = take.limit.unwrap_or(longest).min(longest);
        if take.frames.len() >= limit {
            take.frames.truncate(limit);
            self.end_take();
        }
    }

    pub(super) fn end_take(&mut self) {
        self.send(Command::Listen(false));
        self.changed = true;
        let Some(take) = self.take.take().filter(|take| take.frames.len() > 480) else {
            return self.say("Nothing was recorded");
        };
        self.worker.send(Job::Keep {
            frames: take.frames,
            rate: take.rate,
            folder: self.folder.clone(),
            name: "Take".into(),
            origin: Origin::Take,
        });
    }

    // ---------- projects ----------

    pub(super) fn open_project(&mut self, folder: PathBuf, project: Project) {
        self.save();
        self.send(Command::Silence);
        self.end_pad_modes();
        self.splitting = None;
        self.take = None;
        // A new worker, so nothing meant for the old project arrives in this one.
        self.worker = Worker::new(&self.wake);
        (self.project, self.folder) = (project, folder);
        self.selection = Selection::default();
        self.recording = Recording::Off;
        (self.overdub, self.song, self.bank) = (false, false, 0);
        self.solo.clear();
        self.audio.clear();
        self.reading.clear();
        self.clips.clear();
        self.asked.clear();
        self.last.clear();
        self.past.clear();
        self.future.clear();
        self.fresh.clear();
        self.sounding.clear();
        self.held.clear();
        self.latched.clear();
        self.xy_held.clear();
        // Jobs for the old project went with its worker; so do their counts and cuts.
        (self.adding, self.adding_failed) = ((0, 0), 0);
        self.marks = None;
        *self.chopped.borrow_mut() = None;
        self.text = None;
        (self.outline, self.last_edit, self.played) = (None, None, None);
        self.screen = Screen::Home;
        self.row = 0;
        self.sync();
        self.mix_from_project();
        // Opened last is what opens next time.
        self.save();
        self.say(format!("{} is open", self.project.name));
        self.look_for_missing();
    }

    /// A new one, the ones you have, and old ones that can be brought over: name, note, folder.
    pub fn projects(&self) -> Vec<(String, String, Option<PathBuf>)> {
        let mut rows = vec![("New project".to_owned(), String::new(), None)];
        rows.extend(store::all(&self.home).into_iter().map(|path| {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let note = if path == self.folder { "open" } else { "" };
            (name, note.to_owned(), Some(path))
        }));
        let old = import::found().into_iter();
        rows.extend(old.map(|(name, path)| (name, "from BeatPad".into(), Some(path))));
        rows
    }

    pub fn choose_project(&mut self, row: usize) {
        match self.projects().into_iter().nth(row) {
            Some((_, note, Some(path))) if note == "from BeatPad" => {
                self.say("Bringing it over. Your old project stays as it is");
                self.worker.send(Job::Import {
                    old: path,
                    home: self.home.clone(),
                });
            }
            Some((_, note, Some(path))) if note.is_empty() => match store::load(&path) {
                Ok(project) => self.open_project(path, project),
                Err(message) => self.say(message),
            },
            Some((_, _, None)) => {
                let folder = store::free_name(&self.home, "Beat", "");
                let project = fresh(&folder);
                self.open_project(folder, project);
            }
            _ => self.screen = Screen::Home,
        }
    }

    pub(super) fn imported(&mut self, result: Result<(PathBuf, Vec<String>), String>) {
        let opened = result.and_then(|(folder, missing)| {
            let project = store::load(&folder)?;
            self.open_project(folder, project);
            Ok(missing)
        });
        match opened {
            Ok(missing) if !missing.is_empty() => {
                self.say(format!("Missing sounds: {}", missing.join(", ")));
            }
            Ok(_) => {}
            Err(message) => self.say(message),
        }
    }
}

/// How a sound sits on a pad at first: long ones start and stop with a press.
pub(super) fn new_pad(id: SoundId, sound: &Sound) -> Pad {
    let (color, long) = match sound.origin {
        Origin::Stem { part, .. } => (part_color(part), true),
        Origin::Song => (3, true),
        _ => (3, sound.seconds() > SONG),
    };
    let mut layer = Layer::whole(id, sound);
    // Parts of a song keep their balance.
    layer.normalize = !matches!(sound.origin, Origin::Stem { .. });
    let mode = if long {
        PadMode::Loop
    } else {
        PadMode::OneShot
    };
    Pad {
        layers: vec![layer],
        mode,
        color,
        ..Pad::default()
    }
}

fn part_color(part: Part) -> u8 {
    match part {
        Part::Drums => 0,
        Part::Bass => 1,
        Part::Vocals => 2,
        Part::Other => 3,
    }
}
