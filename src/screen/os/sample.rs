//! The Sample tab: the selected pad's sound, to trim, chop and shape.
//!
//! Everything here shows what it does without a hint: the trim handles are grips with
//! the time they sit at, what is cut off is shaded, and the part under the pointer
//! lights up with a play mark before it is clicked.

use super::record::{record_button, record_page, record_settings};
use super::*;

/// Ways to chop, in the order of the app's own list: by the hits it hears, or in equal parts.
const CHOP_WAYS: [&str; 8] = ["Each hit", "Beats", "Bars", "2", "4", "8", "16", "32"];

/// `chop` when the cuts were placed by hand, so no way of chopping is lit.
pub const BY_HAND: usize = usize::MAX;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub name: String,
    pub seconds: f64,
    pub peaks: Arc<Vec<f32>>,
    /// Shares of the whole sound.
    pub start: f32,
    pub end: f32,
    pub cuts: Vec<f32>,
    pub parts: usize,
    /// Which of CHOP_WAYS, or BY_HAND.
    pub chop: usize,
    /// How readily a hit is heard, 0 to 1.
    pub sense: f32,
    pub reverse: bool,
    pub normalize: bool,
    pub gain: f32,
    pub semitones: i8,
    pub cents: i8,
    pub fade_in: f32,
    pub fade_out: f32,
    /// How far it has played, as a share of the whole sound.
    pub at: Option<f32>,
    /// What part of the sound the wave shows, as shares of it. Every other share here is
    /// one of what is shown, and may lie outside 0 to 1 when zoomed in.
    pub view: (f32, f32),
    /// Trims pull to the beats, drawn as ticks.
    pub snap: bool,
    pub beats: Vec<f32>,
    /// Whether it can be taken apart into vocals, drums, bass and music, or how far that is.
    pub stems: Stems,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stems {
    #[default]
    No,
    Can,
    /// How far, and what it is doing.
    Running(f32, String),
}

impl Sample {
    /// What part of the sound is in sight: all of it unless zoomed in.
    fn sight(&self) -> (f32, f32) {
        match self.view {
            (from, to) if to > from => (from, to),
            _ => (0.0, 1.0),
        }
    }
}

/// Room above the wave for the trim grips and their times.
const GRIPS: f32 = 30.0;
/// Room under the wave for the cuts' grips, where a click adds a cut.
const RAIL: f32 = 28.0;

pub(super) fn sample_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    if view.rec.state != RecState::Ready {
        record_page(ui, &view.rec, [x, y, w, h]);
        return;
    }
    let Some(sample) = &view.sample else {
        empty(ui, view, [x, y, w, h]);
        return;
    };
    header(ui, sample, [x, y, w]);
    let controls = 140.0;
    let wave = [x, y + 58.0, w, (h - 58.0 - controls).max(110.0)];
    wave_box(ui, sample, wave);
    let top = wave[1] + wave[3] + 14.0;
    chop_row(ui, sample, [x, top, w]);
    shape_row(ui, sample, [x, top + 36.0 + 22.0, w]);
}

/// No sound yet: record one, or add a file, and how a recording will go.
fn empty(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let room = w.min(680.0);
    let left = x + (w - room) / 2.0;
    let top = y + (h - 330.0).max(0.0) / 2.0;
    let big = format!("{} has no sound yet", view.chosen.label);
    ui.text(&big, left, top + 28.0, 28.0, ui.inks.ink, 0.0, room);
    let small = "Record one here, or add a file. You can also drop one on the device";
    ui.text(small, left, top + 56.0, 15.0, ui.inks.dim, 0.0, room);
    record_button(ui, [left, top + 78.0, 150.0, 42.0], "Record");
    ui.button(
        [left + 158.0, top + 78.0, 150.0, 42.0],
        "Add a file",
        false,
        Spot::AddFile,
    );
    record_settings(ui, &view.rec, [left, top + 160.0, room]);
}

