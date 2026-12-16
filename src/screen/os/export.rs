//! The export sheet: a card over everything that says what will be written, writes it, and
//! shows where it went.

use super::*;

/// What the export sheet shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportView {
    /// Whether the song is chosen over this sequence; None when there is no song.
    pub song: Option<bool>,
    pub pads: bool,
    /// 16-bit, 24-bit or 32-bit float.
    pub depth: usize,
    /// How many times the sequence plays; None for a song.
    pub loops: Option<u32>,
    /// What will be written: which part, how long, how many files.
    pub about: String,
    /// Nothing is recorded, so there is nothing to write.
    pub empty: bool,
    /// How far the export has got.
    pub running: Option<f32>,
    /// What was written last, once it is done.
    pub done: Option<String>,
}

/// The places on the export sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportSpot {
    /// Opens the sheet.
    Open,
    /// The song (true) or this sequence.
    Song(bool),
    Pads(bool),
    Depth(usize),
    Loops(u32),
    Go,
    Reveal,
    Close,
}

const DEPTHS: [&str; 3] = ["16-bit", "24-bit", "32-bit float"];
const LOOPS: [u32; 4] = [1, 2, 4, 8];
const ROW: f32 = 40.0;
const LABEL: f32 = 96.0;

pub(super) fn sheet(ui: &mut Ui, view: &ExportView, wide: f32, tall: f32) {
    // A shade over everything takes the presses meant for what is behind it.
    let mut shade = ui.inks.back;
    shade.apply_opacity(0.82);
    ui.fill([0.0, 0.0, wide, tall], 0.0, shade);
    ui.hit([0.0, 0.0, wide, tall], Spot::Export(ExportSpot::Close));
    // As tall as its rows, plus room for the line of what it makes and the keys.
    let rows = 2 + usize::from(view.song.is_some()) + usize::from(view.loops.is_some());
    let (w, h) = (
        560.0f32.min(wide - EDGE * 2.0),
        64.0 + rows as f32 * (ROW + 4.0) + 64.0 + ROW + 24.0,
    );
    let (x, y) = ((wide - w) / 2.0, ((tall - h) / 2.0).max(TOP_BAR));
    let card = [x, y, w, h];
    ui.fill(card, RADIUS.medium * 1.5, ui.inks.back);
    ui.outline(card, RADIUS.medium * 1.5, ui.inks.line, 2.0);
    // The card itself takes presses too, so a miss between keys does not close it.
    ui.hit(card, Spot::Export(ExportSpot::Open));
    let (ix, iw) = (x + 24.0, w - 48.0);
    ui.text("Export", ix, y + 40.0, 22.0, ui.inks.ink, 0.0, iw);
    let busy = view.running.is_some();
    let mut ry = y + 64.0;
    let mut row = |ui: &mut Ui, name: &str, keys: &[(String, bool, ExportSpot)]| {
        ui.text(name, ix, ry + 25.0, 14.0, ui.inks.dim, 0.0, LABEL);
        let room = iw - LABEL;
        let each = (room - 8.0 * (keys.len() as f32 - 1.0)) / keys.len() as f32;
        for (index, (words, on, spot)) in keys.iter().enumerate() {
            let rect = [
                ix + LABEL + index as f32 * (each + 8.0),
                ry,
                each,
                ROW - 6.0,
            ];
            if busy && !on {
                ui.outline(rect, RADIUS.medium, ui.inks.line, 2.0);
                ui.label(words, rect, 14.0, ui.inks.dim);
            } else {
                let ink = ui.face(rect, *on);
                ui.label(words, rect, 14.0, ink);
                ui.hit(rect, Spot::Export(*spot));
            }
        }
        ry += ROW + 4.0;
    };
    if let Some(song) = view.song {
        row(
            ui,
            "Play",
            &[
                ("The song".into(), song, ExportSpot::Song(true)),
                ("This sequence".into(), !song, ExportSpot::Song(false)),
            ],
        );
    }
    if let Some(loops) = view.loops {
        let keys: Vec<_> = LOOPS
            .iter()
            .map(|one| {
                let words = if *one == 1 {
                    "Once".to_owned()
                } else {
                    format!("{one} times")
                };
                (words, *one == loops, ExportSpot::Loops(*one))
            })
            .collect();
        row(ui, "Times", &keys);
    }
    row(
        ui,
        "Files",
        &[
            ("The mix".into(), !view.pads, ExportSpot::Pads(false)),
            ("Mix and each pad".into(), view.pads, ExportSpot::Pads(true)),
        ],
    );
    let depths: Vec<_> = DEPTHS
        .iter()
        .enumerate()
        .map(|(index, words)| {
            (
                (*words).to_owned(),
                index == view.depth,
                ExportSpot::Depth(index),
            )
        })
        .collect();
    row(ui, "Quality", &depths);
    // What it will make, in a line, so the choice is clear before the click.
    let foot = y + h - 24.0 - ROW;
    ui.text(&view.about, ix, foot - 22.0, 13.0, ui.inks.dim, 0.0, iw);
    let half = (iw - 8.0) / 2.0;
    let left = [ix, foot, half, ROW];
    let right = [ix + half + 8.0, foot, half, ROW];
    match (view.running, &view.done) {
        (Some(share), _) => {
            let bar = [ix, foot, iw, ROW];
            ui.outline(bar, RADIUS.medium, ui.inks.line, 2.0);
            ui.fill(
                [ix, foot, iw * share.clamp(0.02, 1.0), ROW],
                RADIUS.medium,
                ui.inks.accent,
            );
            let words = format!("Exporting  {:.0}%", share * 100.0);
            ui.label(&words, bar, 14.0, ui.inks.ink);
        }
        (None, Some(done)) => {
            ui.text(
                &format!("Done: {done}"),
                ix,
                foot - 44.0,
                14.0,
                ui.inks.ink,
                0.0,
                iw,
            );
            ui.button(left, "Close", false, Spot::Export(ExportSpot::Close));
            ui.button(
                right,
                if cfg!(target_os = "macos") {
                    "Show in Finder"
                } else {
                    "Show in Folder"
                },
                true,
                Spot::Export(ExportSpot::Reveal),
            );
        }
        (None, None) => {
            ui.button(left, "Cancel", false, Spot::Export(ExportSpot::Close));
            if view.empty {
                ui.outline(right, RADIUS.medium, ui.inks.line, 2.0);
                ui.label("Nothing recorded yet", right, 14.0, ui.inks.dim);
            } else {
                ui.button(right, "Export", true, Spot::Export(ExportSpot::Go));
            }
        }
    }
}
