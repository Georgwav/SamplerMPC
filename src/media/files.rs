//! Reads any common sound file and writes WAV.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use symphonia::core::audio::sample::Sample;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;

use crate::audio::engine::Frame;

/// The kinds of sound file that can be read.
pub const EXTENSIONS: [&str; 10] = [
    "wav", "mp3", "m4a", "aac", "flac", "aif", "aiff", "ogg", "caf", "wave",
];

/// The most files one drop brings in.
pub const MOST: usize = 1000;

pub fn is_sound(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// The sound files among `paths`, looking inside folders too, in the order a Finder shows them.
pub fn gather(paths: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut inside: Vec<_> = std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|one| {
                    !one.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .starts_with('.')
                })
                .collect();
            inside.sort_by_key(|one| one.to_string_lossy().to_lowercase());
            found.extend(gather(&inside));
        } else if is_sound(path) {
            found.push(path.clone());
        }
        if found.len() >= MOST {
            found.truncate(MOST);
            break;
        }
    }
    found
}

pub struct Audio {
    pub frames: Vec<Frame>,
    pub rate: u32,
}

impl Audio {
    /// Both sides together, for looking at rather than listening to.
    pub fn mono(&self) -> Vec<f32> {
        self.frames
            .iter()
            .map(|frame| (frame[0] + frame[1]) / 2.0)
            .collect()
    }
}

pub fn read(path: &Path) -> Result<Audio, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let unreadable = |_| format!("{name} can't be read");
    let file = File::open(path).map_err(|_| format!("{name} can't be opened"))?;
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(extension);
    }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .map_err(unreadable)?;
    let no_sound = || format!("{name} has no sound in it");
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(no_sound)?;
    let id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(no_sound)?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(unreadable)?;
    let mut audio = Audio {
        frames: Vec::new(),
        rate: params.sample_rate.unwrap_or(0),
    };
    let mut samples: Vec<f32> = Vec::new();
    // A damaged end still leaves everything before it.
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buffer) => {
                audio.rate = buffer.spec().rate();
                let channels = buffer.spec().channels().count().max(1);
                samples.resize(buffer.samples_interleaved(), f32::MID);
                buffer.copy_to_slice_interleaved(&mut samples);
                audio
                    .frames
                    .extend(samples.chunks_exact(channels).map(|all| match all {
                        [only] => [*only; 2],
                        _ => [all[0], all[1]],
                    }));
            }
            Err(Error::DecodeError(_)) => {}
            Err(_) => break,
        }
    }
    if audio.frames.is_empty() || audio.rate == 0 {
        return Err(no_sound());
    }
    Ok(audio)
}

/// How each sample of a WAV is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Depth {
    /// CD quality: smallest, plays everywhere.
    Bits16,
    /// Studio quality.
    #[default]
    Bits24,
    /// Never clips: for mixing further.
    Float32,
}

impl Depth {
    pub const ALL: [Self; 3] = [Self::Bits16, Self::Bits24, Self::Float32];

    fn bytes(self) -> u16 {
        match self {
            Self::Bits16 => 2,
            Self::Bits24 => 3,
            Self::Float32 => 4,
        }
    }
}

/// Writes 32-bit float WAV beside the target first, so a half-written file never takes its place.
pub fn write(path: &Path, audio: &[Frame], rate: u32) -> io::Result<()> {
    write_as(path, audio, rate, Depth::Float32)
}

/// Writes WAV of any depth, the same safe way. Whole numbers are dithered, so quiet ends fade
/// out smoothly instead of crackling.
pub fn write_as(path: &Path, audio: &[Frame], rate: u32, depth: Depth) -> io::Result<()> {
    let width = depth.bytes();
    // A WAV says its size in 32 bits, header included: past about 4 GB it would lie.
    let bytes = u32::try_from(audio.len() * 2 * usize::from(width))
        .ok()
        .filter(|bytes| bytes.checked_add(36).is_some())
        .ok_or_else(|| io::Error::other("it is too long for one WAV file"))?;
    let part = path.with_extension("part");
    let written = write_wav(&part, audio, rate, depth, bytes);
    if written.is_err() {
        // A half-written file is no use to anyone.
        let _ = std::fs::remove_file(&part);
    }
    written?;
    std::fs::rename(part, path)
}

