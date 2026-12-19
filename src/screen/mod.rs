//! The device's own little screen: one title, one body, three values, one next step.
//! Turning a knob shows its value big for a moment.

use std::sync::{Arc, LazyLock};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::design;

pub mod os;

pub const WIDTH: f32 = 1270.0;
/// The device's screen in pixels.
pub const SIZE: (u32, u32) = (1270, 600);
pub const HEIGHT: f32 = 600.0;
const EDGE: f32 = 44.0;
const TOP: f32 = 112.0;
const BOTTOM: f32 = 376.0;
pub const ROWS: usize = 4;
/// The zoom button in the top right corner: its four corners say what it does.
const ZOOM: [f32; 4] = [WIDTH - EDGE - 72.0, 18.0, 72.0, 72.0];
/// Where the title's zone ends and the note's begins.
const NOTE_FROM: f32 = WIDTH * 0.6;
/// The most room the note on the right takes.
const NOTE_ROOM: f32 = 400.0;
/// The hint line's baseline.
const HINT: f32 = 430.0;
/// Where the three values start, down to the bottom.
const DIALS_TOP: f32 = 452.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// In dot type: the name printed on the key that opened the page, or the sound on Home.
    pub title: String,
    /// Smaller, after the title: what the page is about, such as the sound.
    pub subject: String,
    pub note: String,
    /// The note lights up a moment: NEXT SEQ just changed the sequence it names.
    pub note_lit: bool,
    /// Playing, recording, and where in the sequence, before the note.
    pub transport: Transport,
    pub body: Body,
    pub dials: [Dial; 3],
    /// What to do next, always.
    pub hint: String,
    /// The hint line is answering a key just pressed, so it stands out for a moment.
    pub said: bool,
    /// The page's rows, when it has several, and the one SELECT is on: named on the hint line.
    pub rows: Option<(Vec<String>, usize)>,
    /// SHIFT is held: the knob names turn SHIFT's orange, as on the device's keys.
    pub shift: bool,
    /// A knob just turned: its value, big over the body.
    pub popup: Option<Popup>,
    pub light: bool,
    /// The title leads back: not on Home.
    pub back: bool,
    /// Whether the work is kept: "Saved", "Saving" or "Not saved".
    pub saved: &'static str,
    /// The camera is down over the screen.
    pub zoomed: bool,
    /// Where the pointer rests on the screen, 0 to 1 across and down.
    pub pointer: Option<(f32, f32)>,
    /// A mode that changes what the pads do is on: what it is, and how to leave it. Shown in the
    /// accent colour over the title, so nobody plays on in it without knowing.
    pub banner: Option<(String, String)>,
    /// The value SELECT turns, when it is one of the three knobs' values: framed.
    pub focus: Option<usize>,
}

/// What the sequence is doing, shown next to the tempo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transport {
    pub state: Run,
    /// Bar and beat, such as "2.3", while it runs.
    pub position: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Run {
    #[default]
    Stopped,
    Playing,
    /// Waits for the first pad to start recording.
    Armed,
    Recording,
}

/// A knob's value, shown big for a moment after it turns.
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub name: String,
    pub value: String,
    pub share: f32,
    /// 0 to 2 for the three knobs, in their colours; anything else in ink.
    pub knob: usize,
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
    /// One bar: loudness of each step, 0 for none, and how many other sounds hit there.
    /// Laid out like the pads: step 1 bottom left, step 16 top right.
    Steps {
        steps: Vec<f32>,
        others: Vec<u8>,
        at: usize,
        now: Option<usize>,
    },
    Strips {
        strips: Vec<Strip>,
        at: usize,
    },
    /// Every choice at once, in up to four columns: a name and what it holds.
    Grid {
        cells: Vec<(String, String)>,
        at: usize,
    },
    /// The bank's sixteen pads as they sit on the device, pad 1 bottom left: each one's
    /// number and what is on it, the selected one filled.
    Pads {
        names: Vec<String>,
        at: Option<usize>,
    },
    /// The live effects on everything, drawn over their knobs: filter, echo, crunch, 0 to 1.
    Effects {
        filter: f32,
        echo: f32,
        crunch: f32,
    },
    Progress {
        label: String,
        share: f32,
    },
    /// Words over how loud the input is: SAMPLE before and while it listens. `level` is 0 to
    /// 1; `mark` is the line a take waits to cross, as a share of the meter.
    Meter {
        big: String,
        small: String,
        level: f32,
        mark: Option<f32>,
    },
}

/// The quietest the input meter shows, in decibels: it runs from here to 0 dB.
const METER_FLOOR: f32 = -60.0;

/// A level from 0 to 1 as a share of the meter.
fn meter_share(level: f32) -> f32 {
    let db = 20.0 * level.max(1e-6).log10();
    (1.0 - db / METER_FLOOR).clamp(0.0, 1.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub level: f32,
    pub mute: bool,
    pub used: bool,
}

struct Inks {
    light: bool,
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
    let theme = if light { "light" } else { "dark" };
    let ink = |name: &str| rgb(design::color(&format!("os.{theme}.{name}")));
    Inks {
        light,
        back: ink("background"),
        ink: ink("ink"),
        dim: ink("dim"),
        line: ink("line"),
        accent: ink("accent"),
    }
}

/// The dials' own colours: the knob rings' navy, green and red, in the screen's theme so they
/// read on its background.
fn dial_color(index: usize, light: bool) -> Color {
    let theme = if light { "light" } else { "dark" };
    let Some(name) = ["navy", "green", "accent"].get(index) else {
        return rgb(design::color(&format!("os.{theme}.ink")));
    };
    rgb(design::color(&format!("os.{theme}.{name}")))
}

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
    /// Words that had to be cut short to fit, as they were meant to read.
    cut: Vec<String>,
}

/// Lays premultiplied `ink` over one pixel, `cover` of it.
fn blend(pixel: &mut [u8], ink: [u8; 4], cover: f32) {
    if cover <= 0.0 {
        return;
    }
    let cover = (cover.min(1.0) * 256.0) as u32;
    let keep = 256 - (u32::from(ink[3]) * cover + 128) / 255;
    for (byte, ink) in pixel.iter_mut().zip(ink) {
        *byte = ((u32::from(*byte) * keep + u32::from(ink) * cover + 128) >> 8) as u8;
    }
}

