//! The touch screen: the device's own system with room to click, like a big sampler's touchscreen.
//! It looks like the device's screen and is drawn on it, or over the whole window.
//! Everything is laid out in points and drawn at any pixel density.

use std::sync::Arc;

use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

use super::{Canvas, DOTS, TEXT, dial_color, inks, measure, rgb};
use crate::design;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Main,
    Grid,
    Sample,
    Program,
    Mixer,
    Sounds,
}

pub const TABS: [(Tab, &str); 6] = [
    (Tab::Main, "Main"),
    (Tab::Grid, "Grid"),
    (Tab::Sample, "Sample"),
    (Tab::Program, "Program"),
    (Tab::Mixer, "Mixer"),
    (Tab::Sounds, "Sounds"),
];

/// Ways to chop, as the Sample edit page names them.
pub const CHOPS: [&str; 6] = ["Hits", "2", "4", "8", "16", "32"];

/// Everything the full-window screen shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub tab: Tab,
    pub light: bool,
    pub playing: bool,
    /// Waiting for the first hit, or recording.
    pub armed: bool,
    pub recording: bool,
    pub tempo: f64,
    pub hint: String,
    pub sequence: Sequence,
    pub tracks: Vec<TrackRow>,
    pub track: usize,
    pub bank: usize,
    /// The sixteen pads of the bank shown.
    pub pads: Vec<PadCell>,
    /// The selected pad, if it is in this bank.
    pub pad: Option<usize>,
    pub chosen: Chosen,
    pub grid: Grid,
    pub sample: Option<Sample>,
    /// Where the pointer is, in points.
    pub pointer: Option<(f32, f32)>,
    /// Drawn over the whole window, round the window's own buttons at the top left.
    pub window: bool,
    /// While recording: how far through, and what to say about it.
    pub progress: Option<(f32, String)>,
    /// Program: every value of the selected pad, a card of three per page, then Notes and Timing.
    pub cards: Vec<Card>,
    /// Mixer: the sixteen pads of the bank, and the live effects on everything.
    pub strips: Vec<MixStrip>,
    pub master: Vec<Knob>,
    pub browser: Browser,
}

/// One value on a card, set by dragging along it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Knob {
    pub name: String,
    pub value: String,
    pub share: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub name: String,
    pub knobs: Vec<Knob>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixStrip {
    pub name: String,
    pub color: u8,
    pub used: bool,
    pub level: f32,
    pub pan: f32,
    pub send: f32,
    pub mute: bool,
    pub solo: bool,
}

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sequence {
    pub name: String,
    pub index: usize,
    pub count: usize,
    /// None for a free take.
    pub bars: Option<u32>,
    pub meter: (u8, u8),
    pub swing: f64,
    pub seconds: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackRow {
    pub name: String,
    pub mute: bool,
    pub level: f32,
    pub hits: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadCell {
    pub name: String,
    pub color: u8,
    pub used: bool,
    pub mute: bool,
    /// How brightly it shows a hit right now, 0 to 1.
    pub lit: f32,
}

/// The selected pad's main values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    pub label: String,
    pub name: String,
    pub used: bool,
    pub level: f32,
    pub pan: f32,
    pub semitones: i8,
    pub mode: &'static str,
    pub mute: bool,
}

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub name: String,
    pub seconds: f64,
    pub peaks: Arc<Vec<f32>>,
    /// Shares of the whole sound.
    pub start: f32,
    pub end: f32,
    pub cuts: Vec<f32>,
    pub parts: usize,
    pub chop: usize,
    pub reverse: bool,
    pub normalize: bool,
    pub gain: f32,
    pub semitones: i8,
    pub fade_in: f32,
    pub fade_out: f32,
    /// How far it has played, as a share of the whole sound.
    pub at: Option<f32>,
}

/// Values set by dragging along them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Level,
    Pan,
    Pitch,
    Swing,
    Gain,
    FadeIn,
    FadeOut,
}

/// What a click lands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Tab(Tab),
    Close,
    Play,
    Stop,
    Record,
    /// Dragged up or across to change.
    Tempo,
    /// One beat a minute slower or faster.
    TempoBy(i32),
    Tap,
    Sequence(i32),
    NewSequence,
    Bars(i32),
    Meter,
    Track(usize),
    TrackMute(usize),
    Bank(usize),
    Pad(usize),
    /// How the selected pad plays: once, while held, or looped.
    Mode(usize),
    Mute,
    /// A pad's name in the grid: plays and picks it.
    Row(usize),
    Value(Value),
    /// The grid of hits: which steps it shows.
    Cells {
        from: usize,
        steps: usize,
    },
    /// How hard each hit of the selected pad is.
    Lane {
        from: usize,
        steps: usize,
    },
    Page(i32),
    Wave,
    /// A trim handle, and the wave it moves along.
    Trim {
        end: bool,
        wave: [f32; 4],
    },
    Chop(usize),
    SendParts,
    Reverse,
    Normalize,
    Preview,
    AddFile,
    /// The grid shows the sixteen pads, or the notes of one.
    Notes,
    /// The notes an octave lower or higher.
    Octave(i32),
    /// A row of the piano roll: plays that note.
    Key(usize),
    /// The pad before or after the selected one.
    PadBy(i32),
    /// A value on a Program card.
    Knob {
        card: usize,
        index: usize,
    },
    /// A pad's strip in the Mixer: its fader, pan, echo, mute, solo, and its name.
    Fader(usize),
    Pan(usize),
    Send(usize),
    StripMute(usize),
    StripSolo(usize),
    Strip(usize),
    TrackLevel(usize),
    Master(usize),
    Folder(usize),
    Sound(usize),
    /// Shows rows further on or back, by this many.
    List(i32),
    Hear,
    Place,
    AddLayer,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub rect: [f32; 4],
    pub spot: Spot,
}

impl Hit {
    /// How far across, 0 to 1.
    pub fn across(&self, x: f32) -> f32 {
        let [left, _, wide, _] = self.rect;
        ((x - left) / wide.max(1.0)).clamp(0.0, 1.0)
    }

