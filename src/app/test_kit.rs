//! Sounds for tests only. The device ships none and a new beat starts empty, so a test
//! that needs pads to play puts these plain thumps, hiss and tones there first.

use std::f32::consts::TAU;
use std::path::Path;

use super::library;
use crate::audio::engine::Frame;
use crate::media::files;
use crate::project::model::{Origin, Project, Selection, Sound};
use crate::project::store;

const RATE: u32 = 48_000;

/// A pad's name, colour, choke group, seconds and pitch (none is hiss).
type TestPad = (&'static str, u8, Option<u8>, f32, Option<f32>);

/// The sixteen pads, bottom row first.
const PADS: [TestPad; 16] = [
    ("Kick", 0, None, 0.59, Some(55.0)),
    ("Snare", 1, None, 0.32, None),
    ("Hat", 2, Some(1), 0.07, None),
    ("Open hat", 2, Some(1), 0.57, None),
    ("Deep kick", 0, None, 0.98, Some(45.0)),
    ("Clap", 1, None, 0.4, None),
    ("Rim", 1, None, 0.09, Some(1720.0)),
    ("Shaker", 2, None, 0.14, None),
    ("808", 0, None, 1.9, Some(43.65)),
    ("Low tom", 3, None, 0.56, Some(82.0)),
    ("High tom", 3, None, 0.42, Some(135.0)),
    ("Crash", 2, None, 2.55, None),
    ("Keys", 3, None, 2.08, Some(261.63)),
    ("Pluck", 3, None, 0.91, Some(349.23)),
    ("Vinyl", 2, None, 2.0, None),
    ("Perc", 3, None, 0.3, Some(620.0)),
];

/// A tone or hiss that dies away over its length and ends in silence.
fn sound(seconds: f32, pitch: Option<f32>) -> Vec<Frame> {
    let mut seed = 7u32;
    let frames = (seconds * RATE as f32) as usize;
    (0..frames)
        .map(|frame| {
            let time = frame as f32 / RATE as f32;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = (seed >> 8) as f32 / 8_388_608.0 - 1.0;
            let wave = pitch.map_or(hiss, |hertz| (time * hertz * TAU).sin());
            let fade = (-time * 5.0 / seconds).exp() * ((seconds - time) / 0.01).min(1.0);
            [wave * fade * 0.8; 2]
        })
        .collect()
}

/// Puts a beat with sixteen test sounds on its pads into `home`, unless a beat is there
/// already, so the app opens that instead of starting empty.
pub fn seed(home: &Path) {
    if store::latest(home).is_some() {
        return;
    }
    let folder = home.join("Beat");
    let mut project = Project::new("Beat".to_owned());
    let _ = std::fs::create_dir_all(folder.join("audio"));
    let mut ids = Vec::new();
    for (index, (name, color, choke, seconds, pitch)) in PADS.into_iter().enumerate() {
        let audio = sound(seconds, pitch);
        let file = format!("audio/{name}.wav");
        if files::write(&folder.join(&file), &audio, RATE).is_err() {
            continue;
        }
        let id = project.add_sound(Sound {
            name: name.into(),
            file,
            frames: audio.len() as u64,
            rate: RATE,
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
            pad.choke = choke;
            pad.color = color;
        }
    }
    // They came together, so they are one kit, as a dropped folder of drums is.
    if let (Some(&first), Some(&last)) = (ids.first(), ids.last()) {
        project.came_together(first, last);
    }
    let _ = store::save(&folder, &project);
}