impl Canvas {
    fn rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: Color) {
        self.fill_box([x, y, width.max(0.5), height.max(0.5)], 0.0, color);
    }

    /// A filled box with corners rounded by `r`, the same shape the path in `rounded` makes,
    /// its edges smoothed by how much of each pixel they cover. Drawn pixel by pixel, as
    /// tiny-skia's path filling made the screens slow to draw: hundreds of shapes on a page.
    fn fill_box(&mut self, [x, y, w, h]: [f32; 4], r: f32, color: Color) {
        let (width, height) = (self.pixels.width() as f32, self.pixels.height() as f32);
        let (left, right) = (x.max(0.0), (x + w).min(width));
        let (top, bottom) = (y.max(0.0), (y + h).min(height));
        if !(right > left && bottom > top) {
            return;
        }
        let r = r.clamp(0.0, w.min(h) / 2.0);
        // How much of a pixel from `at` to `at + 1` lies between `low` and `high`.
        let share =
            |at: f32, low: f32, high: f32| (high.min(at + 1.0) - low.max(at)).clamp(0.0, 1.0);
        // Each corner is the curve `quad_to` draws: inside where √s + √t ≥ √r, s and t being
        // how far in from the two edges that meet there.
        let root = r.sqrt();
        let inside = |px: f32, py: f32| {
            if px < x || px > x + w || py < y || py > y + h {
                return false;
            }
            let s = (px - x).min(x + w - px);
            let t = (py - y).min(y + h - py);
            s >= r || t >= r || s.sqrt() + t.sqrt() >= root
        };
        let ink = color.premultiply().to_color_u8();
        let ink = [ink.red(), ink.green(), ink.blue(), ink.alpha()];
        let stride = self.pixels.width() as usize * 4;
        let (first, last) = (left.floor() as usize, right.ceil() as usize);
        let data = self.pixels.data_mut();
        for row in top.floor() as usize..bottom.ceil() as usize {
            let fy = row as f32;
            let down = share(fy, top, bottom);
            // Rows through a corner are looked at closely within `r` of either side.
            let corner = fy < y + r || fy + 1.0 > y + h - r;
            let bend = if corner { r } else { 0.0 };
            // Between these columns every pixel is covered all the way across.
            let from = ((left.max(x + bend)).ceil() as usize).clamp(first, last);
            let to = ((right.min(x + w - bend)).floor() as usize).clamp(from, last);
            let line = &mut data[row * stride..][first * 4..last * 4];
            for column in (first..from).chain(to..last) {
                let fx = column as f32;
                let cover = if corner {
                    // Count which of 4 × 4 points in the pixel are inside.
                    let mut hits = 0u8;
                    for sy in 0..4 {
                        for sx in 0..4 {
                            let px = fx + 0.125 + sx as f32 * 0.25;
                            let py = fy + 0.125 + sy as f32 * 0.25;
                            hits += u8::from(inside(px, py));
                        }
                    }
                    f32::from(hits) / 16.0
                } else {
                    down * share(fx, left, right)
                };
                let at = (column - first) * 4;
                blend(&mut line[at..at + 4], ink, cover);
            }
            let middle = &mut line[(from - first) * 4..(to - first) * 4];
            if down >= 1.0 && ink[3] == 255 {
                for pixel in middle.as_chunks_mut::<4>().0 {
                    pixel.copy_from_slice(&ink);
                }
            } else {
                for pixel in middle.as_chunks_mut::<4>().0 {
                    blend(pixel, ink, down);
                }
            }
        }
    }

    fn rounded(&mut self, [x, y, w, h]: [f32; 4], r: f32, color: Color, stroke: Option<f32>) {
        let r = r.min(w / 2.0).min(h / 2.0);
        let Some(width) = stroke else {
            return self.fill_box([x, y, w, h], r, color);
        };
        let mut path = PathBuilder::new();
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
        let stroke = Stroke {
            width,
            ..Default::default()
        };
        self.pixels
            .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    /// A back arrow pointing left, centred on `at`.
    fn chevron(&mut self, (x, y): (f32, f32), size: f32, color: Color) {
        let mut path = PathBuilder::new();
        path.move_to(x + size * 0.5, y - size);
        path.line_to(x - size * 0.5, y);
        path.line_to(x + size * 0.5, y + size);
        let Some(path) = path.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 7.0,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        self.pixels
            .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    /// A line through the points.
    fn line(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        let mut path = PathBuilder::new();
        let Some(((x, y), rest)) = points.split_first() else {
            return;
        };
        path.move_to(*x, *y);
        for (x, y) in rest {
            path.line_to(*x, *y);
        }
        let Some(path) = path.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        self.pixels
            .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    /// A play triangle pointing right, centred on `at`.
    fn triangle(&mut self, (x, y): (f32, f32), size: f32, color: Color) {
        let mut path = PathBuilder::new();
        path.move_to(x - size * 0.8, y - size);
        path.line_to(x + size, y);
        path.line_to(x - size * 0.8, y + size);
        path.close();
        let Some(path) = path.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        self.pixels.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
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
            self.cut.push(words.clone());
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

/// A hint is read whole on the hint line, not cut short.
pub fn fits_hint(words: &str) -> bool {
    measure(&TEXT, words, 36.0) <= WIDTH - EDGE * 2.0
}

/// A hint that answers a key just pressed is read whole in its frame, not cut short.
pub fn fits_said(words: &str) -> bool {
    measure(&TEXT, words, 38.0) <= WIDTH - EDGE * 2.0 - 40.0
}

/// The size a line is drawn at to fit its room: as big as `size`, down to two thirds of it.
fn fitting(font: &FontVec, words: &str, size: f32, room: f32) -> f32 {
    let wide = measure(font, words, size);
    if wide <= room {
        size
    } else {
        (size * room / wide).max(size * 2.0 / 3.0)
    }
}

/// How wide a line of text is at a size, in the same units.
fn measure(font: &FontVec, words: &str, size: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(size));
    words
        .chars()
        .map(|c| scaled.h_advance(scaled.glyph_id(c)))
        .sum()
}

/// The page as straight RGBA, ready for the device.
pub fn draw(page: &Page) -> Vec<u8> {
    paint(page).pixels.take()
}

/// Every line the page cuts short with dots to fit, as it was meant to read.
pub fn cut_words(page: &Page) -> Vec<String> {
    paint(page).cut
}

fn paint(page: &Page) -> Canvas {
    let inks = inks(page.light);
    let mut canvas = Canvas {
        pixels: Pixmap::new(WIDTH as u32, HEIGHT as u32).expect("the screen has a size"),
        cut: Vec::new(),
    };
    canvas.pixels.fill(inks.back);
    let hover = page.pointer.and_then(|(x, y)| spot(page, x, y));
    header(&mut canvas, page, &inks, hover);
    if let Some((what, leave)) = &page.banner {
        let (_, taken) = right_block(page);
        let back = shows_back(page);
        banner(&mut canvas, &page.title, what, leave, back, taken, &inks);
    }
    zoom(&mut canvas, page.zoomed, hover == Some(Spot::Zoom), &inks);
    match &page.popup {
        Some(popup) => self::popup(&mut canvas, popup, &inks),
        None => body(&mut canvas, &page.body, &inks, hover),
    }
    hint_line(&mut canvas, page, &inks, hover == Some(Spot::Hint));
    let column = (WIDTH - EDGE * 2.0) / 3.0;
    for (index, dial) in page.dials.iter().enumerate() {
        // A knob with no name does nothing on this page: no line to drag, nothing to read.
        if dial.name.is_empty() && dial.value.is_empty() {
            continue;
        }
        let x = EDGE + column * index as f32;
        let room = column - 34.0;
        let over = matches!(hover, Some(Spot::Dial(at, _)) if at == index);
        let thick = if over { 12.0 } else { 7.0 };
        let bar = 469.5 - thick / 2.0;
        canvas.rounded([x, bar, room, thick], thick / 2.0, inks.line, None);
        let share = dial.share.clamp(0.0, 1.0);
        if share > 0.0 {
            canvas.rounded(
                [x, bar, room * share, thick],
                thick / 2.0,
                dial_color(index, inks.light),
                None,
            );
        }
        // A handle to drag, for anyone who would rather not turn the knob.
        let knob = if over { 15.0 } else { 10.0 };
        canvas.rounded(
            [
                x + room * share - knob,
                469.5 - knob,
                knob * 2.0,
                knob * 2.0,
            ],
            knob,
            dial_color(index, inks.light),
            None,
        );
        if page.focus == Some(index) {
            canvas.rounded(
                [x - 14.0, 500.0, room + 28.0, 84.0],
                16.0,
                dial_color(index, inks.light),
                Some(3.0),
            );
        }
        // The knobs mean something else on most pages, so their names read first.
        let name = if page.shift { inks.accent } else { inks.ink };
        // A long name takes what a short value leaves, never less than half.
        let name_room = (room - measure(&DOTS, &dial.value, 56.0) - 20.0).max(room * 0.5);
        canvas.text(dial.name, (x, 552.0), 42.0, name, 0.0, name_room);
        // A value a little too long for what the name leaves is drawn smaller, not cut.
        let value_room = room - measure(&TEXT, dial.name, 42.0).min(name_room) - 20.0;
        canvas.write(
            &DOTS,
            &dial.value,
            (x + room, 554.0),
            fitting(&DOTS, &dial.value, 56.0, value_room),
            inks.ink,
            1.0,
            value_room,
        );
    }
    canvas
}

/// The size the note on the right (sequence, pad, tempo) is written at. A longer one is written
/// smaller, so the pad and the tempo are always whole: the title's side gives way, never this.
fn note_size(note: &str) -> f32 {
    let mut size = 56.0 * (NOTE_ROOM / measure(&DOTS, note, 56.0)).min(1.0);
    // The sum of the letters can land a hair over the room it was scaled to.
    while measure(&DOTS, note, size) > NOTE_ROOM {
        size *= 0.995;
    }
    size
}

/// The title in dot type with what it is about after it; the transport and tempo on the right.
/// The note's size, and where the play counter and its mark start, from the right.
fn right_block(page: &Page) -> (f32, f32) {
    let right = ZOOM[0] - 24.0;
    let size = note_size(&page.note);
    let mut x = right - measure(&DOTS, &page.note, size) - 48.0;
    if let Some(position) = &page.transport.position {
        x -= measure(&DOTS, position, 56.0).min(160.0) + 18.0;
    }
    let left = if page.transport.state == Run::Stopped {
        x + 24.0
    } else {
        x - 32.0
    };
    (size, left)
}

/// Whether the "<" is on the screen, so a click on the title goes back: every page but HOME
/// has it, and so does a banner whose words name it (a take or a waiting sound at HOME).
pub fn shows_back(page: &Page) -> bool {
    page.back
        || page
            .banner
            .as_ref()
            .is_some_and(|(_, leave)| leave.contains('<'))
}

fn header(canvas: &mut Canvas, page: &Page, inks: &Inks, hover: Option<Spot>) {
    let (size, taken) = right_block(page);
    let mut x = EDGE;
    if page.back {
        if hover == Some(Spot::Title) {
            canvas.rounded(
                [EDGE - 18.0, 14.0, NOTE_FROM - EDGE, 80.0],
                20.0,
                inks.line,
                None,
            );
        }
        canvas.chevron((EDGE + 14.0, 52.0), 16.0, inks.ink);
        x += 50.0;
    }
    // Never into the note and play counter on the right, however far left they reach.
    let room = (NOTE_FROM - 24.0).min(taken - 36.0) - x;
    canvas.write(&DOTS, &page.title, (x, 74.0), 64.0, inks.ink, 0.0, room);
    let wide = measure(&DOTS, &page.title, 64.0).min(room);
    let left = room - wide - 24.0;
    // Small, after the title: that the work is kept. Everything saves by itself.
    let mut after = x + wide + 24.0;
    if !page.subject.is_empty() && left > 80.0 {
        canvas.text(&page.subject, (after, 72.0), 40.0, inks.dim, 0.0, left);
        after += measure(&TEXT, &page.subject, 40.0).min(left) + 28.0;
    }
    // Never under the play counter, which can reach left of the note's zone.
    let saved_room = (x + room).min(taken - 24.0) - after - 30.0;
    if !page.saved.is_empty() && saved_room >= measure(&TEXT, page.saved, 28.0) {
        let mark = if page.saved == "Saved" {
            inks.dim
        } else {
            inks.accent
        };
        canvas.rounded([after, 50.0, 12.0, 12.0], 6.0, mark, None);
        canvas.text(
            page.saved,
            (after + 20.0, 66.0),
            28.0,
            inks.dim,
            0.0,
            saved_room,
        );
    }
    if hover == Some(Spot::Note) {
        canvas.rounded(
            [NOTE_FROM, 14.0, ZOOM[0] - 12.0 - NOTE_FROM, 80.0],
            20.0,
            inks.line,
            None,
        );
    }
    let right = ZOOM[0] - 24.0;
    let ink = if page.note_lit { inks.accent } else { inks.ink };
    canvas.write(&DOTS, &page.note, (right, 74.0), size, ink, 1.0, NOTE_ROOM);
    let mut x = right - measure(&DOTS, &page.note, size) - 48.0;
    if let Some(position) = &page.transport.position {
        let size = fitting(&DOTS, position, 56.0, 160.0);
        canvas.write(&DOTS, position, (x, 74.0), size, inks.ink, 1.0, 160.0);
        x -= measure(&DOTS, position, 56.0).min(160.0) + 18.0;
    }
    let (cx, cy) = (x - 14.0, 54.0);
    match page.transport.state {
        Run::Stopped => {}
        Run::Playing => canvas.triangle((cx, cy), 15.0, inks.ink),
        Run::Recording => {
            canvas.rounded([cx - 14.0, cy - 14.0, 28.0, 28.0], 14.0, inks.accent, None)
        }
        Run::Armed => canvas.rounded(
            [cx - 12.0, cy - 12.0, 24.0, 24.0],
            12.0,
            inks.accent,
            Some(5.0),
        ),
    }
}

/// A mode that changes what the pads do, over the title's zone: what it is in dot type, and how
/// to leave it under that, light on the accent colour.
/// A pad mode, over the title zone. It starts with the page's title, so the page it covers is
/// still named: "STEPS · MUTE".
///
/// The "<" stays at its left edge wherever the header shows it: it is the only way back the
/// device has, and the banner's words may name it.
fn banner(
    canvas: &mut Canvas,
    title: &str,
    what: &str,
    leave: &str,
    back: bool,
    taken: f32,
    inks: &Inks,
) {
    let on = rgb(design::color(&format!(
        "os.{}.onAccent",
        if inks.light { "light" } else { "dark" }
    )));
    // It stops short of the play counter, so a mode never hides where the beat is.
    let (x, wide) = (EDGE - 18.0, (NOTE_FROM - EDGE).min(taken - 12.0 - EDGE));
    canvas.rounded([x, 6.0, wide, 96.0], 20.0, inks.accent, None);
    let room = wide - 36.0;
    // Beside the mode's name only: the line under it keeps the whole width for its words.
    let mut from = EDGE;
    if back {
        canvas.chevron((EDGE + 12.0, 38.0), 13.0, on);
        from += 42.0;
    }
    let top = room - (from - EDGE);
    let (title, what) = (title.to_uppercase(), what.to_uppercase());
    let both = format!("{title} · {what}");
    // Only when both fit: the mode itself must never be cut short.
    let what = if title.is_empty()
        || what.starts_with(&title)
        || measure(&DOTS, &both, 44.0 * 2.0 / 3.0) > top
    {
        what
    } else {
        both
    };
    let size = fitting(&DOTS, &what, 44.0, top);
    canvas.write(&DOTS, &what, (from, 52.0), size, on, 0.0, top);
    let size = fitting(&TEXT, leave, 28.0, room);
    canvas.text(leave, (EDGE, 88.0), size, on, 0.0, room);
}

/// The page's rows on the left when it has several, then the next step to take.
fn hint_line(canvas: &mut Canvas, page: &Page, inks: &Inks, over: bool) {
    let mut x = EDGE;
    let end = WIDTH - EDGE;
    if let Some((rows, at)) = &page.rows {
        for (index, name) in rows.iter().enumerate() {
            let wide = measure(&TEXT, name, 36.0);
            if x + wide > end {
                break;
            }
            let chosen = index == *at;
            canvas.text(
                name,
                (x, HINT),
                36.0,
                if chosen { inks.ink } else { inks.dim },
                0.0,
                wide + 1.0,
            );
            if chosen {
                canvas.rounded([x, HINT + 10.0, wide, 5.0], 2.5, inks.accent, None);
            }
            x += wide + 30.0;
        }
        x += 20.0;
    }
    let room = end - x;
    if page.said && page.rows.is_none() {
        // An answer to a key just pressed: framed, in ink, so it is seen.
        let wide = measure(&TEXT, &page.hint, 38.0).min(room - 40.0);
        canvas.rounded(
            [x - 16.0, HINT - 40.0, wide + 32.0, 56.0],
            16.0,
            inks.line,
            None,
        );
        canvas.text(
            &page.hint,
            (x, HINT + 1.0),
            38.0,
            inks.ink,
            0.0,
            room - 40.0,
        );
        return;
    }
    if room > 120.0 {
        let color = if over || page.said {
            inks.ink
        } else {
            inks.dim
        };
        let align = if page.rows.is_some() { 1.0 } else { 0.0 };
        let at = if page.rows.is_some() { end } else { x };
        canvas.text(&page.hint, (at, HINT), 36.0, color, align, room);
    }
}

/// A knob's value, big over the body for a moment after it turns.
fn popup(canvas: &mut Canvas, popup: &Popup, inks: &Inks) {
    let color = dial_color(popup.knob, inks.light);
    let wide = WIDTH - EDGE * 2.0;
    let frame = [EDGE - 14.0, TOP - 4.0, wide + 28.0, BOTTOM - TOP + 8.0];
    canvas.rounded(frame, 22.0, color, Some(4.0));
    let inside = wide - 40.0;
    let x = EDGE + 20.0;
    canvas.text(&popup.name, (x, TOP + 62.0), 44.0, inks.dim, 0.0, inside);
    // A long value is drawn smaller rather than cut short.
    let size = fitting(&DOTS, &popup.value, 150.0, inside);
    canvas.write(
        &DOTS,
        &popup.value,
        (x + inside, TOP + 170.0),
        size,
        inks.ink,
        1.0,
        inside,
    );
    let bar = TOP + 212.0;
    canvas.rounded([x, bar, inside, 16.0], 8.0, inks.line, None);
    let share = popup.share.clamp(0.0, 1.0);
    if share > 0.0 {
        canvas.rounded([x, bar, inside * share, 16.0], 8.0, color, None);
    }
    canvas.rounded(
        [x + inside * share - 16.0, bar - 8.0, 32.0, 32.0],
        16.0,
        color,
        None,
    );
}

/// The zoom button: corners pointing in, to open the touch screen over the whole view; corners
/// pointing out once the camera is down over the screen.
fn zoom(canvas: &mut Canvas, zoomed: bool, over: bool, inks: &Inks) {
    let [x, y, w, h] = ZOOM;
    canvas.rounded(ZOOM, 20.0, inks.line, None);
    if over {
        canvas.rounded(
            [x + 2.0, y + 2.0, w - 4.0, h - 4.0],
            18.0,
            inks.ink,
            Some(3.0),
        );
    }
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    // Four corners: out at the edge pointing in to zoom in, near the middle pointing out to come back.
    let (reach, way) = if zoomed { (6.0, 1.0) } else { (17.0, -1.0) };
    let arm = 10.0;
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (px, py) = (cx + sx * reach, cy + sy * reach);
        let (ex, ey) = (px + sx * way * arm, py + sy * way * arm);
        canvas.rect(px.min(ex) - 2.0, py - 2.0, arm + 4.0, 4.0, inks.ink);
        canvas.rect(px - 2.0, py.min(ey) - 2.0, 4.0, arm + 4.0, inks.ink);
    }
}

fn body(canvas: &mut Canvas, body: &Body, inks: &Inks, hover: Option<Spot>) {
    let over = |index: usize| matches!(hover, Some(Spot::Item(at)) if at == index);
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
            if let Some(Spot::Along(share)) = hover {
                canvas.rect(EDGE + wide * share - 1.0, TOP, 2.0, BOTTOM - TOP, inks.dim);
            }
        }
        Body::List { rows, at } => {
            let first = first_row(*at, rows.len());
            for (line, (name, note)) in rows.iter().skip(first).take(ROWS).enumerate() {
                let [x, y, w, h] = row(line);
                let chosen = first + line == *at;
                if chosen {
                    canvas.rounded([x - 18.0, y, w + 36.0, h], 16.0, inks.ink, None);
                } else if over(first + line) {
                    canvas.rounded([x - 18.0, y, w + 36.0, h], 16.0, inks.line, None);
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
        Body::Steps {
            steps,
            others,
            at,
            now,
        } => {
            for (index, level) in steps.iter().enumerate() {
                let cell = step(index);
                let [x, y, w, h] = cell;
                let beat = index % 4 == 0;
                canvas.rounded(
                    cell,
                    12.0,
                    if over(index) || beat {
                        inks.dim
                    } else {
                        inks.line
                    },
                    Some(if over(index) { 5.0 } else { 3.0 }),
                );
                // The step's number at the left, as printed on its pad; the hit fills the rest.
                let number = if *at == index { inks.ink } else { inks.dim };
                let label = (index + 1).to_string();
                canvas.text(
                    &label,
                    (x + 16.0, y + h * 0.5 + 9.0),
                    26.0,
                    number,
                    0.0,
                    40.0,
                );
                let room = [x + 60.0, y + 8.0, w - 104.0, h - 16.0];
                if *level > 0.0 {
                    let wide = room[2] * (0.25 + 0.75 * level);
                    canvas.rounded([room[0], room[1], wide, room[3]], 8.0, inks.ink, None);
                }
                // The other sounds that hit here, as small dots at the right, so the whole
                // beat shows: up to six, three high.
                let count = others.get(index).copied().unwrap_or(0).min(6);
                for dot in 0..count {
                    let (across, down) = (f32::from(dot / 3), f32::from(dot % 3));
                    let dot = [
                        x + w - 22.0 - across * 13.0,
                        y + 10.0 + down * 13.0,
                        9.0,
                        9.0,
                    ];
                    canvas.rounded(dot, 4.5, inks.dim, None);
                }
                if *now == Some(index) {
                    canvas.rounded([x + 2.0, y + 6.0, 7.0, h - 12.0], 3.5, inks.accent, None);
                }
                if *at == index {
                    let ring = [x - 4.0, y - 4.0, w + 8.0, h + 8.0];
                    canvas.rounded(ring, 15.0, inks.accent, Some(4.0));
                }
            }
        }
        Body::Strips { strips, at } => {
            for (index, strip) in strips.iter().enumerate() {
                let [x, top, w, h] = column(index);
                // The pad's number on top, so a strip can be found from the pads.
                let number = if *at == index { inks.ink } else { inks.dim };
                canvas.text(
                    &(index + 1).to_string(),
                    (x + w / 2.0, top + 26.0),
                    28.0,
                    number,
                    0.5,
                    w,
                );
                let (y, h) = (top + 40.0, h - 40.0);
                if over(index) {
                    canvas.rounded([x, y - 8.0, w, h + 30.0], 12.0, inks.line, None);
                }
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
        Body::Grid { cells, at } => {
            for (index, (name, note)) in cells.iter().enumerate() {
                let [x, y, w, h] = cell(index, cells.len());
                let chosen = index == *at;
                if chosen {
                    canvas.rounded([x, y, w, h], 18.0, inks.ink, None);
                } else {
                    let over = over(index);
                    canvas.rounded(
                        [x, y, w, h],
                        18.0,
                        inks.line,
                        if over { None } else { Some(3.0) },
                    );
                }
                let (ink, dim) = if chosen {
                    (inks.back, inks.back)
                } else {
                    (inks.ink, inks.dim)
                };
                canvas.text(name, (x + 22.0, y + 54.0), 42.0, ink, 0.0, w - 44.0);
                canvas.text(note, (x + 22.0, y + h - 22.0), 28.0, dim, 0.0, w - 44.0);
            }
        }
        Body::Pads { names, at } => {
            for (index, name) in names.iter().enumerate() {
                let [x, y, w, h] = pad_cell(index);
                let chosen = *at == Some(index);
                let empty = name.is_empty();
                if chosen {
                    canvas.rounded([x, y, w, h], 14.0, inks.ink, None);
                } else {
                    let line = if over(index) { 5.0 } else { 3.0 };
                    canvas.rounded([x, y, w, h], 14.0, inks.line, Some(line));
                }
                let (ink, dim) = if chosen {
                    (inks.back, inks.back)
                } else {
                    (inks.ink, inks.dim)
                };
                let base = y + h * 0.5 + 12.0;
                canvas.text(
                    &(index + 1).to_string(),
                    (x + 18.0, base),
                    28.0,
                    dim,
                    0.0,
                    44.0,
                );
                let (name, ink) = if empty {
                    ("empty", dim)
                } else {
                    (name.as_str(), ink)
                };
                canvas.text(name, (x + 66.0, base), 34.0, ink, 0.0, w - 80.0);
            }
        }
        Body::Effects {
            filter,
            echo,
            crunch,
        } => effects(canvas, [*filter, *echo, *crunch], inks),
        Body::Meter {
            big,
            small,
            level,
            mark,
        } => {
            canvas.text(big, (EDGE, middle - 30.0), 76.0, inks.ink, 0.0, wide);
            canvas.text(small, (EDGE, middle + 28.0), 40.0, inks.dim, 0.0, wide);
            let top = middle + 66.0;
            canvas.rounded([EDGE, top, wide, 22.0], 11.0, inks.line, None);
            let share = meter_share(*level);
            if share > 0.0 {
                // Near the top it turns to the accent: louder would clip.
                let color = if share > 0.95 { inks.accent } else { inks.ink };
                canvas.rounded([EDGE, top, wide * share.max(0.02), 22.0], 11.0, color, None);
            }
            if let Some(mark) = mark {
                canvas.rect(EDGE + wide * mark - 2.0, top - 8.0, 4.0, 38.0, inks.accent);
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

/// The filter's curve, the echo's repeats and the crunch's clipped wave, each over its knob.
fn effects(canvas: &mut Canvas, [filter, echo, crunch]: [f32; 3], inks: &Inks) {
    let column = (WIDTH - EDGE * 2.0) / 3.0;
    let (top, bottom) = (TOP + 20.0, BOTTOM - 30.0);
    let tall = bottom - top;
    for index in 0..3 {
        let x = EDGE + column * index as f32;
        let wide = column - 34.0;
        let color = dial_color(index, inks.light);
        canvas.rect(x, bottom, wide, 3.0, inks.line);
        let along = |share: f32| x + wide * share;
        match index {
            0 => {
                // Low pass below the middle, high pass above it, flat when off.
                let points: Vec<_> = (0..=60)
                    .map(|step| {
                        let f = step as f32 / 60.0;
                        let gain = if filter < 0.49 {
                            let cut = filter * 2.0;
                            (1.0 - ((f - cut) * 6.0).max(0.0)).clamp(0.0, 1.0)
                        } else if filter > 0.51 {
                            let cut = (filter - 0.5) * 2.0;
                            (1.0 - ((cut - f) * 6.0).max(0.0)).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        (along(f), bottom - 6.0 - (tall - 20.0) * 0.8 * gain)
                    })
                    .collect();
                canvas.line(&points, 7.0, color);
            }
            1 => {
                // The sound, then its repeats fading by how much echo there is.
                for tap in 0..6 {
                    let level = if tap == 0 {
                        1.0
                    } else {
                        echo.powf(tap as f32 * 0.7) * 0.9
                    };
                    if tap > 0 && echo < 0.01 {
                        break;
                    }
                    let h = (tall - 20.0) * 0.8 * level;
                    let ink = if tap == 0 { inks.ink } else { color };
                    canvas.rounded(
                        [along(tap as f32 / 6.0) + 4.0, bottom - h, 18.0, h],
                        6.0,
                        ink,
                        None,
                    );
                }
            }
            _ => {
                // One wave, driven harder into its ceiling as crunch goes up.
                let drive = 1.0 + crunch * 8.0;
                let middle = (top + bottom) / 2.0;
                let points: Vec<_> = (0..=80)
                    .map(|step| {
                        let f = step as f32 / 80.0;
                        let wave =
                            ((f * std::f32::consts::TAU * 2.0).sin() * drive).clamp(-1.0, 1.0);
                        (along(f), middle - wave * tall * 0.38)
                    })
                    .collect();
                canvas.line(&points, 7.0, color);
            }
        }
    }
}

/// Where one of `count` grid cells sits: two rows, up to four across, more rows past eight.
fn cell(index: usize, count: usize) -> [f32; 4] {
    let across = count.div_ceil(2).clamp(1, 4);
    let down = count.div_ceil(across).max(1);
    let gap = 16.0;
    let wide = (WIDTH - EDGE * 2.0 + gap) / across as f32;
    let tall = (BOTTOM - TOP + gap) / down as f32;
    let (col, row) = ((index % across) as f32, (index / across) as f32);
    [EDGE + wide * col, TOP + tall * row, wide - gap, tall - gap]
}

/// Where pad `index` of a bank sits in the map of the pads: four across, pad 1 bottom left
/// and pad 13 top left, as on the device.
fn pad_cell(index: usize) -> [f32; 4] {
    let gap = 12.0;
    let wide = (WIDTH - EDGE * 2.0 + gap) / 4.0;
    let tall = (BOTTOM - TOP + gap) / 4.0;
    let (col, row) = ((index % 4) as f32, (3 - index / 4 % 4) as f32);
    [EDGE + wide * col, TOP + tall * row, wide - gap, tall - gap]
}

/// Where along a value's bar a point across the screen (0 to 1) falls.
pub fn dial_share(index: usize, x: f32) -> f32 {
    let column = (WIDTH - EDGE * 2.0) / 3.0;
    let start = EDGE + column * index as f32;
    ((x * WIDTH - start) / (column - 34.0)).clamp(0.0, 1.0)
}

fn first_row(at: usize, rows: usize) -> usize {
    at.saturating_sub(1).min(rows.saturating_sub(ROWS))
}

fn row(line: usize) -> [f32; 4] {
    let tall = (BOTTOM - TOP) / ROWS as f32;
    [EDGE, TOP + tall * line as f32, WIDTH - EDGE * 2.0, tall]
}

/// A step's box: four across, four up, in the places of the pads (step 1 bottom left).
fn step(index: usize) -> [f32; 4] {
    let wide = (WIDTH - EDGE * 2.0) / 4.0;
    let tall = (BOTTOM - TOP) / 4.0;
    let (across, up) = ((index % 4) as f32, (index / 4) as f32);
    [
        EDGE + wide * across + 8.0,
        BOTTOM - tall * (up + 1.0) + 5.0,
        wide - 16.0,
        tall - 10.0,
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
    /// The tempo at the top right: opens the tempo.
    Note,
    /// The zoom button in the corner.
    Zoom,
    /// One of the three values, and where along its bar.
    Dial(usize, f32),
    Item(usize),
    /// How far along the waveform.
    Along(f32),
    Hint,
}

/// `x` and `y` run from 0 to 1 across the screen.
pub fn spot(page: &Page, x: f32, y: f32) -> Option<Spot> {
    let (x, y) = (x * WIDTH, y * HEIGHT);
    if y < TOP - 6.0 {
        return Some(if x > ZOOM[0] - 16.0 {
            Spot::Zoom
        } else if x > NOTE_FROM {
            Spot::Note
        } else {
            Spot::Title
        });
    }
    if y >= DIALS_TOP {
        let column = (WIDTH - EDGE * 2.0) / 3.0;
        let index = ((x - EDGE) / column).clamp(0.0, 2.0) as usize;
        return Some(Spot::Dial(index, dial_share(index, x / WIDTH)));
    }
    if y > BOTTOM + 8.0 {
        return Some(Spot::Hint);
    }
    match &page.body {
        Body::List { rows, at } => {
            let line = ((y - TOP) / ((BOTTOM - TOP) / ROWS as f32)).clamp(0.0, ROWS as f32 - 1.0);
            let index = first_row(*at, rows.len()) + line as usize;
            (index < rows.len()).then_some(Spot::Item(index))
        }
        Body::Steps { steps, .. } => {
            let across = ((x - EDGE) / ((WIDTH - EDGE * 2.0) / 4.0)).clamp(0.0, 3.0) as usize;
            let up = ((BOTTOM - y) / ((BOTTOM - TOP) / 4.0)).clamp(0.0, 3.0) as usize;
            let index = across + up * 4;
            (index < steps.len()).then_some(Spot::Item(index))
        }
        Body::Strips { .. } => Some(Spot::Item(
            ((x - EDGE) / ((WIDTH - EDGE * 2.0) / 16.0)).clamp(0.0, 15.0) as usize,
        )),
        Body::Wave { .. } => Some(Spot::Along(
            ((x - EDGE) / (WIDTH - EDGE * 2.0)).clamp(0.0, 1.0),
        )),
        Body::Grid { cells, .. } => (0..cells.len())
            .find(|index| {
                let [cx, cy, w, h] = cell(*index, cells.len());
                x >= cx - 8.0 && x <= cx + w + 8.0 && y >= cy - 8.0 && y <= cy + h + 8.0
            })
            .map(Spot::Item),
        Body::Pads { names, .. } => (0..names.len())
            .find(|index| {
                let [cx, cy, w, h] = pad_cell(*index);
                x >= cx - 6.0 && x <= cx + w + 6.0 && y >= cy - 6.0 && y <= cy + h + 6.0
            })
            .map(Spot::Item),
        Body::Words { .. } | Body::Progress { .. } | Body::Effects { .. } | Body::Meter { .. } => {
            Some(Spot::Hint)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_look_as_tiny_skia_draws_them() {
        let ink = Color::from_rgba8(40, 90, 200, 180);
        for (rect, r) in [
            ([3.3, 4.6, 40.2, 20.7], 0.0),
            ([10.0, 10.0, 1.5, 44.0], 0.0),
            ([2.5, 3.25, 50.0, 30.0], 8.0),
            ([20.2, 5.7, 14.0, 22.0], 7.0),
            ([5.0, 40.0, 54.0, 9.0], 30.0),
        ] {
            let mut quick = Canvas {
                pixels: Pixmap::new(64, 64).unwrap(),
                cut: Vec::new(),
            };
            quick.pixels.fill(Color::WHITE);
            let mut slow = Canvas {
                pixels: quick.pixels.clone(),
                cut: Vec::new(),
            };
            quick.fill_box(rect, r, ink);
            let [x, y, w, h] = rect;
            let r: f32 = f32::min(r, w.min(h) / 2.0);
            let mut path = PathBuilder::new();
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
            let mut paint = Paint::default();
            paint.set_color(ink);
            slow.pixels.fill_path(
                &path.finish().unwrap(),
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            let apart: Vec<i32> = quick
                .pixels
                .data()
                .iter()
                .zip(slow.pixels.data())
                .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                .collect();
            let most = apart.iter().max().copied().unwrap_or(0);
            let mean = apart.iter().sum::<i32>() as f32 / apart.len() as f32;
            assert!(most <= 40 && mean < 0.5, "{rect:?} r {r}: {most} {mean}");
        }
    }

    fn page(body: Body) -> Page {
        let dial = |name| Dial {
            name,
            value: "0".into(),
            share: 0.5,
        };
        Page {
            title: "Test".into(),
            subject: "Kick".into(),
            note: "120".into(),
            note_lit: false,
            transport: Transport {
                state: Run::Playing,
                position: Some("2.3".into()),
            },
            body,
            dials: [dial("Speed"), dial("Pitch"), dial("Space")],
            hint: "Play a pad".into(),
            said: false,
            rows: Some((vec!["Trim".into(), "Chop".into()], 1)),
            shift: false,
            popup: None,
            light: false,
            back: true,
            saved: "Saved",
            zoomed: false,
            pointer: Some((0.5, 0.5)),
            banner: None,
            focus: None,
        }
    }

    #[test]
    fn the_chop_knob_names_fit_beside_their_values() {
        let room = (WIDTH - EDGE * 2.0) / 3.0 - 34.0;
        for (name, value) in [
            ("Sensitivity", "100%"),
            ("Slices", "By hand"),
            ("Slice", "32 of 32"),
        ] {
            let value = measure(&DOTS, value, 56.0);
            assert!(measure(&TEXT, name, 42.0) <= room - value - 20.0, "{name}");
        }
    }

    #[test]
    fn the_pad_and_tempo_on_the_right_are_never_cut() {
        let mut page = page(Body::Words {
            big: String::new(),
            small: String::new(),
        });
        page.title = "SONG".into();
        page.subject = "plays 1 2 1 2 3 3 4 1 2 1 2 3 3 4".into();
        let positions = [None, Some("1.1"), Some("12.4"), Some("128.4")];
        for sequence in 1..=64 {
            for tempo in ["90", "90.5", "123", "174.3", "300"] {
                for position in positions {
                    let note = format!("SEQ {sequence} · A01 · {tempo} BPM");
                    page.note = note.clone();
                    page.transport.position = position.map(str::to_owned);
                    let cut = cut_words(&page);
                    assert!(!cut.contains(&note), "{note} is cut: {cut:?}");
                    if let Some(position) = position {
                        assert!(!cut.iter().any(|words| words == position), "{position}");
                    }
                }
            }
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
        assert_eq!(spot(&page, 0.98, 0.05), Some(Spot::Zoom));
    }

    #[test]
    fn the_values_can_be_set_by_clicking_along_their_bars() {
        let page = page(Body::Words {
            big: String::new(),
            small: String::new(),
        });
        let column = (WIDTH - EDGE * 2.0) / 3.0;
        for index in 0..3 {
            let start = EDGE + column * index as f32;
            let middle = (start + (column - 34.0) / 2.0) / WIDTH;
            match spot(&page, middle, 0.8) {
                Some(Spot::Dial(at, share)) => {
                    assert_eq!(at, index);
                    assert!((share - 0.5).abs() < 0.01, "{share}");
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_turned_knob_draws_over_the_body() {
        let mut shown = page(Body::Words {
            big: String::new(),
            small: String::new(),
        });
        let plain = draw(&shown);
        shown.popup = Some(Popup {
            name: "Pitch".into(),
            value: "+24".into(),
            share: 1.0,
            knob: 1,
        });
        shown.shift = true;
        shown.transport.state = Run::Recording;
        assert_ne!(draw(&shown), plain);
    }

    #[test]
    fn a_mode_banner_draws_over_the_title() {
        let mut shown = page(Body::Words {
            big: String::new(),
            small: String::new(),
        });
        let plain = draw(&shown);
        shown.banner = Some((
            "16 Levels: pitch".into(),
            "Press 16 LEVELS again to leave".into(),
        ));
        let marked = draw(&shown);
        assert_ne!(marked, plain);
        // The title's zone is filled with the accent colour around the words.
        let accent = inks(false).accent.to_color_u8();
        let index = ((20 * SIZE.0 + (EDGE as u32 + 4)) * 4) as usize;
        assert_eq!(
            marked[index..index + 3],
            [accent.red(), accent.green(), accent.blue()]
        );
    }

    #[test]
    fn a_banner_keeps_the_way_back_in_sight() {
        let mut shown = page(Body::Words {
            big: String::new(),
            small: String::new(),
        });
        shown.banner = Some(("Solo".into(), "SHIFT + MUTE again: off".into()));
        let on = rgb(design::color("os.dark.onAccent")).to_color_u8();
        // The point of the "<", at the banner's left edge.
        let at = ((38 * SIZE.0 + (EDGE as u32 + 6)) * 4) as usize;
        let with = draw(&shown);
        assert_eq!(with[at..at + 3], [on.red(), on.green(), on.blue()]);
        // HOME has no "<", so its banner has none either, unless its words name it.
        shown.back = false;
        assert!(!shows_back(&shown));
        let accent = inks(false).accent.to_color_u8();
        assert_eq!(
            draw(&shown)[at..at + 3],
            [accent.red(), accent.green(), accent.blue()]
        );
        shown.banner = Some(("Press a pad: Kick".into(), "<: cancel".into()));
        assert!(shows_back(&shown));
        assert_eq!(draw(&shown), {
            shown.back = true;
            draw(&shown)
        });
    }

    #[test]
    fn a_click_lands_on_the_cell_it_shows() {
        let cells = vec![(String::new(), String::new()); 6];
        let page = page(Body::Grid { cells, at: 0 });
        for index in 0..6 {
            let [x, y, w, h] = cell(index, 6);
            let found = spot(&page, (x + w / 2.0) / WIDTH, (y + h / 2.0) / HEIGHT);
            assert_eq!(found, Some(Spot::Item(index)));
        }
    }

    #[test]
    fn the_pad_map_sits_as_the_pads_do() {
        let page = page(Body::Pads {
            names: vec![String::new(); 16],
            at: None,
        });
        // Pad 1 bottom left, pad 13 top left, pad 16 top right.
        for (pad, x, y) in [(0, 0.1, 0.55), (12, 0.1, 0.22), (15, 0.9, 0.22)] {
            assert_eq!(spot(&page, x, y), Some(Spot::Item(pad)));
        }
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
                others: vec![2, 0, 1],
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
            Body::Grid {
                cells: vec![("Play".into(), "Mode, Group".into()); 6],
                at: 2,
            },
            Body::Pads {
                names: (0..16)
                    .map(|pad| {
                        if pad % 2 == 0 {
                            "Kick".into()
                        } else {
                            String::new()
                        }
                    })
                    .collect(),
                at: Some(4),
            },
            Body::Effects {
                filter: 0.3,
                echo: 0.5,
                crunch: 0.8,
            },
            Body::Meter {
                big: "Listening".into(),
                small: "Starts with the first sound".into(),
                level: 0.3,
                mark: Some(0.4),
            },
        ] {
            let pixels = draw(&page(body));
            assert_eq!(pixels.len(), (WIDTH * HEIGHT * 4.0) as usize);
            assert!(pixels.chunks(4).any(|pixel| pixel[0] > 200));
        }
    }
}
