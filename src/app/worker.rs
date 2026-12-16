//! Slow work, away from the window: reading files and preparing audio.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use crate::audio::clip;
use crate::audio::engine::{Clip, Command, Frame, Hit, Kit, Pattern, engine};
use crate::media::analyse;
use crate::media::files::{self, Audio};
use crate::project::import;
use crate::project::model::{Effect, Layer, Origin, SoundId};
use crate::project::store;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub enum Job {
    /// Brings a file into the project folder.
    Add {
        path: PathBuf,
        folder: PathBuf,
    },
    /// Keeps a recording as a file of the project.
    Keep {
        frames: Vec<Frame>,
        rate: u32,
        folder: PathBuf,
    },
    Analyse {
        sound: SoundId,
        audio: Arc<Audio>,
    },
    Import {
        old: PathBuf,
        home: PathBuf,
    },
    Export(Export),
    Read {
        sound: SoundId,
        path: PathBuf,
    },
    Clip {
        key: String,
        audio: Arc<Audio>,
        layer: Layer,
        inserts: Vec<Effect>,
        rate: u32,
    },
}

pub struct Export {
    pub names: Vec<String>,
    pub kit: Arc<Kit>,
    pub pattern: Pattern,
    pub rate: u32,
    pub folder: PathBuf,
    pub name: String,
}

pub struct Added {
    pub origin: Origin,
    pub name: String,
    pub file: String,
    pub audio: Arc<Audio>,
}

pub enum Done {
    Added(Result<Added, String>),
    Analysed(SoundId, Option<f64>, Option<String>),
    Imported(Result<(PathBuf, Vec<String>), String>),
    Exported(Result<PathBuf, String>),
    Read(SoundId, Result<Arc<Audio>, String>),
    Clip(String, Arc<Clip>),
}

pub struct Worker {
    files: Sender<Job>,
    clips: Sender<Job>,
    done: Receiver<Done>,
    /// Clips still needed; older versions of a turning knob are skipped.
    wanted: Arc<Mutex<HashSet<String>>>,
}

impl Worker {
    pub fn new(wake: &Wake) -> Self {
        let (results, done) = channel();
        let wanted = Arc::new(Mutex::new(HashSet::new()));
        let start = || {
            let (sender, jobs) = channel::<Job>();
            let (results, wake, wanted) = (results.clone(), Arc::clone(wake), Arc::clone(&wanted));
            std::thread::spawn(move || {
                for job in jobs {
                    if let Some(done) = run(job, &wanted) {
                        if results.send(done).is_err() {
                            return;
                        }
                        wake();
                    }
                }
            });
            sender
        };
        Self {
            files: start(),
            clips: start(),
            done,
            wanted,
        }
    }

    pub fn want(&self, keys: HashSet<String>) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = keys;
    }

    pub fn send(&self, job: Job) {
        let queue = if matches!(job, Job::Clip { .. }) {
            &self.clips
        } else {
            &self.files
        };
        // The threads live as long as this does.
        let _ = queue.send(job);
    }

    pub fn next(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }
}

fn run(job: Job, wanted: &Mutex<HashSet<String>>) -> Option<Done> {
    Some(match job {
        Job::Add { path, folder } => Done::Added(add(&path, &folder)),
        Job::Keep {
            frames,
            rate,
            folder,
        } => Done::Added(keep(frames, rate, &folder)),
        Job::Analyse { sound, audio } => {
            let mono = audio.mono();
            Done::Analysed(
                sound,
                analyse::tempo(&mono, audio.rate),
                analyse::key(&mono, audio.rate),
            )
        }
        Job::Import { old, home } => Done::Imported(import::import(&old, &home)),
        Job::Export(export) => Done::Exported(write_out(&export)),
        Job::Read { sound, path } => Done::Read(sound, files::read(&path).map(Arc::new)),
        Job::Clip {
            key,
            audio,
            layer,
            inserts,
            rate,
        } => {
            if !wanted
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&key)
            {
                return None;
            }
            let clip = clip::render(&audio.frames, audio.rate, &layer, &inserts, rate);
            Done::Clip(key, Arc::new(clip))
        }
    })
}

fn add(path: &Path, folder: &std::path::Path) -> Result<Added, String> {
    let audio = Arc::new(files::read(path)?);
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let inside = folder.join("audio");
    let copy = store::free_name(&inside, &name, &extension);
    std::fs::create_dir_all(&inside)
        .and_then(|()| std::fs::copy(path, &copy))
        .map_err(|error| format!("{name} can't be copied: {error}"))?;
    let file = format!(
        "audio/{}",
        copy.file_name().unwrap_or_default().to_string_lossy()
    );
    Ok(Added {
        origin: Origin::File,
        name,
        file,
        audio,
    })
}

fn keep(frames: Vec<Frame>, rate: u32, folder: &Path) -> Result<Added, String> {
    let path = store::free_name(&folder.join("audio"), "Take", "wav");
    files::write(&path, &frames, rate)
        .map_err(|error| format!("The take can't be saved: {error}"))?;
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    Ok(Added {
        origin: Origin::Take,
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        file: format!("audio/{file}"),
        audio: Arc::new(Audio { frames, rate }),
    })
}

/// Plays everything through the same engine you hear, as fast as it goes.
fn write_out(export: &Export) -> Result<PathBuf, String> {
    let folder = store::free_name(&export.folder, &export.name, "");
    let failed = |error: std::io::Error| format!("Not exported: {error}");
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let mix = folder.join("Mix.wav");
    let write = |path: &Path, hits: Vec<Hit>| {
        files::write(path, &play(export, hits), export.rate).map_err(failed)
    };
    write(&mix, export.pattern.hits.clone())?;
    for (pad, name) in export.names.iter().enumerate() {
        let hits = export
            .pattern
            .hits
            .iter()
            .filter(|hit| usize::from(hit.pad) == pad);
        let hits: Vec<Hit> = hits.copied().collect();
        if !hits.is_empty() {
            write(&store::free_name(&folder, name, "wav"), hits)?;
        }
    }
    Ok(mix)
}

/// The hits once through, and whatever still rings after them.
fn play(export: &Export, hits: Vec<Hit>) -> Vec<Frame> {
    let (length, rate) = (export.pattern.length as usize, export.rate as usize);
    let (mut remote, mut engine) = engine(export.rate);
    let pattern = Pattern {
        hits,
        length: u64::MAX,
        beat: 0.0,
    };
    remote.send(Command::Kit(Arc::clone(&export.kit)));
    remote.send(Command::Pattern(Arc::new(pattern)));
    remote.send(Command::Play);
    let mut audio = vec![[0.0; 2]; (length + rate * 12).next_multiple_of(512)];
    let mut end = audio.len();
    for (block, part) in audio.chunks_mut(512).enumerate() {
        if block * 512 >= length {
            if block * 512 < length + 512 {
                // Lets loops go; everything else rings out.
                remote.send(Command::Stop);
            }
            let status = &remote.status;
            // Done once nothing plays and the echo has rung out too.
            if part.len() < 512
                || (status.voices.load(Relaxed) == 0 && !status.ringing.load(Relaxed))
            {
                end = block * 512;
                break;
            }
        }
        engine.process(part);
        // Takes in what was played, so the engine never waits for room.
        while remote.report().is_some() {}
        remote.clean();
    }
    audio.truncate(end.max(length));
    audio
}
