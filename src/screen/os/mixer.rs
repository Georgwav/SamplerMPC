//! The Mixer tab: a strip for each pad of the bank, and the master effects.

use super::*;
use crate::project::model::ECHO_TIMES;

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
    /// How loud it is right now, 0 silent to 1 full.
    pub meter: f32,
    /// The names of the effects on the pad.
    pub effects: Vec<String>,
}

/// The device's output: its level and how loud each side is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Out {
    pub level: f32,
    /// Left and right, 0 silent to 1 full.
    pub meter: [f32; 2],
    /// It reached the top a moment ago.
    pub clipped: bool,
}

/// Width of the Master strip at the end of the pads'.
const OUT_W: f32 = 60.0;

/// Room at the left for the names of the rows.
const NAMES: f32 = 52.0;

pub(super) fn mixer_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let side = (w * 0.24).clamp(200.0, 280.0);
    let left = w - side - GAP * 2.0;
    // Which bank of sixteen pads the strips show.
    ui.caption("BANK", x, y + 21.0, NAMES);
    let key_w = ((left - NAMES - 7.0 * 6.0) / 8.0).min(44.0);
    for bank in 0..8 {
        ui.bank_key(
            [x + NAMES + bank as f32 * (key_w + 6.0), y, key_w, 32.0],
            bank,
            view,
        );
    }
    let top = y + 44.0;
    let count = view.strips.len().max(1) as f32;
    // The pads' strips, then a gap and the Master strip.
    let strips_w = left - OUT_W - 14.0;
    let strip_w = (strips_w - NAMES - (count - 1.0) * 5.0) / count;
    let soloing = view.strips.iter().any(|strip| strip.solo);
    // Names of the rows, once, at the left, level with what they name.
    let (pan_y, send_y, fx_y, fader_y) = (top + 46.0, top + 72.0, top + 98.0, top + 130.0);
    let keys_y = y + h - 50.0;
    let fader_h = keys_y - fader_y - 30.0;
    ui.caption("PAD", x, top + 22.0, NAMES);
    ui.caption("PAN", x, pan_y + 14.0, NAMES);
    ui.caption("ECHO", x, send_y + 14.0, NAMES);
    ui.caption("EFFECTS", x, fx_y + 15.0, NAMES);
    ui.caption("LEVEL", x, fader_y + 12.0, NAMES);
    for (index, strip) in view.strips.iter().enumerate() {
        let sx = x + NAMES + index as f32 * (strip_w + 5.0);
        // Quiet when it has no sound, is muted, or another pad is soloed.
        let heard = strip.used && !strip.mute && (!soloing || strip.solo);
        header(
            ui,
            strip,
            index,
            view.pad == Some(index),
            [sx, top, strip_w, 36.0],
        );
        let pan = (strip.pan + 1.0) / 2.0;
        bar(
            ui,
            [sx + 2.0, pan_y, strip_w - 4.0, 20.0],
            pan,
            1,
            true,
            Spot::Pan(index),
        );
        bar(
            ui,
            [sx + 2.0, send_y, strip_w - 4.0, 20.0],
            strip.send,
            2,
            false,
            Spot::Send(index),
        );
        effects(
            ui,
            strip,
            [sx, fx_y, strip_w, 22.0],
            Spot::StripEffects(index),
        );
        fader(
            ui,
            strip,
            heard,
            [sx, fader_y, strip_w, fader_h],
            Spot::Fader(index),
        );
        meter(
            ui,
            [sx + strip_w / 2.0 + 10.0, fader_y, 4.0, fader_h],
            strip.meter,
        );
        small_key(
            ui,
            [sx, keys_y, strip_w, 22.0],
            "Mute",
            strip.mute,
            Spot::StripMute(index),
        );
        small_key(
            ui,
            [sx, keys_y + 26.0, strip_w, 22.0],
            "Solo",
            strip.solo,
            Spot::StripSolo(index),
        );
    }
    out_strip(
        ui,
        &view.out,
        [x + left - OUT_W, top, OUT_W, keys_y + 48.0 - top],
        fader_y - top,
    );
    // The sequence's tracks, and the live effects on the whole mix.
    let rx = x + w - side;
    // Rows shrink to fit the height; tracks that still do not fit are counted instead.
    let fixed = 22.0 + 10.0 + 22.0 + 58.0;
    let rows = view.tracks.len() + view.master.len();
    let step = ((h - fixed) / rows.max(1) as f32).clamp(40.0, 52.0);
    let room = ((h - fixed) / step).floor() as usize;
    let shown = view
        .tracks
        .len()
        .min(room.saturating_sub(view.master.len()).max(1));
    let tall = step - 8.0;
    let title = if shown < view.tracks.len() {
        format!("TRACKS  {shown} OF {}", view.tracks.len())
    } else {
        "TRACKS".to_owned()
    };
    ui.caption(&title, rx, y + 12.0, side);
    let mut ty = y + 22.0;
    for (index, track) in view.tracks.iter().enumerate().take(shown) {
        ui.slide(
            [rx, ty, side - 60.0, tall],
            &track.name,
            &format!("{:.0}%", track.level * 100.0),
            track.level,
            index,
            Spot::TrackLevel(index),
        );
        small_key(
            ui,
            [rx + side - 50.0, ty + tall - 22.0, 50.0, 22.0],
            "Mute",
            track.mute,
            Spot::TrackMute(index),
        );
        ty += step;
    }
    ty += 10.0;
    ui.caption("WHOLE MIX", rx, ty + 12.0, side);
    ty += 22.0;
    for (index, knob) in view.master.iter().enumerate() {
        // A knob that plays back recorded moves says so, with a key to clear them.
        let recorded = view.recorded.get(index).copied().unwrap_or(false);
        let (name, wide) = if recorded {
            (format!("{} \u{b7} moves", knob.name), side - 60.0)
        } else {
            (knob.name.clone(), side)
        };
        ui.slide(
            [rx, ty, wide, tall],
            &name,
            &knob.value,
            knob.share,
            index,
            Spot::Master(index),
        );
        if recorded {
            small_key(
                ui,
                [rx + side - 50.0, ty + tall - 22.0, 50.0, 22.0],
                "Clear",
                false,
                Spot::ClearMoves(index),
            );
        }
        ty += step;
    }
    // How far apart the echoes are, for the Echo row of every pad and the Whole Mix echo.
    ui.caption("ECHO TIME", rx, ty + 12.0, side);
    let key_w = (side - 2.0 * 6.0) / ECHO_TIMES.len() as f32;
    for (index, (name, _)) in ECHO_TIMES.iter().enumerate() {
        small_key(
            ui,
            [rx + index as f32 * (key_w + 6.0), ty + 22.0, key_w, 26.0],
            name,
            usize::from(view.echo_time) == index,
            Spot::EchoTime(index as u8),
        );
    }
}

