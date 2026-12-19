//! The touch screen: the device's own system with room to click, like a big sampler's touchscreen.
//! It looks like the device's screen and is drawn on it, or over the whole window.
//! Everything is laid out in points and drawn at any pixel density.

use std::sync::{Arc, LazyLock};

use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

use super::{Canvas, DOTS, TEXT, dial_color, inks, measure, rgb};
use crate::design;

mod export;
mod grid;
mod kit;
mod main;
mod mixer;
mod program;
mod project;
mod record;
mod sample;
mod song;
mod sounds;

pub use export::{ExportSpot, ExportView};
pub use grid::{
    Grid, GridTool, Keys, LANE_HELP, LANES, NOTE_LENGTHS, SNAP_NAMES, lane_level, lane_says,
    lane_words, length_at, length_level, length_words,
};
pub use main::pad_velocity;
pub use mixer::{EFFECT_NAMES, EffectPicker, MixStrip, Out};
pub use program::{Card, Control};
pub use project::{ProjectSpot, ProjectView};
pub use record::{LENGTHS, Rec, RecState};
pub use sample::{BY_HAND, Sample, SoundChoice, SoundList, Stems};
pub use song::{Miniature, SongPart, SongView};
pub use sounds::{Browser, SoundRow};

use grid::grid_page;
use kit::{KEY_H, KEY_TEXT, key_radius};
use main::main_page;
use mixer::mixer_page;
use program::program_page;
use sample::sample_page;
use song::song_page;
use sounds::sounds_page;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Main,
    Grid,
    Song,
    Sample,
    Program,
    Mixer,
    Sounds,
}

pub const TABS: [(Tab, &str); 7] = [
    (Tab::Main, "Main"),
    (Tab::Grid, "Grid"),
    (Tab::Song, "Song"),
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
    /// RECORD or OVERDUB waits for the first hit or PLAY: the armed key blinks.
    pub armed: bool,
    /// A take runs: RECORD is lit.
    pub recording: bool,
    /// OVERDUB is on, armed or adding.
    pub overdub: bool,
    /// The half second an armed key is lit.
    pub blink: bool,
    /// SHIFT is held: Tap reads MATCH, as printed under the device's key.
    pub shift: bool,
    pub tempo: f64,
    /// The metronome's light: on, and beating while it clicks.
    pub click: bool,
    /// There is something to undo, and something to redo.
    pub undo: (bool, bool),
    /// While playing: where in the sequence, as "Bar 2  Beat 3".
    pub counter: Option<String>,
    /// The BPM being typed into the tempo field, if it is.
    pub typing: Option<String>,
    pub hint: String,
    pub sequence: Sequence,
    pub tracks: Vec<TrackRow>,
    pub track: usize,
    pub bank: usize,
    /// The sixteen pads of the bank shown.
    pub pads: Vec<PadCell>,
    /// The selected pad, if it is in this bank.
    pub pad: Option<usize>,
    /// Which of the eight banks have a sound on any pad.
    pub banks: [bool; 8],
    /// How often a held pad repeats, while Repeat is on.
    pub repeat: Option<String>,
    /// Every hit at full strength.
    pub full: bool,
    pub chosen: Chosen,
    pub grid: Grid,
    pub sample: Option<Sample>,
    /// The Sample tab's list of the project's sounds, to choose one to work on.
    pub sound_list: SoundList,
    /// Recording: its choices, and the take while one runs.
    pub rec: Rec,
    /// Where the pointer is, in points.
    pub pointer: Option<(f32, f32)>,
    /// Drawn over the whole window, round the window's own buttons at the top left.
    pub window: bool,
    /// While recording: how far through, and what to say about it.
    pub progress: Option<(f32, String)>,
    /// RECORD would replace hits of the pads played: the recording line stands out.
    pub warn: bool,
    /// Program: every value of the selected pad, a card per page, then Notes and Timing.
    pub cards: Vec<Card>,
    /// Mixer: the sixteen pads of the bank, and the live effects on everything.
    pub strips: Vec<MixStrip>,
    pub master: Vec<Knob>,
    pub out: Out,
    /// Which Whole Mix knobs play back recorded moves.
    pub recorded: [bool; 3],
    /// While the pads are FX pads: where the filter and the echo are, 0 to 1.
    pub xy: Option<[f32; 2]>,
    pub echo_time: u8,
    /// The Mixer's effect picker, while it is open.
    pub fx_picker: Option<EffectPicker>,
    pub browser: Browser,
    pub song: SongView,
    /// The export sheet, over everything, while it is open.
    pub export: Option<ExportView>,
    /// The project sheet, over everything, while it is open.
    pub project: Option<ProjectView>,
    /// The open project's name, and whether all of it is saved.
    pub project_name: String,
    /// A mode that changes what the pads do is on: what it is, and how to leave it. A strip in
    /// the accent colour over every tab, with a key that leaves it.
    pub banner: Option<(String, String)>,
    /// Waiting for a press on the pad a sound should go on: the empty pads ask for it.
    pub placing: bool,
    pub saved: &'static str,
}

