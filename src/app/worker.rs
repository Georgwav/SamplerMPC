//! Slow work, away from the window: reading files and preparing audio.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use crate::audio::clip;
use crate::audio::engine::{Clip, Command, Frame, Hit, Kit, Pattern, engine};
use crate::audio::master::{CEILING, Master};
use crate::media::analyse;
use crate::media::files::{self, Audio, Depth};
use crate::project::import;
use crate::project::model::{Effect, Layer, Origin, SoundId};
use crate::project::store;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub enum Job {
    /// Brings a file into the project folder.
    Add {
        path: PathBuf,
        folder: PathBuf,
        to: Goes,
    },
    /// Keeps a recording as a file of the project.
    /// Saves sound into the project as a new one, named like `name`.
    Keep {
        frames: Vec<Frame>,
        rate: u32,
        folder: PathBuf,
        name: String,
        origin: Origin,
        to: Goes,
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
    /// Reads a file outside the project, to hear it.
    Hear {
        path: PathBuf,
    },
    Clip {
        key: String,
        audio: Arc<Audio>,
        layer: Layer,
        inserts: Vec<Effect>,
        rate: u32,
    },
    /// The copies a clip needs to play higher, made after the clip itself so a pad plays
    /// at its own pitch as soon as it can.
    Higher {
        key: String,
        audio: Vec<Frame>,
        rate: u32,
    },
    /// The start of a sound tuned as the knobs say, to hear once; only the latest is made.
    Preview {
        ticket: u64,
        audio: Arc<Audio>,
        frames: usize,
        layer: Layer,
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
    /// The master filter, echo and crunch as they are heard now.
    pub master: Master,
    /// Frames between two echoes of the pads' echo send.
    pub echo: usize,
    /// A file for each pad played, beside the mix and turned up as much as the mix was.
    pub pads: bool,
    pub depth: Depth,
    /// How far it has got, in thousandths, for the screen to show.
    pub progress: Arc<AtomicU32>,
}

/// Where a file brought in goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goes {
    /// Onto the pad pressed next: one file on its own.
    Pad,
    /// A take: onto the pad pressed next, or thrown away.
    Take,
    /// Saved as it sounds: onto the pad pressed next, played as it is.
    Edit,
    /// Onto this pad of the 128.
    At(usize),
    /// Only into Sounds: one of many.
    Sounds,
    /// In place of a sound whose file went missing.
    Replace(SoundId),
}

pub struct Added {
    pub to: Goes,
    pub origin: Origin,
    pub name: String,
    pub file: String,
    pub audio: Arc<Audio>,
}

pub enum Done {
    /// Where it was going, and how it went.
    Added(Goes, Result<Added, String>),
    Analysed(SoundId, Option<f64>, Option<String>),
    Imported(Result<(PathBuf, Vec<String>), String>),
    /// The mix, and how many files were written.
    Exported(Result<(PathBuf, usize), String>),
    Read(SoundId, Result<Arc<Audio>, String>),
    Heard(PathBuf, Result<Arc<Audio>, String>),
    Clip(String, Arc<Clip>),
    Preview(u64, Arc<Clip>),
}

pub struct Worker {
    files: Sender<Job>,
    clips: Sender<Job>,
    /// Makes the copies for playing higher, after the clip itself.
    higher: Sender<Job>,
    done: Receiver<Done>,
    /// Clips still needed; older versions of a turning knob are skipped.
    wanted: Arc<Mutex<HashSet<String>>>,
    /// The latest preview asked for; older ones are skipped.
    preview: Arc<AtomicU64>,
}

impl Worker {
    pub fn new(wake: &Wake) -> Self {
        let (results, done) = channel();
        let wanted = Arc::new(Mutex::new(HashSet::new()));
        let preview = Arc::new(AtomicU64::new(0));
        let start = |later: Option<Sender<Job>>| {
            let (sender, jobs) = channel::<Job>();
            let (results, wake, wanted) = (results.clone(), Arc::clone(wake), Arc::clone(&wanted));
            let preview = Arc::clone(&preview);
            std::thread::spawn(move || {
                for job in jobs {
                    if let Some(done) = run(job, &wanted, &preview, later.as_ref()) {
                        if results.send(done).is_err() {
                            return;
                        }
                        wake();
                    }
                }
            });
            sender
        };
        let higher = start(None);
        Self {
            files: start(None),
            clips: start(Some(higher.clone())),
            higher,
            done,
            wanted,
            preview,
        }
    }

    pub fn want(&self, keys: HashSet<String>) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = keys;
    }

    pub fn send(&self, job: Job) {
        if let Job::Preview { ticket, .. } = &job {
            self.preview.store(*ticket, Relaxed);
        }
        let queue = if matches!(job, Job::Clip { .. } | Job::Preview { .. }) {
            &self.clips
        } else {
            &self.files
        };
        // The threads live as long as this does.
        let _ = queue.send(job);
    }

    /// Makes a layer's clip here and now, for a pad just given its sound: its own pitch at
    /// once, the copies for playing higher after, as `Job::Clip` would.
    pub fn clip_now(
        &self,
        key: &str,
        audio: &Audio,
        layer: &Layer,
        inserts: &[Effect],
        rate: u32,
    ) -> Arc<Clip> {
        let audio = clip::render_once(&audio.frames, audio.rate, layer, inserts, rate);
        if !clip::gets_higher(&audio, rate) {
            return Arc::new(Clip::new(audio));
        }
        self.wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned());
        let clip = Arc::new(Clip::new(audio.clone()));
        let _ = self.higher.send(Job::Higher {
            key: key.to_owned(),
            audio,
            rate,
        });
        clip
    }

    pub fn next(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }
}

