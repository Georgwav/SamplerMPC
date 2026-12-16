//! The Main tab: the sequence, the selected pad and the sixteen pads.

use super::*;

pub(super) fn main_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    if w >= 860.0 {
        // Wide, as on the device: the sequence, the pads, the pad's values side by side.
        let side = (w * 0.27).clamp(230.0, 320.0);
        sequence_column(ui, view, [x, y, side, h]);
        pad_column(ui, view, [x + w - side, y, side, h]);
        pad_grid(
            ui,
            view,
            [x + side + GAP * 2.0, y, w - side * 2.0 - GAP * 4.0, h],
        );
    } else {
        let side = (w * 0.42).clamp(220.0, 300.0);
        let half = h * 0.55;
        sequence_column(ui, view, [x, y, side, half]);
        pad_column(ui, view, [x, y + half + GAP, side, h - half - GAP]);
        pad_grid(ui, view, [x + side + GAP * 2.0, y, w - side - GAP * 2.0, h]);
    }
}

fn sequence_column(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let one = &view.sequence;
    ui.caption("SEQUENCE", x, y + 12.0, w);
    let row = 40.0;
    let mut top = y + 22.0;
    ui.button([x, top, 36.0, row], "<", false, Spot::Sequence(-1));
    let name = [x + 42.0, top, w - 42.0 * 3.0, row];
    ui.text(
        &one.name,
        name[0] + 6.0,
        top + 18.0,
        16.0,
        ui.inks.ink,
        0.0,
        name[2] - 12.0,
    );
    ui.text(
        &format!("{} of {}", one.index + 1, one.count),
        name[0] + 6.0,
        top + 35.0,
        11.5,
        ui.inks.dim,
        0.0,
        name[2] - 12.0,
    );
    ui.button(
        [x + w - 78.0, top, 36.0, row],
        ">",
        false,
        Spot::Sequence(1),
    );
    ui.button(
        [x + w - 36.0, top, 36.0, row],
        "+",
        false,
        Spot::NewSequence,
    );
    top += row + 14.0;
    // Bars and the meter side by side.
    let half = (w - GAP) / 2.0;
    ui.caption("LENGTH", x, top + 10.0, half);
    ui.caption("METER", x + half + GAP, top + 10.0, half);
    top += 18.0;
    ui.button([x, top, 34.0, 36.0], "-", false, Spot::Bars(-1));
    let bars = match one.bars {
        Some(1) => "1 bar".to_owned(),
        Some(bars) => format!("{bars} bars"),
        None => "Free".to_owned(),
    };
    ui.label(&bars, [x + 34.0, top, half - 68.0, 36.0], 15.0, ui.inks.ink);
    ui.button(
        [x + half - 34.0, top, 34.0, 36.0],
        "+",
        false,
        Spot::Bars(1),
    );
    ui.button(
        [x + half + GAP, top, half, 36.0],
        &format!("{}/{}", one.meter.0, one.meter.1),
        false,
        Spot::Meter,
    );
    top += 36.0 + 12.0;
    if top + 44.0 <= y + h {
        ui.slider(
            [x, top, w, 44.0],
            "Swing",
            &format!("{:.0}%", one.swing * 100.0),
            ((one.swing - 0.5) * 4.0) as f32,
            (Value::Swing, 0),
        );
        top += 44.0 + 14.0;
    }
    if top + 60.0 > y + h {
        return;
    }
    ui.caption("TRACKS", x, top + 10.0, w);
    top += 18.0;
    for (index, track) in view.tracks.iter().enumerate() {
        if top + 36.0 > y + h {
            break;
        }
        let rect = [x, top, w - 52.0, 36.0];
        let ink = ui.face(rect, index == view.track);
        ui.text(&track.name, x + 12.0, top + 23.5, 15.0, ink, 0.0, w * 0.45);
        let hits = format!("{} hits", track.hits);
        ui.text(&hits, x + w - 64.0, top + 23.5, 12.5, ink, 1.0, w * 0.3);
        ui.hit(rect, Spot::Track(index));
        ui.button(
            [x + w - 46.0, top, 46.0, 36.0],
            "M",
            track.mute,
            Spot::TrackMute(index),
        );
        top += 42.0;
    }
}

