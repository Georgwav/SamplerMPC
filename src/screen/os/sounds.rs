//! The Sounds tab: the project's sounds, sorted into folders.

use super::*;

/// The sounds of the project, sorted into folders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Browser {
    /// Each folder's name and how many sounds it holds.
    pub folders: Vec<(&'static str, usize)>,
    pub folder: usize,
    pub rows: Vec<SoundRow>,
    /// The first row shown.
    pub from: usize,
    pub chosen: Option<usize>,
    pub peaks: Option<Arc<Vec<f32>>>,
    /// Kind, length, tempo and key of the chosen sound.
    pub about: String,
    /// The chosen song is a whole song that can be split into its parts.
    pub can_split: bool,
    /// While it is being split: how far, and what it is doing.
    pub splitting: Option<(f32, String)>,
    /// The selected pad, for "Add as a layer of A01".
    pub pad: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundRow {
    pub name: String,
    pub kind: &'static str,
    pub seconds: f64,
    /// The pad it is on, if any.
    pub pad: Option<String>,
}

pub(super) fn sounds_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let browser = &view.browser;
    let folders_w = 150.0;
    let about_w = (w * 0.34).clamp(260.0, 380.0);
    // Folders, and a way to bring in more.
    let mut fy = y;
    for (index, (name, count)) in browser.folders.iter().enumerate() {
        let rect = [x, fy, folders_w, 34.0];
        let on = browser.folder == index;
        let ink = ui.face(rect, on);
        ui.text(name, x + 14.0, fy + 22.0, 15.0, ink, 0.0, folders_w - 50.0);
        ui.dots(
            &count.to_string(),
            x + folders_w - 12.0,
            fy + 23.0,
            15.0,
            ink,
            1.0,
            40.0,
        );
        ui.hit(rect, Spot::Folder(index));
        fy += 40.0;
    }
    ui.button(
        [x, y + h - 36.0, folders_w, 36.0],
        "Add a file",
        false,
        Spot::AddFile,
    );
    // The sounds of the folder.
    let lx = x + folders_w + GAP * 1.5;
    let lw = w - folders_w - about_w - GAP * 3.0;
    let row_h = 36.0;
    let fit = (((h - 40.0) / row_h).floor() as usize).max(1);
    if browser.rows.is_empty() {
        ui.text(
            "Nothing here yet. Drop a file on the window, or add one",
            lx,
            y + 24.0,
            14.0,
            ui.inks.dim,
            0.0,
            lw,
        );
    }
    for (place, row) in browser.rows.iter().enumerate().skip(browser.from).take(fit) {
        let ry = y + (place - browser.from) as f32 * row_h;
        let rect = [lx, ry, lw, row_h - 4.0];
        let on = browser.chosen == Some(place);
        let ink = if on {
            ui.fill(rect, 10.0, ui.inks.ink);
            ui.inks.back
        } else {
            if ui.over(rect) {
                ui.fill(rect, 10.0, ui.inks.line);
            }
            ui.inks.ink
        };
        let dim = if on { ui.inks.back } else { ui.inks.dim };
        ui.text(&row.name, lx + 12.0, ry + 21.0, 15.0, ink, 0.0, lw * 0.55);
        let detail = match &row.pad {
            Some(pad) => format!("{}  {:.1} s  {pad}", row.kind, row.seconds),
            None => format!("{}  {:.1} s", row.kind, row.seconds),
        };
        ui.text(
            &detail,
            lx + lw - 12.0,
            ry + 21.0,
            13.0,
            dim,
            1.0,
            lw * 0.42,
        );
        ui.hit(rect, Spot::Sound(place));
    }
    let shown = browser.rows.len().saturating_sub(browser.from).min(fit);
    if browser.rows.len() > fit {
        let by = y + h - 32.0;
        let words = format!(
            "{} to {} of {}",
            browser.from + 1,
            browser.from + shown,
            browser.rows.len()
        );
        ui.text(&words, lx, by + 21.0, 13.0, ui.inks.dim, 0.0, lw - 90.0);
        ui.button(
            [lx + lw - 84.0, by, 40.0, 32.0],
            "<",
            false,
            Spot::List(-(fit as i32)),
        );
        ui.button(
            [lx + lw - 40.0, by, 40.0, 32.0],
            ">",
            false,
            Spot::List(fit as i32),
        );
    }
    // The chosen sound: its outline, and what to do with it.
    let ax = x + w - about_w;
    let Some(chosen) = browser.chosen.and_then(|at| browser.rows.get(at)) else {
        ui.text(
            "Click a sound to hear it",
            ax,
            y + 24.0,
            15.0,
            ui.inks.dim,
            0.0,
            about_w,
        );
        return;
    };
    ui.text(&chosen.name, ax, y + 22.0, 20.0, ui.inks.ink, 0.0, about_w);
    ui.text(
        &browser.about,
        ax,
        y + 46.0,
        13.0,
        ui.inks.dim,
        0.0,
        about_w,
    );
    let wave = [ax, y + 60.0, about_w, 110.0];
    ui.outline(wave, 12.0, ui.inks.line, 1.5);
    if let Some(peaks) = &browser.peaks {
        let shape = outline(
            peaks,
            0.0,
            1.0,
            [ax + 10.0, wave[1] + 55.0, about_w - 20.0, 46.0],
        );
        ui.path(&shape, ui.inks.ink, None);
    } else {
        ui.label("Reading", wave, 13.0, ui.inks.dim);
    }
    ui.hit(wave, Spot::Hear);
    let mut by = y + 182.0;
    let half = (about_w - 8.0) / 2.0;
    ui.button([ax, by, half, 38.0], "Hear", false, Spot::Hear);
    ui.button(
        [ax + half + 8.0, by, half, 38.0],
        "Put on a pad",
        false,
        Spot::Place,
    );
    by += 46.0;
    ui.button(
        [ax, by, about_w, 38.0],
        &format!("Add as a layer of {}", browser.pad),
        false,
        Spot::AddLayer,
    );
    by += 46.0;
    if let Some((share, words)) = &browser.splitting {
        let bar = [ax, by, about_w - 86.0, 38.0];
        ui.outline(bar, 12.0, ui.inks.line, 1.5);
        ui.fill(
            [ax, by, (about_w - 86.0) * share.clamp(0.0, 1.0), 38.0],
            12.0,
            ui.inks.accent,
        );
        ui.label(words, bar, 13.0, ui.inks.ink);
        ui.button(
            [ax + about_w - 78.0, by, 78.0, 38.0],
            "Stop",
            false,
            Spot::Split,
        );
    } else if browser.can_split {
        ui.button(
            [ax, by, about_w, 38.0],
            "Split into vocals, drums, bass, other",
            false,
            Spot::Split,
        );
    }
}
