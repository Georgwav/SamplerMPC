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

/// Writes 32-bit float WAV beside the target first, so a half-written file never takes its place.
pub fn write(path: &Path, audio: &[Frame], rate: u32) -> io::Result<()> {
    // A WAV says its size in 32 bits: past 4 GB (about 3 hours of stereo) it would lie.
    let bytes = u32::try_from(size_of_val(audio))
        .ok()
        .filter(|bytes| bytes.checked_add(36).is_some())
        .ok_or_else(|| io::Error::other("too long for one WAV file"))?;
    let part = path.with_extension("part");
    let mut file = BufWriter::new(File::create(&part)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(bytes + 36).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    for half in [3u16, 2] {
        file.write_all(&half.to_le_bytes())?;
    }
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(rate * 8).to_le_bytes())?;
    for half in [8u16, 32] {
        file.write_all(&half.to_le_bytes())?;
    }
    file.write_all(b"data")?;
    file.write_all(&bytes.to_le_bytes())?;
    for sample in audio.as_flattened() {
        file.write_all(&sample.to_le_bytes())?;
    }
    file.into_inner()?.sync_all()?;
    std::fs::rename(part, path)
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
    fn says_what_is_wrong_with_a_file() {
        let error = read(Path::new("/nowhere/song.mp3")).err().unwrap();
        assert_eq!(error, "song.mp3 can't be opened");
    }
}
