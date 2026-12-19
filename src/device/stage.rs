//! The device as it stands in front of you: what is under the pointer, what is
//! pressed, how far every knob is turned and which lights are on.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::LazyLock;

use glam::{Mat4, Vec2, Vec3, Vec4};

use super::camera::{Pose, View};
use super::hand::{Grip, Hand};
use super::model::{Model, Part};
use super::motion::{Feel, Press, Spring};
use super::render::{Finish, PartState, Placement};
use crate::app::{App, Key, Screen};
use crate::design;

const KEY: (Feel, f64, f64) = (
    Feel {
        stiffness: 3400.0,
        damping: 88.0,
    },
    0.0016,
    0.55,
);
const PAD: (Feel, f64, f64) = (
    Feel {
        stiffness: 3000.0,
        damping: 80.0,
    },
    0.0022,
    0.7,
);
/// SELECT's push, the only knob that presses in: a little deeper than a key, as its dish says.
const PUSH: (Feel, f64, f64) = (
    Feel {
        stiffness: 3400.0,
        damping: 88.0,
    },
    0.0018,
    0.5,
);
/// How far a pad tips toward the edge it is hit on, at full depth (radians): silicone gives
/// more under the finger than across the pad.
const LEAN: f32 = 0.045;
/// How deep the softest and the hardest hit go, as shares of a pad's full travel.
const SOFT_HIT: f64 = 0.55;
const HARD_HIT: f64 = 1.1;
/// How hard a full-strength hit knocks the device in the hand, as spin (rad/s) per metre the
/// pad is from its middle: about half a degree for a corner pad.
const KNOCK: f32 = 3.0;
/// What a full-strength pad hit pushes into the device on the table: straight down (m/s),
/// and as a tip toward the pad (rad/s per metre it is from the middle). The feet give a
/// fifth of a millimetre and a tenth of a degree, no more: it is a kilo of aluminium.
const THUD: (f32, f32) = (0.018, 1.4);
/// Softer hits than this share of full strength move nothing but the pad.
const THUD_FROM: f32 = 0.45;
/// A key pressed home pushes this share of a hard pad hit into the feet.
const KEY_THUD: f32 = 0.15;
/// How far the viewer's head swings round what the pointer is on, with the pointer at the
/// window's side and at its top or bottom (radians): enough to show that knobs stand up.
const HEAD: Vec2 = Vec2::new(0.045, 0.03);
/// The head follows the pointer softly and never swings past.
const LEAN_IN: Feel = Feel {
    stiffness: 60.0,
    damping: 15.5,
};
/// Switched on, the lights take this long to come up across the device (s); switched off,
/// this long to die.
const POWER: (f32, f32) = (0.7, 0.3);
/// How much of the device's width is coming on at one moment.
const POWER_EDGE: f32 = 0.4;
/// How much brighter a knob's ring or the fader's dots glow while held.
const HELD_GLOW: f32 = 1.6;
const TURN: Feel = Feel {
    stiffness: 1500.0,
    damping: 70.0,
};
const LIGHT: Feel = Feel {
    stiffness: 1400.0,
    damping: 64.0,
};
/// A setting knob snapping round to its other side: quick, with a little overshoot.
const TWIST: Feel = Feel {
    stiffness: 700.0,
    damping: 40.0,
};
/// How far round a setting knob's dots reach, and how many there are.
const DIAL_SWEEP: f32 = PI * 4.0 / 3.0;
const DOTS: usize = 7;
const DOT_GLOW: f32 = 1.7;
/// A tap shorter than this still goes all the way down.
const TAP: f64 = 0.045;
/// How far the fader slides, in metres.
const SLIDE: f32 = 0.0336;
/// How deep the rims are that lead down to the front wall and round to the back (m).
const FRONT_RIM: f32 = 0.016;
const BACK_RIM: f32 = 0.01;
/// How far the last setting knob's name runs right of its dots (m).
const NAME_REACH: f32 = 0.015;
/// Clicks this far outside a control still count as on it: past half the widest gap on the deck
/// (about 3.5 mm between the pads' faces), so a click between two keys or pads never falls through.
const MARGIN: f32 = 0.002;
const SWEEP: f32 = PI * 5.0 / 3.0;
const FLASH_DECAY: f32 = 9.0;

/// The accent orange, green, blue and white, as light: the design's glow colours.
static COLORS: LazyLock<[Vec3; 4]> = LazyLock::new(|| ["red", "green", "navy", "white"].map(glow));
/// The warm white of the level meter, the gain ring and a lit setting dot.
static WARM: LazyLock<Vec3> = LazyLock::new(|| glow("warm"));

/// A pad's light in its colour. White would vanish into the white pad it sits on, so a white
/// pad's light is the warm white instead, which still shows against it.
fn pad_glow(color: u8) -> Vec3 {
    match usize::from(color) % 4 {
        3 => *WARM,
        index => COLORS[index],
    }
}

fn glow(name: &str) -> Vec3 {
    Vec3::from(design::linear(&format!("color.glow.{name}")))
}

pub const KNOBS: [&str; 6] = ["speed", "pitch", "space", "volume", "select", "gain"];
pub const VOLUME: usize = 3;
pub const SELECT: usize = 4;
/// REC GAIN on the back.
pub const GAIN: usize = 5;
pub const SETTINGS: [&str; 5] = ["sounds", "feel", "lights", "screen", "zoom"];
/// The camera: critically damped, so it arrives quickly and never swings past.
const VIEW: Feel = Feel {
    stiffness: 120.0,
    damping: 22.0,
};
/// The connections on the back that answer a press.
pub const PORTS: [&str; 9] = [
    "sync", "midi-out", "midi-in", "out-l", "out-r", "in-l", "in-r", "usb", "power",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Key(Key),
    Pad(usize),
    Knob(usize),
    Fader,
    Screen,
    /// One of the setting knobs on the front.
    Setting(usize),
    /// A connection on the back.
    Port(usize),
}

/// A control under the pointer, and where on it: 0 to 1 across and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub control: Control,
    pub at: Vec2,
}

struct Target {
    control: Control,
    part: usize,
    min: Vec3,
    max: Vec3,
}

struct Light {
    part: usize,
    color: Vec3,
    level: Spring,
    flash: f32,
}

pub struct Stage {
    parts: Vec<Part>,
    targets: Vec<Target>,
    presses: HashMap<usize, Press>,
    /// Where each pad was last hit, from its middle (-0.5 to 0.5 across and down), and the
    /// middle it tips round, in its own frame.
    leans: HashMap<usize, (Vec2, Vec3)>,
    turns: [Spring; 6],
    /// How far round each setting knob is, 0 off to 1 on.
    twists: [Spring; SETTINGS.len()],
    bright: bool,
    pub hand: Hand,
    view: View,
    from: Pose,
    blend: Spring,
    /// Where the viewer's head leans, after the pointer: -1 to 1 right and up from the
    /// middle of the window.
    head: [Spring; 2],
    /// Where the pointer is in the window (0 to 1 across and down), if it is in it.
    pointer: Option<Vec2>,
    /// How far the power has come up, 0 dark to 1 on, and whether it is switched on.
    power: (f32, bool),
    slide: Spring,
    lights: HashMap<String, Light>,
    meter: [f32; 2],
    min: Vec3,
    max: Vec3,
    screen: (Vec3, Vec3),
    /// The knob or fader held in the hand, which glows brighter while it is.
    held: Option<Control>,
    /// Steps Select has been turned; it goes round for ever.
    pub selected: i32,
    /// The body's own extent, without the knobs and jacks standing off it.
    frame: (Vec3, Vec3),
    /// The setting knobs and their dots, which the front view comes close to.
    settings: Option<(Vec3, Vec3)>,
    /// The connections, which the back view comes close to.
    ports: Option<(Vec3, Vec3)>,
    /// How each part's surface is drawn: its lamp and finish, as the renderer reads them.
    looks: Vec<(Vec4, Vec4)>,
}

