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

/// The effects a pad's Effects cell offers, in the Program tab's order, after None.
pub const EFFECT_NAMES: [&str; 8] = [
    "None",
    "Filter",
    "Tilt",
    "Crunch",
    "Punch",
    "Echo",
    "Chorus",
    "Space (reverb)",
];

/// The list a strip's Effects cell opens over the strips: every effect, a light on those the
/// pad has, and how much of the one picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectPicker {
    /// Which strip of the bank it belongs to.
    pub strip: usize,
    /// The pad's label and sound, as "A03 Snare".
    pub pad: String,
    /// Which of `EFFECT_NAMES` are on: None when the pad has no effect.
    pub on: [bool; 8],
    /// How much of the effect picked, and whether its middle is "nothing"; none without one.
    pub amount: Option<(Knob, bool)>,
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
            [
                x + NAMES + bank as f32 * (key_w + 6.0),
                y,
                key_w,
                KEY_H.medium,
            ],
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
    // Pan and To echo each have their value written under them, as the MIX page shows it.
    let pan_y = top + 44.0;
    let send_y = pan_y + ROW_H + 4.0;
    let fx_y = send_y + ROW_H + 4.0;
    let fader_y = fx_y + 32.0;
    let keys_y = y + h - 50.0;
    let fader_h = keys_y - fader_y - 30.0;
    ui.caption("PAD", x, top + 22.0, NAMES);
    ui.caption("PAN", x, pan_y + 20.0, NAMES);
    ui.caption("TO ECHO", x, send_y + 20.0, NAMES);
    ui.caption("EFFECTS", x, fx_y + 15.0, NAMES);
    ui.caption("LEVEL", x, fader_y + 12.0, NAMES);
    for (index, strip) in view.strips.iter().enumerate() {
        let sx = x + NAMES + index as f32 * (strip_w + 5.0);
        // Quiet when it has no sound, is muted, or another pad is soloed.
        let heard = strip.used && !strip.mute && (!soloing || strip.solo);
        header(
            ui,
            strip,
            (view.bank, index),
            view.pad == Some(index),
            [sx, top, strip_w, KEY_H.medium],
        );
        let pan = (strip.pan + 1.0) / 2.0;
        bar(
            ui,
            [sx + 2.0, pan_y, strip_w - 4.0, ROW_H],
            (pan, &pan_words(strip.pan)),
            1,
            true,
            Spot::Pan(index),
        );
        bar(
            ui,
            [sx + 2.0, send_y, strip_w - 4.0, ROW_H],
            (strip.send, &send_words(strip.send)),
            2,
            false,
            Spot::Send(index),
        );
        effects(
            ui,
            strip,
            [sx, fx_y, strip_w, KEY_H.small],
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
            [sx, keys_y, strip_w, KEY_H.small],
            "Mute",
            strip.mute,
            Spot::StripMute(index),
        );
        small_key(
            ui,
            [sx, keys_y + KEY_H.small + 2.0, strip_w, KEY_H.small],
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
            [rx + side - 50.0, ty + tall - KEY_H.small, 50.0, KEY_H.small],
            "Mute",
            track.mute,
            Spot::TrackMute(index),
        );
        ty += step;
    }
    ty += 10.0;
    ui.caption("MASTER FX", rx, ty + 12.0, side);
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
                [rx + side - 50.0, ty + tall - KEY_H.small, 50.0, KEY_H.small],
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
    if let Some(picker) = &view.fx_picker {
        // Under its strip's Effects cell, kept inside the pads' strips.
        let card_w = 320.0f32.min(strips_w - NAMES);
        let under = x + NAMES + picker.strip as f32 * (strip_w + 5.0);
        let from = under.clamp(x + NAMES, x + left - OUT_W - 14.0 - card_w);
        effect_picker(
            ui,
            picker,
            [from, fx_y + KEY_H.small + 6.0, card_w, keys_y - fx_y - 40.0],
        );
    }
}

/// The effect picker: every effect to tap, then a slider for how much of the one picked.
fn effect_picker(ui: &mut Ui, picker: &EffectPicker, [x, y, w, room]: [f32; 4]) {
    let rows = EFFECT_NAMES.len().div_ceil(2) as f32;
    let tall = (44.0 + rows * (KEY_H.medium + 6.0) + 56.0).min(room);
    let card = [x, y, w, tall];
    ui.fill(card, RADIUS.medium, ui.inks.back);
    ui.outline(card, RADIUS.medium, ui.inks.accent, 2.0);
    ui.hit(card, Spot::EffectCard);
    let inner = w - 24.0;
    let done = [x + w - 12.0 - 64.0, y + 10.0, 64.0, KEY_H.small];
    ui.caption(
        &format!("EFFECT ON {}", picker.pad.to_uppercase()),
        x + 12.0,
        y + 26.0,
        inner - done[2] - 8.0,
    );
    ui.key(done, "Done", true, Spot::EffectDone);
    let half = (inner - 6.0) / 2.0;
    let top = y + 44.0;
    for (index, name) in EFFECT_NAMES.iter().enumerate() {
        let rect = [
            x + 12.0 + (index % 2) as f32 * (half + 6.0),
            top + (index / 2) as f32 * (KEY_H.medium + 6.0),
            half,
            KEY_H.medium,
        ];
        ui.toggle(rect, name, picker.on[index], Spot::EffectPick(index));
    }
    let slider = [
        x + 12.0,
        top + rows * (KEY_H.medium + 6.0) + 2.0,
        inner,
        44.0,
    ];
    match &picker.amount {
        Some((amount, middle)) => ui.slider_line(
            slider,
            (&amount.name, &amount.value),
            amount.share,
            0,
            (*middle, true),
            Spot::EffectAmount,
        ),
        None => ui.slider_line(
            slider,
            ("Amount", "-"),
            0.0,
            0,
            (false, false),
            Spot::EffectAmount,
        ),
    }
}

