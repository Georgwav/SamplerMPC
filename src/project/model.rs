//! What a project is made of. Sounds never change once they exist; everything
//! you do to them lives in the layers that point at them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 2;
pub const PADS_PER_BANK: usize = 16;
pub const BANKS: usize = 8;
pub const PADS: usize = PADS_PER_BANK * BANKS;
pub const MAX_LAYERS: usize = 8;
pub const MAX_INSERTS: usize = 4;
/// Ticks per beat.
pub const PPQ: u32 = 960;

macro_rules! id {
    ($($name:ident),+) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u32);
    )+};
}
id!(SoundId, ProgramId, SequenceId, TrackId);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub schema: u32,
    pub name: String,
    pub next_id: u32,
    pub sounds: BTreeMap<SoundId, Sound>,
    pub programs: BTreeMap<ProgramId, Program>,
    pub sequences: Vec<Sequence>,
    pub song: Vec<SongStep>,
    /// Where the Whole Mix knobs rest, so a project opens sounding as it was left.
    #[serde(default)]
    pub mix: WholeMix,
    /// Sounds that came in together, as a kit, a dropped folder or the parts of a split: the
    /// first and last of each. SOUNDS keeps them in the order they came, the newest batch first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub together: Vec<(SoundId, SoundId)>,
}

/// The live effects on everything: filter, echo and crunch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WholeMix {
    /// Below a half it closes from the top, above a half from the bottom.
    pub filter: f32,
    pub echo: f32,
    pub crunch: f32,
    /// How far apart echoes are, one of `ECHO_TIMES`.
    pub echo_time: u8,
}

/// The echo times to pick from: their name and their length in beats.
pub const ECHO_TIMES: [(&str, f64); 3] = [("1/8", 0.5), ("Dotted 1/8", 0.75), ("1/4", 1.0)];

impl Default for WholeMix {
    fn default() -> Self {
        Self {
            filter: 0.5,
            echo: 0.0,
            crunch: 0.0,
            // A dotted eighth, the echo that sits best in a groove.
            echo_time: 1,
        }
    }
}

impl WholeMix {
    /// How far apart echoes are, in beats.
    pub fn echo_beats(&self) -> f64 {
        ECHO_TIMES[usize::from(self.echo_time).min(ECHO_TIMES.len() - 1)].1
    }
}

impl Project {
    /// The name a layer goes by: its sound's, and for a part of a chop its number after it,
    /// as "Soul Loop 3".
    pub fn layer_name(&self, layer: &Layer) -> Option<String> {
        let name = &self.sounds.get(&layer.sound)?.name;
        Some(match layer.part {
            Some(part) => format!("{name} {part}"),
            None => name.clone(),
        })
    }

    /// The name of the sound a pad plays first, if it has one.
    pub fn pad_name(&self, pad: &Pad) -> Option<String> {
        self.layer_name(pad.layers.first()?)
    }

    /// One program, one one-bar sequence and one drum track, ready to play.
    pub fn new(name: impl Into<String>) -> Self {
        let program = ProgramId(1);
        Self {
            schema: SCHEMA,
            name: name.into(),
            next_id: 4,
            sounds: BTreeMap::new(),
            together: Vec::new(),
            programs: BTreeMap::from([(program, Program::default())]),
            sequences: vec![Sequence {
                id: SequenceId(2),
                name: "Sequence 1".into(),
                tempo: 120.0,
                meter: (4, 4),
                length: Length::Bars(1),
                swing: 0.5,
                tracks: vec![Track {
                    id: TrackId(3),
                    name: "Drums".into(),
                    kind: TrackKind::Drum(program),
                    events: Vec::new(),
                    level: 1.0,
                    pan: 0.0,
                    mute: false,
                }],
                moves: Vec::new(),
            }],
            song: Vec::new(),
            mix: WholeMix::default(),
        }
    }

