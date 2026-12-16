//! The Program tab: the selected pad's values on the left, the ones every pad shares on the right.
//! Each value looks like what it does: a slider is dragged, a row of choices is clicked,
//! and a value with many choices steps with arrows at its ends.

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub name: String,
    /// Notes and Timing: the same for every pad.
    pub shared: bool,
    pub controls: Vec<Control>,
    /// A short word at the top right, such as how many effects are in use.
    pub note: String,
    /// Layers: the hits each layer takes, from soft to hard, to draw as one bar.
    pub ranges: Vec<(u8, u8)>,
    /// Which layer is selected.
    pub range_at: usize,
}

/// One value on a card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Control {
    pub name: String,
    pub value: String,
    /// Where it stands, 0 to 1.
    pub share: f32,
    /// Every value it can take, for one picked from a few; empty for a slider.
    pub options: Vec<String>,
    /// A slider whose middle is "nothing", like pan: it fills out from the middle.
    pub middle: bool,
    /// False when it can't do anything yet, as on an empty pad.
    pub live: bool,
}

impl Control {
    /// Which option is chosen.
    pub fn at(&self) -> usize {
        let last = self.options.len().saturating_sub(1);
        ((self.share.clamp(0.0, 1.0) * last as f32).round() as usize).min(last)
    }
}

const HEAD: f32 = 44.0;
const ROW: f32 = 52.0;

pub(super) fn program_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let cards = &view.cards;
    let own: Vec<(usize, &Card)> = cards
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.shared)
        .collect();
    let shared: Vec<(usize, &Card)> = cards.iter().enumerate().filter(|(_, c)| c.shared).collect();
    let wide = w >= 900.0;
    // Wide: this pad's six cards in three columns, every pad's in a fourth.
    // Narrow: this pad's in two columns, every pad's in a row below.
    let columns = if wide { 4 } else { 2 };
    let card_w = (w - GAP * (columns - 1) as f32) / columns as f32;
    if wide {
        let mine = card_w * 3.0 + GAP * 2.0;
        pad_picker(ui, view, [x, y, mine, HEAD - 8.0]);
        heading(ui, "Every pad", [x + mine + GAP, y, card_w, HEAD - 8.0]);
        let rows = own.len().div_ceil(3).max(shared.len()).max(1);
        let card_h = (h - HEAD - GAP * (rows - 1) as f32) / rows as f32;
        for (place, (number, card)) in own.iter().enumerate() {
            let at = [
                x + (place % 3) as f32 * (card_w + GAP),
                y + HEAD + (place / 3) as f32 * (card_h + GAP),
                card_w,
                card_h,
            ];
            card_at(ui, card, *number, at);
        }
        for (place, (number, card)) in shared.iter().enumerate() {
            let at = [
                x + mine + GAP,
                y + HEAD + place as f32 * (card_h + GAP),
                card_w,
                card_h,
            ];
            card_at(ui, card, *number, at);
        }
        return;
    }
    pad_picker(ui, view, [x, y, w, HEAD - 8.0]);
    let own_rows = own.len().div_ceil(2);
    let shared_rows = shared.len().div_ceil(2);
    let rows = (own_rows + shared_rows).max(1);
    let heads = if shared.is_empty() { HEAD } else { HEAD * 2.0 };
    let card_h = (h - heads - GAP * (rows - 1) as f32) / rows as f32;
    let place_at = |place: usize, top: f32| {
        [
            x + (place % 2) as f32 * (card_w + GAP),
            top + (place / 2) as f32 * (card_h + GAP),
            card_w,
            card_h,
        ]
    };
    for (place, (number, card)) in own.iter().enumerate() {
        card_at(ui, card, *number, place_at(place, y + HEAD));
    }
    let below = y + HEAD + own_rows as f32 * (card_h + GAP);
    if !shared.is_empty() {
        heading(ui, "Every pad", [x, below, w, HEAD - 8.0]);
    }
    for (place, (number, card)) in shared.iter().enumerate() {
        card_at(ui, card, *number, place_at(place, below + HEAD));
    }
}

/// The title over a group of cards.
fn heading(ui: &mut Ui, words: &str, [x, y, w, h]: [f32; 4]) {
    ui.text(words, x, y + h / 2.0 + 7.0, 20.0, ui.inks.ink, 0.0, w);
}

