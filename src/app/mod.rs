//! What the device does: every key, pad and knob ends up here.

mod library;
mod midi;
mod os;
mod pages;
mod placing;
pub use placing::PadRole;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod knob_page_tests;
#[cfg(test)]
mod knob_unit_tests;
#[cfg(test)]
mod mute_tests;
#[cfg(test)]
mod repeat_tests;
mod rows;
mod tempo;
mod text;
#[cfg(test)]
mod wording_tests;
pub mod worker;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

pub use os::Ask;
pub use tempo::{TypeKey, bpm_words};
pub use text::{Field, TextKey};

use library::{Splitting, Take};
use pages::CopyOffer;
use worker::{Done, Goes, Job, Wake, Worker};

use crate::audio::engine::{Arp, Clip, Command, Kit, KitLayer, KitPad, Remote, Report};
use crate::audio::master::Master;
use crate::audio::touch::{Touch, Touches};
use crate::media::files::{self, Audio};
use crate::media::kit;
use crate::project::model::{
    Effect, EffectKind, Event, Layer, Length, Move, Origin, PADS, PADS_PER_BANK, PPQ, Pad, PadMode,
    Project, Selection, Sequence, Shape, Sound, SoundId, TrackKind, WholeMix,
};
use crate::project::{pattern, store};