/// One value on a card, set by dragging along it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Knob {
    pub name: String,
    pub value: String,
    pub share: f32,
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
    /// The new name typed so far, while the sequence is being renamed.
    pub naming: Option<String>,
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
    /// With Notes or 16 Levels on, what this pad plays of the selected sound.
    pub plays: Option<String>,
    /// With 16 Levels on, how hard it plays, 0 to 1.
    pub level: Option<f32>,
    /// While COPY, MUTE, SOLO, ERASE or CLEAR PAD has the pads: what a press on this one does.
    pub does: Option<String>,
    /// A small outline of what the pad plays, each 0 to 1 from its start to its end; empty
    /// when the pad has no sound or its audio is not read yet.
    pub wave: std::sync::Arc<Vec<f32>>,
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

/// Values set by dragging along them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Level,
    Pan,
    Pitch,
    /// Cents, finer than Pitch.
    Fine,
    /// How readily chopping hears a hit.
    Sense,
    /// How loud a take waits for before it starts.
    Threshold,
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
    /// Adds to the beat, keeping what is there.
    Overdub,
    /// Dragged up or across to change.
    Tempo,
    /// One beat a minute slower or faster; held, it goes on.
    TempoBy(i32),
    /// Under the BPM while it is typed: a key that moves the tempo by so many BPM.
    TempoNudge(i32),
    /// Under the BPM while it is typed: a key that sets a common tempo.
    TempoSet(u16),
    /// The card round those keys: a press between them does nothing.
    TempoKeys,
    Tap,
    /// The metronome on or off.
    Click,
    /// Undo, or redo with `false`.
    Undo(bool),
    Sequence(i32),
    NewSequence,
    /// Type a new name for the sequence.
    RenameSequence,
    CopySequence,
    DeleteSequence,
    /// A part of the song: chooses it.
    SongPart(usize),
    /// The chosen part earlier or later in the song.
    SongMove(i32),
    /// Two points less or more swing.
    SwingBy(i32),
    /// The chosen part plays fewer or more times.
    SongRepeats(i32),
    SongRemove,
    /// Adds a sequence, by its place in the project, after the chosen part.
    SongAdd(usize),
    Bars(i32),
    Meter,
    Track(usize),
    TrackMute(usize),
    Bank(usize),
    Pad(usize),
    /// How the selected pad plays: once, while held, or looped.
    Mode(usize),
    Mute,
    /// Takes the selected pad's sound off, as CLEAR PAD does.
    ClearPad,
    /// Opens Sounds to put another sound on the selected pad.
    ChangeSound,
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
    /// The strip under the wave: a click there adds a cut.
    CutAdd {
        wave: [f32; 4],
    },
    /// A cut's grip, dragged along the wave; its index among the cuts made by hand.
    CutMove {
        index: usize,
        wave: [f32; 4],
    },
    CutRemove(usize),
    SendParts,
    Reverse,
    Normalize,
    /// Trims pull to the beats.
    BeatSnap,
    /// Splits the Sample tab's sound into its parts, or stops that.
    SplitHere,
    /// Saves the part that plays, as it sounds, as a new sound.
    KeepEdit,
    /// Starts a take, or ends the one that runs.
    RecToggle,
    /// Record from this input, by its place in the list.
    RecFrom(usize),
    /// Record what the device itself plays.
    RecDevice,
    /// How many bars a take runs; 0 until stopped.
    RecLength(u32),
    /// Zooms the wave in (more than 0) or out.
    Zoom(i32),
    /// The bar under a zoomed wave: where in the sound it is, to drag along.
    ZoomBar,
    Preview,
    AddFile,
    /// The grid shows the sixteen pads, or the notes of one.
    Notes,
    /// The notes an octave lower or higher.
    Octave(i32),
    /// What the grid's cells and recorded hits snap to, by its place in SNAP_NAMES.
    Snap(usize),
    /// A key of the grid's edit row.
    Tool(GridTool),
    /// What the lane under the grid shows and sets, by its place in LANES.
    LaneKind(usize),
    /// A row of the piano roll: plays that note.
    Key(usize),
    /// The pad before or after the selected one.
    PadBy(i32),
    /// A value on a Program card.
    Knob {
        card: usize,
        index: usize,
    },
    /// One of the choices of a value on a Program card.
    Choose {
        card: usize,
        index: usize,
        pick: usize,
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
    /// The device's output level, on the Mixer's Master strip.
    Volume,
    /// The FX pads' square: across sets the filter, up the echo.
    Xy,
    /// Turns the FX pads off, so the pads play again.
    XyOff,
    /// The FX pads' card itself, so clicks on it don't reach the page beneath.
    XyCard,
    /// A mixer strip's effects: opens the effect picker over the strips.
    StripEffects(usize),
    /// An effect in the picker, by its place in `EFFECT_NAMES`; 0 is None.
    EffectPick(usize),
    /// How much of the effect picked.
    EffectAmount,
    /// Shuts the effect picker.
    EffectDone,
    /// The picker itself, so presses between its keys don't reach the strips beneath.
    EffectCard,
    /// Clears the recorded moves of a Whole Mix knob.
    ClearMoves(usize),
    /// How far apart echoes are, one of `ECHO_TIMES`.
    EchoTime(u8),
    Folder(usize),
    Sound(usize),
    /// Shows rows further on or back, by this many.
    List(i32),
    Hear,
    Place,
    AddLayer,
    /// The chosen sound in place of what the selected pad plays.
    Replace,
    Split,
    /// Choose where the chosen sound's missing file is now.
    FindFile,
    Export(ExportSpot),
    Project(ProjectSpot),
    /// The search field over the sounds, and the key that empties it.
    Search,
    SearchClear,
    /// Puts the sounds in the next order.
    Sort,
    Rename,
    Remove,
    /// Chooses the folder of your own samples, for the Library.
    SamplesFolder,
    /// The mode banner's key: leaves the mode it names.
    LeaveMode,
    /// The sound's name on the Sample tab, or its Choose a sound key: opens the list of the
    /// project's sounds, or shuts it. Also everything round the open list.
    SoundMenu,
    /// A sound in that list, by its place in it.
    SoundPick(usize),
    /// The open list itself, so presses between its rows don't reach the page beneath.
    SoundListCard,
    /// Shows rows of that list further on or back, by this many.
    SoundListBy(i32),
    /// Zooms the wave to the part that plays, or back out to all of it.
    ZoomFit,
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
    light: bool,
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
        light,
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

/// The pads' own colours, as on the device: orange, green, blue, white; in the screen's
/// theme, so the white pad doesn't vanish on the light screen.
fn pad_color(color: u8, light: bool) -> Color {
    rgb(design::color(&design::pad_on_screen(
        usize::from(color),
        light,
    )))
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

/// The design's corners (`os.radius` in model/design.json): small for keys inside a
/// strip or a card, medium for keys, pads, fields and the boxes round things.
struct Radius {
    small: f32,
    medium: f32,
}

static RADIUS: LazyLock<Radius> = LazyLock::new(|| Radius {
    small: design::number("os.radius.small"),
    medium: design::number("os.radius.medium"),
});

/// The design's type scale (`os.size` in model/design.json), smallest first.
static TEXT_SIZES: LazyLock<Vec<f32>> = LazyLock::new(|| design::numbers("os.size.text"));
static VALUE_SIZES: LazyLock<Vec<f32>> = LazyLock::new(|| design::numbers("os.size.value"));

/// The step of a scale nearest to `size`, so every page draws from the same few sizes.
/// Bigger than the last step is a display size and stays as asked.
/// The largest step of the type scale, no larger than `size`, at which `words` fit in `room`.
fn fitted(words: &str, size: f32, room: f32) -> f32 {
    let mut size = size;
    while measure(&TEXT, words, size) > room {
        match TEXT_SIZES.iter().rev().find(|step| **step < size) {
            Some(step) => size = *step,
            None => break,
        }
    }
    size
}

fn on_scale(scale: &[f32], size: f32) -> f32 {
    match scale.last() {
        Some(&last) if size <= last => scale
            .iter()
            .copied()
            .min_by(|a, b| (a - size).abs().total_cmp(&(b - size).abs()))
            .unwrap_or(size),
        _ => size,
    }
}

const TOP_BAR: f32 = 64.0;
const STATUS: f32 = 34.0;
const EDGE: f32 = 18.0;
const GAP: f32 = 14.0;
/// Room for the window's own buttons at the top left.
const WINDOW_BUTTONS: f32 = 76.0;
/// How wide the keys on the right of the top bar are, from Undo to the zoom button.
const RIGHT_KEYS: f32 = 686.0;
/// The room the tempo's minus and plus keys take in the top bar.
const TEMPO_STEPS: f32 = 92.0;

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
        let size = on_scale(&TEXT_SIZES, size);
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
        let size = on_scale(&VALUE_SIZES, size);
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
    /// Words too long for their box step down the type scale, to the caption size, before
    /// they are cut short.
    fn label(&mut self, words: &str, [x, y, w, h]: [f32; 4], size: f32, color: Color) {
        let size = fitted(words, on_scale(&TEXT_SIZES, size), w - 8.0);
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
        self.key_words(words, rect, KEY_TEXT, ink);
        self.hit(rect, spot);
    }

    /// A bank key: its letter, with a dot under it when the bank has sounds,
    /// so you can see where your sounds are without opening every bank.
    fn bank_key(&mut self, rect: [f32; 4], bank: usize, view: &View) {
        let on = bank == view.bank;
        let ink = self.face(rect, on);
        let name = char::from(b'A' + bank as u8).to_string();
        let [x, y, w, h] = rect;
        let used = view.banks.get(bank).copied().unwrap_or(false);
        let lift = if used { 3.0 } else { 0.0 };
        self.label(&name, [x, y - lift, w, h], 15.0, ink);
        if used {
            self.fill([x + w / 2.0 - 2.5, y + h - 9.0, 5.0, 5.0], 2.5, ink);
        }
        self.hit(rect, Spot::Bank(bank));
    }

    /// Draws a key's face and gives back the colour for what goes on it.
    fn face(&mut self, rect: [f32; 4], on: bool) -> Color {
        let radius = key_radius(rect);
        if on {
            self.fill(rect, radius, self.inks.ink);
            return self.inks.back;
        }
        if self.over(rect) {
            self.fill(rect, radius, self.inks.line);
        }
        self.outline(rect, radius, self.inks.line, 2.0);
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
        // Pan's middle is "nothing": it fills out from there, as on every other tab.
        let middle = which.0 == Value::Pan;
        self.slider_line(
            rect,
            (name, value),
            share,
            which.1,
            (middle, true),
            Spot::Value(which.0),
        );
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
        self.slider_line(rect, (name, value), share, color, (false, true), spot);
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
            cut: Vec::new(),
        },
        scale,
        pointer: view.pointer,
        hits: Vec::new(),
        inks: palette(view.light),
    };
    ui.canvas.pixels.fill(ui.inks.back);
    let (wide, tall) = (size.0 as f32 / scale, size.1 as f32 / scale);
    let (tip, bpm) = top_bar(&mut ui, view, wide);
    let mut area = [
        EDGE,
        TOP_BAR + 6.0,
        wide - EDGE * 2.0,
        tall - TOP_BAR - STATUS - 10.0,
    ];
    if let Some((what, leave)) = &view.banner {
        // The page moves down under it, so nothing of the page is hidden.
        let tall = mode_banner(&mut ui, what, leave, area);
        area[1] += tall + GAP;
        area[3] -= tall + GAP;
    }
    match view.tab {
        Tab::Main => main_page(&mut ui, view, area),
        Tab::Grid => grid_page(&mut ui, view, area),
        Tab::Song => song_page(&mut ui, view, area),
        Tab::Sample => sample_page(&mut ui, view, area),
        Tab::Program => program_page(&mut ui, view, area),
        Tab::Mixer => mixer_page(&mut ui, view, area),
        Tab::Sounds => sounds_page(&mut ui, view, area),
    }
    if let Some(xy) = view.xy {
        xy_card(&mut ui, xy, area);
    }
    status(&mut ui, view, wide, tall);
    // Typing a BPM: keys to set it by touch, under the field, over the page.
    if view.typing.is_some() {
        tempo_keys(&mut ui, bpm, wide);
    }
    // Over the page: the device key's name under the transport key the pointer rests on.
    if let Some((words, under)) = tip {
        key_tip(&mut ui, words, under, wide);
    }
    if let Some(export) = &view.export {
        export::sheet(&mut ui, export, wide, tall);
    }
    if let Some(project) = &view.project {
        project::sheet(&mut ui, project, wide, tall);
    }
    (ui.canvas.pixels.take(), ui.hits)
}

