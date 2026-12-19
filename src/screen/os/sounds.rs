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
    /// The sound on the selected pad, if it has one.
    pub pad_sound: Option<String>,
    /// The selected pad holds as many layers as a pad can.
    pub pad_full: bool,
    /// The selected pad plays the chosen sound and nothing else.
    pub pad_is_chosen: bool,
    /// Where "Put on" puts the chosen sound: the pad it is on already, or the next empty one.
    /// None when every pad is full.
    pub place: Option<String>,
    /// The chosen sound is on that pad already.
    pub placed: bool,
    /// What the list is filtered by, and whether it is being typed.
    pub search: String,
    pub searching: bool,
    /// The order the list is in.
    pub sort: &'static str,
    /// The chosen sound's new name, while it is typed.
    pub renaming: Option<String>,
    /// How far through the chosen sound it is, while it is heard.
    pub hearing: Option<f32>,
    /// Hear plays only the start of the chosen sound.
    pub cut: bool,
    /// The Library is open: sounds from outside the project.
    pub library: bool,
    /// The samples folder shown in the Library, if one is chosen.
    pub samples: Option<String>,
    /// Remove was pressed once on a sound that is on pads: those pads, by name.
    pub removing: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundRow {
    pub name: String,
    pub kind: &'static str,
    pub seconds: f64,
    /// The pads it is on, as "A01 A06", if any.
    pub pad: Option<String>,
    /// Its file is not where the project says.
    pub missing: bool,
    /// Where it is kept, for a sound of the Library: a project, or "Samples".
    pub from: Option<String>,
}

/// Height of a folder, a sound and a key on this tab.
const ROW: f32 = 36.0;

pub(super) fn sounds_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let browser = &view.browser;
    let folders_w = 150.0;
    let about_w = (w * 0.34).clamp(260.0, 380.0);
    folders(ui, browser, [x, y, folders_w, h]);
    let lx = x + folders_w + GAP * 1.5;
    let lw = w - folders_w - about_w - GAP * 3.0;
    list(ui, browser, [lx, y, lw, h]);
    about(ui, browser, [x + w - about_w, y, about_w, h]);
}

/// The folders down the left, each with how many sounds it holds, and a way to bring in more.
fn folders(ui: &mut Ui, browser: &Browser, [x, y, w, h]: [f32; 4]) {
    let mut fy = y;
    for (index, (name, count)) in browser.folders.iter().enumerate() {
        let rect = [x, fy, w, ROW - 2.0];
        let on = browser.folder == index;
        let ink = ui.face(rect, on);
        // An empty folder can still be opened, it just reads quieter.
        let ink = if *count == 0 && !on { ui.inks.dim } else { ink };
        let dim = if on { ui.inks.back } else { ui.inks.dim };
        ui.text(name, x + 14.0, fy + 22.0, 15.0, ink, 0.0, w - 50.0);
        ui.text(
            &count.to_string(),
            x + w - 14.0,
            fy + 22.0,
            13.0,
            dim,
            1.0,
            40.0,
        );
        ui.hit(rect, Spot::Folder(index));
        fy += ROW + 4.0;
    }
    // In and out sit together: what comes in above, what goes out below.
    add_file(ui, [x, y + h - KEY_H.medium * 2.0 - 8.0, w, KEY_H.medium]);
    ui.button(
        [x, y + h - KEY_H.medium, w, KEY_H.medium],
        "Export…",
        false,
        Spot::Export(ExportSpot::Open),
    );
}

/// The key that opens a file: a plus, then its name.
fn add_file(ui: &mut Ui, rect: [f32; 4]) {
    let ink = ui.face(rect, false);
    let (cx, cy) = (rect[0] + 22.0, rect[1] + rect[3] / 2.0);
    ui.fill([cx - 6.0, cy - 1.0, 12.0, 2.0], 1.0, ink);
    ui.fill([cx - 1.0, cy - 6.0, 2.0, 12.0], 1.0, ink);
    ui.text(
        "Add a file",
        rect[0] + 38.0,
        cy + 5.4,
        15.0,
        ink,
        0.0,
        rect[2] - 44.0,
    );
    ui.hit(rect, Spot::AddFile);
}

