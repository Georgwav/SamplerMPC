//! The Grid tab: the step grid of the sixteen pads, or the piano roll of one.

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
}

/// The piano roll: the selected pad's sound at sixteen pitches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keys {
    /// From the top row down.
    pub names: Vec<String>,
    pub color: u8,
}

pub(super) fn grid_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let grid = &view.grid;
    let names = (w * 0.15).clamp(110.0, 160.0);
    let keys = grid.keys.as_ref();
    if keys.is_some() {
        ui.button([x, y, 92.0, 34.0], "Lower", false, Spot::Octave(-1));
        ui.button([x + 98.0, y, 92.0, 34.0], "Higher", false, Spot::Octave(1));
        ui.label(
            &format!("{}  {}", view.chosen.label, view.chosen.name),
            [x + 196.0, y, 106.0, 34.0],
            13.0,
            ui.inks.dim,
        );
    } else {
        for bank in 0..8 {
            let rect = [x + bank as f32 * 38.0, y, 34.0, 34.0];
            let name = char::from(b'A' + bank as u8).to_string();
            ui.button(rect, &name, bank == view.bank, Spot::Bank(bank));
        }
    }
    ui.button(
        [x + 8.0 * 38.0 + 6.0, y, 76.0, 34.0],
        "Notes",
        keys.is_some(),
        Spot::Notes,
    );
    // The length and the paging at the right.
    let right = x + w;
    let bars = match view.sequence.bars {
        Some(1) => "1 bar".to_owned(),
        Some(bars) => format!("{bars} bars"),
        None => "Free".to_owned(),
    };
    ui.button([right - 34.0, y, 34.0, 34.0], "+", false, Spot::Bars(1));
    ui.label(&bars, [right - 118.0, y, 84.0, 34.0], 15.0, ui.inks.ink);
    ui.button([right - 152.0, y, 34.0, 34.0], "-", false, Spot::Bars(-1));
    if grid.total > grid.steps && grid.bar > 0 {
        let first = grid.from / grid.bar + 1;
        let last = (grid.from + grid.steps).div_ceil(grid.bar);
        let at = right - 172.0;
        ui.button([at - 34.0, y, 34.0, 34.0], ">", false, Spot::Page(1));
        ui.label(
            &format!("Bars {first}-{last}"),
            [at - 132.0, y, 98.0, 34.0],
            13.0,
            ui.inks.dim,
        );
        ui.button([at - 166.0, y, 34.0, 34.0], "<", false, Spot::Page(-1));
    }
    let lane = (h * 0.16).clamp(48.0, 84.0);
    let top = y + 34.0 + GAP;
    let tall = h - 34.0 - GAP - lane - 10.0;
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
        ui.fill(
            [sx, top - 4.0, step_w, tall + lane + 14.0],
            3.0,
            mix(ui.inks.back, ui.inks.accent, 0.3),
        );
    }
    for (index, hits) in grid.hits.iter().enumerate().take(16) {
        let ry = top + index as f32 * row;
        let pad = &view.pads[index];
        let color = pad_color(keys.map_or(pad.color, |keys| keys.color));
        let name_rect = [x, ry, names - 8.0, row];
        if let Some(keys) = keys {
            // A key of the piano roll: black keys darker, each plays its note.
            let name = keys.names.get(index).map_or("", String::as_str);
            let black = name.contains('#');
            let fill = if ui.over(name_rect) {
                ui.inks.line
            } else if black {
                ui.inks.back
            } else {
                ui.inks.tile
            };
            ui.fill([x, ry + 1.0, names - 8.0, row - 2.0], radius + 2.0, fill);
            let size = (row * 0.6).clamp(9.5, 14.0);
            let ink = if black { ui.inks.dim } else { ui.inks.ink };
            ui.text(
                name,
                x + 10.0,
                ry + row / 2.0 + size * 0.36,
                size,
                ink,
                0.0,
                names - 20.0,
            );
            ui.hit(name_rect, Spot::Key(index));
            for (step, level) in hits.iter().enumerate() {
                let sx = cells[0] + step as f32 * step_w;
                let cell = [sx + 1.5, ry + 1.5, step_w - 3.0, row - 3.0];
                let fill = if *level > 0.0 {
                    mix(ui.inks.back, color, 0.4 + 0.6 * level)
                } else if black {
                    mix(ui.inks.back, ui.inks.tile, 0.5)
                } else if grid.beat > 0 && (grid.from + step).is_multiple_of(grid.beat) {
                    mix(ui.inks.tile, ui.inks.line, 0.55)
                } else {
                    ui.inks.tile
                };
                ui.fill(cell, radius, fill);
            }
            continue;
        }
        let chosen = view.pad == Some(index);
        if chosen {
            ui.fill(
                [x, ry + 1.0, names - 8.0, row - 2.0],
                radius + 2.0,
                ui.inks.ink,
            );
        } else if ui.over(name_rect) {
            ui.fill(
                [x, ry + 1.0, names - 8.0, row - 2.0],
                radius + 2.0,
                ui.inks.line,
            );
        }
        let ink = match (chosen, pad.used) {
            (true, _) => ui.inks.back,
            (false, true) => ui.inks.ink,
            _ => ui.inks.dim,
        };
        let dot = (row * 0.18).min(4.5);
        let lit = mix(
            color,
            rgb(design::color("color.light.white")),
            pad.lit * 0.7,
        );
        ui.fill(
            [x + 8.0, ry + row / 2.0 - dot, dot * 2.0, dot * 2.0],
            dot,
            if pad.used { lit } else { ui.inks.line },
        );
        let size = (row * 0.6).clamp(9.5, 14.0);
        let label = format!(
            "{:02} {}",
            index + 1,
            if pad.used { pad.name.as_str() } else { "" }
        );
        ui.text(
            &label,
            x + 18.0,
            ry + row / 2.0 + size * 0.36,
            size,
            ink,
            0.0,
            names - 32.0,
        );
        ui.hit(name_rect, Spot::Row(index));
        for (step, level) in hits.iter().enumerate() {
            let sx = cells[0] + step as f32 * step_w;
            let cell = [sx + 1.5, ry + 1.5, step_w - 3.0, row - 3.0];
            if *level > 0.0 {
                let fill = if pad.mute {
                    ui.inks.dim
                } else {
                    mix(ui.inks.back, color, 0.4 + 0.6 * level)
                };
                ui.fill(cell, radius, fill);
            } else {
                let beat = grid.beat > 0 && (grid.from + step).is_multiple_of(grid.beat);
                let empty = if beat {
                    mix(ui.inks.tile, ui.inks.line, 0.55)
                } else {
                    ui.inks.tile
                };
                ui.fill(cell, radius, empty);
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
    if let Some((px, py)) = ui.pointer
        && inside(cells, px, py)
        && let Some((row_at, step)) = (Hit { rect: cells, spot }).cell(px, py)
    {
        let sx = cells[0] + (step - grid.from) as f32 * step_w;
        let cell = [
            sx + 0.5,
            top + row_at as f32 * row + 0.5,
            step_w - 1.0,
            row - 1.0,
        ];
        ui.outline(cell, radius, ui.inks.ink, 1.5);
    }
    ui.hit(cells, spot);
    // How hard each hit of the selected pad is: bars to pull up and down.
    let lane_rect = [cells[0], top + tall + 10.0, cells[2], lane];
    ui.outline(lane_rect, 8.0, ui.inks.line, 1.5);
    ui.caption("HOW HARD", x, lane_rect[1] + 14.0, names - 12.0);
    if !grid.lane.is_empty() {
        ui.text(
            &view.chosen.label,
            x,
            lane_rect[1] + 34.0,
            13.0,
            ui.inks.ink,
            0.0,
            names - 12.0,
        );
        let color = pad_color(match keys {
            Some(keys) => keys.color,
            None => view.pad.map_or(0, |pad| view.pads[pad].color),
        });
        for (step, level) in grid.lane.iter().enumerate() {
            if *level > 0.0 {
                let sx = cells[0] + step as f32 * step_w;
                let bar = (lane - 12.0) * level;
                let bw = (step_w * 0.45).max(2.0);
                let rect = [
                    sx + (step_w - bw) / 2.0,
                    lane_rect[1] + lane - 6.0 - bar,
                    bw,
                    bar,
                ];
                ui.fill(rect, bw.min(4.0) / 2.0, color);
            }
        }
    }
    ui.hit(
        [lane_rect[0], lane_rect[1] + 6.0, lane_rect[2], lane - 12.0],
        Spot::Lane {
            from: grid.from,
            steps: grid.steps,
        },
    );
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
}
