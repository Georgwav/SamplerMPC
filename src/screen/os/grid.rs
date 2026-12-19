//! The Grid tab: the step grid of the sixteen pads, or the piano roll of one.
//! Every control says what it does by how it looks: a cell shows the hit a click will add,
//! a row shows it plays, the lane's bars have handles to pull, and keys that can't do
//! anything right now are drawn faint and can't be pressed.

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    /// The first step shown, and how many.
    pub from: usize,
    pub steps: usize,
    pub total: usize,
    /// Steps in a bar and in a beat.
    pub bar: usize,
    pub beat: usize,
    /// For each of the sixteen pads, how loud each step shown is; 0 for none.
    pub hits: Vec<Vec<f32>>,
    pub now: Option<usize>,
    /// How hard the selected pad plays at each step shown.
    pub lane: Vec<f32>,
    /// Shown as notes of the selected pad instead of the sixteen pads.
    pub keys: Option<Keys>,
    /// How far after the start of its cell each hit was played, 0 to 1.
    pub late: Vec<Vec<f32>>,
    /// What the cells and recorded hits snap to, by its place in SNAP_NAMES.
    pub snap: usize,
    /// How many hits the selected pad has in the whole sequence.
    pub pad_hits: usize,
    /// Whether the sequence can be doubled: whole bars, 32 or fewer.
    pub can_double: bool,
    /// For each hit shown: how likely it plays, 0 to 1, and how many times it plays in its step.
    pub marks: Vec<Vec<(f32, u8)>>,
    /// In the piano roll: how many cells each note lasts.
    pub lengths: Vec<Vec<f32>>,
    /// What the lane under the grid shows and sets, by its place in LANES.
    pub lane_kind: usize,
    /// Where the off-beat sixteenth falls: 0.5 is straight, 0.75 the most swing.
    pub swing: f64,
}

/// What the lane under the grid can show and set for the selected pad's hits,
/// named as the STEPS page names them.
pub const LANES: [&str; 4] = ["Strength", "Chance", "Roll", "Length"];

/// How long a hit can last, in sixteenths: the Length knob's choices and the Length lane's.
pub const NOTE_LENGTHS: [u32; 8] = [1, 2, 3, 4, 6, 8, 12, 16];

/// Where a hit `sixteenths` long stands in the Length lane: the shortest is a low bar, never none.
pub fn length_level(sixteenths: u32) -> f32 {
    let at = NOTE_LENGTHS
        .iter()
        .position(|one| *one >= sixteenths)
        .unwrap_or(NOTE_LENGTHS.len() - 1);
    (at + 1) as f32 / NOTE_LENGTHS.len() as f32
}

/// The length, in sixteenths, at a level of the Length lane.
pub fn length_at(level: f32) -> u32 {
    let count = NOTE_LENGTHS.len();
    let at = (level * count as f32).round().clamp(1.0, count as f32) as usize;
    NOTE_LENGTHS[at - 1]
}

/// A length in sixteenths as a musician says it: "1/16", "1/8", "3/16" ... "1 bar".
pub fn length_words(sixteenths: u32) -> String {
    if sixteenths == 16 {
        return "1 bar".into();
    }
    let mut over = 16;
    let mut part = sixteenths.max(1);
    while part.is_multiple_of(2) && over > 1 {
        part /= 2;
        over /= 2;
    }
    format!("{part}/{over}")
}

/// A lane value as words: strength, percent, times or sixteenths.
pub fn lane_words(kind: usize, level: f32) -> String {
    match kind {
        1 => format!("{:.0}%", level * 100.0),
        2 => format!("{}x", (level * 8.0).round().max(1.0)),
        3 => length_words(length_at(level)),
        _ => format!("{:.0}%", level * 100.0),
    }
}

/// What each lane sets, in two plain words: written under its name on its key.
pub const LANE_MEANS: [&str; 4] = ["how hard", "how often", "repeats", "how long"];

/// What each lane does and how to change it: shown in the lane while it is empty, and said
/// under the page when its key is pressed.
pub const LANE_HELP: [&str; 4] = [
    "Strength: how hard each hit plays. Drag a bar up for harder, down for softer",
    "Chance: how often each hit plays. Drag a bar down and the hit comes and goes",
    "Roll: quick repeats inside one step. Drag a bar up for more",
    "Length: how long each hit rings. Tap a bar for the next length, or drag it",
];

