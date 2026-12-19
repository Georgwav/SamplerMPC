//! The Song tab: the song as a row of parts, each a sequence played some times, and the
//! sequences to add to it. A part's width is how long it plays, so the song reads at a glance.

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongView {
    pub parts: Vec<SongPart>,
    /// The part the keys under the row change.
    pub at: Option<usize>,
    /// The part playing now, and how far through it.
    pub now: Option<(usize, f32)>,
    /// Every sequence, to add: its name, its colour and how long one pass is, in words.
    pub sequences: Vec<(String, u8, String)>,
    /// Every sequence's hits in miniature, in the same order.
    pub patterns: Vec<Miniature>,
    /// The sequence the pads edit, which "+ Copy of" copies.
    pub shown: String,
    /// How long the whole song is, in words.
    pub length: String,
    /// Whether the song is what plays.
    pub playing: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongPart {
    pub name: String,
    /// Which of the sequences it plays.
    pub sequence: usize,
    pub color: u8,
    pub repeats: u32,
    pub seconds: f64,
}

/// A sequence's hits seen from far away, the way the Grid tab lays them out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Miniature {
    /// Sixteenths in one pass, so a hit is drawn no wider than its step.
    pub steps: u32,
    /// A row for each pad that plays, the top pad first as on the Grid tab: its colour and
    /// where each of its hits falls along one pass, 0 to 1, in order.
    pub rows: Vec<(u8, Vec<f32>)>,
}

/// The narrowest one pass of a sequence can be and still show its hits.
const PASS_LEAST: f32 = 36.0;

pub(super) fn song_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let song = &view.song;
    ui.caption("SONG", x, y + 12.0, 120.0);
    let play = [x, y + 22.0, 150.0, KEY_H.medium];
    let (words, spot) = if song.playing {
        ("Stop", Spot::Stop)
    } else {
        ("Play song", Spot::Play)
    };
    // Nothing to play until the song has a part.
    if song.playing || !song.parts.is_empty() {
        ui.button(play, words, song.playing, spot);
    } else {
        ui.off_key(play, words);
    }
    ui.text(
        &song.length,
        x + 166.0,
        y + 22.0 + KEY_H.medium / 2.0 + 5.0,
        14.0,
        ui.inks.dim,
        0.0,
        w - 170.0,
    );
    let row = [
        x,
        y + 22.0 + KEY_H.medium + 16.0,
        w,
        (h * 0.26).clamp(90.0, 150.0),
    ];
    parts(ui, song, row);
    let top = row[1] + row[3] + 14.0;
    // The chosen part's keys. Their room is kept when none is chosen, so the keys that add
    // a sequence never move under a second tap.
    if let Some(at) = song.at.filter(|at| *at < song.parts.len()) {
        part_keys(ui, song, at, [x, top, w]);
    }
    let top = top + 18.0 + KEY_H.medium + 22.0;
    add_keys(ui, song, [x, top, w, y + h - top]);
}