fn run(
    job: Job,
    wanted: &Mutex<HashSet<String>>,
    preview: &AtomicU64,
    later: Option<&Sender<Job>>,
) -> Option<Done> {
    let still_wanted = |key: &String| {
        wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(key)
    };
    Some(match job {
        Job::Add { path, folder, to } => Done::Added(to, add(&path, &folder, to)),
        Job::Keep {
            frames,
            rate,
            folder,
            name,
            origin,
            to,
        } => Done::Added(to, keep(frames, rate, &folder, &name, origin, to)),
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
        Job::Hear { path } => {
            let audio = files::read(&path).map(Arc::new);
            Done::Heard(path, audio)
        }
        Job::Clip {
            key,
            audio,
            layer,
            inserts,
            rate,
        } => {
            if !still_wanted(&key) {
                return None;
            }
            let audio = clip::render_once(&audio.frames, audio.rate, &layer, &inserts, rate);
            // The pad plays as soon as its own pitch is ready; the copies for playing it
            // higher (six more passes over it) follow on their own thread.
            if let Some(later) = later
                && clip::gets_higher(&audio, rate)
            {
                let _ = later.send(Job::Higher {
                    key: key.clone(),
                    audio: audio.clone(),
                    rate,
                });
                return Some(Done::Clip(key, Arc::new(Clip::new(audio))));
            }
            Done::Clip(key, Arc::new(clip::finished(audio, rate)))
        }
        Job::Higher { key, audio, rate } => {
            if !still_wanted(&key) {
                return None;
            }
            Done::Clip(key, Arc::new(clip::with_higher(audio, rate)))
        }
        Job::Preview {
            ticket,
            audio,
            frames,
            layer,
            rate,
        } => {
            if preview.load(Relaxed) != ticket {
                return None;
            }
            let start = &audio.frames[..frames.min(audio.frames.len())];
            let heard = clip::render_once(start, audio.rate, &layer, &[], rate);
            Done::Preview(ticket, Arc::new(Clip::new(heard)))
        }
    })
}

fn add(path: &Path, folder: &Path, to: Goes) -> Result<Added, String> {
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
        to,
        origin: Origin::File,
        name,
        file,
        audio,
    })
}