    pub fn new_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Brings every number read from a file back into the range the app can play, and
    /// refuses a project whose shape is broken. A hand-edited or damaged file then opens,
    /// or says why not, rather than crashing or hanging.
    pub fn tidy(&mut self) -> Result<(), &'static str> {
        use crate::media::tempo::{MAX_SPEED, MIN_SPEED};
        let number = |x: f64, low: f64, high: f64, or: f64| {
            if x.is_finite() {
                x.clamp(low, high)
            } else {
                or
            }
        };
        if self.programs.is_empty() || self.sequences.is_empty() {
            return Err("has no pads or no sequence");
        }
        for program in self.programs.values_mut() {
            program.pads.resize_with(PADS, Pad::default);
            for pad in &mut program.pads {
                pad.layers.truncate(MAX_LAYERS);
                pad.inserts.truncate(MAX_INSERTS);
                for layer in &mut pad.layers {
                    layer.speed = number(layer.speed, MIN_SPEED, MAX_SPEED, 1.0);
                }
            }
        }
        for sequence in &mut self.sequences {
            if sequence.tracks.is_empty() {
                return Err("has a sequence with no tracks");
            }
            for track in &sequence.tracks {
                let TrackKind::Drum(program) = track.kind;
                if !self.programs.contains_key(&program) {
                    return Err("has a track with no pads");
                }
            }
            sequence.tempo = number(sequence.tempo, 40.0, 240.0, 120.0);
            sequence.swing = number(sequence.swing, 0.5, 0.75, 0.5);
            let (beats, unit) = sequence.meter;
            // The beat unit is a whole, half, quarter... note, down to a 64th.
            let unit = if unit.is_power_of_two() {
                unit.min(64)
            } else {
                4
            };
            sequence.meter = (beats.clamp(1, 32), unit);
            sequence.length = match sequence.length {
                Length::Bars(bars) => Length::Bars(bars.clamp(1, 256)),
                Length::Free(seconds) => Length::Free(number(seconds, 0.1, 3600.0, 4.0)),
            };
        }
        for sound in self.sounds.values_mut() {
            sound.bpm = sound.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0);
            sound.rate = sound.rate.max(1);
        }
        Ok(())
    }

    pub fn add_sound(&mut self, sound: Sound) -> SoundId {
        let id = SoundId(self.new_id());
        self.sounds.insert(id, sound);
        id
    }

    /// Marks the sounds from `first` to `last` as come in together.
    pub fn came_together(&mut self, first: SoundId, last: SoundId) {
        if first < last {
            self.together.push((first, last));
        }
    }

    /// The sounds in the order SOUNDS lists them: the newest first, but sounds that came in
    /// together keep their own order, so a kit reads from its first pad. Kit sounds of a
    /// project from before this was kept count as come in together.
    pub fn listed(&self) -> Vec<SoundId> {
        let batch = |id: SoundId| {
            (self.together.iter())
                .find(|(first, last)| (*first..=*last).contains(&id))
                .map(|(first, _)| *first)
        };
        let mut batches: Vec<Vec<SoundId>> = Vec::new();
        let mut last: Option<(Option<SoundId>, bool)> = None;
        for (&id, sound) in &self.sounds {
            let (of, kit) = (batch(id), sound.origin == Origin::Kit);
            let joins = last.is_some_and(|(was_of, was_kit)| match (was_of, of) {
                (Some(was), Some(now)) => was == now,
                (None, None) => was_kit && kit,
                _ => false,
            });
            match batches.last_mut() {
                Some(one) if joins => one.push(id),
                _ => batches.push(vec![id]),
            }
            last = Some((of, kit));
        }
        batches.into_iter().rev().flatten().collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub name: String,
    /// Inside the project folder, with forward slashes.
    pub file: String,
    pub frames: u64,
    pub rate: u32,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub origin: Origin,
}

impl Sound {
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    File,
    Song,
    Stem { song: SoundId, part: Part },
    Take,
    Kit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    Vocals,
    Drums,
    Bass,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub pads: Vec<Pad>,
}

impl Default for Program {
    fn default() -> Self {
        Self {
            pads: (0..PADS).map(|_| Pad::default()).collect(),
        }
    }
}