/// The pad these values belong to, with arrows to the one before and after,
/// and a way to put a sound on it when it has none.
fn pad_picker(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let middle = y + h / 2.0;
    ui.arrow_key([x, y, h, h], false, Spot::PadBy(-1));
    ui.dots(
        &view.chosen.label,
        x + h + 12.0,
        middle + 8.0,
        22.0,
        ui.inks.accent,
        0.0,
        60.0,
    );
    let name = if view.chosen.used {
        view.chosen.name.as_str()
    } else {
        "Empty pad"
    };
    let name_x = x + h + 70.0;
    let room = (w - h * 2.0 - 280.0).max(80.0);
    let size = 20.0;
    ui.text(name, name_x, middle + 7.0, size, ui.inks.ink, 0.0, room);
    let next = name_x + (measure(&TEXT, name, size) + 16.0).min(room + 10.0);
    ui.arrow_key([next, y, h, h], true, Spot::PadBy(1));
    if !view.chosen.used {
        let left = next + h + GAP;
        let room = (x + w - left).min(190.0);
        if room > 90.0 {
            ui.button(
                [left, y, room, h],
                "Add a sound",
                false,
                Spot::Tab(Tab::Sounds),
            );
        }
    }
}

fn card_at(ui: &mut Ui, card: &Card, number: usize, rect: [f32; 4]) {
    ui.outline(rect, RADIUS.medium, ui.inks.line, 1.5);
    let [cx, cy, cw, ch] = rect;
    ui.caption(&card.name.to_uppercase(), cx + 14.0, cy + 20.0, cw - 28.0);
    if !card.note.is_empty() {
        ui.text(
            &card.note,
            cx + cw - 14.0,
            cy + 20.0,
            11.5,
            ui.inks.dim,
            1.0,
            cw * 0.6,
        );
    }
    let rows = card.controls.len().max(3) as f32;
    // The layers' bar takes what the controls leave, and gets slimmer on a short card.
    let bar = if card.ranges.len() > 1 {
        (ch - 30.0 - rows * 40.0).clamp(26.0, RANGES)
    } else {
        0.0
    };
    let step = ((ch - 30.0 - bar) / rows).min(ROW);
    for (index, control) in card.controls.iter().enumerate() {
        let at = [
            cx + 14.0,
            cy + 26.0 + index as f32 * step,
            cw - 28.0,
            step - 4.0,
        ];
        ui.control(at, control, (number, index));
    }
    if bar > 0.0 {
        let top = cy + 26.0 + rows * step;
        ranges(ui, card, number, [cx + 14.0, top, cw - 28.0, bar - 10.0]);
    }
}

/// Room under the controls for the layers' bar.
const RANGES: f32 = 58.0;

/// Every layer as a band across soft to hard, at the hits it plays: side by side when the
/// layers split the range, stacked when they all play together. Click one to pick it.
fn ranges(ui: &mut Ui, card: &Card, number: usize, [x, y, w, h]: [f32; 4]) {
    // Soft and Hard over the ends, where there is room for them.
    let small = if h >= 40.0 { 11.0 } else { 0.0 };
    if small > 0.0 {
        ui.text("Soft", x, y + small, small, ui.inks.dim, 0.0, w / 2.0);
        ui.text("Hard", x + w, y + small, small, ui.inks.dim, 1.0, w / 2.0);
    }
    let top = y + small + 6.0;
    let tall = h - small - 6.0;
    let count = card.ranges.len();
    let overlap = card.ranges.iter().enumerate().any(|(index, one)| {
        card.ranges[index + 1..]
            .iter()
            .any(|other| one.0 <= other.1 && other.0 <= one.1)
    });
    // Split: one row of bands side by side. Overlapping: a row each.
    let rows = if overlap { count } else { 1 };
    let row = tall / rows as f32;
    for (index, &(from, to)) in card.ranges.iter().enumerate() {
        let left = x + w * f32::from(from.saturating_sub(1)) / 127.0;
        let right = x + w * f32::from(to) / 127.0;
        let line = if overlap { index as f32 } else { 0.0 };
        let rect = [
            left,
            top + line * row,
            (right - left - 2.0).max(4.0),
            row - 2.0,
        ];
        let chosen = index == card.range_at;
        let ink = if chosen { ui.inks.ink } else { ui.inks.line };
        ui.fill(rect, 3.0, ink);
        if row >= 12.0 && rect[2] > 18.0 {
            let words = if chosen { ui.inks.back } else { ui.inks.ink };
            let size = (row - 4.0).min(11.0);
            ui.text(
                &(index + 1).to_string(),
                rect[0] + rect[2] / 2.0,
                rect[1] + rect[3] / 2.0 + size * 0.36,
                size,
                words,
                0.5,
                rect[2],
            );
        }
        ui.hit(
            rect,
            Spot::Choose {
                card: number,
                index: 0,
                pick: index,
            },
        );
    }
}

impl Ui {
    /// A small square key with an arrow, to step back or on.
    fn arrow_key(&mut self, rect: [f32; 4], right: bool, spot: Spot) {
        self.arrow(rect, right, true);
        self.hit(rect, spot);
    }

