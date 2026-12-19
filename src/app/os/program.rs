//! The Program tab: every value of the selected pad, on cards, and what clicking and dragging them does.

use super::*;
use crate::app::pages::{PAD_PAGES, choice, share_of, split, split_evenly};
use crate::app::{CHORDS, LevelsOf, REPEATS, ROOTS, SCALES};
use crate::audio::engine::{Arp, Command};
use crate::project::model::{EffectKind, MAX_INSERTS, PADS};
use crate::screen::Dial;
use crate::screen::os::{Card, Control};

const ARPS: [(Arp, &str); 4] = [
    (Arp::Up, "Up"),
    (Arp::Down, "Down"),
    (Arp::UpDown, "Up & down"),
    (Arp::Random, "Random"),
];
const CHORD_NAMES: [&str; 4] = ["Single", "Chord", "Rich", "Power"];
/// How far up or down the pads play with Notes on.
const OCTAVES: [&str; 5] = ["-2", "-1", "0", "+1", "+2"];
const GROUPS: [&str; 9] = ["Off", "1", "2", "3", "4", "5", "6", "7", "8"];
/// When a pad played by hand starts while the sequence plays.
const STARTS: [&str; 2] = ["At once", "On the beat"];
/// What a pad still sounding does when it is hit again.
const AGAIN: [&str; 2] = ["Cuts it", "Rings on"];

/// The Drive card, and where Pitch sits on it: before Fine.
const DRIVE: usize = 3;
const PITCH: usize = 2;

fn choose(name: &str, names: &[&str], at: usize) -> Control {
    let at = at.min(names.len() - 1);
    Control {
        name: name.to_owned(),
        value: names[at].to_owned(),
        share: share_of(at, names.len()) as f32,
        options: names.iter().map(|name| (*name).to_owned()).collect(),
        middle: false,
        live: true,
    }
}

/// The effect a value on the Tone, Drive or Air card sets, if it is one.
fn effect_at(row: usize, index: usize) -> Option<EffectKind> {
    match (row, index) {
        (2, 0) => Some(EffectKind::Filter),
        (2, 1) => Some(EffectKind::Eq),
        (3, 0) => Some(EffectKind::Crunch),
        (3, 1) => Some(EffectKind::Punch),
        (4, 0) => Some(EffectKind::Echo),
        (4, 1) => Some(EffectKind::Chorus),
        (4, 2) => Some(EffectKind::Space),
        _ => None,
    }
}

impl App {
    /// A pad value as the Program tab shows it: picked from its choices,
    /// or dragged, from the middle for those whose middle is nothing.
    fn pad_control(&self, row: usize, index: usize, dial: &Dial, live: bool) -> Control {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let options: Vec<String> = match (row, index) {
            (0, 0) => names(&["Once", "Hold", "Loop"]),
            (0, 1) => names(&GROUPS),
            (0, _) => names(&["Warp", "Vinyl"]),
            (5, 0) => {
                let count = self.pad().map_or(1, |pad| pad.layers.len().max(1));
                (1..=count).map(|at| format!("{at} of {count}")).collect()
            }
            (5, 2) => names(&["By hit", "In turn"]),
            _ => Vec::new(),
        };
        Control {
            name: dial.name.to_owned(),
            value: dial.value.clone(),
            share: dial.share,
            options,
            middle: matches!((row, index), (2, _) | (3, 2)),
            live,
        }
    }

