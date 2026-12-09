//! The device's own little screen: one title, one body, three values, one next step.

use std::sync::{Arc, LazyLock};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

pub const WIDTH: f32 = 1270.0;
pub const HEIGHT: f32 = 600.0;
const EDGE: f32 = 44.0;
const TOP: f32 = 112.0;
const BOTTOM: f32 = 376.0;
pub const ROWS: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub title: String,
    pub note: String,
    pub body: Body,
    pub dials: [Dial; 3],
    /// What to do next, always.
    pub hint: String,
    pub light: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dial {
    pub name: &'static str,
    pub value: String,
    /// Where it stands in its range, 0 to 1.
    pub share: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Words {
        big: String,
        small: String,
    },
    Wave {
        peaks: Arc<Vec<f32>>,
        cuts: Vec<f32>,
        at: Option<f32>,
    },
    List {
        rows: Vec<(String, String)>,
        at: usize,
    },
    /// Loudness of each step, 0 for none.
    Steps {
        steps: Vec<f32>,
        at: usize,
        now: Option<usize>,
    },
    Strips {
        strips: Vec<Strip>,
        at: usize,
    },
    Progress {
        label: String,
        share: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub level: f32,
    pub mute: bool,
    pub used: bool,
}

struct Inks {
    back: Color,
    ink: Color,
    dim: Color,
    line: Color,
    accent: Color,
}

fn rgb(hex: u32) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255)
}

fn inks(light: bool) -> Inks {
    let [back, ink, dim, line, accent] = if light {
        [0xEFEFEC, 0x111111, 0x6E6E6A, 0xD0D0CC, 0xD6303C]
    } else {
        [0x000000, 0xF2F2F2, 0x9A9DA2, 0x2E2F34, 0xE54850]
    };
    Inks {
        back: rgb(back),
        ink: rgb(ink),
        dim: rgb(dim),
        line: rgb(line),
        accent: rgb(accent),
    }
}

/// The dials' own colours, the same as the rings round the knobs.
const DIALS: [u32; 3] = [0x6F90DC, 0x4FB582, 0xE54850];

static TEXT: LazyLock<FontVec> = LazyLock::new(|| {
    font(
        include_bytes!("../../assets/fonts/SpaceGrotesk.ttf"),
        &[(b"wght", 560.0)],
    )
});
static DOTS: LazyLock<FontVec> = LazyLock::new(|| {
    font(
        include_bytes!("../../assets/fonts/Doto.ttf"),
        &[(b"wght", 850.0), (b"ROND", 100.0)],
    )
});

fn font(bytes: &'static [u8], settings: &[(&[u8; 4], f32)]) -> FontVec {
    let mut font = FontVec::try_from_vec(bytes.to_vec()).expect("the bundled fonts are whole");
    for (axis, value) in settings {
        font.set_variation(axis, *value);
    }
    font
}

struct Canvas {
    pixels: Pixmap,
}

