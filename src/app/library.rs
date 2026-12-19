//! Everything that brings sounds and projects in and out.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use super::placing::Placing;
use super::worker::{Added, Goes, Job, Worker};
use super::{App, Recording, Screen, fresh};
use crate::audio::engine::{Command, Frame};
use crate::audio::input::Input;
use crate::project::model::{
    Layer, LayerPick, Length, MAX_LAYERS, Origin, PADS, PADS_PER_BANK, Pad, PadMode, Part, Project,
    Selection, Sound, SoundId,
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

/// What sampling and the SOUNDS and CHOP pages wait on. None of it is part of the project.
pub(super) struct Pending {
    /// A sound just recorded, saved or brought in, waiting for the pad it should go on.
    pub fresh: Option<Fresh>,
    /// ERASE + push on a sound that is on pads asked first: this one, and when.
    pub removing: Option<(SoundId, Instant)>,
    /// The Parts knob turned while there are cuts by hand: the way asked for, and when.
    pub chop_way: Option<(usize, Instant)>,
    /// How SOUNDS plays what SELECT is on: semitones and speed. It goes with it onto a pad.
    pub hear: (i8, f64),
    /// The input, heard while SAMPLE shows and nothing records, so its meter moves.
    monitor: Option<Monitor>,
    /// A used pad pressed once while parts wait: pressed again, it takes them.
    pub replace_at: Option<usize>,
    /// The pad a sound was just put on, played as soon as its audio is ready, and since when.
    pub audition: Option<(usize, Instant)>,
    /// SHIFT + push on SOUNDS just layered this sound: the pads play, until SELECT turns.
    pub layered: Option<SoundId>,
}

impl Default for Pending {
    fn default() -> Self {
        Self {
            fresh: None,
            removing: None,
            chop_way: None,
            hear: (0, 1.0),
            monitor: None,
            replace_at: None,
            audition: None,
            layered: None,
        }
    }
}

/// A sound waiting for its pad.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fresh {
    pub id: SoundId,
    /// A take: BACK throws it away, file and all.
    pub take: bool,
    /// Saved as it sounds: it plays as it is, not normalised again.
    pub as_is: bool,
    /// The undo steps there were once it was added: putting it on a pad joins that step.
    undo: usize,
}