fn keep(
    frames: Vec<Frame>,
    rate: u32,
    folder: &Path,
    name: &str,
    origin: Origin,
    to: Goes,
) -> Result<Added, String> {
    // A name that is also a file name: no slashes or colons from a sound's name.
    let name: String = name
        .chars()
        .map(|one| if store::file_safe(one) { one } else { '-' })
        .collect();
    let name = if name.trim().is_empty() {
        "Sound"
    } else {
        name.trim()
    };
    let path = store::free_name(&folder.join("audio"), name, "wav");
    files::write(&path, &frames, rate)
        .map_err(|error| format!("{name} can't be saved: {error}"))?;
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    Ok(Added {
        to,
        origin,
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        file: format!("audio/{file}"),
        audio: Arc::new(Audio { frames, rate }),
    })
}

/// Where the loudest moment of an exported mix sits: 1 dB under full level, where the
/// limiter holds a loud one anyway.
const TOP: f32 = CEILING;
/// The most a quiet mix is turned up, 12 dB, so a near-silent one is not blown up into hiss.
const MOST_LIFT: f32 = 3.981;

/// Plays everything through the same engine you hear, as fast as it goes. A mix that comes
/// out quiet is turned up as a whole until its loudest moment sits 1 dB under full level, so
/// the file is as loud as it can be without changing how it sounds. The pad files are turned
/// up by the same amount, so together they still add up to the mix.
fn write_out(export: &Export) -> Result<(PathBuf, usize), String> {
    let failed = |error: std::io::Error| format!("Not exported: {error}");
    std::fs::create_dir_all(&export.folder).map_err(failed)?;
    // The file is named after the beat: "exports/Beat.wav", then "Beat 2.wav". With a file
    // for each pad they share a folder, "exports/Beat/Beat.wav".
    let (folder, mix) = if export.pads {
        let folder = store::free_name(&export.folder, &export.name, "");
        std::fs::create_dir_all(&folder).map_err(failed)?;
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let mix = folder.join(format!("{name}.wav"));
        (folder, mix)
    } else {
        let mix = store::free_name(&export.folder, &export.name, "wav");
        (export.folder.clone(), mix)
    };
    let pads: Vec<(&String, Vec<Hit>)> = if export.pads {
        let of = |pad: usize| {
            let hits = export.pattern.hits.iter();
            hits.filter(|hit| usize::from(hit.pad) == pad)
                .copied()
                .collect::<Vec<_>>()
        };
        let all = export.names.iter().enumerate();
        all.map(|(pad, name)| (name, of(pad)))
            .filter(|(_, hits)| !hits.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let files = pads.len() + 1;
    let render = |hits: Vec<Hit>, done: usize| {
        let shown = |share: f32| {
            let share = (done as f32 + share) / files as f32;
            export
                .progress
                .store((share * 1000.0) as u32, Ordering::Relaxed);
        };
        play(export, hits, &shown)
    };
    let write = |path: &Path, mut audio: Vec<Frame>, by: f32| {
        turn_up(&mut audio, by);
        files::write_as(path, &audio, export.rate, export.depth).map_err(failed)
    };
    let audio = render(export.pattern.hits.clone(), 0);
    // Measured on the mix alone; every file of the export is then turned up alike.
    let by = lift(&audio);
    write(&mix, audio, by)?;
    for (done, (name, hits)) in pads.into_iter().enumerate() {
        let audio = render(hits, done + 1);
        write(&store::free_name(&folder, name, "wav"), audio, by)?;
    }
    export.progress.store(1000, Ordering::Relaxed);
    Ok((mix, files))
}

/// How much to turn a finished mix up so its loudest moment sits 1 dB under full level.
/// Never down, never more than 12 dB, and silence is left alone.
fn lift(audio: &[Frame]) -> f32 {
    let peak = audio
        .as_flattened()
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    if peak > 0.0 && peak < TOP {
        (TOP / peak).min(MOST_LIFT)
    } else {
        1.0
    }
}

/// Makes all of it louder by the same amount, which keeps its sound and only moves its level.
fn turn_up(audio: &mut [Frame], by: f32) {
    if by != 1.0 {
        for sample in audio.as_flattened_mut() {
            *sample *= by;
        }
    }
}

/// The hits once through, and whatever still rings after them.
fn play(export: &Export, hits: Vec<Hit>, shown: &dyn Fn(f32)) -> Vec<Frame> {
    let (length, rate) = (export.pattern.length as usize, export.rate as usize);
    let (mut remote, mut engine) = engine(export.rate);
    let pattern = Pattern {
        hits,
        length: u64::MAX,
        beat: 0.0,
    };
    remote.send(Command::Kit(Arc::clone(&export.kit)));
    // The same master and echo as playback, so the file sounds like what was heard.
    remote.send(Command::Master(export.master));
    remote.send(Command::EchoTime(export.echo));
    remote.send(Command::Pattern(Arc::new(pattern)));
    remote.send(Command::Play);
    // The engine plays everything a moment late; that much more is played and its start
    // dropped, so the file begins on the first frame and is as long as the music.
    let late = engine.latency();
    let most = (length + rate * 12).next_multiple_of(512);
    let mut audio = vec![[0.0; 2]; most + late];
    let mut end = most;
    for (block, part) in audio[..most].chunks_mut(512).enumerate() {
        if block % 64 == 0 {
            shown(((block * 512) as f32 / (length + rate).max(1) as f32).min(0.99));
        }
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
    engine.process(&mut audio[end..end + late]);
    audio.drain(..late);
    audio.truncate(end.max(length));
    audio
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::engine::{KitLayer, KitPad};

    fn export(master: Master) -> Export {
        // Loud noise, so a closed filter takes most of it away.
        let mut seed = 1u32;
        let noise: Vec<Frame> = (0..24_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let x = (seed >> 8) as f32 / (1u32 << 24) as f32 * 1.6 - 0.8;
                [x, x]
            })
            .collect();
        let pad = KitPad {
            layers: vec![KitLayer {
                clip: Arc::new(Clip::new(noise)),
                velocity: (0, 127),
                gain: 1.0,
            }],
            ..KitPad::default()
        };
        let hit = Hit {
            frame: 0,
            pad: 0,
            velocity: 127,
            tune: 0,
            length: 0,
            after: 0,
            chance: 100,
            gain: 1.0,
            pan: 0.0,
            shape: Default::default(),
        };
        Export {
            names: vec!["Noise".into()],
            kit: Arc::new(Kit(vec![Some(pad)])),
            pattern: Pattern {
                hits: vec![hit],
                length: 24_000,
                beat: 0.0,
            },
            rate: 48_000,
            folder: PathBuf::new(),
            name: String::new(),
            master,
            echo: 18_000,
            pads: false,
            depth: Depth::Float32,
            progress: Arc::default(),
        }
    }

    fn loudness(audio: &[Frame]) -> f32 {
        audio.iter().map(|frame| frame[0] * frame[0]).sum::<f32>() / audio.len() as f32
    }

    #[test]
    fn the_export_goes_through_the_master_as_heard() {
        let open = play(
            &export(Master::default()),
            vec![export(Master::default()).pattern.hits[0]],
            &|_| {},
        );
        let closed = Master {
            filter: 0.02,
            ..Master::default()
        };
        let shut = play(
            &export(closed),
            vec![export(closed).pattern.hits[0]],
            &|_| {},
        );
        let (open, shut) = (
            loudness(&open[2_400..20_000]),
            loudness(&shut[2_400..20_000]),
        );
        assert!(shut < open * 0.5, "{shut} is not quieter than {open}");
    }

    /// A soft kick on the first pad and a softer tone on the second, written as they are.
    fn quiet(folder: &str, pads: bool) -> Export {
        let sound = |hertz: f32, peak: f32| {
            let frames = (0..12_000).map(|i| {
                let time = i as f32 / 48_000.0;
                let x = (time * hertz * std::f32::consts::TAU).sin() * (-time * 12.0).exp() * peak;
                [x, x]
            });
            Some(KitPad {
                layers: vec![KitLayer {
                    clip: Arc::new(Clip::new(frames.collect())),
                    velocity: (0, 127),
                    gain: 1.0,
                }],
                ..KitPad::default()
            })
        };
        let first = export(Master::default());
        let hit = first.pattern.hits[0];
        let tone = Hit {
            frame: 6_000,
            pad: 1,
            ..hit
        };
        Export {
            names: vec!["A01 Kick".into(), "A02 Tone".into()],
            kit: Arc::new(Kit(vec![sound(60.0, 0.3), sound(440.0, 0.1)])),
            pattern: Pattern {
                hits: if pads { vec![hit, tone] } else { vec![hit] },
                length: 24_000,
                beat: 0.0,
            },
            // A folder of its own, which the test takes away again when it is done.
            folder: std::env::temp_dir()
                .join(format!("samplermpc-{folder}-{}", std::process::id())),
            name: "Beat".into(),
            pads,
            ..first
        }
    }

    fn peak(audio: &[Frame]) -> f32 {
        let samples = audio.as_flattened().iter();
        samples.fold(0.0f32, |peak, sample| peak.max(sample.abs()))
    }

    #[test]
    fn a_quiet_beat_is_exported_one_decibel_under_full_level() {
        let export = quiet("quiet", false);
        let played = play(&export, export.pattern.hits.clone(), &|_| {});
        assert!(peak(&played) < 0.5, "the kick is soft: {}", peak(&played));
        let (mix, files) = write_out(&export).unwrap();
        let written = files::read(&mix).unwrap().frames;
        std::fs::remove_dir_all(&export.folder).unwrap();
        assert_eq!((files, written.len()), (1, played.len()));
        let under = 20.0 * (peak(&written) / 0.891).log10();
        assert!(under.abs() < 0.1, "{under} dB from 1 dB under full level");
        // Only louder: every sample is the played one times the same number.
        let by = lift(&played);
        let same = |(written, played): (&f32, &f32)| *written == *played * by;
        let pairs = written.as_flattened().iter().zip(played.as_flattened());
        assert!(by > 1.0 && { pairs }.all(same));
    }

    #[test]
    fn a_loud_mix_is_left_exactly_as_it_was_played() {
        let loud: Vec<Frame> = (0..4_800)
            .map(|i| {
                [
                    (i as f32 * 0.05).sin() * 0.95,
                    (i as f32 * 0.07).sin() * 0.4,
                ]
            })
            .collect();
        let mut written = loud.clone();
        assert_eq!(lift(&loud), 1.0);
        let by = lift(&loud);
        turn_up(&mut written, by);
        let bits = |audio: &[Frame]| -> Vec<u32> {
            let samples = audio.as_flattened().iter();
            samples.map(|sample| sample.to_bits()).collect()
        };
        assert_eq!(bits(&written), bits(&loud));
        // Over full level, as a 32-bit float file may be, it is not turned down either.
        assert_eq!(lift(&[[1.5, -0.2]]), 1.0);
    }

    #[test]
    fn silence_stays_silence_and_next_to_nothing_is_not_blown_up() {
        let mut silence = vec![[0.0f32; 2]; 4_800];
        assert_eq!(lift(&silence), 1.0);
        let by = lift(&silence);
        turn_up(&mut silence, by);
        assert!(silence.iter().all(|frame| *frame == [0.0; 2]));
        assert_eq!(lift(&[]), 1.0);
        // Hiss far down is turned up by 12 dB at most.
        assert_eq!(lift(&[[0.001, -0.0005]]), MOST_LIFT);
        assert!((20.0 * MOST_LIFT.log10() - 12.0).abs() < 0.01);
    }

    #[test]
    fn pad_files_are_turned_up_as_much_as_the_mix() {
        let export = quiet("pads", true);
        let all = play(&export, export.pattern.hits.clone(), &|_| {});
        let by = lift(&all);
        assert!(by > 1.0 && by < MOST_LIFT, "{by}");
        let (mix, files) = write_out(&export).unwrap();
        let folder = mix.parent().unwrap().to_owned();
        let read = |name: &str| files::read(&folder.join(name)).unwrap().frames;
        let (kick, tone) = (read("A01 Kick.wav"), read("A02 Tone.wav"));
        std::fs::remove_dir_all(&export.folder).unwrap();
        assert_eq!(files, 3);
        for (written, pad) in [(&kick, 0), (&tone, 1)] {
            let alone = play(&export, vec![export.pattern.hits[pad]], &|_| {});
            let same = |(written, alone): (&f32, &f32)| *written == *alone * by;
            let pairs = written.as_flattened().iter().zip(alone.as_flattened());
            assert!(written.len() == alone.len() && { pairs }.all(same));
        }
        // The tone's own peak is far lower: it kept its place under the kick.
        assert!(peak(&tone) < peak(&kick) * 0.5);
    }

    #[test]
    fn the_export_starts_on_the_first_frame_and_is_as_long_as_the_music() {
        // One click on the very first frame, loud enough for the limiter to work.
        let mut click = vec![[0.0; 2]; 1000];
        click[0] = [1.5; 2];
        let mut export = export(Master::default());
        let Some(pad) = &export.kit.0[0] else {
            unreachable!()
        };
        let layer = KitLayer {
            clip: Arc::new(Clip::new(click)),
            ..pad.layers[0].clone()
        };
        export.kit = Arc::new(Kit(vec![Some(KitPad {
            layers: vec![layer],
            ..pad.clone()
        })]));
        let hit = export.pattern.hits[0];
        let again = Hit {
            frame: 23_999,
            ..hit
        };
        let audio = play(&export, vec![hit, again], &|_| {});
        let ceiling = crate::audio::master::CEILING;
        assert!((audio[0][0] - ceiling).abs() < 1e-4, "{}", audio[0][0]);
        assert!((audio[23_999][0] - ceiling).abs() < 1e-4);
        let others = audio.iter().enumerate();
        let others = others.filter(|(at, _)| *at != 0 && *at != 23_999);
        assert!(others.fold(0.0f32, |peak, (_, x)| peak.max(x[0].abs())) < 1e-6);
        // Whole blocks, up to where the last click has rung out.
        assert_eq!(audio.len(), 25_000usize.next_multiple_of(512));
    }

    #[test]
    fn a_pad_can_play_before_its_copies_for_higher_notes_are_made() {
        let wake: Wake = Arc::new(|| {});
        let worker = Worker::new(&wake);
        let frames: Vec<Frame> = (0..4_800).map(|i| [(i as f32 * 0.05).sin(); 2]).collect();
        let sound = crate::project::model::Sound {
            name: "Tone".into(),
            file: String::new(),
            frames: frames.len() as u64,
            rate: 48_000,
            bpm: None,
            key: None,
            origin: Origin::File,
        };
        let layer = Layer::whole(SoundId(1), &sound);
        let key = "tone".to_owned();
        worker.want(HashSet::from([key.clone()]));
        worker.send(Job::Clip {
            key: key.clone(),
            audio: Arc::new(Audio {
                frames,
                rate: 48_000,
            }),
            layer,
            inserts: Vec::new(),
            rate: 48_000,
        });
        let mut clips = Vec::new();
        let start = std::time::Instant::now();
        while clips.len() < 2 && start.elapsed() < std::time::Duration::from_secs(10) {
            match worker.next() {
                Some(Done::Clip(done, clip)) => {
                    assert_eq!(done, key);
                    clips.push(clip);
                }
                Some(_) => {}
                None => std::thread::sleep(std::time::Duration::from_millis(1)),
            }
        }
        assert_eq!(clips.len(), 2, "the clip and then its copies");
        assert!(clips[0].1.is_empty(), "first comes the clip on its own");
        assert!(!clips[1].1.is_empty(), "then the one with copies");
        assert_eq!(
            clips[0].0, clips[1].0,
            "both play the same at their own pitch"
        );
    }
}