/// The row of parts, as wide as they play; the one chosen is ringed, the one playing has a
/// line where it has got to.
fn parts(ui: &mut Ui, song: &SongView, [x, y, w, h]: [f32; 4]) {
    ui.outline([x, y, w, h], RADIUS.medium, ui.inks.line, 1.5);
    if song.parts.is_empty() {
        // Said the way every empty page says it: what is missing, then how to fill it.
        let middle = y + h / 2.0;
        ui.text(
            "No parts yet",
            x + w / 2.0,
            middle - 2.0,
            20.0,
            ui.inks.ink,
            0.5,
            w,
        );
        ui.text(
            "Tap a sequence below to add it to the end",
            x + w / 2.0,
            middle + 20.0,
            13.0,
            ui.inks.dim,
            0.5,
            w,
        );
        return;
    }
    let inner = [x + 8.0, y + 8.0, w - 16.0, h - 16.0];
    let whole: f64 = song
        .parts
        .iter()
        .map(|part| part.seconds * f64::from(part.repeats))
        .sum::<f64>()
        .max(0.001);
    // Each part at least wide enough to name; the rest shared by how long they play.
    let least = 64.0f32.min(inner[2] / song.parts.len() as f32);
    let spare = (inner[2] - least * song.parts.len() as f32).max(0.0);
    let mut left = inner[0];
    for (index, part) in song.parts.iter().enumerate() {
        let share = (part.seconds * f64::from(part.repeats) / whole) as f32;
        let wide = least + spare * share;
        let rect = [left + 2.0, inner[1], wide - 4.0, inner[3]];
        let color = pad_color(part.color, ui.inks.light);
        let chosen = song.at == Some(index);
        let tint = mix(ui.inks.back, color, 0.35);
        ui.fill(rect, RADIUS.medium, tint);
        // Its hits and the line where it has got to share this stretch, clear of the corners.
        let lane = [rect[0] + 8.0, rect[2] - 16.0];
        let pass = lane[1] / part.repeats as f32;
        // A thin line between each time round.
        for time in 1..part.repeats {
            let tx = lane[0] + pass * time as f32;
            ui.fill(
                [tx - 0.75, rect[1] + 30.0, 1.5, rect[3] - 38.0],
                0.75,
                color,
            );
        }
        // What it plays, drawn small, each time round.
        let room = [rect[1] + 30.0, rect[3] - 56.0];
        if let Some(pattern) = song.patterns.get(part.sequence) {
            if pattern.rows.is_empty() {
                if rect[2] >= 96.0 {
                    ui.text(
                        "No hits yet",
                        rect[0] + rect[2] / 2.0,
                        room[0] + room[1] / 2.0 + 4.0,
                        12.0,
                        mix(tint, ui.inks.ink, 0.5),
                        0.5,
                        rect[2] - 16.0,
                    );
                }
            } else if pass >= PASS_LEAST {
                for time in 0..part.repeats {
                    let from = lane[0] + pass * time as f32;
                    miniature(
                        ui,
                        pattern,
                        [from + 2.0, room[0], pass - 4.0, room[1]],
                        tint,
                    );
                }
            }
        }
        if chosen {
            ui.outline(rect, RADIUS.medium, ui.inks.ink, 2.5);
        } else if ui.over(rect) {
            ui.outline(rect, 10.0, color, 1.5);
        }
        ui.text(
            &part.name,
            rect[0] + 10.0,
            rect[1] + 20.0,
            14.0,
            ui.inks.ink,
            0.0,
            rect[2] - 16.0,
        );
        ui.text(
            &format!("{}x", part.repeats),
            rect[0] + 10.0,
            rect[1] + rect[3] - 10.0,
            12.0,
            ui.inks.dim,
            0.0,
            rect[2] - 16.0,
        );
        if let Some((_, through)) = song.now.filter(|(now, _)| *now == index) {
            let px = lane[0] + lane[1] * through;
            ui.fill([px - 1.0, rect[1], 2.0, rect[3]], 1.0, ui.inks.accent);
        }
        ui.hit(rect, Spot::SongPart(index));
        left += wide;
    }
}

/// Keys for the chosen part: move it, how many times it plays, take it out.
fn part_keys(ui: &mut Ui, song: &SongView, at: usize, [x, y, w]: [f32; 3]) {
    let part = &song.parts[at];
    ui.caption(
        &format!("{} (PART {})", part.name.to_uppercase(), at + 1),
        x,
        y + 10.0,
        w,
    );
    let top = y + 18.0;
    let mut left = x;
    let keys: [(&str, bool, Spot, f32); 2] = [
        ("< Earlier", at > 0, Spot::SongMove(-1), 110.0),
        (
            "Later >",
            at + 1 < song.parts.len(),
            Spot::SongMove(1),
            110.0,
        ),
    ];
    for (words, enabled, spot, wide) in keys {
        ui.key([left, top, wide, KEY_H.medium], words, enabled, spot);
        left += wide + GAP;
    }
    left += GAP;
    // How many times it plays, between a key for fewer and one for more.
    ui.key(
        [left, top, KEY_H.medium, KEY_H.medium],
        "-",
        part.repeats > 1,
        Spot::SongRepeats(-1),
    );
    let times = if part.repeats == 1 {
        "Plays once".to_owned()
    } else {
        format!("Plays {} times", part.repeats)
    };
    ui.label(
        &times,
        [left + KEY_H.medium, top, 130.0, KEY_H.medium],
        14.0,
        ui.inks.ink,
    );
    ui.key(
        [left + KEY_H.medium + 130.0, top, KEY_H.medium, KEY_H.medium],
        "+",
        part.repeats < 64,
        Spot::SongRepeats(1),
    );
    left += KEY_H.medium * 2.0 + 130.0 + GAP * 2.0;
    ui.key(
        [left, top, 110.0, KEY_H.medium],
        "Remove",
        true,
        Spot::SongRemove,
    );
}