struct Monitor {
    /// None when the input could not be opened.
    input: Option<Input>,
    from: Option<String>,
    level: f32,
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
                self.arrived.push(added);
                self.added_one_of_many();
            }
            Goes::Pad | Goes::Take | Goes::Edit => {
                let id = self.keep_sound(&added);
                self.wait_for_pad(id, to);
            }
            Goes::At(pad) => {
                let id = self.keep_sound(&added);
                self.put(Placing::Sound(id), pad);
            }
            Goes::Replace(id) => self.replaced(id, &added),
        }
    }

    /// A new sound waits for a press on the pad it should go on, the empty pads blinking.
    /// Nothing lands anywhere by itself, and the page you are on stays.
    fn wait_for_pad(&mut self, id: SoundId, to: Goes) {
        let take = to == Goes::Take;
        self.pending.fresh = Some(Fresh {
            id,
            take,
            as_is: to == Goes::Edit,
            undo: self.past.len(),
        });
        self.start_placing(Placing::Sound(id));
        // The pads show a bank with an empty pad to blink, if the one shown has none.
        if let Some(empty) = self.first_empty_pad() {
            self.bank = empty / PADS_PER_BANK;
        }
        let name = self.project.sounds[&id].name.clone();
        self.say(if take {
            format!("{name}: press a pad to keep it. < throws it away")
        } else {
            format!("{name} is in SOUNDS. Press a pad for it")
        });
    }

    /// The fresh sound waiting for a pad, if `placing` is it.
    pub(super) fn fresh_for(&self, placing: &Placing) -> Option<Fresh> {
        let fresh = self.pending.fresh?;
        matches!(placing, Placing::Sound(id) if *id == fresh.id).then_some(fresh)
    }

    /// The banner's second line while a sound waits for its pad: which pads blink, and the
    /// device keys that leave. (BACK on the computer leaves too.)
    pub(super) fn placing_leave(&self) -> String {
        let pads = self.pads();
        let letter = char::from(b'A' + self.bank as u8);
        let shown = self.empty_on_bank();
        let blink = if shown {
            format!("Blinking pads on bank {letter} are empty")
        } else if pads.iter().any(|pad| pad.layers.is_empty()) {
            format!(
                "Bank {letter} is full: press a pad to replace its sound, or BANK for empty ones"
            )
        } else {
            "Every pad is used: press a pad to replace its sound".to_owned()
        };
        match self.placing.as_ref().and_then(|one| self.fresh_for(one)) {
            Some(fresh) if fresh.take => format!("{blink}. <: throw the take away"),
            Some(_) => format!("{blink}. <: it stays in SOUNDS"),
            None if matches!(self.placing, Some(Placing::Sound(_))) && shown => {
                format!("{blink}; on a used pad it takes the sound's place. <: cancel")
            }
            None => format!("{blink}. <: cancel"),
        }
    }

    /// The first empty pad on the bank shown, or else on the first bank with one.
    pub(super) fn first_empty_pad(&self) -> Option<usize> {
        let pads = self.pads();
        let from = self.bank * PADS_PER_BANK;
        (from..from + PADS_PER_BANK)
            .chain(0..pads.len())
            .find(|&pad| pads.get(pad).is_some_and(|pad| pad.layers.is_empty()))
    }

    /// Where `count` sounds go as a kit: the first bank with all sixteen pads empty, or else the
    /// first run of that many empty pads on one bank.
    fn kit_pads(&self, count: usize) -> Option<usize> {
        let pads = self.pads();
        let empty = |from: usize, count: usize| {
            (from..from + count).all(|pad| pads.get(pad).is_some_and(|pad| pad.layers.is_empty()))
        };
        let banks = pads.len() / PADS_PER_BANK;
        let starts = (0..banks).map(|bank| bank * PADS_PER_BANK);
        starts
            .clone()
            .find(|&from| empty(from, PADS_PER_BANK))
            .or_else(|| {
                starts
                    .flat_map(|from| from..=from + PADS_PER_BANK - count)
                    .find(|&from| empty(from, count))
            })
    }

    /// BACK while a new sound waits for its pad: a take is thrown away, anything else stays
    /// in SOUNDS. True if it was one.
    pub(super) fn leave_fresh(&mut self) -> bool {
        let Some(fresh) = self.placing.as_ref().and_then(|one| self.fresh_for(one)) else {
            return false;
        };
        self.placing = None;
        self.pending.fresh = None;
        self.changed = true;
        // The pads show the selected pad's bank again, as before it waited.
        self.bank = self.selection.pad / PADS_PER_BANK;
        let name = self
            .project
            .sounds
            .get(&fresh.id)
            .map_or_else(String::new, |sound| sound.name.clone());
        if !fresh.take {
            self.say(format!("{name} stays in SOUNDS, on no pad"));
            return true;
        }
        let file = self
            .project
            .sounds
            .get(&fresh.id)
            .map(|one| one.file.clone());
        let mut without = self.project.clone();
        without.sounds.remove(&fresh.id);
        self.audio.remove(&fresh.id);
        self.analysing.remove(&fresh.id);
        // Only the id counter moved on since: nothing else changed.
        let clean = self.past.len() == fresh.undo
            && self.past.last().is_some_and(|last| {
                let mut probe = without.clone();
                probe.next_id = last.next_id;
                *last == probe
            });
        if clean {
            // Nothing else changed since: as if it was never kept, file and all.
            self.project = without;
            self.past.pop();
            self.past_what.truncate(self.past.len());
            if let Some(file) = file {
                let _ = std::fs::remove_file(self.folder.join(file));
            }
        } else {
            // Undo still knows it, so its file stays.
            self.edit("throw away", |project, _| {
                project.sounds.remove(&fresh.id);
            });
        }
        self.touched();
        self.sync();
        self.clamp_row();
        self.say(format!("{name} is thrown away"));
        true
    }

    /// Once a sound is on pad: a fresh one joins the undo step that added it and plays as it
    /// was saved, and one heard on SOUNDS keeps the pitch and speed it was heard at.
    pub(super) fn settle_put(&mut self, id: SoundId) {
        let fresh = self.pending.fresh.filter(|fresh| fresh.id == id);
        let hear = self.pending.hear;
        // A take, or a sound saved as it sounds, was never heard through SOUNDS' knobs.
        let shaped = self.screen == Screen::Sounds
            && hear != (0, 1.0)
            && !fresh.is_some_and(|fresh| fresh.take || fresh.as_is);
        let selection = self.selection;
        self.ready_now = Some(selection.pad);
        if let Some(pad) = selection.pad_mut(&mut self.project)
            && let Some(layer) = pad.layers.first_mut().filter(|one| one.sound == id)
        {
            if fresh.is_some_and(|fresh| fresh.as_is) {
                (layer.normalize, layer.gain) = (false, 1.0);
            }
            if shaped {
                (layer.semitones, layer.speed) = hear;
            }
        }
        if let Some(fresh) = fresh {
            self.pending.fresh = None;
            // One undo takes the new sound back off the pad and out of SOUNDS together.
            if self.past.len() == fresh.undo + 1 {
                self.past.remove(fresh.undo);
                self.past_what.truncate(self.past.len());
            }
        }
        self.sync();
    }

    /// The take waiting for a pad goes on the next empty one: REC or a push again on SAMPLE.
    pub(super) fn keep_take_on_next_pad(&mut self) -> bool {
        let Some(fresh) = self.placing.as_ref().and_then(|one| self.fresh_for(one)) else {
            return false;
        };
        self.placing = None;
        if self.place(fresh.id) {
            self.settle_put(fresh.id);
            self.say(format!("{} is on pad {}", self.name(), self.pad_name()));
        } else {
            self.placing = Some(Placing::Sound(fresh.id));
        }
        true
    }

    /// The pads a sound is on, by name, in the program that plays.
    pub(super) fn pads_of(&self, id: SoundId) -> Vec<String> {
        self.pads()
            .iter()
            .enumerate()
            .filter(|(_, pad)| pad.layers.iter().any(|layer| layer.sound == id))
            .map(|(pad, _)| {
                let bank = char::from(b'A' + (pad / PADS_PER_BANK) as u8);
                format!("{bank}{:02}", pad % PADS_PER_BANK + 1)
            })
            .collect()
    }

    /// ERASE + push, or Remove on the touch screen: a sound on no pad goes at once; one on pads
    /// is asked about first, naming them, and goes on the second push.
    pub(super) fn ask_remove_sound(&mut self, id: SoundId) {
        let pads = self.pads_of(id);
        if pads.is_empty() || self.removing_asked() == Some(id) {
            self.pending.removing = None;
            return self.remove_sound(id);
        }
        self.pending.removing = Some((id, Instant::now()));
        let name = self.project.sounds.get(&id).map_or("It", |one| &one.name);
        self.say(format!(
            "{name} is on {}. Push again to take it off them too. < keeps it",
            pads.join(", ")
        ));
    }

    /// The sound Remove or ERASE + push asked about, while the question stands.
    pub(super) fn removing_asked(&self) -> Option<SoundId> {
        let (id, at) = self.pending.removing?;
        (at.elapsed() < std::time::Duration::from_secs(10)).then_some(id)
    }

    /// Takes a sound out of the project and off every pad. Its file stays, so undo brings it back.
    pub(super) fn remove_sound(&mut self, id: SoundId) {
        let Some(name) = self.project.sounds.get(&id).map(|sound| sound.name.clone()) else {
            return;
        };
        let pads = self.pads_of(id);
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
        self.pending.removing = None;
        self.say(if pads.is_empty() {
            format!("{name} is removed. UNDO brings it back")
        } else {
            format!(
                "{name} is removed, and taken off {}. UNDO brings it back",
                pads.join(", ")
            )
        });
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
        let made = next.is_none();
        let (folder, project) = next.unwrap_or_else(|| {
            let folder = store::free_name(&self.home, "Beat", "");
            let project = fresh(&folder);
            (folder, project)
        });
        // So opening the next one saves nothing back into the thrown-away folder.
        (self.folder, self.project) = (folder.clone(), project.clone());
        self.open_project(folder, project);
        // The last beat thrown away leaves a new, empty one, not the same beat.
        let open = if made {
            "A new, empty beat is open".into()
        } else {
            format!("{} is open", self.project.name)
        };
        self.say(format!(
            "{name} is in the {}. {open}",
            crate::platform::TRASH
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
        let arrived = std::mem::take(&mut self.arrived);
        let name = self.kit_name.take();
        let good = arrived.len();
        let kit = self.keep_together(arrived);
        let them = if good == 1 { "It is" } else { "They are" };
        let mut words = match (good, kit) {
            (0, _) => "None of those files could be read".to_owned(),
            (_, Some(first)) => {
                // What went where, so nobody has to look for the kick: as many names as the
                // hint line holds whole; the pad map (hold SHIFT) names the rest.
                let pads = self.pads();
                let names: Vec<String> = (first..first + good.min(3))
                    .filter_map(|at| {
                        let name = self.project.pad_name(pads.get(at)?)?;
                        Some(format!("{name} on {}", at % PADS_PER_BANK + 1))
                    })
                    .collect();
                let head = format!(
                    "{} bank {}",
                    name.map_or_else(|| "On".to_owned(), |name| format!("{name} on")),
                    char::from(b'A' + (first / PADS_PER_BANK) as u8),
                );
                let unread = if failed > 0 {
                    format!(" ({failed} could not be read)")
                } else {
                    String::new()
                };
                let say = |shown: usize, undo: bool| {
                    let rest = if shown < good {
                        ". SHIFT shows every pad"
                    } else {
                        ""
                    };
                    let undo = if undo { ". UNDO takes them off" } else { "" };
                    let names = if shown == 0 {
                        String::new()
                    } else {
                        format!(": {}", names[..shown].join(", "))
                    };
                    format!("{head}{names}{rest}{undo}{unread}")
                };
                // The most it can say whole: names go first, then UNDO, then every name.
                let tries = [true, false]
                    .into_iter()
                    .flat_map(|undo| (1..=names.len()).rev().map(move |shown| (shown, undo)))
                    .chain([(0, true)]);
                let fits = tries
                    .map(|(shown, undo)| say(shown, undo))
                    .find(|words| crate::screen::fits_said(words));
                fits.unwrap_or_else(|| say(0, false))
            }
            (1, None) => format!("Added 1 sound. {them} in SOUNDS, under Files"),
            (2..=16, None) => format!(
                "Added {good} sounds. No {good} empty pads in a row: they are in SOUNDS, under Files"
            ),
            _ => format!("Added {good} sounds. {them} in SOUNDS, under Files"),
        };
        if failed > 0 && good > 0 && kit.is_none() {
            words += &format!(" ({failed} could not be read)");
        }
        self.say(words);
    }

    /// The sounds of one drop, in as one step of undo, in drum machine order: kick, snare, clap
    /// and on, then the rest A to Z. Two to sixteen go on empty pads too, in that order from the
    /// first, and that bank shows. Gives back the first pad, if so.
    fn keep_together(&mut self, mut arrived: Vec<Added>) -> Option<usize> {
        if arrived.is_empty() {
            return None;
        }
        arrived.sort_by_cached_key(|added| (drum_rank(&added.name), added.name.to_lowercase()));
        let count = arrived.len();
        let kit = (2..=PADS_PER_BANK)
            .contains(&count)
            .then(|| self.kit_pads(count))
            .flatten();
        let mut ids = vec![SoundId(0); count];
        self.edit("add sounds", |project, selection| {
            // They came together: SOUNDS keeps them in this order, kick first.
            for (index, added) in arrived.iter().enumerate() {
                ids[index] = project.add_sound(sound_of(added));
            }
            project.came_together(ids[0], ids[count - 1]);
            let Some(first) = kit else {
                return;
            };
            for (at, id) in (first..).zip(&ids) {
                let pad = new_pad(*id, &project.sounds[id]);
                let here = Selection {
                    pad: at,
                    ..selection
                };
                if let Some(old) = here.pad_mut(project) {
                    *old = pad;
                }
            }
        });
        for (id, added) in ids.iter().zip(&arrived) {
            self.listen(*id, added);
        }
        if self.screen == Screen::Sounds && self.row > 0 {
            self.row += count;
        }
        let first = kit?;
        self.select(first);
        // The pads show where they went, on the touch screen too.
        if self.os.is_some() {
            self.os = Some(crate::screen::os::Tab::Main);
        }
        Some(first)
    }

    /// Writes a new sound into the project and starts finding its tempo and key.
    fn keep_sound(&mut self, added: &Added) -> SoundId {
        let sound = sound_of(added);
        let mut id = SoundId(0);
        self.edit("add", |project, _| id = project.add_sound(sound));
        // SOUNDS lists the newest first: SELECT stays on the row it was on.
        if self.screen == Screen::Sounds && self.row > 0 {
            self.row += 1;
        }
        self.listen(id, added);
        id
    }

    /// A sound just kept: its audio is at hand, and its tempo and key are being found.
    fn listen(&mut self, id: SoundId, added: &Added) {
        self.audio.insert(id, Arc::clone(&added.audio));
        self.analysing.insert(id);
        self.worker.send(Job::Analyse {
            sound: id,
            audio: Arc::clone(&added.audio),
        });
    }

    /// Tempo and key arrive a moment after the sound; they are no step of undo.
    pub(super) fn analysed(&mut self, id: SoundId, bpm: Option<f64>, key: Option<String>) {
        self.analysing.remove(&id);
        let stacks = self.past.iter_mut().chain(self.future.iter_mut());
        for project in stacks.chain([&mut self.project]) {
            if let Some(sound) = project.sounds.get_mut(&id) {
                // A tempo in the name was put there by whoever made the loop: it wins.
                let named = crate::media::tempo::tempo_in_name(&sound.name);
                // A drum hit or a short shot has no key worth naming; it would only mislead.
                let key = key.clone().filter(|_| sound.seconds() >= KEYED);
                (sound.bpm, sound.key) = (named.or(bpm), key);
            }
        }
        self.touched();
    }

    /// The selected pad's name, as A05: the same on every screen.
    pub(super) fn pad_name(&self) -> String {
        Self::label_of(self.selection.pad)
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
        if !self.project.sounds.contains_key(&id) {
            return false;
        }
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
        let layer = first_layer(id, &self.project.sounds[&id]);
        if self.pad().is_some_and(|pad| pad.layers.len() >= MAX_LAYERS) {
            self.say("A pad holds eight layers");
            return;
        }
        // Layers split soft to hard stay split, with room made for the new one at the top. A
        // pad's second layer plays with the first: one that took turns with nothing plays both.
        self.edit_pad("layer", |pad| {
            let was_split = super::pages::split(pad);
            if pad.layers.len() == 1 {
                pad.pick = LayerPick::Velocity;
            }
            pad.layers.push(layer);
            if was_split {
                super::pages::split_evenly(pad);
            }
        });
        let Some(pad) = self.pad() else {
            return;
        };
        let count = pad.layers.len();
        let how = if pad.pick == LayerPick::Cycle {
            format!("The {count} play in turn")
        } else if super::pages::split(pad) {
            "It plays on the hardest hits".to_owned()
        } else if count == 2 {
            "Both play together".to_owned()
        } else {
            format!("All {count} play together")
        };
        self.selection.layer = count - 1;
        self.say(format!("Layer {count} of pad {}. {how}", self.pad_name()));
    }

    /// Puts the sound on the selected pad in place of what it played: its only layer.
    pub(super) fn replace_sound(&mut self, id: SoundId) {
        let layer = first_layer(id, &self.project.sounds[&id]);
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
                if index == 3 {
                    project.came_together(ids[0], id);
                }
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
        // REC or a push again while the last take waits for its pad: it goes on the next empty one.
        if self.keep_take_on_next_pad() {
            return;
        }
        // Plugged in since: read the inputs again. The meter lets go of the input first.
        self.pending.monitor = None;
        if !self.sample_self {
            self.inputs = None;
            self.input_names();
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

    /// Whether SAMPLE shows, on either screen, so its meter should move.
    fn sample_shown(&self) -> bool {
        self.screen == Screen::Sample || self.os == Some(crate::screen::os::Tab::Sample)
    }

    /// Before a take, the meter on SAMPLE moves with the input, so REC GAIN and Start can be
    /// set first. The input is let go of as soon as SAMPLE is left.
    fn follow_monitor(&mut self) {
        if !self.sample_shown() || self.sample_self {
            self.pending.monitor = None;
            return;
        }
        let from = self.input_name.clone();
        if self
            .pending
            .monitor
            .as_ref()
            .is_none_or(|one| one.from != from)
        {
            self.pending.monitor = Some(Monitor {
                input: Input::open(from.as_deref()).ok(),
                from,
                level: 0.0,
            });
        }
        let gain = self.gain_factor();
        let Some(monitor) = &mut self.pending.monitor else {
            return;
        };
        let Some(input) = &mut monitor.input else {
            return;
        };
        let heard = input.take();
        if heard.is_empty() {
            return;
        }
        let loudest = heard.iter().fold(0.0f32, |peak, frame| {
            peak.max(frame[0].abs()).max(frame[1].abs())
        }) * gain;
        let level = loudest.max(monitor.level * 0.8);
        self.changed |= (level - monitor.level).abs() > 0.002;
        monitor.level = level;
    }

    /// The SAMPLE page's meter keeps the screen moving.
    pub(super) fn monitoring(&self) -> bool {
        self.pending
            .monitor
            .as_ref()
            .is_some_and(|one| one.input.is_some())
    }

    /// How loud the input is, 0 to 1: of the take, or before one of the meter. Recording the
    /// device itself, what it plays.
    pub(crate) fn input_level(&self) -> f32 {
        match (&self.take, &self.pending.monitor) {
            (Some(take), _) => take.level,
            _ if self.sample_self => {
                let [left, right] = self.peaks();
                left.max(right)
            }
            (None, Some(monitor)) => monitor.level,
            (None, None) => 0.0,
        }
    }

    /// REC GAIN on the back as a factor: from -24 to +24 dB.
    fn gain_factor(&self) -> f32 {
        10f32.powf(self.gain_db() / 20.0)
    }

    /// REC GAIN in decibels.
    pub(crate) fn gain_db(&self) -> f32 {
        (self.gain - 0.5) * 48.0
    }

    /// REC GAIN turned: its value shows for a moment, like VOLUME.
    pub fn set_gain(&mut self, gain: f32) {
        self.gain = gain.clamp(0.0, 1.0);
        self.popup = Some((super::pages::GAIN, Instant::now()));
        self.changed = true;
    }

    /// While a take runs the banner names it on every page, with how to end it.
    pub(super) fn take_banner(&self) -> Option<(String, String)> {
        let take = self.take.as_ref()?;
        Some(if take.started {
            (
                format!("Sampling: {:.1} s", take.seconds()),
                "STOP, < or RECORD on SAMPLE: stop, then press a pad for it".to_owned(),
            )
        } else {
            (
                "Sampling: listening".to_owned(),
                "It starts with the first sound. < or STOP: cancel".to_owned(),
            )
        })
    }

    /// The light of a take: blinking while it listens, on while it records.
    pub(super) fn take_light(&self) -> Option<f32> {
        let take = self.take.as_ref()?;
        Some(if take.started || super::blink() {
            1.0
        } else {
            0.0
        })
    }

    pub(super) fn follow_take(&mut self) {
        /// Seconds.
        const LONGEST_TAKE: f64 = 30.0 * 60.0;
        if self.take.is_none() {
            return self.follow_monitor();
        }
        let gain = self.gain_factor();
        let Some(take) = &mut self.take else { return };
        let mut new = match &mut take.input {
            Some(input) => {
                // REC GAIN on the back: from -24 to +24 dB.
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
            to: Goes::Take,
        });
    }

    // ---------- projects ----------

    pub(super) fn open_project(&mut self, folder: PathBuf, project: Project) {
        self.save();
        self.send(Command::Silence);
        self.end_pad_modes();
        self.splitting = None;
        self.take = None;
        self.pending = Pending::default();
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
/// The project's record of a file just brought in.
/// Where a drum goes in a kit, by its name: kick first, then snare, clap, rim, closed hat,
/// open hat, toms, cymbals, percussion, and 808s and basses last. Any other name after them.
pub(super) fn drum_rank(name: &str) -> u8 {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    // "Kick2" and "snare01" count as their word too.
    let has = |names: &[&str]| {
        words.iter().any(|word| {
            let bare = word.trim_end_matches(|c: char| c.is_ascii_digit());
            names.contains(word) || names.contains(&bare)
        })
    };
    if has(&["kick", "kik", "kck", "bd", "bassdrum"]) || has(&["bass"]) && has(&["drum"]) {
        0
    } else if has(&["snare", "snr", "sd"]) {
        1
    } else if has(&["clap", "clp", "cp", "claps"]) {
        2
    } else if has(&["rim", "rimshot", "rs", "sidestick", "stick"]) {
        3
    } else if has(&["oh", "openhat", "ohh"]) || has(&["open"]) && has(&["hat", "hh", "hihat"]) {
        5
    } else if has(&["hat", "hh", "ch", "chh", "hihat", "hats", "closedhat"]) {
        4
    } else if has(&["tom", "toms", "floortom"]) {
        6
    } else if has(&["crash", "ride", "cymbal", "cym", "splash", "china"]) {
        7
    } else if has(&[
        "perc",
        "percussion",
        "shaker",
        "shk",
        "tamb",
        "tambourine",
        "cowbell",
        "conga",
        "bongo",
        "clave",
        "block",
    ]) {
        8
    } else if has(&["808", "bass", "sub"]) {
        9
    } else {
        10
    }
}

fn sound_of(added: &Added) -> Sound {
    let seconds = added.audio.frames.len() as f64 / f64::from(added.audio.rate);
    let origin = match added.origin {
        Origin::File if seconds > SONG => Origin::Song,
        origin => origin,
    };
    Sound {
        name: added.name.clone(),
        file: added.file.clone(),
        frames: added.audio.frames.len() as u64,
        rate: added.audio.rate,
        bpm: crate::media::tempo::tempo_in_name(&added.name),
        key: None,
        origin,
    }
}

pub(super) fn new_pad(id: SoundId, sound: &Sound) -> Pad {
    let (color, long) = match sound.origin {
        Origin::Stem { part, .. } => (part_color(part), true),
        Origin::Song => (3, true),
        _ => (color_by_name(&sound.name), sound.seconds() > SONG),
    };
    let layer = first_layer(id, sound);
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

/// A sound as it first plays from a pad: all of it, already sitting where it belongs in a
/// beat, so a hat is not as loud as the kick. Sound gain shows it, and changes it.
pub(super) fn first_layer(id: SoundId, sound: &Sound) -> Layer {
    let mut layer = Layer::whole(id, sound);
    // Parts of a song keep their balance.
    layer.normalize = !matches!(sound.origin, Origin::Stem { .. });
    layer.gain = start_gain(sound);
    layer
}

/// The shortest sound that is named with a musical key, in seconds.
const KEYED: f64 = 2.0;
/// Longer than this a sound is a loop or a phrase, played under the drums.
const PHRASE: f64 = 2.5;
/// A kick or a bass note can ring this long and still be one hit.
const LONG_NOTE: f64 = 6.0;

/// What a sound is in a beat, as far as its name says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// Kicks, 808s and bass: what the beat stands on.
    Low,
    /// Snares, claps and rims.
    Snare,
    /// Closed hats, shakers and tambourines.
    Hat,
    /// Open hats and cymbals, which ring on.
    Cymbal,
    /// Keys, voices, percussion and anything not named.
    Other,
}

/// The words of a name, in small letters: "808_Hat03" holds "808", "hat" and "03".
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut last = None;
    for letter in name.to_lowercase().chars() {
        let kind = match letter {
            _ if letter.is_alphabetic() => Some(true),
            _ if letter.is_numeric() => Some(false),
            _ => None,
        };
        match (kind, words.last_mut()) {
            (Some(_), Some(word)) if kind == last => word.push(letter),
            (Some(_), _) => words.push(letter.to_string()),
            (None, _) => {}
        }
        last = kind;
    }
    words
}

/// What a name says a sound is. Short words count only standing alone, so "That" is no
/// hat and "Bride" no ride; and what a drum is wins over the machine it came from, so
/// an "808 Hat" is a hat.
fn role(name: &str) -> Role {
    let words = words(name);
    let is = |whole: &[&str]| words.iter().any(|word| whole.contains(&word.as_str()));
    let starts = |starts: &[&str]| {
        let mut all = words.iter();
        all.any(|word| starts.iter().any(|start| word.starts_with(start)))
    };
    let open = is(&["open", "op", "oh"]) || starts(&["openhat"]);
    let hat = is(&["hat", "hats", "hh", "ch", "oh"])
        || starts(&["hihat", "openhat", "closedhat", "shaker", "tamb"]);
    if starts(&["cymb", "crash", "splash"]) || is(&["ride", "rides", "china"]) || (hat && open) {
        Role::Cymbal
    } else if hat {
        Role::Hat
    } else if starts(&["snare", "clap", "snap", "rimshot"])
        || is(&["rim", "rims", "sd", "snr", "clp", "cp"])
    {
        Role::Snare
    } else if starts(&["kick", "bass"]) || is(&["808", "bd", "kik", "kck", "sub"]) {
        Role::Low
    } else {
        Role::Other
    }
}

/// How loud a sound starts against the others, as a mixer would set a kit up before the
/// first note: the kick and bass in front, snares just under, hats well under, loops and
/// long sounds behind the drums. A part of a split song keeps the level it had in the song.
fn start_gain(sound: &Sound) -> f32 {
    if matches!(sound.origin, Origin::Stem { .. }) {
        return 1.0;
    }
    let (role, seconds) = (role(&sound.name), sound.seconds());
    let looped = sound.name.to_lowercase().contains("loop");
    let one_hit = match role {
        Role::Low => !looped && seconds <= LONG_NOTE,
        _ => !looped && seconds <= PHRASE && sound.origin != Origin::Song,
    };
    let gain: f32 = match role {
        Role::Low => 1.0,
        Role::Snare => 0.8,
        Role::Hat => 0.4,
        Role::Cymbal => 0.45,
        Role::Other => 0.7,
    };
    // A loop or a long sound sits behind the drums; a long cymbal is no louder for being long.
    if one_hit { gain } else { gain.min(0.56) }
}

/// A brought-in sound's pad colour, from what its name says it is, as the kit is coloured:
/// kicks and bass orange, snares and claps green, hats and cymbals blue, the rest white.
fn color_by_name(name: &str) -> u8 {
    match role(name) {
        Role::Low => 0,
        Role::Snare => 1,
        Role::Hat | Role::Cymbal => 2,
        Role::Other => 3,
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

#[cfg(test)]
mod tests {
    #[test]
    fn drums_line_up_as_on_a_drum_machine() {
        let mut names = [
            "Zap",
            "808 Sub",
            "Crash",
            "Perc 1",
            "Tom Lo",
            "OH",
            "Hat Closed",
            "Rim",
            "CP",
            "SD 2",
            "Kick2",
            "BD",
            "Bass Drum",
            "Open HH",
            "hh_01",
        ];
        names.sort_by_key(|name| (super::drum_rank(name), name.to_lowercase()));
        assert_eq!(
            names,
            [
                "Bass Drum",
                "BD",
                "Kick2",
                "SD 2",
                "CP",
                "Rim",
                "Hat Closed",
                "hh_01",
                "OH",
                "Open HH",
                "Tom Lo",
                "Crash",
                "Perc 1",
                "808 Sub",
                "Zap"
            ]
        );
    }

    use super::*;

    /// A file dropped from the computer plays on the very next tap of the pad it was put on:
    /// its clip is made as it lands, not left to the worker.
    #[test]
    fn a_dropped_file_plays_on_the_next_tap() {
        let home = std::env::temp_dir().join(format!("sampler-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let wake: super::super::worker::Wake = Arc::new(|| {});
        crate::app::test_kit::seed(&home);
        let mut app = App::new(&home, None, 48_000, &wake);
        let frames = (0..24_000).map(|n| [(n as f32 * 0.05).sin(); 2]).collect();
        let audio = Arc::new(crate::media::files::Audio {
            frames,
            rate: 48_000,
        });
        let added = Added {
            to: Goes::Pad,
            origin: Origin::File,
            name: "Hey".into(),
            file: "hey.wav".into(),
            audio,
        };
        app.added(Goes::Pad, Ok(added));
        // The pads show the first bank with room: bank A holds the starter kit.
        let pad = app.bank * crate::app::PADS_PER_BANK + 4;
        assert!(app.kit.0[pad].is_none());
        app.press_pad(4, 100);
        assert!(app.pads()[pad].layers.len() == 1, "the press put it there");
        assert!(app.kit.0[pad].is_some(), "the next tap plays it");
        drop(app);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Brought-in drums are coloured as the kit is, by what their names say.
    #[test]
    fn brought_in_drums_get_the_kits_colours() {
        let colors: Vec<u8> = [
            "Kick",
            "Snare",
            "Closed Hat",
            "Open Hat",
            "Clap",
            "808",
            "Vocal Hey",
        ]
        .iter()
        .map(|name| super::color_by_name(name))
        .collect();
        assert_eq!(colors, [0, 1, 2, 2, 1, 0, 3]);
    }

    fn sound(name: &str, seconds: f64, origin: Origin) -> Sound {
        Sound {
            name: name.into(),
            file: String::new(),
            frames: (seconds * 48_000.0) as u64,
            rate: 48_000,
            bpm: None,
            key: None,
            origin,
        }
    }

    /// A kit lands balanced: the kick and 808 in front, snare and clap just under, hats well
    /// under, a loop behind the drums, and everything else in between.
    #[test]
    fn brought_in_sounds_start_balanced_by_what_they_are() {
        let gain = |name: &str, seconds: f64| {
            super::new_pad(SoundId(1), &sound(name, seconds, Origin::File)).layers[0].gain
        };
        let db = |gain: f32| 20.0 * gain.log10();
        assert_eq!(gain("Kick", 0.4), 1.0);
        assert_eq!(gain("808 long", 4.0), 1.0);
        for backbeat in ["Snare", "Clap", "Rim shot"] {
            assert!(
                (-3.0..=-1.0).contains(&db(gain(backbeat, 0.3))),
                "{backbeat}"
            );
        }
        for hat in ["Closed Hat", "HH 03", "Shaker", "Open Hat", "Crash", "Ride"] {
            assert!((-10.0..=-6.5).contains(&db(gain(hat, 0.3))), "{hat}");
        }
        assert!(gain("Open Hat", 0.4) > gain("Closed Hat", 0.1));
        for behind in [
            ("Soul Loop 90bpm", 10.7),
            ("Guitar", 8.0),
            ("Bass loop", 5.0),
        ] {
            assert!(
                (-6.0..=-4.0).contains(&db(gain(behind.0, behind.1))),
                "{behind:?}"
            );
        }
        assert!((-4.0..=-2.0).contains(&db(gain("Vocal Hey", 0.6))));
    }

    /// A name is read word by word: the drum wins over the machine it came from, short
    /// words only count standing alone, and a long cymbal is no louder than a short one.
    #[test]
    fn names_are_read_word_by_word() {
        let gain = |name: &str, seconds: f64| {
            super::new_pad(SoundId(1), &sound(name, seconds, Origin::File)).layers[0].gain
        };
        for hat in ["808 Hat", "TR808_HH_03", "CH 3", "Hi-Hat closed", "HiHat12"] {
            assert_eq!(gain(hat, 0.1), 0.4, "{hat}");
        }
        for open in ["OH_01", "HiHat_Op", "Open hat", "Crash", "Ride 2", "Cymbal"] {
            assert_eq!(gain(open, 0.5), 0.45, "{open}");
        }
        assert_eq!(gain("Crash long", 2.6), 0.45);
        for low in ["BD 1", "808", "Kick_hard", "Sub", "Bass C2"] {
            assert_eq!(gain(low, 0.5), 1.0, "{low}");
        }
        for backbeat in ["808 Snare", "SD-2", "Clap 808", "Rim"] {
            assert_eq!(gain(backbeat, 0.3), 0.8, "{backbeat}");
        }
        for other in [
            "That vocal",
            "Chat",
            "Bride",
            "Trim",
            "Primo chop",
            "Hhh breath",
        ] {
            assert_eq!(gain(other, 0.6), 0.7, "{other}");
        }
    }

    /// Parts of a split song keep the balance they had in the song.
    #[test]
    fn parts_of_a_song_keep_their_level() {
        let origin = Origin::Stem {
            song: SoundId(1),
            part: Part::Drums,
        };
        let layer = super::first_layer(SoundId(2), &sound("Drums - Loop", 30.0, origin));
        assert!(layer.gain == 1.0 && !layer.normalize);
    }

    /// A drum hit is never named with a musical key, however the analysis heard it.
    #[test]
    fn a_short_hit_gets_no_key() {
        let home = std::env::temp_dir().join(format!("sampler-keyed-{}", std::process::id()));
        let wake: crate::app::worker::Wake = std::sync::Arc::new(|| {});
        crate::app::test_kit::seed(&home);
        let mut app = crate::app::App::new(&home, None, 48_000, &wake);
        let id = app.pads()[0].layers[0].sound;
        app.analysed(id, None, Some("D major".into()));
        assert_eq!(app.project.sounds[&id].key, None);
        let _ = std::fs::remove_dir_all(&home);
    }
}