fn write_wav(part: &Path, audio: &[Frame], rate: u32, depth: Depth, bytes: u32) -> io::Result<()> {
    let width = depth.bytes();
    let mut file = BufWriter::new(File::create(part)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(bytes + 36).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    let format = if depth == Depth::Float32 { 3u16 } else { 1 };
    for half in [format, 2] {
        file.write_all(&half.to_le_bytes())?;
    }
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(rate * 2 * u32::from(width)).to_le_bytes())?;
    for half in [2 * width, 8 * width] {
        file.write_all(&half.to_le_bytes())?;
    }
    file.write_all(b"data")?;
    file.write_all(&bytes.to_le_bytes())?;
    let mut seed = 0x9E37_79B9u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    for &sample in audio.as_flattened() {
        match depth {
            Depth::Float32 => file.write_all(&sample.to_le_bytes())?,
            Depth::Bits16 | Depth::Bits24 => {
                let top = if depth == Depth::Bits16 {
                    32_767.0
                } else {
                    8_388_607.0
                };
                let dither = noise() - noise();
                let whole = (sample * top + dither).round().clamp(-top - 1.0, top) as i32;
                file.write_all(&whole.to_le_bytes()[..usize::from(width)])?;
            }
        }
    }
    file.into_inner()?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back_exactly() {
        let path = std::env::temp_dir().join(format!("samplermpc-{}.wav", std::process::id()));
        let audio: Vec<Frame> = (0..5000).map(|i| [i as f32 / 5000.0, -0.25]).collect();
        write(&path, &audio, 44_100).unwrap();
        let back = read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((back.rate, back.frames), (44_100, audio));
    }

    #[test]
    fn whole_number_depths_read_back_closely() {
        let audio: Vec<Frame> = (0..4800)
            .map(|i| [(i as f32 * 0.01).sin() * 0.9, 1.5])
            .collect();
        for (depth, near) in [(Depth::Bits16, 1e-4), (Depth::Bits24, 1e-6)] {
            let path = std::env::temp_dir()
                .join(format!("samplermpc-{depth:?}-{}.wav", std::process::id()));
            write_as(&path, &audio, 48_000, depth).unwrap();
            let back = read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            assert_eq!((back.rate, back.frames.len()), (48_000, audio.len()));
            for (one, two) in audio.iter().zip(&back.frames) {
                assert!((one[0] - two[0]).abs() < near, "{depth:?} {one:?} {two:?}");
                // Too loud is held at the top, not wrapped round.
                assert!(two[1] > 0.99);
            }
        }
    }

    #[test]
    fn finds_the_sounds_inside_folders() {
        let root = std::env::temp_dir().join(format!("samplermpc-gather-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Pack/Drums")).unwrap();
        for file in [
            "Pack/b.WAV",
            "Pack/a.mp3",
            "Pack/notes.txt",
            "Pack/Drums/kick.aif",
            "Pack/.hidden.wav",
        ] {
            std::fs::write(root.join(file), b"").unwrap();
        }
        let found = gather(&[root.join("Pack")]);
        let names: Vec<_> = found
            .iter()
            .map(|path| {
                path.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    // Windows writes the folders with backslashes.
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(names, ["Pack/a.mp3", "Pack/b.WAV", "Pack/Drums/kick.aif"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn says_what_is_wrong_with_a_file() {
        let error = read(Path::new("/nowhere/song.mp3")).err().unwrap();
        assert_eq!(error, "song.mp3 can't be opened");
    }
}
