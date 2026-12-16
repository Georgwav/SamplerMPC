//! The screen's own controls, drawn the same way on every tab: keys, keys that can't do
//! anything yet, steppers, a row of choices, an on/off key and a slider.
//! A tab never draws its own version of one of these.

use super::*;

/// Words on a key that are drawn as a mark instead of typed, so a stepper or a page key
/// looks the same wherever it is.
const MARKS: [&str; 4] = ["<", ">", "-", "+"];

impl Ui {
    /// What goes on a key: its words, or the mark they stand for.
    pub(super) fn key_words(&mut self, words: &str, rect: [f32; 4], size: f32, ink: Color) {
        if !MARKS.contains(&words) {
            self.label(words, rect, size, ink);
            return;
        }
        let [x, y, w, h] = rect;
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let arm = (h * 0.15).clamp(3.5, 6.0);
        match words {
            "<" | ">" => {
                let side = if words == ">" { 1.0 } else { -1.0 };
                self.path(
                    &[
                        (cx - side * arm * 0.55, cy - arm),
                        (cx + side * arm * 0.55, cy),
                        (cx - side * arm * 0.55, cy + arm),
                    ],
                    ink,
                    Some(2.0),
                );
            }
            _ => {
                self.path(&[(cx - arm, cy), (cx + arm, cy)], ink, Some(2.0));
                if words == "+" {
                    self.path(&[(cx, cy - arm), (cx, cy + arm)], ink, Some(2.0));
                }
            }
        }
    }

    /// A key that does something now, or the same key greyed when it can't.
    pub(super) fn key(&mut self, rect: [f32; 4], words: &str, live: bool, spot: Spot) {
        if live {
            self.button(rect, words, false, spot);
        } else {
            self.off_key(rect, words);
        }
    }

    /// A key that can't do anything yet: the same shape, faint, and not clickable.
    pub(super) fn off_key(&mut self, rect: [f32; 4], words: &str) {
        let radius = key_radius(rect);
        self.outline(rect, radius, mix(self.inks.line, self.inks.back, 0.4), 2.0);
        let ink = self.off_ink();
        self.key_words(words, rect, KEY_TEXT, ink);
    }

    /// The ink of words that can't be used right now.
    pub(super) fn off_ink(&self) -> Color {
        mix(self.inks.dim, self.inks.back, 0.45)
    }

