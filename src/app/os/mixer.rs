//! The Mixer tab: a strip for each pad of the bank and the master effects, and what their clicks do.

use std::time::Instant;

use super::*;
use crate::app::pages::effect_of;
use crate::project::model::{EffectKind, PADS, Pad};
use crate::screen::os::{MixStrip, Out};

/// How fast a meter falls back, in decibels a second.
const FALL: f32 = 26.0;
/// The quietest a meter shows, in decibels.
const FLOOR: f32 = -48.0;
/// How long the Too loud light stays on.
const CLIP_HOLD: f32 = 1.5;
/// Output this close to the top counts as too loud.
const TOP: f32 = 0.97;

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

/// The effects a tap on a strip's Effects cell steps through, in the Program tab's order.
const EFFECT_ORDER: [EffectKind; 7] = [
    EffectKind::Filter,
    EffectKind::Eq,
    EffectKind::Crunch,
    EffectKind::Punch,
    EffectKind::Echo,
    EffectKind::Chorus,
    EffectKind::Space,
];

/// How much of an effect a tap puts on: enough to hear it at once.
fn heard_amount(kind: EffectKind) -> f32 {
    match kind {
        // Low 60: the top taken off.
        EffectKind::Filter => 0.3,
        EffectKind::Eq => 0.65,
        _ => 0.5,
    }
}

/// The effect after this one on the Effects cell; nothing after the last.
fn after(now: Option<EffectKind>) -> Option<EffectKind> {
    match now {
        None => Some(EFFECT_ORDER[0]),
        Some(kind) => EFFECT_ORDER
            .iter()
            .position(|one| *one == kind)
            .and_then(|at| EFFECT_ORDER.get(at + 1))
            .copied(),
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

    /// A tap on the selected pad's Effects cell: none, then each effect in turn, then none again.
    /// A pad with more than one effect keeps them; those change on the Program tab.
    fn next_effect(&mut self) {
        let Some(pad) = self.pad() else {
            return;
        };
        if pad.layers.is_empty() {
            self.say("Put a sound on this pad first, in Sounds");
            return;
        }
        let now = match pad.inserts.as_slice() {
            [] => None,
            [one] => Some(one.kind),
            all => {
                let count = all.len();
                self.say(format!(
                    "This pad has {count} effects. Change them on the Program tab"
                ));
                return;
            }
        };
        let next = after(now);
        // Each tap is its own step of undo.
        self.edit_pad("fx", |pad| {
            pad.inserts = next
                .map(|kind| vec![effect_of(kind, heard_amount(kind))])
                .unwrap_or_default();
        });
        let name = self.pad_name();
        self.say(match next {
            Some(kind) => format!(
                "{} on {name}. Tap again for the next effect",
                effect_name(kind)
            ),
            None => format!("No effect on {name}. Tap again for Filter"),
        });
    }

    pub(super) fn os_master(&self) -> Vec<Knob> {
        self.master_dials().iter().map(knob).collect()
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
                self.toggle_solo(pad);
                self.sync();
            }
            Spot::Strip(index) if first => self.select(at(index)),
            // The effect is picked right here: the tab never changes under the next tap.
            Spot::StripEffects(index) if first => {
                self.select(at(index));
                self.next_effect();
            }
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
            Spot::XyCard => {}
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

    #[test]
    fn a_strip_names_its_effect_and_steps_through_them_in_place() {
        let mut app = app();
        with_sound(&mut app, 2);
        app.edit_pad("fx", |pad| pad.inserts = vec![effect(EffectKind::Chorus)]);
        assert_eq!(app.os_strips()[2].effects, ["Chorus"]);
        let fx = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::StripEffects(2));
        app.select(0);
        app.os_press(fx, middle(fx));
        // The pad is picked and the next effect is on, and the Mixer stays.
        assert_eq!((app.selection.pad, app.os), (2, Some(Tab::Mixer)));
        assert_eq!(app.os_strips()[2].effects, ["Space"]);
        app.os_release(fx);
        app.os_press(fx, middle(fx));
        assert!(app.os_strips()[2].effects.is_empty());
        app.os_release(fx);
        app.os_press(fx, middle(fx));
        assert_eq!(app.os_strips()[2].effects, ["Filter"]);
        // What it put on is heard: the filter is not left in the middle, where it does nothing.
        let filter = &app.pad().unwrap().inserts[0];
        assert!(filter.on && (filter.amount - 0.5).abs() > 0.1);
    }

    #[test]
    fn taps_after_an_effect_cell_never_land_on_another_tab() {
        let mut app = app();
        with_sound(&mut app, 0);
        let fx = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::StripEffects(0));
        app.os_press(fx, middle(fx));
        app.os_release(fx);
        // The next taps go to the whole mix, as aimed, and turn on no pad mode.
        for index in 0..3 {
            let knob = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::Master(index));
            app.os_press(knob, middle(knob));
            app.os_release(knob);
        }
        assert_eq!(app.os, Some(Tab::Mixer));
        assert_eq!((app.scale, app.chords), (None, 0));
        assert!(app.os_view().banner.is_none());
    }

    #[test]
    fn a_pad_with_many_effects_keeps_them_and_says_where_they_change() {
        let mut app = app();
        with_sound(&mut app, 1);
        app.edit_pad("fx", |pad| {
            pad.inserts = [EffectKind::Echo, EffectKind::Space].map(effect).to_vec()
        });
        let fx = find_on(&mut app, Tab::Mixer, |spot| *spot == Spot::StripEffects(1));
        app.os_press(fx, middle(fx));
        assert_eq!(app.os_strips()[1].effects, ["Echo", "Space"]);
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
        assert_eq!(cards[4].note, "4 of 4 effects");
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
