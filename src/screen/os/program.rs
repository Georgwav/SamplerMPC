//! The Program tab: every value of the selected pad, on cards.

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub name: String,
    pub knobs: Vec<Knob>,
}

pub(super) fn program_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    // Which pad: step through them, or pick one on Main.
    let head = 44.0;
    ui.button([x, y + 2.0, 36.0, 34.0], "<", false, Spot::PadBy(-1));
    ui.text(
        &view.chosen.label,
        x + 50.0,
        y + 26.0,
        15.0,
        ui.inks.dim,
        0.0,
        44.0,
    );
    ui.text(
        &view.chosen.name,
        x + 94.0,
        y + 27.0,
        20.0,
        ui.inks.ink,
        0.0,
        250.0,
    );
    ui.button([x + 350.0, y + 2.0, 36.0, 34.0], ">", false, Spot::PadBy(1));
    if !view.chosen.used {
        ui.text(
            "Empty pad: its own values show once a sound is on it",
            x + 404.0,
            y + 26.0,
            14.0,
            ui.inks.dim,
            0.0,
            w - 404.0,
        );
    }
    let cards = &view.cards;
    if cards.is_empty() {
        return;
    }
    let columns = if w >= 900.0 { 4 } else { 2 };
    let rows = cards.len().div_ceil(columns);
    let card_w = (w - GAP * (columns - 1) as f32) / columns as f32;
    let top = y + head;
    let card_h = (h - head - GAP * (rows - 1) as f32) / rows as f32;
    for (number, card) in cards.iter().enumerate() {
        let (column, row) = (number % columns, number / columns);
        let rect = [
            x + column as f32 * (card_w + GAP),
            top + row as f32 * (card_h + GAP),
            card_w,
            card_h,
        ];
        ui.outline(rect, 14.0, ui.inks.line, 1.5);
        let [cx, cy, cw, ch] = rect;
        ui.caption(&card.name.to_uppercase(), cx + 14.0, cy + 20.0, cw - 28.0);
        let rows = card.knobs.len().max(3) as f32;
        let step = ((ch - 30.0) / rows).min(52.0);
        for (index, knob) in card.knobs.iter().enumerate() {
            ui.slide(
                [
                    cx + 14.0,
                    cy + 26.0 + index as f32 * step,
                    cw - 28.0,
                    step - 4.0,
                ],
                &knob.name,
                &knob.value,
                knob.share,
                index,
                Spot::Knob {
                    card: number,
                    index,
                },
            );
        }
    }
}
