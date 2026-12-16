//! The project sheet: a card over everything with the project's name, ready to type over, and
//! keys to copy it or throw it away.

use super::*;

/// What the project sheet shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectView {
    pub name: String,
    /// The new name, while it is typed.
    pub typed: Option<String>,
    /// Move to Trash has been pressed once and waits for the second press.
    pub trash: bool,
    pub sounds: usize,
    /// Where it is kept.
    pub folder: String,
}

/// The places on the project sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSpot {
    /// The card between its keys: does nothing but keep the sheet open.
    Card,
    Name,
    Duplicate,
    Trash,
    Close,
}

const ROW: f32 = 40.0;

pub(super) fn sheet(ui: &mut Ui, view: &ProjectView, wide: f32, tall: f32) {
    let mut shade = ui.inks.back;
    shade.apply_opacity(0.82);
    ui.fill([0.0, 0.0, wide, tall], 0.0, shade);
    ui.hit([0.0, 0.0, wide, tall], Spot::Project(ProjectSpot::Close));
    let (w, h) = (520.0f32.min(wide - EDGE * 2.0), 300.0);
    let (x, y) = ((wide - w) / 2.0, ((tall - h) / 2.0).max(TOP_BAR));
    let card = [x, y, w, h];
    ui.fill(card, RADIUS.medium * 1.5, ui.inks.back);
    ui.outline(card, RADIUS.medium * 1.5, ui.inks.line, 2.0);
    // A press on the card between keys keeps what is typed and the sheet open.
    ui.hit(card, Spot::Project(ProjectSpot::Card));
    let (ix, iw) = (x + 24.0, w - 48.0);
    ui.text("Project", ix, y + 40.0, 22.0, ui.inks.ink, 0.0, iw);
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
    let done = if typing { "Keep the name" } else { "Done" };
    let spot = if typing {
        ProjectSpot::Name
    } else {
        ProjectSpot::Close
    };
    ui.button(
        [ix, y + h - 24.0 - ROW, iw, ROW],
        done,
        true,
        Spot::Project(spot),
    );
}