/// The name, how long it plays, and what acts on the whole sound.
fn header(ui: &mut Ui, sample: &Sample, [x, y, w]: [f32; 3]) {
    let (from, to) = sample.sight();
    let share = (sample.end - sample.start) * (to - from);
    let plays = f64::from(share) * sample.seconds;
    let length = if share < 0.999 {
        format!("{plays:.2} s of {:.2} s", sample.seconds)
    } else {
        format!("{:.2} s", sample.seconds)
    };
    let mut right = x + w;
    // Play first, at the right edge where the eye ends; then the two switches; then the file.
    let play = [right - 92.0, y + 4.0, 92.0, 38.0];
    play_button(ui, play);
    right -= 92.0 + 8.0;
    for (words, on, spot, wide) in [
        ("Reverse", sample.reverse, Spot::Reverse, 112.0),
        ("Normalise", sample.normalize, Spot::Normalize, 124.0),
    ] {
        switch(ui, [right - wide, y + 4.0, wide, 38.0], words, on, spot);
        right -= wide + 8.0;
    }
    ui.button(
        [right - 110.0, y + 4.0, 110.0, 38.0],
        "Replace",
        false,
        Spot::AddFile,
    );
    right -= 110.0 + 20.0;
    // How the wave is looked at: closer or further, and whether trims pull to the beats.
    let zoomed = sample.sight() != (0.0, 1.0);
    ui.button(
        [right - 38.0, y + 4.0, 38.0, 38.0],
        "+",
        false,
        Spot::Zoom(1),
    );
    right -= 38.0 + 4.0;
    if zoomed {
        ui.button(
            [right - 38.0, y + 4.0, 38.0, 38.0],
            "-",
            false,
            Spot::Zoom(-1),
        );
    } else {
        // Nothing to zoom out of: shown, but faint.
        let rect = [right - 38.0, y + 4.0, 38.0, 38.0];
        ui.outline(rect, 10.0, ui.inks.line, 1.5);
        ui.text("-", rect[0] + 19.0, y + 28.0, 15.0, ui.inks.line, 0.5, 30.0);
    }
    right -= 38.0 + 8.0;
    switch(
        ui,
        [right - 92.0, y + 4.0, 92.0, 38.0],
        "Snap",
        sample.snap,
        Spot::BeatSnap,
    );
    right -= 92.0 + 12.0;
    let room = (right - x).max(60.0);
    // What acts on the whole sound sits after its name: saving it as it sounds, and splitting.
    let stems = match &sample.stems {
        Stems::No => None,
        Stems::Can => Some(("Split into stems", None)),
        // The fill shows how far; the Sounds tab says what it is doing.
        Stems::Running(share, _) => Some(("Splitting  ·  Stop", Some(*share))),
    };
    let mut chips = vec![("Save as a new sound", None, Spot::KeepEdit)];
    chips.extend(stems.map(|(words, share)| (words, share, Spot::SplitHere)));
    let wide = |chips: &[(&str, Option<f32>, Spot)]| {
        chips
            .iter()
            .map(|(words, ..)| measure(&TEXT, words, 13.0) + 32.0)
            .sum::<f32>()
    };
    let named = measure(&TEXT, &sample.name, 24.0) + 16.0;
    // Too little room: the name keeps up to 140 points, and the last chip goes first.
    while !chips.is_empty() && named.min(140.0) + wide(&chips) > room {
        chips.pop();
    }
    let name_room = (room - wide(&chips)).max(60.0);
    ui.text(
        &sample.name,
        x,
        y + 24.0,
        24.0,
        ui.inks.ink,
        0.0,
        name_room - 16.0,
    );
    let mut cx = x + named.min(name_room);
    for (words, share, spot) in chips {
        cx += chip(ui, words, share, spot, [cx, y + 4.0, x + room - cx]);
    }
    ui.dots(&length, x, y + 48.0, 18.0, ui.inks.dim, 0.0, room);
}

