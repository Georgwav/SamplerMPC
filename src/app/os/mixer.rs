//! The Mixer tab: a strip for each pad of the bank and the master effects, and what their clicks do.

use std::time::{Duration, Instant};

use super::*;
use crate::app::pages::effect_of;
use crate::project::model::{EffectKind, PADS, Pad};
use crate::screen::os::{EffectPicker, MixStrip, Out};

/// How fast a meter falls back, in decibels a second.
const FALL: f32 = 26.0;
/// The quietest a meter shows, in decibels.
const FLOOR: f32 = -48.0;
/// How long the Too loud light stays on.
const CLIP_HOLD: f32 = 1.5;
/// Output this close to the top counts as too loud.
const TOP: f32 = 0.97;
/// A second tap on a pan or To echo this soon puts it back.
const TAP_AGAIN: Duration = Duration::from_millis(400);

/// How loud each pad and the output have been lately, falling back like a real meter.
pub struct Meters {
    out: [f32; 2],
    pads: [f32; PADS],
    clipped: Option<Instant>,
    at: Instant,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            out: [0.0; 2],
            pads: [0.0; PADS],
            clipped: None,
            at: Instant::now(),
        }
    }
}

impl Meters {
    /// Something still shows, so the screen keeps drawing.
    pub fn moving(&self) -> bool {
        self.out.iter().chain(&self.pads).any(|x| *x > 0.001)
            || self
                .clipped
                .is_some_and(|at| at.elapsed().as_secs_f32() < CLIP_HOLD)
    }
}

/// An effect by the name its value has on the Program tab.
fn effect_name(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::Filter => "Filter",
        EffectKind::Eq => "Tilt",
        EffectKind::Crunch => "Crunch",
        EffectKind::Punch => "Punch",
        EffectKind::Echo => "Echo",
        EffectKind::Chorus => "Chorus",
        EffectKind::Space => "Space",
    }
}

/// The effects of the Effects cell's picker, in the Program tab's order, after None.
const EFFECT_ORDER: [EffectKind; 7] = [
    EffectKind::Filter,
    EffectKind::Eq,
    EffectKind::Crunch,
    EffectKind::Punch,
    EffectKind::Echo,
    EffectKind::Chorus,
    EffectKind::Space,
];

/// How much of an effect a pick puts on: enough to hear it at once.
fn heard_amount(kind: EffectKind) -> f32 {
    match kind {
        // Low 60: the top taken off.
        EffectKind::Filter => 0.3,
        EffectKind::Eq => 0.65,
        // A room, not a hall: a drum rings for about a second and a half.
        EffectKind::Space => 0.24,
        _ => 0.5,
    }
}

/// Where an effect's amount is on the PAD page and the Program tab: its box and place.
fn place_of(kind: EffectKind) -> (usize, usize) {
    match kind {
        EffectKind::Filter => (2, 0),
        EffectKind::Eq => (2, 1),
        EffectKind::Crunch => (3, 0),
        EffectKind::Punch => (3, 1),
        EffectKind::Echo => (4, 0),
        EffectKind::Chorus => (4, 1),
        EffectKind::Space => (4, 2),
    }
}

/// A sample's height as a share of a meter, in decibels so quiet sounds still show.
fn meter_share(peak: f32) -> f32 {
    if peak <= 0.0 {
        return 0.0;
    }
    ((20.0 * peak.log10() - FLOOR) / -FLOOR).clamp(0.0, 1.0)
}

impl App {
    /// Takes in what the engine heard since the last look.
    fn read_meters(&self) {
        let (out, pads) = self
            .remote
            .as_ref()
            .map_or(([0.0; 2], [0.0; PADS]), |remote| {
                remote.status.take_meters()
            });
        let mut meters = self.meters.borrow_mut();
        let now = Instant::now();
        let fall = 10f32.powf(-(now - meters.at).as_secs_f32() * FALL / 20.0);
        meters.at = now;
        for (shown, heard) in meters.out.iter_mut().zip(out) {
            *shown = (*shown * fall).max(heard);
        }
        for (shown, heard) in meters.pads.iter_mut().zip(pads) {
            *shown = (*shown * fall).max(heard);
        }
        if out.iter().any(|x| *x >= TOP) {
            meters.clipped = Some(now);
        }
    }