/// The sounds of the open folder. Each row plays when clicked, and says so with a play mark.
fn list(ui: &mut Ui, browser: &Browser, [lx, y, lw, h]: [f32; 4]) {
    search(ui, browser, [lx, y, lw, KEY_H.medium]);
    let (y, h) = (y + KEY_H.medium + 10.0, h - KEY_H.medium - 10.0);
    let fit = (((h - 40.0) / ROW).floor() as usize).max(1);
    if browser.rows.is_empty() {
        let name = browser
            .folders
            .get(browser.folder)
            .map_or("this folder", |(name, _)| name);
        let empty = if browser.search.is_empty() {
            format!("No sounds in {name} yet")
        } else {
            format!("No sounds called \"{}\" in {name}", browser.search)
        };
        let keys = ui.empty_state(
            [lx, y, lw],
            &empty,
            "Add a file, or drop files or folders on the window",
        );
        add_file(ui, [lx, keys, 170.0_f32.min(lw), KEY_H.medium]);
    }
    for (place, row) in browser.rows.iter().enumerate().skip(browser.from).take(fit) {
        let ry = y + (place - browser.from) as f32 * ROW;
        let rect = [lx, ry, lw, ROW - 4.0];
        let on = browser.chosen == Some(place);
        let over = ui.over(rect);
        let ink = ui.face(rect, on);
        let dim = if on { ui.inks.back } else { ui.inks.dim };
        // The play mark: always on the chosen row, and on the row under the pointer.
        if on || over {
            play_mark(ui, lx + 16.0, ry + (ROW - 4.0) / 2.0, 5.5, ink);
        }
        let tag_w = row
            .pad
            .as_ref()
            .map_or(0.0, |pads| measure(&TEXT, pads, 12.0).min(lw * 0.3) + 20.0);
        let detail = if row.missing {
            "Missing".to_owned()
        } else if let Some(from) = &row.from {
            match row.seconds {
                0.0 => from.clone(),
                seconds => format!("{from}  {seconds:.1} s"),
            }
        } else {
            let seconds = row.seconds;
            if seconds >= 60.0 {
                let (minutes, rest) = ((seconds / 60.0) as u32, seconds as u32 % 60);
                format!("{}  {minutes}:{rest:02}", row.kind)
            } else {
                format!("{}  {seconds:.1} s", row.kind)
            }
        };
        // A missing file reads in the accent, so it stands out in a long list.
        let dim = if row.missing && !on {
            ui.inks.accent
        } else {
            dim
        };
        ui.text(
            &row.name,
            lx + 30.0,
            ry + 21.0,
            15.0,
            ink,
            0.0,
            lw * 0.55 - 30.0,
        );
        ui.text(
            &detail,
            lx + lw - 12.0 - tag_w,
            ry + 21.0,
            13.0,
            dim,
            1.0,
            lw * 0.42 - tag_w,
        );
        // Which pads it is on, as a small tag in the pad's place.
        if let Some(pad) = &row.pad {
            let tag = [lx + lw - 4.0 - tag_w, ry + 7.0, tag_w - 4.0, ROW - 18.0];
            ui.outline(tag, RADIUS.small, dim, 1.5);
            ui.label(pad, tag, 12.0, ink);
        }
        ui.hit(rect, Spot::Sound(place));
    }
    if browser.rows.len() > fit {
        let shown = browser.rows.len().saturating_sub(browser.from).min(fit);
        let by = y + h - 32.0;
        let words = format!(
            "{} to {} of {}",
            browser.from + 1,
            browser.from + shown,
            browser.rows.len()
        );
        ui.text(&words, lx, by + 21.0, 13.0, ui.inks.dim, 0.0, lw - 90.0);
        let back = browser.from > 0;
        let on = browser.from + fit < browser.rows.len();
        ui.key(
            [lx + lw - 84.0, by, 40.0, KEY_H.medium],
            "<",
            back,
            Spot::List(-(fit as i32)),
        );
        ui.key(
            [lx + lw - 40.0, by, 40.0, KEY_H.medium],
            ">",
            on,
            Spot::List(fit as i32),
        );
    }
}