    fn arrow(&mut self, rect: [f32; 4], right: bool, live: bool) {
        let ink = if live {
            self.face(rect, false)
        } else {
            self.outline(rect, RADIUS.small, self.inks.line, 1.5);
            self.inks.line
        };
        let [x, y, w, h] = rect;
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let arm = (h * 0.16).clamp(3.5, 6.0);
        let side = if right { 1.0 } else { -1.0 };
        let points = [
            (cx - side * arm * 0.5, cy - arm),
            (cx + side * arm * 0.5, cy),
            (cx - side * arm * 0.5, cy + arm),
        ];
        self.path(&points, ink, Some(2.0));
    }

    fn control(&mut self, rect: [f32; 4], control: &Control, (card, index): (usize, usize)) {
        if control.options.is_empty() {
            self.slider_of(rect, control, index, Spot::Knob { card, index });
            return;
        }
        let [x, y, w, h] = rect;
        let name_w = (w * 0.34).min(96.0);
        let tall = (h - 6.0).clamp(20.0, 30.0);
        let row = [x + name_w, y + (h - tall) / 2.0, w - name_w, tall];
        let ink = if control.live {
            self.inks.dim
        } else {
            self.inks.line
        };
        self.text(
            &control.name,
            x,
            y + h / 2.0 + 5.0,
            14.0,
            ink,
            0.0,
            name_w - 6.0,
        );
        let size = 13.0;
        let fits = (2..=4).contains(&control.options.len()) && {
            let each = row[2] / control.options.len() as f32;
            control
                .options
                .iter()
                .all(|option| measure(&TEXT, option, size) + 10.0 <= each)
        };
        if fits {
            self.segments(row, control, (card, index), size);
        } else {
            self.stepper(row, control, (card, index), size);
        }
    }

    /// Every choice side by side, the chosen one filled in.
    fn segments(
        &mut self,
        rect: [f32; 4],
        control: &Control,
        (card, index): (usize, usize),
        size: f32,
    ) {
        let [x, y, w, h] = rect;
        let count = control.options.len();
        let each = w / count as f32;
        let chosen = control.at();
        self.outline(rect, RADIUS.small, self.inks.line, 1.5);
        for (pick, option) in control.options.iter().enumerate() {
            let cell = [x + pick as f32 * each, y, each, h];
            let ink = if !control.live {
                self.inks.line
            } else if pick == chosen {
                self.fill(cell, RADIUS.small, self.inks.ink);
                self.inks.back
            } else {
                if self.over(cell) {
                    self.fill(cell, RADIUS.small, self.inks.tile);
                }
                self.inks.ink
            };
            if pick > 0 && pick != chosen && pick != chosen + 1 {
                self.fill(
                    [cell[0] - 0.75, y + 6.0, 1.5, h - 12.0],
                    0.75,
                    self.inks.line,
                );
            }
            self.label(option, cell, size, ink);
            if control.live {
                self.hit(cell, Spot::Choose { card, index, pick });
            }
        }
    }

    /// The chosen value between arrows that step to the one before and after.
    fn stepper(
        &mut self,
        rect: [f32; 4],
        control: &Control,
        (card, index): (usize, usize),
        size: f32,
    ) {
        let [x, y, w, h] = rect;
        let at = control.at();
        let last = control.options.len() - 1;
        let back = [x, y, h, h];
        let on = [x + w - h, y, h, h];
        let can_back = control.live && at > 0;
        let can_on = control.live && at < last;
        self.arrow(back, false, can_back);
        self.arrow(on, true, can_on);
        let ink = if control.live {
            self.inks.ink
        } else {
            self.inks.line
        };
        self.label(&control.value, [x + h, y, w - h * 2.0, h], size + 1.0, ink);
        if can_back {
            self.hit(
                back,
                Spot::Choose {
                    card,
                    index,
                    pick: at - 1,
                },
            );
        }
        if can_on {
            self.hit(
                on,
                Spot::Choose {
                    card,
                    index,
                    pick: at + 1,
                },
            );
        }
    }