impl Canvas {
    fn rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: Color) {
        if let Some(rect) = Rect::from_xywh(x, y, width.max(0.5), height.max(0.5)) {
            let mut paint = Paint::default();
            paint.set_color(color);
            self.pixels
                .fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    fn rounded(&mut self, [x, y, w, h]: [f32; 4], r: f32, color: Color, stroke: Option<f32>) {
        let mut path = PathBuilder::new();
        let r = r.min(w / 2.0).min(h / 2.0);
        path.move_to(x + r, y);
        path.line_to(x + w - r, y);
        path.quad_to(x + w, y, x + w, y + r);
        path.line_to(x + w, y + h - r);
        path.quad_to(x + w, y + h, x + w - r, y + h);
        path.line_to(x + r, y + h);
        path.quad_to(x, y + h, x, y + h - r);
        path.line_to(x, y + r);
        path.quad_to(x, y, x + r, y);
        path.close();
        let Some(path) = path.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        match stroke {
            Some(width) => {
                let stroke = Stroke {
                    width,
                    ..Default::default()
                };
                self.pixels
                    .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
            None => {
                self.pixels.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    /// Writes one line with its baseline at `y`, cut short with dots if it would pass `room`.
    /// `align` is 0 for left, 0.5 for centre, 1 for right.
    fn text(
        &mut self,
        words: &str,
        at: (f32, f32),
        size: f32,
        color: Color,
        align: f32,
        room: f32,
    ) {
        self.write(&TEXT, words, at, size, color, align, room);
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        font: &FontVec,
        words: &str,
        (x, y): (f32, f32),
        size: f32,
        color: Color,
        align: f32,
        room: f32,
    ) {
        let scaled = font.as_scaled(PxScale::from(size));
        let wide = |words: &str| -> f32 {
            words
                .chars()
                .map(|c| scaled.h_advance(scaled.glyph_id(c)))
                .sum()
        };
        let mut words = words.to_owned();
        if wide(&words) > room {
            while !words.is_empty() && wide(&words) + wide("...") > room {
                words.pop();
            }
            words = format!("{}...", words.trim_end());
        }
        let mut pen = x - wide(&words) * align;
        let width = self.pixels.width() as i32;
        let height = self.pixels.height() as i32;
        let ink = color.to_color_u8();
        for c in words.chars() {
            let id = scaled.glyph_id(c);
            let glyph = id.with_scale_and_position(size, ab_glyph::point(pen, y));
            pen += scaled.h_advance(id);
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            let data = self.pixels.data_mut();
            outline.draw(|gx, gy, cover| {
                let (px, py) = (
                    bounds.min.x as i32 + gx as i32,
                    bounds.min.y as i32 + gy as i32,
                );
                if px < 0 || py < 0 || px >= width || py >= height {
                    return;
                }
                let index = ((py * width + px) * 4) as usize;
                let cover = cover.clamp(0.0, 1.0);
                for (byte, ink) in
                    data[index..]
                        .iter_mut()
                        .zip([ink.red(), ink.green(), ink.blue()])
                {
                    *byte = (f32::from(*byte) * (1.0 - cover) + f32::from(ink) * cover) as u8;
                }
            });
        }
    }
}

/// The page as straight RGBA, ready for the device.
pub fn draw(page: &Page) -> Vec<u8> {
    let inks = inks(page.light);
    let mut canvas = Canvas {
        pixels: Pixmap::new(WIDTH as u32, HEIGHT as u32).expect("the screen has a size"),
    };
    canvas.pixels.fill(inks.back);
    canvas.text(&page.title, (EDGE, 72.0), 58.0, inks.ink, 0.0, 720.0);
    canvas.write(
        &DOTS,
        &page.note,
        (WIDTH - EDGE, 72.0),
        60.0,
        inks.ink,
        1.0,
        440.0,
    );
    body(&mut canvas, &page.body, &inks);
    canvas.text(
        &page.hint,
        (EDGE, 430.0),
        36.0,
        inks.dim,
        0.0,
        WIDTH - EDGE * 2.0,
    );
    let column = (WIDTH - EDGE * 2.0) / 3.0;
    for (index, dial) in page.dials.iter().enumerate() {
        let x = EDGE + column * index as f32;
        let room = column - 34.0;
        canvas.rounded([x, 466.0, room, 7.0], 3.5, inks.line, None);
        if dial.share > 0.0 {
            canvas.rounded(
                [x, 466.0, room * dial.share.min(1.0), 7.0],
                3.5,
                rgb(DIALS[index]),
                None,
            );
        }
        canvas.text(dial.name, (x, 552.0), 36.0, inks.dim, 0.0, room * 0.5);
        canvas.write(
            &DOTS,
            &dial.value,
            (x + room, 554.0),
            56.0,
            inks.ink,
            1.0,
            room * 0.66,
        );
    }
    canvas.pixels.take()
}

fn body(canvas: &mut Canvas, body: &Body, inks: &Inks) {
    let middle = (TOP + BOTTOM) / 2.0;
    let wide = WIDTH - EDGE * 2.0;
    match body {
        Body::Words { big, small } => {
            canvas.text(big, (EDGE, middle + 4.0), 76.0, inks.ink, 0.0, wide);
            canvas.text(small, (EDGE, middle + 64.0), 40.0, inks.dim, 0.0, wide);
        }
        Body::Wave { peaks, cuts, at } => {
            let half = (BOTTOM - TOP) / 2.0;
            let step = wide / peaks.len().max(1) as f32;
            for (index, peak) in peaks.iter().enumerate() {
                let share = (index as f32 + 0.5) / peaks.len() as f32;
                let played = at.is_some_and(|at| share < at);
                let tall = (peak * half).max(2.0);
                let color = if played { inks.accent } else { inks.ink };
                let x = EDGE + step * index as f32;
                canvas.rect(x, middle - tall, (step * 0.62).max(1.0), tall * 2.0, color);
            }
            for cut in cuts {
                canvas.rect(EDGE + wide * cut - 1.5, TOP, 3.0, BOTTOM - TOP, inks.accent);
            }
        }
        Body::List { rows, at } => {
            let first = first_row(*at, rows.len());
            for (line, (name, note)) in rows.iter().skip(first).take(ROWS).enumerate() {
                let [x, y, w, h] = row(line);
                let chosen = first + line == *at;
                if chosen {
                    canvas.rounded([x - 18.0, y, w + 36.0, h], 16.0, inks.ink, None);
                }
                let (ink, dim) = if chosen {
                    (inks.back, inks.back)
                } else {
                    (inks.ink, inks.dim)
                };
                canvas.text(name, (x, y + h * 0.70), 42.0, ink, 0.0, w * 0.68);
                canvas.text(note, (x + w, y + h * 0.69), 34.0, dim, 1.0, w * 0.3);
            }
            if rows.len() > ROWS {
                let tall = BOTTOM - TOP;
                let size = tall * ROWS as f32 / rows.len() as f32;
                let y = TOP + (tall - size) * first as f32 / (rows.len() - ROWS) as f32;
                canvas.rounded([WIDTH - 14.0, y, 6.0, size], 3.0, inks.dim, None);
            }
        }
        Body::Steps { steps, at, now } => {
            for (index, level) in steps.iter().enumerate() {
                let cell = step(index);
                let [x, y, w, h] = cell;
                let beat = index % 4 == 0;
                canvas.rounded(
                    cell,
                    14.0,
                    if beat { inks.dim } else { inks.line },
                    Some(3.0),
                );
                if *level > 0.0 {
                    let tall = (h - 14.0) * (0.25 + 0.75 * level);
                    let fill = [x + 7.0, y + h - 7.0 - tall, w - 14.0, tall];
                    canvas.rounded(fill, 9.0, inks.ink, None);
                }
                if *now == Some(index) {
                    canvas.rounded([x, y - 16.0, w, 7.0], 3.5, inks.accent, None);
                }
                if *at == index {
                    let ring = [x - 5.0, y - 5.0, w + 10.0, h + 10.0];
                    canvas.rounded(ring, 18.0, inks.accent, Some(5.0));
                }
            }
        }
        Body::Strips { strips, at } => {
            for (index, strip) in strips.iter().enumerate() {
                let [x, y, w, h] = column(index);
                canvas.rounded([x + w * 0.3, y, w * 0.4, h], 8.0, inks.line, None);
                if strip.used {
                    let tall = h * strip.level.clamp(0.02, 1.0);
                    let color = match (strip.mute, *at == index) {
                        (true, _) => inks.dim,
                        (_, true) => inks.accent,
                        _ => inks.ink,
                    };
                    canvas.rounded([x + w * 0.3, y + h - tall, w * 0.4, tall], 8.0, color, None);
                }
                if strip.mute {
                    canvas.rect(x + w * 0.2, y + h / 2.0 - 3.0, w * 0.6, 6.0, inks.accent);
                }
                if *at == index {
                    canvas.rounded(
                        [x + w * 0.2, y + h + 10.0, w * 0.6, 6.0],
                        3.0,
                        inks.accent,
                        None,
                    );
                }
            }
        }
        Body::Progress { label, share } => {
            canvas.text(label, (EDGE, middle - 24.0), 56.0, inks.ink, 0.0, wide);
            canvas.rounded([EDGE, middle + 20.0, wide, 22.0], 11.0, inks.line, None);
            let done = wide * share.clamp(0.02, 1.0);
            canvas.rounded([EDGE, middle + 20.0, done, 22.0], 11.0, inks.accent, None);
        }
    }
}

fn first_row(at: usize, rows: usize) -> usize {
    at.saturating_sub(1).min(rows.saturating_sub(ROWS))
}

fn row(line: usize) -> [f32; 4] {
    let tall = (BOTTOM - TOP) / ROWS as f32;
    [EDGE, TOP + tall * line as f32, WIDTH - EDGE * 2.0, tall]
}

fn step(index: usize) -> [f32; 4] {
    let wide = (WIDTH - EDGE * 2.0) / 8.0;
    let tall = (BOTTOM - TOP) / 2.0;
    let (across, down) = ((index % 8) as f32, (index / 8) as f32);
    [
        EDGE + wide * across + 8.0,
        TOP + tall * down + 10.0,
        wide - 16.0,
        tall - 26.0,
    ]
}

fn column(index: usize) -> [f32; 4] {
    let wide = (WIDTH - EDGE * 2.0) / 16.0;
    [EDGE + wide * index as f32, TOP, wide, BOTTOM - TOP - 20.0]
}

/// What a click on the screen landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Title,
    Item(usize),
    /// How far along the waveform.
    Along(f32),
    Hint,
}

/// `x` and `y` run from 0 to 1 across the screen.
pub fn spot(page: &Page, x: f32, y: f32) -> Option<Spot> {
    let (x, y) = (x * WIDTH, y * HEIGHT);
    if y < TOP - 6.0 {
        return Some(Spot::Title);
    }
    if y > BOTTOM + 8.0 {
        return (y < 452.0).then_some(Spot::Hint);
    }
    match &page.body {
        Body::List { rows, at } => {
            let line = ((y - TOP) / ((BOTTOM - TOP) / ROWS as f32)).clamp(0.0, ROWS as f32 - 1.0);
            let index = first_row(*at, rows.len()) + line as usize;
            (index < rows.len()).then_some(Spot::Item(index))
        }
        Body::Steps { steps, .. } => {
            let across = ((x - EDGE) / ((WIDTH - EDGE * 2.0) / 8.0)).clamp(0.0, 7.0) as usize;
            let index = across + if y > (TOP + BOTTOM) / 2.0 { 8 } else { 0 };
            (index < steps.len()).then_some(Spot::Item(index))
        }
        Body::Strips { .. } => Some(Spot::Item(
            ((x - EDGE) / ((WIDTH - EDGE * 2.0) / 16.0)).clamp(0.0, 15.0) as usize,
        )),
        Body::Wave { .. } => Some(Spot::Along(
            ((x - EDGE) / (WIDTH - EDGE * 2.0)).clamp(0.0, 1.0),
        )),
        Body::Words { .. } | Body::Progress { .. } => Some(Spot::Hint),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: Body) -> Page {
        let dial = |name| Dial {
            name,
            value: "0".into(),
            share: 0.5,
        };
        Page {
            title: "Test".into(),
            note: "120".into(),
            body,
            dials: [dial("Speed"), dial("Pitch"), dial("Space")],
            hint: "Play a pad".into(),
            light: false,
        }
    }

    #[test]
    fn a_click_lands_on_the_row_it_shows() {
        let rows = (0..10)
            .map(|row| (row.to_string(), String::new()))
            .collect();
        let page = page(Body::List { rows, at: 6 });
        for line in 0..ROWS {
            let [x, y, w, h] = row(line);
            let found = spot(&page, (x + w / 2.0) / WIDTH, (y + h / 2.0) / HEIGHT);
            assert_eq!(found, Some(Spot::Item(5 + line)));
        }
        assert_eq!(spot(&page, 0.1, 0.05), Some(Spot::Title));
    }

    #[test]
    fn every_body_draws() {
        let strip = Strip {
            level: 0.5,
            mute: true,
            used: true,
        };
        for body in [
            Body::Words {
                big: "A very long line that can never fit on the screen at all, really".into(),
                small: String::new(),
            },
            Body::Wave {
                peaks: Arc::new(vec![0.5; 200]),
                cuts: vec![0.5],
                at: Some(0.3),
            },
            Body::List {
                rows: vec![("Kick".into(), "0.4 s".into())],
                at: 0,
            },
            Body::Steps {
                steps: vec![0.0, 1.0, 0.5],
                at: 1,
                now: Some(2),
            },
            Body::Strips {
                strips: vec![strip; 16],
                at: 3,
            },
            Body::Progress {
                label: "Splitting".into(),
                share: 0.4,
            },
        ] {
            let pixels = draw(&page(body));
            assert_eq!(pixels.len(), (WIDTH * HEIGHT * 4.0) as usize);
            assert!(pixels.chunks(4).any(|pixel| pixel[0] > 200));
        }
    }
}