    /// How far up, 0 at the bottom to 1 at the top.
    pub fn up(&self, y: f32) -> f32 {
        let [_, top, _, tall] = self.rect;
        (1.0 - (y - top) / tall.max(1.0)).clamp(0.0, 1.0)
    }

    /// Which of the sixteen rows and which step a point in the grid falls on.
    pub fn cell(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let (Spot::Cells { from, steps } | Spot::Lane { from, steps }) = self.spot else {
            return None;
        };
        let [left, top, wide, tall] = self.rect;
        let step = ((x - left) / wide * steps as f32).clamp(0.0, steps as f32 - 1.0) as usize;
        let row = ((y - top) / tall * 16.0).clamp(0.0, 15.0) as usize;
        Some((row, from + step))
    }
}

/// The topmost thing under a point.
pub fn hit_at(hits: &[Hit], (x, y): (f32, f32)) -> Option<Hit> {
    hits.iter()
        .rev()
        .copied()
        .find(|hit| inside(hit.rect, x, y))
}

fn inside([left, top, wide, tall]: [f32; 4], x: f32, y: f32) -> bool {
    x >= left && x < left + wide && y >= top && y < top + tall
}

/// The device screen's own colours, and a few made from them.
struct Palette {
    back: Color,
    /// A faint fill for things that can be pressed.
    tile: Color,
    line: Color,
    ink: Color,
    dim: Color,
    accent: Color,
    /// Text and marks drawn on the accent.
    on_accent: Color,
}

fn palette(light: bool) -> Palette {
    let inks = inks(light);
    Palette {
        tile: mix(inks.back, inks.ink, if light { 0.05 } else { 0.085 }),
        back: inks.back,
        line: inks.line,
        ink: inks.ink,
        dim: inks.dim,
        accent: inks.accent,
        on_accent: rgb(design::color(if light {
            "os.light.onAccent"
        } else {
            "os.dark.onAccent"
        })),
    }
}

/// The pads' own colours, as on the device: orange, green, blue, white.
fn pad_color(color: u8) -> Color {
    rgb(design::color(&design::pad(usize::from(color))))
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::from_rgba(
        a.red() + (b.red() - a.red()) * t,
        a.green() + (b.green() - a.green()) * t,
        a.blue() + (b.blue() - a.blue()) * t,
        1.0,
    )
    .unwrap_or(a)
}

const TOP_BAR: f32 = 64.0;
const STATUS: f32 = 34.0;
const EDGE: f32 = 18.0;
const GAP: f32 = 14.0;
/// Room for the window's own buttons at the top left.
const WINDOW_BUTTONS: f32 = 76.0;

struct Ui {
    canvas: Canvas,
    scale: f32,
    inks: Palette,
    pointer: Option<(f32, f32)>,
    hits: Vec<Hit>,
}

impl Ui {
    fn px(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        [
            x * self.scale,
            y * self.scale,
            w * self.scale,
            h * self.scale,
        ]
    }

    fn fill(&mut self, rect: [f32; 4], radius: f32, color: Color) {
        let rect = self.px(rect);
        self.canvas.rounded(rect, radius * self.scale, color, None);
    }