/// A mode that changes what the pads do, across the top of the page in the accent colour:
/// what it is, how to leave it, and a key that does. Gives back how tall it is.
fn mode_banner(ui: &mut Ui, what: &str, leave: &str, [x, y, w, _]: [f32; 4]) -> f32 {
    let tall = KEY_H.medium + 12.0;
    ui.fill([x, y, w, tall], RADIUS.medium, ui.inks.accent);
    let key = [x + w - 96.0 - 6.0, y + 6.0, 96.0, KEY_H.medium];
    let room = key[0] - x - 32.0;
    let middle = y + tall / 2.0 + 5.0;
    let title = what.to_uppercase();
    ui.text(&title, x + 16.0, middle, 15.0, ui.inks.on_accent, 0.0, room);
    let used = measure(&TEXT, &title, on_scale(&TEXT_SIZES, 15.0)).min(room) + 20.0;
    if room - used > 60.0 {
        ui.text(
            leave,
            x + 16.0 + used,
            middle,
            13.0,
            ui.inks.on_accent,
            0.0,
            room - used,
        );
    }
    ui.button(key, "Leave", true, Spot::LeaveMode);
    tall
}

/// While the pads are FX pads, a card over the page shows them as the square they are:
/// a 4 by 4 grid, across the filter and up the echo, with a dot where the sound is now.
fn xy_card(ui: &mut Ui, [filter, echo]: [f32; 2], [x, y, w, h]: [f32; 4]) {
    let size = 210.0f32.min(h - 8.0);
    let card = [x + w - size - 8.0, y + h - size - 8.0, size, size];
    let [cx, cy, cw, ch] = card;
    ui.fill(card, RADIUS.medium, ui.inks.back);
    ui.outline(card, RADIUS.medium, ui.inks.accent, 2.0);
    ui.hit(card, Spot::XyCard);
    ui.caption("FX PADS", cx + 14.0, cy + 22.0, cw - 80.0);
    let done = [cx + cw - 64.0, cy + 8.0, 52.0, KEY_H.small];
    if ui.over(done) {
        ui.fill(done, RADIUS.small, ui.inks.line);
    }
    ui.outline(done, RADIUS.small, ui.inks.line, 1.5);
    ui.label("Done", done, 11.5, ui.inks.ink);
    ui.hit(done, Spot::XyOff);
    // The square, with the pads' grid in it.
    let side = (ch - 72.0).min(cw - 44.0);
    let square = [cx + 30.0, cy + 38.0, side, side];
    let [sx, sy, sw, sh] = square;
    ui.fill(square, RADIUS.small, ui.inks.tile);
    for line in 1..4 {
        let at = line as f32 / 4.0;
        ui.fill([sx + sw * at - 0.5, sy, 1.0, sh], 0.5, ui.inks.line);
        ui.fill([sx, sy + sh * at - 0.5, sw, 1.0], 0.5, ui.inks.line);
    }
    let (px, py) = (
        sx + sw * filter.clamp(0.0, 1.0),
        sy + sh * (1.0 - echo.clamp(0.0, 1.0)),
    );
    ui.fill([px - 7.0, py - 7.0, 14.0, 14.0], 7.0, ui.inks.accent);
    ui.hit(square, Spot::Xy);
    ui.text(
        "Filter",
        sx + sw / 2.0,
        sy + sh + 18.0,
        11.5,
        ui.inks.dim,
        0.5,
        sw,
    );
    ui.text(
        "Echo",
        cx + 16.0,
        sy + sh / 2.0,
        11.5,
        ui.inks.dim,
        0.5,
        30.0,
    );
}