fn key(name: &str) -> Option<Key> {
    Some(match name {
        "undo" => Key::Undo,
        "redo" => Key::Redo,
        "tap" => Key::Tap,
        "sounds" => Key::Open(Screen::Sounds),
        "sample" => Key::Open(Screen::Sample),
        "chop" => Key::Open(Screen::Chop),
        "pad" => Key::Open(Screen::Pad),
        "steps" => Key::Open(Screen::Steps),
        "mix" => Key::Open(Screen::Mix),
        "song" => Key::Open(Screen::Song),
        "bank" => Key::Bank,
        "repeat" => Key::Repeat,
        "levels" => Key::Levels,
        "notes" => Key::Notes,
        "mute" => Key::Mute,
        "erase" => Key::Erase,
        "record" => Key::Record,
        "overdub" => Key::Overdub,
        "stop" => Key::Stop,
        "play" => Key::Play,
        "shift" => Key::Shift,
        "fx" => Key::Fx,
        "auto" => Key::Auto,
        "full" => Key::Full,
        "tc" => Key::Tc,
        "seq" => Key::Seq,
        "copy" => Key::Copy,
        "click" => Key::Click,
        _ => return None,
    })
}

/// One line on what a control does, for the screen while the pointer rests on it.
pub fn help(control: Control) -> &'static str {
    match control {
        Control::Key(key) => match key {
            Key::Open(Screen::Sounds) => "SOUNDS: everything you added. Drop a song to split it",
            Key::Open(Screen::Sample) => "SAMPLE: record from your input or the device itself",
            Key::Open(Screen::Chop) => {
                "CHOP: trim, chop, reverse and cut the sound. Turn SELECT for each"
            }
            Key::Open(Screen::Pad) => "PAD: how this pad plays. SHIFT: loop it",
            Key::Open(Screen::Steps) => "STEPS: the pads become steps of the bar",
            Key::Open(Screen::Mix) => {
                "MIX: each pad's level (as PAD LEVEL), pan and echo. SHIFT: MASTER FX"
            }
            Key::Open(Screen::Song) => {
                "SONG: the sequences, in the order they play. SHIFT: save, new beat, open, export"
            }
            Key::Open(_) => "Opens a screen",
            Key::Undo => "UNDO: takes the last change back, and says what it was",
            Key::Redo => "REDO: brings back what UNDO took",
            Key::Tap => {
                "TAP TEMPO: opens TEMPO; tap in time or turn SELECT. SHIFT: fit the sound to it"
            }
            Key::Bank => "BANK: the next 16 pads, A to H. SHIFT: the ones before",
            Key::Repeat => {
                "REPEAT: hold a pad and it repeats; the knobs pick how fast. SHIFT: it keeps going"
            }
            Key::Levels => {
                "SOFT TO HARD: spreads this sound over all 16 pads in 16 levels, softer to \
                 harder. SHIFT: pitch, filter or length instead. Press again: off"
            }
            Key::Notes => {
                "NOTES: the pads play this sound up and down a scale; knobs pick scale, key, \
                 octave. Press again: off. SHIFT: chords"
            }
            Key::Mute => "MUTE: press pads to mute them. SHIFT: solo",
            Key::Erase => {
                "ERASE: hold a pad while it plays, its hits go as they pass; stopped, a press wipes them. Held down, it ends when you let go. SHIFT: clear the pad itself"
            }
            Key::Record => {
                "RECORD: records one pass, from the first pad you play. SHIFT + RECORD: count-in on or off"
            }
            Key::Overdub => {
                "OVERDUB: adds to what is there, every time round, until you press it again"
            }
            Key::Stop => "STOP: stops. Press twice to silence everything",
            Key::Play => "PLAY: plays the sequence. SHIFT: hear the selected sound",
            Key::Shift => {
                "SHIFT: hold it to see what is on each pad; press it, then a key, for the small name under that key's own"
            }
            Key::Back => "Back",
            Key::Fx => "FX PADS: the pads sweep the filter and echo while you hold them",
            Key::Auto => "KNOB REC: records your knob moves too. SHIFT: clear them",
            Key::Full => "ALWAYS HARD: every hit at full strength, however you hit",
            Key::Tc => {
                "SNAP: shows what recorded hits snap to; again changes it. SHIFT: the beat's swing"
            }
            Key::Seq => "NEXT SEQ: the next sequence. SHIFT: a new one, empty or a copy",
            Key::Copy => {
                "COPY: copies the selected pad to the next pad you press; on STEPS, the bar to the next. SHIFT: double the beat"
            }
            Key::Click => {
                "METRONOME: a click while you record. SHIFT: tempo, swing, bars and count-in"
            }
        },
        Control::Pad(_) => {
            if cfg!(target_os = "macos") {
                "A pad. Higher up plays harder. Option with its key: a soft hit"
            } else {
                "A pad. Higher up plays harder. Alt with its key: a soft hit"
            }
        }
        Control::Knob(VOLUME) => "MAIN VOLUME: how loud everything is. PAD LEVEL sets one pad",
        Control::Knob(SELECT) => "SELECT: turn to move, push to choose",
        Control::Knob(GAIN) => "REC GAIN: how loud the input records",
        Control::Knob(2) => "SPACE: reverb on the main page. Other pages name what it changes",
        Control::Knob(_) => "Drag up or down. The screen names what it changes",
        Control::Fader => {
            "PAD LEVEL: how loud the selected pad is, in the mix. MAIN VOLUME sets all"
        }
        Control::Screen => "Click what you want. The corner button opens the touch screen",
        Control::Setting(0) => "KEY SOUNDS: the keys and knobs click when you use them",
        Control::Setting(1) => "TRACKPAD: your trackpad ticks as knobs turn",
        Control::Setting(2) => "LIGHTS: the device's lights, dim or bright",
        Control::Setting(3) => "SCREEN: a dark screen or a light one",
        Control::Setting(_) => "ZOOM: the touch screen opens on the device, or fills the window",
        Control::Port(port) => match PORTS[port] {
            "sync" => "SYNC: the device's own clock, or follow a MIDI clock",
            "midi-out" | "midi-in" => "MIDI: notes and clock, in and out",
            "out-l" | "out-r" => "OUT: where the sound plays. Click to see which output",
            "in-l" | "in-r" => "IN: what SAMPLE records from. Click to see which input",
            "usb" => "USB: opens this project's folder",
            "power" => "POWER: quits",
            _ => "Shows what is connected",
        },
    }
}

/// One line on where a click on a rim leads, for the screen while the pointer rests on it.
pub fn rim_help(wall: View) -> Option<&'static str> {
    match wall {
        View::Front => Some("SETTINGS: click to see the setting knobs on the front"),
        View::Back => Some("PORTS: click to see the connections on the back"),
        _ => None,
    }
}