/// A lane value said in full, for the line under the page: the lane's name, the value, and
/// what that value does to the hit.
pub fn lane_says(kind: usize, level: f32) -> String {
    let name = LANES[kind.min(LANES.len() - 1)];
    let value = lane_words(kind, level);
    match kind {
        1 => {
            let percent = (level * 100.0).round() as u32;
            match percent {
                100.. => format!("{name} {value}: always plays"),
                45..=55 => format!("{name} {value}: plays about half the time"),
                _ => {
                    let times = (percent as f32 / 10.0).round().max(1.0);
                    format!("{name} {value}: plays about {times} times in 10")
                }
            }
        }
        2 => {
            const COUNTS: [&str; 8] = [
                "one", "two", "three", "four", "five", "six", "seven", "eight",
            ];
            match (level * 8.0).round().clamp(1.0, 8.0) as usize {
                1 => format!("{name} {value}: one hit, no repeats"),
                times => format!(
                    "{name} {value}: {} quick hits in this step",
                    COUNTS[times - 1]
                ),
            }
        }
        3 => format!("{name} {value}"),
        _ if level >= 0.995 => format!("{name} {value}, as hard as it goes"),
        _ => format!("{name} {value}"),
    }
}

/// What the cells and recorded hits snap to, coarse to fine; the last one leaves them as played.
pub const SNAP_NAMES: [&str; 5] = ["1/8", "1/16", "1/16T", "1/32", "Off"];

/// The keys of the edit row, for the selected pad's hits or the whole sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridTool {
    Clear,
    Earlier,
    Later,
    /// Moves the hits onto the snap.
    FixTiming,
    /// Twice as long, playing what is there twice.
    Double,
}

/// The piano roll: the selected pad's sound at sixteen pitches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keys {
    /// From the top row down.
    pub names: Vec<String>,
    pub color: u8,
    /// Whether the notes can go an octave lower, or higher.
    pub lower: bool,
    pub higher: bool,
}

/// The row of keys above the grid: a caption over each group, as on the Main tab.
const HEAD: f32 = 54.0;
/// The edit row under it: the snap, then keys for the selected pad's hits.
const TOOLS: f32 = 30.0;