/// A field to type in, filtering as it goes, and the key that puts the list in another order.
fn search(ui: &mut Ui, browser: &Browser, [x, y, w, h]: [f32; 4]) {
    let sort_w = 150.0f32.min(w * 0.35);
    let field = [x, y, w - sort_w - 8.0, h];
    if ui.over(field) || browser.searching {
        ui.fill(field, RADIUS.medium, ui.inks.line);
    }
    let edge = if browser.searching {
        ui.inks.accent
    } else {
        ui.inks.line
    };
    ui.outline(field, RADIUS.medium, edge, 2.0);
    // A magnifier: a ring and its handle.
    let (cx, cy) = (x + 20.0, y + h / 2.0 - 1.0);
    ui.outline([cx - 6.0, cy - 6.0, 12.0, 12.0], 6.0, ui.inks.dim, 1.8);
    ui.path(
        &[(cx + 4.5, cy + 4.5), (cx + 9.0, cy + 9.0)],
        ui.inks.dim,
        Some(1.8),
    );
    let (words, ink) = match (browser.search.as_str(), browser.searching) {
        (typed, true) => (format!("{typed}_"), ui.inks.ink),
        ("", false) => ("Search sounds".to_owned(), ui.inks.dim),
        (typed, false) => (typed.to_owned(), ui.inks.ink),
    };
    ui.text(
        &words,
        x + 38.0,
        y + h / 2.0 + 5.0,
        15.0,
        ink,
        0.0,
        field[2] - 76.0,
    );
    ui.hit(field, Spot::Search);
    if !browser.search.is_empty() {
        // A cross that empties it.
        let clear = [field[0] + field[2] - 36.0, y, 36.0, h];
        let (cx, cy) = (clear[0] + 18.0, y + h / 2.0);
        let ink = if ui.over(clear) {
            ui.inks.ink
        } else {
            ui.inks.dim
        };
        ui.path(
            &[(cx - 5.0, cy - 5.0), (cx + 5.0, cy + 5.0)],
            ink,
            Some(2.0),
        );
        ui.path(
            &[(cx - 5.0, cy + 5.0), (cx + 5.0, cy - 5.0)],
            ink,
            Some(2.0),
        );
        ui.hit(clear, Spot::SearchClear);
    }
    ui.button(
        [x + w - sort_w, y, sort_w, h],
        browser.sort,
        false,
        Spot::Sort,
    );
}

/// The name of the chosen sound, or the field it is renamed in.
fn name(ui: &mut Ui, browser: &Browser, chosen: &SoundRow, [ax, y, about_w]: [f32; 3]) {
    match &browser.renaming {
        Some(typed) => {
            let field = [ax - 8.0, y, about_w + 8.0, KEY_H.medium];
            ui.fill(field, RADIUS.medium, ui.inks.line);
            ui.outline(field, RADIUS.medium, ui.inks.accent, 2.0);
            let typed = format!("{typed}_");
            ui.text(&typed, ax, y + 23.0, 20.0, ui.inks.ink, 0.0, about_w - 8.0);
        }
        None => ui.text(&chosen.name, ax, y + 22.0, 20.0, ui.inks.ink, 0.0, about_w),
    }
}

/// Rename and Remove, at the foot of the chosen sound.
fn manage(ui: &mut Ui, browser: &Browser, [ax, y, about_w]: [f32; 3]) {
    let half = (about_w - 8.0) / 2.0;
    let renaming = browser.renaming.is_some();
    let words = if renaming { "Keep the name" } else { "Rename" };
    ui.button([ax, y, half, KEY_H.medium], words, renaming, Spot::Rename);
    // On pads, Remove asks first: pressed again it takes the sound off them too.
    let (words, asking) = match &browser.removing {
        Some(pads) => (format!("Again: also off {pads}"), true),
        None => ("Remove".to_owned(), false),
    };
    ui.button(
        [ax + half + 8.0, y, half, KEY_H.medium],
        &words,
        asking,
        Spot::Remove,
    );
}

