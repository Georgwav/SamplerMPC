//! The Sample tab: the selected pad's sound, to trim, chop and shape.
//!
//! Everything here shows what it does without a hint: the trim handles are grips with
//! the time they sit at, what is cut off is shaded, and the part under the pointer
//! lights up with a play mark before it is clicked.

use super::*;

/// Ways to chop, in the order of the app's own list: by the hits it hears, or in equal parts.
const CHOP_WAYS: [&str; 6] = ["Each hit", "2", "4", "8", "16", "32"];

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
    pub chop: usize,
    pub reverse: bool,
    pub normalize: bool,
    pub gain: f32,
    pub semitones: i8,
    pub cents: i8,
    pub fade_in: f32,
    pub fade_out: f32,
    /// How far it has played, as a share of the whole sound.
    pub at: Option<f32>,
}

/// Room above the wave for the trim grips and their times.
const GRIPS: f32 = 30.0;

pub(super) fn sample_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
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

/// No sound yet: one thing to do, said once.
fn empty(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let middle = y + h / 2.0;
    let big = format!("{} has no sound yet", view.chosen.label);
    ui.text(
        &big,
        x + w / 2.0,
        middle - 30.0,
        28.0,
        ui.inks.ink,
        0.5,
        w - 40.0,
    );
    let small = "Drop a file on the device, or add one";
    ui.text(small, x + w / 2.0, middle, 15.0, ui.inks.dim, 0.5, w - 40.0);
    let add = [x + w / 2.0 - 75.0, middle + 18.0, 150.0, 40.0];
    ui.button(add, "Add a file", true, Spot::AddFile);
}

/// The name, how long it plays, and what acts on the whole sound.
fn header(ui: &mut Ui, sample: &Sample, [x, y, w]: [f32; 3]) {
    let plays = f64::from(sample.end - sample.start) * sample.seconds;
    let length = if sample.end - sample.start < 0.999 {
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
    right -= 110.0 + 12.0;
    let room = (right - x).max(60.0);
    ui.text(&sample.name, x, y + 24.0, 24.0, ui.inks.ink, 0.0, room);
    ui.dots(&length, x, y + 48.0, 18.0, ui.inks.dim, 0.0, room);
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
        wave[3] - GRIPS - 16.0,
    ];
    let [ix, iy, iw, ih] = inner;
    let middle = iy + ih / 2.0;
    let (start_x, end_x) = (ix + iw * sample.start, ix + iw * sample.end);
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
        let rect = [ix + iw * from, iy, iw * (to - from), ih];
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
        let shape = outline(&sample.peaks, from, to, [ix, middle, iw, ih / 2.0]);
        if shape.len() > 2 {
            ui.path(&shape, color, None);
        }
    }
    // Where it is chopped: thin lines between the parts.
    for cut in &sample.cuts {
        if *cut > sample.start + 0.001 && *cut < sample.end - 0.001 {
            ui.fill([ix + iw * cut - 0.75, iy, 1.5, ih], 0.0, ui.inks.dim);
        }
    }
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
        let seconds = f64::from(share) * sample.seconds;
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

/// The part of the sound a point falls in, as shares, if it is one that plays.
fn part_at(sample: &Sample, share: f32) -> Option<(f32, f32)> {
    if share < sample.start || share >= sample.end {
        return None;
    }
    let lines: Vec<f32> = sample
        .cuts
        .iter()
        .copied()
        .filter(|cut| *cut > sample.start + 0.001 && *cut < sample.end - 0.001)
        .collect();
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
        let wide = if index == 0 { 92.0 } else { 46.0 };
        ui.button(
            [cx, top, wide, 36.0],
            name,
            sample.chop == index,
            Spot::Chop(index),
        );
        cx += wide + 6.0;
    }
    if cx + 60.0 < x + w - 210.0 {
        ui.text("parts", cx + 4.0, top + 23.0, 15.0, ui.inks.dim, 0.0, 56.0);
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