/// Every sequence as a key that adds it to the song, after the chosen part.
fn add_keys(ui: &mut Ui, song: &SongView, [x, y, w, h]: [f32; 4]) {
    let words = if song.at.is_some() {
        "ADD A SEQUENCE AFTER THE CHOSEN PART"
    } else {
        "ADD A SEQUENCE TO THE END"
    };
    ui.caption(words, x, y + 10.0, w);
    let (wide, tall) = (264.0, 52.0);
    // The left of a key says which sequence; the right shows its hits, as a part would.
    let words = 150.0;
    let across = ((w + GAP) / (wide + GAP)).floor().max(1.0) as usize;
    for (index, (name, color, length)) in song.sequences.iter().enumerate() {
        let (column, line) = (index % across, index / across);
        let rect = [
            x + column as f32 * (wide + GAP),
            y + 18.0 + line as f32 * (tall + GAP),
            wide,
            tall,
        ];
        if rect[1] + tall > y + h {
            break;
        }
        let ink = ui.face(rect, false);
        let dot = 5.0;
        ui.fill(
            [rect[0] + 12.0, rect[1] + 16.0 - dot, dot * 2.0, dot * 2.0],
            dot,
            pad_color(*color, ui.inks.light),
        );
        ui.text(
            &format!("+ {name}"),
            rect[0] + 28.0,
            rect[1] + 21.0,
            14.0,
            ink,
            0.0,
            words - 34.0,
        );
        ui.text(
            length,
            rect[0] + 28.0,
            rect[1] + 40.0,
            12.0,
            ui.inks.dim,
            0.0,
            words - 34.0,
        );
        if let Some(pattern) = song.patterns.get(index) {
            let small = [
                rect[0] + words,
                rect[1] + 7.0,
                wide - words - 8.0,
                tall - 14.0,
            ];
            let tint = mix(ui.inks.back, pad_color(*color, ui.inks.light), 0.35);
            ui.fill(small, RADIUS.small, tint);
            if pattern.rows.is_empty() {
                ui.label("No hits yet", small, 12.0, mix(tint, ui.inks.ink, 0.5));
            } else {
                let inner = [
                    small[0] + 6.0,
                    small[1] + 4.0,
                    small[2] - 12.0,
                    small[3] - 8.0,
                ];
                miniature(ui, pattern, inner, tint);
            }
        }
        ui.hit(rect, Spot::SongAdd(index));
    }
    // After them, a copy of the sequence shown, for a variation, then a new empty one, in
    // the order the device's SONG lists them.
    let copy = format!("+ Copy of {}", song.shown);
    let makes = [
        (copy.as_str(), Spot::CopySequence),
        ("+ New sequence", Spot::NewSequence),
    ];
    for (more, (words, spot)) in makes.into_iter().enumerate() {
        let next = song.sequences.len() + more;
        let rect = [
            x + (next % across) as f32 * (wide + GAP),
            y + 18.0 + (next / across) as f32 * (tall + GAP),
            wide,
            tall,
        ];
        if rect[1] + tall <= y + h {
            ui.button(rect, words, false, spot);
        }
    }
}

/// One pass of a sequence's hits, small, in `rect` on a block of colour `tint`: a thin row for
/// each pad that plays, top pad first as on the Grid tab, a mark per hit in the pad's colour.
fn miniature(ui: &mut Ui, pattern: &Miniature, [x, y, w, h]: [f32; 4], tint: Color) {
    if pattern.rows.is_empty() {
        return;
    }
    let step = w / pattern.steps.max(1) as f32;
    let pitch = (h / pattern.rows.len() as f32).min(9.0);
    let tall = (pitch - 1.5).max(1.5);
    let top = y + (h - pitch * pattern.rows.len() as f32) / 2.0;
    let wide = (step * 0.6).clamp(1.5, 8.0).min(w);
    for (row, (color, hits)) in pattern.rows.iter().enumerate() {
        let ry = top + row as f32 * pitch + (pitch - tall) / 2.0;
        // A faint line along the row, so a lone hit still reads as a place in the bar.
        ui.fill(
            [x, ry + tall / 2.0 - 0.5, w, 1.0],
            0.0,
            mix(tint, ui.inks.ink, 0.1),
        );
        let ink = pad_color(*color, ui.inks.light);
        // Hits too close to tell apart at this size are drawn as one.
        let mut free = x;
        for hit in hits {
            let hx = (x + w * hit).min(x + w - wide);
            if hx >= free {
                ui.fill([hx, ry, wide, tall], tall.min(2.0), ink);
                free = hx + wide + 0.5;
            }
        }
    }
}