    /// Every value of the selected pad, then the notes and timing every pad shares.
    pub(in crate::app) fn os_cards(&self) -> Vec<Card> {
        let pad = self.pad().cloned().unwrap_or_default();
        let layer = self.selection.layer_of(&self.project);
        let live = layer.is_some();
        let mut cards: Vec<Card> = PAD_PAGES
            .iter()
            .enumerate()
            .map(|(row, (name, _))| Card {
                ranges: Vec::new(),
                range_at: 0,
                name: (*name).to_owned(),
                shared: false,
                controls: self
                    .pad_dials_at(&pad, layer, row)
                    .iter()
                    .enumerate()
                    .map(|(index, dial)| {
                        // Once the pad holds all it can, the effects it lacks rest until one is off.
                        let room = effect_at(row, index).is_none_or(|kind| {
                            pad.inserts.len() < MAX_INSERTS
                                || pad.inserts.iter().any(|one| one.kind == kind)
                        });
                        self.pad_control(row, index, dial, live && room)
                    })
                    .collect(),
                note: if (2..=4).contains(&row) && live {
                    format!("{} of {MAX_INSERTS} effects", pad.inserts.len())
                } else {
                    String::new()
                },
            })
            .collect();
        if let Some(shape) = cards.get_mut(1) {
            let dynamics = pad.dynamics.clamp(0.0, 1.0);
            shape.controls.push(Control {
                name: "Dynamics".into(),
                value: if dynamics < 0.005 {
                    "Off".into()
                } else {
                    format!("{:.0}%", dynamics * 100.0)
                },
                share: dynamics,
                options: Vec::new(),
                middle: false,
                live,
            });
        }
        // The PITCH knob's semitones, right before Fine, so both ways to tune a pad sit together.
        if let Some(drive) = cards.get_mut(DRIVE) {
            let semitones = layer.map_or(0, |layer| layer.semitones);
            drive.controls.insert(
                PITCH,
                Control {
                    name: "Pitch".into(),
                    value: if live {
                        format!("{semitones:+}")
                    } else {
                        "-".into()
                    },
                    share: (f32::from(semitones) + 24.0) / 48.0,
                    options: Vec::new(),
                    middle: true,
                    live,
                },
            );
        }
        if let Some(layers) = cards.get_mut(5) {
            let mut how = choose(
                "Hits",
                &["All play", "By strength"],
                usize::from(split(&pad)),
            );
            how.live = live && pad.layers.len() > 1;
            layers.controls.push(how);
            layers.ranges = pad.layers.iter().map(|layer| layer.velocity).collect();
            layers.range_at = self.selection.layer;
        }
        if let Some(play) = cards.first_mut() {
            let mut start = choose("Start", &STARTS, usize::from(pad.snap));
            start.live = live;
            play.controls.push(start);
            let mut again = choose("Hit again", &AGAIN, usize::from(pad.ring));
            again.live = live;
            play.controls.push(again);
        }
        let scales: Vec<&str> = std::iter::once("Off")
            .chain(SCALES.iter().map(|(name, _)| *name))
            .collect();
        let arps: Vec<&str> = ARPS.iter().map(|(_, name)| *name).collect();
        let arp = ARPS
            .iter()
            .position(|(way, _)| *way == self.arp)
            .unwrap_or(0);
        cards.push(Card {
            note: String::new(),
            ranges: Vec::new(),
            range_at: 0,
            name: "Notes".into(),
            shared: true,
            controls: vec![
                choose("Scale", &scales, self.scale.map_or(0, |scale| scale + 1)),
                choose("Key", &ROOTS, self.root),
                choose("Chords", &CHORD_NAMES, self.chords),
                {
                    // Held notes only take turns while REPEAT is on: the value says so.
                    let mut arpeggio = choose("Arpeggio", &arps, arp);
                    if self.repeat.is_none() {
                        arpeggio.value = format!("{} (REPEAT plays it)", arpeggio.value);
                    }
                    arpeggio
                },
                choose("Octave", &OCTAVES, (self.octave + 2).clamp(0, 4) as usize),
                choose(
                    "Soft to hard",
                    &LevelsOf::ALL.map(LevelsOf::name),
                    LevelsOf::ALL
                        .iter()
                        .position(|of| *of == self.levels_of)
                        .unwrap_or(0),
                ),
            ],
        });
        let repeats: Vec<&str> = std::iter::once("Off")
            .chain(REPEATS.iter().map(|(name, _)| *name))
            .collect();
        cards.push(Card {
            note: String::new(),
            ranges: Vec::new(),
            range_at: 0,
            name: "Timing".into(),
            shared: true,
            controls: vec![
                // Snap and the metronome are not here: they are the whole beat's, on the
                // Grid tab and the top bar, as SNAP and METRONOME are keys of their own.
                choose("Repeat", &repeats, self.repeat.map_or(0, |at| at + 1)),
                choose(
                    "Let go",
                    &["Repeat stops", "Keeps going"],
                    usize::from(self.latch),
                ),
            ],
        });
        cards
    }