fn control(name: &str) -> Option<Control> {
    if let Some(id) = name.strip_prefix("key-") {
        return key(id).map(Control::Key);
    }
    if let Some(id) = name.strip_prefix("pad-") {
        return id.parse().ok().map(Control::Pad);
    }
    if let Some(id) = name
        .strip_prefix("knob-")
        .or_else(|| name.strip_prefix("plate-"))
    {
        return KNOBS.iter().position(|knob| *knob == id).map(Control::Knob);
    }
    if let Some(id) = name.strip_prefix("setting-") {
        return SETTINGS
            .iter()
            .position(|it| *it == id)
            .map(Control::Setting);
    }
    if name == "port-gain" {
        return Some(Control::Knob(GAIN));
    }
    if let Some(id) = name.strip_prefix("port-") {
        return PORTS.iter().position(|it| *it == id).map(Control::Port);
    }
    match name {
        "fader-cap" | "fader_plate" => Some(Control::Fader),
        "screen" | "screen_cap" => Some(Control::Screen),
        _ => None,
    }
}

impl Stage {
    pub fn new(model: &Model) -> Self {
        // A copy: the renderer needs them too.
        let parts = model.parts.clone();
        let targets: Vec<Target> = parts
            .iter()
            .enumerate()
            .filter_map(|(part, found)| {
                let (min, max) = (found.min, found.max);
                control(&found.name).map(|control| Target {
                    control,
                    part,
                    min,
                    max,
                })
            })
            .collect();
        let presses = targets
            .iter()
            .filter(|target| !parts[target.part].name.starts_with("plate-"))
            .filter_map(|target| {
                let (feel, depth, kick) = match target.control {
                    Control::Key(_) | Control::Setting(_) => KEY,
                    Control::Pad(_) => PAD,
                    Control::Knob(SELECT) => PUSH,
                    // The others only turn: pressing them in would promise a push they don't have.
                    Control::Knob(_) | Control::Fader | Control::Screen | Control::Port(_) => {
                        return None;
                    }
                };
                Some((target.part, Press::new(feel, depth, kick, TAP)))
            })
            .collect();
        let leans = {
            let mut resting: Vec<Mat4> = Vec::with_capacity(parts.len());
            for part in &parts {
                let above = part.parent.map_or(Mat4::IDENTITY, |parent| resting[parent]);
                resting.push(above * part.rest);
            }
            targets
                .iter()
                .filter(|target| matches!(target.control, Control::Pad(_)))
                .map(|target| {
                    let middle = (target.min + target.max) / 2.0;
                    let centre = resting[target.part].inverse().transform_point3(middle);
                    (target.part, (Vec2::ZERO, centre))
                })
                .collect()
        };
        let lights = parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.name.starts_with("led-"))
            .map(|(index, part)| {
                let light = Light {
                    part: index,
                    color: COLORS[1],
                    level: Spring::default(),
                    flash: 0.0,
                };
                (part.name.clone(), light)
            })
            .collect();
        let screen = parts
            .iter()
            .find(|part| part.name == "screen")
            .map_or((Vec3::ZERO, Vec3::ONE), |part| (part.min, part.max));
        let settings = parts
            .iter()
            .filter(|part| {
                part.name.starts_with("setting-") || part.name.starts_with("led-setting-")
            })
            .map(|part| (part.min, part.max))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            // The last knob's name and ends run on to its right; keep them in the picture.
            .map(|(min, max)| (min, max + Vec3::X * NAME_REACH));
        let ports = parts
            .iter()
            .filter(|part| part.name.starts_with("port-"))
            .map(|part| (part.min, part.max))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        Self {
            settings,
            ports,
            parts,
            targets,
            presses,
            leans,
            turns: [Spring::default(); 6],
            twists: [Spring::default(); SETTINGS.len()],
            bright: true,
            hand: Hand::default(),
            view: View::Top,
            from: Pose::of(View::Top, model.max - model.min, screen, 1.0),
            blend: Spring::at(1.0),
            head: [Spring::default(); 2],
            pointer: None,
            power: (1.0, true),
            slide: Spring::default(),
            lights,
            meter: [0.0; 2],
            min: model.min,
            max: model.max,
            screen,
            selected: 0,
            held: None,
            frame: model
                .parts
                .iter()
                .find(|part| part.name == "frame")
                .map_or((model.min, model.max), |part| (part.min, part.max)),
            looks: looks(&model.parts),
        }
    }

    pub fn pose(&self, view: View, aspect: f32) -> Pose {
        if view == View::Hold {
            let centre =
                (self.min + self.max) / 2.0 + Vec3::Y * self.hand.height(self.max - self.min);
            return Pose::held(centre, self.max - self.min, aspect);
        }
        match (view, self.settings, self.ports) {
            (View::Front, Some((min, max)), _) => Pose::facing(min, max, aspect, 1.0),
            (View::Back, _, Some((min, max))) => Pose::facing(min, max, aspect, -1.0),
            _ => Pose::of(view, self.max - self.min, self.screen, aspect),
        }
    }

    /// Where the camera is now: on its way to the view, and leaning with the viewer's head.
    /// This is the one pose that is drawn and that every click is measured against.
    pub fn camera(&self, aspect: f32) -> Pose {
        let straight = self.straight(aspect);
        let lean = Vec2::new(self.head[0].value as f32, self.head[1].value as f32);
        if lean == Vec2::ZERO {
            return straight;
        }
        let swing = lean * HEAD;
        straight.swung(self.pointed(&straight, aspect, lean), swing.x, swing.y)
    }

    /// The camera on its way to the view, as if the viewer held their head still.
    fn straight(&self, aspect: f32) -> Pose {
        self.from
            .mix(self.pose(self.view, aspect), self.blend.value as f32)
    }

    /// The spot the head swings round: where the pointer's ray meets the device's face when
    /// it is looked down on, else the plane the camera faces. Swinging round what is pointed
    /// at keeps it still under the pointer.
    fn pointed(&self, pose: &Pose, aspect: f32, point: Vec2) -> Vec3 {
        let back = (pose.eye - pose.target).normalize();
        let down = ((back.y - 0.5) / 0.4).clamp(0.0, 1.0);
        let normal = back.lerp(Vec3::Y, down).normalize();
        let lift = (self.frame.1.y - pose.target.y) * down / back.y.max(0.5);
        let through = pose.target + back * lift;
        let (from, way) = pose.ray(aspect, point);
        from + way * ((through - from).dot(normal) / way.dot(normal))
    }

    /// The pointer is here in the window (0 to 1 across and down), or has left it: the
    /// viewer leans a little toward it, or sits back. A knob or the fader held in the hand,
    /// or the device itself, keeps the head where it is, so nothing swims under the hand.
    /// Once that is let go the head goes after the pointer again, wherever it has got to.
    pub fn point(&mut self, at: Option<Vec2>) {
        self.pointer = at;
    }

    /// The head aims at the pointer, unless something is in the hand.
    fn aim_head(&mut self) {
        if self.held.is_some() || self.hand.grip == Grip::Held {
            return;
        }
        let lean = self.pointer.map_or(Vec2::ZERO, |at| {
            (Vec2::new(at.x, 1.0 - at.y) * 2.0 - 1.0).clamp(Vec2::NEG_ONE, Vec2::ONE)
        });
        self.head[0].target = lean.x.into();
        self.head[1].target = lean.y.into();
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// The camera flows over to another view, from wherever it is now.
    pub fn look(&mut self, view: View, aspect: f32) {
        if view != self.view {
            self.from = self.straight(aspect);
            self.view = view;
            self.blend = Spring {
                target: 1.0,
                ..Spring::default()
            };
        }
    }

    /// Taken up in the hand, the camera standing back to see it all round.
    pub fn pick_up(&mut self, aspect: f32) {
        self.hand.grab();
        self.look(View::Hold, aspect);
    }

    pub fn put_down(&mut self, aspect: f32) {
        self.hand.put_down();
        self.look(View::Top, aspect);
    }

    /// The device's place: lifted and turned in the hand, or on the table.
    fn world(&self) -> Mat4 {
        let centre = (self.min + self.max) / 2.0;
        let up = self.hand.height(self.max - self.min);
        Mat4::from_translation(centre + Vec3::Y * up)
            * Mat4::from_quat(self.hand.attitude())
            * Mat4::from_translation(-centre)
    }

    pub fn placement(&self) -> Placement {
        Placement {
            world: self.world(),
            centre: (self.min + self.max) / 2.0,
            size: self.max - self.min,
            lifted: self.hand.lift.value as f32,
        }
    }

    /// What is under a point of the window, given from 0 to 1 across and down.
    /// The ray under a point of the window, in the device's own frame however it is held.
    fn ray(&self, pose: &Pose, aspect: f32, point: Vec2) -> (Vec3, Vec3) {
        let back = pose.matrix(aspect).inverse();
        let place =
            |depth| back.project_point3(Vec3::new(point.x * 2.0 - 1.0, 1.0 - point.y * 2.0, depth));
        let into = self.world().inverse();
        (
            into.transform_point3(place(0.0)),
            into.transform_vector3(place(1.0) - place(0.0)).normalize(),
        )
    }

    /// The wall a click on the rim leads to: the strip below the pads goes down to the
    /// settings on the front, the strip along the back round to the connections.
    pub fn rim(&self, pose: &Pose, aspect: f32, point: Vec2) -> Option<View> {
        let (from, way) = self.ray(pose, aspect, point);
        let (min, max) = self.frame;
        let a = (min - from) / way;
        let b = (max - from) / way;
        let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
        if enter > leave || leave <= 0.0 {
            return None;
        }
        let spot = from + way * enter;
        if spot.z > max.z - FRONT_RIM {
            Some(View::Front)
        } else if spot.z < min.z + BACK_RIM {
            Some(View::Back)
        } else {
            None
        }
    }

    pub fn touch(&self, pose: &Pose, aspect: f32, point: Vec2) -> Option<Touch> {
        let (from, way) = self.ray(pose, aspect, point);
        let hit = |target: &Target| {
            let margin = Vec3::new(MARGIN, 0.0, MARGIN);
            let a = (target.min - margin - from) / way;
            let b = (target.max + margin - from) / way;
            let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
            (enter <= leave && leave > 0.0).then_some(enter)
        };
        let (target, reach) = self
            .targets
            .iter()
            .filter_map(|target| hit(target).map(|reach| (target, reach)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let (min, max) = if target.control == Control::Screen {
            self.screen
        } else {
            (target.min, target.max)
        };
        if matches!(
            target.control,
            Control::Setting(_) | Control::Port(_) | Control::Knob(GAIN)
        ) {
            // On a wall: where across it the ray goes in.
            let spot = from + way * reach;
            let at = (spot - min) / (max - min);
            return Some(Touch {
                control: target.control,
                at: Vec2::new(at.x, 1.0 - at.y).clamp(Vec2::ZERO, Vec2::ONE),
            });
        }
        // Where it meets the top of the control.
        let spot = from + way * ((max.y - from.y) / way.y);
        let at = (Vec2::new(spot.x - min.x, spot.z - min.z)
            / Vec2::new(max.x - min.x, max.z - min.z))
        .clamp(Vec2::ZERO, Vec2::ONE);
        Some(Touch {
            control: target.control,
            at,
        })
    }

    /// Where the middle of a control shows in the window, from 0 to 1 across and down.
    pub fn find(&self, name: &str, pose: &Pose, aspect: f32) -> Option<Vec2> {
        let part = self.parts.iter().find(|part| part.name == name)?;
        let top = Vec3::new(1.0, 2.0, 1.0);
        let middle = (part.min + part.max) / 2.0 * top - Vec3::Y * part.min.y;
        let middle = if name.starts_with("setting-") || name.starts_with("port-") {
            (part.min + part.max) / 2.0
        } else {
            middle
        };
        let shown = (pose.matrix(aspect) * self.world()).project_point3(middle);
        Some(Vec2::new(shown.x + 1.0, 1.0 - shown.y) / 2.0)
    }

    /// Every part's name, in the order of `states`.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().map(|part| part.name.as_str())
    }

    /// Where a part sits on the resting device.
    pub fn extent(&self, name: &str) -> Option<(Vec3, Vec3)> {
        let part = self.parts.iter().find(|part| part.name == name)?;
        Some((part.min, part.max))
    }

    pub fn press(&mut self, control: Control, down: bool, now: f64) {
        if matches!(control, Control::Knob(_) | Control::Fader) {
            self.held = down.then_some(control);
        }
        if down && matches!(control, Control::Key(_)) {
            self.thud(control, KEY_THUD);
        }
        for target in self
            .targets
            .iter()
            .filter(|target| target.control == control)
        {
            if let Some(press) = self.presses.get_mut(&target.part) {
                if down {
                    press.press(now)
                } else {
                    press.release(now)
                }
            }
        }
    }

    /// A pad struck at `at` (0 to 1 across and down) with `strength` (0 soft to 1 hard): it goes
    /// down as far as it was hit and tips toward where the finger landed.
    pub fn hit(&mut self, control: Control, at: Vec2, strength: f32, now: f64) {
        let strength = strength.clamp(0.0, 1.0);
        let share = SOFT_HIT + (HARD_HIT - SOFT_HIT) * f64::from(strength);
        for target in self
            .targets
            .iter()
            .filter(|target| target.control == control)
        {
            if let Some(press) = self.presses.get_mut(&target.part) {
                press.press_by(now, share);
            }
            if let Some((lean, _)) = self.leans.get_mut(&target.part) {
                *lean = (at - Vec2::splat(0.5)).clamp(Vec2::splat(-0.5), Vec2::splat(0.5));
            }
        }
        // Held in the hand, a hit tips the whole device a little round where it landed.
        if let Some(spin) = self.toward(control) {
            self.hand
                .nudge(self.hand.orientation * spin * KNOCK * strength);
        }
        self.thud(
            control,
            ((strength - THUD_FROM) / (1.0 - THUD_FROM)).max(0.0),
        );
    }

    /// The spin that tips the device toward a control, per metre it is from the middle.
    fn toward(&self, control: Control) -> Option<Vec3> {
        let target = self.targets.iter().find(|it| it.control == control)?;
        let landed = (target.min + target.max) / 2.0;
        let from_middle = (landed - (self.min + self.max) / 2.0).with_y(0.0);
        Some(from_middle.cross(Vec3::NEG_Y))
    }

    /// A control struck on the device where it stands on the table, `share` of a full pad
    /// hit: the whole of it dips a hair on its rubber feet, toward the blow.
    fn thud(&mut self, control: Control, share: f32) {
        if share > 0.0
            && let Some(spin) = self.toward(control)
        {
            self.hand.push(THUD.0 * share, spin * THUD.1 * share);
        }
    }

    /// A finger moving on a pad it holds down: the pad rocks after it.
    pub fn lean(&mut self, control: Control, at: Vec2) {
        for target in self.targets.iter().filter(|it| it.control == control) {
            if let Some((lean, _)) = self.leans.get_mut(&target.part) {
                *lean = (at - Vec2::splat(0.5)).clamp(Vec2::splat(-0.5), Vec2::splat(0.5));
            }
        }
    }

    /// Switched on from dark: the lights come up across the device, left to right.
    pub fn switch_on(&mut self) {
        self.power = (0.0, true);
    }

    /// Switched off: the lights die away.
    pub fn switch_off(&mut self) {
        self.power.1 = false;
    }

    /// Whether it has gone dark after being switched off.
    pub fn dark(&self) -> bool {
        self.power == (0.0, false)
    }

    /// How bright the screen's backlight is, 0 to 1: it comes up after the first lights.
    pub fn backlight(&self) -> f32 {
        let lit = ((self.power.0 - 0.25) / 0.75).clamp(0.0, 1.0);
        lit * lit * (3.0 - 2.0 * lit)
    }

    /// How much of its light a lamp this far across the device (0 left to 1 right) gives while
    /// the power comes up or dies.
    fn powered(&self, across: f32) -> f32 {
        let lit = ((self.power.0 * (1.0 + POWER_EDGE) - across) / POWER_EDGE).clamp(0.0, 1.0);
        lit * lit * (3.0 - 2.0 * lit)
    }

    /// How far across the device a part sits, 0 at its left edge to 1 at its right.
    fn across(&self, part: usize) -> f32 {
        let middle = (self.parts[part].min.x + self.parts[part].max.x) / 2.0;
        ((middle - self.min.x) / (self.max.x - self.min.x)).clamp(0.0, 1.0)
    }

    fn light(&mut self, name: &str, color: Vec3, level: f32) {
        if let Some(light) = self.lights.get_mut(name) {
            light.color = color;
            light.level.target = level.into();
        }
    }

    /// Takes on everything the app says the device should show.
    pub fn follow(&mut self, app: &mut App) {
        for (turn, dial) in self.turns.iter_mut().zip(app.dials()) {
            turn.target = dial.share.into();
        }
        self.turns[VOLUME].target = app.volume.into();
        self.turns[SELECT].target = f64::from(self.selected) / 20.0;
        self.turns[GAIN].target = app.gain.into();
        self.bright = app.bright;
        for (which, twist) in self.twists.iter_mut().enumerate() {
            twist.target = if app.setting(which) { 1.0 } else { 0.0 };
        }
        self.slide.target = app.level().into();
        for (name, level) in app.lights() {
            self.light(
                name,
                Vec3::from(design::linear(&design::key_light(name))),
                level,
            );
        }
        for pad in 0..16 {
            let (color, level) = app.pad_light(pad);
            self.light(&format!("led-pad-{pad}"), pad_glow(color), level);
        }
        for (pad, strength) in std::mem::take(&mut app.flashes) {
            if let Some(pad) = app.pad_shown(pad)
                && let Some(light) = self.lights.get_mut(&format!("led-pad-{pad}"))
            {
                light.flash = 1.0 + strength;
            }
        }
        for (level, peak) in self.meter.iter_mut().zip(app.peaks()) {
            *level = level.max(peak);
        }
        for dot in 0..3 {
            let share = app.level() * 3.0 - dot as f32;
            let held = if self.held == Some(Control::Fader) {
                HELD_GLOW
            } else {
                1.0
            };
            self.light(
                &format!("led-level-{dot}"),
                *WARM,
                share.clamp(0.0, 1.0) * 0.9 * held,
            );
        }
    }

    /// Moves everything on; true while anything still moves.
    pub fn step(&mut self, now: f64, dt: f64) -> bool {
        let mut moving = self.hand.step(dt);
        moving |= self.blend.step(VIEW, dt, 1e-4);
        self.aim_head();
        for lean in &mut self.head {
            moving |= lean.step(LEAN_IN, dt, 2e-3);
        }
        for press in self.presses.values_mut() {
            moving |= press.step(now, dt);
        }
        for turn in self.turns.iter_mut().chain([&mut self.slide]) {
            moving |= turn.step(TURN, dt, 1e-4);
        }
        for (twist, setting) in self.twists.iter_mut().zip(SETTINGS) {
            moving |= twist.step(TWIST, dt, 1e-4);
            // The dots light up to where the bar points: one at the start, all of them on.
            let reach = twist.value as f32 * (DOTS - 1) as f32;
            for dot in 0..DOTS {
                // Brighter than other lights, so each dot blooms a little round itself.
                let lit = ((reach - dot as f32) * 2.0 + 1.0).clamp(0.0, 1.0) * DOT_GLOW;
                if let Some(light) = self.lights.get_mut(&format!("led-setting-{setting}-{dot}")) {
                    light.color = *WARM;
                    light.level = Spring::at(lit.into());
                }
            }
        }
        for side in 0..2 {
            // The meter falls a little slower than the sound.
            self.meter[side] *= (-dt as f32 * 7.0).exp();
            if self.meter[side] < 0.003 {
                self.meter[side] = 0.0;
            }
            moving |= self.meter[side] > 0.0;
            let decibels = 20.0 * self.meter[side].max(1e-5).log10();
            for dot in 0..9 {
                let color = COLORS[if dot > 6 { 0 } else { 1 }];
                let lit = decibels > -36.0 + dot as f32 * 4.2;
                self.light(
                    &format!("led-meter-{side}-{dot}"),
                    color,
                    if lit { 0.8 } else { 0.0 },
                );
            }
        }
        let (lit, on) = self.power;
        let aim = if on { 1.0 } else { 0.0 };
        if lit != aim {
            let by = dt as f32 / if on { POWER.0 } else { POWER.1 };
            self.power.0 = if on {
                (lit + by).min(1.0)
            } else {
                (lit - by).max(0.0)
            };
            moving = true;
        }
        for light in self.lights.values_mut() {
            light.flash *= (-dt as f32 * FLASH_DECAY).exp();
            if light.flash < 0.01 {
                light.flash = 0.0;
            }
            moving |= light.level.step(LIGHT, dt, 2e-3) || light.flash > 0.0;
        }
        moving
    }

    /// Every part as it is right now.
    pub fn states(&self) -> Vec<PartState> {
        let mut states: Vec<PartState> = Vec::with_capacity(self.parts.len());
        let held = self.world();
        for (index, part) in self.parts.iter().enumerate() {
            let above = part.parent.map_or(held, |parent| states[parent].world);
            let mut world = above * part.rest;
            if let Some(press) = self.presses.get(&index) {
                let travel = press.spring.value as f32;
                world = if let Some(which) = part
                    .name
                    .strip_prefix("setting-")
                    .and_then(|id| SETTINGS.iter().position(|it| *it == id))
                {
                    // Into the front wall, and round with the bar pointing at the last lit dot.
                    let centre = (part.min + part.max) / 2.0;
                    let points = (self.twists[which].value as f32 - 0.5) * DIAL_SWEEP;
                    above
                        * Mat4::from_translation(Vec3::Z * travel + centre)
                        * Mat4::from_rotation_z(PI / 2.0 - points)
                        * Mat4::from_translation(-centre)
                        * part.rest
                } else if let Some((lean, centre)) = self.leans.get(&index) {
                    // Down, and tipped toward where it was hit as far as it has gone down.
                    let tip = LEAN * press.down() as f32 * 2.0;
                    world
                        * Mat4::from_translation(Vec3::Y * travel + *centre)
                        * Mat4::from_rotation_x(lean.y * tip)
                        * Mat4::from_rotation_z(-lean.x * tip)
                        * Mat4::from_translation(-*centre)
                } else {
                    world * Mat4::from_translation(Vec3::Y * travel)
                };
            }
            let (lamp, finish) = self.looks[index];
            let mut state = PartState {
                world,
                glow: Vec4::ZERO,
                ring: Vec4::ZERO,
                lamp,
                finish,
            };
            if part.name == "port-gain" {
                let centre = (part.min + part.max) / 2.0;
                let angle = (self.turns[GAIN].value as f32 - 0.5) * SWEEP;
                state.world = held
                    * Mat4::from_translation(centre)
                    * Mat4::from_rotation_z(angle)
                    * Mat4::from_translation(-centre)
                    * part.rest;
            } else if let Some(knob) = part.name.strip_prefix("knob-").and_then(place) {
                let share = self.turns[knob].value as f32;
                let angle = if knob == SELECT {
                    share * 2.0 * PI
                } else {
                    (share - 0.5) * SWEEP
                };
                let centre = (part.min + part.max) / 2.0;
                state.world = held
                    * Mat4::from_translation(centre)
                    * Mat4::from_rotation_y(-angle)
                    * Mat4::from_translation(-centre)
                    * held.inverse()
                    * world;
            } else if let Some(knob) = part.name.strip_prefix("ring-").and_then(place)
                && knob != SELECT
            {
                let share = self.turns[knob].value as f32;
                let centre = part
                    .rest
                    .inverse()
                    .transform_point3((part.min + part.max) / 2.0);
                let color = Vec3::from(design::linear(&design::ring_light()));
                let held = if self.held == Some(Control::Knob(knob)) {
                    HELD_GLOW
                } else {
                    1.0
                };
                let strength =
                    if self.bright { 1.1 } else { 0.5 } * held * self.powered(self.across(index));
                state.glow = color.extend((share * 40.0).clamp(0.0, 1.0) * strength);
                state.ring = Vec4::new(centre.x, centre.z, share, SWEEP);
            } else if part.name == "fader-cap" {
                let slide = Vec3::NEG_Z * SLIDE * self.slide.value as f32;
                state.world = world * Mat4::from_translation(slide);
            }
            states.push(state);
        }
        for light in self.lights.values() {
            let glow = (light.level.value as f32).max(light.flash);
            let strength =
                if self.bright { 1.3 } else { 0.55 } * self.powered(self.across(light.part));
            states[light.part].glow = light.color.extend(glow * strength);
            // The cap round the LED carries a little of its light.
            if let Some(host) = self.parts[light.part].parent
                && self.looks[host].1 != Finish::Plain.code()
            {
                states[host].glow = states[light.part].glow;
                // A hit's flash goes through the whole silicone, not just round the LED.
                states[host].finish.y = light.flash * strength;
            }
        }
        states
    }
}

/// Every part's lamp and finish: LEDs are lenses; pads, keys and knobs are moulded caps, each
/// knowing where on it its LED sits and where it is touched; a knob's ring knows how far out it reaches.
fn looks(parts: &[Part]) -> Vec<(Vec4, Vec4)> {
    let mut resting: Vec<Mat4> = Vec::with_capacity(parts.len());
    for part in parts {
        let above = part.parent.map_or(Mat4::IDENTITY, |parent| resting[parent]);
        resting.push(above * part.rest);
    }
    // An extent on the resting device, as centre x and z and half size in a part's own frame.
    let lamp = |min: Vec3, max: Vec3, frame: usize| {
        let to = resting[frame].inverse();
        let centre = to.transform_point3((min + max) / 2.0);
        let half = to.transform_vector3((max - min) / 2.0).abs();
        Vec4::new(centre.x, centre.z, half.x.max(1e-5), half.z.max(1e-5))
    };
    let mut looks: Vec<(Vec4, Vec4)> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let name = part.name.as_str();
            if name.starts_with("led-") {
                (lamp(part.min, part.max, index), Finish::Lens.code())
            } else if name.starts_with("ring-") {
                (lamp(part.min, part.max, index), Finish::Plain.code())
            } else if name.starts_with("pad-") {
                // Where it is struck, for the wear in the middle of its dish.
                let middle = lamp(part.min, part.max, index);
                let finish = Finish::Silicone.code();
                (Vec4::ZERO, Vec4::new(finish.x, 0.0, middle.x, middle.y))
            } else if ["key-", "knob-", "setting-", "fader-cap"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                // Where a finger lands, for the shine and grime it leaves.
                let middle = lamp(part.min, part.max, index);
                let finish = Finish::Moulded.code();
                (Vec4::ZERO, Vec4::new(finish.x, 0.0, middle.x, middle.y))
            } else {
                (Vec4::ZERO, Finish::Plain.code())
            }
        })
        .collect();
    for part in parts {
        if let Some(host) = part.parent
            && part.name.starts_with("led-")
            && looks[host].1 != Finish::Plain.code()
        {
            looks[host].0 = lamp(part.min, part.max, host);
        }
    }
    looks
}

