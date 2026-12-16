//! The Program tab: every value of the selected pad, on cards, and what dragging them does.

use super::*;
use crate::app::pages::{PAD_PAGES, choice, share_of};
use crate::app::{CHORDS, REPEATS, ROOTS, SCALES, TIMINGS};
use crate::audio::engine::{Arp, Command};
use crate::project::model::PADS;
use crate::screen::os::Card;

const ARPS: [(Arp, &str); 4] = [
    (Arp::Up, "Up"),
    (Arp::Down, "Down"),
    (Arp::UpDown, "Up & down"),
    (Arp::Random, "Random"),
];
const CHORD_NAMES: [&str; 4] = ["Single", "Chord", "Rich", "Power"];

fn choose(name: &str, names: &[&str], at: usize) -> Knob {
    Knob {
        name: name.to_owned(),
        value: names[at.min(names.len() - 1)].to_owned(),
        share: share_of(at, names.len()) as f32,
    }
}

impl App {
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

    /// A press or drag on the Program tab. True if it was one of theirs.
    pub(super) fn program_press(&mut self, hit: Hit, (x, _): (f32, f32), first: bool) -> bool {
        let across = f64::from(hit.across(x));
        match hit.spot {
            Spot::PadBy(by) if first => {
                let pad = (self.selection.pad as i32 + by).rem_euclid(PADS as i32) as usize;
                self.select(pad);
            }
            Spot::Knob { card, index } => self.set_card(card, index, across),
            Spot::PadBy(_) => {}
            _ => return false,
        }
        self.changed = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, find_on};
    use super::*;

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
        let arp = find_on(&mut app, Tab::Program, |spot| {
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
        let key = find_on(&mut app, Tab::Program, |spot| {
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
}