fn pad_column(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let chosen = &view.chosen;
    ui.caption("PAD", x, y + 12.0, w);
    ui.text(&chosen.label, x, y + 40.0, 15.0, ui.inks.dim, 0.0, 44.0);
    ui.text(
        &chosen.name,
        x + 44.0,
        y + 40.0,
        20.0,
        ui.inks.ink,
        0.0,
        w - 44.0,
    );
    if !chosen.used {
        ui.text(
            "Empty. Drop a sound on it,",
            x,
            y + 72.0,
            14.0,
            ui.inks.dim,
            0.0,
            w,
        );
        ui.text(
            "or add one in Sample edit",
            x,
            y + 92.0,
            14.0,
            ui.inks.dim,
            0.0,
            w,
        );
        return;
    }
    let pan = match chosen.pan {
        pan if pan.abs() < 0.01 => "Mid".to_owned(),
        pan if pan < 0.0 => format!("L{:.0}", -pan * 100.0),
        pan => format!("R{:.0}", pan * 100.0),
    };
    let mut top = y + 56.0;
    for (index, (name, value, share, which)) in [
        (
            "Level",
            format!("{:.0}%", chosen.level * 100.0),
            chosen.level,
            Value::Level,
        ),
        ("Pan", pan, (chosen.pan + 1.0) / 2.0, Value::Pan),
        (
            "Pitch",
            format!("{:+}", chosen.semitones),
            (f32::from(chosen.semitones) + 24.0) / 48.0,
            Value::Pitch,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if top + 44.0 > y + h {
            return;
        }
        ui.slider([x, top, w, 44.0], name, &value, share, (which, index));
        top += 52.0;
    }
    if top + 36.0 > y + h {
        return;
    }
    // How the pad plays, and whether it is heard.
    let third = (w - 62.0 - 12.0) / 3.0;
    for (index, mode) in ["Once", "Hold", "Loop"].into_iter().enumerate() {
        let rect = [x + index as f32 * (third + 6.0), top, third, 36.0];
        ui.button(rect, mode, chosen.mode == mode, Spot::Mode(index));
    }
    ui.button(
        [x + w - 56.0, top, 56.0, 36.0],
        "Mute",
        chosen.mute,
        Spot::Mute,
    );
}

/// The sixteen pads of a bank, with the bank keys above.
fn pad_grid(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let gap = 8.0;
    let room_h = h - 36.0 - GAP;
    let size = ((w - gap * 3.0) / 4.0).min((room_h - gap * 3.0) / 4.0);
    let wide = size * 4.0 + gap * 3.0;
    let left = x + (w - wide) / 2.0;
    let bank_wide = (wide - 7.0 * 5.0) / 8.0;
    for bank in 0..8 {
        let rect = [left + bank as f32 * (bank_wide + 5.0), y, bank_wide, 34.0];
        let name = char::from(b'A' + bank as u8).to_string();
        ui.button(rect, &name, bank == view.bank, Spot::Bank(bank));
    }
    let top = y + 36.0 + GAP;
    for (index, pad) in view.pads.iter().enumerate().take(16) {
        // Pad 1 at the bottom left, as on the device.
        let (column, row) = (index % 4, 3 - index / 4);
        let rect = [
            left + column as f32 * (size + gap),
            top + row as f32 * (size + gap),
            size,
            size,
        ];
        let [px, py, pw, ph] = rect;
        let color = pad_color(pad.color);
        let base = if ui.over(rect) {
            ui.inks.line
        } else {
            ui.inks.tile
        };
        ui.fill(rect, 10.0, mix(base, color, pad.lit * 0.8));
        if pad.used && !pad.mute {
            ui.fill([px + 10.0, py + 10.0, 14.0, 4.0], 2.0, color);
        }
        if view.pad == Some(index) {
            ui.outline(rect, 10.0, ui.inks.ink, 2.5);
        }
        let label = format!("{}{:02}", char::from(b'A' + view.bank as u8), index + 1);
        let small = (size * 0.13).clamp(10.0, 13.0);
        ui.text(
            &label,
            px + pw - 10.0,
            py + 10.0 + small,
            small,
            ui.inks.dim,
            1.0,
            pw,
        );
        let ink = if pad.used { ui.inks.ink } else { ui.inks.dim };
        let name = match (pad.used, pad.mute) {
            (false, _) => "Empty",
            (true, true) => "Muted",
            _ => pad.name.as_str(),
        };
        let size_name = (size * 0.15).clamp(11.0, 15.0);
        ui.text(
            name,
            px + 10.0,
            py + ph - 10.0,
            size_name,
            ink,
            0.0,
            pw - 20.0,
        );
        ui.hit(rect, Spot::Pad(index));
    }
}
