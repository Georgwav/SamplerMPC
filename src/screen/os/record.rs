//! Recording a sound from the Sample tab: what it listens to, when it starts and how long it
//! runs, and while it runs, how loud it hears and what it has so far.
//!
//! Every choice is a key that is lit or not, so what will happen is plain before Record is
//! pressed; while listening the meter shows how loud the input is against the line it must
//! cross to start.

use super::*;

/// Lengths a take can have, in bars; 0 runs until it is stopped.
pub const LENGTHS: [u32; 5] = [0, 1, 2, 4, 8];
/// The quietest a take can wait for: this or lower starts at once.
pub const QUIETEST: f32 = -60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecState {
    #[default]
    Ready,
    /// Waiting for the first sound loud enough.
    Listening,
    Recording,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rec {
    pub state: RecState,
    /// Records what the device plays, not the input.
    pub device: bool,
    /// Decibels a take waits for; QUIETEST or lower starts at once.
    pub threshold: f32,
    /// Bars it runs for; 0 until stopped.
    pub bars: u32,
    /// How loud the input is now, 0 to 1.
    pub level: f32,
    pub seconds: f32,
    pub peaks: Arc<Vec<f32>>,
    /// How far through its length, when it has one.
    pub share: Option<f32>,
    /// The inputs that can be recorded from, and the one chosen.
    pub inputs: Vec<String>,
    pub input: usize,
    /// REC GAIN on the back, in decibels.
    pub gain_db: f32,
}

/// A level from 0 to 1 as a share of the meter, which runs from QUIETEST to 0 dB.
fn meter_share(level: f32) -> f32 {
    let db = 20.0 * level.max(1e-6).log10();
    (1.0 - db / QUIETEST).clamp(0.0, 1.0)
}

fn starts(rec: &Rec) -> String {
    if rec.threshold <= QUIETEST {
        "At once".into()
    } else {
        format!("When louder than {:.0} dB", rec.threshold)
    }
}

/// A key with a round red mark before its name: the one that starts a recording.
pub(super) fn record_button(ui: &mut Ui, rect: [f32; 4], words: &str) {
    let ink = ui.face(rect, false);
    let [bx, by, _, bh] = rect;
    ui.fill(
        [bx + 16.0, by + bh / 2.0 - 6.0, 12.0, 12.0],
        6.0,
        ui.inks.accent,
    );
    ui.text(
        words,
        bx + 36.0,
        by + bh / 2.0 + 15.0 * 0.36,
        15.0,
        ink,
        0.0,
        120.0,
    );
    ui.hit(rect, Spot::RecToggle);
}

/// Where it records from, when it starts and how long it runs, and how loud the input is
/// now: four rows, `[x, y, w]`.
pub(super) fn record_settings(ui: &mut Ui, rec: &Rec, [x, y, w]: [f32; 3]) {
    let label = 96.0;
    let row = |index: f32| y + index * 50.0;
    // Where from: each input by name, then the device itself.
    ui.caption("LISTEN TO", x, row(0.0) + 23.0, label);
    let mut cx = x + label;
    let shown: Vec<(String, Spot, bool)> = if rec.inputs.is_empty() {
        vec![("Microphone".into(), Spot::RecFrom(0), !rec.device)]
    } else {
        rec.inputs
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let on = !rec.device && index == rec.input;
                (name.clone(), Spot::RecFrom(index), on)
            })
            .collect()
    };
    for (name, spot, on) in
        shown
            .into_iter()
            .chain([("This device".to_owned(), Spot::RecDevice, rec.device)])
    {
        let wide = (measure(&TEXT, &name, 15.0) + 32.0).clamp(90.0, 200.0);
        if cx + wide > x + w {
            break;
        }
        ui.button([cx, row(0.0), wide, KEY_H.medium], &name, on, spot);
        cx += wide + 6.0;
    }
    // When it starts: a slider from at once to only a loud sound.
    let share = 1.0 - rec.threshold.max(QUIETEST) / QUIETEST;
    let rect = [x, row(1.0) - 4.0, w, 44.0];
    ui.slide(
        rect,
        "Starts",
        &starts(rec),
        share,
        1,
        Spot::Value(Value::Threshold),
    );
    // How long: free, or a number of bars of the sequence's tempo.
    ui.caption("LENGTH", x, row(2.0) + 23.0, label);
    let mut cx = x + label;
    for bars in LENGTHS {
        let name = match bars {
            0 => "Until stopped".to_owned(),
            1 => "1 bar".to_owned(),
            bars => format!("{bars} bars"),
        };
        let wide = if bars == 0 { 130.0 } else { 74.0 };
        ui.button(
            [cx, row(2.0), wide, KEY_H.medium],
            &name,
            rec.bars == bars,
            Spot::RecLength(bars),
        );
        cx += wide + 6.0;
    }
    // How loud it hears now, so REC GAIN and Starts can be set before recording.
    meter(ui, rec, [x, row(3.0), w, 44.0]);
}