impl Program {
    /// The first empty pad from `from` on, going round, so new sounds never replace one.
    pub fn empty_pad(&self, from: usize) -> Option<usize> {
        (0..PADS)
            .map(|step| (from + step) % PADS)
            .find(|&pad| self.pads[pad].layers.is_empty())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PadMode {
    #[default]
    OneShot,
    Hold,
    Loop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LayerPick {
    /// Every layer whose velocity range holds the hit.
    #[default]
    Velocity,
    /// One after the other.
    Cycle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pad {
    pub layers: Vec<Layer>,
    pub pick: LayerPick,
    pub mode: PadMode,
    /// Waits for the next beat instead of playing at once.
    pub snap: bool,
    /// Hit again, it rings on under the new hit instead of being cut.
    pub ring: bool,
    pub mute: bool,
    pub choke: Option<u8>,
    pub color: u8,
    /// How much softer a soft hit is: 1 follows how hard you hit, 0 plays every hit the same.
    pub dynamics: f32,
    pub level: f32,
    pub pan: f32,
    /// How much goes on to the echo every pad shares.
    pub send: f32,
    pub inserts: Vec<Effect>,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            pick: LayerPick::default(),
            mode: PadMode::default(),
            snap: false,
            ring: false,
            mute: false,
            choke: None,
            color: 0,
            dynamics: 1.0,
            level: 0.9,
            pan: 0.0,
            send: 0.0,
            inserts: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stretch {
    /// Speed and pitch move on their own.
    #[default]
    Warp,
    /// Faster is higher, like a record.
    Vinyl,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub sound: SoundId,
    /// Frames of the sound that play.
    pub start: u64,
    pub end: u64,
    pub velocity: (u8, u8),
    pub gain: f32,
    pub normalize: bool,
    /// Seconds.
    pub fade_in: f32,
    pub fade_out: f32,
    pub speed: f64,
    pub semitones: i8,
    pub cents: i8,
    pub stretch: Stretch,
    pub reverse: bool,
    /// Which part of a chop this is, from 1: it is named after its sound, as "Soul Loop 3".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<u16>,
}

/// How long a whole sound fades in, in seconds: just enough to stop a click, so a drum
/// keeps all of its attack.
pub const WHOLE_FADE: f32 = 0.000_3;
/// How long a sound that starts in the middle of a wave fades in: there a short fade
/// would still tick.
pub const CUT_FADE: f32 = 0.004;

impl Layer {
    pub fn whole(id: SoundId, sound: &Sound) -> Self {
        Self {
            sound: id,
            start: 0,
            end: sound.frames,
            velocity: (1, 127),
            gain: 1.0,
            normalize: true,
            fade_in: WHOLE_FADE,
            fade_out: 0.012,
            speed: 1.0,
            semitones: 0,
            cents: 0,
            stretch: Stretch::Warp,
            reverse: false,
            part: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EffectKind {
    Space,
    Echo,
    Filter,
    Crunch,
    Punch,
    Eq,
    Chorus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    pub on: bool,
    pub amount: f32,
    pub mix: f32,
    pub params: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Length {
    Bars(u32),
    /// A take as long as it was played, in seconds.
    Free(f64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub id: SequenceId,
    pub name: String,
    pub tempo: f64,
    pub meter: (u8, u8),
    pub length: Length,
    /// Where the off-beat sixteenth falls: 0.5 is straight, 0.75 the most swing.
    pub swing: f64,
    pub tracks: Vec<Track>,
    /// Master knobs turned while recording, played back every time round.
    #[serde(default)]
    pub moves: Vec<Move>,
}

/// Where a master knob was, from this tick on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub tick: u32,
    /// Filter, echo or crunch.
    pub knob: u8,
    pub value: f32,
}

impl Sequence {
    pub fn ticks(&self) -> u32 {
        match self.length {
            Length::Bars(bars) => {
                bars * u32::from(self.meter.0) * PPQ * 4 / u32::from(self.meter.1)
            }
            Length::Free(seconds) => (seconds * self.tempo / 60.0 * f64::from(PPQ))
                .round()
                .max(1.0) as u32,
        }
    }

    pub fn seconds(&self) -> f64 {
        match self.length {
            Length::Bars(_) => f64::from(self.ticks()) / f64::from(PPQ) * 60.0 / self.tempo,
            Length::Free(seconds) => seconds,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrackKind {
    Drum(ProgramId),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,
    pub events: Vec<Event>,
    pub level: f32,
    pub pan: f32,
    pub mute: bool,
}

/// How one hit is shaped beyond how hard it is: what 16 Levels set besides loudness.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    /// How open a low-pass is, 0 to 1; 1 lets everything through.
    pub filter: f32,
    /// How much of the sound plays before it is let go, 0 to 1; 1 plays it whole.
    pub length: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            filter: 1.0,
            length: 1.0,
        }
    }
}

impl Shape {
    /// Plays the sound as it is.
    pub fn is_plain(&self) -> bool {
        self.filter >= 1.0 && self.length >= 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub tick: u32,
    pub pad: u8,
    pub velocity: u8,
    /// Semitones away from the pad's own pitch.
    #[serde(default)]
    pub tune: i8,
    pub length: u32,
    /// Percent.
    pub chance: u8,
    /// Hits played within the step.
    pub ratchet: u8,
    /// Filter and length, as 16 Levels played them.
    #[serde(default, skip_serializing_if = "Shape::is_plain")]
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongStep {
    pub sequence: SequenceId,
    pub repeats: u32,
}

/// The only selection there is. The sound on screen always follows from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub sequence: usize,
    pub track: usize,
    pub pad: usize,
    pub layer: usize,
}

impl Selection {
    pub fn pad_of<'a>(&self, project: &'a Project) -> Option<&'a Pad> {
        let track = project
            .sequences
            .get(self.sequence)?
            .tracks
            .get(self.track)?;
        let TrackKind::Drum(program) = track.kind;
        project.programs.get(&program)?.pads.get(self.pad)
    }

    pub fn pad_mut<'a>(&self, project: &'a mut Project) -> Option<&'a mut Pad> {
        let track = project
            .sequences
            .get(self.sequence)?
            .tracks
            .get(self.track)?;
        let TrackKind::Drum(program) = track.kind;
        project.programs.get_mut(&program)?.pads.get_mut(self.pad)
    }

    pub fn layer_of<'a>(&self, project: &'a Project) -> Option<&'a Layer> {
        self.pad_of(project)?.layers.get(self.layer)
    }

    pub fn sound_of<'a>(&self, project: &'a Project) -> Option<&'a Sound> {
        project.sounds.get(&self.layer_of(project)?.sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(name: &str) -> Sound {
        Sound {
            name: name.into(),
            file: format!("audio/{name}.wav"),
            frames: 48_000,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: Origin::File,
        }
    }

    fn put(project: &mut Project, pad: usize, name: &str) {
        let id = project.add_sound(sound(name));
        let layer = Layer::whole(id, &project.sounds[&id]);
        project.programs.get_mut(&ProgramId(1)).unwrap().pads[pad].layers = vec![layer];
    }

    #[test]
    fn sounds_that_came_together_keep_their_order() {
        let mut project = Project::new("Test");
        let kit = |project: &mut Project, name: &str| {
            let mut one = sound(name);
            one.origin = Origin::Kit;
            project.add_sound(one)
        };
        let kick = kit(&mut project, "Kick");
        let snare = kit(&mut project, "Snare");
        let take = project.add_sound(sound("Take"));
        let a = project.add_sound(sound("A"));
        let b = project.add_sound(sound("B"));
        project.came_together(a, b);
        let last = project.add_sound(sound("Last"));
        assert_eq!(project.listed(), [last, a, b, take, kick, snare]);
        let saved = serde_json::to_string(&project).unwrap();
        let back: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.listed(), project.listed());
        assert!(
            !serde_json::to_string(&Project::new("Empty"))
                .unwrap()
                .contains("together")
        );
    }

    #[test]
    fn a_part_of_a_chop_is_named_by_its_number() {
        let mut project = Project::new("Test");
        put(&mut project, 0, "Soul Loop");
        let pad = &mut project.programs.get_mut(&ProgramId(1)).unwrap().pads[0];
        let whole = pad.clone();
        pad.layers[0].part = Some(3);
        let pad = pad.clone();
        assert_eq!(project.pad_name(&whole).as_deref(), Some("Soul Loop"));
        assert_eq!(project.pad_name(&pad).as_deref(), Some("Soul Loop 3"));
        assert_eq!(project.pad_name(&Pad::default()), None);
        // Kept in a save, and left out of one when there is none.
        let saved = serde_json::to_string(&pad.layers[0]).unwrap();
        assert!(saved.contains("\"part\":3"), "{saved}");
        assert!(
            !serde_json::to_string(&whole.layers[0])
                .unwrap()
                .contains("part")
        );
        let back: Layer = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.part, Some(3));
    }

    #[test]
    fn the_shown_sound_is_always_the_selected_pads() {
        let mut project = Project::new("Test");
        put(&mut project, 0, "kick");
        put(&mut project, 5, "vocals");
        let mut selection = Selection::default();
        assert_eq!(selection.sound_of(&project).unwrap().name, "kick");
        selection.pad = 5;
        assert_eq!(selection.sound_of(&project).unwrap().name, "vocals");
        selection.pad = 6;
        assert!(selection.sound_of(&project).is_none());
    }

    #[test]
    fn four_stems_land_on_four_pads() {
        let mut project = Project::new("Test");
        put(&mut project, 1, "kick");
        let mut pads = Vec::new();
        for name in ["vocals", "drums", "bass", "other"] {
            let pad = project.programs[&ProgramId(1)].empty_pad(0).unwrap();
            put(&mut project, pad, name);
            pads.push(pad);
        }
        assert_eq!(pads, [0, 2, 3, 4]);
    }

    #[test]
    fn sequences_last_whole_bars_or_as_long_as_played() {
        let mut sequence = Project::new("Test").sequences.remove(0);
        assert_eq!(sequence.ticks(), 4 * PPQ);
        assert!((sequence.seconds() - 2.0).abs() < 1e-9);
        sequence.meter = (6, 8);
        assert_eq!(sequence.ticks(), 3 * PPQ);
        sequence.length = Length::Free(3.37);
        assert_eq!(sequence.seconds(), 3.37);
    }

    #[test]
    fn a_project_survives_saving() {
        let mut project = Project::new("Test");
        put(&mut project, 127, "kick");
        let json = serde_json::to_string(&project).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), project);
    }
}