/// Beside the length: a small key that acts on the whole sound, filled as far as `share` when
/// it shows progress. Gives back how much room it took, nothing if there was too little.
fn chip(ui: &mut Ui, words: &str, share: Option<f32>, spot: Spot, [x, y, room]: [f32; 3]) -> f32 {
    let wide = measure(&TEXT, words, 13.0) + 24.0;
    if wide > room {
        return 0.0;
    }
    let rect = [x, y, wide, 24.0];
    let over = ui.over(rect);
    if let Some(share) = share {
        ui.fill(rect, 12.0, ui.inks.tile);
        let done = mix(ui.inks.back, ui.inks.accent, 0.5);
        ui.fill([x, y, wide * share.clamp(0.0, 1.0), 24.0], 12.0, done);
    }
    let ink = if over { ui.inks.ink } else { ui.inks.dim };
    ui.outline(rect, 12.0, ink, 1.2);
    ui.label(words, rect, 13.0, ink);
    ui.hit(rect, spot);
    wide + 8.0
}

/// A key with a play mark in front of its name.
fn play_button(ui: &mut Ui, rect: [f32; 4]) {
    let ink = ui.face(rect, false);
    let [bx, by, _, bh] = rect;
    let (cx, cy) = (bx + 24.0, by + bh / 2.0);
    triangle(ui, cx, cy, 7.0, ink);
    ui.text("Play", bx + 38.0, cy + 15.0 * 0.36, 15.0, ink, 0.0, 50.0);
    ui.hit(rect, Spot::Preview);
}

/// A key that stays on or off: a small light at its left says which, like the device's keys.
fn switch(ui: &mut Ui, rect: [f32; 4], words: &str, on: bool, spot: Spot) {
    let ink = ui.face(rect, false);
    let [bx, by, bw, bh] = rect;
    let light = if on { ui.inks.accent } else { ui.inks.line };
    ui.fill([bx + 14.0, by + bh / 2.0 - 4.0, 8.0, 8.0], 4.0, light);
    ui.text(
        words,
        bx + 30.0,
        by + bh / 2.0 + 15.0 * 0.36,
        15.0,
        ink,
        0.0,
        bw - 38.0,
    );
    ui.hit(rect, spot);
}

/// A play mark pointing right, centred on a point.
fn triangle(ui: &mut Ui, cx: f32, cy: f32, size: f32, color: Color) {
    ui.path(
        &[
            (cx - size * 0.55, cy - size),
            (cx + size, cy),
            (cx - size * 0.55, cy + size),
        ],
        color,
        None,
    );
}