/// A strip's name: its pad's number and the sound on it. Click to pick the pad.
fn header(ui: &mut Ui, strip: &MixStrip, index: usize, chosen: bool, rect: [f32; 4]) {
    let [sx, top, strip_w, _] = rect;
    if chosen {
        ui.fill(rect, RADIUS.small, ui.inks.ink);
    } else if ui.over(rect) {
        ui.fill(rect, RADIUS.small, ui.inks.line);
    }
    let (ink, dim) = if chosen {
        (ui.inks.back, ui.inks.back)
    } else if strip.used {
        (ui.inks.ink, ui.inks.dim)
    } else {
        (ui.inks.dim, ui.inks.dim)
    };
    let middle = sx + strip_w / 2.0;
    ui.text(
        &(index + 1).to_string(),
        middle,
        top + 15.0,
        13.0,
        ink,
        0.5,
        strip_w - 4.0,
    );
    let name = if strip.used {
        strip.name.as_str()
    } else {
        "Empty"
    };
    ui.text(name, middle, top + 30.0, 10.5, dim, 0.5, strip_w - 4.0);
    ui.hit(rect, Spot::Strip(index));
}

/// The fader: a groove filled as high as the level in the pad's colour, a cap to grab, and the number.
fn fader(ui: &mut Ui, strip: &MixStrip, heard: bool, rect: [f32; 4], spot: Spot) {
    let [sx, fader_y, strip_w, fader_h] = rect;
    let over = ui.over(rect);
    if over {
        ui.fill(rect, RADIUS.small, ui.inks.tile);
    }
    let groove = [sx + strip_w / 2.0 - 7.0, fader_y, 14.0, fader_h];
    ui.fill(groove, 7.0, ui.inks.tile);
    let level = strip.level.clamp(0.0, 1.0);
    // Only a strip that is heard fills in; a quiet one keeps just its cap.
    if heard && level > 0.0 {
        let filled = [
            groove[0],
            fader_y + fader_h * (1.0 - level),
            14.0,
            fader_h * level,
        ];
        ui.fill(filled, 7.0, pad_color(strip.color, ui.inks.light));
    }
    // A cap with a grip line across, so it reads as something to slide.
    let cap_y = fader_y + fader_h * (1.0 - level);
    let cap_w = strip_w.min(36.0);
    let cap_h = if over { 16.0 } else { 14.0 };
    let cap_x = sx + (strip_w - cap_w) / 2.0;
    let cap = if heard { ui.inks.ink } else { ui.inks.dim };
    ui.fill(
        [cap_x, cap_y - cap_h / 2.0, cap_w, cap_h],
        RADIUS.small,
        cap,
    );
    ui.fill(
        [cap_x + 6.0, cap_y - 1.0, cap_w - 12.0, 2.0],
        1.0,
        ui.inks.back,
    );
    ui.hit(rect, spot);
    ui.dots(
        &format!("{:.0}", level * 100.0),
        sx + strip_w / 2.0,
        fader_y + fader_h + 22.0,
        14.0,
        cap,
        0.5,
        strip_w,
    );
}