pub(super) fn grid_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let grid = &view.grid;
    let names = (w * 0.15).clamp(110.0, 160.0);
    let keys = grid.keys.as_ref();
    head(ui, view, [x, y, w]);
    tools(ui, view, [x, y + HEAD + 8.0, w]);
    let lane = (h * 0.16).clamp(84.0, 104.0);
    let top = y + HEAD + 8.0 + TOOLS + 10.0;
    let tall = h - (top - y) - lane - 10.0;
    let row = tall / 16.0;
    let cells = [x + names, top, w - names, tall];
    let step_w = cells[2] / grid.steps.max(1) as f32;
    let radius = (row * 0.22).min(4.0);
    // The step playing now, lit right down through the lane.
    if let Some(now) = grid
        .now
        .filter(|now| (grid.from..grid.from + grid.steps).contains(now))
    {
        let sx = cells[0] + (now - grid.from) as f32 * step_w;
        // Brighter while recording, so it's plain that what is played is written down.
        let strength = if view.recording { 0.6 } else { 0.3 };
        ui.fill(
            [sx, top - 4.0, step_w, tall + lane + 14.0],
            3.0,
            mix(ui.inks.back, ui.inks.accent, strength),
        );
    }
    if view.recording {
        ui.outline(
            [cells[0] - 4.0, top - 4.0, cells[2] + 8.0, tall + 8.0],
            8.0,
            ui.inks.accent,
            2.0,
        );
    }
    let light = ui.inks.light;
    let row_color = |index: usize| {
        pad_color(
            keys.map_or(view.pads.get(index).map_or(0, |pad| pad.color), |keys| {
                keys.color
            }),
            light,
        )
    };
    for (index, hits) in grid.hits.iter().enumerate().take(16) {
        let ry = top + index as f32 * row;
        let color = row_color(index);
        let name_rect = [x, ry, names - 8.0, row];
        let face = [x, ry + 1.0, names - 8.0, row - 2.0];
        let size = (row * 0.6).clamp(9.5, 14.0);
        let base = ry + row / 2.0 + size * 0.36;
        let over = ui.over(name_rect);
        // Each row's name plays it: shown by a play mark when the pointer is on it.
        let (black, ink) = if let Some(keys) = keys {
            // A key of the piano roll, black keys darker.
            let name = keys.names.get(index).map_or("", String::as_str);
            let black = name.contains('#');
            let fill = match (over, black) {
                (true, _) => ui.inks.line,
                (false, true) => ui.inks.back,
                (false, false) => ui.inks.tile,
            };
            ui.fill(face, radius + 2.0, fill);
            let ink = if black { ui.inks.dim } else { ui.inks.ink };
            ui.text(name, x + 10.0, base, size, ink, 0.0, names - 40.0);
            ui.hit(name_rect, Spot::Key(index));
            (black, ink)
        } else {
            let pad = &view.pads[index];
            let chosen = view.pad == Some(index);
            if chosen {
                ui.fill(face, radius + 2.0, ui.inks.ink);
            } else if over {
                ui.fill(face, radius + 2.0, ui.inks.line);
            }
            let ink = match (chosen, pad.used) {
                (true, _) => ui.inks.back,
                (false, true) => ui.inks.ink,
                _ => ui.inks.dim,
            };
            // The pad's colour, swelling with a ring while it plays.
            let dot = (row * 0.18).min(4.5);
            let (cx, cy) = (x + 6.0 + dot, ry + row / 2.0);
            if pad.lit > 0.05 && pad.used {
                let ring = dot + 2.0 + 2.0 * pad.lit;
                ui.outline(
                    [cx - ring, cy - ring, ring * 2.0, ring * 2.0],
                    ring,
                    mix(ui.inks.back, color, pad.lit),
                    1.5,
                );
            }
            ui.fill(
                [cx - dot, cy - dot, dot * 2.0, dot * 2.0],
                dot,
                if pad.used { color } else { ui.inks.line },
            );
            let label = format!(
                "{} {}",
                crate::app::App::label_of(view.bank * crate::project::model::PADS_PER_BANK + index),
                if pad.used { pad.name.as_str() } else { "" }
            );
            // Clear of the dot at its biggest, so every row's words start on one line.
            ui.text(&label, x + 22.0, base, size, ink, 0.0, names - 52.0);
            // A muted pad says so where its play mark goes.
            if pad.mute && !over {
                ui.text("M", x + names - 22.0, base, size * 0.9, ink, 0.5, 14.0);
            }
            ui.hit(name_rect, Spot::Row(index));
            (false, ink)
        };
        if over {
            let (cx, cy, half) = (
                x + names - 22.0,
                ry + row / 2.0,
                (row * 0.2).clamp(3.5, 5.5),
            );
            ui.path(
                &[
                    (cx - half * 0.8, cy - half),
                    (cx + half, cy),
                    (cx - half * 0.8, cy + half),
                ],
                ink,
                None,
            );
        }
        let muted = keys.is_none() && view.pads[index].mute;
        let lates = grid.late.get(index);
        for (step, level) in hits.iter().enumerate() {
            let sx = cells[0] + step as f32 * step_w;
            let mut cell = [sx + 1.5, ry + 1.5, step_w - 3.0, row - 3.0];
            // A hit played after the line sits later in its cell, so its timing shows.
            if *level > 0.0 {
                let late = lates
                    .and_then(|late| late.get(step))
                    .copied()
                    .unwrap_or(0.0);
                let by = (step_w - 3.0) * 0.5 * late;
                cell = [cell[0] + by, cell[1], cell[2] - by, cell[3]];
            }
            let fill = if *level > 0.0 {
                if muted {
                    ui.inks.dim
                } else {
                    mix(ui.inks.back, color, 0.4 + 0.6 * level)
                }
            } else if black {
                mix(ui.inks.back, ui.inks.tile, 0.5)
            } else if grid.beat > 0 && (grid.from + step).is_multiple_of(grid.beat) {
                mix(ui.inks.tile, ui.inks.line, 0.55)
            } else {
                ui.inks.tile
            };
            let (chance, ratchet) = grid
                .marks
                .get(index)
                .and_then(|marks| marks.get(step))
                .copied()
                .unwrap_or((1.0, 1));
            if *level > 0.0 && chance < 1.0 {
                // A hit that only sometimes plays is only partly filled, from the bottom.
                let [cx, cy, cw, ch] = cell;
                ui.fill(cell, radius, ui.inks.tile);
                let high = (ch * chance).max(2.0);
                ui.fill([cx, cy + ch - high, cw, high], radius, fill);
                ui.outline(cell, radius, fill, 1.5);
            } else {
                ui.fill(cell, radius, fill);
            }
            if *level > 0.0 && ratchet > 1 {
                // A hit that repeats in its step is cut into that many parts.
                let [cx, cy, cw, ch] = cell;
                for part in 1..ratchet {
                    let px = cx + cw * f32::from(part) / f32::from(ratchet);
                    ui.fill([px - 0.75, cy + 2.0, 1.5, ch - 4.0], 0.75, ui.inks.back);
                }
            }
        }
        // A note in the piano roll lasts as long as its bar runs on, over the cells after it.
        for (step, level) in hits.iter().enumerate() {
            let length = grid
                .lengths
                .get(index)
                .and_then(|lengths| lengths.get(step))
                .copied()
                .unwrap_or(0.0);
            if *level <= 0.0 || length <= 1.0 {
                continue;
            }
            let sx = cells[0] + step as f32 * step_w + 1.5;
            let run = (length * step_w - 3.0).min(cells[0] + cells[2] - sx);
            let fill = mix(ui.inks.back, color, 0.4 + 0.6 * level);
            if keys.is_some() {
                ui.fill([sx, ry + 1.5, run, row - 3.0], radius, fill);
            } else {
                // A pad's hit keeps its cell; how long it rings on is a bar through the cells after.
                let from = sx + step_w - 4.5;
                let thin = (row * 0.24).max(3.0);
                ui.fill(
                    [from, ry + (row - thin) / 2.0, sx + run - from, thin],
                    thin / 2.0,
                    fill,
                );
            }
        }
    }
    // A line at the start of every bar.
    if grid.bar > 0 {
        for step in (1..grid.steps).filter(|step| (grid.from + step).is_multiple_of(grid.bar)) {
            let sx = cells[0] + step as f32 * step_w;
            ui.fill([sx - 1.0, top, 2.0, tall], 1.0, ui.inks.dim);
        }
    }
    let spot = Spot::Cells {
        from: grid.from,
        steps: grid.steps,
    };
    // The cell under the pointer shows what a click does: a faint hit where there is none,
    // an emptied cell ringed in its colour where there is one.
    if let Some((px, py)) = ui.pointer
        && inside(cells, px, py)
        && let Some((row_at, step)) = (Hit { rect: cells, spot }).cell(px, py)
    {
        let sx = cells[0] + (step - grid.from) as f32 * step_w;
        let cell = [
            sx + 1.5,
            top + row_at as f32 * row + 1.5,
            step_w - 3.0,
            row - 3.0,
        ];
        let color = row_color(row_at);
        let there = grid
            .hits
            .get(row_at)
            .and_then(|hits| hits.get(step - grid.from))
            .is_some_and(|level| *level > 0.0);
        if there {
            ui.fill(cell, radius, ui.inks.tile);
            ui.outline(cell, radius, color, 1.5);
        } else {
            ui.fill(cell, radius, mix(ui.inks.tile, color, 0.45));
        }
    }
    ui.hit(cells, spot);
    velocity_lane(
        ui,
        view,
        [cells[0], top + tall + 10.0, cells[2], lane],
        [x, names],
    );
}