/// The wave, its trim grips, its parts, and the part the pointer would play.
fn wave_box(ui: &mut Ui, sample: &Sample, wave: [f32; 4]) {
    ui.outline(wave, RADIUS.medium, ui.inks.line, 1.5);
    let inner = [
        wave[0] + 12.0,
        wave[1] + GRIPS + 6.0,
        wave[2] - 24.0,
        wave[3] - GRIPS - 16.0 - RAIL,
    ];
    let [ix, iy, iw, ih] = inner;
    let middle = iy + ih / 2.0;
    let x_of = |share: f32| ix + iw * share.clamp(0.0, 1.0);
    let (start_x, end_x) = (x_of(sample.start), x_of(sample.end));
    // What is cut off is shaded, so the part that plays stands out.
    for (from, to) in [(ix, start_x), (end_x, ix + iw)] {
        if to - from > 0.5 {
            ui.fill([from, iy, to - from, ih], RADIUS.small, ui.inks.tile);
        }
    }
    // The part under the pointer: lit, with a play mark, so a click to hear it is expected.
    let hovered = ui
        .pointer
        .filter(|(px, py)| inside(inner, *px, *py))
        .and_then(|(px, _)| part_at(sample, (px - ix) / iw));
    if let Some((from, to)) = hovered {
        let rect = [x_of(from), iy, x_of(to) - x_of(from), ih];
        ui.fill(rect, RADIUS.small, mix(ui.inks.back, ui.inks.accent, 0.14));
    }
    let played_to = sample
        .at
        .unwrap_or(sample.start)
        .clamp(sample.start, sample.end);
    for (from, to, color) in [
        (0.0, 1.0, ui.inks.line),
        (sample.start, sample.end, ui.inks.ink),
        (sample.start, played_to, ui.inks.accent),
    ] {
        let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
        let shape = outline(&sample.peaks, from, to, [ix, middle, iw, ih / 2.0]);
        if shape.len() > 2 {
            ui.path(&shape, color, None);
        }
    }
    // Where it is chopped: thin lines between the parts.
    for cut in inner_cuts(sample) {
        ui.fill([ix + iw * cut - 0.75, iy, 1.5, ih], 0.0, ui.inks.dim);
    }
    // With Snap on, the beats a trim pulls to: short ticks above and below the wave.
    for beat in sample
        .beats
        .iter()
        .filter(|beat| (0.0..=1.0).contains(*beat))
    {
        let bx = ix + iw * beat - 0.75;
        ui.fill([bx, iy, 1.5, 8.0], 0.0, ui.inks.dim);
        ui.fill([bx, iy + ih - 8.0, 1.5, 8.0], 0.0, ui.inks.dim);
    }
    zoom_bar(ui, sample, wave);
    cut_rail(ui, sample, inner);
    if let Some((from, to)) = hovered {
        let cx = ix + iw * (from + to) / 2.0;
        let room = iw * (to - from);
        if room > 26.0 {
            ui.fill([cx - 13.0, iy + 8.0, 26.0, 26.0], 13.0, ui.inks.accent);
            triangle(ui, cx + 1.0, iy + 21.0, 5.5, ui.inks.on_accent);
        }
    }
    ui.hit(inner, Spot::Wave);
    // The trim grips: a line through the wave with a handle on top that says where it sits.
    for (end, share) in [(false, sample.start), (true, sample.end)] {
        // Out of sight while zoomed in elsewhere.
        if !(0.0..=1.0).contains(&share) {
            continue;
        }
        let at = ix + iw * share;
        let grab = [at - 16.0, wave[1], 32.0, wave[3]];
        let over = ui.over(grab);
        let color = if over { ui.inks.ink } else { ui.inks.accent };
        ui.fill(
            [at - 1.0, wave[1] + GRIPS - 4.0, 2.0, ih + 14.0],
            1.0,
            color,
        );
        let (gw, gh) = if over { (18.0, 26.0) } else { (14.0, 22.0) };
        let grip = [at - gw / 2.0, wave[1] + 6.0, gw, gh];
        ui.fill(grip, gw / 2.0, color);
        // Two short ridges on the grip, the mark of something to take hold of.
        for side in [-2.5, 1.5] {
            ui.fill(
                [at + side, grip[1] + gh * 0.3, 1.0, gh * 0.4],
                0.5,
                ui.inks.back,
            );
        }
        let (from, to) = sample.sight();
        let seconds = f64::from(from + share * (to - from)) * sample.seconds;
        let time = format!("{seconds:.2} s");
        let (tx, align) = if end {
            (at - gw / 2.0 - 6.0, 1.0)
        } else {
            (at + gw / 2.0 + 6.0, 0.0)
        };
        let ink = if over { ui.inks.ink } else { ui.inks.dim };
        ui.dots(&time, tx, wave[1] + 24.0, 15.0, ink, align, 80.0);
        ui.hit(grab, Spot::Trim { end, wave: inner });
    }
}

/// While zoomed in: a thin bar along the bottom with the part in sight lit, to drag along.
fn zoom_bar(ui: &mut Ui, sample: &Sample, wave: [f32; 4]) {
    let (from, to) = sample.sight();
    if (from, to) == (0.0, 1.0) {
        return;
    }
    let bar = [wave[0] + 12.0, wave[1] + wave[3] - 9.0, wave[2] - 24.0, 4.0];
    let [bx, by, bw, bh] = bar;
    ui.fill(bar, 2.0, ui.inks.line);
    ui.fill(
        [bx + bw * from, by, (bw * (to - from)).max(6.0), bh],
        2.0,
        ui.inks.dim,
    );
    ui.hit([bx, by - 5.0, bw, bh + 9.0], Spot::ZoomBar);
}

/// The cuts between the parts, as shares, inside the part that plays.
fn inner_cuts(sample: &Sample) -> Vec<f32> {
    sample
        .cuts
        .iter()
        .copied()
        .filter(|cut| *cut > sample.start + 0.001 && *cut < sample.end - 0.001)
        .collect()
}