/// The chosen sound: its name, its outline, and what to do with it.
/// With nothing chosen the keys stay where they are, greyed, so it is clear what will be there.
fn about(ui: &mut Ui, browser: &Browser, [ax, y, about_w, h]: [f32; 4]) {
    if browser.library {
        return shelf(ui, browser, [ax, y, about_w, h]);
    }
    let chosen = browser.chosen.and_then(|at| browser.rows.get(at));
    if let Some(chosen) = chosen {
        name(ui, browser, chosen, [ax, y, about_w]);
        manage(ui, browser, [ax, y + h - KEY_H.medium, about_w]);
        ui.text(
            &browser.about,
            ax,
            y + 46.0,
            13.0,
            ui.inks.dim,
            0.0,
            about_w,
        );
    } else {
        ui.text(
            "No sound chosen",
            ax,
            y + 22.0,
            20.0,
            ui.inks.dim,
            0.0,
            about_w,
        );
    }
    let wave = [ax, y + 60.0, about_w, 110.0];
    let missing = chosen.is_some_and(|row| row.missing);
    if missing {
        missing_file(ui, [ax, y + 60.0, about_w, 0.0]);
        return;
    }
    let live = chosen.is_some();
    if live && ui.over(wave) {
        ui.fill(wave, RADIUS.medium, ui.inks.tile);
    }
    ui.outline(wave, RADIUS.medium, ui.inks.line, 1.5);
    match (&browser.peaks, live) {
        (Some(peaks), true) => {
            let shape = outline(
                peaks,
                0.0,
                1.0,
                [ax + 10.0, wave[1] + 55.0, about_w - 20.0, 46.0],
            );
            ui.path(&shape, ui.inks.ink, None);
        }
        (None, true) => ui.label("Reading", wave, 13.0, ui.inks.dim),
        _ => ui.fill(
            [ax + 10.0, wave[1] + 54.0, about_w - 20.0, 2.0],
            1.0,
            ui.inks.line,
        ),
    }
    // The playhead, while it is heard; and where Hear stops, if it stops before the end.
    if let (Some(share), true) = (browser.hearing, live) {
        let at = ax + 10.0 + (about_w - 20.0) * share.clamp(0.0, 1.0);
        ui.fill(
            [at - 1.0, wave[1] + 8.0, 2.0, wave[3] - 16.0],
            1.0,
            ui.inks.accent,
        );
    }
    if live {
        ui.hit(wave, Spot::Hear);
    }
    let mut by = y + 182.0;
    let half = (about_w - 8.0) / 2.0;
    // Hear: a play mark and the word, like the play key.
    let hear = [ax, by, half, KEY_H.medium];
    if live {
        let hearing = browser.hearing.is_some();
        let ink = ui.face(hear, hearing);
        let (cx, cy) = (ax + half / 2.0 - 26.0, by + KEY_H.medium / 2.0);
        if hearing {
            // The stop key's square while it plays.
            ui.fill([cx - 5.5, cy - 5.5, 11.0, 11.0], 2.0, ink);
        } else {
            play_mark(ui, cx, cy, 6.0, ink);
        }
        ui.text(
            if hearing { "Stop" } else { "Hear" },
            ax + half / 2.0 - 14.0,
            by + KEY_H.medium / 2.0 + 5.4,
            15.0,
            ink,
            0.0,
            half,
        );
        ui.hit(hear, Spot::Hear);
    } else {
        ui.off_key(hear, "Hear");
    }
    // Put on a pad: names the pad it goes to, so it is clear before the click.
    let put = [ax + half + 8.0, by, half, KEY_H.medium];
    match (&browser.place, live) {
        (Some(pad), true) if browser.placed => {
            ui.button(put, &format!("Go to {pad}"), false, Spot::Place)
        }
        (Some(pad), true) => ui.button(put, &format!("Put on {pad}"), false, Spot::Place),
        (None, true) => ui.off_key(put, "Every pad is full"),
        _ => ui.off_key(put, "Put on a pad"),
    }
    by += KEY_H.medium + 8.0;
    // The pad the two keys below act on, and how to pick another, so it is never a guess.
    // Two short lines: one long one was cut short in every window.
    let target = match &browser.pad_sound {
        Some(sound) => format!("Pad {}: {sound}", browser.pad),
        None => format!("Pad {} is empty", browser.pad),
    };
    ui.text(&target, ax, by + 14.0, 13.0, ui.inks.dim, 0.0, about_w);
    let how = "Pick another on Main, or press a pad";
    ui.text(how, ax, by + 30.0, 13.0, ui.inks.dim, 0.0, about_w);
    by += 40.0;
    // On the selected pad: in place of its sound, or on top of it.
    let replace = [ax, by, about_w, KEY_H.medium];
    if live && !browser.pad_is_chosen {
        let words = match &browser.pad_sound {
            Some(sound) => format!("Replace {sound} on {}", browser.pad),
            None => format!("Put it on {}", browser.pad),
        };
        ui.button(replace, &words, false, Spot::Replace);
    } else if live {
        ui.off_key(replace, &format!("{} plays this sound", browser.pad));
    } else {
        ui.off_key(replace, &format!("Replace the sound on {}", browser.pad));
    }
    by += KEY_H.medium + 8.0;
    let layer = [ax, by, about_w, KEY_H.medium];
    if live && !browser.pad_full {
        ui.button(
            layer,
            &format!("Add as a layer of {}", browser.pad),
            false,
            Spot::AddLayer,
        );
    } else if live {
        ui.off_key(layer, &format!("{} has all its layers", browser.pad));
    } else {
        ui.off_key(layer, &format!("Add as a layer of {}", browser.pad));
    }
    by += KEY_H.medium + 8.0;
    if let Some((share, words)) = &browser.splitting {
        let bar = [ax, by, about_w - 86.0, KEY_H.medium];
        ui.outline(bar, RADIUS.medium, ui.inks.line, 1.5);
        ui.fill(
            [
                ax,
                by,
                (about_w - 86.0) * share.clamp(0.0, 1.0),
                KEY_H.medium,
            ],
            RADIUS.medium,
            ui.inks.accent,
        );
        ui.label(words, bar, 13.0, ui.inks.ink);
        ui.button(
            [ax + about_w - 78.0, by, 78.0, KEY_H.medium],
            "Stop",
            false,
            Spot::Split,
        );
    } else if browser.can_split && live {
        ui.button(
            [ax, by, about_w, KEY_H.medium],
            "Split into vocals, drums, bass, other",
            false,
            Spot::Split,
        );
    }
}