fn place(id: &str) -> Option<usize> {
    KNOBS.iter().position(|knob| *knob == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_answers_where_it_shows_at_any_window_shape() {
        let stage = Stage::new(&Model::load().unwrap());
        for aspect in [0.8, 1.0, 1.6, 2.4] {
            let pose = stage.pose(View::Top, aspect);
            for target in &stage.targets {
                let name = &stage.parts[target.part].name;
                if matches!(name.as_str(), "screen_cap" | "fader_plate")
                    || name.starts_with("plate")
                    || name.starts_with("setting-")
                    || name.starts_with("port-")
                {
                    continue;
                }
                let point = stage.find(name, &pose, aspect).unwrap();
                let touch = stage.touch(&pose, aspect, point).unwrap();
                assert_eq!(touch.control, target.control, "{name} at {aspect}");
                assert!((touch.at - 0.5).length() < 0.2, "{name} {}", touch.at);
            }
        }
    }

    /// Steps until nothing moves; the frames it took at 60 a second.
    fn settle(stage: &mut Stage) -> usize {
        let frames = (1..600)
            .take_while(|frame| stage.step(f64::from(*frame) / 60.0, 1.0 / 60.0))
            .count();
        assert!(frames < 599, "still moving");
        frames
    }

    /// Where a point of the device shows, in pixels of a window 1600 wide.
    fn shown(pose: &Pose, aspect: f32, at: Vec3) -> Vec2 {
        let place = pose.matrix(aspect).project_point3(at);
        Vec2::new(place.x + 1.0, 1.0 - place.y) / 2.0 * Vec2::new(1600.0, 1600.0 / aspect)
    }

    #[test]
    fn the_head_leans_toward_the_pointer_and_sits_back_when_it_leaves() {
        let mut stage = Stage::new(&Model::load().unwrap());
        for view in [View::Top, View::Screen, View::Front, View::Back] {
            stage.look(view, 1.6);
            settle(&mut stage);
            let straight = stage.camera(1.6);
            assert_eq!(straight, stage.pose(view, 1.6));
            stage.point(Some(Vec2::new(0.9, 0.5)));
            stage.step(0.0, 1.0 / 60.0);
            assert_ne!(
                stage.camera(1.6),
                straight,
                "it starts on the very next frame"
            );
            assert!(
                settle(&mut stage) < 90,
                "the pointer at rest needs no frames"
            );
            let leaning = stage.camera(1.6);
            assert_eq!(leaning, stage.camera(1.6));
            let right = (straight.target - straight.eye)
                .cross(straight.up)
                .normalize();
            let moved = (leaning.eye - straight.eye).dot(right);
            assert!(moved > 0.005 && moved < 0.08, "{view:?} {moved}");
            stage.point(None);
            settle(&mut stage);
            assert_eq!(stage.camera(1.6), straight, "{view:?}");
        }
    }

    #[test]
    fn what_the_pointer_is_on_stays_under_it_while_a_knob_shows_its_height() {
        let mut stage = Stage::new(&Model::load().unwrap());
        let aspect = 1.6;
        let straight = stage.pose(View::Top, aspect);
        let (low, high) = stage.extent("knob-volume").unwrap();
        let face = stage.frame.1.y;
        let (base, cap) = (
            ((low + high) / 2.0).with_y(face),
            ((low + high) / 2.0).with_y(high.y),
        );
        let stands = |pose: &Pose| (shown(pose, aspect, cap) - shown(pose, aspect, base)).x;
        let mut sides = [0.0; 2];
        for (side, across) in [0.02, 0.98].into_iter().enumerate() {
            for down in [0.1, 0.5, 0.9] {
                let point = Vec2::new(across, down);
                let (from, way) = straight.ray(aspect, Vec2::new(across, 1.0 - down) * 2.0 - 1.0);
                let spot = from + way * ((face - from.y) / way.y);
                stage.point(Some(point));
                settle(&mut stage);
                let leaning = stage.camera(aspect);
                let slid = shown(&leaning, aspect, spot) - shown(&straight, aspect, spot);
                assert!(slid.length() < 0.5, "{point}: slid {slid} px");
                sides[side] = stands(&leaning);
            }
        }
        // Seen from the right the knob's top stands left of its foot, and the other way round.
        assert!(sides[0] - sides[1] > 3.0, "{sides:?}");
    }

    #[test]
    fn a_control_under_the_pointer_is_the_one_a_click_gets_however_the_head_leans() {
        let mut stage = Stage::new(&Model::load().unwrap());
        for aspect in [0.8, 1.6, 2.4] {
            let straight = stage.pose(View::Top, aspect);
            for name in [
                "pad-0",
                "pad-15",
                "key-play",
                "key-undo",
                "knob-speed",
                "knob-volume",
                "fader-cap",
            ] {
                let wanted = control(name).unwrap();
                let point = stage.find(name, &straight, aspect).unwrap();
                stage.point(Some(point));
                // On the way there and once arrived.
                for _ in 0..3 {
                    stage.step(0.0, 0.05);
                    let touch = stage.touch(&stage.camera(aspect), aspect, point).unwrap();
                    assert_eq!(touch.control, wanted, "{name} at {aspect}");
                }
                settle(&mut stage);
                let touch = stage.touch(&stage.camera(aspect), aspect, point).unwrap();
                assert_eq!(touch.control, wanted, "{name} at {aspect}");
                assert!((touch.at - 0.5).length() < 0.25, "{name} {}", touch.at);
            }
        }
    }

    #[test]
    fn a_knob_in_the_hand_keeps_the_head_still() {
        let mut stage = Stage::new(&Model::load().unwrap());
        stage.point(Some(Vec2::new(0.3, 0.4)));
        settle(&mut stage);
        let before = stage.camera(1.6);
        stage.press(Control::Knob(VOLUME), true, 0.0);
        stage.point(Some(Vec2::new(0.3, 0.9)));
        settle(&mut stage);
        assert_eq!(stage.camera(1.6), before);
        stage.press(Control::Knob(VOLUME), false, 0.1);
        stage.point(Some(Vec2::new(0.3, 0.9)));
        settle(&mut stage);
        assert_ne!(stage.camera(1.6), before);
    }

    #[test]
    fn a_hard_hit_on_the_table_dips_the_device_a_hair_and_a_soft_tap_moves_nothing() {
        let mut stage = Stage::new(&Model::load().unwrap());
        let rest = stage.placement().world;
        let (low, high) = stage.extent("pad-3").unwrap();
        let corner = (low + high) / 2.0;
        stage.hit(Control::Pad(3), Vec2::splat(0.5), 0.3, 0.0);
        stage.step(0.01, 0.01);
        assert_eq!(
            stage.placement().world,
            rest,
            "a soft tap moves only the pad"
        );
        stage.press(Control::Pad(3), false, 0.02);
        settle(&mut stage);
        let dip = |stage: &mut Stage| {
            (1..=40)
                .map(|frame| {
                    stage.step(f64::from(frame) / 240.0, 1.0 / 240.0);
                    stage.placement().world.transform_point3(corner).y - corner.y
                })
                .fold(0.0f32, f32::min)
        };
        stage.hit(Control::Pad(3), Vec2::splat(0.5), 1.0, 0.0);
        let hard = dip(&mut stage);
        assert!(
            (-0.0008..-0.0001).contains(&hard),
            "under the hit it dips: {hard}"
        );
        stage.press(Control::Pad(3), false, 0.2);
        assert!(settle(&mut stage) < 30);
        assert_eq!(stage.placement().world, rest);
        stage.press(Control::Key(Key::Play), true, 0.0);
        let key = dip(&mut stage);
        assert!(key < 0.0 && key > hard / 2.0, "a key gives less: {key}");
        stage.press(Control::Key(Key::Play), false, 0.2);
        settle(&mut stage);
        assert_eq!(stage.placement().world, rest);
    }

    #[test]
    fn put_down_the_device_ends_exactly_where_it_stood() {
        let mut stage = Stage::new(&Model::load().unwrap());
        let rest = stage.placement().world;
        stage.pick_up(1.6);
        stage.hand.turn(Vec3::X, 0.8);
        settle(&mut stage);
        assert_eq!(stage.hand.lift.value, 1.0);
        stage.hand.let_go();
        stage.put_down(1.6);
        settle(&mut stage);
        assert_eq!(stage.hand.lift.value, 0.0);
        assert_eq!(stage.placement().world, rest);
        assert_eq!(stage.camera(1.6), stage.pose(View::Top, 1.6));
    }

    #[test]
    fn a_setting_knob_lights_its_dots_as_far_as_it_turns() {
        let mut stage = Stage::new(&Model::load().unwrap());
        let lit = |stage: &Stage| {
            (0..DOTS)
                .filter(|dot| {
                    stage.lights[&format!("led-setting-sounds-{dot}")]
                        .level
                        .value
                        > 0.5
                })
                .count()
        };
        stage.step(0.0, 0.0);
        assert_eq!(lit(&stage), 1, "off shows where it points");
        stage.twists[0].target = 1.0;
        for frame in 1..60 {
            stage.step(f64::from(frame) / 60.0, 1.0 / 60.0);
        }
        assert_eq!(lit(&stage), DOTS);
    }

    #[test]
    fn the_settings_and_the_back_answer_from_their_walls() {
        let stage = Stage::new(&Model::load().unwrap());
        for (view, names) in [
            (
                View::Front,
                SETTINGS.map(|id| format!("setting-{id}")).to_vec(),
            ),
            (
                View::Back,
                ["port-gain", "port-usb", "port-power", "port-out-l"]
                    .map(String::from)
                    .to_vec(),
            ),
        ] {
            let pose = stage.pose(view, 1.6);
            for name in names {
                let point = stage.find(&name, &pose, 1.6).unwrap();
                let touch = stage.touch(&pose, 1.6, point).unwrap();
                assert_eq!(
                    stage.parts[stage
                        .targets
                        .iter()
                        .find(|t| t.control == touch.control)
                        .unwrap()
                        .part]
                        .name,
                    name
                );
            }
        }
    }

    #[test]
    fn the_rims_lead_down_to_the_front_and_round_to_the_back() {
        let stage = Stage::new(&Model::load().unwrap());
        let pose = stage.pose(View::Top, 1.6);
        let (min, max) = stage.frame;
        let at = |z: f32| {
            let shown = (pose.matrix(1.6) * stage.world()).project_point3(Vec3::new(0.0, max.y, z));
            Vec2::new(shown.x + 1.0, 1.0 - shown.y) / 2.0
        };
        assert_eq!(stage.rim(&pose, 1.6, at(max.z - 0.006)), Some(View::Front));
        assert_eq!(stage.rim(&pose, 1.6, at(min.z + 0.004)), Some(View::Back));
        assert_eq!(stage.rim(&pose, 1.6, at(0.0)), None);
    }

    #[test]
    fn the_gaps_between_pads_still_play_a_pad() {
        let stage = Stage::new(&Model::load().unwrap());
        let pose = stage.pose(View::Top, 1.0);
        let at = |name| stage.find(name, &pose, 1.0).unwrap();
        let (a, b) = (at("pad-5"), at("pad-6"));
        for step in 0..=40 {
            let touch = stage
                .touch(&pose, 1.0, a.lerp(b, step as f32 / 40.0))
                .unwrap_or_else(|| panic!("{step} {a} {b}"));
            assert!(matches!(touch.control, Control::Pad(5 | 6)), "{step}");
        }
    }

    #[test]
    fn only_select_presses_in() {
        let stage = Stage::new(&Model::load().unwrap());
        let pressable = |knob| {
            stage
                .targets
                .iter()
                .any(|t| t.control == Control::Knob(knob) && stage.presses.contains_key(&t.part))
        };
        assert!(pressable(SELECT));
        for knob in [0, 1, 2, VOLUME] {
            assert!(!pressable(knob), "{}", KNOBS[knob]);
        }
    }

    #[test]
    fn a_held_knob_glows_brighter() {
        let mut stage = Stage::new(&Model::load().unwrap());
        stage.turns[VOLUME] = Spring::at(0.5);
        let ring = stage
            .parts
            .iter()
            .position(|part| part.name == "ring-volume")
            .unwrap();
        let before = stage.states()[ring].glow.w;
        stage.press(Control::Knob(VOLUME), true, 0.0);
        assert!(stage.states()[ring].glow.w > before);
        stage.press(Control::Knob(VOLUME), false, 0.1);
        assert_eq!(stage.states()[ring].glow.w, before);
    }

    #[test]
    fn a_device_at_rest_needs_no_frames() {
        let mut stage = Stage::new(&Model::load().unwrap());
        stage.press(Control::Pad(3), true, 0.0);
        stage.press(Control::Pad(3), false, 0.01);
        let frames = (1..600)
            .take_while(|f| stage.step(f64::from(*f) / 60.0, 1.0 / 60.0))
            .count();
        assert!((3..60).contains(&frames), "{frames}");
    }

    #[test]
    fn a_pad_tips_toward_where_it_is_hit_and_goes_as_deep_as_it_is_hit() {
        let stage = Stage::new(&Model::load().unwrap());
        let pad = stage
            .parts
            .iter()
            .position(|part| part.name == "pad-5")
            .unwrap();
        let (min, max) = (stage.parts[pad].min, stage.parts[pad].max);
        let middle = (min + max) / 2.0;
        let (left, right) = (
            Vec3::new(min.x, max.y, middle.z),
            Vec3::new(max.x, max.y, middle.z),
        );
        // Where the top of the pad is at its left and right edges, at its deepest.
        let deepest = |at: Vec2, strength: f32| {
            let mut stage = Stage::new(&Model::load().unwrap());
            stage.hit(Control::Pad(5), at, strength, 0.0);
            let rest = stage.states()[pad].world.inverse();
            (1..30)
                .map(|frame| {
                    stage.step(f64::from(frame) / 240.0, 1.0 / 240.0);
                    let now = stage.states()[pad].world * rest;
                    (now.transform_point3(left).y, now.transform_point3(right).y)
                })
                .fold((0.0f32, 0.0f32), |low, (l, r)| {
                    (low.0.min(l - left.y), low.1.min(r - right.y))
                })
        };
        let (left_drop, right_drop) = deepest(Vec2::new(0.95, 0.5), 1.0);
        assert!(right_drop < left_drop - 0.0003, "{left_drop} {right_drop}");
        let (soft, _) = deepest(Vec2::splat(0.5), 0.0);
        let (hard, _) = deepest(Vec2::splat(0.5), 1.0);
        assert!(hard < soft - 0.0008, "{soft} {hard}");
    }

    #[test]
    fn a_held_pad_rocks_after_the_finger_that_moves_on_it() {
        let mut stage = Stage::new(&Model::load().unwrap());
        let pad = stage
            .parts
            .iter()
            .position(|part| part.name == "pad-5")
            .unwrap();
        let (min, max) = (stage.parts[pad].min, stage.parts[pad].max);
        let middle = (min + max) / 2.0;
        let rest = stage.states()[pad].world.inverse();
        // How much lower the pad's right edge is than its left.
        let tipped = |stage: &Stage| {
            let now = stage.states()[pad].world * rest;
            let left = now.transform_point3(Vec3::new(min.x, max.y, middle.z)).y;
            left - now.transform_point3(Vec3::new(max.x, max.y, middle.z)).y
        };
        stage.hit(Control::Pad(5), Vec2::new(0.05, 0.5), 1.0, 0.0);
        for frame in 1..60 {
            stage.step(f64::from(frame) / 240.0, 1.0 / 240.0);
        }
        assert!(
            tipped(&stage) < -0.0003,
            "down on the left: {}",
            tipped(&stage)
        );
        stage.lean(Control::Pad(5), Vec2::new(0.95, 0.5));
        assert!(
            tipped(&stage) > 0.0003,
            "now on the right: {}",
            tipped(&stage)
        );
        stage.lean(Control::Key(Key::Play), Vec2::ONE);
        stage.press(Control::Pad(5), false, 1.0);
        settle(&mut stage);
        assert!(tipped(&stage).abs() < 1e-6);
    }

    #[test]
    fn switched_on_the_lights_come_up_from_the_left_and_switched_off_they_die() {
        let mut stage = Stage::new(&Model::load().unwrap());
        assert_eq!(stage.backlight(), 1.0);
        assert!(!stage.dark());
        stage.light("led-pad-0", Vec3::ONE, 1.0);
        stage.light("led-pad-3", Vec3::ONE, 1.0);
        settle(&mut stage);
        let lamps = |stage: &Stage| {
            let states = stage.states();
            let glow = |name: &str| states[stage.lights[name].part].glow.w;
            (glow("led-pad-0"), glow("led-pad-3"))
        };
        let full = lamps(&stage);
        assert!(full.0 > 0.5 && full.1 > 0.5, "{full:?}");
        stage.switch_on();
        assert_eq!(lamps(&stage), (0.0, 0.0));
        assert_eq!(stage.backlight(), 0.0);
        // Part of the way up the left pad's lamp leads the right one, and the screen follows.
        for frame in 1..=24 {
            stage.step(f64::from(frame) / 60.0, 1.0 / 60.0);
        }
        let (left, right) = lamps(&stage);
        assert!(left > right && right < full.1, "{left} {right}");
        assert!(stage.backlight() > 0.0 && stage.backlight() < 1.0);
        let frames = settle(&mut stage);
        assert!(frames < 40, "on within a second: {frames}");
        assert_eq!(lamps(&stage), full);
        assert_eq!(stage.backlight(), 1.0);
        stage.switch_off();
        assert!(!stage.dark());
        assert!(settle(&mut stage) < 30);
        assert!(stage.dark());
        assert_eq!(lamps(&stage), (0.0, 0.0));
    }
}