/// Under the wave: a grip on each cut to drag it, a cross to take it away, and a click
/// anywhere else to add one there.
fn cut_rail(ui: &mut Ui, sample: &Sample, inner: [f32; 4]) {
    let [ix, iy, iw, ih] = inner;
    let rail = [ix, iy + ih + 4.0, iw, RAIL - 4.0];
    let [_, ry, _, rh] = rail;
    // Numbered among all the cuts, though only those in sight are drawn.
    let cuts: Vec<(usize, f32)> = inner_cuts(sample)
        .into_iter()
        .enumerate()
        .filter(|(_, cut)| (0.0..=1.0).contains(cut))
        .collect();
    let near = |at: f32| [at - 10.0, ry, 42.0, rh];
    let on_cut = cuts.iter().any(|(_, cut)| ui.over(near(ix + iw * cut)));
    let pointer = ui.pointer.filter(|(px, py)| inside(rail, *px, *py));
    // Where a click would cut: a faint line through the wave and a plus under it.
    if let Some((px, _)) = pointer.filter(|_| !on_cut) {
        let share = (px - ix) / iw;
        if share > sample.start && share < sample.end {
            ui.fill([px - 0.75, iy, 1.5, ih], 0.0, ui.inks.line);
            ui.fill(
                [px - 10.0, ry + rh / 2.0 - 10.0, 20.0, 20.0],
                10.0,
                ui.inks.dim,
            );
            ui.fill(
                [px - 5.0, ry + rh / 2.0 - 0.75, 10.0, 1.5],
                0.0,
                ui.inks.back,
            );
            ui.fill(
                [px - 0.75, ry + rh / 2.0 - 5.0, 1.5, 10.0],
                0.0,
                ui.inks.back,
            );
        }
    } else if cuts.is_empty() {
        let middle = ix + iw * (sample.start + sample.end) / 2.0;
        let words = "Click here to cut";
        ui.text(
            words,
            middle,
            ry + rh / 2.0 + 4.0,
            12.0,
            ui.inks.dim,
            0.5,
            iw,
        );
    }
    ui.hit(rail, Spot::CutAdd { wave: inner });
    for &(index, cut) in &cuts {
        let at = ix + iw * cut;
        let over = ui.over(near(at));
        let color = if over { ui.inks.ink } else { ui.inks.dim };
        let grip = [at - 5.0, ry + rh / 2.0 - 9.0, 10.0, 18.0];
        ui.fill(grip, 5.0, color);
        ui.fill([at - 0.5, grip[1] + 5.0, 1.0, 8.0], 0.5, ui.inks.back);
        ui.hit(
            [at - 10.0, ry, 20.0, rh],
            Spot::CutMove { index, wave: inner },
        );
        if over {
            let cross = [at + 12.0, ry + rh / 2.0 - 9.0, 18.0, 18.0];
            let ink = if ui.over(cross) {
                ui.inks.accent
            } else {
                ui.inks.dim
            };
            ui.outline(cross, 9.0, ink, 1.5);
            let (cx, cy) = (cross[0] + 9.0, cross[1] + 9.0);
            for way in [1.0, -1.0] {
                ui.path(
                    &[
                        (cx - 4.0, cy - 4.0 * way - 0.8),
                        (cx + 4.0, cy + 4.0 * way - 0.8),
                        (cx + 4.0, cy + 4.0 * way + 0.8),
                        (cx - 4.0, cy - 4.0 * way + 0.8),
                    ],
                    ink,
                    None,
                );
            }
            ui.hit(cross, Spot::CutRemove(index));
        }
    }
}

/// The part of the sound a point falls in, as shares, if it is one that plays.
fn part_at(sample: &Sample, share: f32) -> Option<(f32, f32)> {
    if share < sample.start || share >= sample.end {
        return None;
    }
    let lines = inner_cuts(sample);
    let from = lines
        .iter()
        .copied()
        .filter(|cut| *cut <= share)
        .fold(sample.start, f32::max);
    let to = lines
        .iter()
        .copied()
        .filter(|cut| *cut > share)
        .fold(sample.end, f32::min);
    Some((from, to))
}