/// The bottom line: what to do next, or how far a recording has got.
fn status(ui: &mut Ui, view: &View, wide: f32, tall: f32) {
    let base = tall - STATUS / 2.0 + 5.0;
    let right = format!("{}  {}", view.chosen.label, view.chosen.name);
    let pad_w = measure(&TEXT, &right, 14.0).min(wide * 0.2);
    ui.text(
        &right,
        wide - EDGE,
        base,
        14.0,
        ui.inks.ink,
        1.0,
        wide * 0.2,
    );
    // The beat, and that it is saved: everything saves by itself, and this says so. It is a
    // key too, to the Beat sheet: save, a new beat, open another, export.
    if !view.project_name.is_empty() {
        let words = format!("{}  ·  {}", view.project_name, view.saved);
        let w = measure(&TEXT, &words, 13.0).min(wide * 0.18) + 24.0;
        let key = [wide - EDGE - pad_w - 22.0 - w, base - 19.0, w, 26.0];
        let ink = ui.face(key, false);
        ui.text(&words, key[0] + 12.0, base, 13.0, ink, 0.0, w - 24.0);
        ui.hit(key, Spot::Project(ProjectSpot::Show));
    }
    if let Some((share, words)) = &view.progress {
        ui.fill([EDGE, base - 12.0, 12.0, 12.0], 6.0, ui.inks.accent);
        // A take that will replace hits says so in the accent colour, so it is not missed.
        let ink = if view.warn {
            ui.inks.accent
        } else {
            ui.inks.ink
        };
        // Words too long for beside the bar (what an armed key waits for) take its room.
        if measure(&TEXT, words, 14.0) > 220.0 {
            ui.text(words, EDGE + 20.0, base, 14.0, ink, 0.0, wide * 0.58);
            return;
        }
        ui.text(words, EDGE + 20.0, base, 14.0, ink, 0.0, 220.0);
        let bar = [EDGE + 240.0, base - 8.0, wide * 0.7 - 260.0, 5.0];
        ui.fill(bar, 2.5, ui.inks.line);
        ui.fill(
            [bar[0], bar[1], bar[2] * share.clamp(0.0, 1.0), 5.0],
            2.5,
            ui.inks.accent,
        );
        return;
    }
    // What just happened, or else where the playing sequence is.
    match (&view.counter, view.hint.is_empty()) {
        (Some(counter), true) => {
            ui.fill([EDGE, base - 11.0, 10.0, 10.0], 5.0, ui.inks.ink);
            ui.text(counter, EDGE + 20.0, base, 14.0, ui.inks.ink, 0.0, 220.0);
        }
        // Clear of the project and pad on the right.
        _ => ui.text(&view.hint, EDGE, base, 14.0, ui.inks.dim, 0.0, wide * 0.58),
    }
}