/// What effects a pad has: the one's name, or how many. Click to change them on the Program tab.
fn effects(ui: &mut Ui, strip: &MixStrip, rect: [f32; 4], spot: Spot) {
    if !strip.used {
        return;
    }
    let words = match strip.effects.as_slice() {
        [] => "None".to_owned(),
        [one] => one.clone(),
        all => format!("{} FX", all.len()),
    };
    if ui.over(rect) {
        ui.fill(rect, RADIUS.small, ui.inks.line);
    }
    let ink = if strip.effects.is_empty() {
        ui.inks.dim
    } else {
        ui.inks.ink
    };
    ui.label(&words, rect, 10.0, ink);
    ui.hit(rect, spot);
}

/// How loud something is: a thin bar that rises from the bottom.
fn meter(ui: &mut Ui, [x, y, w, h]: [f32; 4], share: f32) {
    ui.fill([x, y, w, h], w / 2.0, ui.inks.tile);
    let share = share.clamp(0.0, 1.0);
    if share > 0.01 {
        ui.fill(
            [x, y + h * (1.0 - share), w, h * share],
            w / 2.0,
            ui.inks.dim,
        );
    }
}

/// The Master strip: the device's output level, a meter per side, and a light that comes on
/// when the sound hits the top.
fn out_strip(ui: &mut Ui, out: &Out, rect: [f32; 4], fader_from: f32) {
    let [sx, top, strip_w, tall] = rect;
    ui.outline(rect, RADIUS.small, ui.inks.line, 1.5);
    let middle = sx + strip_w / 2.0;
    ui.text(
        "Master",
        middle,
        top + 15.0,
        12.0,
        ui.inks.ink,
        0.5,
        strip_w - 4.0,
    );
    // Lit in the accent while the sound is too loud.
    // Says what it warns of even while it is off.
    let light = [sx + 5.0, top + 22.0, strip_w - 10.0, 14.0];
    if out.clipped {
        ui.fill(light, 7.0, ui.inks.accent);
        ui.label("Too loud", light, 9.0, ui.inks.on_accent);
    } else {
        ui.outline(light, 7.0, ui.inks.line, 1.0);
        ui.label("Too loud", light, 9.0, ui.inks.dim);
    }
    let fader_y = top + fader_from;
    let fader_h = top + tall - 30.0 - fader_y;
    let level = out.level.clamp(0.0, 1.0);
    let area = [sx, fader_y, strip_w, fader_h];
    let over = ui.over(area);
    if over {
        ui.fill(area, RADIUS.small, ui.inks.tile);
    }
    let groove = [middle - 18.0, fader_y, 14.0, fader_h];
    ui.fill(groove, 7.0, ui.inks.tile);
    if level > 0.0 {
        let filled = [
            groove[0],
            fader_y + fader_h * (1.0 - level),
            14.0,
            fader_h * level,
        ];
        ui.fill(filled, 7.0, ui.inks.ink);
    }
    for (side, share) in out.meter.iter().enumerate() {
        meter(
            ui,
            [middle + 4.0 + side as f32 * 7.0, fader_y, 4.0, fader_h],
            *share,
        );
    }
    let cap_y = fader_y + fader_h * (1.0 - level);
    let cap_h = if over { 16.0 } else { 14.0 };
    let cap = [middle - 25.0, cap_y - cap_h / 2.0, 28.0, cap_h];
    ui.fill(cap, RADIUS.small, ui.inks.ink);
    ui.fill(
        [cap[0] + 6.0, cap_y - 1.0, cap[2] - 12.0, 2.0],
        1.0,
        ui.inks.back,
    );
    ui.hit(area, Spot::Volume);
    ui.dots(
        &format!("{:.0}", level * 100.0),
        middle,
        fader_y + fader_h + 22.0,
        14.0,
        ui.inks.ink,
        0.5,
        strip_w,
    );
}