    /// A value between a key to lower it and a key to raise it, each greyed at its end.
    /// Paging keys show arrows, amounts show minus and plus.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stepper(
        &mut self,
        [x, y, w, h]: [f32; 4],
        words: &str,
        paging: bool,
        (down, lower): (bool, Spot),
        (up, higher): (bool, Spot),
    ) {
        let (less, more) = if paging { ("<", ">") } else { ("-", "+") };
        let side = h.min(w / 3.0);
        self.key([x, y, side, h], less, down, lower);
        let ink = if down || up {
            self.inks.ink
        } else {
            self.off_ink()
        };
        self.label(words, [x + side, y, w - side * 2.0, h], KEY_TEXT, ink);
        self.key([x + w - side, y, side, h], more, up, higher);
    }

    /// Every choice side by side in one outline, the chosen one filled in.
    /// `spot` says what a click on each does; None leaves it unclickable.
    pub(super) fn segments(
        &mut self,
        rect: [f32; 4],
        options: &[&str],
        chosen: usize,
        (live, size): (bool, f32),
        spot: impl Fn(usize) -> Option<Spot>,
    ) {
        let [x, y, w, h] = rect;
        let radius = key_radius(rect);
        let edge = if live {
            self.inks.line
        } else {
            mix(self.inks.line, self.inks.back, 0.4)
        };
        self.outline(rect, radius, edge, 2.0);
        let each = w / options.len().max(1) as f32;
        let inset = 3.0;
        for (pick, option) in options.iter().enumerate() {
            let cell = [x + pick as f32 * each, y, each, h];
            let inner = [
                cell[0] + inset,
                y + inset,
                each - inset * 2.0,
                h - inset * 2.0,
            ];
            let inner_radius = (radius - inset).max(2.0);
            let ink = if !live {
                self.off_ink()
            } else if pick == chosen {
                self.fill(inner, inner_radius, self.inks.ink);
                self.inks.back
            } else {
                if self.over(cell) {
                    self.fill(inner, inner_radius, self.inks.line);
                }
                self.inks.ink
            };
            self.label(option, cell, size, ink);
            if let Some(spot) = spot(pick).filter(|_| live) {
                self.hit(cell, spot);
            }
        }
    }

    /// What an empty page or column says, the same everywhere: what is missing as a title,
    /// one dim line on how to fill it, and the keys that do it below. Gives back the top of
    /// the row of keys, which are `KEY_H.medium` tall.
    pub(super) fn empty_state(&mut self, [x, y, room]: [f32; 3], title: &str, how: &str) -> f32 {
        self.text(title, x, y + 20.0, 20.0, self.inks.ink, 0.0, room);
        self.text(how, x, y + 44.0, 13.0, self.inks.dim, 0.0, room);
        y + 58.0
    }

    /// A key that stays on or off: a small light at its left says which, like the device's keys.
    pub(super) fn toggle(&mut self, rect: [f32; 4], words: &str, on: bool, spot: Spot) {
        let ink = self.face(rect, false);
        let [bx, by, bw, bh] = rect;
        let light = if on { self.inks.accent } else { self.inks.line };
        self.fill([bx + 14.0, by + bh / 2.0 - 4.0, 8.0, 8.0], 4.0, light);
        self.text(
            words,
            bx + 30.0,
            by + bh / 2.0 + KEY_TEXT * 0.36,
            KEY_TEXT,
            ink,
            0.0,
            bw - 38.0,
        );
        self.hit(rect, spot);
    }

    /// A value dragged along a bar: its name and number above, the bar in its colour with
    /// a handle. A value whose middle is "nothing", like pan, fills out from a mark there.
    /// One that can't be used yet is drawn faint and can't be dragged.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn slider_line(
        &mut self,
        rect: [f32; 4],
        (name, value): (&str, &str),
        share: f32,
        color: usize,
        (middle, live): (bool, bool),
        spot: Spot,
    ) {
        let [x, y, w, h] = rect;
        let (name_ink, value_ink) = if live {
            (self.inks.dim, self.inks.ink)
        } else {
            (self.off_ink(), self.off_ink())
        };
        self.text(name, x, y + 16.0, 14.0, name_ink, 0.0, w * 0.5);
        self.dots(value, x + w, y + 18.0, 22.0, value_ink, 1.0, w * 0.5);
        self.track(
            [x, y + h - 20.0, w, 20.0],
            share,
            color,
            (middle, live),
            spot,
        );
    }

    /// The bar and handle of a slider, centred in `rect`, without words.
    pub(super) fn track(
        &mut self,
        rect: [f32; 4],
        share: f32,
        color: usize,
        (middle, live): (bool, bool),
        spot: Spot,
    ) {
        let [x, y, w, h] = rect;
        let over = live && self.over(rect);
        let color = if live {
            dial_color(color, self.inks.light)
        } else {
            self.inks.line
        };
        let thick = if over { 6.0 } else { 4.5 };
        let line = y + h / 2.0;
        self.fill(
            [x, line - thick / 2.0, w, thick],
            thick / 2.0,
            self.inks.line,
        );
        let share = share.clamp(0.0, 1.0);
        let (from, to) = if middle {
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
        if middle {
            let mark = (h * 0.35).min(7.0);
            self.fill(
                [x + w / 2.0 - 1.0, line - mark, 2.0, mark * 2.0],
                1.0,
                self.inks.dim,
            );
        }
        if live {
            let knob = if over { 8.0 } else { 6.5 };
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

/// The design's key heights (`os.size.key` in model/design.json).
pub(super) struct KeyHeights {
    pub small: f32,
    pub medium: f32,
    pub large: f32,
}

pub(super) static KEY_H: LazyLock<KeyHeights> = LazyLock::new(|| KeyHeights {
    small: design::number("os.size.key.small"),
    medium: design::number("os.size.key.medium"),
    large: design::number("os.size.key.large"),
});

/// Size of the words on a key.
pub(super) const KEY_TEXT: f32 = 15.0;

/// A key's corners: medium for a full-height key, small for a short one, where medium
/// would make it a pill.
pub(super) fn key_radius([_, _, w, h]: [f32; 4]) -> f32 {
    if w.min(h) >= 32.0 {
        RADIUS.medium
    } else {
        RADIUS.small
    }
}