/// A strip's name: its pad's number and the sound on it. Click to pick the pad.
fn header(
    ui: &mut Ui,
    strip: &MixStrip,
    (bank, index): (usize, usize),
    chosen: bool,
    rect: [f32; 4],
) {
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
        &crate::app::App::label_of(bank * crate::project::model::PADS_PER_BANK + index),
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
    // Only a strip that is heard fills in, as a slim line in the dark groove; a quiet one
    // keeps just its cap.
    if heard && level > 0.0 {
        let filled = [
            groove[0] + 4.0,
            fader_y + fader_h * (1.0 - level),
            6.0,
            fader_h * level,
        ];
        ui.fill(filled, 3.0, pad_color(strip.color, ui.inks.light));
    }
    // A cap wider than the groove, ringed in the screen's dark and with a grip line across,
    // so it stands off any fill and reads as something to slide.
    let cap_y = fader_y + fader_h * (1.0 - level);
    let cap_w = strip_w.min(36.0);
    let cap_h = if over { 22.0 } else { 20.0 };
    let cap_x = sx + (strip_w - cap_w) / 2.0;
    let cap = if heard { ui.inks.ink } else { ui.inks.dim };
    let rect_cap = [cap_x, cap_y - cap_h / 2.0, cap_w, cap_h];
    ui.fill(rect_cap, RADIUS.small, cap);
    ui.outline(rect_cap, RADIUS.small, ui.inks.back, 2.0);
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

/// What effects a pad has: the one's name, or how many. A tap opens the list of them.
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
    // Outlined like the keys under it: a tap opens the effect picker.
    ui.outline(rect, RADIUS.small, ui.inks.line, 1.5);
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

/// The Main volume strip: the device's output level, a meter per side, and a light that comes on
/// when the sound hits the top.
fn out_strip(ui: &mut Ui, out: &Out, rect: [f32; 4], fader_from: f32) {
    let [sx, top, strip_w, tall] = rect;
    ui.outline(rect, RADIUS.small, ui.inks.line, 1.5);
    let middle = sx + strip_w / 2.0;
    ui.text(
        "Main volume",
        middle,
        top + 15.0,
        12.0,
        ui.inks.ink,
        0.5,
        strip_w - 4.0,
    );
    // Lit in the accent only while the sound hits the top; otherwise there is nothing to warn of.
    if out.clipped {
        let light = [sx + 5.0, top + 22.0, strip_w - 10.0, 14.0];
        ui.fill(light, 7.0, ui.inks.accent);
        ui.label("Too loud", light, 9.0, ui.inks.on_accent);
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

/// How tall the Pan and To echo rows are to touch: a fingertip, with the words inside.
const ROW_H: f32 = 44.0;
/// The bar and handle in the top of such a row; its words go under, in the same row.
const BAR_H: f32 = 28.0;

/// A pad's pan in words, as the MIX page writes it.
fn pan_words(pan: f32) -> String {
    match pan {
        _ if pan.abs() < 0.01 => "Mid".into(),
        _ if pan < 0.0 => format!("L {:.0}", -pan * 100.0),
        _ => format!("R {:.0}", pan * 100.0),
    }
}

/// How much of a pad goes to the echo, in words.
fn send_words(send: f32) -> String {
    if send < 0.005 {
        "Off".into()
    } else {
        format!("{:.0}%", send * 100.0)
    }
}

/// A narrow value set by dragging across it, drawn like the larger ones: a line, its colour, a round handle.
/// From the middle when it is a balance, with a mark there. Its value is written small underneath.
fn bar(
    ui: &mut Ui,
    rect: [f32; 4],
    (share, words): (f32, &str),
    color: usize,
    balance: bool,
    spot: Spot,
) {
    let [x, y, w, h] = rect;
    ui.track([x, y, w, BAR_H], share, color, (balance, true), spot);
    ui.text(words, x + w / 2.0, y + h - 4.0, 10.0, ui.inks.dim, 0.5, w);
    // The whole row takes the finger, words and all.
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

#[cfg(test)]
mod tests {
    use super::super::tests::view;
    use super::*;

    /// The pixels of the Mixer drawn with the output this loud.
    fn mixer(clipped: bool) -> Vec<u8> {
        let mut shown = view(Tab::Mixer);
        shown.strips = vec![MixStrip::default(); 16];
        shown.out = Out {
            level: 1.0,
            clipped,
            ..Out::default()
        };
        draw(&shown, (1440, 900), 1.0).0
    }

    #[test]
    fn too_loud_shows_only_while_the_sound_hits_the_top() {
        let (calm, loud) = (mixer(false), mixer(true));
        // Where the warning is drawn when loud, the calm Mixer is one plain colour: nothing there.
        let warning: Vec<&[u8]> = calm
            .chunks(4)
            .zip(loud.chunks(4))
            .filter(|(calm, loud)| calm != loud)
            .map(|(calm, _)| calm)
            .collect();
        assert!(!warning.is_empty());
        assert!(warning.iter().all(|pixel| *pixel == warning[0]));
    }

    #[test]
    fn pan_and_echo_say_their_values_in_words() {
        assert_eq!(pan_words(0.0), "Mid");
        assert_eq!(pan_words(-0.2), "L 20");
        assert_eq!(pan_words(1.0), "R 100");
        assert_eq!(send_words(0.0), "Off");
        assert_eq!(send_words(0.35), "35%");
    }
}