/// A narrow value set by dragging across it, drawn like the larger ones: a line, its colour, a round handle.
/// From the middle when it is a balance, with a mark there.
fn bar(ui: &mut Ui, rect: [f32; 4], share: f32, color: usize, balance: bool, spot: Spot) {
    let [x, y, w, h] = rect;
    let over = ui.over(rect);
    let color = dial_color(color, ui.inks.light);
    let thick = if over { 6.0 } else { 4.0 };
    let middle = y + h / 2.0;
    ui.fill(
        [x, middle - thick / 2.0, w, thick],
        thick / 2.0,
        ui.inks.line,
    );
    if balance {
        ui.fill(
            [x + w / 2.0 - 1.0, middle - 5.0, 2.0, 10.0],
            1.0,
            ui.inks.dim,
        );
    }
    let share = share.clamp(0.0, 1.0);
    let (from, to) = if balance {
        (share.min(0.5), share.max(0.5))
    } else {
        (0.0, share)
    };
    if to > from {
        let line = [x + w * from, middle - thick / 2.0, w * (to - from), thick];
        ui.fill(line, thick / 2.0, color);
    }
    let knob = if over { 7.0 } else { 5.5 };
    let at = x + w * share;
    ui.fill(
        [at - knob, middle - knob, knob * 2.0, knob * 2.0],
        knob,
        color,
    );
    ui.hit(rect, spot);
}

/// A key small enough for a mixer strip: outlined, filled in while on.
fn small_key(ui: &mut Ui, rect: [f32; 4], words: &str, on: bool, spot: Spot) {
    let ink = if on {
        ui.fill(rect, RADIUS.small, ui.inks.ink);
        ui.inks.back
    } else {
        if ui.over(rect) {
            ui.fill(rect, RADIUS.small, ui.inks.line);
        }
        ui.outline(rect, RADIUS.small, ui.inks.line, 1.5);
        ui.inks.ink
    };
    ui.label(words, rect, 11.5, ink);
    ui.hit(rect, spot);
}