/// How to chop it, and putting the parts on pads.
fn chop_row(ui: &mut Ui, sample: &Sample, [x, top, w]: [f32; 3]) {
    ui.caption("CHOP INTO", x, top + 23.0, 80.0);
    let mut cx = x + 84.0;
    for (index, name) in CHOP_WAYS.iter().enumerate() {
        let wide = match index {
            0 => 92.0,
            1 | 2 => 66.0,
            _ => 46.0,
        };
        ui.button(
            [cx, top, wide, 36.0],
            name,
            sample.chop == index,
            Spot::Chop(index),
        );
        cx += wide + 6.0;
    }
    let room = x + w - 210.0 - 16.0 - cx;
    if sample.chop == BY_HAND {
        let words = "Cut by hand";
        ui.text(
            words,
            cx + 4.0,
            top + 23.0,
            15.0,
            ui.inks.dim,
            0.0,
            room.max(0.0),
        );
    } else if sample.chop == 0 && room > 120.0 {
        // How closely it listens for hits: more finds the quiet ones too.
        let found = format!("{} found", sample.parts);
        let rect = [cx + 8.0, top - 4.0, room.min(220.0) - 8.0, 44.0];
        ui.slide(
            rect,
            "Sensitivity",
            &found,
            sample.sense,
            2,
            Spot::Value(Value::Sense),
        );
    }
    let send = match sample.parts {
        0 | 1 => "Put it on a pad".to_owned(),
        parts => format!("Put {parts} parts on pads"),
    };
    ui.button(
        [x + w - 210.0, top, 210.0, 36.0],
        &send,
        false,
        Spot::SendParts,
    );
}

/// Loudness, pitch and fades, each a bar to drag.
fn shape_row(ui: &mut Ui, sample: &Sample, [x, top, w]: [f32; 3]) {
    let column = (w - GAP * 4.0) / 5.0;
    let time = |seconds: f32| format!("{:.0} ms", seconds * 1000.0);
    for (index, (name, value, share, which)) in [
        (
            "Gain",
            format!("{:.0}%", sample.gain * 100.0),
            sample.gain / 2.0,
            Value::Gain,
        ),
        (
            "Pitch",
            format!("{:+} st", sample.semitones),
            (f32::from(sample.semitones) + 24.0) / 48.0,
            Value::Pitch,
        ),
        (
            "Fine",
            format!("{:+} ct", sample.cents),
            (f32::from(sample.cents) + 50.0) / 100.0,
            Value::Fine,
        ),
        (
            "Fade in",
            time(sample.fade_in),
            (sample.fade_in / 2.0).sqrt(),
            Value::FadeIn,
        ),
        (
            "Fade out",
            time(sample.fade_out),
            (sample.fade_out / 2.0).sqrt(),
            Value::FadeOut,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = [x + index as f32 * (column + GAP), top, column, 44.0];
        ui.slider(rect, name, &value, share, (which, index));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::view;
    use super::*;

    #[test]
    fn the_trim_handles_sit_over_the_wave() {
        let (_, hits) = draw(&view(Tab::Sample), (1080, 800), 1.0);
        let wave = hits.iter().position(|hit| hit.spot == Spot::Wave).unwrap();
        let handle = hits
            .iter()
            .position(|hit| matches!(hit.spot, Spot::Trim { end: false, .. }))
            .unwrap();
        assert!(handle > wave);
        let [x, y, w, h] = hits[handle].rect;
        let under = hit_at(&hits, (x + w / 2.0, y + h / 2.0)).unwrap();
        assert!(matches!(under.spot, Spot::Trim { end: false, .. }));
        if let Spot::Trim { wave, .. } = under.spot {
            let middle = x + w / 2.0;
            let share = (middle - wave[0]) / wave[2];
            assert!((share - 0.1).abs() < 0.01, "{share}");
        }
    }

    #[test]
    fn the_part_under_the_pointer_is_the_one_a_click_plays() {
        let sample = Sample {
            start: 0.1,
            end: 0.9,
            cuts: vec![0.1, 0.5, 0.9],
            ..Default::default()
        };
        assert_eq!(part_at(&sample, 0.3), Some((0.1, 0.5)));
        assert_eq!(part_at(&sample, 0.7), Some((0.5, 0.9)));
        // What is trimmed off does not play.
        assert_eq!(part_at(&sample, 0.05), None);
        assert_eq!(part_at(&sample, 0.95), None);
    }
}