/// Changes to the same thing this close together are one step of undo.
const ONE_EDIT: Duration = Duration::from_millis(900);
const SAVE_AFTER: Duration = Duration::from_millis(700);
const SAVE_RETRY: Duration = Duration::from_secs(10);
const MOST_UNDO: usize = 200;
/// Edits made by a press, not a turn: never joined with the one before.
const STEPWISE: &[&str] = &[
    "add",
    "add sounds",
    "chop",
    "clear row",
    "copy",
    "delete sequence",
    "double",
    "erase",
    "find file",
    "fix timing",
    "fx",
    "hit again",
    "hits",
    "layer",
    "loop",
    "meter",
    "mute",
    "normalise",
    "remove",
    "rename",
    "replace",
    "reverse",
    "sequence",
    "song",
    "song repeats",
    "sound",
    "split",
    "step",
    "track mute",
    "tracks",
];
/// What RECORD does to a sequence that has hits, said before anything is lost.
const REPLACE_WARNING: &str = "Pads you play replace their old hits. OVERDUB keeps them";
/// RECORD pressed while stopped: nothing moves yet, so it says what it waits for, and what a
/// take does to hits already there before any are lost.
const ARMED_WORDS: &str = "First pad starts it. Pads you play replace their old hits";
const ARMED_EMPTY: &str = "Record starts on your first pad. OVERDUB adds to a beat";
/// The same with the click off: an empty beat gives nothing to play to, so it names the key.
const ARMED_SILENT: &str = "Record starts on your first pad. METRONOME: a click to play to";
const MESSAGE: Duration = Duration::from_secs(4);
/// How long the sequence's number stays lit after NEXT SEQ.
/// Longest sound, in seconds, whose clip is made at once when it is put on a pad: a few
/// thousandths of a second for a hit, so the very next tap plays it.
const READY_NOW: usize = 8;
const FLASH: Duration = Duration::from_millis(900);
/// How long a knob you let go of stays yours before recorded moves take it back.
const HOLD: Duration = Duration::from_millis(400);
const KNOBS: [&str; 3] = ["Filter", "Echo", "Crunch"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Screen {
    #[default]
    Home,
    Sounds,
    Sample,
    Chop,
    Pad,
    Steps,
    Mix,
    Song,
    Master,
    /// The tempo, swing and length, with TAP to tap it in.
    Tempo,
    /// What the pads play with NOTES on: scale, key, octave, chords, arpeggio.
    Notes,
    /// How a held pad repeats with REPEAT on.
    Repeat,
    /// Writing the beat out as a file, from BEAT.
    Export,
    /// BEAT, from SHIFT + SONG (SAVE): it saves, then offers a new beat, another to open and
    /// export.
    Beats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Open(Screen),
    Undo,
    Redo,
    Tap,
    Bank,
    Repeat,
    Levels,
    Notes,
    Mute,
    Erase,
    Record,
    Overdub,
    Stop,
    Play,
    Shift,
    Back,
    Fx,
    Auto,
    Full,
    Tc,
    Seq,
    Copy,
    Click,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Recording {
    #[default]
    Off,
    /// Waits for the first pad.
    Armed,
    On,
}

/// Ways for the pads to play notes: a name and the steps of one octave.
/// The NOTES key steps through them in this order, so the most used come first.
const SCALES: [(&str, &[i8]); 12] = [
    ("Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Blues", &[0, 3, 5, 6, 7, 10]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Melodic minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("Chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];
/// The key the scale starts on. A sound as recorded counts as C.
use crate::media::tempo::NOTES as ROOTS;
/// How often a held pad repeats, slowest first.
pub(crate) const REPEATS: [(&str, u32); 7] = [
    ("1/4", PPQ),
    ("1/8", PPQ / 2),
    ("1/8 triplet", PPQ / 3),
    ("1/16", PPQ / 4),
    ("1/16 triplet", PPQ / 6),
    ("1/32", PPQ / 8),
    ("1/32 triplet", PPQ / 12),
];
/// A REPEAT rate in a knob's room: "1/16T" for a triplet, as drum machines print it.
pub(crate) fn rate_words(repeat: usize) -> String {
    REPEATS[repeat.min(REPEATS.len() - 1)]
        .0
        .replace(" triplet", "T")
}

/// A sound shorter than this, in seconds, with no tempo found in it is a single hit to MATCH.
const SINGLE_HIT: f32 = 2.0;
/// REPEAT comes on at 1/16 the first time.
const KEY_REPEAT: usize = 3;
/// What the grid's cells and recorded hits snap to, coarse to fine, as the Grid tab
/// shows them; the last one leaves hits as played.
pub(crate) const TIMINGS: [(&str, u32); 5] = [
    ("1/8", PPQ / 2),
    ("1/16", PPQ / 4),
    ("1/16 triplet", PPQ / 6),
    ("1/32", PPQ / 8),
    ("as played", 0),
];

/// The waveform last drawn: of which sound, from where to where.
type Outline = ((SoundId, u64, u64), Arc<Vec<f32>>);

/// What a pad adds to its own note, counted in steps of the scale.
const CHORDS: [(&str, &[usize]); 4] = [
    ("", &[]),
    ("Every pad plays a chord", &[2, 4]),
    ("Every pad plays a rich chord", &[2, 4, 6]),
    ("Every pad plays a power chord", &[4, 7]),
];

/// How far a pad's note is from the sound as recorded, in semitones.
/// Roots up to F# go up, G and above go down, so the sound never moves more than half an octave.
/// `step` counts from the root, and below it when less than 0.
pub(crate) fn note(scale: usize, root: usize, step: isize) -> i8 {
    let notes = SCALES[scale].1;
    let root = (root % 12) as i8;
    let shift = if root > 6 { root - 12 } else { root };
    let count = notes.len() as isize;
    shift + notes[step.rem_euclid(count) as usize] + 12 * step.div_euclid(count) as i8
}

/// With NOTES on, the pad that plays the root: the ninth, as with 16 Levels of pitch, so the
/// pads below it go down and the pads above it go up.
pub(crate) const MIDDLE_PAD: usize = 8;

/// How long a pad pressed once to take its sound off waits for the second press.
const CLEAR_WAIT: Duration = Duration::from_secs(4);

/// How bright a muted pad lights: faint, dimmer than any pad that plays.
const MUTED: f32 = 0.12;
/// A muted pad lights red, as the keys that take something out do.
const MUTED_COLOR: u8 = 0;

/// A note's name, with the sound as recorded as C3.
pub(crate) fn note_name(tune: i8) -> String {
    let tune = i32::from(tune);
    format!(
        "{}{}",
        ROOTS[tune.rem_euclid(12) as usize],
        3 + tune.div_euclid(12)
    )
}

/// How hard a pad plays with 16 Levels on: soft at the first, full at the last.
pub(crate) fn level_velocity(pad: usize) -> u8 {
    ((pad.min(15) as u8) + 1) * 8 - 1
}

/// What 16 Levels steps through across the pads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LevelsOf {
    #[default]
    Loudness,
    Pitch,
    Filter,
    Length,
}

impl LevelsOf {
    pub(crate) const ALL: [Self; 4] = [Self::Loudness, Self::Pitch, Self::Filter, Self::Length];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Loudness => "Loudness",
            Self::Pitch => "Pitch",
            Self::Filter => "Filter",
            Self::Length => "Length",
        }
    }

    /// How the `pad`th of the 16 plays, hit `velocity` hard: how hard, how far off its
    /// pitch, and its shape; with what the pad says, and how full it shows.
    pub(crate) fn play(self, pad: usize, velocity: u8) -> ((u8, i8, Shape), String, f32) {
        let step = pad.min(15);
        let share = (step + 1) as f32 / 16.0;
        match self {
            Self::Loudness => {
                let velocity = level_velocity(step);
                let name = format!("Level {velocity}");
                (
                    (velocity, 0, Shape::default()),
                    name,
                    f32::from(velocity) / 127.0,
                )
            }
            // The ninth pad plays the sound as it is; the rest go a semitone apart.
            Self::Pitch => {
                let tune = step as i8 - 8;
                let name = if tune > 0 {
                    format!("+{tune}")
                } else {
                    tune.to_string()
                };
                ((velocity, tune, Shape::default()), name, share)
            }
            Self::Filter => {
                let shape = Shape {
                    filter: share,
                    ..Shape::default()
                };
                ((velocity, 0, shape), format!("Filter {}", step + 1), share)
            }
            Self::Length => {
                let shape = Shape {
                    length: share,
                    ..Shape::default()
                };
                ((velocity, 0, shape), format!("Length {}", step + 1), share)
            }
        }
    }
}

/// The settings on the front, named as engraved, and what each of their two ends means.
const SETTINGS: [(&str, [&str; 2]); 5] = [
    ("KEY SOUNDS", ["off", "on"]),
    ("TRACKPAD", ["off", "on"]),
    ("LIGHTS", ["dim", "bright"]),
    ("SCREEN", ["dark", "light"]),
    ("ZOOM", ["on the device", "fills the window"]),
];

pub struct App {
    pub project: Project,
    pub selection: Selection,
    pub screen: Screen,
    pub volume: f32,
    pub light: bool,
    /// Pads hit since the last look, and how hard.
    pub flashes: Vec<(usize, f32)>,
    /// The screen needs drawing again.
    pub changed: bool,
    home: PathBuf,
    folder: PathBuf,
    wake: Wake,
    kit: Arc<Kit>,
    /// Shows exports in the Finder.
    pub reveal: bool,
    /// What runs the splitter.
    pub program: PathBuf,
    /// The device makes the sounds of its keys.
    pub touch_sounds: bool,
    /// The trackpad clicks with each detent.
    pub feel: bool,
    /// The lights at full strength, or dimmed.
    pub bright: bool,
    /// The touch screen fills the window instead of the device's screen.
    pub big_screen: bool,
    /// REC GAIN, 0 to 1, the middle unchanged.
    pub gain: f32,
    touches: Touches,
    splitting: Option<Splitting>,
    take: Option<Take>,
    /// What sampling, SOUNDS and CHOP wait on: a new sound's pad, a removal or a chop asked about.
    pending: library::Pending,
    /// Samples what the device plays instead of the microphone.
    sample_self: bool,
    /// The input a take records from, by name; None is the computer's own choice.
    input_name: Option<String>,
    /// The inputs there are, read when the Sample tab first needs them.
    inputs: Option<Vec<String>>,
    /// Decibels a take waits for.
    threshold: f32,
    take_bars: u32,
    master: Master,
    /// Per master knob: the tick it last wrote and when it was last turned by hand.
    turned: [Option<(u32, Instant)>; 3],
    /// The knob last turned by hand and when, shown big on the screen for a moment: 0 to 2,
    /// or 3 for Volume.
    pub popup: Option<(usize, Instant)>,
    /// The pads soloed: while any are, only they are heard.
    solo: std::collections::BTreeSet<usize>,
    soloing: bool,
    copy: bool,
    /// The pad COPY copies, kept from when it was pressed, so BANK cannot change it.
    copy_from: usize,
    /// Waiting for a press on the pad a sound or a chop's parts should go on.
    placing: Option<placing::Placing>,
    /// The touch screen's tab a sound being placed came from, to go back to once it is on a pad.
    placing_tab: Option<crate::screen::os::Tab>,
    chords: usize,
    remote: Option<Remote>,
    rate: u32,
    worker: Worker,
    audio: HashMap<SoundId, Arc<Audio>>,
    reading: HashSet<SoundId>,
    /// Sounds whose file is not where the project says.
    missing: HashSet<SoundId>,
    /// Words being typed, and what they go into.
    text: Option<(Field, String)>,
    /// The Beat sheet, while it is open, and the key on it pressed once that waits for a
    /// second press (Move to Trash, New beat).
    project_sheet: Option<Option<crate::screen::os::ProjectSpot>>,
    /// Sounds whose tempo and key are still being found.
    analysing: HashSet<SoundId>,
    /// The Library: sounds from other projects and the samples folder.
    shelf: os::Shelf,
    /// The folder of your own samples, shown in the Library.
    samples: Option<PathBuf>,
    /// What the Sounds tab is filtered by.
    search: String,
    /// The export sheet and what it is set to.
    pub export_choice: os::ExportChoice,
    clips: HashMap<String, Arc<Clip>>,
    asked: HashSet<String>,
    /// The pad a sound was just put on: its clip is made at once, so the next tap plays it.
    ready_now: Option<usize>,
    /// What each layer plays until its new version is ready.
    last: HashMap<(usize, usize), Arc<Clip>>,
    outline: Option<Outline>,
    /// The small outlines on the touch screen's pads.
    pad_waves: os::PadWaves,
    /// When the touch screen's hint was said, and the tab it was first shown on.
    hint_on: Option<(Instant, crate::screen::os::Tab)>,
    /// Counts sounds sent to be heard, so one made late never cuts in on a newer one.
    preview_ticket: u64,
    past: Vec<Project>,
    future: Vec<Project>,
    /// What each step of `past` and `future` was, lined up from their ends: undo names it.
    past_what: Vec<&'static str>,
    future_what: Vec<&'static str>,
    /// A push on BEAT that asks first, on this row: a push again does it.
    beats_ask: Option<usize>,
    /// The page BEAT was opened from: BACK goes there.
    beat_from: Screen,
    /// A new empty sequence just made with SHIFT + NEXT SEQ: for a moment, a push on SELECT
    /// makes it a copy of the one it came after instead.
    copy_offer: Option<CopyOffer>,
    /// ERASE is down: whether a pad was pressed while it was. Then letting it go ends erasing,
    /// as an MPC's held ERASE does; a press and let go alone keeps it on until pressed again.
    erase_key: Option<bool>,
    /// REPEAT is down, having turned repeat on: whether a pad was pressed while it was. Held
    /// and played, letting it go turns repeat off again; a press and let go alone keeps it on.
    repeat_key: Option<bool>,
    /// Repeat was turned up on the NOTES page's knob: it ends when Notes do.
    repeat_by_notes: bool,
    /// When NEXT SEQ last changed the sequence: its number on the screen lights up a moment.
    sequence_flash: Option<Instant>,
    /// When SELECT was last turned: STEPS follows the playing bar only once it is left alone.
    select_turned: Option<Instant>,
    /// The last edit: what, on which pad and sequence, and when. Knob turns join it.
    last_edit: Option<(&'static str, Selection, Instant)>,
    unsaved: Option<Instant>,
    /// The last save went wrong; it is tried again.
    save_failed: bool,
    /// Files of a drop of many: how many are in, how many could not be read, how many in all.
    adding: (usize, usize),
    adding_failed: usize,
    /// The files of a drop of many that are in, kept until the last so they come in together.
    arrived: Vec<worker::Added>,
    /// The folder dropped, when it was one: the name a kit from it is called by.
    kit_name: Option<String>,
    row: usize,
    shift: bool,
    /// Held on the keyboard, so it stays on until it is let go.
    shift_held: bool,
    /// A tapped SHIFT turned a knob's SHIFT value: it keeps doing so while the knob turns,
    /// and is done at the next key, pad or push.
    shift_spent: bool,
    /// The map of the pads SHIFT shows at HOME has been seen, so the hint stops pointing at it.
    pad_map_seen: bool,
    mute: bool,
    erase: bool,
    /// SHIFT + ERASE, CLEAR PAD: with `erase`, the pad pressed loses its sound, not its hits.
    clearing: bool,
    /// A pad pressed once to take its sound off, and when: a second press on it, soon, does.
    clear_asked: Option<(usize, Instant)>,
    levels: bool,
    /// What the 16 levels change.
    levels_of: LevelsOf,
    /// What the control under the pointer does, shown on the screen.
    help: Option<String>,
    /// Where the pointer rests on the screen, 0 to 1 across and down.
    pub pointer: Option<(f32, f32)>,
    /// The camera is down over the screen.
    pub zoomed: bool,
    /// Every hit at full strength.
    full: bool,
    /// The pads are an XY pad for the master filter and echo.
    xy: bool,
    /// XY pads held down, and the master as it was before the first.
    xy_held: Vec<usize>,
    xy_from: Option<Master>,
    /// Master knob moves are written while recording.
    auto: bool,
    click: bool,
    bank: usize,
    repeat: Option<usize>,
    /// Pads let go keep repeating, until pressed again or Repeat is turned off.
    latch: bool,
    /// The notes kept repeating that way: which of the 128 pads, at which tuning.
    latched: Vec<(usize, i8)>,
    scale: Option<usize>,
    /// The key of the scale, an index into ROOTS.
    root: usize,
    /// Octaves the pads play up or down with Notes on.
    octave: i8,
    /// Which way held notes are played in turn, with Notes and Repeat on.
    arp: Arp,
    /// Ticks recorded hits are pulled to; 0 leaves them as played.
    grid: u32,
    parts: usize,
    /// How readily a jump counts as a hit when chopping, 0 to 1.
    sense: f32,
    /// Cuts placed by hand, inside this sound: they replace the way of chopping.
    marks: Option<(SoundId, Vec<u64>)>,
    /// The part of this sound the Sample tab's wave shows, as shares, when zoomed in.
    zoom: Option<(SoundId, f32, f32)>,
    /// The Sample tab's list of sounds, open from this row; and how a drag along its overview began.
    sample_tab: (Option<usize>, Option<(bool, f32)>),
    /// Trims pull to the beats of the sound's tempo.
    snap: bool,
    /// The trim handle the arrow keys move: the end one if true.
    nudging: Option<bool>,
    recording: Recording,
    overdub: bool,
    song: bool,
    fresh: Vec<(Event, u64)>,
    /// Pads of the device held down, and which of the 128 each one plays.
    /// What each pad held down started: where it plays and which notes.
    held: HashMap<usize, (usize, Vec<i8>)>,
    sounding: HashMap<u8, (u32, u64)>,
    /// Pads played over in this recording pass; their older hits are gone.
    replaced: std::collections::HashSet<u8>,
    /// Old hits this pass took away, by pad, in the order the pads were played.
    lost: Vec<(u8, usize)>,
    taps: Vec<Instant>,
    message: Option<(String, Instant)>,
    /// The pad and sequence the message was said about, noted when the screen first shows it.
    message_about: std::cell::Cell<Option<(usize, usize)>>,
    played: Option<(usize, Instant)>,
    /// The MIDI keyboard or pads plugged in, by name.
    pub midi: Option<String>,
    midi_in: Option<crate::audio::midi::Midi>,
    /// What the MIDI thread may play itself; see `midi::route`.
    route: Arc<std::sync::atomic::AtomicU32>,
    /// The MIDI note being taken in was already played on its way in.
    already_played: bool,
    /// MIDI clock, learned knobs and MIDI OUT.
    link: midi::Link,
    /// The full-window screen and its page, while it is open.
    pub os: Option<crate::screen::os::Tab>,
    /// Where the pointer is on it, in points.
    pub os_pointer: Option<(f32, f32)>,
    /// The first step the grid shows.
    grid_from: usize,
    /// When each pad was last hit and how hard.
    lit: HashMap<usize, (Instant, f32)>,
    /// What a drag on the full-window screen started from, and whether it adds hits or takes them away.
    os_from: f64,
    /// The touch screen's tempo minus or plus, held: which way, since when, steps made.
    tempo_held: Option<(i32, Instant, u32)>,
    /// A drag painting the Grid: whether it adds hits or takes them away, and the last cell
    /// (row, step) it went over.
    os_paint: Option<(bool, (usize, usize))>,
    /// A note of the piano roll being drawn longer: where it starts and its pitch.
    os_stretch: Option<(u32, i8)>,
    /// A Mixer pan or To echo held: its value and where the pointer was when it went down,
    /// and the last tap on one, to find a second tap that puts it back.
    os_grab: Option<(f32, f32)>,
    os_tapped: Option<(crate::screen::os::Spot, Instant)>,
    /// What the lane under the grid shows and sets: how hard, chance or repeats.
    os_lane: usize,
    /// The Mixer's effect picker, open over the strips: for which pad, and the effect whose
    /// amount it shows.
    fx_pick: Option<(usize, Option<crate::project::model::EffectKind>)>,
    /// The part of the song the Song tab's keys change.
    song_at: usize,
    /// The grid as a piano roll of the selected pad, from this pitch up; None shows the pads.
    os_notes: Option<i8>,
    /// The parts last found, for which sound, stretch and way of chopping.
    chopped: std::cell::RefCell<Option<Chopped>>,
    /// What the Mixer's meters show.
    meters: std::cell::RefCell<os::mixer::Meters>,
    /// While recording: when it started and when one pass is over.
    record_pass: Option<(Instant, Instant)>,
    /// While recording: the engine's clock last seen, and how many ticks the playhead has
    /// gone through the pass since (below zero while it counts in). The pass ends on this,
    /// so it is one pass of what is heard even when the clock on the wall disagrees.
    pass_ticks: Option<(u64, f64)>,
    /// Hits written in the pass that runs, to say how many when it ends.
    pass_hits: usize,
    /// STEPS: the step pad held, its step, and whether a knob turned it or the press put it
    /// there; either way letting go keeps the hit. Let go untouched, a lit step goes.
    step_held: Option<(usize, usize, bool)>,
    /// ERASE while it plays: the pad held, the tick the playhead was last seen at, and how
    /// many of its hits went as they passed under it.
    erase_held: Option<(usize, u32, usize)>,
    browse: os::Browse,
    /// The BPM typed so far, while one is being typed.
    typing_tempo: Option<String>,
    /// RECORD from stop clicks one bar first, then records: set on the TEMPO page.
    count_first: bool,
    /// When SNAP last showed its value: presses while it shows change it.
    snap_shown: Option<Instant>,
    /// SHIFT + SNAP put SELECT on Swing on the TEMPO page, instead of on the tempo.
    swing_focus: bool,
    /// The scale and repeat speed NOTES and REPEAT come back on with.
    kept_scale: usize,
    kept_repeat: usize,
    /// The part of the chopped sound the CHOP page's Part knob last played.
    part_at: usize,
    /// Where a cut by hand goes on the CHOP page: roughly, and a little either side of that.
    cut_at: (f32, f32),
}

type Chopped = (
    (SoundId, u64, u64, usize, u32, u64),
    Arc<Vec<(usize, usize)>>,
);

impl App {
    /// Opens the project changed last, or starts one with the starter kit.
    pub fn new(home: &Path, remote: Option<Remote>, rate: u32, wake: &Wake) -> Self {
        let opened = store::latest(home).map(|folder| (store::load(&folder), folder));
        let (project, folder, message) = match opened {
            Some((Ok(project), folder)) => (project, folder, None),
            Some((Err(message), _)) => {
                let folder = store::free_name(home, "Beat", "");
                (fresh(&folder), folder, Some(message))
            }
            None => {
                let folder = store::free_name(home, "Beat", "");
                (fresh(&folder), folder, None)
            }
        };
        let mut app = Self {
            project,
            selection: Selection::default(),
            screen: Screen::Home,
            volume: 1.0,
            light: false,
            flashes: Vec::new(),
            changed: true,
            home: home.to_owned(),
            folder,
            wake: Arc::clone(wake),
            kit: Arc::new(Kit(Vec::new())),
            reveal: false,
            program: std::env::current_exe().unwrap_or_default(),
            touch_sounds: true,
            feel: true,
            bright: true,
            big_screen: false,
            gain: 0.5,
            touches: Touches::new(rate),
            splitting: None,
            take: None,
            pending: library::Pending::default(),
            sample_self: false,
            input_name: None,
            inputs: None,
            threshold: -40.0,
            take_bars: 0,
            master: Master::default(),
            turned: [None; 3],
            popup: None,
            solo: Default::default(),
            soloing: false,
            placing: None,
            placing_tab: None,
            copy: false,
            copy_from: 0,
            chords: 0,
            remote,
            rate,
            worker: Worker::new(wake),
            audio: HashMap::new(),
            reading: HashSet::new(),
            missing: HashSet::new(),
            export_choice: os::ExportChoice::default(),
            text: None,
            search: String::new(),
            shelf: os::Shelf::default(),
            samples: None,
            analysing: HashSet::new(),
            project_sheet: None,
            clips: HashMap::new(),
            asked: HashSet::new(),
            ready_now: None,
            last: HashMap::new(),
            outline: None,
            pad_waves: Default::default(),
            hint_on: None,
            preview_ticket: 0,
            past: Vec::new(),
            future: Vec::new(),
            past_what: Vec::new(),
            future_what: Vec::new(),
            beats_ask: None,
            beat_from: Screen::Home,
            copy_offer: None,
            erase_key: None,
            repeat_key: None,
            repeat_by_notes: false,
            sequence_flash: None,
            select_turned: None,
            last_edit: None,
            unsaved: None,
            save_failed: false,
            adding: (0, 0),
            adding_failed: 0,
            arrived: Vec::new(),
            kit_name: None,
            row: 0,
            shift: false,
            shift_held: false,
            shift_spent: false,
            pad_map_seen: false,
            mute: false,
            erase: false,
            clearing: false,
            clear_asked: None,
            levels: false,
            levels_of: LevelsOf::default(),
            help: None,
            pointer: None,
            zoomed: false,
            full: false,
            xy: false,
            xy_held: Vec::new(),
            xy_from: None,
            auto: false,
            // Off until asked for, as on any drum machine: lit means heard, PLAY or RECORD.
            click: false,
            bank: 0,
            repeat: None,
            latch: false,
            octave: 0,
            latched: Vec::new(),
            scale: None,
            root: 0,
            arp: Arp::Up,
            grid: PPQ / 4,
            parts: 0,
            sense: crate::media::chop::SENSE,
            marks: None,
            zoom: None,
            sample_tab: (None, None),
            snap: false,
            nudging: None,
            recording: Recording::Off,
            overdub: false,
            song: false,
            fresh: Vec::new(),
            held: HashMap::new(),
            sounding: HashMap::new(),
            replaced: std::collections::HashSet::new(),
            lost: Vec::new(),
            taps: Vec::new(),
            message: message.map(|message| (message, Instant::now())),
            message_about: std::cell::Cell::new(None),
            played: None,
            midi: None,
            midi_in: None,
            route: Arc::default(),
            already_played: false,
            link: midi::Link::default(),
            os: None,
            os_pointer: None,
            grid_from: 0,
            lit: HashMap::new(),
            os_from: 0.0,
            tempo_held: None,
            os_paint: None,
            os_stretch: None,
            os_grab: None,
            os_tapped: None,
            os_lane: 0,
            fx_pick: None,
            song_at: 0,
            os_notes: None,
            chopped: std::cell::RefCell::new(None),
            meters: Default::default(),
            record_pass: None,
            pass_ticks: None,
            pass_hits: 0,
            step_held: None,
            erase_held: None,
            browse: os::Browse::default(),
            typing_tempo: None,
            count_first: false,
            snap_shown: None,
            swing_focus: false,
            kept_scale: 0,
            kept_repeat: KEY_REPEAT,
            part_at: 0,
            cut_at: (0.5, 0.5),
        };
        app.sync();
        app.mix_from_project();
        app.look_for_missing();
        app
    }

    /// Sets the Whole Mix knobs to where this project left them.
    pub(super) fn mix_from_project(&mut self) {
        let mix = self.project.mix;
        (self.master.filter, self.master.echo, self.master.crunch) =
            (mix.filter, mix.echo, mix.crunch);
        self.send(Command::Master(self.master));
    }

    /// Frames between two echoes at this tempo.
    pub(super) fn echo_time(&self) -> usize {
        let beat = 60.0 / self.sequence().tempo * f64::from(self.rate);
        (beat * self.project.mix.echo_beats()) as usize
    }

    /// Picks how far apart the echoes are, for the shared echo, the Whole Mix echo and every pad's.
    pub(super) fn set_echo_time(&mut self, time: u8) {
        if self.project.mix.echo_time != time {
            self.project.mix.echo_time = time;
            self.touched();
            self.sync();
        }
    }

    /// The Whole Mix knobs were moved by hand: the project remembers where.
    pub(super) fn keep_mix(&mut self) {
        let mix = WholeMix {
            filter: self.master.filter,
            echo: self.master.echo,
            crunch: self.master.crunch,
            ..self.project.mix
        };
        if self.project.mix != mix {
            self.project.mix = mix;
            self.touched();
        }
    }

    // ---------- what is selected ----------

    pub fn sequence(&self) -> &Sequence {
        &self.project.sequences[self.selection.sequence]
    }

    /// The bank the pads show, 0 for A.
    pub fn bank(&self) -> usize {
        self.bank
    }

    fn pads(&self) -> &[Pad] {
        let TrackKind::Drum(program) = self.sequence().tracks[self.selection.track].kind;
        self.project
            .programs
            .get(&program)
            .map_or(&[], |program| &program.pads)
    }

    fn pad(&self) -> Option<&Pad> {
        self.selection.pad_of(&self.project)
    }

    pub fn playing(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|remote| remote.status.playing.load(Relaxed))
    }

    fn position(&self) -> u64 {
        self.remote
            .as_ref()
            .map_or(0, |remote| remote.status.position.load(Relaxed))
    }

    pub fn peaks(&self) -> [f32; 2] {
        self.remote
            .as_ref()
            .map_or([0.0; 2], |remote| remote.status.take_peaks())
    }

    /// Something is still sounding or showing that it did.
    pub fn busy(&self) -> bool {
        let sounding = self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.status.voices.load(Relaxed) > 0);
        let metering =
            self.os == Some(crate::screen::os::Tab::Mixer) && self.meters.borrow().moving();
        sounding
            || metering
            || self.playing()
            || !self.flashes.is_empty()
            || self.take.is_some()
            || self.monitoring()
            || self.exporting()
            || self.previewing()
            // A blinking light needs frames.
            || self.recording == Recording::Armed
            || self.copy
            || !self.latched.is_empty()
    }

    /// When to look again even if nothing happens.
    pub fn next_wake(&self) -> Option<Instant> {
        let message = self.message.as_ref().map(|(_, since)| *since + MESSAGE);
        let pass = self.record_pass.map(|(_, end)| end);
        let popup = self.popup.map(|(_, since)| since + pages::POPUP);
        let flash = self.sequence_flash.map(|since| since + FLASH);
        let held = self.next_tempo_step();
        self.unsaved
            .map(|since| since + SAVE_AFTER)
            .into_iter()
            .chain(message)
            .chain(popup)
            .chain(flash)
            .chain(pass)
            .chain(held)
            .min()
    }

    /// Names what the control under the pointer does, or nothing when it leaves.
    pub fn set_help(&mut self, help: Option<String>) {
        if self.help != help {
            self.help = help;
            self.changed = true;
        }
    }

    pub fn say(&mut self, words: impl Into<String>) {
        self.message = Some((words.into(), Instant::now()));
        self.message_about.set(None);
        self.changed = true;
    }

    /// What was just said, while it is still true of what the screen shows. A message is about
    /// the pad and the sequence that were selected when the screen first showed it: once another
    /// pad or sequence is picked, it would name the wrong one, so the page's own hint is back.
    pub(crate) fn said(&self) -> Option<&str> {
        let (words, _) = self.message.as_ref()?;
        let now = (self.selection.pad, self.selection.sequence);
        let about = self.message_about.get().unwrap_or(now);
        self.message_about.set(Some(about));
        // Only words that name that pad or sequence can name the wrong one: the rest stay.
        let names_pad = about.0 != now.0 && words.contains(&App::label_of(about.0));
        let names_sequence = about.1 != now.1
            && (self.project.sequences.get(about.1))
                .is_some_and(|one| words.contains(one.name.as_str()));
        (!names_pad && !names_sequence).then_some(words.as_str())
    }

    fn send(&mut self, command: Command) {
        // A letting go is still sent: twice does no harm, and the app may hold more notes.
        if self.already_played && matches!(command, Command::Hit { .. }) {
            return;
        }
        if let Some(remote) = &mut self.remote {
            remote.send(command);
        }
    }

    // ---------- changing things ----------

    /// Changes the project as one step of undo; quick changes of the same kind join up.
    fn edit(&mut self, what: &'static str, change: impl FnOnce(&mut Project, Selection)) {
        let before = self.project.clone();
        change(&mut self.project, self.selection);
        if self.project == before {
            return;
        }
        let now = Instant::now();
        // Only turns and drags join up: each press is its own step, and so is another pad.
        let here = self.selection;
        let same = !STEPWISE.contains(&what)
            && self.last_edit.is_some_and(|(last, on, at)| {
                last == what
                    && (on.pad, on.sequence, on.layer) == (here.pad, here.sequence, here.layer)
                    && now - at < ONE_EDIT
            });
        if !same {
            self.push_past(before, what);
        }
        self.last_edit = Some((what, here, now));
        self.future.clear();
        self.sync();
        self.clamp_row();
        self.unsaved = Some(now);
    }

    /// The project changed outside of an edit.
    fn touched(&mut self) {
        self.unsaved = Some(Instant::now());
        self.changed = true;
    }

    /// The five settings on the front: key sounds, trackpad, lights, screen, zoom.
    pub fn setting(&self, which: usize) -> bool {
        match which {
            0 => self.touch_sounds,
            1 => self.feel,
            2 => self.bright,
            3 => self.light,
            _ => self.big_screen,
        }
    }

    pub fn set_setting(&mut self, which: usize, on: bool) {
        match which {
            0 => self.touch_sounds = on,
            1 => self.feel = on,
            2 => self.bright = on,
            3 => self.light = on,
            _ => self.big_screen = on,
        }
        let (name, words) = SETTINGS[which.min(SETTINGS.len() - 1)];
        self.say(format!("{name}  {}", words[usize::from(on)]));
    }

    /// A connection on the back was pressed.
    pub fn port(&mut self, port: &str) {
        use cpal::traits::{DeviceTrait, HostTrait};
        let host = cpal::default_host();
        let name = |device: Option<cpal::Device>| {
            device
                .and_then(|device| device.description().ok())
                .map_or_else(|| "nothing".to_owned(), |about| about.name().to_owned())
        };
        let words = match port {
            "phones" | "out-l" | "out-r" => format!("OUT  {}", name(host.default_output_device())),
            "in-l" | "in-r" => format!("IN  {}", name(host.default_input_device())),
            "midi-in" | "midi-out" | "sync" => return self.midi_port(port),
            "usb" => {
                crate::platform::open(&self.folder);
                "Project folder opened".to_owned()
            }
            _ => return,
        };
        self.say(words);
    }

    /// A key, pad, knob or the body makes its small sound: with this much force (0 to 1),
    /// this far left (-1) or right (1) on the device. Silent with the sounds setting off.
    pub fn touch(&mut self, touch: Touch, force: f32, side: f32, tune: f32) {
        if self.touch_sounds {
            let clip = self.touches.get(touch, force, side, tune);
            self.send(Command::Touch(clip));
        }
    }

    fn edit_pad(&mut self, what: &'static str, change: impl FnOnce(&mut Pad)) {
        self.edit(what, |project, selection| {
            if let Some(pad) = selection.pad_mut(project) {
                change(pad);
            }
        });
    }

    fn edit_layer(&mut self, what: &'static str, change: impl Fn(&mut Layer)) {
        let layer = self.selection.layer;
        self.edit_pad(what, |pad| {
            if let Some(layer) = pad.layers.get_mut(layer) {
                change(layer);
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn sequence_mut_for_test(&mut self) -> &mut Sequence {
        &mut self.project.sequences[self.selection.sequence]
    }

    fn edit_sequence(&mut self, what: &'static str, change: impl FnOnce(&mut Sequence)) {
        self.edit(what, |project, selection| {
            change(&mut project.sequences[selection.sequence])
        });
    }

    /// Keeps the project as it was before an edit, and what the edit was, for UNDO.
    fn push_past(&mut self, before: Project, what: &'static str) {
        line_up(&self.past, &mut self.past_what);
        self.past.push(before);
        self.past_what.push(what);
        if self.past.len() > MOST_UNDO {
            self.past.remove(0);
            self.past_what.remove(0);
        }
    }

    /// UNDO, or REDO when not `back`: it says what it took back, and where.
    pub fn undo(&mut self, back: bool) {
        // While something waits for a pad, UNDO first stops the wait and takes nothing back.
        // A sound just brought in is what came last: UNDO takes it back, as it always did.
        if back
            && let Some(placing) = &self.placing
            && self.fresh_for(placing).is_none()
        {
            self.cancel_placing();
            return;
        }
        let old_pads = self.pads().to_vec();
        let old_sequences = self.project.sequences.clone();
        line_up(&self.past, &mut self.past_what);
        line_up(&self.future, &mut self.future_what);
        let (from, from_what, to, to_what) = if back {
            (
                &mut self.past,
                &mut self.past_what,
                &mut self.future,
                &mut self.future_what,
            )
        } else {
            (
                &mut self.future,
                &mut self.future_what,
                &mut self.past,
                &mut self.past_what,
            )
        };
        while from.last() == Some(&self.project) {
            from.pop();
            from_what.pop();
        }
        let Some(project) = from.pop() else {
            self.say(if back {
                "Nothing to undo"
            } else {
                "Nothing to redo"
            });
            return;
        };
        let what = from_what.pop().unwrap_or("change");
        // Undo is for edits; the Whole Mix knobs stay where they are.
        let mix = self.project.mix;
        to.push(std::mem::replace(&mut self.project, project));
        to_what.push(what);
        self.project.mix = mix;
        self.last_edit = None;
        // A sound waiting for its pad that the undo took away waits no more.
        if let Some(placing::Placing::Sound(id)) = &self.placing
            && !self.project.sounds.contains_key(id)
        {
            self.placing = None;
            self.pending.fresh = None;
        }
        let mut place = String::new();
        // What changed comes into view, so the undo is seen: its sequence, then its pad.
        // While it plays, what plays stays: the sequence is only named.
        if self.project.sequences.len() == old_sequences.len()
            && let Some(at) = (self.project.sequences.iter())
                .zip(&old_sequences)
                .position(|(new, old)| new != old)
            && at != self.selection.sequence
        {
            let name = &self.project.sequences[at].name;
            if self.playing() {
                place = format!(" in {name}, which is not the one playing");
            } else {
                place = format!(" in {name}, shown now");
                self.selection.sequence = at;
                if self.screen == Screen::Song {
                    self.row = self.sequence_row(at);
                }
            }
        }
        self.selection.sequence = self
            .selection
            .sequence
            .min(self.project.sequences.len() - 1);
        self.selection.track = self.selection.track.min(self.sequence().tracks.len() - 1);
        self.selection.layer = 0;
        if let Some(pad) = (self.pads().iter().zip(&old_pads)).position(|(new, old)| new != old) {
            self.select(pad);
            place = format!(" on pad {}", self.pad_name());
            // A sound that comes back onto its pad is named, so you hear what you got back.
            let sound = |pads: &[Pad]| {
                let layer = pads.get(pad)?.layers.first()?;
                self.project
                    .sounds
                    .get(&layer.sound)
                    .map(|one| one.name.clone())
            };
            if let Some(back) =
                sound(self.pads()).filter(|now| Some(now) != sound(&old_pads).as_ref())
            {
                place = format!(". {back} is back on {}", self.pad_name());
            }
        }
        self.sync();
        self.clamp_row();
        self.unsaved = Some(Instant::now());
        let done = if back { "Undone" } else { "Redone" };
        // A step says which one, and how it is now, when only one changed.
        let words = (what == "step")
            .then(|| self.undone_step(&old_sequences))
            .flatten()
            .unwrap_or_else(|| undo_words(what).into());
        self.say(format!("{done}: {words}{place}"));
        // A sound undone while it waited for its pad waits no more.
        if let Some(placing::Placing::Sound(id)) = self.placing
            && !self.project.sounds.contains_key(&id)
        {
            self.placing = None;
            self.pending.fresh = None;
        }
    }

    /// UNDO's words for one step put on or taken off: whose, which, and how it is now.
    fn undone_step(&self, old: &[Sequence]) -> Option<String> {
        let (new, old) = (self.project.sequences.iter().zip(old)).find(|(new, old)| new != old)?;
        let mut changed = Vec::new();
        for (now, was) in new.tracks.iter().zip(&old.tracks) {
            let (now, was) = (&now.events, &was.events);
            changed.extend(
                now.iter()
                    .filter(|one| !was.contains(one))
                    .map(|one| (one, true)),
            );
            changed.extend(
                was.iter()
                    .filter(|one| !now.contains(one))
                    .map(|one| (one, false)),
            );
        }
        let [(event, on)] = changed[..] else {
            return None;
        };
        let pad = usize::from(event.pad);
        let name = (self.pads().get(pad))
            .and_then(|pad| pad.layers.first())
            .and_then(|layer| self.project.sounds.get(&layer.sound))
            .map_or_else(|| Self::label_of(pad), |sound| sound.name.clone());
        let step = event.tick / (PPQ / 4) % 16 + 1;
        let now = if on { "on" } else { "off" };
        Some(format!("{name} step {step} is {now} again"))
    }

    /// Whether the work is kept, in a word: it saves by itself, and every screen says so.
    pub fn save_state(&self) -> &'static str {
        match (self.save_failed, self.unsaved) {
            (true, _) => "Not saved",
            (false, Some(_)) => "Saving",
            (false, None) => "Saved",
        }
    }

    pub fn save(&mut self) {
        self.unsaved = None;
        let saved = store::save(&self.folder, &self.project);
        self.save_failed = saved.is_err();
        if let Err(error) = saved {
            self.say(format!("Not saved: {error}"));
            // Still unsaved: try again in a while rather than wait for the next edit.
            self.unsaved = Some(Instant::now() + SAVE_RETRY);
        }
    }

    /// Gives the engine everything as it is now, preparing what is missing.
    fn sync(&mut self) {
        self.changed = true;
        let mut wanted = HashSet::new();
        let mut jobs = Vec::new();
        let mut kit: Vec<Option<KitPad>> = Vec::with_capacity(PADS + 2);
        // A pad's echo repeats as far apart as the shared one.
        let echo_time = (60.0 / self.sequence().tempo * self.project.mix.echo_beats()) as f32;
        for (index, pad) in self.pads().to_vec().iter().enumerate() {
            let mut layers = Vec::new();
            let inserts: Vec<Effect> = pad
                .inserts
                .iter()
                .map(|effect| match effect.kind {
                    EffectKind::Echo => Effect {
                        params: [echo_time, effect.params[1], effect.params[2]],
                        ..effect.clone()
                    },
                    _ => effect.clone(),
                })
                .collect();
            for (number, layer) in pad.layers.iter().enumerate() {
                let key = serde_json::to_string(&(layer, &inserts)).unwrap_or_default();
                if let Some(clip) = self.clips.get(&key) {
                    self.last.insert((index, number), Arc::clone(clip));
                } else if let Some(audio) = self.audio.get(&layer.sound) {
                    if self.ready_now == Some(index)
                        && audio.frames.len() <= audio.rate as usize * READY_NOW
                        && self.asked.insert(key.clone())
                    {
                        let clip = self
                            .worker
                            .clip_now(&key, audio, layer, &inserts, self.rate);
                        self.clips.insert(key.clone(), Arc::clone(&clip));
                        self.last.insert((index, number), clip);
                    } else if self.asked.insert(key.clone()) {
                        jobs.push(Job::Clip {
                            key: key.clone(),
                            audio: Arc::clone(audio),
                            layer: layer.clone(),
                            inserts: inserts.clone(),
                            rate: self.rate,
                        });
                    }
                } else if let Some(sound) = self.project.sounds.get(&layer.sound)
                    && self.reading.insert(layer.sound)
                {
                    let path = self.folder.join(&sound.file);
                    self.worker.send(Job::Read {
                        sound: layer.sound,
                        path,
                    });
                }
                wanted.insert(key);
                if let Some(clip) = self.last.get(&(index, number)) {
                    let clip = Arc::clone(clip);
                    layers.push(KitLayer {
                        clip,
                        velocity: layer.velocity,
                        gain: 1.0,
                    });
                }
            }
            if pad.layers.is_empty() {
                self.last.retain(|(at, _), _| *at != index);
            }
            kit.push((!layers.is_empty()).then_some(KitPad {
                layers,
                pick: pad.pick,
                mode: pad.mode,
                choke: pad.choke,
                snap: pad.snap,
                ring: pad.ring,
                dynamics: pad.dynamics,
                level: if pad.mute || (!self.solo.is_empty() && !self.solo.contains(&index)) {
                    0.0
                } else {
                    pad.level
                },
                pan: pad.pan,
                send: pad.send,
            }));
        }
        kit.extend([false, true].map(|accent| {
            let clip = Arc::new(Clip::new(kit::click(accent)));
            let layers = vec![KitLayer {
                clip,
                velocity: (1, 127),
                gain: 1.0,
            }];
            Some(KitPad {
                layers,
                level: 0.5,
                ..KitPad::default()
            })
        }));
        self.clips.retain(|key, _| wanted.contains(key));
        self.asked.retain(|key| wanted.contains(key));
        self.ready_now = None;
        self.worker.want(wanted);
        jobs.into_iter().for_each(|job| self.worker.send(job));
        self.kit = Arc::new(Kit(kit));
        self.send(Command::Kit(Arc::clone(&self.kit)));
        self.send_pattern();
    }

    fn send_pattern(&mut self) {
        let clock = self.clock();
        self.fresh.retain(|(_, after)| *after > clock);
        let song = if self.song {
            pattern::song(&self.project, self.rate)
        } else {
            None
        };
        let pattern = song.unwrap_or_else(|| {
            let click = self.clicking();
            pattern::sequence(
                &self.project,
                self.sequence(),
                self.rate,
                click,
                &self.fresh,
            )
        });
        self.send(Command::Pattern(Arc::new(pattern)));
        let per_tick = pattern::frames_per_tick(self.sequence(), self.rate);
        let every = self
            .repeat
            .map_or(0.0, |repeat| f64::from(REPEATS[repeat].1) * per_tick);
        self.send(Command::Repeat(crate::audio::engine::Repeat {
            every,
            pair: f64::from(PPQ / 2) * per_tick,
            swing: self.sequence().swing,
        }));
        self.send(Command::Arp(self.arpeggio()));
        let echo = self.echo_time();
        self.send(Command::EchoTime(echo));
        if self.master.delay != echo {
            self.master.delay = echo;
            self.send(Command::Master(self.master));
        }
    }

    /// With Notes and Repeat both on, held notes play one after another.
    fn arpeggio(&self) -> Arp {
        if self.scale.is_some() && self.repeat.is_some() {
            self.arp
        } else {
            Arp::Off
        }
    }

    // ---------- every moment ----------

    /// Takes in finished work and what was played.
    /// Listens to the MIDI pads, keyboards and clocks plugged in, and opens MIDI OUT.
    pub fn listen_midi(&mut self) {
        let wake = Arc::clone(&self.wake);
        let lane = self
            .remote
            .as_mut()
            .and_then(Remote::fast_lane)
            .map(|hits| crate::audio::midi::Lane {
                hits,
                route: Arc::clone(&self.route),
            });
        self.midi_in = crate::audio::midi::Midi::open(move || wake(), lane);
        self.midi = self.midi_in.as_ref().map(|midi| midi.names.join(", "));
        self.open_midi_out();
    }

    /// While the beat plays, STEPS shows the bar that is playing, on the same step, unless
    /// SELECT was just turned or a step is held: then the hand leads.
    fn follow_steps(&mut self) {
        let left_alone = self
            .select_turned
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(2));
        if self.screen != Screen::Steps
            || self.os.is_some()
            || !self.playing()
            || self.step_held.is_some()
            || !left_alone
        {
            return;
        }
        let (per, count) = (self.bar_steps(), self.step_levels().len());
        if count <= per {
            return;
        }
        let at = (self.step_now() % count) / per * per + self.row % per;
        if at != self.row && at < count {
            self.row = at;
            self.changed = true;
        }
    }

    pub fn tick(&mut self) {
        // Typing a BPM only shows on the touch screen and the Tempo page; leaving both ends it.
        if self.typing_tempo.is_some() && self.os.is_none() && self.screen != Screen::Tempo {
            self.typing_tempo = None;
            self.changed = true;
        }
        // SELECT is on Swing only while the TEMPO page stays up.
        if self.screen != Screen::Tempo {
            self.swing_focus = false;
        }
        self.follow_midi();
        self.follow_tempo_hold();
        self.follow_steps();
        while let Some(done) = self.worker.next() {
            match done {
                Done::Clip(key, clip) => {
                    self.clips.insert(key, clip);
                }
                Done::Preview(ticket, clip) => {
                    if ticket == self.preview_ticket {
                        self.send(Command::Preview(clip));
                    }
                }
                Done::Heard(path, Ok(audio)) => self.shelf_heard(path, audio),
                Done::Heard(_, Err(message)) => self.say(message),
                Done::Read(sound, Ok(audio)) => {
                    self.audio.insert(sound, audio);
                    self.sound_read(sound);
                }
                Done::Analysed(sound, bpm, key) => self.analysed(sound, bpm, key),
                Done::Imported(result) => self.imported(result),
                Done::Exported(result) => self.exported(result),
                Done::Read(sound, Err(message)) => {
                    // Not there, or not readable: either way it has to be found again.
                    if self.missing.insert(sound) {
                        self.say(format!("{message}. Find it in SOUNDS"));
                    }
                }
                Done::Added(to, result) => self.added(to, result),
            }
            self.sync();
        }
        self.follow_audition();
        self.follow_split();
        self.follow_take();
        self.follow_moves();
        self.follow_pass();
        self.follow_erase();
        let mut recorded = false;
        while let Some(report) = self.remote.as_mut().and_then(Remote::report) {
            self.send_midi(&report);
            recorded |= self.played(report);
        }
        // Frees what the engine handed back, even while nothing is sent to it.
        if let Some(remote) = &mut self.remote {
            remote.clean();
        }
        if recorded {
            self.send_pattern();
            self.unsaved = Some(Instant::now());
            self.changed = true;
        }
        if self
            .popup
            .is_some_and(|(_, since)| since.elapsed() >= pages::POPUP)
        {
            self.popup = None;
            self.changed = true;
        }
        if self
            .sequence_flash
            .is_some_and(|since| since.elapsed() >= FLASH)
        {
            self.sequence_flash = None;
            self.changed = true;
        }
        if self
            .message
            .as_ref()
            .is_some_and(|(_, since)| since.elapsed() >= MESSAGE)
        {
            self.message = None;
            self.changed = true;
        }
        if self
            .unsaved
            .is_some_and(|since| since.elapsed() >= SAVE_AFTER)
        {
            self.save();
        }
    }

    /// Notes a hit for the lights and, while recording, writes it down.
    fn played(&mut self, report: Report) -> bool {
        let per_tick = pattern::frames_per_tick(self.sequence(), self.rate);
        match report {
            Report::Hit {
                pad,
                velocity,
                tune,
                live,
                position,
                clock,
                shape,
            } => {
                let index = usize::from(pad);
                self.flashes.push((index, f32::from(velocity) / 127.0));
                self.lit
                    .insert(index, (Instant::now(), f32::from(velocity) / 127.0));
                if index == self.selection.pad {
                    self.played = Some((index, Instant::now()));
                }
                let writing = (self.recording == Recording::On
                    || self.overdub && self.recording == Recording::Off)
                    && !self.counting_in();
                if !live || !writing || self.song || !self.playing() && clock > 0 {
                    return false;
                }
                let ticks = self.sequence().ticks();
                // You play along with what you hear, and that left the speakers a little
                // after the engine made it: the hit belongs that much earlier.
                let length = (f64::from(ticks) * per_tick) as u64;
                let late = self
                    .remote
                    .as_ref()
                    .map_or(0, |remote| u64::from(remote.status.latency.load(Relaxed)));
                let position = (position + length - late % length.max(1)) % length.max(1);
                // Swing is added again when it plays, so the hit is kept where it sits unswung.
                let played = pattern::unswung(position as f64 / per_tick, self.sequence().swing)
                    .round() as u32;
                let event = Event {
                    tick: pattern::quantize(played, self.grid, ticks),
                    pad,
                    velocity,
                    tune,
                    length: PPQ / 4,
                    chance: 100,
                    ratchet: 1,
                    shape,
                };
                let half = (f64::from(ticks) * per_tick / 2.0) as u64;
                self.fresh.push((event, clock + half));
                self.sounding.insert(pad, (event.tick, clock));
                // Recording, not overdubbing, plays a pad over: its old hits make way.
                let fresh_pad = self.recording == Recording::On && self.replaced.insert(pad);
                // Said once, the first time a pad played over had hits to lose.
                let had = self.sequence().tracks[self.selection.track]
                    .events
                    .iter()
                    .any(|old| old.pad == pad);
                if fresh_pad && had {
                    let name = self
                        .pads()
                        .get(index)
                        .and_then(|one| self.project.pad_name(one))
                        .unwrap_or_else(|| format!("Pad {}", index + 1));
                    self.say(format!("{name}'s old hits make way. UNDO brings them back"));
                }
                let track = &mut self.project.sequences[self.selection.sequence].tracks
                    [self.selection.track];
                let before = track.events.len();
                if fresh_pad {
                    track.events.retain(|old| old.pad != pad);
                }
                let lost = before - track.events.len();
                track.events.retain(|old| {
                    (old.tick, old.pad, old.tune) != (event.tick, event.pad, event.tune)
                });
                track.events.push(event);
                if lost > 0 {
                    self.lost.push((pad, lost));
                }
                self.pass_hits += 1;
                true
            }
            Report::Release { pad, clock, .. } => {
                let Some((tick, since)) = self.sounding.remove(&pad) else {
                    return false;
                };
                let held = (clock.saturating_sub(since) as f64 / per_tick) as u32;
                let track = &mut self.project.sequences[self.selection.sequence].tracks
                    [self.selection.track];
                for event in &mut track.events {
                    if event.pad == pad && event.tick == tick {
                        event.length = held.max(PPQ / 16);
                    }
                }
                true
            }
        }
    }

    /// Where the sequence is, in ticks.
    fn now_tick(&self) -> u32 {
        let per_tick = pattern::frames_per_tick(self.sequence(), self.rate);
        (self.position() as f64 / per_tick) as u32 % self.sequence().ticks().max(1)
    }

    /// A master knob was turned: while recording it is written down, with Erase on
    /// its moves are cleared.
    fn turned_master(&mut self, knob: usize, value: f32) {
        let recent = self.turned[knob].filter(|(_, at)| at.elapsed() < HOLD);
        let writing = self.auto
            && (self.recording == Recording::On || self.overdub)
            && self.playing()
            && !self.song;
        if self.erase {
            self.edit_sequence("moves", |one| {
                one.moves.retain(|old| usize::from(old.knob) != knob)
            });
            self.say(format!("{} moves erased", KNOBS[knob]));
        } else if writing {
            let now = self.now_tick();
            let from = recent.map_or(now, |(tick, _)| tick);
            // Everything the knob passed over is replaced.
            let passed = |tick: u32| {
                tick == now
                    || if from <= now {
                        tick > from && tick <= now
                    } else {
                        tick > from || tick <= now
                    }
            };
            let moves = &mut self.project.sequences[self.selection.sequence].moves;
            moves.retain(|old| usize::from(old.knob) != knob || !passed(old.tick));
            moves.push(Move {
                tick: now,
                knob: knob as u8,
                value,
            });
            moves.sort_by_key(|one| (one.tick, one.knob));
            self.unsaved = Some(Instant::now());
            if recent.is_none() {
                self.say(format!("Recording {} moves", KNOBS[knob]));
            }
        }
        self.turned[knob] = Some((self.now_tick(), Instant::now()));
    }

    /// Plays recorded knob moves back, unless a hand is on the knob.
    fn follow_moves(&mut self) {
        if !self.playing() {
            return;
        }
        // In a song, the moves of whichever sequence it has got to.
        let (sequence, now) = if self.song {
            match pattern::song_place(&self.project, self.rate, self.position()) {
                Some(place) => place,
                None => return,
            }
        } else {
            (self.selection.sequence, self.now_tick())
        };
        let moves = &self.project.sequences[sequence].moves;
        if moves.is_empty() {
            return;
        }
        let mut master = self.master;
        for (knob, turned) in self.turned.iter().enumerate() {
            if turned.is_some_and(|(_, at)| at.elapsed() < HOLD) {
                continue;
            }
            let mine = || {
                moves
                    .iter()
                    .filter(move |one| usize::from(one.knob) == knob)
            };
            // Before the first move of the loop, the last one still holds.
            let Some(value) = mine()
                .take_while(|one| one.tick <= now)
                .last()
                .or_else(|| mine().next_back())
                .map(|one| one.value)
            else {
                continue;
            };
            match knob {
                0 => master.filter = value,
                1 => master.echo = value,
                _ => master.crunch = value,
            }
        }
        if master != self.master {
            self.master = master;
            self.send(Command::Master(master));
            self.changed = true;
        }
    }

    // ---------- sounds ----------

    pub fn add_file(&mut self, path: PathBuf) {
        self.add_files(vec![path]);
    }

    /// Brings in files and whole folders. One file waits for its pad; up to sixteen go on empty
    /// pads as a kit; more only into Sounds, so a sample pack never fills the pads.
    pub fn add_files(&mut self, paths: Vec<PathBuf>) {
        let name = |path: &PathBuf| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let found = files::gather(&paths);
        if found.is_empty() {
            let zip = paths.iter().find(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
            });
            return self.say(match (zip, paths.first()) {
                (Some(zip), _) => format!(
                    "Open {} in the {} first, then drop its folder here",
                    name(zip),
                    crate::platform::FILE_MANAGER
                ),
                (None, Some(path)) if path.is_dir() => format!("No sounds in {}", name(path)),
                (None, Some(path)) => format!("{} is not a sound file", name(path)),
                (None, None) => return,
            });
        }
        let to = if found.len() == 1 && self.adding.1 == 0 {
            Goes::Pad
        } else {
            Goes::Sounds
        };
        if to == Goes::Pad {
            self.say(format!("Adding {}", name(&found[0])));
        } else {
            if self.adding.1 == 0 {
                self.kit_name = match paths.as_slice() {
                    [folder] if folder.is_dir() => Some(name(folder)),
                    _ => None,
                };
            } else {
                // A second drop while the first comes in: they come in together, unnamed.
                self.kit_name = None;
            }
            self.adding.1 += found.len();
            self.say(format!("Adding {} sounds", self.adding.1 - self.adding.0));
        }
        for path in found {
            self.worker.send(Job::Add {
                path,
                folder: self.folder.clone(),
                to,
            });
        }
    }

    pub fn select(&mut self, pad: usize) {
        self.selection.pad = pad;
        self.selection.layer = 0;
        self.bank = pad / PADS_PER_BANK;
        self.changed = true;
    }

    // ---------- pads ----------

    /// Adds a pad to the ones soloed, or takes it out.
    pub(super) fn toggle_solo(&mut self, pad: usize) {
        if !self.solo.remove(&pad) {
            self.solo.insert(pad);
        }
    }

    /// MUTE just changed a pad: says which, and how many are muted now.
    fn say_muted(&mut self, index: usize) {
        let muted = self.pads().iter().filter(|pad| pad.mute).count();
        let now = if self.pads()[index].mute {
            "muted"
        } else {
            "plays again"
        };
        self.say(format!("{} {now} ({muted} muted)", self.name()));
    }

    /// Every muted pad plays again: one press, one step of UNDO. MUTE goes off, as its work
    /// is done.
    fn unmute_all(&mut self) {
        let TrackKind::Drum(program) = self.sequence().tracks[self.selection.track].kind;
        self.edit("unmute", |project, _| {
            if let Some(program) = project.programs.get_mut(&program) {
                for pad in &mut program.pads {
                    pad.mute = false;
                }
            }
        });
        self.mute = false;
        self.say("All pads play again. Mute is off");
    }

    /// Presses one of the device's sixteen pads: what it does is what `pad_role` says, the same
    /// answer the pad lights and the banner give.
    pub fn press_pad(&mut self, pad: usize, velocity: u8) {
        self.spend_shift();
        if self.erase
            && let Some(used) = &mut self.erase_key
        {
            *used = true;
        }
        if self.repeat.is_some()
            && let Some(used) = &mut self.repeat_key
        {
            *used = true;
        }
        let index = self.bank * PADS_PER_BANK + pad;
        self.changed = true;
        match self.pad_role() {
            PadRole::Place => self.place_on(index),
            // SOUNDS: the pad pressed takes the sound turned to, in place of what was there, and
            // plays it. The pad that plays only that sound already just plays.
            PadRole::Put(id) if !self.plays_only(index, id) => {
                self.put(placing::Placing::Sound(id), index);
                self.hear_placed(index);
            }
            PadRole::Bring(at) => self.bring_in_to(at, index),
            PadRole::Part => self.hear_part_pad(pad),
            PadRole::Copy { from } => self.copy_to(from, index),
            PadRole::Solo => {
                self.toggle_solo(index);
                self.select(index);
                self.sync();
            }
            PadRole::Mute => {
                self.select(index);
                self.edit_pad("mute", |pad| pad.mute = !pad.mute);
                self.say_muted(index);
            }
            PadRole::Clear => self.clear_or_ask(index),
            PadRole::EraseStep => self.erase_step(pad),
            PadRole::Erase if self.playing() && !self.song => self.hold_erase(index),
            PadRole::Erase => self.erase_pad(index),
            PadRole::Fx => self.hold_xy(pad),
            PadRole::Steps => self.press_step(pad, velocity),
            // NOTES or 16 LEVELS with SHIFT: this pad's sound is the one they play now.
            PadRole::Pick => {
                self.select(index);
                let what = if self.scale.is_some() {
                    "Notes now play"
                } else {
                    "Soft to hard now plays"
                };
                self.say(format!("{what} {}", self.name()));
            }
            PadRole::Notes(_) | PadRole::Levels | PadRole::Put(_) | PadRole::Play => {
                self.play_pad(pad, index, velocity);
            }
        }
        // A tapped SHIFT works once, as it does with the keys.
        self.shift &= self.shift_held;
    }

    /// Pad `index` plays sound `id` and nothing else.
    fn plays_only(&self, index: usize, id: SoundId) -> bool {
        self.pads()
            .get(index)
            .is_some_and(|pad| pad.layers.len() == 1 && pad.layers[0].sound == id)
    }

    fn play_pad(&mut self, pad: usize, index: usize, velocity: u8) {
        let mut notes_too: &[usize] = &[];
        let mut shape = Shape::default();
        let (index, velocity, tune) = match self.scale {
            Some(scale) => {
                notes_too = CHORDS[self.chords].1;
                (self.selection.pad, velocity, self.pad_note(scale, pad))
            }
            None if self.levels => {
                let ((velocity, tune, level_shape), _, _) = self.levels_of.play(pad, velocity);
                shape = level_shape;
                (self.selection.pad, velocity, tune)
            }
            None => {
                self.select(index);
                (index, velocity, 0)
            }
        };
        let velocity = if self.full { 127 } else { velocity };
        self.start_armed();
        if self
            .pads()
            .get(index)
            .is_some_and(|pad| pad.layers.is_empty())
        {
            self.say("This pad is empty. SOUNDS puts one on it");
        }
        let mut tunes = vec![tune];
        tunes.extend(
            notes_too
                .iter()
                .map(|step| self.pad_note(self.scale.unwrap_or(0), pad + step)),
        );
        // Pressed again while it keeps repeating: it stops.
        if self.latch && self.latched.contains(&(index, tune)) {
            for tune in tunes {
                self.latched.retain(|one| *one != (index, tune));
                self.send(Command::Release {
                    pad: index as u8,
                    tune,
                });
            }
            return;
        }
        for &tune in &tunes {
            if !shape.is_plain() {
                self.send(Command::Shape(shape));
            }
            self.send(Command::Hit {
                pad: index as u8,
                velocity,
                tune,
            });
        }
        self.held.insert(pad, (index, tunes));
    }

    /// The note a pad plays with Notes on: its step of the scale, moved by the octave.
    pub(crate) fn pad_note(&self, scale: usize, step: usize) -> i8 {
        note(scale, self.root, step as isize - MIDDLE_PAD as isize) + 12 * self.octave
    }

    /// Armed, the first thing played starts the recording, and it plays.
    /// Only the pads played over lose their old hits; the rest of the beat stays.
    fn start_armed(&mut self) {
        if self.recording == Recording::Armed {
            // An armed overdub has no pass: it adds until OVERDUB or STOP.
            if self.overdub {
                self.recording = Recording::Off;
            } else {
                self.recording = Recording::On;
                self.start_pass();
            }
            self.past_record();
            self.send(Command::Play);
        }
    }

    /// Plays the selected pad at a pitch, as a key of the piano roll; `key` names it for letting go.
    pub(super) fn play_tune(&mut self, key: usize, tune: i8, velocity: u8) {
        self.start_armed();
        let index = self.selection.pad;
        self.send(Command::Hit {
            pad: index as u8,
            velocity,
            tune,
        });
        self.held.insert(key, (index, vec![tune]));
    }

    pub fn release_pad(&mut self, pad: usize) {
        if self.step_held.is_some_and(|(held, ..)| held == pad) {
            self.let_go_step();
        }
        if self
            .erase_held
            .is_some_and(|(held, ..)| held % PADS_PER_BANK == pad)
        {
            self.end_erase_hold();
        }
        if let Some(at) = self.xy_held.iter().position(|held| *held == pad) {
            self.xy_held.remove(at);
            match self.xy_held.last() {
                Some(&last) => self.apply_xy(last),
                None => self.end_xy(),
            }
            return;
        }
        if let Some((index, tunes)) = self.held.remove(&pad) {
            for tune in tunes {
                if self.latch && self.repeat.is_some() {
                    if !self.latched.contains(&(index, tune)) {
                        self.latched.push((index, tune));
                    }
                    continue;
                }
                self.send(Command::Release {
                    pad: index as u8,
                    tune,
                });
            }
        }
    }

    /// Turns the latch on or off; off, every note it kept repeating stops.
    fn set_latch(&mut self, on: bool) {
        if on && self.repeat.is_none() {
            self.repeat = Some(self.kept_repeat);
            self.send_pattern();
        }
        self.latch = on;
        if !on {
            for (index, tune) in std::mem::take(&mut self.latched) {
                self.send(Command::Release {
                    pad: index as u8,
                    tune,
                });
            }
        }
        self.changed = true;
    }

    /// A pad held as an XY pad: across sets the filter, from dark to thin; up sets the echo.
    fn hold_xy(&mut self, pad: usize) {
        if self.xy_held.is_empty() {
            self.xy_from = Some(self.master);
        }
        self.xy_held.retain(|held| *held != pad);
        self.xy_held.push(pad);
        self.apply_xy(pad);
    }

    fn apply_xy(&mut self, pad: usize) {
        const FILTER: [f32; 4] = [0.12, 0.32, 0.68, 0.88];
        const ECHO: [f32; 4] = [0.15, 0.35, 0.55, 0.75];
        self.set_master(FILTER[pad % 4], ECHO[pad / 4]);
    }

    /// Lets go of the XY pad: the filter and echo go back to where they were.
    fn end_xy(&mut self) {
        self.xy_held.clear();
        if let Some(from) = self.xy_from.take() {
            self.set_master(from.filter, from.echo);
        }
    }

    fn set_master(&mut self, filter: f32, echo: f32) {
        (self.master.filter, self.master.echo) = (filter, echo);
        self.send(Command::Master(self.master));
        self.keep_mix();
        self.turned_master(0, filter);
        self.turned_master(1, echo);
        self.changed = true;
    }

    /// Makes another sequence the one that plays and is edited.
    fn pick_sequence(&mut self, index: usize) {
        self.sequence_flash = Some(Instant::now());
        self.selection.sequence = index;
        self.selection.track = 0;
        if self.screen == Screen::Song {
            self.row = self.sequence_row(index);
        }
        self.sync();
        self.clamp_row();
        self.send_pattern();
        self.say(format!(
            "{} of {}: {}",
            index + 1,
            self.project.sequences.len(),
            self.sequence().name
        ));
    }

    /// Puts everything about pad `from` on another one, and says what was there before.
    fn copy_to(&mut self, from: usize, index: usize) {
        if index == from {
            self.say("That is the pad being copied: press another one");
            return;
        }
        self.copy = false;
        let Some(pad) = self.pads().get(from).cloned() else {
            return;
        };
        let name = self.sound_on(from).unwrap_or_default();
        let was = self.sound_on(index);
        self.select(index);
        self.edit_pad("copy", |old| *old = pad);
        self.last_edit = None;
        let to = Self::label_of(index);
        self.say(match was {
            Some(was) => format!("{name} copied to {to}. {was} was there: UNDO brings it back"),
            None => format!("{name} copied to {to}"),
        });
    }

    /// ERASE, then a pad: its hits leave this sequence. Its sound stays.
    fn erase_pad(&mut self, index: usize) {
        self.select(index);
        if !self.has_hits(index) {
            self.say(format!("{} has no hits to erase", Self::label_of(index)));
            return;
        }
        let hits: usize = (self.sequence().tracks.iter())
            .map(|track| {
                let on_pad = |event: &&Event| usize::from(event.pad) == index;
                track.events.iter().filter(on_pad).count()
            })
            .sum();
        self.edit_sequence("erase", |sequence| {
            for track in &mut sequence.tracks {
                track.events.retain(|event| usize::from(event.pad) != index);
            }
        });
        let whose = self
            .sound_on(index)
            .map(|name| format!("{name}'s "))
            .unwrap_or_default();
        let hits = if hits == 1 {
            "1 hit".to_owned()
        } else {
            format!("{hits} hits")
        };
        self.say(format!(
            "Erased {whose}{hits} on {}. UNDO brings them back",
            Self::label_of(index)
        ));
    }

    /// ERASE, then a pad held while it plays: only the hits that pass under the playhead
    /// while it is held go, as on an MPC. The hit just heard goes too.
    fn hold_erase(&mut self, index: usize) {
        self.select(index);
        let ticks = self.sequence().ticks().max(1);
        let from = (self.now_tick() + ticks - (PPQ / 8).min(ticks)) % ticks;
        self.erase_held = Some((index, from, 0));
        self.say(format!(
            "Erasing {} as it passes. Let go to stop",
            self.sound_on(index)
                .unwrap_or_else(|| Self::label_of(index))
        ));
        self.follow_erase();
    }

    /// While a pad is held in ERASE: the hits the playhead went past since it last looked go.
    fn follow_erase(&mut self) {
        let Some((index, from, erased)) = self.erase_held else {
            return;
        };
        if !self.playing() {
            return;
        }
        let ticks = self.sequence().ticks().max(1);
        let to = self.now_tick();
        // From just after where it was to where it is now, round the end of the loop too.
        let passed = move |tick: u32| {
            let tick = tick % ticks;
            if from <= to {
                tick > from && tick <= to
            } else {
                tick > from || tick <= to
            }
        };
        let pad = index as u8;
        self.erase_held = Some((index, to, erased));
        let tracks = &self.sequence().tracks;
        let hits = |event: &Event| event.pad == pad && passed(event.tick);
        if !tracks.iter().any(|track| track.events.iter().any(hits)) {
            return;
        }
        // The first hit to go keeps the beat as it was, so one UNDO brings the hold back.
        if erased == 0 {
            self.push_past(self.project.clone(), "erase");
            self.future.clear();
            self.last_edit = None;
        }
        let mut gone = 0;
        for track in &mut self.project.sequences[self.selection.sequence].tracks {
            let before = track.events.len();
            track
                .events
                .retain(|event| event.pad != pad || !passed(event.tick));
            gone += before - track.events.len();
        }
        self.erase_held = Some((index, to, erased + gone));
        self.send_pattern();
        self.touched();
    }

    /// The pad held in ERASE is let go: it says how many hits went.
    fn end_erase_hold(&mut self) {
        self.follow_erase();
        let Some((index, _, erased)) = self.erase_held.take() else {
            return;
        };
        let name = self
            .sound_on(index)
            .unwrap_or_else(|| Self::label_of(index));
        self.say(match erased {
            0 => format!("No {name} hits passed while held. Hold it longer"),
            1 => format!("Erased 1 {name} hit. UNDO brings it back"),
            erased => format!("Erased {erased} {name} hits. UNDO brings them back"),
        });
    }

    /// CLEAR PAD, then a pad, or the touch screen's Clear pad: its sound comes off, its hits
    /// stay. Like COPY, the mode is done after one pad.
    pub(super) fn clear_pad(&mut self, index: usize) {
        self.select(index);
        let Some(name) = self.sound_on(index) else {
            self.say(format!("{} is empty already", Self::label_of(index)));
            return;
        };
        if self.clearing {
            (self.erase, self.clearing) = (false, false);
        }
        self.edit_pad("erase", |pad| *pad = Pad::default());
        self.say(format!(
            "{name} is off {}. Its hits stay. UNDO brings it back",
            Self::label_of(index)
        ));
    }

    /// CLEAR PAD or ERASE + SHIFT, then a pad: a sound never comes off in one press. The first
    /// asks, a second press on the same pad soon after takes it off.
    fn clear_or_ask(&mut self, index: usize) {
        if self.clear_asked() == Some(index) {
            self.clear_asked = None;
            self.clear_pad(index);
            return;
        }
        self.select(index);
        let Some(name) = self.sound_on(index) else {
            self.clear_asked = None;
            self.say(format!("{} is empty already", Self::label_of(index)));
            return;
        };
        self.clear_asked = Some((index, Instant::now()));
        self.say(format!(
            "Press again to remove {name} from pad {}",
            Self::label_of(index)
        ));
    }

    /// The pad pressed once to take its sound off, while it waits for the second press.
    pub(crate) fn clear_asked(&self) -> Option<usize> {
        self.clear_asked
            .filter(|(_, when)| self.erase && when.elapsed() < CLEAR_WAIT)
            .map(|(pad, _)| pad)
    }

    /// ERASE on STEPS, then a step pad: that step's hit goes, as the pads show it.
    fn erase_step(&mut self, pad: usize) {
        let per = self.bar_steps();
        if pad >= per {
            return;
        }
        self.row = self.row / per * per + pad;
        if self.step().is_some() {
            self.toggle_step(100);
            self.say(format!("Step {} cleared", self.row + 1));
        } else {
            self.say(format!("Step {} has no hit", self.row + 1));
        }
    }

    /// BANK, on the device or the touch screen: the pads show another bank. With Notes or
    /// 16 Levels on, they keep playing the sound they had: SHIFT + a pad picks another.
    pub(super) fn show_bank(&mut self, bank: usize) {
        let bank = bank % 8;
        if self.scale.is_some() || self.levels {
            self.bank = bank;
            self.say(format!(
                "Bank {}: the pads still play {}. SHIFT + a pad picks another sound",
                char::from(b'A' + bank as u8),
                self.name()
            ));
        } else {
            self.select(bank * PADS_PER_BANK + self.selection.pad % PADS_PER_BANK);
            if self.screen == Screen::Steps {
                // On STEPS the steps change pad with the bank: it says whose they are now.
                self.say(format!(
                    "{}. Steps now for {}",
                    self.bank_words(bank),
                    self.pad_name()
                ));
            } else {
                self.say(self.bank_words(bank));
            }
        }
    }

    /// The bank BANK goes to, or SHIFT + BANK when `back`: the banks with sounds, and one empty
    /// bank after the last of them so there is always room for more, around and around. While a
    /// sound waits for its pad, any bank.
    pub(super) fn next_bank(&self, back: bool) -> usize {
        let step = if back { 7 } else { 1 };
        if self.placing.is_some() {
            return (self.bank + step) % 8;
        }
        let pads = self.pads();
        let used = |bank: usize| {
            (pads.iter().skip(bank * PADS_PER_BANK).take(PADS_PER_BANK))
                .any(|pad| !pad.layers.is_empty())
        };
        let room = (0..8)
            .rev()
            .find(|&bank| used(bank))
            .map_or(0, |last| (last + 1).min(7));
        let shown = |bank: usize| used(bank) || bank == room;
        (1..=8)
            .map(|turn| (self.bank + step * turn) % 8)
            .find(|&bank| shown(bank))
            .unwrap_or(self.bank)
    }

    /// What a bank holds, short, for the hint line: "Bank B: Soul Loop 90bpm 1-8, Kick on 9", or
    /// "Bank D is empty".
    fn bank_words(&self, bank: usize) -> String {
        let letter = char::from(b'A' + bank as u8);
        let from = bank * PADS_PER_BANK;
        let pads = self.pads();
        // Pads in a row with the same sound, as one: chop slices read as one sound.
        let mut runs: Vec<(SoundId, usize, usize)> = Vec::new();
        for (at, pad) in pads.iter().enumerate().skip(from).take(PADS_PER_BANK) {
            let Some(layer) = pad.layers.first() else {
                continue;
            };
            let number = at - from + 1;
            match runs.last_mut() {
                Some((sound, _, last)) if *sound == layer.sound && *last + 1 == number => {
                    *last = number;
                }
                _ => runs.push((layer.sound, number, number)),
            }
        }
        if runs.is_empty() {
            return format!("Bank {letter} is empty");
        }
        let named: Vec<String> = runs
            .iter()
            .map(|&(sound, first, last)| {
                let name = self
                    .project
                    .sounds
                    .get(&sound)
                    .map_or("Sound", |sound| sound.name.as_str());
                if first == last {
                    format!("{name} on {first}")
                } else {
                    format!("{name} {first}-{last}")
                }
            })
            .collect();
        let used: usize = runs.iter().map(|(_, first, last)| last - first + 1).sum();
        let sounds = if used == 1 {
            "1 sound".to_owned()
        } else {
            format!("{used} sounds")
        };
        // As many names as the hint line holds whole.
        (1..=named.len())
            .rev()
            .map(|shown| {
                let more = if shown < named.len() { " …" } else { "" };
                format!("Bank {letter}: {}{more}", named[..shown].join(", "))
            })
            .find(|words| crate::screen::fits_said(words))
            .unwrap_or_else(|| format!("Bank {letter}: {sounds}"))
    }

    /// Sixteenths in one bar: the pads show one bar at a time.
    pub fn bar_steps(&self) -> usize {
        let (beats, unit) = self.sequence().meter;
        (usize::from(beats) * 16 / usize::from(unit).max(1)).clamp(1, PADS_PER_BANK)
    }

    fn step_ticks(&self) -> u32 {
        self.row as u32 * (PPQ / 4)
    }

    fn step(&self) -> Option<&Event> {
        let (tick, pad) = (self.step_ticks(), self.selection.pad);
        self.sequence().tracks[self.selection.track]
            .events
            .iter()
            .find(|event| {
                usize::from(event.pad) == pad && event.tick / (PPQ / 4) == tick / (PPQ / 4)
            })
    }

    /// STEPS, a pad pressed: an empty step gets its hit at once. A lit step is held to
    /// change it with the knobs, and goes when it is let go untouched.
    fn press_step(&mut self, pad: usize, velocity: u8) {
        let per = self.bar_steps();
        if pad >= per {
            return;
        }
        // A step still held is settled first, as letting it go would: two fingers never
        // leave a step lit that was told it goes off.
        self.let_go_step();
        self.row = self.row / per * per + pad;
        let lit = self.step().is_some();
        if !lit && self.pad_is_empty() {
            // Silent hits help no one: it says how to give the steps a sound first.
            return self.say(self.empty_steps_words());
        }
        if lit {
            self.say(format!(
                "{}. Knobs change it. Let go: off",
                self.step_words()
            ));
        } else {
            self.toggle_step(velocity);
        }
        self.step_held = Some((pad, self.row, !lit));
    }

    /// Whether the pad the steps are for has no sound.
    pub(super) fn pad_is_empty(&self) -> bool {
        self.pad().is_none_or(|pad| pad.layers.is_empty())
    }

    /// STEPS on a pad with no sound: what it says instead of adding silent hits.
    pub(super) fn empty_steps_words(&self) -> String {
        let from = self.bank * PADS_PER_BANK;
        let sounds_here =
            (self.pads().iter().skip(from).take(PADS_PER_BANK)).any(|pad| !pad.layers.is_empty());
        let how = if sounds_here {
            "SHIFT + pad picks a sound for the steps"
        } else {
            "BANK to a pad with a sound for the steps"
        };
        format!("{} is empty. {how}", self.pad_name())
    }

    /// The step SELECT is on, and its values: "Step 5: Strength 110, Chance 100%".
    pub(crate) fn step_words(&self) -> String {
        let Some(step) = self.step() else {
            return format!("Step {}: empty", self.row + 1);
        };
        let roll = match step.ratchet {
            0 | 1 => String::new(),
            rolls => format!(", Roll {rolls}x"),
        };
        format!(
            "Step {}: Strength {}, Chance {}%{roll}",
            self.row + 1,
            step.velocity,
            step.chance
        )
    }

    /// A held step let go: if no knob turned it, a lit step goes, as a tap takes it away.
    fn let_go_step(&mut self) {
        let Some((_, row, kept)) = self.step_held.take() else {
            return;
        };
        if kept || self.screen != Screen::Steps {
            return;
        }
        self.row = row;
        if self.step().is_some() {
            self.toggle_step(100);
            self.say(format!("Step {} off. UNDO brings it back", row + 1));
        }
    }

    /// A knob turned while a step is held: letting go keeps the step.
    pub(super) fn keep_held_step(&mut self) {
        if let Some((.., kept)) = &mut self.step_held {
            *kept = true;
        }
    }

    fn toggle_step(&mut self, velocity: u8) {
        let (tick, pad) = (self.step_ticks(), self.selection.pad as u8);
        let track = self.selection.track;
        let on = self.step().is_some();
        self.edit_sequence("step", |sequence| {
            let events = &mut sequence.tracks[track].events;
            if on {
                events.retain(|old| old.pad != pad || old.tick / (PPQ / 4) != tick / (PPQ / 4));
            } else {
                let length = PPQ / 4;
                events.push(Event {
                    tick,
                    pad,
                    velocity,
                    tune: 0,
                    length,
                    chance: 100,
                    ratchet: 1,
                    shape: Default::default(),
                });
            }
        });
        self.last_edit = None;
    }

    fn edit_step(&mut self, change: impl Fn(&mut Event)) {
        let (tick, pad, track) = (self.step_ticks(), self.selection.pad, self.selection.track);
        self.edit_sequence("step value", |sequence| {
            for event in &mut sequence.tracks[track].events {
                if usize::from(event.pad) == pad && event.tick / (PPQ / 4) == tick / (PPQ / 4) {
                    change(event);
                }
            }
        });
    }

    // ---------- keys ----------

    /// A device key let go. Only ERASE cares: held while pads were pressed, it was a hold, and
    /// letting go ends it.
    pub fn let_go(&mut self, key: Key) {
        match key {
            Key::Erase => {
                if self.erase_key.take() == Some(true) && self.erase {
                    self.changed = true;
                    self.mode_off(placing::Takes::Erase);
                }
            }
            // Held while pads were played, REPEAT works like an MPC's NOTE REPEAT: only while
            // it is down. LATCH (SHIFT + REPEAT) keeps it on.
            Key::Repeat
                if self.repeat_key.take() == Some(true) && self.repeat.is_some() && !self.latch =>
            {
                self.changed = true;
                self.repeat_off();
            }
            _ => {}
        }
    }

    /// Repeat goes off, its speed kept for next time, and its page goes back.
    fn repeat_off(&mut self) {
        self.repeat_by_notes = false;
        if let Some(repeat) = self.repeat.take() {
            self.kept_repeat = repeat;
        }
        self.set_latch(false);
        self.leave(Screen::Repeat);
        self.say("Repeat is off");
        self.send_pattern();
    }

    pub fn press(&mut self, key: Key) {
        self.changed = true;
        self.spend_shift();
        // A knob's big value belongs to the page and pads it was turned on; a key between two
        // presses on a pad to clear means the second is not coming; and any other key moves on
        // from the offer to copy a new sequence: a key ends all three.
        if key != Key::Shift {
            self.popup = None;
            self.clear_asked = None;
            self.copy_offer = None;
        }
        // A page key moves on: what was said before it is old news, so the page shows its own
        // hint, unless the key itself has something to say.
        if matches!(key, Key::Open(_)) && !self.shift {
            self.message = None;
        }
        // A pad copy belongs to the page it was asked on: a page key lets it go, and a step
        // held on STEPS is not held on the next page.
        let left_copy = self.copy && matches!(key, Key::Open(_));
        if matches!(key, Key::Open(_)) {
            self.step_held = None;
        }
        if left_copy {
            self.mode_off(placing::Takes::Copy);
        }
        // MUTE and SOLO pick pads on the page they were pressed on: a page key ends the
        // picking, so the pads of the next page do that page's work. What is muted stays muted.
        let mut left_pick = None;
        // ERASE and CLEAR PAD too: armed on one page, a press on the next (a pad, or a push on
        // SONG) would take away what that page shows, unasked.
        if matches!(key, Key::Open(_)) && (self.mute || self.soloing || self.erase) {
            self.mode_off(if self.mute {
                placing::Takes::Mute
            } else if self.soloing {
                placing::Takes::Solo
            } else {
                placing::Takes::Erase
            });
            left_pick = self.message.as_ref().map(|(words, _)| words.clone());
        }
        if let Key::Open(screen) = key
            && !self.shift
            && self.placing.is_some()
            && self.page_key_while_placing(screen)
        {
            return;
        }
        match (key, self.shift) {
            (Key::Shift, _) => self.shift = !self.shift,
            // SHIFT + PAD, printed LOOP: it says what the pad does now, as nothing else shows it.
            (Key::Open(Screen::Pad), true) => {
                let label = App::label_of(self.selection.pad);
                if self.pad().is_none_or(|pad| pad.layers.is_empty()) {
                    self.say(format!(
                        "Nothing on {label} to loop. SOUNDS puts a sound there"
                    ));
                } else {
                    self.edit_pad("loop", |pad| {
                        pad.mode = if pad.mode == PadMode::Loop {
                            PadMode::OneShot
                        } else {
                            PadMode::Loop
                        };
                    });
                    let name = self.name();
                    self.say(if self.pad().is_some_and(|pad| pad.mode == PadMode::Loop) {
                        format!("{name} loops now: tap {label} to start, again to stop. SHIFT + PAD: off")
                    } else {
                        format!("{name} plays once per hit again")
                    });
                }
            }
            // SHIFT + SONG = SAVE: it saves by itself too, this makes sure and says so, then
            // shows BEAT: new, open, export. With the touch screen up, its Beat sheet.
            (Key::Open(Screen::Song), true) => {
                if self.xy {
                    self.mode_off(placing::Takes::Fx);
                }
                self.save();
                if self.os.is_some() {
                    self.open_project_sheet(false);
                } else {
                    self.open_beat_page();
                }
                if !self.save_failed {
                    // The page's own hint, past the message: where EXPORT is.
                    self.say(if self.os.is_some() {
                        format!("{} is saved", self.project.name)
                    } else {
                        format!(
                            "{} is saved. Turn SELECT to Export: one push writes a sound file",
                            self.project.name
                        )
                    });
                }
            }
            // With the touch screen up, a page key opens its tab there: the device's own
            // page would be hidden behind it.
            (Key::Open(screen), shift) if let Some(tab) = self.os.and(touch_tab(screen)) => {
                self.os = Some(tab);
                if screen == Screen::Mix && shift {
                    self.say("MASTER FX is on the Mixer, at the right");
                }
            }
            (Key::Open(screen), shift) => {
                // FX PADS has the screen and the pads: a page key leaves it, as "<" does, or
                // the page asked for would stay hidden behind it.
                if self.xy {
                    self.mode_off(placing::Takes::Fx);
                }
                // A new page starts with its own hint: what was said on the last one is done.
                // Without SHIFT that happened before a sound waiting for a pad had its say.
                if shift {
                    self.message = None;
                }
                let screen = match screen {
                    Screen::Mix if shift => Screen::Master,
                    screen => screen,
                };
                self.screen = if self.screen == screen {
                    Screen::Home
                } else {
                    screen
                };
                // SONG opens on the row that adds the sequence the pads play; an empty song
                // on the first sequence's, as songs start there.
                self.row = if self.screen == Screen::Song {
                    if self.project.song.is_empty() {
                        self.sequence_row(0)
                    } else {
                        self.sequence_row(self.selection.sequence)
                    }
                } else {
                    0
                };
                // The Library is looked through again each time Sounds opens.
                if self.screen == Screen::Sounds {
                    self.fill_shelf();
                }
                // COPY copies the bar on STEPS, so a pad copy waiting is let go.
                if self.screen == Screen::Steps && left_copy {
                    self.say("Copy is off. On STEPS, COPY copies the bar shown to the next");
                }
                // The new page opens saying MUTE or SOLO let the pads go, and what stays muted.
                if let Some(words) = left_pick {
                    self.say(words);
                }
            }
            (Key::Back, _) => self.back(),
            (Key::Undo, shift) => self.undo(!shift),
            (Key::Redo, _) => self.undo(false),
            // TAP TEMPO opens TEMPO as it taps, so the BPM shows and SELECT can set it.
            (Key::Tap, false) => {
                if self.os.is_none() && self.screen != Screen::Tempo {
                    self.screen = Screen::Tempo;
                    self.row = 0;
                }
                self.tap();
            }
            (Key::Tap, true) => self.match_tempo(),
            (Key::Bank, shift) => self.show_bank(self.next_bank(shift)),
            // The first press of SNAP only shows it; presses while it shows change it.
            (Key::Tc, false) => {
                let shown = self.snap_showing();
                if shown {
                    let now = TIMINGS.iter().position(|(_, grid)| *grid == self.grid);
                    self.grid = TIMINGS[(now.unwrap_or(0) + 1) % TIMINGS.len()].1;
                }
                self.show_snap(!shown);
            }
            // SHIFT + SNAP, printed SWING: TEMPO with SELECT on Swing; again, back on tempo.
            (Key::Tc, true) => {
                if self.swing_selected() {
                    self.select_tempo();
                } else {
                    self.screen = Screen::Tempo;
                    self.swing_focus = true;
                    self.say("SELECT turns swing now. SHIFT + SNAP again: tempo");
                }
            }
            // With one sequence there is no next: it says how to make one.
            (Key::Seq, false) if self.project.sequences.len() == 1 => {
                let name = self.sequence().name.clone();
                self.say(format!("Only {name} so far. SHIFT + NEXT SEQ: a new one"));
            }
            (Key::Seq, false) => {
                let next = (self.selection.sequence + 1) % self.project.sequences.len();
                self.pick_sequence(next);
            }
            // SHIFT + NEXT SEQ, printed NEW: an empty one, as the touch screen's New.
            // For a moment a push on SELECT makes it a copy instead: a variation, one push away.
            (Key::Seq, true) => {
                let from = self.selection.sequence;
                self.new_sequence(false);
                self.pick_sequence(self.project.sequences.len() - 1);
                self.copy_offer = Some(CopyOffer {
                    made: self.sequence().id,
                    from: self.project.sequences[from].id,
                    at: Instant::now(),
                });
                self.say(format!(
                    "{} is new and empty. Push SELECT to copy {} instead",
                    self.sequence().name,
                    self.project.sequences[from].name
                ));
            }
            (Key::Copy, true) => self.double(),
            (Key::Copy, false) => {
                if self.copy {
                    self.mode_off(placing::Takes::Copy);
                } else if self.screen == Screen::Steps && self.os.is_none() {
                    self.copy_bar();
                } else if self.screen == Screen::Song && self.os.is_none() {
                    // The page is about sequences: COPY copies the one the pads edit.
                    self.make_sequence(true);
                } else if self.pad().is_none_or(|pad| pad.layers.is_empty()) {
                    self.say("Pick a pad with a sound, then COPY");
                } else {
                    let off = self.take_pads(placing::Takes::Copy);
                    self.copy = true;
                    self.copy_from = self.selection.pad;
                    self.say(format!("Press the pad to copy {} to{off}", self.name()));
                }
            }
            // SHIFT + METRONOME, printed TEMPO: the TEMPO page; on it, SELECT back on the tempo
            // first, then away.
            (Key::Click, true) => {
                if self.swing_selected() {
                    self.select_tempo();
                } else {
                    self.screen = if self.screen == Screen::Tempo {
                        Screen::Home
                    } else {
                        Screen::Tempo
                    };
                }
            }
            (Key::Click, false) => {
                self.click = !self.click;
                self.say(if self.click && self.song {
                    "Click on. The song plays without it: a sequence ticks"
                } else if self.click {
                    "Click on: it ticks with PLAY and RECORD. Again: off"
                } else {
                    "Click off. SHIFT + METRONOME: tempo, swing, count-in"
                });
                self.send_pattern();
            }
            (Key::Full, _) => {
                self.full = !self.full;
                // Full strength and 16 levels of loudness cannot both be: the levels go.
                let off = if self.full && self.levels && self.levels_of == LevelsOf::Loudness {
                    self.levels = false;
                    ". Soft to hard is off"
                } else {
                    ""
                };
                self.say(if self.full {
                    format!("Every hit at full strength{off}")
                } else {
                    "Hits follow how hard you play".to_owned()
                });
            }
            (Key::Auto, false) => {
                self.auto = !self.auto;
                // It records the knobs of MASTER FX: on, that page shows, so the key is never
                // on with nothing to say which knobs it means.
                if self.auto {
                    self.open_own(Screen::Master);
                }
                self.say(if self.auto {
                    "Knob rec on: RECORD, then turn Filter, Echo or Crunch"
                } else {
                    "Knob rec off. Written moves still play back. SHIFT + KNOB REC clears"
                });
            }
            (Key::Auto, true) if self.sequence().moves.is_empty() => {
                self.say("No knob moves to clear. KNOB REC, then RECORD, writes them");
            }
            (Key::Auto, true) => {
                self.edit_sequence("moves", |one| one.moves.clear());
                self.say("Knob moves cleared. UNDO brings them back");
            }
            (Key::Fx, _) => {
                let off = if self.xy {
                    String::new()
                } else {
                    self.take_pads(placing::Takes::Fx)
                };
                self.xy = !self.xy;
                self.end_xy();
                self.say(if self.xy {
                    format!("FX PADS: hold a pad{off}")
                } else {
                    "The pads play again".to_owned()
                });
            }
            (Key::Repeat, true) => {
                self.set_latch(!self.latch);
                // Latched, its page shows it, so it is never on unseen.
                if self.latch {
                    self.open_own(Screen::Repeat);
                }
                self.say(if self.latch {
                    "Pads keep repeating once let go. Press one again to stop it"
                } else {
                    "Pads repeat only while held"
                });
            }
            (Key::Repeat, false) => {
                // On, it opens its page so its speed is a knob; off, it goes back.
                if self.repeat.is_some() {
                    self.repeat_key = None;
                    self.repeat_off();
                } else {
                    self.repeat_key = Some(false);
                    self.repeat_by_notes = false;
                    self.repeat = Some(self.kept_repeat);
                    self.open_own(Screen::Repeat);
                    self.say(match self.scale {
                        Some(_) => format!(
                            "Hold notes: they play in turn every {}",
                            REPEATS[self.kept_repeat].0
                        ),
                        None => format!(
                            "Hold a pad: it repeats every {}",
                            REPEATS[self.kept_repeat].0
                        ),
                    });
                    self.send_pattern();
                }
            }
            // SHIFT + SOFT TO HARD: what the 16 levels change, in turn, and they come on.
            (Key::Levels, true) => {
                let next = |of: LevelsOf| {
                    let now = LevelsOf::ALL.iter().position(|one| *one == of);
                    LevelsOf::ALL[now.map_or(0, |now| (now + 1) % LevelsOf::ALL.len())]
                };
                let off = if self.levels {
                    self.levels_of = next(self.levels_of);
                    String::new()
                } else {
                    self.levels_on()
                };
                self.say(format!(
                    "16 levels of {}. SHIFT + SOFT TO HARD again: {}{off}",
                    self.levels_of.name().to_lowercase(),
                    next(self.levels_of).name().to_lowercase()
                ));
            }
            (Key::Levels, _) => {
                if self.levels {
                    self.mode_off(placing::Takes::Levels);
                } else {
                    let off = self.levels_on();
                    self.say(format!("The pads play 16 levels of {}{off}", self.name()));
                }
            }
            (Key::Notes, true) => {
                // Chords come on with Notes, in the scale they had, and on their page.
                if self.scale.is_none() {
                    self.notes_on();
                    self.open_own(Screen::Notes);
                }
                self.chords = (self.chords + 1) % CHORDS.len();
                self.send(Command::Arp(self.arpeggio()));
                self.say(match self.chords {
                    0 => "The pads play single notes",
                    _ => CHORDS[self.chords].0,
                });
            }
            (Key::Notes, false) => {
                // On, it opens its page so scale, key and octave are knobs; off, it goes back.
                if let Some(scale) = self.scale {
                    self.kept_scale = scale;
                    self.scale = None;
                    self.leave(Screen::Notes);
                    // Repeat turned up on the NOTES page goes with them, never on unseen.
                    if self.repeat_by_notes && self.repeat.is_some() {
                        self.repeat_off();
                        self.say("Notes are off, and their Repeat");
                    } else {
                        self.say("Notes are off");
                    }
                } else {
                    let off = self.take_pads(placing::Takes::Notes);
                    self.scale = Some(self.kept_scale);
                    self.open_own(Screen::Notes);
                    self.say(format!(
                        "The pads play {} in {} {}{off}",
                        self.name(),
                        ROOTS[self.root],
                        SCALES[self.kept_scale].0
                    ));
                }
                self.send(Command::Arp(self.arpeggio()));
            }
            // SHIFT + MUTE: SOLO. Leaving it keeps the solos; BACK at HOME hears every pad.
            (Key::Mute, true) => {
                if self.soloing {
                    self.mode_off(placing::Takes::Solo);
                } else {
                    let off = self.take_pads(placing::Takes::Solo);
                    self.soloing = true;
                    self.say(format!("SOLO: press pads to hear only those{off}"));
                }
                self.sync();
            }
            (Key::Mute, _) => {
                if self.mute {
                    self.mode_off(placing::Takes::Mute);
                } else {
                    let off = self.take_pads(placing::Takes::Mute);
                    self.mute = true;
                    self.say(format!("MUTE: press pads to mute them{off}"));
                }
            }
            // ERASE while MUTE is on and pads are muted: every pad plays again, in one press.
            (Key::Erase, false) if self.mute && self.pads().iter().any(|pad| pad.mute) => {
                self.unmute_all();
            }
            // ERASE takes hits away; SHIFT + ERASE, CLEAR PAD, takes a pad's sound off.
            (Key::Erase, clear) => {
                if self.erase && self.clearing == clear {
                    self.mode_off(placing::Takes::Erase);
                } else {
                    let off = self.take_pads(placing::Takes::Erase);
                    (self.erase, self.clearing) = (true, clear);
                    self.erase_key = Some(false);
                    let words = if clear {
                        "CLEAR PAD: press a pad to take its sound off"
                    } else if self.screen == Screen::Steps {
                        "ERASE: press a lit step to take it away"
                    } else if self.playing() && !self.song {
                        "ERASE: hold a pad, its hits go as they pass"
                    } else {
                        "ERASE: press a pad to wipe its hits"
                    };
                    self.say(format!("{words}{off}"));
                }
            }
            // On SAMPLE, REC records a sample, as a push of SELECT does.
            (Key::Record, false) if self.screen == Screen::Sample => self.toggle_take(),
            // SHIFT + RECORD, printed COUNT-IN: a bar of clicks, then it records.
            // From stop it records after a bar of clicks, whatever the TEMPO page's count-in.
            (Key::Record, true)
                if !self.playing()
                    && !self.song
                    && !self.overdub
                    && self.recording == Recording::Off =>
            {
                self.live_from_steps(|app| {
                    app.press_record();
                    if app.recording == Recording::Armed {
                        app.count_in();
                    }
                })
            }
            (Key::Record, _) => self.live_from_steps(Self::press_record),
            (Key::Overdub, _) => self.live_from_steps(Self::press_overdub),
            (Key::Stop, _) => self.stop(),
            (Key::Play, true) => self.preview_key(),
            (Key::Play, false) if self.playing() => self.stop(),
            (Key::Play, false) if self.recording == Recording::Armed => self.count_in(),
            (Key::Play, false) => {
                // A new play lets STEPS follow the playing bar again.
                self.select_turned = None;
                let song_shown =
                    self.screen == Screen::Song || self.os == Some(crate::screen::os::Tab::Song);
                self.song = song_shown && !self.project.song.is_empty();
                if song_shown && !self.song {
                    self.say(format!(
                        "The song has no parts yet, so {} plays",
                        self.sequence().name
                    ));
                }
                self.send_pattern();
                self.send(Command::Play);
                // Nothing to hear is not a fault: it says what makes a beat.
                let silent = (self.project.sequences.iter())
                    .all(|one| one.tracks.iter().all(|track| track.events.is_empty()));
                let quiet = self.recording == Recording::Off && !self.overdub;
                if silent && quiet && !song_shown && !self.click {
                    self.say("Nothing to play yet. STEPS or RECORD makes a beat");
                }
            }
        }
        if !matches!(key, Key::Shift) && self.shift && !self.shift_held {
            self.shift = false;
        }
    }

    /// RECORD or OVERDUB on STEPS goes HOME first, so the pads play live, and says so.
    fn live_from_steps(&mut self, press: fn(&mut Self)) {
        let from_steps = self.screen == Screen::Steps && self.os.is_none();
        if from_steps {
            self.screen = Screen::Home;
            self.row = 0;
            self.message = None;
        }
        press(self);
        if from_steps {
            let words = self.message.take().map(|(words, _)| words);
            match words {
                Some(words) => self.say(format!("Left STEPS. {words}")),
                // The count-in shows on the hint line itself: nothing said may cover it.
                None if self.counting_in() => {}
                None => self.say("Left STEPS: the pads play live"),
            }
        }
    }

    /// COPY on STEPS: the bar shown, every sound of it, onto the next bar, which then shows.
    /// On the last bar of a one-bar beat it doubles the beat, as SHIFT + COPY does.
    fn copy_bar(&mut self) {
        let per = self.bar_steps();
        let bar = self.row / per;
        let bars = self.step_levels().len().div_ceil(per);
        // An empty bar after one with hits takes those, as the hint line offers.
        if bar > 0 && self.bar_empty(bar) && !self.bar_empty(bar - 1) {
            self.copy_bar_onto(bar - 1, bar, None);
            self.say(format!(
                "Bar {bar} copied to bar {}, every sound. UNDO takes it away",
                bar + 1
            ));
            return;
        }
        if bar + 1 >= bars {
            if bars == 1 {
                self.double();
                if self.step_levels().len() > per {
                    self.row += per;
                    self.say("Bar 1 copied to a new bar 2. The beat is 2 bars now");
                }
            } else {
                self.say("Last bar: SHIFT + COPY doubles the beat");
            }
            return;
        }
        // Onto an empty bar every sound goes; onto one with hits only the sound shown, so
        // what the other sounds play there is never lost to a copy of this one.
        let (only, words) = if self.bar_empty(bar + 1) {
            (None, ", every sound".to_owned())
        } else {
            (
                Some(self.selection.pad),
                format!(
                    ". Only {}: the other sounds' bar {} stays",
                    self.name(),
                    bar + 2
                ),
            )
        };
        self.copy_bar_onto(bar, bar + 1, only);
        self.row += per;
        self.say(format!(
            "Bar {} copied to bar {}{words}. UNDO takes it back",
            bar + 1,
            bar + 2
        ));
    }

    /// Every hit and knob move of bar `bar` onto bar `onto`, in place of what was there; with
    /// `only`, just that pad's hits, and the rest of `onto` stays.
    fn copy_bar_onto(&mut self, bar: usize, onto: usize, only: Option<usize>) {
        let track_of = self.selection.track;
        let long = self.bar_steps() as u32 * (PPQ / 4);
        let (from, to) = (bar as u32 * long, onto as u32 * long);
        let shift = to - from;
        let inside = move |tick: u32, start: u32| tick >= start && tick < start + long;
        let this = move |index: usize, event: &Event| {
            only.is_none_or(|pad| index == track_of && usize::from(event.pad) == pad)
        };
        self.edit_sequence("copy bar", |sequence| {
            for (index, track) in sequence.tracks.iter_mut().enumerate() {
                track
                    .events
                    .retain(|event| !(inside(event.tick, to) && this(index, event)));
                let copies: Vec<Event> = (track.events.iter())
                    .filter(|event| inside(event.tick, from) && this(index, event))
                    .map(|event| Event {
                        tick: event.tick + shift,
                        ..*event
                    })
                    .collect();
                track.events.extend(copies);
            }
            // Knob moves belong to the whole beat: they go only with every sound.
            if only.is_some() {
                return;
            }
            sequence.moves.retain(|one| !inside(one.tick, to));
            let moves: Vec<_> = (sequence.moves.iter())
                .filter(|one| inside(one.tick, from))
                .map(|one| Move {
                    tick: one.tick + shift,
                    ..*one
                })
                .collect();
            sequence.moves.extend(moves);
        });
        self.last_edit = None;
    }

    /// RECORD: arms when stopped, records at once while it plays, and stops a take.
    /// While overdubbing it only ends the overdub, so no replace pass starts under it.
    fn press_record(&mut self) {
        if self.song {
            self.say("The song plays: STOP, pick a sequence, then RECORD");
            return;
        }
        if self.overdub {
            self.end_overdub();
            return;
        }
        let was = self.recording;
        self.recording = match was {
            Recording::Off if self.playing() => Recording::On,
            Recording::Off => Recording::Armed,
            _ => Recording::Off,
        };
        self.record_pass = None;
        match self.recording {
            Recording::On => {
                self.start_pass();
                if self.replacing_hits() {
                    self.say(REPLACE_WARNING);
                }
            }
            // Count-in on (TEMPO page): one bar of clicks, then it records.
            Recording::Armed if self.count_first => return self.count_in(),
            // Before anything is lost, it says what a take does to the pads played.
            Recording::Armed if self.sequence_is_empty() && !self.click => self.say(ARMED_SILENT),
            Recording::Armed if self.sequence_is_empty() => self.say(ARMED_EMPTY),
            Recording::Armed => self.say(ARMED_WORDS),
            Recording::Off if was == Recording::On && self.playing() => self.say_recorded(),
            Recording::Off => {}
        }
        self.past_record();
    }

    /// OVERDUB: adds to the beat. Stopped, it arms like RECORD; again, it ends.
    fn press_overdub(&mut self) {
        if self.song {
            self.say("The song plays: STOP, pick a sequence, then OVERDUB");
            return;
        }
        if self.overdub {
            self.end_overdub();
            return;
        }
        self.overdub = true;
        self.record_pass = None;
        if self.playing() {
            // A take that runs goes on as an overdub, so it keeps what it has.
            let taking = self.recording == Recording::On;
            self.recording = Recording::Off;
            if !taking {
                self.past_record();
            }
            self.send_pattern();
            self.say("Overdub: pads add to the beat. OVERDUB again: off");
        } else if self.count_first {
            self.recording = Recording::Armed;
            self.count_in();
        } else {
            self.recording = Recording::Armed;
            self.send_pattern();
            self.say("Overdub keeps every hit. OVERDUB again: off");
        }
    }

    fn end_overdub(&mut self) {
        self.overdub = false;
        if self.recording == Recording::Armed {
            self.recording = Recording::Off;
        }
        self.record_pass = None;
        self.send_pattern();
        self.say(if self.playing() {
            "Overdub off. It keeps playing"
        } else {
            "Overdub off"
        });
    }

    /// Adding to the beat right now: an overdub that has started, not one still armed.
    pub fn overdubbing(&self) -> bool {
        self.overdub && self.recording == Recording::Off
    }

    /// The metronome sounds whenever a sequence runs, PLAY or RECORD, while its light is on:
    /// a lit key that stayed silent under PLAY read as broken. A song plays without it.
    fn clicking(&self) -> bool {
        self.click && !self.song
    }

    /// Recording runs one pass of the sequence, then stops by itself while it keeps playing.
    fn start_pass(&mut self) {
        self.start_pass_after(Duration::ZERO, 0.0);
    }

    /// A pass that starts after `wait`, which is `count` ticks of count-in.
    fn start_pass_after(&mut self, wait: Duration, count: f64) {
        self.replaced.clear();
        self.lost.clear();
        let seconds = self.sequence().seconds().max(0.1);
        let start = Instant::now() + wait;
        self.record_pass = Some((start, start + Duration::from_secs_f64(seconds)));
        self.pass_ticks = Some((self.clock(), -count));
        self.pass_hits = 0;
    }

    /// Frames the engine has run since Play, or since it started.
    fn clock(&self) -> u64 {
        self.remote
            .as_ref()
            .map_or(0, |remote| remote.status.clock.load(Relaxed))
    }

    /// Ticks the playhead has gone through the pass so far, below zero while counting in.
    /// None without an engine: then the clock on the wall says.
    fn pass_done(&self) -> Option<f64> {
        self.remote.as_ref()?;
        self.record_pass.and(self.pass_ticks).map(|(_, done)| done)
    }

    /// Moves the pass on by what the engine played since it was last looked at.
    fn follow_pass_ticks(&mut self) {
        let Some((seen, done)) = self.pass_ticks else {
            return;
        };
        let clock = self.clock();
        // PLAY starts the engine's clock again from zero.
        let frames = if clock < seen { clock } else { clock - seen };
        let per_tick = pattern::frames_per_tick(self.sequence(), self.rate).max(1e-9);
        let done = if self.playing() {
            done + frames as f64 / per_tick
        } else {
            done
        };
        self.pass_ticks = Some((clock, done));
    }

    /// Armed, PLAY clicks one bar first, then records from the top.
    fn count_in(&mut self) {
        let (beats, unit) = self.sequence().meter;
        let per_tick = pattern::frames_per_tick(self.sequence(), self.rate);
        let every = (per_tick * f64::from(PPQ * 4 / u32::from(unit).max(1))).round() as u64;
        let wait =
            Duration::from_secs_f64((every * u64::from(beats)) as f64 / f64::from(self.rate));
        let count = f64::from(u32::from(beats) * PPQ * 4 / u32::from(unit).max(1));
        self.song = false;
        // The count itself shows on the hint line, so nothing said earlier covers it.
        self.message = None;
        if self.overdub {
            // An overdub has no end: the pass only marks the count-in.
            self.recording = Recording::Off;
            let start = Instant::now() + wait;
            self.record_pass = Some((start, start));
            self.pass_ticks = Some((self.clock(), -count));
        } else {
            self.recording = Recording::On;
            self.start_pass_after(wait, count);
        }
        self.past_record();
        self.send(Command::CountIn {
            beats: u32::from(beats),
            every,
            bar: u32::from(beats),
        });
    }

    /// Still clicking the count-in: nothing played yet is recorded.
    fn counting_in(&self) -> bool {
        match self.pass_done() {
            Some(done) => done < 0.0,
            None => (self.record_pass).is_some_and(|(start, _)| Instant::now() < start),
        }
    }

    /// One pass recorded: the playhead went all the way round once.
    fn pass_over(&self) -> bool {
        match self.pass_done() {
            Some(done) => done >= f64::from(self.sequence().ticks()),
            None => self
                .record_pass
                .is_some_and(|(_, end)| Instant::now() >= end),
        }
    }

    /// One pass recorded, recording stops by itself and the beat keeps playing, so the
    /// groove goes on; it says how many hits went in and how to take them back.
    fn follow_pass(&mut self) {
        if self.record_pass.is_none() {
            self.pass_ticks = None;
            return;
        }
        self.follow_pass_ticks();
        if self.overdubbing() {
            // Counting in to an overdub: once the count is done, it just adds.
            if !self.counting_in() {
                self.record_pass = None;
            }
            self.changed = true;
        } else if self.recording != Recording::On {
            self.record_pass = None;
        } else if self.pass_over() {
            self.record_pass = None;
            self.recording = Recording::Off;
            self.send_pattern();
            self.say_recorded();
        } else {
            self.changed = true;
        }
    }

    /// A take is over and the beat plays on: how many hits went in, and how to lose them.
    fn say_recorded(&mut self) {
        if let Some(words) = self.replaced_words() {
            return self.say(words);
        }
        self.say(match self.pass_hits {
            0 => "Recording stopped: no hits. It keeps playing".to_owned(),
            1 => "Recorded 1 hit. It keeps playing. UNDO takes it back".to_owned(),
            hits => format!("Recorded {hits} hits. It keeps playing. UNDO takes them back"),
        });
    }

    /// After a take that played over pads with hits: how many went, and from which sounds.
    fn replaced_words(&self) -> Option<String> {
        if self.lost.is_empty() {
            return None;
        }
        let hits: usize = self.lost.iter().map(|(_, lost)| lost).sum();
        let names: Vec<String> = (self.lost.iter())
            .map(|(pad, _)| {
                let index = usize::from(*pad);
                self.sound_on(index)
                    .unwrap_or_else(|| format!("Pad {}", index + 1))
            })
            .collect();
        let hits = if hits == 1 {
            "1 hit".to_owned()
        } else {
            format!("{hits} hits")
        };
        Some(format!(
            "Replaced {hits} on {}. UNDO brings them back",
            names.join(", ")
        ))
    }

    /// RECORD, not OVERDUB, armed or running while the sequence has hits it could replace.
    pub fn replacing_hits(&self) -> bool {
        self.recording != Recording::Off
            && !self.overdub
            && !self.sequence().tracks[self.selection.track]
                .events
                .is_empty()
    }

    /// How far through the sequence it is playing, from 0 to 1.
    fn loop_share(&self) -> f32 {
        if !self.playing() {
            return 0.0;
        }
        self.now_tick() as f32 / self.sequence().ticks().max(1) as f32
    }

    /// How long the sequence is, in words.
    pub fn length_words(&self) -> String {
        match self.sequence().length {
            Length::Bars(1) => "1 bar".into(),
            Length::Bars(bars) => format!("{bars} bars"),
            Length::Free(seconds) => format!("{seconds:.1} s"),
        }
    }

    /// While recording or waiting to: how far through one pass, and what to say about it.
    pub fn record_progress(&self) -> Option<(f32, String)> {
        let on_steps = self.screen == Screen::Steps && !self.shift;
        match (self.recording, self.record_pass) {
            (Recording::Armed, _) if self.overdub => Some((
                0.0,
                "Overdub: play a pad, or PLAY to count in. OVERDUB: off".into(),
            )),
            // On STEPS the pads set steps, so only PLAY starts the take.
            (Recording::Armed, _) if on_steps => Some((
                0.0,
                format!(
                    "PLAY counts in, then records {}. Pads set steps",
                    self.length_words()
                ),
            )),
            // Before anything is lost, it says what a take does to the pads played.
            (Recording::Armed, _) if self.replacing_hits() => Some((
                0.0,
                format!("Waiting for your first hit. {REPLACE_WARNING}"),
            )),
            (Recording::Armed, _) => Some((
                0.0,
                format!(
                    "Waiting for your first hit, then records {}. PLAY: count in",
                    self.length_words()
                ),
            )),
            (Recording::On | Recording::Off, Some((start, _))) if Instant::now() < start => {
                let beat =
                    60.0 / self.sequence().tempo * 4.0 / f64::from(self.sequence().meter.1.max(1));
                let left = (start - Instant::now()).as_secs_f64() / beat;
                Some((0.0, format!("Count-in: {}", left.ceil().max(1.0) as u32)))
            }
            (Recording::On, Some((start, end))) => {
                let whole = (end - start).as_secs_f32().max(0.001);
                let share = (start.elapsed().as_secs_f32() / whole).clamp(0.0, 1.0);
                // The bar it is in, as the transport reads it, also when punched in mid-loop.
                let ticks = self.sequence().ticks().max(1);
                let words = match self.sequence().length {
                    Length::Bars(bars) if self.playing() => format!(
                        "Recording bar {} of {bars}",
                        (self.now_tick() * bars / ticks + 1).min(bars)
                    ),
                    Length::Bars(bars) => format!(
                        "Recording bar {} of {bars}",
                        ((share * bars as f32) as u32 + 1).min(bars)
                    ),
                    Length::Free(_) => "Recording".to_owned(),
                };
                let words = if on_steps {
                    format!("{words}. Pads set steps")
                } else if self.replacing_hits() {
                    format!("{words}. Pads you play replace their old hits")
                } else {
                    format!("{words}. It stops by itself")
                };
                Some((share, words))
            }
            (Recording::Off, _) if self.overdub => Some((
                self.loop_share(),
                "Overdub: pads add to the beat. OVERDUB again: off".into(),
            )),
            _ => None,
        }
    }

    /// Holding Shift on the keyboard, or letting it go.
    pub fn set_shift(&mut self, on: bool) {
        self.changed |= self.shift != on;
        (self.shift, self.shift_held) = (on, on);
        self.shift_spent = false;
    }

    /// A tapped SHIFT that already turned a knob is done: what comes next is without it.
    pub(super) fn spend_shift(&mut self) {
        if std::mem::take(&mut self.shift_spent) {
            self.shift = self.shift_held;
        }
    }

    /// A knob turned its SHIFT value: a tapped SHIFT is done once the hand moves on.
    pub(super) fn shift_turned(&mut self) {
        self.shift_spent |= self.shift && !self.shift_held;
    }

    /// Before recording, so one undo takes all of it back.
    fn past_record(&mut self) {
        if self.recording == Recording::On || self.overdub {
            self.push_past(self.project.clone(), "recording");
            self.future.clear();
            self.last_edit = None;
        }
        self.send_pattern();
    }

    /// BACK: out of a pad mode first, as the banner says. COPY, ERASE, MUTE, SOLO and a pad to
    /// put something on are left from any page; NOTES, 16 LEVELS, FX PADS, solos and a latch
    /// are left at HOME, so leaving a page never turns them off by surprise.
    fn back(&mut self) {
        let edit = match self.pad_role() {
            PadRole::Place
            | PadRole::Copy { .. }
            | PadRole::Solo
            | PadRole::Mute
            | PadRole::Clear
            | PadRole::EraseStep
            | PadRole::Erase => true,
            // Not while a pad holds the effects: then BACK is for the page.
            PadRole::Fx => self.xy_held.is_empty(),
            _ => false,
        };
        if self.take.is_some() {
            // A take is a mode too: BACK ends it, what was heard then waits for its pad.
            self.end_take();
        } else if edit {
            self.shift = false;
            self.leave_mode();
        } else if self.shift {
            self.shift = false;
        } else if self.screen != Screen::Home {
            // EXPORT goes back to BEAT, on its Export row; BEAT to the page it came from.
            (self.screen, self.row) = match self.screen {
                Screen::Export => (Screen::Beats, pages::BEAT_EXPORT_ROW),
                Screen::Beats => (self.beat_from, 0),
                _ => (Screen::Home, 0),
            };
        } else if self.banner().is_some() {
            self.leave_mode();
        } else {
            self.stop();
            self.send(Command::Silence);
        }
    }

    fn stop(&mut self) {
        if self.take.is_some() {
            self.end_take();
        }
        // A take stopped short says what it replaced, as one that ran to the end does.
        if self.recording == Recording::On
            && let Some(words) = self.replaced_words()
        {
            self.say(words);
        }
        let was = self.playing();
        self.recording = Recording::Off;
        self.record_pass = None;
        self.overdub = false;
        self.song = false;
        self.send(if was { Command::Stop } else { Command::Silence });
        // Stop twice: whatever the latch kept repeating stops too.
        if !was {
            for (index, tune) in std::mem::take(&mut self.latched) {
                self.send(Command::Release {
                    pad: index as u8,
                    tune,
                });
            }
        }
        self.send_pattern();
    }

    /// PREVIEW (SHIFT + PLAY) says what is heard: the row under SELECT on SOUNDS, else the pad.
    fn preview_key(&mut self) {
        if self.screen == Screen::Sounds && self.row > 0 {
            let count = self.project.sounds.len();
            let name = if self.row <= count {
                (self.project.sounds.values().rev().nth(self.row - 1)).map(|one| one.name.clone())
            } else {
                (self.shelf.sounds.get(self.row - count - 1)).map(|one| one.name.clone())
            };
            self.hear_row();
            if let Some(name) = name {
                self.say(format!("Preview: {name}. STOP ends it"));
            }
            return;
        }
        let pad = self.pad_name();
        if self.selection.sound_of(&self.project).is_none() {
            self.say(format!(
                "Nothing on {pad} to preview. SOUNDS puts a sound on it"
            ));
            return;
        }
        self.preview();
        self.say(format!("Preview: {} ({pad}). STOP ends it", self.name()));
    }

    fn preview(&mut self) {
        let clip = self
            .last
            .get(&(self.selection.pad, self.selection.layer))
            .cloned();
        if let Some(clip) = clip {
            self.hear(clip);
        }
    }

    /// Plays a clip on its own, in place of whatever was being heard, and of any still being made.
    pub(super) fn hear(&mut self, clip: Arc<Clip>) {
        self.preview_ticket += 1;
        self.send(Command::Preview(clip));
    }

    fn tap(&mut self) {
        let now = Instant::now();
        if self
            .taps
            .last()
            .is_some_and(|last| now - *last > Duration::from_secs(2))
        {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > 8 {
            self.taps.remove(0);
        }
        let gaps = self.taps.len() - 1;
        if gaps < 2 {
            self.say("Keep tapping the beat, or turn SELECT");
            return;
        }
        let beat = (now - self.taps[0]).as_secs_f64() / gaps as f64;
        let tempo = (60.0 / beat).round();
        self.set_tempo(tempo);
        if !self.following_clock() {
            self.say(format!(
                "Tempo {} BPM (tap on, or wait)",
                bpm_words(self.sequence().tempo)
            ));
        }
    }

    /// Says what SNAP is set to, and what pressing it again or pushing SELECT does.
    fn show_snap(&mut self, first: bool) {
        // The last timing leaves hits as played: snap is off.
        let words = |grid: u32| {
            TIMINGS
                .iter()
                .find(|(_, one)| *one == grid && grid > 0)
                .map_or("off", |(name, _)| *name)
        };
        let now = TIMINGS.iter().position(|(_, grid)| *grid == self.grid);
        let next = TIMINGS[(now.unwrap_or(0) + 1) % TIMINGS.len()].1;
        let (track, pad) = (self.selection.track, self.selection.pad);
        let hits = &self.sequence().tracks[track].events;
        let pad_hits = hits.iter().any(|event| usize::from(event.pad) == pad);
        let any_hits = self
            .sequence()
            .tracks
            .iter()
            .any(|one| !one.events.is_empty());
        let now = words(self.grid);
        // A push snaps what was played onto the grid: this pad's hits, or with SHIFT every pad's.
        self.say(match (self.grid > 0, pad_hits, any_hits) {
            (true, true, _) => format!(
                "Snap {now}. Push SELECT: snap {}'s hits. SHIFT + push: every pad",
                self.pad_name()
            ),
            (true, false, true) => format!(
                "Snap {now}. SNAP again: {}. SHIFT + push: snap every pad",
                words(next)
            ),
            // The first press says how the key works: it steps through sizes, then off.
            (true, ..) if first => format!(
                "Snap {now}: recorded hits land on the grid. SNAP again: next size, then off"
            ),
            (false, ..) if first => {
                format!("Snap off: hits stay as played. SNAP again: {}", words(next))
            }
            _ if now.ends_with("triplet") => {
                format!("Snap {now}s (swingy 3s). SNAP again: {}", words(next))
            }
            _ => format!("Snap {now}. SNAP again: {}", words(next)),
        });
        self.snap_shown = self.message.as_ref().map(|(_, since)| *since);
    }

    /// SNAP's value is on the screen, and nothing has been said since.
    pub(super) fn snap_showing(&self) -> bool {
        self.snap_shown.is_some_and(|shown| {
            self.message
                .as_ref()
                .is_some_and(|(_, since)| *since == shown)
        })
    }

    /// Fits the selected sound to the sequence's tempo.
    fn match_tempo(&mut self) {
        let tempo = self.sequence().tempo;
        let Some(sound) = self.selection.sound_of(&self.project) else {
            self.say(format!(
                "Nothing on {} to match. MATCH fits a loop to {} BPM",
                self.pad_name(),
                bpm_words(tempo)
            ));
            return;
        };
        let Some(bpm) = sound.bpm else {
            // What MATCH is for, and why this sound gets nothing from it.
            let name = sound.name.clone();
            let layer = (self.pad()).and_then(|pad| pad.layers.get(self.selection.layer));
            let seconds = layer
                .and_then(|layer| self.audio.get(&layer.sound))
                .map(|audio| audio.frames.len() as f32 / audio.rate.max(1) as f32);
            self.say(if seconds.is_none_or(|seconds| seconds < SINGLE_HIT) {
                format!(
                    "{name} is a single hit: nothing to match. MATCH fits a loop to {} BPM",
                    bpm_words(tempo)
                )
            } else {
                format!("No tempo found in {name}. Set its speed with SOUND SPEED")
            });
            return;
        };
        let speed = crate::media::tempo::fit_speed(bpm, tempo);
        self.edit_layer("speed", |layer| layer.speed = speed);
        // The sound changes, not the tempo: say which, and by how much.
        let how = if (speed - 1.0).abs() < 0.005 {
            "already fits".to_owned()
        } else if speed > 1.0 {
            format!("sped up {speed:.2}x to fit")
        } else {
            format!("slowed to {speed:.2}x to fit")
        };
        self.say(format!(
            "{} {how} {} BPM. UNDO: as it was",
            self.name(),
            bpm_words(tempo)
        ));
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.popup = Some((3, Instant::now()));
        self.changed = true;
        self.send(Command::Volume(self.volume * self.volume * 0.9));
    }

    pub fn level(&self) -> f32 {
        self.pad().map_or(0.0, |pad| pad.level)
    }

    pub fn set_level(&mut self, level: f32) {
        self.edit_pad("level", |pad| pad.level = level.clamp(0.0, 1.0));
    }

    /// The PAD LEVEL fader: the selected pad's level, named on the screen as it moves.
    pub fn set_fader(&mut self, level: f32) {
        self.set_level(level);
        self.popup = Some((pages::FADER, Instant::now()));
        self.changed = true;
    }

    /// Every light on the keys: its name and how bright. Its colour is its meaning, set in
    /// design.json (`system.light.keys`), so the same colour always says the same thing.
    pub fn lights(&self) -> Vec<(&'static str, f32)> {
        let on = |lit: bool| if lit { 1.0 } else { 0.0 };
        // Waiting for the first pad, RECORD blinks; recording, it stays on.
        let record = match self.recording {
            // On SAMPLE, REC records the sample: its light follows the take.
            _ if self.screen == Screen::Sample && self.take.is_some() => {
                self.take_light().unwrap_or(0.0)
            }
            Recording::Off => 0.0,
            Recording::Armed if self.overdub => 0.0,
            Recording::Armed => on(blink()),
            Recording::On => 1.0,
        };
        // OVERDUB blinks while armed too, and stays on while it adds.
        let overdub = match self.recording {
            Recording::Armed => on(self.overdub && blink()),
            _ => on(self.overdub),
        };
        // PLAY, and the metronome while it clicks, beat with the sequence.
        let beat = self.beat_glow();
        let play = beat.unwrap_or(0.0);
        let click = self.click_light();
        // Each screen key lights while its screen shows, so the device says where you are.
        let showing = |screen: Screen| {
            on(self.screen == screen || (screen == Screen::Mix && self.screen == Screen::Master))
        };
        vec![
            ("led-sounds", showing(Screen::Sounds)),
            // A take is shown on every page: blinking while it listens, on while it records.
            (
                "led-sample",
                self.take_light().unwrap_or(showing(Screen::Sample)),
            ),
            ("led-chop", showing(Screen::Chop)),
            ("led-pad", showing(Screen::Pad)),
            ("led-steps", showing(Screen::Steps)),
            ("led-mix", showing(Screen::Mix)),
            ("led-song", showing(Screen::Song)),
            ("led-shift", on(self.shift)),
            ("led-bank", on(self.bank > 0)),
            // Latched pads going on, REPEAT blinks: they keep going after they are let go.
            (
                "led-repeat",
                if self.repeat.is_some() && !self.latched.is_empty() {
                    on(blink())
                } else {
                    on(self.repeat.is_some())
                },
            ),
            ("led-levels", on(self.levels)),
            ("led-notes", on(self.scale.is_some())),
            // MUTE lights steady, SOLO blinks it, so the two never read the same. With pads
            // soloed but SOLO left, MUTE stays half lit: it says why the rest is quiet.
            (
                "led-mute",
                if self.mute {
                    1.0
                } else if self.soloing {
                    on(blink())
                } else if self.solo.is_empty() {
                    0.0
                } else {
                    0.4
                },
            ),
            ("led-erase", on(self.erase)),
            ("led-copy", on(self.copy)),
            ("led-click", click),
            ("led-full", on(self.full)),
            ("led-tc", on(self.grid > 0)),
            ("led-fx", on(self.xy)),
            ("led-auto", on(self.auto)),
            ("led-record", record),
            ("led-overdub", overdub),
            ("led-play", play),
        ]
    }

    /// The METRONOME light: off, steady while on, beating while it clicks. The touch
    /// screen's button follows it too.
    pub fn click_light(&self) -> f32 {
        match (self.click, self.beat_glow()) {
            (false, _) => 0.0,
            (true, Some(beat)) if self.clicking() => beat,
            (true, _) => 1.0,
        }
    }

    /// The light of one of the sixteen pads: colour and brightness at rest. It shows what a
    /// press does now, as `pad_role` says, so the pads never show one mode and do another.
    pub fn pad_light(&self, pad: usize) -> (u8, f32) {
        let role = self.pad_role();
        match role {
            PadRole::Fx => {
                return (
                    2,
                    if self.xy_held.contains(&pad) {
                        0.9
                    } else {
                        0.25
                    },
                );
            }
            PadRole::Steps | PadRole::EraseStep => {
                let per = self.bar_steps();
                if pad >= per {
                    return (0, 0.0);
                }
                let step = self.row / per * per + pad;
                // The step playing now lights white, so the beat runs along the pads.
                if self.playing() && self.step_now() == step {
                    return (3, 1.0);
                }
                let level = self.step_levels().get(step).copied().unwrap_or(0.0);
                // ERASE: the steps with a hit light red, the ones a press would take away.
                if role == PadRole::EraseStep {
                    return (0, if level > 0.0 { 0.6 } else { 0.0 });
                }
                // Steps light in the pad's own colour; the step SELECT is on glows faintly when empty.
                let color = self.pad().map_or(0, |pad| pad.color);
                let level = match level {
                    0.0 if step == self.row => 0.15,
                    level => level.min(0.8),
                };
                return (color, level);
            }
            // Every pad plays the selected sound: in its colour, pad 9 brightest, the other
            // roots of the scale brighter than the notes between.
            PadRole::Notes(scale) => {
                let Some(chosen) = self.pad().filter(|pad| !pad.layers.is_empty()) else {
                    return (3, 0.0);
                };
                let count = SCALES[scale].1.len() as isize;
                let from_middle = pad as isize - MIDDLE_PAD as isize;
                let level = if self.held.contains_key(&pad) {
                    1.0
                } else if pad == MIDDLE_PAD {
                    0.9
                } else if from_middle.rem_euclid(count) == 0 {
                    0.55
                } else {
                    0.25
                };
                return (chosen.color, level);
            }
            // 16 levels: a ramp, softest on pad 1, brightest on 16.
            PadRole::Levels => {
                let Some(chosen) = self.pad().filter(|pad| !pad.layers.is_empty()) else {
                    return (3, 0.0);
                };
                let level = if self.held.contains_key(&pad) {
                    1.0
                } else {
                    0.08 + 0.05 * pad as f32
                };
                return (chosen.color, level);
            }
            _ => {}
        }
        let index = self.bank * PADS_PER_BANK + pad;
        let Some(found) = self.pads().get(index) else {
            return (3, 0.0);
        };
        let empty = found.layers.is_empty();
        let selected = index == self.selection.pad;
        // While a key changes what a press on a pad does, the pads show it in that key's colour.
        match role {
            // Only the empty pads light, blinking: a press puts it there. On a bank with none,
            // the pads in use glow faintly: a press replaces what is there.
            PadRole::Place => {
                return if empty {
                    (3, if blink() { 0.9 } else { 0.2 })
                } else if self.empty_on_bank() {
                    (found.color, 0.0)
                } else {
                    (found.color, 0.1)
                };
            }
            // On SOUNDS the empty pads glow: a press puts the sound turned to there.
            PadRole::Put(_) | PadRole::Bring(_) if empty => return (3, 0.25),
            // CHOP: the pads with a part light in the sound's colour.
            PadRole::Part => {
                if let Some(light) = self.chop_pad_light(pad) {
                    return light;
                }
            }
            // The pad being copied blinks, waiting for the pad to copy it to.
            PadRole::Copy { from } if from == index => {
                return (3, if blink() { 0.9 } else { 0.15 });
            }
            // SHIFT + MUTE: the soloed pads pulse bright, the rest stay faint.
            PadRole::Solo => {
                return if self.solo.contains(&index) {
                    (2, if blink() { 1.0 } else { 0.8 })
                } else {
                    (found.color, if empty { 0.0 } else { 0.1 })
                };
            }
            // The pads with hits in this sequence, the ones a press would clear.
            PadRole::Erase => return (0, if self.has_hits(index) { 0.6 } else { 0.0 }),
            // The pads with a sound, the ones a press would take it off; the one asked blinks.
            PadRole::Clear if self.clear_asked() == Some(index) => {
                return (0, if blink() { 1.0 } else { 0.2 });
            }
            PadRole::Clear => return (0, if empty { 0.0 } else { 0.6 }),
            // MUTE: the pads that play light up in their colour; a muted one goes down to a
            // faint red, the colour of what is taken out.
            PadRole::Mute if found.mute => return (MUTED_COLOR, MUTED),
            PadRole::Mute if !empty => return (found.color, if selected { 1.0 } else { 0.7 }),
            _ => {}
        }
        let level = match (empty, found.mute, selected) {
            // A muted pad keeps a faint red, far dimmer than any pad that plays, so it reads as
            // quiet yet never looks empty. Selected too: the screen names the selected pad, and
            // a brighter red here came close to the pads that play.
            (false, true, _) => return (MUTED_COLOR, MUTED),
            (true, _, false) => 0.0,
            (true, _, true) => 0.3,
            (false, _, false) => 0.35,
            (false, _, true) => 0.9,
        };
        // With pads soloed, the others are dim: they are not heard.
        let level = if !self.solo.is_empty() && !self.solo.contains(&index) {
            level * 0.3
        } else {
            level
        };
        (found.color, level)
    }

    /// The sequence the pads play has no hits yet.
    fn sequence_is_empty(&self) -> bool {
        let mut tracks = self.sequence().tracks.iter();
        tracks.all(|track| track.events.is_empty())
    }

    /// The pad has hits in the sequence, on any track.
    fn has_hits(&self, index: usize) -> bool {
        self.sequence().tracks.iter().any(|track| {
            track
                .events
                .iter()
                .any(|event| usize::from(event.pad) == index)
        })
    }

    /// While it plays: 1 on each beat, falling away before the next. None when stopped.
    fn beat_glow(&self) -> Option<f32> {
        if !self.playing() {
            return None;
        }
        let per_tick = pattern::frames_per_tick(self.sequence(), self.rate);
        let tick = self.position() as f64 / per_tick;
        let into = (tick % f64::from(PPQ)) / f64::from(PPQ);
        Some((0.35 + 0.65 * (1.0 - into * 2.0).max(0.0)) as f32)
    }

    /// How loud each step of the selected pad is, 0 for none.
    fn step_levels(&self) -> Vec<f32> {
        let mut steps = vec![0.0; (self.sequence().ticks() / (PPQ / 4)).max(1) as usize];
        for event in &self.sequence().tracks[self.selection.track].events {
            if usize::from(event.pad) == self.selection.pad
                && let Some(step) = steps.get_mut((event.tick / (PPQ / 4)) as usize)
            {
                *step = f32::from(event.velocity) / 127.0;
            }
        }
        steps
    }

    /// How many other sounds hit on each step: STEPS shows them as dots, so the whole beat
    /// shows while one sound is edited.
    fn others_at_steps(&self) -> Vec<u8> {
        let count = (self.sequence().ticks() / (PPQ / 4)).max(1) as usize;
        let mut pads = vec![Vec::new(); count];
        for (index, track) in self.sequence().tracks.iter().enumerate() {
            for event in &track.events {
                let pad = usize::from(event.pad);
                let mine = index == self.selection.track && pad == self.selection.pad;
                if let Some(here) = pads.get_mut((event.tick / (PPQ / 4)) as usize)
                    && !mine
                    && !here.contains(&(index, pad))
                {
                    here.push((index, pad));
                }
            }
        }
        pads.iter().map(|here| here.len().min(255) as u8).collect()
    }

    /// No sound hits in bar `bar` (from 0) of the sequence.
    pub(super) fn bar_empty(&self, bar: usize) -> bool {
        let long = self.bar_steps() as u32 * (PPQ / 4);
        let from = bar as u32 * long;
        (self.sequence().tracks.iter())
            .flat_map(|track| &track.events)
            .all(|event| event.tick < from || event.tick >= from + long)
    }

    pub fn pad_shown(&self, index: usize) -> Option<usize> {
        (index / PADS_PER_BANK == self.bank).then_some(index % PADS_PER_BANK)
    }
}

/// Half a second on, half off: a light waiting for you.
/// The touch screen's tab for a page of the device, where it has one.
fn touch_tab(screen: Screen) -> Option<crate::screen::os::Tab> {
    use crate::screen::os::Tab;
    Some(match screen {
        Screen::Home => Tab::Main,
        Screen::Sounds => Tab::Sounds,
        Screen::Sample | Screen::Chop => Tab::Sample,
        Screen::Pad => Tab::Program,
        Screen::Steps => Tab::Grid,
        Screen::Mix | Screen::Master => Tab::Mixer,
        Screen::Song => Tab::Song,
        _ => return None,
    })
}

/// Lines the names of undo steps up with the steps, from the end: a stack cleared or
/// trimmed elsewhere leaves names that no longer belong.
fn line_up(stack: &[Project], what: &mut Vec<&'static str>) {
    if what.len() > stack.len() {
        what.drain(..what.len() - stack.len());
    }
    while what.len() < stack.len() {
        what.insert(0, "change");
    }
}

/// An edit's name as UNDO says it.
fn undo_words(what: &'static str) -> &'static str {
    match what {
        "add" => "sound added",
        "add sounds" => "sounds added",
        "remove" => "sound removed",
        "put" => "sound put on a pad",
        "sequence" => "new sequence",
        "delete sequence" => "sequence deleted",
        "erase" => "erase",
        "copy" => "pad copy",
        "step" => "a step",
        "step value" => "a step's values",
        "double" => "bar copy",
        "paint" => "hits on the grid",
        "hits" => "layers by strength",
        "echo" => "echo",
        "fx" => "effect",
        "level" => "pad level",
        "gain" => "sound gain",
        "song" => "song order",
        "song repeats" => "song repeats",
        "moves" => "knob moves",
        "loop tempo" => "the beat's tempo, set by the loop",
        "meter" => "beats per bar",
        other => other,
    }
}

pub(crate) fn blink() -> bool {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    START.elapsed().as_millis() % 1000 < 500
}

/// A new project with the starter kit on its first sixteen pads.
fn fresh(folder: &Path) -> Project {
    let name = folder
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut project = Project::new(name);
    let _ = std::fs::create_dir_all(folder.join("audio"));
    let mut ids = Vec::new();
    for (index, made) in kit::starter().into_iter().enumerate() {
        let file = format!("audio/{}.wav", made.name);
        if files::write(&folder.join(&file), &made.audio, kit::RATE).is_err() {
            continue;
        }
        let id = project.add_sound(Sound {
            name: made.name.into(),
            file,
            frames: made.audio.len() as u64,
            rate: kit::RATE,
            bpm: None,
            key: None,
            origin: Origin::Kit,
        });
        ids.push(id);
        let layer = library::first_layer(id, &project.sounds[&id]);
        let selection = Selection {
            pad: index,
            ..Selection::default()
        };
        if let Some(pad) = selection.pad_mut(&mut project) {
            pad.layers = vec![layer];
            pad.choke = made.choke;
            pad.color = made.color;
        }
    }
    if let (Some(&first), Some(&last)) = (ids.first(), ids.last()) {
        project.came_together(first, last);
    }
    let _ = store::save(folder, &project);
    project
}

#[cfg(test)]
mod scale_tests {
    use super::{ROOTS, SCALES, note};

    #[test]
    fn every_scale_is_one_rising_octave_from_its_root() {
        for (name, steps) in SCALES {
            assert_eq!(steps[0], 0, "{name}");
            assert!(steps.windows(2).all(|pair| pair[0] < pair[1]), "{name}");
            assert!(*steps.last().unwrap() < 12, "{name}");
        }
    }

    #[test]
    fn the_root_moves_every_note_by_at_most_half_an_octave() {
        let minor = 0;
        assert_eq!(note(minor, 0, 0), 0);
        assert_eq!(note(minor, 0, 7), 12);
        // D minor: everything two semitones up.
        let d = ROOTS.iter().position(|root| *root == "D").unwrap();
        assert_eq!(note(minor, d, 0), 2);
        assert_eq!(note(minor, d, 2), 5);
        // A minor: three semitones down rather than nine up.
        let a = ROOTS.iter().position(|root| *root == "A").unwrap();
        assert_eq!(note(minor, a, 0), -3);
        for root in 0..ROOTS.len() {
            assert!((-6..=6).contains(&note(minor, root, 0)));
        }
    }
}

#[cfg(test)]
mod light_tests {
    use super::*;

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-lights-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        let wake: worker::Wake = Arc::new(|| {});
        App::new(&home, None, 48_000, &wake)
    }

    /// A key light's colour token, by its meaning in design.json, and how bright it is.
    fn light(app: &App, name: &str) -> (String, f32) {
        app.lights()
            .into_iter()
            .find(|(it, _)| *it == name)
            .map(|(_, level)| (crate::design::key_light(name), level))
            .unwrap()
    }

    /// Every key light has a meaning in design.json, and each screen key lights for its screen.
    #[test]
    fn every_key_light_has_a_meaning_and_screens_say_where_you_are() {
        let mut app = app();
        for (name, _) in app.lights() {
            crate::design::key_light(name);
        }
        app.press(Key::Open(Screen::Steps));
        assert_eq!(light(&app, "led-steps"), ("color.glow.white".into(), 1.0));
        assert_eq!(light(&app, "led-sounds").1, 0.0);
    }

    #[test]
    fn a_muted_pad_never_looks_empty() {
        let mut app = app();
        app.press(Key::Mute);
        assert_eq!(
            light(&app, "led-mute").0,
            "color.glow.navy",
            "MUTE lights blue"
        );
        app.press_pad(2, 100);
        assert_eq!(
            app.pad_light(2),
            (MUTED_COLOR, MUTED),
            "muted, in MUTE: dimmer than the rest"
        );
        assert!(
            app.pad_light(3).1 >= 0.5,
            "the pads that play are clearly brighter"
        );
        let name = app.pads()[3].layers[0].sound;
        let name = app.project.sounds[&name].name.clone();
        app.press_pad(3, 100);
        assert_eq!(app.page().hint, format!("{name} muted (2 muted)"));
        app.press_pad(3, 100);
        assert_eq!(app.page().hint, format!("{name} plays again (1 muted)"));
        app.press(Key::Mute);
        let (color, level) = app.pad_light(2);
        assert_eq!(color, MUTED_COLOR);
        assert!(level > 0.0, "still shows once MUTE is off");
        // Selected or not, it is far dimmer than every pad that plays, in MUTE and out of it.
        for selected in [2, 5] {
            app.select(selected);
            let muted = app.pad_light(2).1;
            for pad in (0..16).filter(|pad| *pad != 2 && *pad != 3) {
                let plays = app.pad_light(pad).1;
                assert!(plays >= muted * 2.5, "pad {pad}: {plays} against {muted}");
            }
        }
    }

    #[test]
    fn a_muted_pad_says_so_on_the_pages_that_work_on_it() {
        let mut app = app();
        app.press(Key::Mute);
        app.press_pad(2, 100);
        app.press(Key::Mute);
        let name = app.name();
        for screen in [Screen::Mix, Screen::Pad] {
            app.press(Key::Open(screen));
            assert_eq!(app.page().subject, format!("{name} (muted)"));
        }
        app.press(Key::Open(Screen::Steps));
        let subject = app.page().subject;
        assert!(
            subject.starts_with(&format!("{name} (muted), bar")),
            "{subject}"
        );
        app.select(3);
        assert!(!app.page().subject.contains("muted"), "only the muted pad");
    }

    #[test]
    fn a_hint_about_one_pad_goes_when_another_is_picked() {
        let mut app = app();
        app.press(Key::Open(Screen::Steps));
        app.press(Key::Bank);
        let page = app.page();
        assert!(page.hint.ends_with("Steps now for B01"), "{}", page.hint);
        assert!(page.said);
        // Another pad: the hint named B01, so it gives way to the page's own.
        app.select(PADS_PER_BANK + 1);
        let page = app.page();
        assert!(!page.hint.contains("B01"), "stale: {}", page.hint);
        assert!(!page.said);
        // Words that name no pad are true of any pad: they stay until their time is up.
        app.say("1 sound is missing. Find it in SOUNDS");
        app.select(2);
        app.select(3);
        assert_eq!(app.page().hint, "1 sound is missing. Find it in SOUNDS");
        // Said in the same move that picks the pad, it is about the new pad and stays.
        app.say("Hat is on A03");
        app.select(2);
        assert_eq!(app.page().hint, "Hat is on A03");
        app.select(3);
        assert_ne!(app.page().hint, "Hat is on A03");
        // The same when another sequence is picked.
        app.press(Key::Shift);
        app.press(Key::Seq);
        let name = app.sequence().name.clone();
        app.say(format!("{name} is new and empty"));
        assert_eq!(app.page().hint, format!("{name} is new and empty"));
        app.pick_sequence(0);
        assert_ne!(app.page().hint, format!("{name} is new and empty"));
    }

    #[test]
    fn soloed_pads_pulse_bright_and_stand_out() {
        let mut app = app();
        app.press(Key::Shift);
        app.press(Key::Mute);
        app.press_pad(4, 100);
        let soloed = app.pad_light(4).1;
        assert!(soloed >= 0.5, "a soloed pad is bright: {soloed}");
        assert!(app.pad_light(5).1 <= 0.1, "the rest stay faint");
        assert_ne!(app.pad_light(4).0, MUTED_COLOR, "solo never looks muted");
    }

    #[test]
    fn erase_lights_only_pads_with_hits() {
        let mut app = app();
        assert!(app.pad_light(0).1 > 0.0, "the starter kit's pads are lit");
        app.press(Key::Erase);
        assert_eq!(
            light(&app, "led-erase").0,
            "color.glow.red",
            "ERASE lights orange"
        );
        // A fresh sequence has no hits, so nothing would be erased.
        assert!((0..16).all(|pad| app.pad_light(pad).1 == 0.0));
    }

    #[test]
    fn record_is_orange_and_keeps_frames_coming_while_armed() {
        let mut app = app();
        assert!(!app.busy());
        app.press(Key::Record);
        assert_eq!(app.recording, Recording::Armed);
        assert_eq!(light(&app, "led-record").0, "color.glow.red");
        assert!(app.busy(), "its blink needs frames");
    }

    #[test]
    fn copy_blinks_the_pad_being_copied() {
        let mut app = app();
        app.press(Key::Copy);
        let selected = app.selection.pad % PADS_PER_BANK;
        assert_eq!(app.pad_light(selected).0, 3);
        assert!(app.busy());
    }

    #[test]
    fn steps_light_in_the_pads_colour_with_the_chosen_step_faint() {
        let mut app = app();
        let color = app.pad().unwrap().color;
        app.press(Key::Open(Screen::Steps));
        assert_eq!(
            app.pad_light(0),
            (color, 0.15),
            "the chosen step, still empty"
        );
        app.push_select();
        let (lit, level) = app.pad_light(0);
        assert_eq!(lit, color);
        assert!(level > 0.15);
        assert_eq!(app.pad_light(1).1, 0.0);
    }

    #[test]
    fn a_new_beat_starts_from_the_beat_page_the_last_row_of_song_opens() {
        let mut app = app();
        let was = app.folder.clone();
        app.press(Key::Open(Screen::Song));
        app.turn_select(20);
        app.push_select();
        assert_eq!(app.screen, Screen::Beats);
        let crate::screen::Body::List { rows, at } = app.page().body else {
            panic!("BEAT is a list");
        };
        assert_eq!(at, 0, "SELECT starts on Saved");
        let names: Vec<_> = rows[1..3].iter().map(|row| row.0.as_str()).collect();
        assert_eq!(names, ["New beat", "Export a sound file"]);
        // The open beat is named once, in the list of beats, not on the Saved row too.
        let named = rows.iter().filter(|row| row.0 == app.project.name);
        assert_eq!(named.count(), 1);
        assert!(rows.iter().any(|row| row.1 == "open now"));
        app.press(Key::Back);
        assert_eq!(app.screen, Screen::Song, "BACK goes where BEAT came from");
        app.turn_select(20);
        app.push_select();
        app.turn_select(1);
        app.push_select();
        assert_eq!(app.folder, was, "a new beat asks first");
        assert!(app.page().hint.contains("Push again"));
        app.push_select();
        assert_ne!(app.folder, was, "a new beat, in its own folder");
        assert_eq!(app.screen, Screen::Home);
        let _ = std::fs::remove_dir_all(&app.folder);
    }

    #[test]
    fn back_leaves_fx_pads_like_every_other_pad_mode() {
        let mut app = app();
        app.press(Key::Fx);
        assert!(app.xy);
        app.press(Key::Back);
        assert!(!app.xy);
        assert_eq!(app.page().hint, "The pads play again");
    }

    #[test]
    fn snap_shows_first_then_says_what_the_next_press_gives() {
        let mut app = app();
        app.grid = TIMINGS[1].1;
        app.press(Key::Tc);
        assert_eq!(app.grid, TIMINGS[1].1, "the first press only shows it");
        assert_eq!(
            app.page().hint,
            "Snap 1/16: recorded hits land on the grid. SNAP again: next size, then off"
        );
        app.press(Key::Tc);
        assert_eq!(
            app.page().hint,
            "Snap 1/16 triplets (swingy 3s). SNAP again: 1/32"
        );
        app.press(Key::Tc);
        app.press(Key::Tc);
        assert_eq!(app.page().hint, "Snap off. SNAP again: 1/8");
        // Once something else is said, the next press shows it again first.
        app.say("Something else");
        app.press(Key::Tc);
        assert_eq!(app.grid, 0);
    }

    #[test]
    fn the_tempo_knob_turns_slower_than_the_others() {
        let mut app = app();
        app.set_shift(true);
        assert_eq!(app.dials()[0].name, "Tempo");
        assert!(app.dial_reach(0) < 0.5);
        assert_eq!(app.dial_reach(1), 1.0, "swing turns as usual");
        app.set_shift(false);
        assert_eq!(app.dial_reach(0), 1.0);
    }

    #[test]
    fn shift_snap_puts_select_on_swing_without_changing_it() {
        let mut app = app();
        let (tempo, swing) = (app.sequence().tempo, app.sequence().swing);
        app.press(Key::Shift);
        app.press(Key::Tc);
        assert_eq!(app.screen, Screen::Tempo);
        assert_eq!(app.sequence().swing, swing, "opening it changes nothing");
        let page = app.page();
        assert_eq!(page.focus, Some(1), "Swing is framed");
        assert!(page.hint.contains("SELECT turns swing"), "{}", page.hint);
        app.turn_select(3);
        assert!((app.sequence().swing - (swing + 0.03)).abs() < 1e-9);
        assert_eq!(app.sequence().tempo, tempo, "SELECT leaves the tempo alone");
        app.message = None;
        assert!(app.page().hint.starts_with("SELECT: swing"));
        // SHIFT + SNAP again, or SHIFT + METRONOME: SELECT back on the tempo.
        app.press(Key::Shift);
        app.press(Key::Tc);
        assert_eq!(app.screen, Screen::Tempo);
        assert_eq!(app.page().focus, None);
        app.turn_select(2);
        assert_eq!(app.sequence().tempo, tempo + 2.0);
        app.press(Key::Shift);
        app.press(Key::Tc);
        app.press(Key::Shift);
        app.press(Key::Click);
        assert_eq!(app.screen, Screen::Tempo);
        assert!(!app.swing_selected());
        // Swing stays from straight to 75%.
        app.press(Key::Shift);
        app.press(Key::Tc);
        app.turn_select(-90);
        assert_eq!(app.sequence().swing, 0.5);
        app.turn_select(90);
        assert_eq!(app.sequence().swing, 0.75);
        // Leaving the page lets go of Swing.
        app.press(Key::Back);
        app.tick();
        app.press(Key::Tap);
        assert!(!app.swing_selected());
    }

    #[test]
    fn a_tapped_shift_spent_on_a_knob_leaves_the_next_pad_alone() {
        let mut app = app();
        app.press(Key::Open(Screen::Steps));
        app.press(Key::Shift);
        app.press_pad(3, 100);
        assert_eq!(app.selection.pad, 3, "SHIFT + pad picks the sound");
        // Tap SHIFT, turn Bars, then press a pad: a step, the sound stays the one edited.
        app.press(Key::Shift);
        app.nudge(2, 1.0);
        app.nudge(2, 1.0);
        assert!(app.shift, "the knob keeps its SHIFT value while it turns");
        app.press_pad(12, 100);
        assert_eq!(app.selection.pad, 3);
        assert!(!app.shift);
        assert!(app.page().note.starts_with("A04"));
    }

    #[test]
    fn snap_and_a_push_fix_one_pad_and_shift_push_every_pad_at_once() {
        let mut app = app();
        let late = |pad| Event {
            tick: 7,
            pad,
            velocity: 100,
            tune: 0,
            length: PPQ / 4,
            chance: 100,
            ratchet: 1,
            shape: Default::default(),
        };
        app.select(1);
        app.sequence_mut_for_test().tracks[0].events = vec![late(1), late(2)];
        app.press(Key::Tc);
        let hint = app.page().hint;
        assert_eq!(
            hint,
            "Snap 1/16. Push SELECT: snap A02's hits. SHIFT + push: every pad"
        );
        assert!(crate::screen::fits_hint(&hint));
        app.push_select();
        let ticks: Vec<_> = app.sequence().tracks[0]
            .events
            .iter()
            .map(|event| (event.pad, event.tick))
            .collect();
        assert!(
            ticks.contains(&(1, 0)) && ticks.contains(&(2, 7)),
            "{ticks:?}"
        );
        app.undo(true);
        app.press(Key::Back);
        app.say("Something else");
        app.press(Key::Tc);
        app.set_shift(true);
        app.push_select();
        app.set_shift(false);
        assert!(
            app.sequence().tracks[0]
                .events
                .iter()
                .all(|event| event.tick == 0),
            "every pad's hits snap"
        );
        assert!(app.page().hint.contains("Every pad"));
        app.undo(true);
        assert!(
            app.sequence().tracks[0]
                .events
                .iter()
                .all(|event| event.tick == 7),
            "one UNDO takes it all back"
        );
    }

    #[test]
    fn the_screen_names_the_device_s_own_controls() {
        let mut app = app();
        assert!(app.page().hint.contains("STEPS"), "Home says where to go");
        app.press(Key::Open(Screen::Steps));
        let page = app.page();
        assert!(page.subject.ends_with("bar 1 of 1"), "{}", page.subject);
        assert!(page.hint.starts_with("Pads are the steps"));
        app.press(Key::Back);
        app.press(Key::Bank);
        let page = app.page();
        assert_eq!(page.title, "BANK B");
        let crate::screen::Body::Words { big, small } = page.body else {
            panic!("an empty bank says so");
        };
        assert_eq!(big, "Bank B is empty");
        assert_eq!(small, "BANK goes back to A", "only bank A has sounds");
        app.press(Key::Fx);
        assert_eq!(app.page().title, "FX PADS");
    }

    #[test]
    fn steps_on_an_empty_pad_say_how_to_pick_a_sound_instead_of_adding_silent_hits() {
        let mut app = app();
        app.select(4 * PADS_PER_BANK);
        app.press(Key::Open(Screen::Steps));
        assert_eq!(
            app.page().hint,
            "E01 is empty. BANK to a pad with a sound for the steps"
        );
        app.press_pad(0, 100);
        app.release_pad(0);
        app.push_select();
        assert!(app.sequence().tracks[0].events.is_empty(), "no silent hits");
        assert!(app.page().hint.starts_with("E01 is empty"));
        // In a bank with sounds, SHIFT + a pad gives the steps one.
        app.select(15);
        app.edit_pad("clear", |pad| pad.layers.clear());
        app.message = None;
        assert_eq!(
            app.page().hint,
            "A16 is empty. SHIFT + pad picks a sound for the steps"
        );
        app.shift = true;
        app.press_pad(0, 100);
        app.shift = false;
        app.release_pad(0);
        assert!(!app.page().hint.contains("is empty"), "{}", app.page().hint);
        app.press_pad(4, 100);
        app.release_pad(4);
        assert_eq!(app.sequence().tracks[0].events.len(), 1);
    }

    #[test]
    fn select_steps_the_tempo_on_its_page() {
        let mut app = app();
        app.press(Key::Shift);
        app.press(Key::Click);
        let tempo = app.sequence().tempo;
        app.turn_select(2);
        assert_eq!(app.sequence().tempo, tempo.floor() + 2.0);
        app.shift = true;
        app.turn_select(-1);
        assert!((app.sequence().tempo - (tempo.floor() + 1.9)).abs() < 0.01);
        assert!(!app.page().hint.contains("arrows"));
        // SHIFT + push sets the count-in; it never makes the turns tenths.
        app.push_select();
        assert!(app.page().hint.starts_with("Count-in 1 bar"));
        app.shift = false;
        app.turn_select(1);
        assert!((app.sequence().tempo - (tempo.floor() + 2.0)).abs() < 0.01);
    }
}

#[cfg(test)]
mod swarm_tests {
    use super::*;
    use crate::project::model::{Length, Move};

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-swarm-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        let wake: worker::Wake = Arc::new(|| {});
        App::new(&home, None, 48_000, &wake)
    }

    #[test]
    fn the_bars_knob_keeps_a_32_bar_sequence() {
        let mut app = app();
        app.sequence_mut_for_test().length = Length::Bars(32);
        app.screen = Screen::Tempo;
        let share = app.dials()[2].share;
        app.set_dial(2, f64::from(share));
        assert_eq!(app.sequence().length, Length::Bars(32));
        app.set_dial(2, 1.0);
        assert_eq!(app.sequence().length, Length::Bars(64));
    }

    #[test]
    fn a_new_sequence_has_no_recorded_knob_moves() {
        let mut app = app();
        app.sequence_mut_for_test().moves.push(Move {
            tick: 0,
            knob: 0,
            value: 0.2,
        });
        app.new_sequence(false);
        assert!(app.project.sequences.last().unwrap().moves.is_empty());
        assert_eq!(app.project.sequences[0].moves.len(), 1);
    }

    #[test]
    fn shrinking_bars_keeps_select_inside_the_sequence() {
        let mut app = app();
        app.sequence_mut_for_test().length = Length::Bars(4);
        app.press(Key::Open(Screen::Steps));
        app.row = 60;
        app.edit_sequence("bars", |one| one.length = Length::Bars(1));
        assert!(app.row < 16, "{}", app.row);
    }

    #[test]
    fn back_from_beat_goes_to_the_page_it_was_opened_from() {
        let mut app = app();
        app.press(Key::Open(Screen::Steps));
        app.press(Key::Shift);
        app.press(Key::Open(Screen::Song));
        assert_eq!(app.screen, Screen::Beats);
        app.row = 2;
        app.push_select();
        assert_eq!(app.screen, Screen::Export);
        app.press(Key::Back);
        assert_eq!(
            (app.screen, app.row),
            (Screen::Beats, 2),
            "EXPORT goes back to BEAT"
        );
        app.press(Key::Back);
        assert_eq!(app.screen, Screen::Steps);
    }

    #[test]
    fn shift_song_saves_and_every_screen_says_so() {
        let mut app = app();
        app.set_level(0.3);
        assert_eq!(app.page().saved, "Saving");
        app.press(Key::Shift);
        app.press(Key::Open(Screen::Song));
        assert_eq!(app.page().saved, "Saved");
        assert_eq!(app.screen, Screen::Beats, "SAVE shows BEAT");
        let page = app.page();
        assert!(page.hint.starts_with(&format!(
            "{} is saved. Turn SELECT to Export",
            app.project.name
        )));
        let crate::screen::Body::List { rows, .. } = page.body else {
            panic!("BEAT is a list");
        };
        assert_eq!(rows[0].0, "Saved");
        // The open beat is named once, on its own row and in the title.
        assert_eq!(rows[0].1, "by itself, as you go");
        // With the touch screen up, SAVE opens its Beat sheet instead.
        app.open_os();
        app.press(Key::Shift);
        app.press(Key::Open(Screen::Song));
        assert!(app.project_sheet.is_some());
    }

    #[test]
    fn a_knob_turned_with_shift_says_what_it_set_after_shift_is_up() {
        let mut app = app();
        app.shift = true;
        app.set_dial(0, 0.35);
        app.shift = false;
        let popup = app.page().popup.unwrap();
        assert_eq!(
            (popup.name.as_str(), popup.value.as_str()),
            ("Tempo", "110")
        );
        // A click of the knob, as the device turns it, says so too.
        app.shift = true;
        app.nudge(0, -1.0);
        app.shift = false;
        let popup = app.page().popup.unwrap();
        assert_eq!(popup.value, "109");
        assert_eq!(popup.knob, 0, "the first knob's colour");
    }

    #[test]
    fn erase_held_while_pads_are_pressed_ends_when_let_go_and_a_tap_keeps_it_on() {
        let mut app = app();
        app.press(Key::Erase);
        app.let_go(Key::Erase);
        assert!(app.erase, "pressed and let go alone: it stays on");
        app.press(Key::Erase);
        assert!(!app.erase, "pressed again: off");
        app.press(Key::Erase);
        app.press_pad(0, 100);
        app.release_pad(0);
        assert!(app.erase, "still held");
        app.let_go(Key::Erase);
        assert!(!app.erase, "held while a pad was pressed: let go, it ends");
    }

    #[test]
    fn shift_record_records_after_a_count_in_whatever_the_setting() {
        let mut app = app();
        app.count_first = false;
        app.press(Key::Shift);
        app.press(Key::Record);
        assert_eq!(app.recording, Recording::On);
        assert!(app.counting_in(), "a bar of clicks first");
        assert!(!app.count_first, "the TEMPO page's setting stays");
    }

    #[test]
    fn shift_pad_on_steps_picks_the_sound_even_while_erase_is_on() {
        let mut app = app();
        app.press(Key::Open(Screen::Steps));
        app.press(Key::Erase);
        app.press(Key::Shift);
        assert_ne!(
            app.pad_role(),
            PadRole::Clear,
            "SHIFT + pad on STEPS never clears"
        );
        app.press_pad(1, 100);
        assert_eq!(
            app.selection.pad % PADS_PER_BANK,
            1,
            "it picked the pad's sound"
        );
        assert!(app.erase, "ERASE stays for the steps");
    }

    #[test]
    fn the_fader_names_the_pad_it_sets() {
        let mut app = app();
        app.set_fader(0.5);
        let popup = app.page().popup.unwrap();
        assert_eq!(popup.name, "Pad A01 level (main volume 100%)");
        assert_eq!(popup.value, "50%");
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-undo-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        let wake: worker::Wake = Arc::new(|| {});
        App::new(&home, None, 48_000, &wake)
    }

    #[test]
    fn a_sound_undone_while_it_waits_for_a_pad_is_not_placed() {
        let mut app = app();
        let file =
            std::env::temp_dir().join(format!("sampler-undo-wait-{}.wav", std::process::id()));
        let mut wav = Vec::new();
        for part in [
            &b"RIFF"[..],
            &1036u32.to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
        ] {
            wav.extend_from_slice(part);
        }
        for part in [1u16, 1].map(u16::to_le_bytes) {
            wav.extend_from_slice(&part);
        }
        for part in [48_000u32, 96_000].map(u32::to_le_bytes) {
            wav.extend_from_slice(&part);
        }
        for part in [2u16, 16].map(u16::to_le_bytes) {
            wav.extend_from_slice(&part);
        }
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&1000u32.to_le_bytes());
        wav.extend((0..500i16).flat_map(|at| (at * 50).to_le_bytes()));
        std::fs::write(&file, wav).unwrap();
        app.add_files(vec![file.clone()]);
        let start = Instant::now();
        while app.pending.fresh.is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "the sound never came in"
            );
            std::thread::sleep(Duration::from_millis(5));
            app.tick();
        }
        let id = app.pending.fresh.unwrap().id;
        app.undo(true);
        assert!(!app.project.sounds.contains_key(&id));
        // REC on SAMPLE would put the waiting sound on the next pad: it is gone, so nothing.
        assert!(!app.keep_take_on_next_pad());
        assert!(
            app.pads()
                .iter()
                .all(|pad| pad.layers.iter().all(|layer| layer.sound != id))
        );
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn each_press_is_its_own_undo_step() {
        let mut app = app();
        app.select(0);
        app.edit_pad("mute", |pad| pad.mute = true);
        app.select(1);
        app.edit_pad("mute", |pad| pad.mute = true);
        app.undo(true);
        assert!(app.pads()[0].mute);
        assert!(!app.pads()[1].mute);
        app.undo(true);
        assert!(!app.pads()[0].mute);
    }

    #[test]
    fn a_turn_joins_up_but_not_across_pads() {
        let mut app = app();
        app.select(0);
        app.set_level(0.5);
        app.set_level(0.4);
        app.select(1);
        app.set_level(0.3);
        app.undo(true);
        assert_eq!(app.pads()[0].level, 0.4);
        app.undo(true);
        assert_ne!(app.pads()[0].level, 0.4);
        assert_ne!(app.pads()[0].level, 0.5);
    }

    #[test]
    fn undo_says_what_it_took_back_and_where() {
        let mut app = app();
        app.select(2);
        app.edit_pad("mute", |pad| pad.mute = true);
        app.undo(true);
        assert_eq!(app.page().hint, "Undone: mute on pad A03");
        app.undo(false);
        assert_eq!(app.page().hint, "Redone: mute on pad A03");
        // A change in another sequence brings it into view, and says so.
        app.new_sequence(false);
        app.selection.sequence = 0;
        app.set_tempo(101.0);
        app.selection.sequence = 1;
        app.undo(true);
        let first = app.project.sequences[0].name.clone();
        assert_eq!(
            app.page().hint,
            format!("Undone: tempo in {first}, shown now")
        );
        assert_eq!(app.selection.sequence, 0);
        app.undo(true);
        assert_eq!(app.page().hint, "Undone: new sequence");
        assert_eq!(app.project.sequences.len(), 1);
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;
    use crate::project::model::Event;

    fn app() -> App {
        let home = std::env::temp_dir().join(format!(
            "sampler-fit-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        let wake: worker::Wake = Arc::new(|| {});
        App::new(&home, None, 48_000, &wake)
    }

    /// Every words line of the page that is cut short: hint, knob names and values, the big
    /// value, the banner and the header. A sound's long name in a list may be cut; these not.
    fn cut(app: &mut App) -> Vec<String> {
        let page = app.page();
        let mut words: Vec<String> = vec![page.hint.clone(), page.title.clone(), page.note.clone()];
        for dial in &page.dials {
            words.push(dial.name.to_owned());
            words.push(dial.value.clone());
        }
        if let Some(popup) = &page.popup {
            words.push(popup.name.clone());
            words.push(popup.value.clone());
        }
        if let Some((what, leave)) = &page.banner {
            words.push(what.to_uppercase());
            words.push(leave.clone());
        }
        crate::screen::cut_words(&page)
            .into_iter()
            .filter(|one| words.contains(one))
            .map(|one| format!("{:?}: {one}", app.screen))
            .collect()
    }

    /// The device has no BACK key and its record key is printed RECORD: the words on the
    /// screen name the "<" it shows, and a click on it leaves the mode.
    #[test]
    fn a_banner_names_only_what_is_on_the_device() {
        let mut app = app();
        app.press(Key::Open(Screen::Sample));
        assert!(app.page().hint.starts_with("RECORD or push SELECT"));
        app.press(Key::Open(Screen::Sounds));
        app.turn_select(2);
        app.push_select();
        assert!(app.placing.is_some(), "a sound waits for its pad");
        let page = app.page();
        let (_, leave) = page.banner.clone().expect("the waiting sound is named");
        assert!(leave.ends_with("<: cancel"), "{leave}");
        assert!(!leave.contains("BACK"));
        assert!(crate::screen::shows_back(&page));
        app.click_screen(0.02, 0.05);
        assert!(app.placing.is_none(), "the < on the banner cancels");
        assert_eq!(app.screen, Screen::Sounds, "one step back, not two");
        // At HOME the header has no "<"; a banner that names it shows it, and it works.
        app.turn_select(2);
        app.push_select();
        app.screen = Screen::Home;
        let page = app.page();
        assert!(!page.back && crate::screen::shows_back(&page));
        app.click_screen(0.02, 0.05);
        assert!(app.placing.is_none());
    }

    #[test]
    fn no_page_cuts_its_words_short() {
        let mut app = app();
        // A beat with hits on five pads, two sequences and a song.
        let hit = |pad, tick| Event {
            tick,
            pad,
            velocity: 100,
            tune: 0,
            length: PPQ / 4,
            chance: 100,
            ratchet: 1,
            shape: Default::default(),
        };
        app.sequence_mut_for_test().tracks[0].events =
            (0..5).map(|pad| hit(pad, u32::from(pad) * PPQ)).collect();
        app.press(Key::Shift);
        app.press(Key::Seq);
        app.push_select();
        // Two parts in the song.
        app.press(Key::Open(Screen::Song));
        app.push_select();
        app.push_select();
        app.press(Key::Back);
        assert!(!app.project.song.is_empty());
        let mut found = Vec::new();
        let screens = [
            Screen::Home,
            Screen::Sounds,
            Screen::Sample,
            Screen::Chop,
            Screen::Pad,
            Screen::Steps,
            Screen::Mix,
            Screen::Song,
            Screen::Master,
            Screen::Tempo,
            Screen::Notes,
            Screen::Repeat,
            Screen::Export,
            Screen::Beats,
        ];
        for screen in screens {
            app.screen = screen;
            app.row = 0;
            if screen == Screen::Notes {
                app.scale = Some(0);
            }
            let rows = app.count().clamp(1, 24);
            for row in 0..rows {
                app.row = row;
                for shift in [false, true] {
                    app.shift = shift;
                    app.message = None;
                    found.extend(cut(&mut app));
                    for knob in [
                        0,
                        1,
                        2,
                        3,
                        pages::FADER,
                        pages::GAIN,
                        pages::SHIFTED,
                        pages::SHIFTED + 2,
                    ] {
                        app.popup = Some((knob, Instant::now()));
                        found.extend(cut(&mut app));
                    }
                    app.popup = None;
                }
            }
            app.shift = false;
        }
        // The REPEAT rates, each on its knob.
        app.screen = Screen::Repeat;
        for step in 0..8 {
            app.set_dial(0, f64::from(step) / 7.0);
            found.extend(cut(&mut app));
        }
        // Answers to keys, said on the hint line: each key, then a pad, then UNDO, on the
        // pages people play from.
        let keys = [
            Key::Tap,
            Key::Bank,
            Key::Repeat,
            Key::Levels,
            Key::Notes,
            Key::Mute,
            Key::Erase,
            Key::Record,
            Key::Overdub,
            Key::Fx,
            Key::Auto,
            Key::Full,
            Key::Tc,
            Key::Seq,
            Key::Copy,
            Key::Click,
        ];
        for page in [Screen::Home, Screen::Steps] {
            for shift in [false, true] {
                for key in keys {
                    app.press(Key::Stop);
                    app.press(Key::Back);
                    app.press(Key::Back);
                    app.screen = page;
                    app.select(1);
                    app.shift = shift;
                    app.press(key);
                    found.extend(cut(&mut app));
                    app.press_pad(2, 100);
                    found.extend(cut(&mut app));
                    app.press(Key::Undo);
                    found.extend(cut(&mut app));
                }
            }
        }
        found.sort();
        found.dedup();
        assert!(found.is_empty(), "cut short:\n{}", found.join("\n"));
    }
}

#[cfg(test)]
mod touch_tests {
    use super::*;
    use crate::audio::engine::{Engine, engine};

    fn app() -> (App, Engine) {
        let home = std::env::temp_dir().join(format!(
            "sampler-touch-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        let wake: worker::Wake = Arc::new(|| {});
        let (remote, engine) = engine(48_000);
        (App::new(&home, Some(remote), 48_000, &wake), engine)
    }

    /// The loudest thing that comes out of the speakers over the next tenth of a second.
    fn heard(engine: &mut Engine) -> f32 {
        let mut output = vec![[0.0f32; 2]; 4800];
        engine.process(&mut output);
        output
            .iter()
            .flatten()
            .fold(0.0, |peak, x| peak.max(x.abs()))
    }

    #[test]
    fn a_touch_is_heard_and_with_the_sounds_setting_off_nothing_is_sent() {
        let (mut app, mut engine) = app();
        assert_eq!(heard(&mut engine), 0.0);
        app.touch(Touch::KeyDown, 1.0, 0.0, 0.0);
        assert!(heard(&mut engine) > 0.05);
        app.set_setting(0, false);
        for touch in [Touch::KeyDown, Touch::PadDown, Touch::Slide, Touch::Land] {
            app.touch(touch, 1.0, -0.5, 0.3);
        }
        assert_eq!(heard(&mut engine), 0.0);
    }

    #[test]
    fn the_devices_own_sounds_never_reach_what_is_recorded_from_the_output() {
        let (mut app, mut engine) = app();
        app.send(Command::Listen(true));
        app.touch(Touch::CapDown, 1.0, 0.0, 0.0);
        assert!(heard(&mut engine) > 0.05);
        let recorded = app.remote.as_mut().unwrap().heard();
        assert!(!recorded.is_empty());
        assert!(recorded.iter().flatten().all(|x| *x == 0.0));
    }
}
