//! The touch screen's Program, Mixer and Sounds tabs: what they show and what their clicks do.

use std::sync::Arc;

use super::pages::{PAD_PAGES, choice, share_of};
use super::{App, CHORDS, REPEATS, ROOTS, SCALES, TIMINGS};
use crate::audio::engine::{Arp, Clip, Command, Frame};
use crate::project::model::{Origin, PADS, PADS_PER_BANK, Pad, SoundId};
use crate::screen::Dial;
use crate::screen::os::{Browser, Card, Hit, Knob, MixStrip, SoundRow, Spot};

/// The folders of the Sounds tab, and which sounds each holds.
const FOLDERS: [&str; 6] = ["All", "Kits", "Songs", "Parts", "Takes", "Files"];
const ARPS: [(Arp, &str); 4] = [
    (Arp::Up, "Up"),
    (Arp::Down, "Down"),
    (Arp::UpDown, "Up & down"),
    (Arp::Random, "Random"),
];
const CHORD_NAMES: [&str; 4] = ["Single", "Chord", "Rich", "Power"];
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

fn knob(dial: &Dial) -> Knob {
    Knob {
        name: dial.name.to_owned(),
        value: dial.value.clone(),
        share: dial.share,
    }
}

fn choose(name: &str, names: &[&str], at: usize) -> Knob {
    Knob {
        name: name.to_owned(),
        value: names[at.min(names.len() - 1)].to_owned(),
        share: share_of(at, names.len()) as f32,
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
pub(super) struct Browse {
    folder: usize,
    from: usize,
    chosen: Option<SoundId>,
    /// Waiting to be read, then heard.
    hear: Option<SoundId>,
}

impl App {
    // ---------- Program ----------

    /// Every value of the selected pad, then the notes and timing every pad shares.
    pub(super) fn os_cards(&self) -> Vec<Card> {
        let pad = self.pad().cloned().unwrap_or_default();
        let layer = self.selection.layer_of(&self.project);
        let mut cards: Vec<Card> = PAD_PAGES
            .iter()
            .enumerate()
            .map(|(row, (name, _))| Card {
                name: (*name).to_owned(),
                knobs: self
                    .pad_dials_at(&pad, layer, row)
                    .iter()
                    .map(knob)
                    .collect(),
            })
            .collect();
        let scales: Vec<&str> = std::iter::once("Off")
            .chain(SCALES.iter().map(|(name, _)| *name))
            .collect();
        let arps: Vec<&str> = ARPS.iter().map(|(_, name)| *name).collect();
        let arp = ARPS
            .iter()
            .position(|(way, _)| *way == self.arp)
            .unwrap_or(0);
        cards.push(Card {
            name: "Notes".into(),
            knobs: vec![
                choose("Scale", &scales, self.scale.map_or(0, |scale| scale + 1)),
                choose("Key", &ROOTS, self.root),
                choose("Chords", &CHORD_NAMES, self.chords),
                choose("Arpeggio", &arps, arp),
            ],
        });
        let repeats: Vec<&str> = std::iter::once("Off")
            .chain(REPEATS.iter().map(|(name, _)| *name))
            .collect();
        let snaps: Vec<&str> = TIMINGS
            .iter()
            .map(|(name, _)| if *name == "as played" { "Off" } else { *name })
            .collect();
        let snap = TIMINGS
            .iter()
            .position(|(_, grid)| *grid == self.grid)
            .unwrap_or(0);
        cards.push(Card {
            name: "Timing".into(),
            knobs: vec![
                choose("Repeat", &repeats, self.repeat.map_or(0, |at| at + 1)),
                choose("Snap", &snaps, snap),
                choose("Metronome", &["Off", "On"], usize::from(self.click)),
            ],
        });
        cards
    }

    fn set_card(&mut self, card: usize, index: usize, share: f64) {
        if card < PAD_PAGES.len() {
            if self.selection.layer_of(&self.project).is_none() {
                self.say("Put a sound on this pad first, in Sounds");
                return;
            }
            self.set_pad_dial_at(card, index, share);
            return;
        }
        let notes = card == PAD_PAGES.len();
        match (notes, index) {
            (true, 0) => {
                let at = choice(share, SCALES.len() + 1);
                self.scale = at.checked_sub(1);
                self.levels = false;
            }
            (true, 1) => {
                self.root = choice(share, ROOTS.len());
                self.scale = self.scale.or(Some(0));
                self.levels = false;
            }
            (true, 2) => {
                self.chords = choice(share, CHORDS.len());
                if self.chords > 0 {
                    self.scale = self.scale.or(Some(0));
                    self.levels = false;
                }
            }
            (true, _) => self.arp = ARPS[choice(share, ARPS.len())].0,
            (false, 0) => {
                self.repeat = choice(share, REPEATS.len() + 1).checked_sub(1);
                self.send_pattern();
            }
            (false, 1) => self.grid = TIMINGS[choice(share, TIMINGS.len())].1,
            (false, _) => {
                self.click = share > 0.5;
                self.send_pattern();
            }
        }
        self.send(Command::Arp(self.arpeggio()));
        self.changed = true;
    }

    // ---------- Mixer ----------

    pub(super) fn os_strips(&self) -> Vec<MixStrip> {
        let first = self.bank * PADS_PER_BANK;
        let pads = self.pads();
        (first..first + PADS_PER_BANK)
            .map(|index| {
                let pad: Pad = pads.get(index).cloned().unwrap_or_default();
                MixStrip {
                    name: pad
                        .layers
                        .first()
                        .and_then(|layer| self.project.sounds.get(&layer.sound))
                        .map_or_else(String::new, |sound| sound.name.clone()),
                    color: pad.color,
                    used: !pad.layers.is_empty(),
                    level: pad.level,
                    pan: pad.pan,
                    send: pad.send,
                    mute: pad.mute,
                    solo: self.solo == Some(index),
                }
            })
            .collect()
    }

    pub(super) fn os_master(&self) -> Vec<Knob> {
        self.master_dials().iter().map(knob).collect()
    }

    // ---------- Sounds ----------

    fn browse_ids(&self) -> Vec<SoundId> {
        self.project
            .sounds
            .iter()
            .rev()
            .filter(|(_, sound)| in_folder(self.browse.folder, sound.origin))
            .map(|(id, _)| *id)
            .collect()
    }

    fn read_sound(&mut self, id: SoundId) {
        if self.audio.contains_key(&id) || !self.reading.insert(id) {
            return;
        }
        if let Some(sound) = self.project.sounds.get(&id) {
            let path = self.folder.join(&sound.file);
            self.worker
                .send(super::worker::Job::Read { sound: id, path });
        }
    }

    /// Plays a sound as it is, from the start, without putting it on a pad.
    pub(super) fn hear_sound(&mut self, id: SoundId) {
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
    pub(super) fn sound_read(&mut self, id: SoundId) {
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
        let chosen = self.browse.chosen;
        let mut browser = Browser {
            folders,
            folder: self.browse.folder,
            rows,
            from: self.browse.from,
            chosen: chosen.and_then(|id| ids.iter().position(|one| *one == id)),
            pad: pad_label(self.selection.pad),
            ..Browser::default()
        };
        let Some(id) = chosen.filter(|id| self.project.sounds.contains_key(id)) else {
            return browser;
        };
        self.read_sound(id);
        browser.peaks = self.outline_of(id, 0, u64::MAX);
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

    // ---------- clicks ----------

    /// A press or drag on one of these tabs. True if it was one of theirs.
    pub(super) fn tab_press(&mut self, hit: Hit, (x, y): (f32, f32), first: bool) -> bool {
        let across = f64::from(hit.across(x));
        let at = |index: usize| self.bank * PADS_PER_BANK + index;
        match hit.spot {
            Spot::PadBy(by) if first => {
                let pad = (self.selection.pad as i32 + by).rem_euclid(PADS as i32) as usize;
                self.select(pad);
            }
            Spot::Knob { card, index } => self.set_card(card, index, across),
            Spot::Fader(index) => {
                self.select(at(index));
                self.set_level(hit.up(y));
            }
            Spot::Pan(index) => {
                self.select(at(index));
                self.set_pan(across);
            }
            Spot::Send(index) => {
                self.select(at(index));
                let send = if across < 0.015 { 0.0 } else { across as f32 };
                self.edit_pad("echo", |pad| pad.send = send);
            }
            Spot::StripMute(index) if first => {
                self.select(at(index));
                self.edit_pad("mute", |pad| pad.mute = !pad.mute);
            }
            Spot::StripSolo(index) if first => {
                let pad = at(index);
                self.solo = (self.solo != Some(pad)).then_some(pad);
                self.sync();
            }
            Spot::Strip(index) if first => self.select(at(index)),
            Spot::TrackLevel(track) => self.edit_sequence("track level", |one| {
                if let Some(track) = one.tracks.get_mut(track) {
                    track.level = across as f32;
                }
            }),
            Spot::Master(index) => self.turn_master(index, across),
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
                if let Some(id) = self.browse.chosen {
                    self.hear_sound(id);
                }
            }
            Spot::Place if first => {
                if let Some(id) = self.browse.chosen
                    && self.place(id)
                {
                    self.say(format!(
                        "{} is on pad {}",
                        self.name(),
                        pad_label(self.selection.pad)
                    ));
                }
            }
            Spot::AddLayer if first => {
                if let Some(id) = self.browse.chosen {
                    self.add_layer(id);
                }
            }
            Spot::Split if first => {
                let Some(id) = self.browse.chosen else {
                    return true;
                };
                if self.splitting.as_ref().is_some_and(|one| one.song == id) {
                    self.cancel_split();
                } else if self.place(id) && self.can_split() == Some(id) {
                    self.start_split(id);
                }
            }
            Spot::PadBy(_)
            | Spot::StripMute(_)
            | Spot::StripSolo(_)
            | Spot::Strip(_)
            | Spot::Folder(_)
            | Spot::Sound(_)
            | Spot::List(_)
            | Spot::Hear
            | Spot::Place
            | Spot::AddLayer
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
    use super::*;
    use crate::screen::os::{Tab, draw};

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "tabs-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        App::new(&home, None, 48_000, &(Arc::new(|| {}) as Arc<_>))
    }

    fn find(app: &mut App, tab: Tab, wanted: impl Fn(&Spot) -> bool) -> Hit {
        app.open_os();
        app.os = Some(tab);
        let (_, hits) = draw(&app.os_view(), (1270, 600), 1.2);
        hits.into_iter()
            .find(|hit| wanted(&hit.spot))
            .expect("the spot is drawn")
    }

    fn middle(hit: Hit) -> (f32, f32) {
        let [x, y, w, h] = hit.rect;
        (x + w / 2.0, y + h / 2.0)
    }

    #[test]
    fn program_shows_every_pad_page_then_notes_and_timing() {
        let mut app = app();
        let cards = app.os_cards();
        assert_eq!(cards.len(), PAD_PAGES.len() + 2);
        let notes = &cards[PAD_PAGES.len()];
        assert_eq!(notes.name, "Notes");
        assert_eq!(notes.knobs.len(), 4);
        assert!(
            cards
                .iter()
                .filter(|card| card.name != "Notes")
                .all(|card| card.knobs.len() == 3)
        );
        let arp = find(&mut app, Tab::Program, |spot| {
            *spot
                == Spot::Knob {
                    card: PAD_PAGES.len(),
                    index: 3,
                }
        });
        let [x, y, w, h] = arp.rect;
        app.os_press(arp, (x + w - 1.0, y + h / 2.0));
        assert_eq!(app.arp, Arp::Random);
    }

    #[test]
    fn the_key_knob_sets_the_root_and_turns_notes_on() {
        let mut app = app();
        let key = find(&mut app, Tab::Program, |spot| {
            *spot
                == Spot::Knob {
                    card: PAD_PAGES.len(),
                    index: 1,
                }
        });
        let [x, y, w, h] = key.rect;
        app.os_press(key, (x + w - 1.0, y + h / 2.0));
        assert_eq!(ROOTS[app.root], "B");
        assert_eq!(app.scale, Some(0));
        let cards = app.os_cards();
        assert_eq!(cards[PAD_PAGES.len()].knobs[1].value, "B");
    }

    #[test]
    fn a_mixer_fader_sets_its_pad_level_from_how_high() {
        let mut app = app();
        let fader = find(&mut app, Tab::Mixer, |spot| *spot == Spot::Fader(3));
        let [x, y, w, h] = fader.rect;
        app.os_press(fader, (x + w / 2.0, y + h * 0.75));
        assert_eq!(app.selection.pad, 3);
        let level = app.pad().map(|pad| pad.level).unwrap();
        assert!((level - 0.25).abs() < 0.02, "{level}");
        let solo = find(&mut app, Tab::Mixer, |spot| *spot == Spot::StripSolo(3));
        app.os_press(solo, middle(solo));
        assert_eq!(app.solo, Some(3));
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
        let row = find(&mut app, Tab::Sounds, |spot| *spot == Spot::Sound(0));
        app.os_press(row, middle(row));
        assert_eq!(app.os_browser().chosen, Some(0));
    }
}