    pub(in crate::app) fn set_card(&mut self, card: usize, index: usize, share: f64) {
        if card < PAD_PAGES.len() {
            if self.selection.layer_of(&self.project).is_none() {
                self.say("Put a sound on this pad first, in Sounds");
                return;
            }
            if (card, index) == (1, 3) {
                let dynamics = ((share * 20.0).round() / 20.0) as f32;
                self.edit_pad("dynamics", |pad| pad.dynamics = dynamics);
                return;
            }
            if (card, index) == (5, 3) {
                let soft_to_hard = share > 0.5;
                self.edit_pad("hits", |pad| {
                    if soft_to_hard {
                        split_evenly(pad);
                    } else {
                        pad.layers
                            .iter_mut()
                            .for_each(|layer| layer.velocity = (1, 127));
                    }
                });
                return;
            }
            // Pitch stands where Fine was on the PAD page; Fine is one along.
            if card == DRIVE && index >= PITCH {
                if index == PITCH {
                    let semitones = (share * 48.0 - 24.0).round() as i8;
                    self.edit_layer("pitch", |layer| layer.semitones = semitones);
                } else {
                    self.set_pad_dial_at(card, PITCH, share);
                }
                return;
            }
            if (card, index) == (0, 3) {
                let snap = share > 0.5;
                self.edit_pad("start", |pad| pad.snap = snap);
                return;
            }
            if (card, index) == (0, 4) {
                let ring = share > 0.5;
                self.edit_pad("hit again", |pad| pad.ring = ring);
                return;
            }
            self.set_pad_dial_at(card, index, share);
            return;
        }
        let notes = card == PAD_PAGES.len();
        match (notes, index) {
            (true, 0) => {
                let at = choice(share, SCALES.len() + 1);
                if let Some(scale) = at.checked_sub(1) {
                    self.kept_scale = scale;
                    self.notes_on();
                }
                self.scale = at.checked_sub(1);
            }
            (true, 1) => {
                self.root = choice(share, ROOTS.len());
                self.notes_on();
            }
            (true, 2) => {
                self.chords = choice(share, CHORDS.len());
                if self.chords > 0 {
                    self.notes_on();
                }
            }
            (true, 3) => {
                self.arp = ARPS[choice(share, ARPS.len())].0;
                if self.repeat.is_none() {
                    self.say("Turn Repeat up, or press REPEAT, to hear it");
                }
            }
            (true, 4) => {
                self.octave = choice(share, OCTAVES.len()) as i8 - 2;
                self.notes_on();
            }
            // Choosing what the levels change turns them on, so it is heard at once.
            (true, _) => {
                self.levels_of = LevelsOf::ALL[choice(share, LevelsOf::ALL.len())];
                let off = self.levels_on();
                if !off.is_empty() {
                    self.say(format!("Soft to hard is on{off}"));
                }
            }
            (false, 0) => {
                self.repeat = choice(share, REPEATS.len() + 1).checked_sub(1);
                // Rate Off is REPEAT off: what the latch kept going stops too.
                // The REPEAT key comes back on at the rate last chosen, wherever it was.
                match self.repeat {
                    None => self.set_latch(false),
                    Some(rate) => self.kept_repeat = rate,
                }
                self.send_pattern();
            }
            (false, _) => self.set_latch(share > 0.5),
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
            Spot::Choose { card, index, pick } if first => {
                let count = self
                    .os_cards()
                    .get(card)
                    .and_then(|one| one.controls.get(index))
                    .map_or(1, |control| control.options.len());
                self.set_card(card, index, share_of(pick, count));
            }
            Spot::PadBy(_) | Spot::Choose { .. } => {}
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
        assert_eq!(cards[PAD_PAGES.len()].controls.len(), 6);
        // Play also says when a pad starts and what a second hit does; the rest are
        // the device's three knobs.
        assert_eq!(cards[0].controls.len(), 5);
        assert_eq!(cards[0].controls[4].value, "Cuts it");
        assert!(
            cards[1..]
                .iter()
                .filter(|card| {
                    !["Notes", "Timing", "Layers", "Shape", "Drive"].contains(&card.name.as_str())
                })
                .all(|card| card.controls.len() == 3)
        );
        assert!(cards[..PAD_PAGES.len()].iter().all(|card| !card.shared));
        assert!(cards[PAD_PAGES.len()..].iter().all(|card| card.shared));
        assert_eq!(cards[PAD_PAGES.len()].name, "Notes");
        // Arpeggio steps on to the next way.
        let arp = find_on(&mut app, Tab::Program, |spot| {
            *spot
                == Spot::Choose {
                    card: PAD_PAGES.len(),
                    index: 3,
                    pick: 1,
                }
        });
        app.os_press(arp, super::super::tests::middle(arp));
        assert_eq!(app.arp, Arp::Down);
    }

    #[test]
    fn pitch_sits_before_fine_and_turns_the_pitch_knob_semitones() {
        let mut app = app();
        // The default kit's first pad has a sound.
        app.select(0);
        let names: Vec<String> = app.os_cards()[DRIVE]
            .controls
            .iter()
            .map(|control| control.name.clone())
            .collect();
        assert_eq!(names, ["Crunch", "Punch", "Pitch", "Fine"]);
        let pitch = find_on(&mut app, Tab::Program, |spot| {
            *spot
                == Spot::Knob {
                    card: DRIVE,
                    index: PITCH,
                }
        });
        let [x, _, w, _] = pitch.rect;
        app.os_press(pitch, (x + w * 0.75, super::super::tests::middle(pitch).1));
        let layer = app.selection.layer_of(&app.project).unwrap();
        // Three quarters across is an octave up, the same as on the PITCH knob.
        assert_eq!((layer.semitones, layer.cents), (12, 0));
        assert_eq!(app.os_cards()[DRIVE].controls[PITCH].value, "+12");
        // Fine still sets the cents, one along.
        app.set_card(DRIVE, PITCH + 1, 0.75);
        let layer = app.selection.layer_of(&app.project).unwrap();
        assert_eq!((layer.semitones, layer.cents), (12, 25));
    }

    #[test]
    fn a_choice_is_one_click_and_an_empty_pad_has_nothing_to_set() {
        let mut app = app();
        // Let go: Repeat stops and Keeps going side by side.
        let timing = PAD_PAGES.len() + 1;
        let on = find_on(&mut app, Tab::Program, |spot| {
            *spot
                == Spot::Choose {
                    card: timing,
                    index: 1,
                    pick: 1,
                }
        });
        app.os_press(on, super::super::tests::middle(on));
        assert!(app.latch);
        // Snap and the metronome are the whole beat's: not among one pad's values.
        let names: Vec<String> = app.os_cards()[timing]
            .controls
            .iter()
            .map(|control| control.name.clone())
            .collect();
        assert_eq!(names, ["Repeat", "Let go"]);
        // Nothing on the pad yet: its values can't be set, and Sounds is a click away.
        if app.selection.layer_of(&app.project).is_none() {
            let cards = app.os_cards();
            assert!(cards[0].controls.iter().all(|control| !control.live));
            let sounds = find_on(&mut app, Tab::Program, |spot| {
                *spot == Spot::Tab(Tab::Sounds)
            });
            assert!(sounds.rect[1] > 60.0);
        }
    }

    #[test]
    fn the_key_knob_sets_the_root_and_turns_notes_on() {
        let mut app = app();
        let key = find_on(&mut app, Tab::Program, |spot| {
            *spot
                == Spot::Choose {
                    card: PAD_PAGES.len(),
                    index: 1,
                    pick: 1,
                }
        });
        app.os_press(key, super::super::tests::middle(key));
        assert_eq!(app.root, 1);
        assert_eq!(app.scale, Some(0));
        let cards = app.os_cards();
        assert_eq!(cards[PAD_PAGES.len()].controls[1].value, ROOTS[1]);
    }

    #[test]
    fn choosing_what_16_levels_change_turns_them_on_and_labels_the_pads() {
        let mut app = app();
        let notes = PAD_PAGES.len();
        app.set_card(notes, 5, share_of(2, LevelsOf::ALL.len()));
        assert!(app.levels && app.levels_of == LevelsOf::Filter);
        assert_eq!(app.os_cards()[notes].controls[5].value, "Filter");
        let ((_, _, shape), name, _) = app.levels_of.play(0, 100);
        assert_eq!(name, "Filter 1");
        assert!(shape.filter < 0.1 && shape.length == 1.0);
        let ((_, tune, _), name, _) = LevelsOf::Pitch.play(15, 100);
        assert_eq!((tune, name.as_str()), (7, "+7"));
    }

    #[test]
    fn the_repeat_knob_is_what_repeat_comes_back_with_and_arpeggio_says_it_needs_it() {
        let mut app = app();
        let (notes, timing) = (PAD_PAGES.len(), PAD_PAGES.len() + 1);
        app.set_card(notes, 3, 1.0);
        assert!(
            app.os_cards()[notes].controls[3]
                .value
                .ends_with("(REPEAT plays it)")
        );
        assert!(app.message.as_ref().unwrap().0.contains("REPEAT"));
        // 1/8, the second rate.
        app.set_card(timing, 0, share_of(2, REPEATS.len() + 1));
        assert_eq!(app.repeat, Some(1));
        assert!(!app.os_cards()[notes].controls[3].value.contains("REPEAT"));
        app.press(Key::Repeat);
        assert_eq!(app.repeat, None);
        app.press(Key::Repeat);
        assert_eq!(app.repeat, Some(1));
    }
}