/// A sound whose file is gone: says so where its outline would be, and offers to find it.
fn missing_file(ui: &mut Ui, [ax, y, about_w, _]: [f32; 4]) {
    let wave = [ax, y, about_w, 110.0];
    ui.outline(wave, RADIUS.medium, ui.inks.accent, 1.5);
    ui.label(
        "The file is not in the project folder",
        wave,
        13.0,
        ui.inks.ink,
    );
    let by = y + 122.0;
    let half = (about_w - 8.0) / 2.0;
    ui.off_key([ax, by, half, KEY_H.medium], "Hear");
    ui.off_key([ax + half + 8.0, by, half, KEY_H.medium], "Put on a pad");
    ui.button(
        [ax, by + KEY_H.medium + 8.0, about_w, KEY_H.medium],
        "Find the file…",
        true,
        Spot::FindFile,
    );
}

/// A sound of the Library: where it is, its outline once heard, and a key to bring it in.
/// At the foot, the samples folder the Library also looks in.
fn shelf(ui: &mut Ui, browser: &Browser, [ax, y, about_w, h]: [f32; 4]) {
    let chosen = browser.chosen.and_then(|at| browser.rows.get(at));
    let wave = [ax, y + 60.0, about_w, 110.0];
    let by = y + 182.0;
    let half = (about_w - 8.0) / 2.0;
    if let Some(chosen) = chosen {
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
        ui.outline(wave, RADIUS.medium, ui.inks.line, 1.5);
        match &browser.peaks {
            Some(peaks) => {
                let shape = outline(
                    peaks,
                    0.0,
                    1.0,
                    [ax + 10.0, wave[1] + 55.0, about_w - 20.0, 46.0],
                );
                ui.path(&shape, ui.inks.ink, None);
            }
            None => ui.label("Tap to hear it", wave, 13.0, ui.inks.dim),
        }
        ui.hit(wave, Spot::Hear);
        let hear = [ax, by, half, KEY_H.medium];
        let ink = ui.face(hear, false);
        play_mark(
            ui,
            ax + half / 2.0 - 26.0,
            by + KEY_H.medium / 2.0,
            6.0,
            ink,
        );
        ui.text(
            "Hear",
            ax + half / 2.0 - 14.0,
            by + KEY_H.medium / 2.0 + 5.4,
            15.0,
            ink,
            0.0,
            half,
        );
        ui.hit(hear, Spot::Hear);
        let put = [ax + half + 8.0, by, half, KEY_H.medium];
        match &browser.place {
            Some(pad) => ui.button(put, &format!("Bring onto {pad}"), false, Spot::Place),
            None => ui.off_key(put, "Every pad is full"),
        }
        ui.text(
            "A copy goes into this project, so it never goes missing",
            ax,
            by + KEY_H.medium + 24.0,
            13.0,
            ui.inks.dim,
            0.0,
            about_w,
        );
    } else {
        let words = "Sounds from your other projects, and your samples folder";
        ui.text(words, ax, y + 22.0, 15.0, ui.inks.ink, 0.0, about_w);
    }
    let words = match &browser.samples {
        Some(folder) => format!("Samples folder: {folder}"),
        None => "Choose a samples folder…".to_owned(),
    };
    ui.button(
        [ax, y + h - KEY_H.medium, about_w, KEY_H.medium],
        &words,
        browser.samples.is_none(),
        Spot::SamplesFolder,
    );
}

/// The play key's triangle, centred on a point.
fn play_mark(ui: &mut Ui, cx: f32, cy: f32, size: f32, color: Color) {
    ui.path(
        &[
            (cx - size * 0.7, cy - size),
            (cx + size, cy),
            (cx - size * 0.7, cy + size),
        ],
        color,
        None,
    );
}