    fn outline(&mut self, rect: [f32; 4], radius: f32, color: Color, width: f32) {
        let s = self.scale;
        let [x, y, w, h] = self.px(rect);
        let half = width * s / 2.0;
        self.canvas.rounded(
            [x + half, y + half, w - half * 2.0, h - half * 2.0],
            radius * s,
            color,
            Some(width * s),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        words: &str,
        x: f32,
        y: f32,
        size: f32,
        color: Color,
        align: f32,
        room: f32,
    ) {
        let s = self.scale;
        self.canvas.write(
            &TEXT,
            words,
            (x * s, y * s),
            size * s,
            color,
            align,
            room * s,
        );
    }

    /// Numbers in the screen's dot letters.
    #[allow(clippy::too_many_arguments)]
    fn dots(
        &mut self,
        words: &str,
        x: f32,
        y: f32,
        size: f32,
        color: Color,
        align: f32,
        room: f32,
    ) {
        let s = self.scale;
        self.canvas.write(
            &DOTS,
            words,
            (x * s, y * s),
            size * s,
            color,
            align,
            room * s,
        );
    }

    /// A small name in capitals above what it names.
    fn caption(&mut self, words: &str, x: f32, y: f32, room: f32) {
        self.text(words, x, y, 11.5, self.inks.dim, 0.0, room);
    }

    /// Text centred in a box.
    fn label(&mut self, words: &str, [x, y, w, h]: [f32; 4], size: f32, color: Color) {
        self.text(
            words,
            x + w / 2.0,
            y + h / 2.0 + size * 0.36,
            size,
            color,
            0.5,
            w - 8.0,
        );
    }

    fn path(&mut self, points: &[(f32, f32)], color: Color, width: Option<f32>) {
        let s = self.scale;
        let mut path = PathBuilder::new();
        for (index, (x, y)) in points.iter().enumerate() {
            if index == 0 {
                path.move_to(x * s, y * s);
            } else {
                path.line_to(x * s, y * s);
            }
        }
        if width.is_none() {
            path.close();
        }
        let Some(path) = path.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let pixels: &mut Pixmap = &mut self.canvas.pixels;
        match width {
            Some(width) => {
                let stroke = Stroke {
                    width: width * s,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                pixels.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
            None => pixels.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            ),
        }
    }

    fn over(&self, rect: [f32; 4]) -> bool {
        self.pointer.is_some_and(|(x, y)| inside(rect, x, y))
    }

    fn hit(&mut self, rect: [f32; 4], spot: Spot) {
        self.hits.push(Hit { rect, spot });
    }

    /// A key on the screen, drawn like a row of the device's lists: a thin outline, filled in when chosen.
    fn button(&mut self, rect: [f32; 4], words: &str, on: bool, spot: Spot) {
        let ink = self.face(rect, on);
        self.label(words, rect, 15.0, ink);
        self.hit(rect, spot);
    }

    /// Draws a key's face and gives back the colour for what goes on it.
    fn face(&mut self, rect: [f32; 4], on: bool) -> Color {
        if on {
            self.fill(rect, 12.0, self.inks.ink);
            return self.inks.back;
        }
        if self.over(rect) {
            self.fill(rect, 12.0, self.inks.line);
        }
        self.outline(rect, 12.0, self.inks.line, 2.0);
        self.inks.ink
    }

    /// A value as the device shows its three: a bar in its colour with a handle, the name and the number.
    fn slider(
        &mut self,
        rect: [f32; 4],
        name: &str,
        value: &str,
        share: f32,
        which: (Value, usize),
    ) {
        self.slide(rect, name, value, share, which.1, Spot::Value(which.0));
    }

    fn slide(
        &mut self,
        rect: [f32; 4],
        name: &str,
        value: &str,
        share: f32,
        color: usize,
        spot: Spot,
    ) {
        let [x, y, w, h] = rect;
        let over = self.over(rect);
        let color = dial_color(color);
        self.text(name, x, y + 16.0, 14.0, self.inks.dim, 0.0, w * 0.5);
        self.dots(value, x + w, y + 18.0, 22.0, self.inks.ink, 1.0, w * 0.5);
        let thick = if over { 7.0 } else { 4.5 };
        let middle = y + h - 10.0;
        self.fill(
            [x, middle - thick / 2.0, w, thick],
            thick / 2.0,
            self.inks.line,
        );
        let share = share.clamp(0.0, 1.0);
        if share > 0.0 {
            self.fill(
                [x, middle - thick / 2.0, w * share, thick],
                thick / 2.0,
                color,
            );
        }
        let knob = if over { 9.0 } else { 6.5 };
        let at = x + w * share;
        self.fill(
            [at - knob, middle - knob, knob * 2.0, knob * 2.0],
            knob,
            color,
        );
        self.hit(rect, spot);
    }

    /// A thin bar set by dragging across it, for the Mixer's narrow strips.
    fn bar(&mut self, rect: [f32; 4], share: f32, color: Color, middle: bool, spot: Spot) {
        let [x, y, w, h] = rect;
        let thick = if self.over(rect) { 6.0 } else { 4.0 };
        let line = [x, y + h / 2.0 - thick / 2.0, w, thick];
        self.fill(line, thick / 2.0, self.inks.line);
        let share = share.clamp(0.0, 1.0);
        let (from, to) = if middle {
            (share.min(0.5), share.max(0.5))
        } else {
            (0.0, share)
        };
        if to > from {
            self.fill(
                [x + w * from, line[1], w * (to - from), thick],
                thick / 2.0,
                color,
            );
        }
        let at = x + w * share;
        self.fill([at - 1.5, y + 2.0, 3.0, h - 4.0], 1.5, color);
        self.hit(rect, spot);
    }
}

/// The wave's outline between two shares of it, above and below its middle line.
fn outline(
    peaks: &[f32],
    from: f32,
    to: f32,
    [x, middle, wide, half]: [f32; 4],
) -> Vec<(f32, f32)> {
    if to <= from || peaks.is_empty() {
        return Vec::new();
    }
    let count = peaks.len() as f32;
    let at = |share: f32| {
        let place = (share * count - 0.5).clamp(0.0, count - 1.0);
        let (low, high) = (place.floor() as usize, place.ceil() as usize);
        let peak = peaks[low] + (peaks[high] - peaks[low]) * (place - low as f32);
        (x + wide * share, (peak * half).max(0.6))
    };
    let steps = ((to - from) * count * 2.0).ceil().max(1.0) as usize;
    let top: Vec<(f32, f32)> = (0..=steps)
        .map(|step| at(from + (to - from) * step as f32 / steps as f32))
        .collect();
    let mut shape: Vec<(f32, f32)> = top.iter().map(|(px, tall)| (*px, middle - tall)).collect();
    shape.extend(top.iter().rev().map(|(px, tall)| (*px, middle + tall)));
    shape
}

/// Draws the whole screen at `size` pixels, `scale` pixels to a point.
/// Gives back the pixels as straight RGBA and what each place does when clicked.
pub fn draw(view: &View, size: (u32, u32), scale: f32) -> (Vec<u8>, Vec<Hit>) {
    let mut ui = Ui {
        canvas: Canvas {
            pixels: Pixmap::new(size.0.max(1), size.1.max(1)).expect("the screen has a size"),
        },
        scale,
        pointer: view.pointer,
        hits: Vec::new(),
        inks: palette(view.light),
    };
    ui.canvas.pixels.fill(ui.inks.back);
    let (wide, tall) = (size.0 as f32 / scale, size.1 as f32 / scale);
    top_bar(&mut ui, view, wide);
    let area = [
        EDGE,
        TOP_BAR + 6.0,
        wide - EDGE * 2.0,
        tall - TOP_BAR - STATUS - 10.0,
    ];
    match view.tab {
        Tab::Main => main_page(&mut ui, view, area),
        Tab::Grid => grid_page(&mut ui, view, area),
        Tab::Sample => sample_page(&mut ui, view, area),
        Tab::Program => program_page(&mut ui, view, area),
        Tab::Mixer => mixer_page(&mut ui, view, area),
        Tab::Sounds => sounds_page(&mut ui, view, area),
    }
    status(&mut ui, view, wide, tall);
    (ui.canvas.pixels.take(), ui.hits)
}

/// The bottom line: what to do next, or how far a recording has got.
fn status(ui: &mut Ui, view: &View, wide: f32, tall: f32) {
    let base = tall - STATUS / 2.0 + 5.0;
    let right = format!("{}  {}", view.chosen.label, view.chosen.name);
    ui.text(
        &right,
        wide - EDGE,
        base,
        14.0,
        ui.inks.ink,
        1.0,
        wide * 0.25,
    );
    if let Some((share, words)) = &view.progress {
        ui.fill([EDGE, base - 12.0, 12.0, 12.0], 6.0, ui.inks.accent);
        ui.text(words, EDGE + 20.0, base, 14.0, ui.inks.ink, 0.0, 220.0);
        let bar = [EDGE + 240.0, base - 8.0, wide * 0.7 - 260.0, 5.0];
        ui.fill(bar, 2.5, ui.inks.line);
        ui.fill(
            [bar[0], bar[1], bar[2] * share.clamp(0.0, 1.0), 5.0],
            2.5,
            ui.inks.accent,
        );
        return;
    }
    ui.text(&view.hint, EDGE, base, 14.0, ui.inks.dim, 0.0, wide * 0.72);
}

fn top_bar(ui: &mut Ui, view: &View, wide: f32) {
    let left = if view.window { WINDOW_BUTTONS } else { EDGE };
    // The pages, named large like the device's titles; the one shown is underlined.
    let mut x = left;
    for (tab, name) in TABS {
        let size = 22.0;
        let width = measure(&TEXT, name, size);
        let rect = [x - 8.0, 10.0, width + 16.0, 46.0];
        let on = view.tab == tab;
        let ink = if on || ui.over(rect) {
            ui.inks.ink
        } else {
            ui.inks.dim
        };
        ui.text(name, x, 40.0, size, ink, 0.0, width + 20.0);
        if on {
            ui.fill([x, 50.0, width, 3.5], 1.75, ui.inks.accent);
        }
        ui.hit(rect, Spot::Tab(tab));
        x += width + 24.0;
    }
    // From the right: the zoom button that leads back, the transport, then the tempo.
    let (y, h) = (12.0, 42.0);
    let mut right = wide - EDGE;
    let close = [right - h, y, h, h];
    zoom_button(ui, close);
    right -= h + 16.0;
    for spot in [Spot::Play, Spot::Stop, Spot::Record] {
        let rect = [right - 50.0, y, 50.0, h];
        let on = match spot {
            Spot::Play => view.playing,
            Spot::Record => view.armed || view.recording,
            _ => false,
        };
        let ink = ui.face(rect, on && spot == Spot::Play);
        if on && spot == Spot::Record {
            ui.fill(rect, 12.0, ui.inks.accent);
        }
        let (cx, cy) = (rect[0] + 25.0, y + h / 2.0);
        match spot {
            Spot::Play => ui.path(
                &[(cx - 5.0, cy - 8.0), (cx + 8.0, cy), (cx - 5.0, cy + 8.0)],
                ink,
                None,
            ),
            Spot::Stop => ui.fill([cx - 6.5, cy - 6.5, 13.0, 13.0], 2.0, ink),
            _ => {
                let dot = if on {
                    ui.inks.on_accent
                } else {
                    ui.inks.accent
                };
                ui.fill([cx - 7.5, cy - 7.5, 15.0, 15.0], 7.5, dot);
            }
        }
        ui.hit(rect, spot);
        right -= 56.0;
    }
    right -= 10.0;
    // The tempo: tap it in, step it, or drag the number.
    let tap = [right - 56.0, y, 56.0, h];
    ui.button(tap, "Tap", false, Spot::Tap);
    right -= 62.0;
    let more = [right - 36.0, y, 36.0, h];
    ui.button(more, "+", false, Spot::TempoBy(1));
    right -= 40.0;
    let number = [right - 112.0, y, 112.0, h];
    if ui.over(number) {
        ui.fill(number, 12.0, ui.inks.line);
    }
    let tempo = if view.tempo.fract().abs() < 0.05 {
        format!("{:.0}", view.tempo)
    } else {
        format!("{:.1}", view.tempo)
    };
    ui.dots(
        &tempo,
        number[0] + 70.0,
        y + 32.0,
        32.0,
        ui.inks.ink,
        1.0,
        80.0,
    );
    ui.text(
        "BPM",
        number[0] + 76.0,
        y + 29.0,
        12.0,
        ui.inks.dim,
        0.0,
        34.0,
    );
    ui.hit(number, Spot::Tempo);
    right -= 116.0;
    ui.button([right - 36.0, y, 36.0, h], "-", false, Spot::TempoBy(-1));
}

/// The device screen's zoom button, corners pointing in: it leads back.
fn zoom_button(ui: &mut Ui, rect: [f32; 4]) {
    let [x, y, w, h] = rect;
    if ui.over(rect) {
        ui.fill(rect, 12.0, ui.inks.line);
    }
    ui.outline(rect, 12.0, ui.inks.dim, 2.0);
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (reach, arm) = (3.5, 6.5);
    let ink = ui.inks.ink;
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = (cx + sx * reach, cy + sy * reach);
        let path = [
            (corner.0 + sx * arm, corner.1),
            corner,
            (corner.0, corner.1 + sy * arm),
        ];
        ui.path(&path, ink, Some(2.2));
    }
    ui.hit(rect, Spot::Close);
}

// ---------- Main ----------

fn main_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    if w >= 860.0 {
        // Wide, as on the device: the sequence, the pads, the pad's values side by side.
        let side = (w * 0.27).clamp(230.0, 320.0);
        sequence_column(ui, view, [x, y, side, h]);
        pad_column(ui, view, [x + w - side, y, side, h]);
        pad_grid(
            ui,
            view,
            [x + side + GAP * 2.0, y, w - side * 2.0 - GAP * 4.0, h],
        );
    } else {
        let side = (w * 0.42).clamp(220.0, 300.0);
        let half = h * 0.55;
        sequence_column(ui, view, [x, y, side, half]);
        pad_column(ui, view, [x, y + half + GAP, side, h - half - GAP]);
        pad_grid(ui, view, [x + side + GAP * 2.0, y, w - side - GAP * 2.0, h]);
    }
}

