//! The Mixer tab: a strip for each pad of the bank and the master effects, and what their clicks do.

use super::*;
use crate::project::model::Pad;
use crate::screen::os::MixStrip;

impl App {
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
        assert_eq!(app.solo, Some(3));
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
}