/// While it listens or records: the wave so far, the meter, and the key that ends it.
pub(super) fn record_page(ui: &mut Ui, rec: &Rec, [x, y, w, h]: [f32; 4]) {
    let (big, small) = match rec.state {
        RecState::Listening => (
            "Listening".to_owned(),
            format!(
                "It starts when the input is louder than {:.0} dB, the line on the meter",
                rec.threshold
            ),
        ),
        _ => {
            let small = match (rec.share, rec.bars) {
                (Some(share), bars) if bars > 0 => format!(
                    "Bar {} of {bars}, then it stops by itself",
                    ((share * bars as f32) as u32 + 1).min(bars)
                ),
                _ => "When you stop, press a pad for it".to_owned(),
            };
            (format!("Recording  {:.1} s", rec.seconds), small)
        }
    };
    ui.text(&big, x, y + 26.0, 26.0, ui.inks.ink, 0.0, w - 180.0);
    ui.text(&small, x, y + 50.0, 15.0, ui.inks.dim, 0.0, w - 180.0);
    let words = if rec.state == RecState::Listening {
        "Cancel"
    } else {
        "Stop"
    };
    let stop = [x + w - 160.0, y + 6.0, 160.0, 44.0];
    let ink = ui.face(stop, true);
    ui.fill([stop[0] + 22.0, stop[1] + 16.0, 12.0, 12.0], 2.0, ink);
    ui.text(
        words,
        stop[0] + 46.0,
        stop[1] + 22.0 + 5.4,
        15.0,
        ink,
        0.0,
        100.0,
    );
    ui.hit(stop, Spot::RecToggle);

    let meter_top = y + h - 44.0;
    let wave = [x, y + 72.0, w, (meter_top - y - 72.0 - 20.0).max(60.0)];
    ui.outline(wave, RADIUS.medium, ui.inks.line, 1.5);
    let [wx, wy, ww, wh] = [
        wave[0] + 12.0,
        wave[1] + 12.0,
        wave[2] - 24.0,
        wave[3] - 24.0,
    ];
    if let Some(share) = rec.share {
        // A set length: what is still to come is shaded.
        let at = wx + ww * share.clamp(0.0, 1.0);
        ui.fill([at, wy, wx + ww - at, wh], RADIUS.small, ui.inks.tile);
    }
    let shape = outline(&rec.peaks, 0.0, 1.0, [wx, wy + wh / 2.0, ww, wh / 2.0]);
    if shape.len() > 2 && rec.state == RecState::Recording {
        ui.path(&shape, ui.inks.accent, None);
    }
    meter(ui, rec, [x, meter_top, w, 44.0]);
}

/// How loud the input is, against the line a take waits to cross.
fn meter(ui: &mut Ui, rec: &Rec, [x, y, w, _]: [f32; 4]) {
    ui.caption("INPUT", x, y + 12.0, 80.0);
    let db = 20.0 * rec.level.max(1e-6).log10();
    let said = if db <= QUIETEST {
        format!("Silent  ·  Rec gain {:+.0} dB", rec.gain_db)
    } else {
        format!("{db:.0} dB  ·  Rec gain {:+.0} dB", rec.gain_db)
    };
    ui.dots(&said, x + w, y + 14.0, 18.0, ui.inks.dim, 1.0, 320.0);
    let bar = [x, y + 24.0, w, 12.0];
    ui.fill(bar, 6.0, ui.inks.tile);
    let share = meter_share(rec.level);
    if share > 0.0 {
        // Near the top it turns to the accent: louder would clip.
        let color = if share > 0.95 {
            ui.inks.accent
        } else {
            ui.inks.ink
        };
        ui.fill([x, y + 24.0, w * share, 12.0], 6.0, color);
    }
    if rec.threshold > QUIETEST && rec.state != RecState::Recording {
        let at = x + w * meter_share(10f32.powf(rec.threshold / 20.0));
        ui.fill([at - 1.0, y + 18.0, 2.0, 24.0], 1.0, ui.inks.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_runs_from_silence_to_full() {
        assert_eq!(meter_share(0.0), 0.0);
        assert!((meter_share(1.0) - 1.0).abs() < 1e-6);
        assert!((meter_share(10f32.powf(-30.0 / 20.0)) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn it_says_when_it_starts() {
        let mut rec = Rec {
            threshold: QUIETEST,
            ..Default::default()
        };
        assert_eq!(starts(&rec), "At once");
        rec.threshold = -40.0;
        assert_eq!(starts(&rec), "When louder than -40 dB");
    }
}