    /// A value dragged along a bar: its name, its number, and a handle on the bar.
    /// One with a middle fills out from the middle.
    fn slider_of(&mut self, rect: [f32; 4], control: &Control, color: usize, spot: Spot) {
        let [x, y, w, h] = rect;
        let live = control.live;
        let over = live && self.over(rect);
        let color = if live {
            dial_color(color, self.inks.light)
        } else {
            self.inks.line
        };
        let (name_ink, value_ink) = if live {
            (self.inks.dim, self.inks.ink)
        } else {
            (self.inks.line, self.inks.line)
        };
        self.text(&control.name, x, y + 16.0, 14.0, name_ink, 0.0, w * 0.5);
        self.dots(
            &control.value,
            x + w,
            y + 18.0,
            22.0,
            value_ink,
            1.0,
            w * 0.5,
        );
        let thick = if over { 7.0 } else { 4.5 };
        let line = y + h - 10.0;
        self.fill(
            [x, line - thick / 2.0, w, thick],
            thick / 2.0,
            self.inks.line,
        );
        let share = control.share.clamp(0.0, 1.0);
        let (from, to) = if control.middle {
            (share.min(0.5), share.max(0.5))
        } else {
            (0.0, share)
        };
        if live && to > from {
            self.fill(
                [x + w * from, line - thick / 2.0, w * (to - from), thick],
                thick / 2.0,
                color,
            );
        }
        if control.middle {
            self.fill(
                [x + w / 2.0 - 1.0, line - 7.0, 2.0, 14.0],
                1.0,
                self.inks.dim,
            );
        }
        if live {
            let knob = if over { 9.0 } else { 6.5 };
            let at = x + w * share;
            self.fill(
                [at - knob, line - knob, knob * 2.0, knob * 2.0],
                knob,
                color,
            );
            self.hit(rect, spot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::view;
    use super::*;

    fn control(name: &str, options: &[&str], share: f32) -> Control {
        Control {
            name: name.into(),
            value: options
                .first()
                .map_or("50%".into(), |first| (*first).into()),
            share,
            options: options.iter().map(|option| (*option).into()).collect(),
            middle: false,
            live: true,
        }
    }

    fn cards(live: bool) -> Vec<Card> {
        let mut cards: Vec<Card> = (0..6)
            .map(|_| Card {
                note: String::new(),
                ranges: Vec::new(),
                range_at: 0,
                name: "Play".into(),
                shared: false,
                controls: vec![
                    control("Mode", &["Once", "Hold", "Loop"], 0.0),
                    control(
                        "Group",
                        &["Off", "1", "2", "3", "4", "5", "6", "7", "8"],
                        0.0,
                    ),
                    control("Gain", &[], 0.5),
                ]
                .into_iter()
                .map(|control| Control { live, ..control })
                .collect(),
            })
            .collect();
        for name in ["Notes", "Timing"] {
            cards.push(Card {
                note: String::new(),
                ranges: Vec::new(),
                range_at: 0,
                name: name.into(),
                shared: true,
                controls: vec![control("Metronome", &["Off", "On"], 1.0); 4],
            });
        }
        cards
    }

    fn hits(live: bool, size: (u32, u32)) -> Vec<Hit> {
        let mut shown = view(Tab::Program);
        shown.cards = cards(live);
        shown.chosen.used = live;
        draw(&shown, size, 1.0).1
    }

    #[test]
    fn few_choices_sit_side_by_side_and_many_step_with_arrows() {
        let hits = hits(true, (1080, 800));
        let picks = |card, index| -> Vec<usize> {
            hits.iter()
                .filter_map(|hit| match hit.spot {
                    Spot::Choose {
                        card: c,
                        index: i,
                        pick,
                    } if c == card && i == index => Some(pick),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(picks(0, 0), [0, 1, 2]);
        // At the first of many, only the arrow on is there.
        assert_eq!(picks(0, 1), [1]);
        // Metronome is on: both choices show, the chosen one too.
        assert_eq!(picks(7, 3), [0, 1]);
        assert!(
            hits.iter()
                .any(|hit| hit.spot == Spot::Knob { card: 0, index: 2 })
        );
    }

    #[test]
    fn every_pad_has_its_own_column_or_row() {
        for (size, wide) in [((1080, 800), true), ((800, 700), false)] {
            let hits = hits(true, size);
            let top_left = |card| {
                let hit = hits
                    .iter()
                    .find(|hit| matches!(hit.spot, Spot::Choose { card: c, .. } if c == card))
                    .unwrap();
                (hit.rect[0], hit.rect[1])
            };
            let (own, shared) = (top_left(2), top_left(6));
            if wide {
                assert!(shared.0 > own.0);
            } else {
                assert!(shared.1 > top_left(5).1);
            }
        }
    }

    #[test]
    fn an_empty_pad_offers_a_sound_and_nothing_to_drag() {
        let hits = hits(false, (1080, 800));
        assert!(
            hits.iter()
                .any(|hit| hit.spot == Spot::Tab(Tab::Sounds) && hit.rect[1] >= TOP_BAR)
        );
        assert!(!hits.iter().any(|hit| matches!(
            hit.spot,
            Spot::Knob { card, .. } | Spot::Choose { card, .. } if card < 6
        )));
    }
}
