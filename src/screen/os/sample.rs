//! The Sample tab: the selected pad's sound, to trim, chop and shape.

use super::*;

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
    pub fade_in: f32,
    pub fade_out: f32,
    /// How far it has played, as a share of the whole sound.
    pub at: Option<f32>,
}

pub(super) fn sample_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let Some(sample) = &view.sample else {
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
        return;
    };
    // The name, and what acts on the whole sound.
    ui.text(&sample.name, x, y + 24.0, 24.0, ui.inks.ink, 0.0, w * 0.4);
    ui.dots(
        &format!("{:.2} s", sample.seconds),
        x,
        y + 48.0,
        18.0,
        ui.inks.dim,
        0.0,
        200.0,
    );
    let mut right = x + w;
    for (words, on, spot, wide) in [
        ("Add a file", false, Spot::AddFile, 110.0),
        ("Normalise", sample.normalize, Spot::Normalize, 104.0),
        ("Reverse", sample.reverse, Spot::Reverse, 92.0),
        ("Play", false, Spot::Preview, 70.0),
    ] {
        ui.button([right - wide, y + 4.0, wide, 38.0], words, on, spot);
        right -= wide + 8.0;
    }
    // The wave: what plays bright, the rest dim, what has played in the accent.
    let controls = 116.0;
    let wave = [x, y + 58.0, w, (h - 58.0 - controls).max(90.0)];
    ui.outline(wave, 10.0, ui.inks.line, 1.5);
    let inner = [
        wave[0] + 10.0,
        wave[1] + 24.0,
        wave[2] - 20.0,
        wave[3] - 32.0,
    ];
    let [ix, iy, iw, ih] = inner;
    let middle = iy + ih / 2.0;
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
    for cut in &sample.cuts {
        if *cut > sample.start + 0.001 && *cut < sample.end - 0.001 {
            ui.fill([ix + iw * cut - 0.75, iy, 1.5, ih], 0.0, ui.inks.accent);
        }
    }
    if let Some((px, py)) = ui.pointer
        && inside(inner, px, py)
    {
        ui.fill([px - 0.5, iy, 1.0, ih], 0.0, ui.inks.dim);
    }
    ui.hit(inner, Spot::Wave);
    // The trim handles: a line with a tab at the top to take hold of.
    for (end, share, name) in [(false, sample.start, "S"), (true, sample.end, "E")] {
        let at = ix + iw * share;
        ui.fill(
            [at - 1.0, wave[1] + 4.0, 2.0, wave[3] - 8.0],
            1.0,
            ui.inks.accent,
        );
        let tab = if end {
            [at - 24.0, wave[1] + 4.0, 24.0, 20.0]
        } else {
            [at, wave[1] + 4.0, 24.0, 20.0]
        };
        ui.fill(tab, 5.0, ui.inks.accent);
        ui.label(name, tab, 12.0, ui.inks.on_accent);
        let grab = [at - 16.0, wave[1], 32.0, wave[3]];
        ui.hit(grab, Spot::Trim { end, wave: inner });
    }
    // Chopping, then the values of the selected part.
    let mut top = wave[1] + wave[3] + 12.0;
    ui.caption("CHOP", x, top + 23.0, 50.0);
    let mut cx = x + 50.0;
    for (index, name) in CHOPS.iter().enumerate() {
        let wide = if index == 0 { 58.0 } else { 44.0 };
        ui.button(
            [cx, top, wide, 36.0],
            name,
            sample.chop == index,
            Spot::Chop(index),
        );
        cx += wide + 6.0;
    }
    let send = match sample.parts {
        1 => "Put it on a pad".to_owned(),
        parts => format!("Put {parts} parts on pads"),
    };
    ui.button(
        [x + w - 200.0, top, 200.0, 36.0],
        &send,
        false,
        Spot::SendParts,
    );
    top += 36.0 + 14.0;
    let column = (w - GAP * 3.0) / 4.0;
    let time = |seconds: f32| format!("{:.0}ms", seconds * 1000.0);
    for (index, (name, value, share, which)) in [
        (
            "Gain",
            format!("{:.0}%", sample.gain * 100.0),
            sample.gain / 2.0,
            Value::Gain,
        ),
        (
            "Pitch",
            format!("{:+}", sample.semitones),
            (f32::from(sample.semitones) + 24.0) / 48.0,
            Value::Pitch,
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
}