/// The keys above the grid, each group named above it: what the rows are, the bank or the
/// octave, which bars are shown, and how long the sequence is.
fn head(ui: &mut Ui, view: &View, [x, y, w]: [f32; 3]) {
    let grid = &view.grid;
    let top = y + 18.0;
    let caption = y + 10.0;
    let narrow = w < 720.0;
    // Pads or Notes: both shown, the one on screen filled in.
    let switch_w = if narrow { 112.0 } else { 136.0 };
    ui.caption("ROWS", x, caption, switch_w);
    ui.segments(
        [x, top, switch_w, KEY_H.medium],
        &["Pads", "Notes"],
        usize::from(grid.keys.is_some()),
        (true, 14.0),
        |pick| (pick != usize::from(grid.keys.is_some())).then_some(Spot::Notes),
    );
    let left = x + switch_w + GAP;
    // From the right: the length, then the bars shown.
    let right = x + w;
    let length = [right - 152.0, top, 152.0, KEY_H.medium];
    ui.caption("LENGTH", length[0], caption, length[2]);
    let bars = view.sequence.bars;
    let words = match bars {
        Some(1) => "1 bar".to_owned(),
        Some(bars) => format!("{bars} bars"),
        None => "Free".to_owned(),
    };
    stepper(
        ui,
        length,
        &words,
        (bars != Some(1), Spot::Bars(-1)),
        (bars != Some(64), Spot::Bars(1)),
    );
    // Swing, between a key for less and one for more; the off-beat hits lean later with it.
    let swing_w = if narrow { 112.0 } else { 136.0 };
    let swing = [length[0] - GAP - swing_w, top, swing_w, KEY_H.medium];
    ui.caption("SWING", swing[0], caption, swing_w);
    stepper(
        ui,
        swing,
        &format!("{:.0}%", grid.swing * 100.0),
        (grid.swing > 0.505, Spot::SwingBy(-1)),
        (grid.swing < 0.745, Spot::SwingBy(1)),
    );
    let mut end = swing[0] - GAP;
    if grid.total > grid.steps && grid.bar > 0 {
        let first = grid.from / grid.bar + 1;
        let last = (grid.from + grid.steps).div_ceil(grid.bar);
        let wide = if narrow { 72.0 } else { 152.0 };
        let shown = [end - wide, top, wide, KEY_H.medium];
        ui.caption("BARS SHOWN", shown[0], caption, wide);
        let words = if narrow {
            String::new()
        } else if first == last {
            format!("{first}")
        } else {
            format!("{first}–{last}")
        };
        stepper(
            ui,
            shown,
            &words,
            (grid.from > 0, Spot::Page(-1)),
            (grid.from + grid.steps < grid.total, Spot::Page(1)),
        );
        end = shown[0] - GAP;
    }
    match &grid.keys {
        Some(keys) => {
            // The octave shown, lowest to highest note, with a key either side to move it.
            let octave = [left, top, 34.0 * 2.0 + 104.0, KEY_H.medium];
            ui.caption("NOTES SHOWN", left, caption, octave[2]);
            let range = match (keys.names.last(), keys.names.first()) {
                (Some(low), Some(high)) => format!("{low}–{high}"),
                _ => String::new(),
            };
            stepper(
                ui,
                octave,
                &range,
                (keys.lower, Spot::Octave(-1)),
                (keys.higher, Spot::Octave(1)),
            );
        }
        None => {
            ui.caption("BANK", left, caption, 60.0);
            let each = ((end - left) / 8.0 - 4.0).clamp(16.0, KEY_H.medium);
            for bank in 0..8 {
                let rect = [left + bank as f32 * (each + 4.0), top, each, KEY_H.medium];
                ui.bank_key(rect, bank, view);
            }
        }
    }
}