fn sequence_column(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let one = &view.sequence;
    ui.caption("SEQUENCE", x, y + 12.0, w);
    let row = 40.0;
    let mut top = y + 22.0;
    ui.button([x, top, 36.0, row], "<", false, Spot::Sequence(-1));
    let name = [x + 42.0, top, w - 42.0 * 3.0, row];
    ui.text(
        &one.name,
        name[0] + 6.0,
        top + 18.0,
        16.0,
        ui.inks.ink,
        0.0,
        name[2] - 12.0,
    );
    ui.text(
        &format!("{} of {}", one.index + 1, one.count),
        name[0] + 6.0,
        top + 35.0,
        11.5,
        ui.inks.dim,
        0.0,
        name[2] - 12.0,
    );
    ui.button(
        [x + w - 78.0, top, 36.0, row],
        ">",
        false,
        Spot::Sequence(1),
    );
    ui.button(
        [x + w - 36.0, top, 36.0, row],
        "+",
        false,
        Spot::NewSequence,
    );
    top += row + 14.0;
    // Bars and the meter side by side.
    let half = (w - GAP) / 2.0;
    ui.caption("LENGTH", x, top + 10.0, half);
    ui.caption("METER", x + half + GAP, top + 10.0, half);
    top += 18.0;
    ui.button([x, top, 34.0, 36.0], "-", false, Spot::Bars(-1));
    let bars = match one.bars {
        Some(1) => "1 bar".to_owned(),
        Some(bars) => format!("{bars} bars"),
        None => "Free".to_owned(),
    };
    ui.label(&bars, [x + 34.0, top, half - 68.0, 36.0], 15.0, ui.inks.ink);
    ui.button(
        [x + half - 34.0, top, 34.0, 36.0],
        "+",
        false,
        Spot::Bars(1),
    );
    ui.button(
        [x + half + GAP, top, half, 36.0],
        &format!("{}/{}", one.meter.0, one.meter.1),
        false,
        Spot::Meter,
    );
    top += 36.0 + 12.0;
    if top + 44.0 <= y + h {
        ui.slider(
            [x, top, w, 44.0],
            "Swing",
            &format!("{:.0}%", one.swing * 100.0),
            ((one.swing - 0.5) * 4.0) as f32,
            (Value::Swing, 0),
        );
        top += 44.0 + 14.0;
    }
    if top + 60.0 > y + h {
        return;
    }
    ui.caption("TRACKS", x, top + 10.0, w);
    top += 18.0;
    for (index, track) in view.tracks.iter().enumerate() {
        if top + 36.0 > y + h {
            break;
        }
        let rect = [x, top, w - 52.0, 36.0];
        let ink = ui.face(rect, index == view.track);
        ui.text(&track.name, x + 12.0, top + 23.5, 15.0, ink, 0.0, w * 0.45);
        let hits = format!("{} hits", track.hits);
        ui.text(&hits, x + w - 64.0, top + 23.5, 12.5, ink, 1.0, w * 0.3);
        ui.hit(rect, Spot::Track(index));
        ui.button(
            [x + w - 46.0, top, 46.0, 36.0],
            "M",
            track.mute,
            Spot::TrackMute(index),
        );
        top += 42.0;
    }
}