    pub(super) fn os_out(&self) -> Out {
        self.read_meters();
        let meters = self.meters.borrow();
        Out {
            level: self.volume,
            meter: meters.out.map(meter_share),
            clipped: meters
                .clipped
                .is_some_and(|at| at.elapsed().as_secs_f32() < CLIP_HOLD),
        }
    }

    pub(super) fn os_strips(&self) -> Vec<MixStrip> {
        let first = self.bank * PADS_PER_BANK;
        let meters = self.meters.borrow();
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
                    solo: self.solo.contains(&index),
                    meter: meter_share(meters.pads[index]),
                    effects: pad
                        .inserts
                        .iter()
                        .filter(|effect| effect.on)
                        .map(|effect| effect_name(effect.kind).to_owned())
                        .collect(),
                }
            })
            .collect()
    }

    /// The Effects cell's picker, while it is open on a pad of the bank shown that has a sound.
    pub(super) fn os_fx_picker(&self) -> Option<EffectPicker> {
        let (index, focus) = self.fx_pick?;
        let strip = index.checked_sub(self.bank * PADS_PER_BANK)?;
        let pad = self.pads().get(index).filter(|_| strip < PADS_PER_BANK)?;
        let layer = pad.layers.first()?;
        let has = |kind: EffectKind| pad.inserts.iter().any(|one| one.kind == kind && one.on);
        let mut on = [false; 8];
        on[0] = pad.inserts.is_empty();
        for (at, kind) in EFFECT_ORDER.iter().enumerate() {
            on[at + 1] = has(*kind);
        }
        // The effect picked, or else the pad's first, so its amount is there at once.
        let shown = focus.or_else(|| pad.inserts.first().map(|one| one.kind));
        let amount = shown.map(|kind| {
            let (row, at) = place_of(kind);
            let dial = &self.pad_dials_at(pad, Some(layer), row)[at];
            let knob = Knob {
                name: format!("{} amount", effect_name(kind)),
                value: dial.value.clone(),
                share: dial.share,
            };
            (knob, matches!(kind, EffectKind::Filter | EffectKind::Eq))
        });
        Some(EffectPicker {
            strip,
            pad: format!("{} {}", Self::label_of(index), self.sound_name_of(pad)),
            on,
            amount,
        })
    }

    /// The sound a pad plays first, by name.
    fn sound_name_of(&self, pad: &Pad) -> String {
        pad.layers
            .first()
            .and_then(|layer| self.project.sounds.get(&layer.sound))
            .map_or_else(String::new, |sound| sound.name.clone())
    }

    /// A tap on a strip's Effects cell: its picker opens over the strips, or shuts if it was open.
    fn open_effects(&mut self, index: usize) {
        self.select(index);
        if self.pad().is_none_or(|pad| pad.layers.is_empty()) {
            self.fx_pick = None;
            self.say("Put a sound on this pad first, in Sounds");
            return;
        }
        let open = self.fx_pick.is_some_and(|(pad, _)| pad == index);
        self.fx_pick = (!open).then_some((index, None));
    }

    /// An effect picked in the picker: 0 takes every effect off. A pad with one effect or none
    /// swaps it for this one; a pad with several keeps them and adds this one.
    fn pick_effect(&mut self, pick: usize) {
        let Some((index, _)) = self.fx_pick else {
            return;
        };
        self.select(index);
        let name = self.pad_name();
        let Some(kind) = pick
            .checked_sub(1)
            .and_then(|at| EFFECT_ORDER.get(at))
            .copied()
        else {
            self.edit_pad("fx", |pad| pad.inserts.clear());
            self.fx_pick = Some((index, None));
            self.say(format!("No effect on {name}"));
            return;
        };
        let inserts = self.pad().map_or(0, |pad| pad.inserts.len());
        let has = self
            .pad()
            .is_some_and(|pad| pad.inserts.iter().any(|one| one.kind == kind));
        if !has {
            if inserts <= 1 {
                self.edit_pad("fx", |pad| {
                    pad.inserts = vec![effect_of(kind, heard_amount(kind))];
                });
            } else {
                let (row, at) = place_of(kind);
                self.set_pad_dial_at(row, at, f64::from(heard_amount(kind)));
                if self
                    .pad()
                    .is_none_or(|pad| pad.inserts.iter().all(|one| one.kind != kind))
                {
                    // Full: set_effect said why.
                    return;
                }
            }
        }
        self.fx_pick = Some((index, Some(kind)));
        self.say(format!(
            "{} on {name}. Drag Amount for more or less",
            effect_name(kind)
        ));
    }

    /// The picker's Amount: the same as the effect's value on the Program tab.
    fn set_effect_amount(&mut self, share: f64) {
        let Some((index, focus)) = self.fx_pick else {
            return;
        };
        let kind = focus.or_else(|| {
            self.pads()
                .get(index)
                .and_then(|pad| pad.inserts.first())
                .map(|one| one.kind)
        });
        let Some(kind) = kind else {
            return;
        };
        if self.selection.pad != index {
            self.select(index);
        }
        let (row, at) = place_of(kind);
        self.set_pad_dial_at(row, at, share);
        self.fx_pick = Some((index, Some(kind)));
    }

    pub(super) fn os_master(&self) -> Vec<Knob> {
        self.master_dials().iter().map(knob).collect()
    }

    /// A strip's pan or To echo: a press holds it and a drag moves it from where it was,
    /// so a tap a little off never moves a neighbour's. A second tap soon after puts it back
    /// to Mid, or the echo to Off.
    fn strip_value(&mut self, hit: Hit, x: f32, first: bool) {
        let (Spot::Pan(index) | Spot::Send(index)) = hit.spot else {
            return;
        };
        let pad = self.bank * PADS_PER_BANK + index;
        let pan = matches!(hit.spot, Spot::Pan(_));
        if first {
            self.select(pad);
            let again = (self.os_tapped.take())
                .is_some_and(|(spot, at)| spot == hit.spot && at.elapsed() < TAP_AGAIN);
            if again {
                self.os_grab = None;
                if pan {
                    self.set_pan(0.5);
                    self.say("Pan back to Mid");
                } else {
                    self.edit_pad("echo", |pad| pad.send = 0.0);
                    self.say("To echo back to Off");
                }
                return;
            }
            self.os_tapped = Some((hit.spot, Instant::now()));
            let now = self.pads().get(pad).map_or(0.0, |one| {
                if pan { (one.pan + 1.0) / 2.0 } else { one.send }
            });
            self.os_grab = Some((now, x));
            return;
        }
        let Some((from, down)) = self.os_grab else {
            return;
        };
        let share = (from + (x - down) / hit.rect[2].max(1.0)).clamp(0.0, 1.0);
        // Moved, it is a drag, not the first of two taps.
        self.os_tapped = None;
        if pan {
            self.set_pan(f64::from(share));
        } else {
            let send = if share < 0.015 { 0.0 } else { share };
            self.edit_pad("echo", |pad| pad.send = send);
        }
    }

    /// A press or drag on the Mixer tab. True if it was one of theirs.
    pub(super) fn mixer_press(&mut self, hit: Hit, (x, y): (f32, f32), first: bool) -> bool {
        let across = f64::from(hit.across(x));
        let at = |index: usize| self.bank * PADS_PER_BANK + index;
        match hit.spot {
            Spot::Fader(index) => {
                self.select(at(index));
                self.set_level(hit.up(y));
            }
            Spot::Pan(_) | Spot::Send(_) => self.strip_value(hit, x, first),
            Spot::StripMute(index) if first => {
                self.select(at(index));
                self.edit_pad("mute", |pad| pad.mute = !pad.mute);
            }
            Spot::StripSolo(index) if first => {
                let pad = at(index);
                self.toggle_solo(pad);
                self.sync();
            }
            Spot::Strip(index) if first => self.select(at(index)),
            // The effect is picked right here: the tab never changes under the next tap.
            Spot::StripEffects(index) if first => self.open_effects(at(index)),
            Spot::EffectPick(pick) if first => self.pick_effect(pick),
            Spot::EffectAmount => self.set_effect_amount(across),
            Spot::EffectDone if first => self.fx_pick = None,
            Spot::TrackLevel(track) => self.edit_sequence("track level", |one| {
                if let Some(track) = one.tracks.get_mut(track) {
                    track.level = across as f32;
                }
            }),
            Spot::Master(index) => self.turn_master(index, across),
            Spot::Volume => self.set_volume(hit.up(y)),
            Spot::ClearMoves(knob) if first => {
                self.edit_sequence("moves", |one| {
                    one.moves.retain(|old| usize::from(old.knob) != knob)
                });
            }
            Spot::EchoTime(time) if first => self.set_echo_time(time),
            // As on the FX pads: held, it moves the effects; let go, they spring back.
            Spot::Xy => {
                if self.xy_from.is_none() {
                    self.xy_from = Some(self.master);
                }
                self.turn_master(0, across);
                self.turn_master(1, f64::from(hit.up(y)));
            }
            Spot::XyOff if first => self.press(Key::Fx),
            Spot::ClearMoves(_) | Spot::EchoTime(_) | Spot::StripEffects(_) | Spot::XyOff => {}
            Spot::EffectPick(_) | Spot::EffectDone | Spot::EffectCard | Spot::XyCard => {}
            Spot::StripMute(_) | Spot::StripSolo(_) | Spot::Strip(_) => {}
            _ => return false,
        }
        self.changed = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, find_on, middle};
    use super::*;
    use crate::screen::os::EFFECT_NAMES;

    #[test]
    fn a_mixer_fader_sets_its_pad_level_from_how_high() {
        let mut app = app();
        let fader = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::Fader(3));
        let [x, y, w, h] = fader.rect;
        app.os_press(fader, (x + w / 2.0, y + h * 0.75));
        assert_eq!(app.selection.pad, 3);
        let level = app.pad().map(|pad| pad.level).unwrap();
        assert!((level - 0.25).abs() < 0.02, "{level}");
        let solo = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::StripSolo(3));
        app.os_press(solo, middle(solo));
        assert!(app.solo.contains(&3));
        // A second pad joins the first rather than taking its place.
        let other = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::StripSolo(5));
        app.os_press(other, middle(other));
        assert_eq!(app.solo.iter().copied().collect::<Vec<_>>(), [3, 5]);
        app.os_press(solo, middle(solo));
        assert_eq!(app.solo.iter().copied().collect::<Vec<_>>(), [5]);
    }

    /// The topmost place on the Mixer, drawn as wide as the tester's screen, that takes `spot`.
    fn row(app: &mut App, spot: Spot) -> Hit {
        app.open_os();
        app.os = Some(Tab::Mixer);
        let (_, hits) = crate::screen::os::draw(&app.os_view(), (1440, 900), 1.0);
        let row = hits.into_iter().rev().find(|hit| hit.spot == spot);
        row.expect("the Mixer shows it")
    }

    #[test]
    fn pan_is_big_enough_to_touch_moves_only_by_dragging_and_two_taps_put_it_back() {
        let mut app = app();
        let (pan, other) = (row(&mut app, Spot::Pan(4)), row(&mut app, Spot::Pan(5)));
        let [x, y, w, h] = pan.rect;
        assert!(h >= 44.0 && w >= 44.0, "{:?}", pan.rect);
        assert!(other.rect[0] >= x + w + 4.0, "a gap to the next strip's");
        // A tap, even off to one side, only picks the strip: no pan moves.
        app.os_press(pan, (x + w * 0.9, y + h / 2.0));
        app.os_release(pan);
        assert_eq!(app.selection.pad, 4);
        assert_eq!(app.pads()[4].pan, 0.0);
        // A drag moves it from where it was, by how far the finger went.
        std::thread::sleep(TAP_AGAIN);
        app.os_press(pan, (x + w / 2.0, y + h / 2.0));
        app.os_drag(pan, (x + w * 0.75, y + h / 2.0), (w * 0.25, 0.0));
        app.os_release(pan);
        let moved = app.pads()[4].pan;
        assert!((moved - 0.5).abs() < 0.02, "{moved}");
        assert_eq!(app.pads()[5].pan, 0.0, "the neighbour stays");
        // Two quick taps: back to Mid.
        app.os_press(pan, middle(pan));
        app.os_release(pan);
        app.os_press(pan, middle(pan));
        app.os_release(pan);
        assert_eq!(app.pads()[4].pan, 0.0);
        assert_eq!(app.os_view().hint, "Pan back to Mid");
    }

    #[test]
    fn two_taps_on_to_echo_turn_it_off() {
        let mut app = app();
        let send = row(&mut app, Spot::Send(2));
        let [x, y, w, h] = send.rect;
        assert!(h >= 44.0);
        app.os_press(send, (x, y + h / 2.0));
        app.os_drag(send, (x + w * 0.6, y + h / 2.0), (w * 0.6, 0.0));
        app.os_release(send);
        assert!(app.pads()[2].send > 0.5);
        // Taps on another strip in between don't count as a second tap.
        std::thread::sleep(TAP_AGAIN);
        app.os_press(send, middle(send));
        app.os_release(send);
        app.os_press(send, middle(send));
        app.os_release(send);
        assert_eq!(app.pads()[2].send, 0.0);
    }

    #[test]
    fn mute_says_what_it_does_so_the_mixer_needs_no_hint() {
        let mut app = app();
        let mute = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::StripMute(2));
        app.os_press(mute, middle(mute));
        assert_eq!(app.selection.pad, 2);
        assert!(app.pad().is_some_and(|pad| pad.mute));
        assert!(app.os_view().hint.is_empty());
    }

    #[test]
    fn the_master_strip_sets_the_output_level_and_lights_when_too_loud() {
        let mut app = app();
        let fader = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::Volume);
        let [x, y, w, h] = fader.rect;
        app.os_press(fader, (x + w / 2.0, y + h * 0.5));
        assert!((app.volume - 0.5).abs() < 0.02, "{}", app.volume);
        assert!(!app.os_view().out.clipped);
        app.meters.borrow_mut().clipped = Some(Instant::now());
        assert!(app.os_view().out.clipped);
    }

    #[test]
    fn meters_read_in_decibels_and_fall_back() {
        assert_eq!(meter_share(0.0), 0.0);
        assert!((meter_share(1.0) - 1.0).abs() < 1e-6);
        assert!((meter_share(10f32.powf(-24.0 / 20.0)) - 0.5).abs() < 1e-3);
        let app = app();
        app.meters.borrow_mut().pads[0] = 1.0;
        app.meters.borrow_mut().at = Instant::now() - std::time::Duration::from_secs(1);
        app.read_meters();
        let left = app.meters.borrow().pads[0];
        assert!(left < 0.1 && left > 0.0, "{left}");
    }

    #[test]
    fn echo_time_is_picked_by_name_and_kept() {
        let mut app = app();
        let tempo = app.sequence().tempo;
        let beat = 60.0 / tempo * 48_000.0;
        assert_eq!(app.echo_time(), (beat * 0.75) as usize);
        let quarter = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::EchoTime(2));
        app.os_press(quarter, middle(quarter));
        assert_eq!(app.project.mix.echo_time, 2);
        assert_eq!(app.echo_time(), beat as usize);
        assert_eq!(app.master.delay, beat as usize);
    }

    #[test]
    fn recorded_moves_show_and_clear_from_the_mixer() {
        use crate::project::model::Move;
        let mut app = app();
        app.edit_sequence("moves", |one| {
            one.moves.push(Move {
                tick: 0,
                knob: 1,
                value: 0.5,
            })
        });
        assert_eq!(app.os_view().recorded, [false, true, false]);
        let clear = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::ClearMoves(1));
        app.os_press(clear, middle(clear));
        assert!(app.sequence().moves.is_empty());
    }

    #[test]
    fn many_tracks_still_leave_room_for_the_whole_mix() {
        let mut app = app();
        app.edit_sequence("tracks", |one| {
            let track = one.tracks[0].clone();
            one.tracks.extend(std::iter::repeat_n(track, 7));
        });
        for wanted in [Spot::Master(2), Spot::EchoTime(0), Spot::TrackLevel(0)] {
            find_on(&mut app, Tab::Mixer, |spot| *spot == wanted);
        }
    }

    fn effect(kind: EffectKind) -> crate::project::model::Effect {
        crate::project::model::Effect {
            kind,
            on: true,
            amount: 0.7,
            mix: 1.0,
            params: [0.0; 3],
        }
    }

    fn with_sound(app: &mut App, pad: usize) {
        use crate::project::model::{Layer, Origin, Sound, SoundId};
        let sound = Sound {
            name: "Kick".into(),
            file: String::new(),
            frames: 100,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: Origin::File,
        };
        let layer = Layer::whole(SoundId(77), &sound);
        app.project.sounds.insert(SoundId(77), sound);
        app.select(pad);
        app.edit_pad("sound", |one| one.layers = vec![layer]);
    }

    /// Presses a spot of the Mixer and lets go.
    fn tap(app: &mut App, wanted: Spot) {
        let hit = find_on(app, Tab::Mixer, |spot| *spot == wanted);
        app.os_press(hit, middle(hit));
        app.os_release(hit);
    }

    #[test]
    fn an_effects_cell_opens_every_effect_and_an_amount_in_place() {
        let mut app = app();
        with_sound(&mut app, 2);
        app.edit_pad("fx", |pad| pad.inserts = vec![effect(EffectKind::Chorus)]);
        assert_eq!(app.os_strips()[2].effects, ["Chorus"]);
        app.select(0);
        tap(&mut app, Spot::StripEffects(2));
        // The pad is picked, the Mixer stays, and the list shows what is on and how much.
        assert_eq!((app.selection.pad, app.os), (2, Some(Tab::Mixer)));
        let picker = app.os_view().fx_picker.unwrap();
        assert_eq!(picker.strip, 2);
        assert_eq!(picker.on.iter().filter(|on| **on).count(), 1);
        assert!(picker.on[6]);
        let (amount, _) = picker.amount.unwrap();
        assert_eq!(
            (amount.name.as_str(), amount.value.as_str()),
            ("Chorus amount", "70%")
        );
        // Every effect is there by name, reverb too, and each is one tap.
        assert!(EFFECT_NAMES[7].contains("reverb"));
        for (at, kind) in EFFECT_ORDER.iter().enumerate() {
            assert!(EFFECT_NAMES[at + 1].starts_with(effect_name(*kind)));
        }
        for pick in 0..EFFECT_NAMES.len() {
            find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::EffectPick(pick));
        }
        // Echo takes Chorus's place, at an amount that is heard.
        tap(&mut app, Spot::EffectPick(5));
        assert_eq!(app.os_strips()[2].effects, ["Echo"]);
        // The amount is the Program tab's Echo, set the same way.
        let amount = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::EffectAmount);
        let [x, _, w, _] = amount.rect;
        app.os_press(amount, (x + w * 0.75, middle(amount).1));
        app.os_release(amount);
        let echo = app.pad().unwrap().inserts[0].clone();
        assert_eq!(echo.kind, EffectKind::Echo);
        assert!((echo.amount - 0.75).abs() < 0.01, "{}", echo.amount);
        let (amount, _) = app.os_view().fx_picker.unwrap().amount.unwrap();
        assert_eq!(amount.value, app.os_cards()[4].controls[0].value);
        // None takes it off; Done shuts the list, and the Mixer is still there.
        tap(&mut app, Spot::EffectPick(0));
        assert!(app.os_strips()[2].effects.is_empty());
        assert!(app.os_view().fx_picker.unwrap().on[0]);
        tap(&mut app, Spot::EffectDone);
        assert!(app.os_view().fx_picker.is_none());
        assert_eq!(app.os, Some(Tab::Mixer));
    }

    #[test]
    fn the_effect_list_shuts_on_a_tap_elsewhere_or_another_tab() {
        let mut app = app();
        with_sound(&mut app, 0);
        tap(&mut app, Spot::StripEffects(0));
        assert!(app.os_view().fx_picker.is_some());
        // The same cell again shuts it.
        tap(&mut app, Spot::StripEffects(0));
        assert!(app.os_view().fx_picker.is_none());
        tap(&mut app, Spot::StripEffects(0));
        tap(&mut app, Spot::Master(0));
        assert!(app.os_view().fx_picker.is_none());
        tap(&mut app, Spot::StripEffects(0));
        tap(&mut app, Spot::Tab(Tab::Grid));
        app.os = Some(Tab::Mixer);
        assert!(app.os_view().fx_picker.is_none());
        // Taps after it go where they are aimed, and turn on no pad mode.
        assert_eq!((app.scale, app.chords), (None, 0));
        assert!(app.os_view().banner.is_none());
    }

    #[test]
    fn a_pad_with_many_effects_keeps_them_and_adds_the_one_picked() {
        let mut app = app();
        with_sound(&mut app, 1);
        app.edit_pad("fx", |pad| {
            pad.inserts = [EffectKind::Echo, EffectKind::Space].map(effect).to_vec()
        });
        tap(&mut app, Spot::StripEffects(1));
        let picker = app.os_view().fx_picker.unwrap();
        assert!(picker.on[5] && picker.on[7] && !picker.on[0]);
        tap(&mut app, Spot::EffectPick(3));
        assert_eq!(app.os_strips()[1].effects, ["Echo", "Space", "Crunch"]);
        let (amount, _) = app.os_view().fx_picker.unwrap().amount.unwrap();
        assert_eq!(amount.name, "Crunch amount");
        assert_eq!(app.os, Some(Tab::Mixer));
    }

    #[test]
    fn a_full_pad_rests_the_effects_it_lacks_and_says_why() {
        let mut app = app();
        with_sound(&mut app, 0);
        use EffectKind::*;
        app.edit_pad("fx", |pad| {
            pad.inserts = [Filter, Crunch, Punch, Echo].map(effect).to_vec()
        });
        let cards = app.os_cards();
        assert_eq!(cards[4].note, "1 on \u{b7} pad full");
        // Echo is on, Chorus and Space are not and there is no room for them.
        let live: Vec<bool> = cards[4].controls.iter().map(|one| one.live).collect();
        assert_eq!(live, [true, false, false]);
        assert!(cards[2].controls[0].live && !cards[2].controls[1].live);
    }

    #[test]
    fn the_fx_pads_show_as_a_square_to_drag_and_close() {
        let mut app = app();
        assert!(app.os_view().xy.is_none());
        app.press(Key::Fx);
        let square = find_on(&mut app, Tab::Main, |spot| *spot == Spot::Xy);
        let [x, y, w, h] = square.rect;
        app.os_press(square, (x + w * 0.25, y + h * 0.25));
        let [filter, echo] = app.os_view().xy.unwrap();
        assert!((filter - 0.25).abs() < 0.02 && (echo - 0.75).abs() < 0.02);
        let done = find_on(&mut app, Tab::Main, |spot| *spot == Spot::XyOff);
        app.os_press(done, middle(done));
        assert!(app.os_view().xy.is_none());
    }

    #[test]
    fn the_fx_square_springs_back_like_the_fx_pads() {
        let mut app = app();
        app.press(Key::Fx);
        let (filter, echo) = (app.master.filter, app.master.echo);
        let square = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::Xy);
        let [x, y, w, h] = square.rect;
        app.os_press(square, (x + w * 0.95, y + h * 0.05));
        assert!(app.master.filter > 0.8 && app.master.echo > 0.8);
        app.os_release(square);
        assert_eq!((app.master.filter, app.master.echo), (filter, echo));
        assert_eq!(app.project.mix.filter, filter);
    }
}