/// The edit row: the snap as a row of choices, then keys that change the selected pad's hits.
/// A key that can't do anything right now is drawn faint.
fn tools(ui: &mut Ui, view: &View, [x, y, w]: [f32; 3]) {
    let grid = &view.grid;
    let h = TOOLS;
    let size = 13.0;
    let base = y + h / 2.0 + size * 0.36;
    // Snap is the size of a cell: the row says so where there is room for it.
    let (snap, snap_w) = if w < 900.0 {
        ("Snap", 44.0)
    } else {
        ("Snap · step size", 112.0)
    };
    ui.text(snap, x, base, size, ui.inks.dim, 0.0, snap_w);
    let each = if w < 720.0 { 40.0 } else { 52.0 };
    let snaps = [x + snap_w, y, each * SNAP_NAMES.len() as f32, h];
    ui.segments(snaps, &SNAP_NAMES, grid.snap, (true, size), |index| {
        Some(Spot::Snap(index))
    });
    let mut left = snaps[0] + snaps[2];
    left += GAP;
    let has = grid.pad_hits > 0;
    let keys: [(&str, bool, GridTool); 5] = [
        ("Clear", has, GridTool::Clear),
        ("< Earlier", has, GridTool::Earlier),
        ("Later >", has, GridTool::Later),
        (
            "Fix timing",
            has && grid.snap + 1 < SNAP_NAMES.len(),
            GridTool::FixTiming,
        ),
        ("Double beat", grid.can_double, GridTool::Double),
    ];
    // The pad's name says whose hits the first four keys change.
    let whose = if view.chosen.name.is_empty() {
        format!("{}:", view.chosen.label)
    } else {
        format!("{}:", view.chosen.name)
    };
    let named = (w * 0.12).clamp(70.0, 120.0);
    let room = x + w - left - named;
    let wide = (room / 5.0).min(110.0);
    let start = x + w - wide * 5.0;
    // Right against the keys it names.
    ui.text(
        &whose,
        start - 10.0,
        base,
        size,
        ui.inks.dim,
        1.0,
        named - 8.0,
    );
    for (index, (name, enabled, tool)) in keys.into_iter().enumerate() {
        let rect = [start + index as f32 * wide, y, wide - 4.0, h];
        ui.key(rect, name, enabled, Spot::Tool(tool));
    }
}