fn pad_column(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let chosen = &view.chosen;
    ui.caption("PAD", x, y + 12.0, w);
    ui.text(&chosen.label, x, y + 40.0, 15.0, ui.inks.dim, 0.0, 44.0);
    ui.text(
        &chosen.name,
        x + 44.0,
        y + 40.0,
        20.0,
        ui.inks.ink,
        0.0,
        w - 44.0,
    );
    if !chosen.used {
        ui.text(
            "Empty. Drop a sound on it,",
            x,
            y + 72.0,
            14.0,
            ui.inks.dim,
            0.0,
            w,
        );
        ui.text(
            "or add one in Sample edit",
            x,
            y + 92.0,
            14.0,
            ui.inks.dim,
            0.0,
            w,
        );
        return;
    }
    let pan = match chosen.pan {
        pan if pan.abs() < 0.01 => "Mid".to_owned(),
        pan if pan < 0.0 => format!("L{:.0}", -pan * 100.0),
        pan => format!("R{:.0}", pan * 100.0),
    };
    let mut top = y + 56.0;
    for (index, (name, value, share, which)) in [
        (
            "Level",
            format!("{:.0}%", chosen.level * 100.0),
            chosen.level,
            Value::Level,
        ),
        ("Pan", pan, (chosen.pan + 1.0) / 2.0, Value::Pan),
        (
            "Pitch",
            format!("{:+}", chosen.semitones),
            (f32::from(chosen.semitones) + 24.0) / 48.0,
            Value::Pitch,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if top + 44.0 > y + h {
            return;
        }
        ui.slider([x, top, w, 44.0], name, &value, share, (which, index));
        top += 52.0;
    }
    if top + 36.0 > y + h {
        return;
    }
    // How the pad plays, and whether it is heard.
    let third = (w - 62.0 - 12.0) / 3.0;
    for (index, mode) in ["Once", "Hold", "Loop"].into_iter().enumerate() {
        let rect = [x + index as f32 * (third + 6.0), top, third, 36.0];
        ui.button(rect, mode, chosen.mode == mode, Spot::Mode(index));
    }
    ui.button(
        [x + w - 56.0, top, 56.0, 36.0],
        "Mute",
        chosen.mute,
        Spot::Mute,
    );
}

/// The sixteen pads of a bank, with the bank keys above.
fn pad_grid(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let gap = 8.0;
    let room_h = h - 36.0 - GAP;
    let size = ((w - gap * 3.0) / 4.0).min((room_h - gap * 3.0) / 4.0);
    let wide = size * 4.0 + gap * 3.0;
    let left = x + (w - wide) / 2.0;
    let bank_wide = (wide - 7.0 * 5.0) / 8.0;
    for bank in 0..8 {
        let rect = [left + bank as f32 * (bank_wide + 5.0), y, bank_wide, 34.0];
        let name = char::from(b'A' + bank as u8).to_string();
        ui.button(rect, &name, bank == view.bank, Spot::Bank(bank));
    }
    let top = y + 36.0 + GAP;
    for (index, pad) in view.pads.iter().enumerate().take(16) {
        // Pad 1 at the bottom left, as on the device.
        let (column, row) = (index % 4, 3 - index / 4);
        let rect = [
            left + column as f32 * (size + gap),
            top + row as f32 * (size + gap),
            size,
            size,
        ];
        let [px, py, pw, ph] = rect;
        let color = pad_color(pad.color);
        let base = if ui.over(rect) {
            ui.inks.line
        } else {
            ui.inks.tile
        };
        ui.fill(rect, 10.0, mix(base, color, pad.lit * 0.8));
        if pad.used && !pad.mute {
            ui.fill([px + 10.0, py + 10.0, 14.0, 4.0], 2.0, color);
        }
        if view.pad == Some(index) {
            ui.outline(rect, 10.0, ui.inks.ink, 2.5);
        }
        let label = format!("{}{:02}", char::from(b'A' + view.bank as u8), index + 1);
        let small = (size * 0.13).clamp(10.0, 13.0);
        ui.text(
            &label,
            px + pw - 10.0,
            py + 10.0 + small,
            small,
            ui.inks.dim,
            1.0,
            pw,
        );
        let ink = if pad.used { ui.inks.ink } else { ui.inks.dim };
        let name = match (pad.used, pad.mute) {
            (false, _) => "Empty",
            (true, true) => "Muted",
            _ => pad.name.as_str(),
        };
        let size_name = (size * 0.15).clamp(11.0, 15.0);
        ui.text(
            name,
            px + 10.0,
            py + ph - 10.0,
            size_name,
            ink,
            0.0,
            pw - 20.0,
        );
        ui.hit(rect, Spot::Pad(index));
    }
}

// ---------- Grid ----------

fn grid_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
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

// ---------- Sample edit ----------

fn sample_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let Some(sample) = &view.sample else {
        let middle = y + h / 2.0;
        let big = format!("{} has no sound yet", view.chosen.label);
        ui.text(
            &big,
            x + w / 2.0,
            middle - 30.0,
            28.0,
            ui.inks.ink,
            0.5,
            w - 40.0,
        );
        let small = "Drop a file on the device, or add one";
        ui.text(small, x + w / 2.0, middle, 15.0, ui.inks.dim, 0.5, w - 40.0);
        let add = [x + w / 2.0 - 75.0, middle + 18.0, 150.0, 40.0];
        ui.button(add, "Add a file", true, Spot::AddFile);
        return;
    };
    // The name, and what acts on the whole sound.
    ui.text(&sample.name, x, y + 24.0, 24.0, ui.inks.ink, 0.0, w * 0.4);
    ui.dots(
        &format!("{:.2} s", sample.seconds),
        x,
        y + 48.0,
        18.0,
        ui.inks.dim,
        0.0,
        200.0,
    );
    let mut right = x + w;
    for (words, on, spot, wide) in [
        ("Add a file", false, Spot::AddFile, 110.0),
        ("Normalise", sample.normalize, Spot::Normalize, 104.0),
        ("Reverse", sample.reverse, Spot::Reverse, 92.0),
        ("Play", false, Spot::Preview, 70.0),
    ] {
        ui.button([right - wide, y + 4.0, wide, 38.0], words, on, spot);
        right -= wide + 8.0;
    }
    // The wave: what plays bright, the rest dim, what has played in the accent.
    let controls = 116.0;
    let wave = [x, y + 58.0, w, (h - 58.0 - controls).max(90.0)];
    ui.outline(wave, 10.0, ui.inks.line, 1.5);
    let inner = [
        wave[0] + 10.0,
        wave[1] + 24.0,
        wave[2] - 20.0,
        wave[3] - 32.0,
    ];
    let [ix, iy, iw, ih] = inner;
    let middle = iy + ih / 2.0;
    let played_to = sample
        .at
        .unwrap_or(sample.start)
        .clamp(sample.start, sample.end);
    for (from, to, color) in [
        (0.0, 1.0, ui.inks.line),
        (sample.start, sample.end, ui.inks.ink),
        (sample.start, played_to, ui.inks.accent),
    ] {
        let shape = outline(&sample.peaks, from, to, [ix, middle, iw, ih / 2.0]);
        if shape.len() > 2 {
            ui.path(&shape, color, None);
        }
    }
    for cut in &sample.cuts {
        if *cut > sample.start + 0.001 && *cut < sample.end - 0.001 {
            ui.fill([ix + iw * cut - 0.75, iy, 1.5, ih], 0.0, ui.inks.accent);
        }
    }
    if let Some((px, py)) = ui.pointer
        && inside(inner, px, py)
    {
        ui.fill([px - 0.5, iy, 1.0, ih], 0.0, ui.inks.dim);
    }
    ui.hit(inner, Spot::Wave);
    // The trim handles: a line with a tab at the top to take hold of.
    for (end, share, name) in [(false, sample.start, "S"), (true, sample.end, "E")] {
        let at = ix + iw * share;
        ui.fill(
            [at - 1.0, wave[1] + 4.0, 2.0, wave[3] - 8.0],
            1.0,
            ui.inks.accent,
        );
        let tab = if end {
            [at - 24.0, wave[1] + 4.0, 24.0, 20.0]
        } else {
            [at, wave[1] + 4.0, 24.0, 20.0]
        };
        ui.fill(tab, 5.0, ui.inks.accent);
        ui.label(name, tab, 12.0, ui.inks.on_accent);
        let grab = [at - 16.0, wave[1], 32.0, wave[3]];
        ui.hit(grab, Spot::Trim { end, wave: inner });
    }
    // Chopping, then the values of the selected part.
    let mut top = wave[1] + wave[3] + 12.0;
    ui.caption("CHOP", x, top + 23.0, 50.0);
    let mut cx = x + 50.0;
    for (index, name) in CHOPS.iter().enumerate() {
        let wide = if index == 0 { 58.0 } else { 44.0 };
        ui.button(
            [cx, top, wide, 36.0],
            name,
            sample.chop == index,
            Spot::Chop(index),
        );
        cx += wide + 6.0;
    }
    let send = match sample.parts {
        1 => "Put it on a pad".to_owned(),
        parts => format!("Put {parts} parts on pads"),
    };
    ui.button(
        [x + w - 200.0, top, 200.0, 36.0],
        &send,
        false,
        Spot::SendParts,
    );
    top += 36.0 + 14.0;
    let column = (w - GAP * 3.0) / 4.0;
    let time = |seconds: f32| format!("{:.0}ms", seconds * 1000.0);
    for (index, (name, value, share, which)) in [
        (
            "Gain",
            format!("{:.0}%", sample.gain * 100.0),
            sample.gain / 2.0,
            Value::Gain,
        ),
        (
            "Pitch",
            format!("{:+}", sample.semitones),
            (f32::from(sample.semitones) + 24.0) / 48.0,
            Value::Pitch,
        ),
        (
            "Fade in",
            time(sample.fade_in),
            (sample.fade_in / 2.0).sqrt(),
            Value::FadeIn,
        ),
        (
            "Fade out",
            time(sample.fade_out),
            (sample.fade_out / 2.0).sqrt(),
            Value::FadeOut,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = [x + index as f32 * (column + GAP), top, column, 44.0];
        ui.slider(rect, name, &value, share, (which, index));
    }
}

// ---------- Program ----------

fn program_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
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
        let step = ((ch - 30.0) / 3.0).min(52.0);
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

// ---------- Mixer ----------

fn mixer_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
    let side = (w * 0.24).clamp(200.0, 280.0);
    let left = w - side - GAP * 2.0;
    // Bank keys above the strips.
    let keys = 8.0f32;
    let key_w = ((left - 46.0 - 7.0 * 6.0) / keys).min(44.0);
    for bank in 0..8 {
        let name = char::from(b'A' + bank as u8).to_string();
        ui.button(
            [x + 46.0 + bank as f32 * (key_w + 6.0), y, key_w, 32.0],
            &name,
            view.bank == bank,
            Spot::Bank(bank),
        );
    }
    let top = y + 44.0;
    let count = view.strips.len().max(1) as f32;
    let strip_w = (left - 46.0 - (count - 1.0) * 5.0) / count;
    // Names of the rows, once, at the left.
    let (pan_y, send_y, fader_y) = (top + 34.0, top + 60.0, top + 92.0);
    let buttons_y = y + h - 26.0;
    let fader_h = buttons_y - fader_y - 30.0;
    ui.caption("PAN", x, pan_y + 13.0, 44.0);
    ui.caption("ECHO", x, send_y + 13.0, 44.0);
    ui.caption("LEVEL", x, fader_y + 12.0, 44.0);
    for (index, strip) in view.strips.iter().enumerate() {
        let sx = x + 46.0 + index as f32 * (strip_w + 5.0);
        let chosen = view.pad == Some(index);
        let color = pad_color(strip.color);
        let name_rect = [sx, top, strip_w, 26.0];
        if chosen {
            ui.fill(name_rect, 8.0, ui.inks.ink);
        } else if ui.over(name_rect) {
            ui.fill(name_rect, 8.0, ui.inks.line);
        }
        let ink = if chosen {
            ui.inks.back
        } else if strip.used {
            ui.inks.ink
        } else {
            ui.inks.dim
        };
        ui.label(&(index + 1).to_string(), name_rect, 13.0, ink);
        ui.hit(name_rect, Spot::Strip(index));
        ui.bar(
            [sx + 2.0, pan_y, strip_w - 4.0, 20.0],
            (strip.pan + 1.0) / 2.0,
            dial_color(1),
            true,
            Spot::Pan(index),
        );
        ui.bar(
            [sx + 2.0, send_y, strip_w - 4.0, 20.0],
            strip.send,
            dial_color(2),
            false,
            Spot::Send(index),
        );
        // The fader: a groove filled as high as the level, in the pad's colour.
        let groove = [sx + strip_w / 2.0 - 7.0, fader_y, 14.0, fader_h];
        let fader = [sx, fader_y, strip_w, fader_h];
        ui.fill(groove, 7.0, ui.inks.tile);
        let level = strip.level.clamp(0.0, 1.0);
        let fill = if strip.mute { ui.inks.line } else { color };
        if level > 0.0 {
            ui.fill(
                [
                    groove[0],
                    fader_y + fader_h * (1.0 - level),
                    14.0,
                    fader_h * level,
                ],
                7.0,
                fill,
            );
        }
        let cap_y = fader_y + fader_h * (1.0 - level);
        let cap_w = strip_w.min(34.0);
        ui.fill(
            [sx + (strip_w - cap_w) / 2.0, cap_y - 4.0, cap_w, 8.0],
            4.0,
            ui.inks.ink,
        );
        if ui.over(fader) {
            ui.outline(fader, 8.0, ui.inks.line, 1.5);
        }
        ui.hit(fader, Spot::Fader(index));
        ui.dots(
            &format!("{:.0}", level * 100.0),
            sx + strip_w / 2.0,
            fader_y + fader_h + 22.0,
            14.0,
            ui.inks.dim,
            0.5,
            strip_w,
        );
        let half = (strip_w - 3.0) / 2.0;
        small_key(
            ui,
            [sx, buttons_y, half, 24.0],
            "M",
            strip.mute,
            Spot::StripMute(index),
        );
        small_key(
            ui,
            [sx + half + 3.0, buttons_y, half, 24.0],
            "S",
            strip.solo,
            Spot::StripSolo(index),
        );
    }
    // Tracks and the live effects on everything.
    let rx = x + w - side;
    ui.caption("TRACKS", rx, y + 12.0, side);
    let mut ty = y + 22.0;
    for (index, track) in view.tracks.iter().enumerate().take(3) {
        ui.slide(
            [rx, ty, side - 50.0, 44.0],
            &track.name,
            &format!("{:.0}%", track.level * 100.0),
            track.level,
            index,
            Spot::TrackLevel(index),
        );
        ui.button(
            [rx + side - 42.0, ty + 8.0, 42.0, 32.0],
            "M",
            track.mute,
            Spot::TrackMute(index),
        );
        ty += 52.0;
    }
    ty += 10.0;
    ui.caption("EVERYTHING", rx, ty + 12.0, side);
    ty += 22.0;
    for (index, knob) in view.master.iter().enumerate() {
        if ty + 44.0 > y + h {
            break;
        }
        ui.slide(
            [rx, ty, side, 44.0],
            &knob.name,
            &knob.value,
            knob.share,
            index,
            Spot::Master(index),
        );
        ty += 52.0;
    }
}

