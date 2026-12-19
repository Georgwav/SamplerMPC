//! Opens projects of the first BeatPad as a copy. The old folder is only ever read.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use super::model::{Layer, Origin, Pad, PadMode, Project, Selection, Sound, SoundId, Stretch};
use super::store;
use crate::media::files;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Old {
    schema_version: u32,
    name: String,
    samples: Vec<OldSample>,
    #[serde(default)]
    pads: Vec<OldPad>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct OldSample {
    id: String,
    name: String,
    path: String,
    stem: Option<String>,
    kind: String,
    bpm: Option<f64>,
    key: Option<String>,
    start: f64,
    end: f64,
    speed: f64,
    pitch: f64,
    cents: f64,
    reverse: bool,
    gain: f32,
    normalize: bool,
    fade_in: f32,
    fade_out: f32,
    stretch_mode: String,
}

impl Default for OldSample {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Sound".into(),
            path: String::new(),
            stem: None,
            kind: String::new(),
            bpm: None,
            key: None,
            start: 0.0,
            end: 0.0,
            speed: 1.0,
            pitch: 0.0,
            cents: 0.0,
            reverse: false,
            gain: 1.0,
            normalize: false,
            fade_in: 0.002,
            fade_out: 0.01,
            stretch_mode: "warp".into(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldPad {
    id: usize,
    sample_id: Option<String>,
    #[serde(default = "full")]
    volume: f32,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    pan: f32,
    choke_group: Option<u8>,
}

fn full() -> f32 {
    0.9
}

/// Old projects that can be opened, by name.
pub fn found() -> Vec<(String, PathBuf)> {
    let old = crate::platform::music().join("BeatPad");
    let Ok(entries) = fs::read_dir(old) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().join(store::FILE).exists())
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .collect()
}

/// Returns the new folder, and the names of sounds that were missing.
pub fn import(old: &Path, home: &Path) -> Result<(PathBuf, Vec<String>), String> {
    let text = fs::read(old.join(store::FILE)).map_err(|_| "The old project can't be read")?;
    let found: Old = serde_json::from_slice(&text).map_err(|_| "This isn't a BeatPad project")?;
    if found.schema_version != 1 {
        return Err("This project is from another version of BeatPad".into());
    }
    let target = store::free_name(home, &found.name, "");
    let name = target
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    // Built out of sight, and only moved into place once it is whole.
    let building = home.join(format!(".{name}"));
    let _ = fs::remove_dir_all(&building);
    let audio = building.join("audio");
    fs::create_dir_all(&audio).map_err(|error| error.to_string())?;
    let mut project = Project::new(name);
    let mut missing = Vec::new();
    let mut copied: HashMap<String, (String, u64, u32)> = HashMap::new();
    let mut layers: HashMap<String, (Layer, u8)> = HashMap::new();
    let mut ids = Vec::new();
    for sample in found.samples {
        if !copied.contains_key(&sample.path) {
            match copy(old, &sample.path, &audio) {
                Ok(file) => drop(copied.insert(sample.path.clone(), file)),
                Err(()) => {
                    missing.push(sample.name);
                    continue;
                }
            }
        }
        let (file, frames, rate) = copied[&sample.path].clone();
        let color = color(sample.stem.as_deref());
        let sound = Sound {
            name: sample.name.clone(),
            file,
            frames,
            rate,
            bpm: sample.bpm,
            key: sample.key.clone(),
            origin: if sample.kind == "original" {
                Origin::Song
            } else {
                Origin::File
            },
        };
        let id = project.add_sound(sound);
        ids.push(id);
        layers.insert(sample.id.clone(), (layer(id, &project, &sample), color));
    }
    // They came in together: SOUNDS keeps them in the old project's order.
    if let (Some(&first), Some(&last)) = (ids.first(), ids.last()) {
        project.came_together(first, last);
    }
    for old in found.pads {
        let Some((layer, color)) = old.sample_id.and_then(|id| layers.get(&id).cloned()) else {
            continue;
        };
        let selection = Selection {
            pad: old.id,
            ..Selection::default()
        };
        if let Some(pad) = selection.pad_mut(&mut project) {
            *pad = Pad {
                layers: vec![layer],
                mode: match old.mode.as_str() {
                    "loop" => PadMode::Loop,
                    "hold" | "gate" => PadMode::Hold,
                    _ => PadMode::OneShot,
                },
                choke: old.choke_group,
                color,
                level: old.volume.clamp(0.0, 1.0),
                pan: old.pan.clamp(-1.0, 1.0),
                ..Pad::default()
            };
        }
    }
    store::save(&building, &project)
        .and_then(|()| fs::rename(&building, &target))
        .map_err(|error| error.to_string())?;
    Ok((target, missing))
}

fn copy(old: &Path, path: &str, audio: &Path) -> Result<(String, u64, u32), ()> {
    let path = Path::new(path);
    if !path
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(());
    }
    let from = old.join(path);
    let sound = files::read(&from).map_err(drop)?;
    let part =
        |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let to = store::free_name(audio, &part(path.file_stem()), &part(path.extension()));
    let bytes = fs::copy(&from, &to).map_err(drop)?;
    if fs::metadata(&from).map_err(drop)?.len() != bytes {
        return Err(());
    }
    let file = format!("audio/{}", part(to.file_name()));
    Ok((file, sound.frames.len() as u64, sound.rate))
}

fn color(stem: Option<&str>) -> u8 {
    match stem {
        Some("drums") => 0,
        Some("bass") => 1,
        Some("vocals") => 2,
        _ => 3,
    }
}

fn layer(id: SoundId, project: &Project, old: &OldSample) -> Layer {
    let sound = &project.sounds[&id];
    let frame = |seconds: f64| ((seconds * f64::from(sound.rate)) as u64).min(sound.frames);
    let end = if old.end > old.start {
        frame(old.end)
    } else {
        sound.frames
    };
    Layer {
        start: frame(old.start).min(end),
        end,
        gain: old.gain,
        normalize: old.normalize,
        fade_in: old.fade_in,
        fade_out: old.fade_out,
        speed: old.speed.clamp(0.25, 4.0),
        semitones: old.pitch.round().clamp(-24.0, 24.0) as i8,
        cents: old.cents.round().clamp(-50.0, 50.0) as i8,
        stretch: if old.stretch_mode == "warp" {
            Stretch::Warp
        } else {
            Stretch::Vinyl
        },
        reverse: old.reverse,
        ..Layer::whole(id, sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_an_old_project_and_names_what_is_missing() {
        let root = std::env::temp_dir().join(format!("samplermpc-import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (old, home) = (root.join("old"), root.join("new"));
        fs::create_dir_all(old.join("audio/samples")).unwrap();
        files::write(
            &old.join("audio/samples/Kick.wav"),
            &[[0.5; 2]; 4410],
            44_100,
        )
        .unwrap();
        let text = r#"{"schemaVersion":1,"name":"My beat","samples":[
            {"id":"a","name":"Kick","path":"audio/samples/Kick.wav","kind":"chop","end":0.05,"pitch":3},
            {"id":"b","name":"Gone","path":"audio/samples/Gone.wav"},
            {"id":"c","name":"Outside","path":"../secret.wav"}],
            "pads":[{"id":5,"sampleId":"a","mode":"loop","volume":0.4,"chokeGroup":2}]}"#;
        fs::write(old.join("project.json"), text).unwrap();
        let (folder, missing) = import(&old, &home).unwrap();
        assert_eq!(missing, ["Gone", "Outside"]);
        let project = store::load(&folder).unwrap();
        let pad = Selection {
            pad: 5,
            ..Selection::default()
        }
        .pad_of(&project)
        .unwrap()
        .clone();
        assert_eq!(
            (pad.mode, pad.level, pad.choke),
            (PadMode::Loop, 0.4, Some(2))
        );
        assert_eq!((pad.layers[0].end, pad.layers[0].semitones), (2205, 3));
        assert!(folder.join("audio/Kick.wav").exists());
        assert_eq!(fs::read_to_string(old.join("project.json")).unwrap(), text);
        fs::remove_dir_all(root).unwrap();
    }
}