/// A value between a key to lower it and a key to raise it; bars shown page with arrows.
fn stepper(
    ui: &mut Ui,
    rect: [f32; 4],
    words: &str,
    (down, lower): (bool, Spot),
    (up, higher): (bool, Spot),
) {
    let paging = matches!(lower, Spot::Page(_));
    ui.stepper(rect, words, paging, (down, lower), (up, higher));
}

/// The selected pad's hits, one value each: how hard, how likely, how many times it plays,
/// or how long. Four keys on the left say which; each hit is a bar with a handle on top to pull it up or
/// down, and the value under the pointer is written above it.
fn velocity_lane(ui: &mut Ui, view: &View, lane: [f32; 4], [x, names]: [f32; 2]) {
    let grid = &view.grid;
    let [lx, ly, lw, lh] = lane;
    let step_w = lw / grid.steps.max(1) as f32;
    ui.outline(lane, RADIUS.medium, ui.inks.line, 1.5);
    // Two by two, so each key stays big enough to tap.
    let (wide, tall) = ((names - 16.0) / 2.0, (lh - 4.0) / 2.0);
    for (index, name) in LANES.iter().enumerate() {
        let rect = [
            x + (index % 2) as f32 * (wide + 4.0),
            ly + (index / 2) as f32 * (tall + 4.0),
            wide,
            tall,
        ];
        let on = index == grid.lane_kind;
        let ink = ui.face(rect, on);
        // Under each name, what it sets, where the key is wide enough for the words.
        if wide >= 62.0 {
            let [kx, ky, kw, kh] = rect;
            ui.label(name, [kx, ky + 3.0, kw, kh / 2.0], 13.0, ink);
            let faint = if on {
                mix(ui.inks.back, ui.inks.ink, 0.3)
            } else {
                ui.inks.dim
            };
            let means = [kx, ky + kh / 2.0 - 2.0, kw, kh / 2.0 - 2.0];
            ui.label(LANE_MEANS[index], means, 11.5, faint);
        } else {
            ui.label(name, rect, 12.5, ink);
        }
        if !on {
            ui.hit(rect, Spot::LaneKind(index));
        }
    }
    let help = LANE_HELP[grid.lane_kind.min(LANE_HELP.len() - 1)];
    let color = pad_color(
        match &grid.keys {
            Some(keys) => keys.color,
            None => view.pad.map_or(0, |pad| view.pads[pad].color),
        },
        ui.inks.light,
    );
    let spot = Spot::Lane {
        from: grid.from,
        steps: grid.steps,
    };
    let inner = [lx, ly + LANE_PAD, lw, lh - 2.0 * LANE_PAD];
    let under = ui
        .pointer
        .filter(|(px, py)| inside(inner, *px, *py))
        .and_then(|(px, py)| (Hit { rect: inner, spot }).cell(px, py))
        .map(|(_, step)| step - grid.from);
    if grid.lane.iter().all(|level| *level <= 0.0) {
        let who = if view.chosen.name.is_empty() {
            &view.chosen.label
        } else {
            &view.chosen.name
        };
        // An empty lane says what it is for: there is nothing in the way of the words.
        let half = [lx, ly + lh / 2.0 - 22.0, lw, 22.0];
        ui.label(help, half, 13.0, ui.inks.ink);
        let below = [lx, ly + lh / 2.0, lw, 22.0];
        let add = if grid.keys.is_some() {
            "Tap a cell to add a note"
        } else {
            "Tap a cell in its row to add one"
        };
        ui.label(
            &format!("{who} has no hits in these bars. {add}"),
            below,
            13.0,
            ui.inks.dim,
        );
    }
    for (step, level) in grid.lane.iter().enumerate() {
        if *level <= 0.0 {
            continue;
        }
        let over = under == Some(step);
        let sx = lx + step as f32 * step_w;
        let (floor, room) = lane_span(inner);
        let bar = room * level;
        let bw = (step_w * 0.3).clamp(2.0, 4.0);
        let cx = sx + step_w / 2.0;
        let head = floor - bar;
        ui.fill([cx - bw / 2.0, head, bw, bar], bw / 2.0, color);
        let knob = (step_w * 0.3).clamp(3.0, 6.0) + if over { 2.0 } else { 0.0 };
        ui.fill(
            [cx - knob, head - knob, knob * 2.0, knob * 2.0],
            knob,
            color,
        );
        // A length always shows where there is room, so a tap that steps it is read at once.
        let words = lane_words(grid.lane_kind, *level);
        let length_room = grid.lane_kind == 3 && measure(&TEXT, &words, 11.5) < step_w - 2.0;
        if over || length_room {
            ui.text(&words, cx, head - knob - 4.0, 12.0, ui.inks.ink, 0.5, 60.0);
        }
    }
    ui.hit(inner, spot);
}

