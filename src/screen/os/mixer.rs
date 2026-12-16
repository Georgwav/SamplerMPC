//! The Mixer tab: a strip for each pad of the bank, and the master effects.

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixStrip {
    pub name: String,
    pub color: u8,
    pub used: bool,
    pub level: f32,
    pub pan: f32,
    pub send: f32,
    pub mute: bool,
    pub solo: bool,
}

pub(super) fn mixer_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let side = (w * 0.24).clamp(200.0, 280.0);
    let left = w - side - GAP * 2.0;
    // Bank keys above the strips.
    let keys = 8.0f32;
    let key_w = ((left - 46.0 - 7.0 * 6.0) / keys).min(44.0);
    for bank in 0..8 {
        let name = char::from(b'A' + bank as u8).to_string();
        ui.button(
            [x + 46.0 + bank as f32 * (key_w + 6.0), y, key_w, 32.0],
            &name,
            view.bank == bank,
            Spot::Bank(bank),
        );
    }
    let top = y + 44.0;
    let count = view.strips.len().max(1) as f32;
    let strip_w = (left - 46.0 - (count - 1.0) * 5.0) / count;
    // Names of the rows, once, at the left.
    let (pan_y, send_y, fader_y) = (top + 34.0, top + 60.0, top + 92.0);
    let buttons_y = y + h - 26.0;
    let fader_h = buttons_y - fader_y - 30.0;
    ui.caption("PAN", x, pan_y + 13.0, 44.0);
    ui.caption("ECHO", x, send_y + 13.0, 44.0);
    ui.caption("LEVEL", x, fader_y + 12.0, 44.0);
    for (index, strip) in view.strips.iter().enumerate() {
        let sx = x + 46.0 + index as f32 * (strip_w + 5.0);
        let chosen = view.pad == Some(index);
        let color = pad_color(strip.color);
        let name_rect = [sx, top, strip_w, 26.0];
        if chosen {
            ui.fill(name_rect, 8.0, ui.inks.ink);
        } else if ui.over(name_rect) {
            ui.fill(name_rect, 8.0, ui.inks.line);
        }
        let ink = if chosen {
            ui.inks.back
        } else if strip.used {
            ui.inks.ink
        } else {
            ui.inks.dim
        };
        ui.label(&(index + 1).to_string(), name_rect, 13.0, ink);
        ui.hit(name_rect, Spot::Strip(index));
        ui.bar(
            [sx + 2.0, pan_y, strip_w - 4.0, 20.0],
            (strip.pan + 1.0) / 2.0,
            dial_color(1),
            true,
            Spot::Pan(index),
        );
        ui.bar(
            [sx + 2.0, send_y, strip_w - 4.0, 20.0],
            strip.send,
            dial_color(2),
            false,
            Spot::Send(index),
        );
        // The fader: a groove filled as high as the level, in the pad's colour.
        let groove = [sx + strip_w / 2.0 - 7.0, fader_y, 14.0, fader_h];
        let fader = [sx, fader_y, strip_w, fader_h];
        ui.fill(groove, 7.0, ui.inks.tile);
        let level = strip.level.clamp(0.0, 1.0);
        let fill = if strip.mute { ui.inks.line } else { color };
        if level > 0.0 {
            ui.fill(
                [
                    groove[0],
                    fader_y + fader_h * (1.0 - level),
                    14.0,
                    fader_h * level,
                ],
                7.0,
                fill,
            );
        }
        let cap_y = fader_y + fader_h * (1.0 - level);
        let cap_w = strip_w.min(34.0);
        ui.fill(
            [sx + (strip_w - cap_w) / 2.0, cap_y - 4.0, cap_w, 8.0],
            4.0,
            ui.inks.ink,
        );
        if ui.over(fader) {
            ui.outline(fader, 8.0, ui.inks.line, 1.5);
        }
        ui.hit(fader, Spot::Fader(index));
        ui.dots(
            &format!("{:.0}", level * 100.0),
            sx + strip_w / 2.0,
            fader_y + fader_h + 22.0,
            14.0,
            ui.inks.dim,
            0.5,
            strip_w,
        );
        let half = (strip_w - 3.0) / 2.0;
        small_key(
            ui,
            [sx, buttons_y, half, 24.0],
            "M",
            strip.mute,
            Spot::StripMute(index),
        );
        small_key(
            ui,
            [sx + half + 3.0, buttons_y, half, 24.0],
            "S",
            strip.solo,
            Spot::StripSolo(index),
        );
    }
    // Tracks and the live effects on everything.
    let rx = x + w - side;
    ui.caption("TRACKS", rx, y + 12.0, side);
    let mut ty = y + 22.0;
    for (index, track) in view.tracks.iter().enumerate().take(3) {
        ui.slide(
            [rx, ty, side - 50.0, 44.0],
            &track.name,
            &format!("{:.0}%", track.level * 100.0),
            track.level,
            index,
            Spot::TrackLevel(index),
        );
        ui.button(
            [rx + side - 42.0, ty + 8.0, 42.0, 32.0],
            "M",
            track.mute,
            Spot::TrackMute(index),
        );
        ty += 52.0;
    }
    ty += 10.0;
    ui.caption("EVERYTHING", rx, ty + 12.0, side);
    ty += 22.0;
    for (index, knob) in view.master.iter().enumerate() {
        if ty + 44.0 > y + h {
            break;
        }
        ui.slide(
            [rx, ty, side, 44.0],
            &knob.name,
            &knob.value,
            knob.share,
            index,
            Spot::Master(index),
        );
        ty += 52.0;
    }
}

/// A key small enough for a mixer strip.
fn small_key(ui: &mut Ui, rect: [f32; 4], words: &str, on: bool, spot: Spot) {
    let ink = if on {
        ui.fill(rect, 7.0, ui.inks.ink);
        ui.inks.back
    } else {
        if ui.over(rect) {
            ui.fill(rect, 7.0, ui.inks.line);
        }
        ui.outline(rect, 7.0, ui.inks.line, 1.5);
        ui.inks.ink
    };
    ui.label(words, rect, 12.0, ink);
    ui.hit(rect, spot);
}