/// What a transport key of the top bar is, by the name printed on the device's key.
fn top_key_tip(spot: Spot) -> Option<&'static str> {
    Some(match spot {
        Spot::Play => "PLAY",
        Spot::Stop => "STOP: stops, and OVERDUB too",
        Spot::Overdub => "OVERDUB: pads add to the beat",
        Spot::Record => "RECORD: one pass, from the first hit",
        Spot::Click => "METRONOME: the click on or off",
        _ => return None,
    })
}

/// A name in a small dark box under a key, kept inside the window.
fn key_tip(ui: &mut Ui, words: &str, [x, y, w, h]: [f32; 4], wide: f32) {
    let size = on_scale(&TEXT_SIZES, 13.0);
    let box_w = measure(&TEXT, words, size) + 20.0;
    let left = (x + w / 2.0 - box_w / 2.0)
        .min(wide - EDGE - box_w)
        .max(EDGE);
    let rect = [left, y + h + 6.0, box_w, 26.0];
    ui.fill(rect, RADIUS.small, ui.inks.ink);
    ui.label(words, rect, size, ui.inks.back);
}

/// Draws the top bar; gives back the name of the transport key under the pointer, and where it is.
/// The bar across the top. Gives back the tip under a transport key the pointer rests on,
/// and where the BPM field is.
fn top_bar(ui: &mut Ui, view: &View, wide: f32) -> (Option<(&'static str, [f32; 4])>, [f32; 4]) {
    let mut tip = None;
    let left = if view.window { WINDOW_BUTTONS } else { EDGE };
    // The pages, named large like the device's titles; the one shown is underlined. Where the
    // keys on the right need the room, the names close up a little rather than push them off.
    let natural: f32 = TABS
        .iter()
        .map(|(_, name)| measure(&TEXT, name, 22.0) + 24.0)
        .sum();
    // Never below the small text size: a page name has to stay readable at a glance.
    let least = on_scale(&TEXT_SIZES, 13.0) / 22.0;
    let mut room = wide - left - EDGE - RIGHT_KEYS - 16.0;
    // Where even that doesn't fit, the tempo's minus and plus make way first (see below).
    let steps = room >= natural * least;
    if !steps {
        room += TEMPO_STEPS;
    }
    let fit = (room / natural).clamp(least, 1.0);
    let mut x = left;
    for (tab, name) in TABS {
        let size = 22.0 * fit;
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
        x += width + 24.0 * fit;
    }
    // From the right: the zoom button that leads back, the transport, then the tempo.
    let (y, h) = (12.0, KEY_H.large);
    let mut right = wide - EDGE;
    let close = [right - h, y, h, h];
    zoom_button(ui, close);
    right -= h + 16.0;
    // As the keys light: an armed one blinks, a running one stays lit.
    for spot in [Spot::Play, Spot::Stop, Spot::Overdub, Spot::Record] {
        let rect = [right - 46.0, y, 46.0, h];
        let on = match spot {
            Spot::Play => view.playing,
            Spot::Record => view.recording || view.armed && !view.overdub && view.blink,
            Spot::Overdub => view.overdub && (!view.armed || view.blink),
            _ => false,
        };
        let ink = ui.face(rect, on && spot == Spot::Play);
        if on && matches!(spot, Spot::Record | Spot::Overdub) {
            ui.fill(rect, RADIUS.medium, ui.inks.accent);
        }
        let (cx, cy) = (rect[0] + 23.0, y + h / 2.0);
        match spot {
            Spot::Play => ui.path(
                &[(cx - 5.0, cy - 8.0), (cx + 8.0, cy), (cx - 5.0, cy + 8.0)],
                ink,
                None,
            ),
            Spot::Stop => ui.fill([cx - 6.5, cy - 6.5, 13.0, 13.0], 2.0, ink),
            // A ring with a plus: recording that adds, as the key is marked.
            Spot::Overdub => {
                let red = if on {
                    ui.inks.on_accent
                } else {
                    ui.inks.accent
                };
                ui.outline([cx - 8.5, cy - 8.5, 17.0, 17.0], 8.5, red, 2.0);
                ui.fill([cx - 4.5, cy - 1.0, 9.0, 2.0], 1.0, red);
                ui.fill([cx - 1.0, cy - 4.5, 2.0, 9.0], 1.0, red);
            }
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
        if ui.over(rect) {
            tip = top_key_tip(spot).map(|words| (words, rect));
        }
        right -= 50.0;
    }
    right -= 10.0;
    // The metronome, lit as its key: on, and beating while it clicks.
    let click = [right - 46.0, y, 46.0, h];
    let ink = ui.face(click, view.click);
    metronome(ui, click, ink);
    ui.hit(click, Spot::Click);
    if ui.over(click) {
        tip = top_key_tip(Spot::Click).map(|words| (words, click));
    }
    right -= 52.0;
    // The tempo: tap it in, step it, or drag the number.
    let tap = [right - 56.0, y, 56.0, h];
    // SHIFT + TAP is MATCH, as on the device: the sound's speed fits the tempo.
    let tap_name = if view.shift { "Match" } else { "Tap" };
    ui.button(tap, tap_name, false, Spot::Tap);
    right -= 62.0;
    // In a narrow window the tempo's minus and plus give way to the page names; the
    // number can still be dragged or typed, and the device has its own tempo key.
    if steps {
        let more = [right - 36.0, y, 36.0, h];
        ui.button(more, "+", false, Spot::TempoBy(1));
        right -= 40.0;
    }
    let number = [right - 112.0, y, 112.0, h];
    // A field like any you type into: outlined, filled under the pointer, and while
    // typing it shows the digits with a cursor.
    let typing = view.typing.as_deref();
    if ui.over(number) || typing.is_some() {
        ui.fill(number, RADIUS.medium, ui.inks.line);
    }
    let edge = if typing.is_some() {
        ui.inks.accent
    } else {
        ui.inks.line
    };
    ui.outline(number, RADIUS.medium, edge, 2.0);
    let now = if view.tempo.fract().abs() < 0.05 {
        format!("{:.0}", view.tempo)
    } else {
        format!("{:.1}", view.tempo)
    };
    // Typing starts with the BPM there and selected, as a field does: what is typed replaces it.
    let (tempo, ink) = match typing {
        Some("") => {
            let size = on_scale(&VALUE_SIZES, 32.0);
            let wide = measure(&DOTS, &now, size).min(80.0);
            ui.fill(
                [number[0] + 70.0 - wide - 3.0, y + 7.0, wide + 6.0, h - 14.0],
                RADIUS.small,
                ui.inks.accent,
            );
            (now, ui.inks.on_accent)
        }
        Some(typed) => (format!("{typed}_"), ui.inks.ink),
        None => (now, ui.inks.ink),
    };
    ui.dots(&tempo, number[0] + 70.0, y + 32.0, 32.0, ink, 1.0, 80.0);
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
    if steps {
        ui.button([right - 36.0, y, 36.0, h], "-", false, Spot::TempoBy(-1));
        right -= 36.0 + 16.0;
    }
    // Undo and redo, as arrows turning back and on; dim when there is nothing to take back.
    for (back, can) in [(false, view.undo.1), (true, view.undo.0)] {
        let rect = [right - 42.0, y, 42.0, h];
        if right - 42.0 < x + 8.0 {
            break;
        }
        let ink = if can {
            ui.face(rect, false)
        } else {
            ui.outline(
                rect,
                key_radius(rect),
                mix(ui.inks.line, ui.inks.back, 0.4),
                2.0,
            );
            ui.off_ink()
        };
        turn_arrow(ui, rect, back, ink);
        if can {
            ui.hit(rect, Spot::Undo(back));
        }
        right -= 48.0;
    }
    // The beat: save it, export it, start or open another. Named as the device's SAVE, and
    // plain to see beside the transport, where a person looks for it.
    let words = "Save · Export";
    let w = measure(&TEXT, words, KEY_TEXT) + 36.0;
    let beat = [right - 12.0 - w, y, w, h];
    if beat[0] >= x + 8.0 {
        ui.button(
            beat,
            words,
            view.project.is_some(),
            Spot::Project(ProjectSpot::Show),
        );
    }
    (tip, number)
}

/// The steps a typed BPM can be moved by, and the tempos most beats use.
pub const TEMPO_NUDGES: [i32; 4] = [-10, -1, 1, 10];
pub const TEMPO_PRESETS: [u16; 4] = [70, 90, 120, 140];

/// Under the BPM being typed, for a screen with no keyboard: a row of keys that move the
/// tempo, and a row that set a common one.
fn tempo_keys(ui: &mut Ui, [nx, ny, nw, nh]: [f32; 4], wide: f32) {
    let (key, gap, pad) = (56.0, 6.0, 10.0);
    let tall = KEY_H.medium.max(44.0);
    let w = key * 4.0 + gap * 3.0 + pad * 2.0;
    let h = tall * 2.0 + gap + pad * 2.0;
    let x = (nx + nw / 2.0 - w / 2.0).clamp(EDGE, wide - EDGE - w);
    let y = ny + nh + 6.0;
    let card = [x, y, w, h];
    ui.fill(card, RADIUS.medium, ui.inks.back);
    ui.outline(card, RADIUS.medium, ui.inks.accent, 2.0);
    ui.hit(card, Spot::TempoKeys);
    for (at, by) in TEMPO_NUDGES.into_iter().enumerate() {
        let rect = [x + pad + at as f32 * (key + gap), y + pad, key, tall];
        let words = if by > 0 {
            format!("+{by}")
        } else {
            by.to_string()
        };
        ui.button(rect, &words, false, Spot::TempoNudge(by));
    }
    for (at, tempo) in TEMPO_PRESETS.into_iter().enumerate() {
        let rect = [
            x + pad + at as f32 * (key + gap),
            y + pad + tall + gap,
            key,
            tall,
        ];
        ui.button(rect, &tempo.to_string(), false, Spot::TempoSet(tempo));
    }
}

/// A metronome: the case narrowing to the top, and its arm leaning over.
fn metronome(ui: &mut Ui, [x, y, w, h]: [f32; 4], ink: Color) {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    ui.path(
        &[
            (cx - 3.5, cy - 9.0),
            (cx + 3.5, cy - 9.0),
            (cx + 8.0, cy + 9.0),
            (cx - 8.0, cy + 9.0),
            (cx - 3.5, cy - 9.0),
        ],
        ink,
        Some(1.8),
    );
    ui.path(&[(cx, cy + 5.0), (cx + 7.0, cy - 8.0)], ink, Some(1.8));
}

/// A curved arrow turning back (undo) or on (redo).
fn turn_arrow(ui: &mut Ui, [x, y, w, h]: [f32; 4], back: bool, ink: Color) {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0 + 2.0);
    let side = if back { 1.0 } else { -1.0 };
    // Half a circle over the top, from one side round to the other.
    let arc: Vec<(f32, f32)> = (0..=10)
        .map(|step| {
            let angle = std::f32::consts::PI * step as f32 / 10.0;
            (cx + side * 7.0 * angle.cos(), cy - 7.0 * angle.sin())
        })
        .collect();
    ui.path(&arc, ink, Some(1.8));
    // The head, where the arc ends.
    let (ex, ey) = (cx - side * 7.0, cy);
    ui.path(
        &[(ex - 4.0, ey - 3.5), (ex, ey + 1.5), (ex + 4.0, ey - 3.5)],
        ink,
        Some(1.8),
    );
}

/// The device screen's zoom button, corners pointing in: it leads back.
fn zoom_button(ui: &mut Ui, rect: [f32; 4]) {
    let [x, y, w, h] = rect;
    if ui.over(rect) {
        ui.fill(rect, RADIUS.medium, ui.inks.line);
    }
    ui.outline(rect, RADIUS.medium, ui.inks.dim, 2.0);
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

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn view(tab: Tab) -> View {
        let pads = (0..16)
            .map(|index| PadCell {
                name: format!("Pad {index}"),
                color: index as u8,
                used: index % 3 == 0,
                mute: index == 3,
                lit: if index == 6 { 1.0 } else { 0.0 },
                plays: None,
                level: None,
                does: None,
                wave: Default::default(),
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
                snap: 1,
                pad_hits: 8,
                can_double: true,
                ..Grid::default()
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
    fn a_mode_banner_has_a_key_to_leave_it_on_every_tab() {
        for (tab, _) in TABS {
            let mut shown = view(tab);
            let (_, plain) = draw(&shown, (1080, 800), 1.0);
            assert!(!plain.iter().any(|hit| hit.spot == Spot::LeaveMode));
            shown.banner = Some((
                "16 Levels: pitch".into(),
                "Press 16 LEVELS again to leave".into(),
            ));
            let (_, hits) = draw(&shown, (1080, 800), 1.0);
            let leave = hits
                .iter()
                .find(|hit| hit.spot == Spot::LeaveMode)
                .expect("a Leave key");
            // Nothing of the page is under the banner: the page moved down.
            let bottom = leave.rect[1] + leave.rect[3];
            assert!(
                hits.iter()
                    .filter(|hit| !matches!(hit.spot, Spot::LeaveMode | Spot::Tab(_)))
                    .filter(|hit| hit.rect[1] > TOP_BAR)
                    .all(|hit| hit.rect[1] >= bottom),
                "{tab:?}"
            );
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
                .map(|number| Card {
                    note: String::new(),
                    ranges: Vec::new(),
                    range_at: 0,
                    name: "Tone".into(),
                    shared: number >= 6,
                    controls: ["Filter", "Tilt", "Pan"]
                        .map(|name| Control {
                            name: name.into(),
                            value: "50%".into(),
                            share: 0.5,
                            live: true,
                            ..Control::default()
                        })
                        .to_vec(),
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
    fn sizes_snap_to_the_type_scale() {
        assert_eq!(on_scale(&[11.5, 13.0, 15.0], 10.0), 11.5);
        assert_eq!(on_scale(&[11.5, 13.0, 15.0], 12.5), 13.0);
        assert_eq!(on_scale(&[11.5, 13.0, 15.0], 15.0), 15.0);
        assert_eq!(on_scale(&[11.5, 13.0, 15.0], 40.0), 40.0);
        assert!(TEXT_SIZES.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(VALUE_SIZES.windows(2).all(|pair| pair[0] < pair[1]));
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
    fn the_icon_keys_say_their_device_name_under_the_pointer() {
        for (spot, name) in [
            (Spot::Click, "METRONOME"),
            (Spot::Record, "RECORD"),
            (Spot::Overdub, "OVERDUB"),
            (Spot::Stop, "STOP"),
            (Spot::Play, "PLAY"),
        ] {
            assert!(top_key_tip(spot).unwrap().starts_with(name));
        }
        let mut shown = view(Tab::Main);
        let (plain, hits) = draw(&shown, (1440, 900), 1.0);
        let click = hits.iter().find(|hit| hit.spot == Spot::Click).unwrap();
        let [x, y, w, h] = click.rect;
        shown.pointer = Some((x + w / 2.0, y + h / 2.0));
        let (over, _) = draw(&shown, (1440, 900), 1.0);
        // Something is drawn under the top bar, where the page was.
        let row =
            |pixels: &[u8]| pixels[(1440 * 4 * (TOP_BAR as usize + 12))..][..1440 * 4].to_vec();
        assert_ne!(row(&plain), row(&over));
    }

    #[test]
    fn a_tempo_being_typed_still_shows_the_bpm_until_a_digit_replaces_it() {
        let shot = |tempo: f64, typing: Option<&str>| {
            let mut shown = view(Tab::Main);
            shown.tempo = tempo;
            shown.typing = typing.map(str::to_owned);
            draw(&shown, (1440, 900), 1.0).0
        };
        // With nothing typed yet, the number drawn is the tempo's.
        assert_ne!(shot(92.0, Some("")), shot(140.0, Some("")));
        // And it is marked as selected, unlike when nothing is being typed.
        assert_ne!(shot(92.0, Some("")), shot(92.0, None));
        // Once a digit is typed, it alone shows.
        assert_eq!(shot(92.0, Some("1")), shot(140.0, Some("1")));
    }
}
