//! The Beat sheet: a card over everything with save, a new beat and export on top, the beat's
//! name ready to type over, keys to copy it or throw it away, and the other beats to open.

use super::*;

/// What the project sheet shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectView {
    pub name: String,
    /// The new name, while it is typed.
    pub typed: Option<String>,
    /// Move to Trash has been pressed once and waits for the second press.
    pub trash: bool,
    /// New beat has been pressed once and waits for the second press.
    pub new: bool,
    /// "Saved", "Saving" or "Not saved".
    pub saved: &'static str,
    /// The other beats to open: their place in the list of projects, and their name.
    pub others: Vec<(usize, String)>,
    pub sounds: usize,
    /// Where it is kept.
    pub folder: String,
}

/// The places on the project sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSpot {
    /// The card between its keys: does nothing but keep the sheet open.
    Card,
    /// The Beat key on the top bar: opens the sheet.
    Show,
    Save,
    New,
    /// Another beat, by its place in the list of projects.
    Open(usize),
    Export,
    Name,
    Duplicate,
    Trash,
    Close,
}

const ROW: f32 = 40.0;
/// The most other beats the sheet lists; the window's menu has them all.
const OTHERS: usize = 6;

pub(super) fn sheet(ui: &mut Ui, view: &ProjectView, wide: f32, tall: f32) {
    let mut shade = ui.inks.back;
    shade.apply_opacity(0.82);
    ui.fill([0.0, 0.0, wide, tall], 0.0, shade);
    ui.hit([0.0, 0.0, wide, tall], Spot::Project(ProjectSpot::Close));
    let others = view.others.len().min(OTHERS);
    // Always room for the other beats, even when there are none to say so.
    let open_h = 34.0 + others.div_ceil(2).max(1) as f32 * (ROW + 8.0);
    let (w, h) = (520.0f32.min(wide - EDGE * 2.0), 356.0 + open_h);
    let (x, y) = ((wide - w) / 2.0, ((tall - h) / 2.0).max(TOP_BAR));
    let card = [x, y, w, h];
    ui.fill(card, RADIUS.medium * 1.5, ui.inks.back);
    ui.outline(card, RADIUS.medium * 1.5, ui.inks.line, 2.0);
    // A press on the card between keys keeps what is typed and the sheet open.
    ui.hit(card, Spot::Project(ProjectSpot::Card));
    let (ix, iw) = (x + 24.0, w - 48.0);
    ui.text("Beat", ix, y + 40.0, 22.0, ui.inks.ink, 0.0, iw);
    ui.text(view.saved, ix + iw, y + 40.0, 14.0, ui.inks.dim, 1.0, 120.0);
    // What is looked for first, on top: save, a new beat, export.
    let third = (iw - 16.0) / 3.0;
    let ty = y + 58.0;
    ui.button(
        [ix, ty, third, ROW],
        "Save",
        false,
        Spot::Project(ProjectSpot::Save),
    );
    let new = [ix + third + 8.0, ty, third, ROW];
    if view.new {
        // Asking again, in the accent, before this beat is put away for an empty one.
        ui.fill(new, RADIUS.medium, ui.inks.accent);
        ui.label("Press again", new, 14.0, ui.inks.on_accent);
        ui.hit(new, Spot::Project(ProjectSpot::New));
    } else {
        ui.button(new, "New beat", false, Spot::Project(ProjectSpot::New));
    }
    ui.button(
        [ix + (third + 8.0) * 2.0, ty, third, ROW],
        "Export…",
        false,
        Spot::Project(ProjectSpot::Export),
    );
    let y = y + 56.0;
    // The name: a field to click and type in.
    let field = [ix, y + 62.0, iw, ROW + 4.0];
    let typing = view.typed.is_some();
    if typing || ui.over(field) {
        ui.fill(field, RADIUS.medium, ui.inks.line);
    }
    let edge = if typing { ui.inks.accent } else { ui.inks.line };
    ui.outline(field, RADIUS.medium, edge, 2.0);
    let (words, ink) = match &view.typed {
        Some(typed) if typed.is_empty() => ("Type a name_".to_owned(), ui.inks.dim),
        Some(typed) => (format!("{typed}_"), ui.inks.ink),
        None => (view.name.clone(), ui.inks.ink),
    };
    ui.text(
        &words,
        ix + 14.0,
        field[1] + 29.0,
        20.0,
        ink,
        0.0,
        iw - 100.0,
    );
    if !typing {
        ui.text(
            "Rename",
            ix + iw - 14.0,
            field[1] + 28.0,
            13.0,
            ui.inks.dim,
            1.0,
            80.0,
        );
    }
    ui.hit(field, Spot::Project(ProjectSpot::Name));
    let sounds = match view.sounds {
        1 => "1 sound".to_owned(),
        count => format!("{count} sounds"),
    };
    let about = format!("{sounds}  ·  {}", view.folder);
    ui.text(&about, ix, y + 134.0, 13.0, ui.inks.dim, 0.0, iw);
    let half = (iw - 8.0) / 2.0;
    let by = y + 156.0;
    ui.button(
        [ix, by, half, ROW],
        "Make a copy",
        false,
        Spot::Project(ProjectSpot::Duplicate),
    );
    let trash = [ix + half + 8.0, by, half, ROW];
    if view.trash {
        // Asking again, in the accent, before anything is thrown away.
        ui.fill(trash, RADIUS.medium, ui.inks.accent);
        ui.label("Press again to throw away", trash, 14.0, ui.inks.on_accent);
        ui.hit(trash, Spot::Project(ProjectSpot::Trash));
    } else {
        ui.button(
            trash,
            if cfg!(windows) {
                "Move to Recycle Bin"
            } else {
                "Move to Trash"
            },
            false,
            Spot::Project(ProjectSpot::Trash),
        );
    }
    // The other beats, two to a line: a press opens one, this one is saved as it goes.
    ui.caption("OPEN ANOTHER BEAT", ix, by + ROW + 30.0, iw);
    if others == 0 {
        let words = "No other beats yet. New beat makes one";
        ui.text(words, ix, by + ROW + 65.0, 14.0, ui.inks.dim, 0.0, iw);
    } else {
        for (index, (at, name)) in view.others.iter().take(OTHERS).enumerate() {
            let rect = [
                ix + (index % 2) as f32 * (half + 8.0),
                by + ROW + 40.0 + (index / 2) as f32 * (ROW + 8.0),
                half,
                ROW,
            ];
            ui.button(rect, name, false, Spot::Project(ProjectSpot::Open(*at)));
        }
    }
    let done = if typing { "Keep the name" } else { "Done" };
    let spot = if typing {
        ProjectSpot::Name
    } else {
        ProjectSpot::Close
    };
    ui.button(
        [ix, card[1] + h - 24.0 - ROW, iw, ROW],
        done,
        true,
        Spot::Project(spot),
    );
}
