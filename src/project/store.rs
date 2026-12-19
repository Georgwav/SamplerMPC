//! A project is a folder: `project.json` and the sounds it uses in `audio/`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::model::{Project, SCHEMA};

pub const FILE: &str = "project.json";

/// Where projects are kept.
pub fn home() -> PathBuf {
    crate::platform::music().join("SamplerMPC")
}

/// Where the app keeps its own things: settings and the splitter.
pub fn support() -> PathBuf {
    crate::platform::app_data().join("SamplerMPC")
}

/// Writes a new file and swaps it in, so a crash never leaves half a project.
pub fn save(folder: &Path, project: &Project) -> io::Result<()> {
    fs::create_dir_all(folder.join("audio"))?;
    let part = folder.join("project.json.part");
    let mut file = fs::File::create(&part)?;
    file.write_all(&serde_json::to_vec(project)?)?;
    file.sync_all()?;
    fs::rename(part, folder.join(FILE))
}

pub fn load(folder: &Path) -> Result<Project, String> {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let text = fs::read(folder.join(FILE)).map_err(|_| format!("{name} can't be opened"))?;
    let mut project: Project = serde_json::from_slice(&text)
        .map_err(|_| format!("{name} is damaged or from another app"))?;
    if project.schema > SCHEMA {
        return Err(format!("{name} needs a newer version of this app"));
    }
    // A project may only use what is in its own folder.
    // Files are written with '/', so a '\\' or a drive is someone pointing elsewhere.
    let escapes = |file: &str| {
        file.contains('\\')
            || !Path::new(file)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
    };
    if project.sounds.values().any(|sound| escapes(&sound.file)) {
        return Err(format!("{name} uses sounds outside its folder"));
    }
    project
        .tidy()
        .map_err(|why| format!("{name} is damaged: it {why}"))?;
    Ok(project)
}

/// Every project, the one changed last first.
pub fn all(home: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|entry| {
            let changed = entry.path().join(FILE).metadata().ok()?.modified().ok()?;
            Some((changed, entry.path()))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, path)| path).collect()
}

/// Copies a folder and everything in it.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let there = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &there)?;
        } else {
            fs::copy(entry.path(), there)?;
        }
    }
    Ok(())
}

/// Moves a folder to the Trash, where it can still be taken back from.
pub fn trash(folder: &Path) -> io::Result<()> {
    crate::platform::trash(folder)
}

/// The project changed last.
pub fn latest(home: &Path) -> Option<PathBuf> {
    all(home).into_iter().next()
}

/// A character every computer allows in a file name.
pub fn file_safe(c: char) -> bool {
    !c.is_control() && !matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
}

/// A path in `folder` nothing uses yet: "Beat.wav", "Beat 2.wav" and so on.
pub fn free_name(folder: &Path, stem: &str, extension: &str) -> PathBuf {
    let clean: String = stem
        .chars()
        .map(|c| if file_safe(c) { c } else { '-' })
        .collect();
    // Windows drops a trailing dot and keeps some names for devices.
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    let reserved = |stem: &str| {
        let stem = stem
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let numbered = |prefix: &str| {
            stem.strip_prefix(prefix)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        };
        matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
    };
    let clean = if clean.is_empty() {
        "Sound".to_owned()
    } else if reserved(clean) {
        format!("_{clean}")
    } else {
        clean.to_owned()
    };
    let dot = if extension.is_empty() { "" } else { "." };
    (1..)
        .map(|number| match number {
            1 => folder.join(format!("{clean}{dot}{extension}")),
            _ => folder.join(format!("{clean} {number}{dot}{extension}")),
        })
        .find(|path| !path.exists())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::{Origin, Sound};

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("samplermpc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn saves_and_opens_the_latest() {
        let home = folder("store");
        let project = Project::new("Beat");
        save(&home.join("Beat"), &project).unwrap();
        let found = latest(&home).unwrap();
        assert_eq!(load(&found).unwrap(), project);
        assert_eq!(free_name(&home, "Beat", ""), home.join("Beat 2"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn refuses_sounds_outside_the_folder() {
        let home = folder("escape");
        let mut project = Project::new("Bad");
        project.add_sound(Sound {
            name: "x".into(),
            file: "audio/../../x.wav".into(),
            frames: 1,
            rate: 1,
            bpm: None,
            key: None,
            origin: Origin::File,
        });
        save(&home, &project).unwrap();
        assert!(load(&home).unwrap_err().contains("outside"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn refuses_windows_paths_outside_the_folder() {
        let home = folder("escape-windows");
        for file in ["audio\\..\\..\\x.wav", "C:\\x.wav", "\\\\server\\x.wav"] {
            let mut project = Project::new("Bad");
            project.add_sound(Sound {
                name: "x".into(),
                file: file.into(),
                frames: 1,
                rate: 1,
                bpm: None,
                key: None,
                origin: Origin::File,
            });
            save(&home, &project).unwrap();
            assert!(load(&home).unwrap_err().contains("outside"), "{file}");
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn names_files_any_computer_can_keep() {
        let home = folder("names");
        assert_eq!(
            free_name(&home, "Vox? *hard* \"x\"", "wav"),
            home.join("Vox- -hard- -x-.wav")
        );
        assert_eq!(free_name(&home, "Beat.", "wav"), home.join("Beat.wav"));
        assert_eq!(free_name(&home, "con", "wav"), home.join("_con.wav"));
        assert_eq!(
            free_name(&home, "Com1.take", "wav"),
            home.join("_Com1.take.wav")
        );
        assert_eq!(free_name(&home, "Comet", "wav"), home.join("Comet.wav"));
        assert_eq!(free_name(&home, " . ", "wav"), home.join("Sound.wav"));
    }

    #[test]
    fn damaged_numbers_open_in_range_and_play() {
        use crate::project::model::{Length, PADS};
        let home = folder("damaged");
        let mut project = Project::new("Odd");
        let sequence = &mut project.sequences[0];
        sequence.tempo = 0.0;
        sequence.meter = (0, 0);
        sequence.swing = 5.0;
        sequence.length = Length::Bars(0);
        project
            .programs
            .values_mut()
            .for_each(|program| program.pads.truncate(3));
        save(&home, &project).unwrap();
        let opened = load(&home).unwrap();
        let sequence = &opened.sequences[0];
        assert_eq!(sequence.tempo, 40.0);
        assert_eq!(sequence.meter, (1, 4));
        assert_eq!(sequence.swing, 0.75);
        assert!(sequence.ticks() > 0);
        assert!(
            opened
                .programs
                .values()
                .all(|program| program.pads.len() == PADS)
        );
        crate::project::pattern::sequence(&opened, sequence, 48_000, true, &[]);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_project_with_no_sequence_says_it_is_damaged() {
        let home = folder("hollow");
        let mut project = Project::new("Hollow");
        project.sequences.clear();
        save(&home, &project).unwrap();
        assert!(load(&home).unwrap_err().contains("damaged"));
        fs::remove_dir_all(home).unwrap();
    }
}