/// A key small enough for a mixer strip.
fn small_key(ui: &mut Ui, rect: [f32; 4], words: &str, on: bool, spot: Spot) {
    let ink = if on {
        ui.fill(rect, 7.0, ui.inks.ink);
        ui.inks.back
    } else {
        if ui.over(rect) {
            ui.fill(rect, 7.0, ui.inks.line);
        }
        ui.outline(rect, 7.0, ui.inks.line, 1.5);
        ui.inks.ink
    };
    ui.label(words, rect, 12.0, ink);
    ui.hit(rect, spot);
}

// ---------- Sounds ----------

fn sounds_page(ui: &mut Ui, view: &View, [x, y, w, h]: [f32; 4]) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn view(tab: Tab) -> View {
        let pads = (0..16)
            .map(|index| PadCell {
                name: format!("Pad {index}"),
                color: index as u8,
                used: index % 3 == 0,
                mute: index == 3,
                lit: if index == 6 { 1.0 } else { 0.0 },
            })
            .collect();
        View {
            tab,
            tempo: 92.0,
            hint: "Click a pad".into(),
            sequence: Sequence {
                name: "Sequence 1".into(),
                count: 2,
                bars: Some(2),
                meter: (4, 4),
                swing: 0.54,
                ..Default::default()
            },
            tracks: vec![TrackRow {
                name: "Drums".into(),
                ..Default::default()
            }],
            pads,
            pad: Some(0),
            chosen: Chosen {
                label: "A01".into(),
                name: "Kick".into(),
                used: true,
                level: 0.8,
                ..Default::default()
            },
            grid: Grid {
                from: 0,
                steps: 32,
                total: 32,
                bar: 16,
                beat: 4,
                hits: (0..16)
                    .map(|row| {
                        (0..32)
                            .map(|step| f32::from(u8::from(step % 4 == row % 4)))
                            .collect()
                    })
                    .collect(),
                now: Some(5),
                lane: vec![0.5; 32],
                keys: None,
            },
            sample: Some(Sample {
                name: "Break".into(),
                seconds: 2.0,
                peaks: Arc::new(vec![0.5; 300]),
                start: 0.1,
                end: 0.9,
                cuts: vec![0.1, 0.5, 0.9],
                parts: 2,
                gain: 1.0,
                ..Default::default()
            }),
            pointer: Some((300.0, 300.0)),
            ..Default::default()
        }
    }

    #[test]
    fn every_page_draws_with_something_to_click() {
        let knob = |name: &str| Knob {
            name: name.into(),
            value: "50%".into(),
            share: 0.5,
        };
        for (tab, _) in TABS {
            let mut shown = view(tab);
            shown.cards = (0..8)
                .map(|_| Card {
                    name: "Tone".into(),
                    knobs: vec![knob("Filter"), knob("Tilt"), knob("Pan")],
                })
                .collect();
            shown.strips = vec![MixStrip::default(); 16];
            shown.master = vec![knob("Filter"), knob("Echo"), knob("Crunch")];
            shown.browser = Browser {
                folders: vec![("All", 30), ("Kits", 16)],
                rows: vec![SoundRow::default(); 30],
                chosen: Some(2),
                can_split: true,
                ..Browser::default()
            };
            // The window at two densities, and the device's own screen.
            for (size, scale) in [((1080, 800), 1.0), ((2160, 1600), 2.0), ((1270, 600), 1.2)] {
                let (pixels, hits) = draw(&shown, size, scale);
                assert_eq!(pixels.len(), (size.0 * size.1 * 4) as usize);
                assert!(hits.len() > 10, "{tab:?}");
                let (wide, tall) = (size.0 as f32 / scale + 1.0, size.1 as f32 / scale + 1.0);
                for hit in &hits {
                    let [x, y, w, h] = hit.rect;
                    assert!(w > 0.0 && h > 0.0, "{tab:?} {hit:?}");
                    assert!(
                        x >= 0.0 && y >= 0.0 && x + w <= wide && y + h <= tall,
                        "{tab:?} {size:?} {hit:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_small_window_still_draws() {
        for tab in [Tab::Main, Tab::Grid, Tab::Sample] {
            let (_, hits) = draw(&view(tab), (560, 480), 1.0);
            assert!(hit_at(&hits, (100.0, 30.0)).is_some());
        }
    }

    #[test]
    fn a_click_finds_what_is_on_top() {
        let (_, hits) = draw(&view(Tab::Main), (1080, 800), 1.0);
        let find = |spot: Spot| hits.iter().find(|hit| hit.spot == spot).copied();
        for spot in [
            Spot::Tab(Tab::Grid),
            Spot::Close,
            Spot::Play,
            Spot::Pad(15),
            Spot::Bank(3),
        ] {
            let hit = find(spot).unwrap_or_else(|| panic!("{spot:?}"));
            let [x, y, w, h] = hit.rect;
            assert_eq!(
                hit_at(&hits, (x + w / 2.0, y + h / 2.0)).map(|hit| hit.spot),
                Some(spot)
            );
        }
        // Pad 1 is at the bottom left, pad 16 at the top right.
        let (one, last) = (find(Spot::Pad(0)).unwrap(), find(Spot::Pad(15)).unwrap());
        assert!(one.rect[1] > last.rect[1] && one.rect[0] < last.rect[0]);
    }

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

    #[test]
    fn the_trim_handles_sit_over_the_wave() {
        let (_, hits) = draw(&view(Tab::Sample), (1080, 800), 1.0);
        let wave = hits.iter().position(|hit| hit.spot == Spot::Wave).unwrap();
        let handle = hits
            .iter()
            .position(|hit| matches!(hit.spot, Spot::Trim { end: false, .. }))
            .unwrap();
        assert!(handle > wave);
        let [x, y, w, h] = hits[handle].rect;
        let under = hit_at(&hits, (x + w / 2.0, y + h / 2.0)).unwrap();
        assert!(matches!(under.spot, Spot::Trim { end: false, .. }));
        if let Spot::Trim { wave, .. } = under.spot {
            let middle = x + w / 2.0;
            let share = (middle - wave[0]) / wave[2];
            assert!((share - 0.1).abs() < 0.01, "{share}");
        }
    }
}