const LANE_PAD: f32 = 6.0;

/// Where a lane's bars stand and how tall a full one is, in its touch area.
fn lane_span(inner: [f32; 4]) -> (f32, f32) {
    let [_, top, _, tall] = inner;
    (top + tall - 2.0, tall - 18.0)
}

/// How full a lane bar is when its handle is at `y`: the bar drawn there, not the area.
pub fn lane_level(inner: [f32; 4], y: f32) -> f32 {
    let (floor, room) = lane_span(inner);
    ((floor - y) / room.max(1.0)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::super::tests::view;
    use super::*;

    #[test]
    fn the_grid_maps_a_point_to_its_pad_and_step() {
        let (_, hits) = draw(&view(Tab::Grid), (1080, 800), 1.0);
        let cells = hits
            .iter()
            .find(|hit| matches!(hit.spot, Spot::Cells { .. }))
            .copied()
            .unwrap();
        let [x, y, w, h] = cells.rect;
        assert_eq!(cells.cell(x + 1.0, y + 1.0), Some((0, 0)));
        assert_eq!(cells.cell(x + w - 1.0, y + h - 1.0), Some((15, 31)));
        let step = w / 32.0;
        assert_eq!(cells.cell(x + step * 4.5, y + h / 16.0 * 2.5), Some((2, 4)));
    }

    fn spots(view: &View) -> Vec<Spot> {
        let (_, hits) = draw(view, (1080, 800), 1.0);
        hits.into_iter().map(|hit| hit.spot).collect()
    }

    #[test]
    fn only_the_view_not_shown_can_be_switched_to() {
        let pads = view(Tab::Grid);
        assert_eq!(
            spots(&pads).iter().filter(|s| **s == Spot::Notes).count(),
            1
        );
        let mut notes = pads.clone();
        notes.grid.keys = Some(Keys {
            names: vec!["C3".into(); 16],
            lower: true,
            higher: true,
            ..Keys::default()
        });
        assert_eq!(
            spots(&notes).iter().filter(|s| **s == Spot::Notes).count(),
            1
        );
    }

    #[test]
    fn keys_that_can_not_go_further_can_not_be_pressed() {
        let mut shown = view(Tab::Grid);
        shown.sequence.bars = Some(1);
        shown.grid.total = 128;
        shown.grid.from = 0;
        let here = spots(&shown);
        assert!(!here.contains(&Spot::Bars(-1)) && here.contains(&Spot::Bars(1)));
        assert!(!here.contains(&Spot::Page(-1)) && here.contains(&Spot::Page(1)));
        shown.grid.keys = Some(Keys {
            names: vec!["C3".into(); 16],
            lower: false,
            higher: true,
            ..Keys::default()
        });
        let here = spots(&shown);
        assert!(!here.contains(&Spot::Octave(-1)) && here.contains(&Spot::Octave(1)));
    }
}
