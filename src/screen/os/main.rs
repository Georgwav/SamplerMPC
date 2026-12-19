//! The Main tab: the sequence, the selected pad and the sixteen pads.

use super::*;

/// How hard a click on a pad plays it: soft at the bottom, full at the top, as on the device.
pub fn pad_velocity(up: f32) -> u8 {
    (52.0 + up.clamp(0.0, 1.0) * 75.0) as u8
}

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
    // Step back and on through the sequences, or start a new one.
    let new = 52.0;
    ui.button([x, top, 36.0, row], "<", false, Spot::Sequence(-1));
    let name = [x + 42.0, top, w - 42.0 * 2.0 - new - 6.0, row];
    // The name is a field: clicking it lets you type a new one.
    let typed = one.naming.as_ref().map(|typed| format!("{typed}|"));
    if typed.is_some() {
        ui.outline(name, RADIUS.medium, ui.inks.accent, 2.0);
    } else if ui.over(name) {
        ui.fill(name, RADIUS.medium, ui.inks.line);
    }
    ui.text(
        typed.as_deref().unwrap_or(&one.name),
        name[0] + 6.0,
        top + 18.0,
        16.0,
        ui.inks.ink,
        0.0,
        name[2] - 12.0,
    );
    ui.hit(name, Spot::RenameSequence);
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
        [x + w - new - 42.0, top, 36.0, row],
        ">",
        false,
        Spot::Sequence(1),
    );
    ui.button(
        [x + w - new, top, new, row],
        "New",
        false,
        Spot::NewSequence,
    );
    top += row + 8.0;
    // What can be done to this sequence, each key saying it in a word.
    let third = (w - GAP * 2.0) / 3.0;
    let naming = one.naming.is_some();
    let keys = [
        (
            if naming { "Done" } else { "Rename" },
            true,
            Spot::RenameSequence,
        ),
        ("Copy", true, Spot::CopySequence),
        ("Delete", one.count > 1, Spot::DeleteSequence),
    ];
    for (index, (words, enabled, spot)) in keys.into_iter().enumerate() {
        let rect = [x + index as f32 * (third + GAP), top, third, KEY_H.medium];
        if enabled {
            ui.button(rect, words, naming && index == 0, spot);
        } else {
            let faint = mix(ui.inks.line, ui.inks.back, 0.4);
            ui.outline(rect, 12.0, faint, 2.0);
            ui.label(words, rect, 15.0, mix(ui.inks.dim, ui.inks.back, 0.5));
        }
    }
    top += 30.0 + 12.0;
    // Bars and the meter side by side.
    let half = (w - GAP) / 2.0;
    ui.caption("LENGTH", x, top + 10.0, half);
    ui.caption("METER", x + half + GAP, top + 10.0, half);
    top += 18.0;
    ui.button([x, top, 34.0, KEY_H.medium], "-", false, Spot::Bars(-1));
    let bars = match one.bars {
        Some(1) => "1 bar".to_owned(),
        Some(bars) => format!("{bars} bars"),
        None => "Free".to_owned(),
    };
    ui.label(
        &bars,
        [x + 34.0, top, half - 68.0, KEY_H.medium],
        15.0,
        ui.inks.ink,
    );
    ui.button(
        [x + half - 34.0, top, 34.0, KEY_H.medium],
        "+",
        false,
        Spot::Bars(1),
    );
    ui.button(
        [x + half + GAP, top, half, KEY_H.medium],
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
        let rect = [x, top, w - 62.0, KEY_H.medium];
        let ink = ui.face(rect, index == view.track);
        ui.text(&track.name, x + 12.0, top + 23.5, 15.0, ink, 0.0, w * 0.45);
        let hits = format!("{} hits", track.hits);
        ui.text(&hits, x + w - 74.0, top + 23.5, 12.5, ink, 1.0, w * 0.3);
        ui.hit(rect, Spot::Track(index));
        ui.button(
            [x + w - 56.0, top, 56.0, KEY_H.medium],
            "Mute",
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
    if chosen.used {
        // Its sound is changed in Sounds, which opens on this pad.
        ui.key(
            [x + w - 128.0, y - 2.0, 128.0, KEY_H.small],
            "Change sound",
            true,
            Spot::ChangeSound,
        );
    }
    if !chosen.used {
        // An empty pad offers the one thing to do with it.
        let keys = ui.empty_state(
            [x, y + 52.0, w],
            "No sound yet",
            "Choose one, or drop a file on the pad",
        );
        ui.button(
            [x, keys, w, KEY_H.medium],
            "Choose a sound",
            false,
            Spot::Tab(Tab::Sounds),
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
    if top + 54.0 > y + h {
        return;
    }
    // How the pad plays: one of three.
    ui.caption("PLAYS", x, top + 10.0, w);
    top += 18.0;
    let modes = ["Once", "Hold", "Loop"];
    let at = modes
        .iter()
        .position(|mode| *mode == chosen.mode)
        .unwrap_or(0);
    ui.segments(
        [x, top, w, KEY_H.medium],
        &modes,
        at,
        (true, 15.0),
        |index| Some(Spot::Mode(index)),
    );
    top += 36.0 + 12.0;
    // Whether it is heard at all: a switch of its own, not a fourth way to play.
    if top + 54.0 > y + h {
        return;
    }
    ui.caption("HEARD", x, top + 10.0, w);
    top += 18.0;
    let words = if chosen.mute { "Muted" } else { "Mute" };
    let half = (w - 8.0) / 2.0;
    ui.button([x, top, half, KEY_H.medium], words, chosen.mute, Spot::Mute);
    // SHIFT + ERASE on the device, CLEAR PAD: the sound comes off, its hits stay.
    if chosen.used {
        ui.button(
            [x + half + 8.0, top, half, KEY_H.medium],
            "Clear pad",
            false,
            Spot::ClearPad,
        );
    }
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
        let rect = [
            left + bank as f32 * (bank_wide + 5.0),
            y,
            bank_wide,
            KEY_H.medium,
        ];
        ui.bank_key(rect, bank, view);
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
        let color = pad_color(pad.color, ui.inks.light);
        let base = if ui.over(rect) {
            ui.inks.line
        } else {
            ui.inks.tile
        };
        ui.fill(rect, RADIUS.medium, mix(base, color, pad.lit * 0.8));
        // 16 Levels: each pad is filled as far up as it plays hard.
        if let Some(level) = pad.level.filter(|_| pad.used) {
            let tall = ph * level;
            let fill = mix(base, color, 0.22 + pad.lit * 0.5);
            ui.fill(
                [px, py + ph - tall, pw, tall],
                RADIUS.medium.min(tall / 2.0),
                fill,
            );
            if tall > RADIUS.medium * 2.0 && tall < ph - 1.0 {
                ui.fill([px, py + ph - tall, pw, RADIUS.medium], 0.0, fill);
            }
        }
        // What the pad plays, as a small outline across its face: sixteen parts of one loop
        // all carry its name, and each still looks like itself. Quieter on a muted pad.
        if pad.used && pad.level.is_none() && pad.plays.is_none() && !pad.wave.is_empty() {
            let (from, room) = (px + 12.0, pw - 24.0);
            let (middle, reach) = (py + ph * 0.5, (ph * 0.2).min(ph / 2.0 - 34.0).max(4.0));
            let each = room / pad.wave.len() as f32;
            let bar = (each * 0.62).max(1.5);
            let share = if pad.mute { 0.14 } else { 0.42 + pad.lit * 0.3 };
            let ink = mix(base, color, share);
            for (point, peak) in pad.wave.iter().enumerate() {
                let tall = (reach * 2.0 * peak.clamp(0.0, 1.0)).max(2.0);
                let bx = from + point as f32 * each + (each - bar) / 2.0;
                ui.fill([bx, middle - tall / 2.0, bar, tall], bar / 2.0, ink);
            }
        }
        if pad.used && !pad.mute {
            // With Repeat on, the mark says how often a held pad repeats.
            match &view.repeat {
                Some(rate) => {
                    let small = (size * 0.12).clamp(10.0, 12.0);
                    ui.text(
                        rate,
                        px + 10.0,
                        py + 10.0 + small,
                        small,
                        color,
                        0.0,
                        pw * 0.5,
                    );
                }
                None => ui.fill([px + 10.0, py + 10.0, 14.0, 4.0], 2.0, color),
            }
            if pad.level.is_none() {
                velocity_cue(ui, rect, color, pad.lit, view.full);
            }
        }
        // With Notes or Levels on, every pad plays the selected sound: no pad is picked out,
        // and the pad numbers give way to what each one plays.
        let own = pad.plays.is_none();
        if own && view.pad == Some(index) {
            ui.outline(rect, RADIUS.medium, ui.inks.ink, 2.5);
        }
        // The pad's name as the device's screen gives it, A13; the device prints 13 on it.
        let label =
            crate::app::App::label_of(view.bank * crate::project::model::PADS_PER_BANK + index);
        let small = (size * 0.13).clamp(10.0, 13.0);
        if own {
            ui.text(
                &label,
                px + pw - 10.0,
                py + 10.0 + small,
                small,
                ui.inks.dim,
                1.0,
                pw,
            );
        }
        // Waiting for the pad a sound goes on: the empty ones say so, in the accent colour.
        // While COPY, MUTE, SOLO or ERASE has the pads, the ones a press acts on say what it does.
        let asks = (view.placing && !pad.used) || pad.does.is_some();
        if asks {
            ui.fill(rect, RADIUS.medium, mix(base, ui.inks.accent, 0.18));
            ui.outline(rect, RADIUS.medium, ui.inks.accent, 2.5);
        }
        let ink = if pad.used || asks {
            ui.inks.ink
        } else {
            ui.inks.dim
        };
        let name = match (pad.used, pad.mute, &pad.plays) {
            _ if let Some(does) = &pad.does => does.as_str(),
            (false, _, _) if asks => "Put it here",
            (false, _, _) => "Empty",
            (true, true, _) => "Muted",
            (_, _, Some(plays)) => plays.as_str(),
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
            pw - 20.0 - (size * 0.2).clamp(18.0, 24.0),
        );
        // The computer key that plays it, as a small key in the corner, only under the pointer:
        // a "1" always there would read as the pad's number.
        if ui.over(rect)
            && let Some((_, key)) = crate::keys::PADS.get(index)
        {
            let cap = (size * 0.2).clamp(18.0, 24.0);
            let rect = [px + pw - cap - 8.0, py + ph - cap - 8.0, cap, cap];
            ui.outline(rect, RADIUS.small, ui.inks.line, 1.5);
            ui.label(key, rect, cap * 0.55, ui.inks.dim);
        }
        ui.hit(rect, Spot::Pad(index));
    }
}

/// Under the pointer, a pad fills up to where it would be hit and says how hard:
/// higher up plays harder, which the pad now shows instead of a line of help.
/// With Always Hard on, every spot plays full.
fn velocity_cue(ui: &mut Ui, [px, py, pw, ph]: [f32; 4], color: Color, lit: f32, full: bool) {
    let Some((_, at)) = ui.pointer.filter(|_| ui.over([px, py, pw, ph])) else {
        return;
    };
    let up = if full {
        1.0
    } else {
        (1.0 - (at - py) / ph).clamp(0.0, 1.0)
    };
    let at = if full { py } else { at };
    let tall = ph * up;
    if tall > 1.0 {
        let fill = mix(ui.inks.line, color, 0.35 + lit * 0.45);
        let radius = RADIUS.medium.min(tall / 2.0);
        ui.fill([px, py + ph - tall, pw, tall], radius, fill);
        // A level top edge, as a liquid fills: square off the top corners.
        if tall > radius * 2.0 && tall < ph - 1.0 {
            ui.fill([px, py + ph - tall, pw, radius], 0.0, fill);
        }
    }
    ui.fill([px + 8.0, at - 1.0, pw - 16.0, 2.0], 1.0, color);
    let size = (pw * 0.12).clamp(10.0, 13.0);
    // Left, clear of the pad's colour mark at the top and its name at the bottom.
    let label_y = (at - 6.0).min(py + ph - size - 18.0).max(py + size + 20.0);
    ui.text(
        &pad_velocity(up).to_string(),
        px + 10.0,
        label_y,
        size,
        ui.inks.ink,
        0.0,
        pw * 0.5,
    );
}

#[cfg(test)]
mod tests {
    use super::super::tests::view;
    use super::*;

    fn hits(view: &View) -> Vec<Hit> {
        draw(view, (1080, 800), 1.0).1
    }

    #[test]
    fn a_pad_plays_harder_higher_up() {
        assert!(pad_velocity(0.0) < pad_velocity(0.5));
        assert!(pad_velocity(0.5) < pad_velocity(1.0));
        assert_eq!(pad_velocity(1.0), 127);
        assert_eq!(pad_velocity(2.0), 127);
    }

    #[test]
    fn the_velocity_shows_on_the_pad_under_the_pointer() {
        let mut shown = view(Tab::Main);
        let pad = hits(&shown)
            .into_iter()
            .find(|hit| hit.spot == Spot::Pad(0))
            .expect("pad 1 is drawn");
        let [x, y, w, h] = pad.rect;
        let plain = draw(&shown, (1080, 800), 1.0).0;
        shown.pointer = Some((x + w / 2.0, y + h * 0.3));
        let over = draw(&shown, (1080, 800), 1.0).0;
        assert_ne!(plain, over);
    }

    #[test]
    fn an_empty_pad_offers_a_sound() {
        let mut shown = view(Tab::Main);
        assert!(
            !hits(&shown)
                .iter()
                .any(|hit| hit.spot == Spot::Tab(Tab::Sounds) && hit.rect[1] > TOP_BAR)
        );
        shown.chosen.used = false;
        assert!(
            hits(&shown)
                .iter()
                .any(|hit| hit.spot == Spot::Tab(Tab::Sounds) && hit.rect[1] > TOP_BAR)
        );
    }

    #[test]
    fn every_key_says_what_it_does() {
        let hits = hits(&view(Tab::Main));
        for spot in [
            Spot::NewSequence,
            Spot::TrackMute(0),
            Spot::Mute,
            Spot::ClearPad,
            Spot::ChangeSound,
            Spot::Mode(2),
            Spot::Meter,
            Spot::Bars(1),
        ] {
            assert!(hits.iter().any(|hit| hit.spot == spot), "{spot:?}");
        }
    }
}
