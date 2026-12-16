//! Takes a song apart into vocals, drums, bass and the rest.
//!
//! The work runs in a second copy of this program, so stopping is instant and a
//! crash there never reaches the music. It first gives all four parts, then
//! works on and swaps in better vocals, drums and bass.

mod network;
mod weights;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use network::{Network, RATE};

use crate::audio::clip::resample;
use crate::audio::engine::Frame;
use crate::media::files;
use crate::project::model::Part;

/// In the order the network gives them.
pub const PARTS: [(Part, &str); 4] = [
    (Part::Drums, "Drums"),
    (Part::Bass, "Bass"),
    (Part::Other, "Music"),
    (Part::Vocals, "Vocals"),
];
pub const ARGUMENT: &str = "--split";

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// What it is doing, and how far it is.
    At(String, f32),
    /// All four parts are in the folder, each this many frames long.
    Ready(u64),
    /// Better versions have replaced three of them.
    Better,
    Failed(String),
}

/// A split that is running. Dropping it stops it.
pub struct Split {
    child: Arc<Mutex<Child>>,
}

impl Split {
    /// `program` is the second copy: this app itself.
    pub fn start(
        program: &Path,
        song: &Path,
        folder: &Path,
        news: impl Fn(News) + Send + 'static,
    ) -> Result<Self, String> {
        let mut child = Command::new(program)
            .arg(ARGUMENT)
            .args([song, folder])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Splitting can't start: {error}"))?;
        let output = child.stdout.take().ok_or("Splitting can't start")?;
        let child = Arc::new(Mutex::new(child));
        let watched = Arc::clone(&child);
        std::thread::spawn(move || {
            let mut finished = false;
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Some(one) = parse(&line) {
                    finished |= matches!(one, News::Better | News::Failed(_));
                    news(one);
                }
            }
            let _ = watched
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .wait();
            if !finished {
                news(News::Failed("Splitting stopped early".into()));
            }
        });
        Ok(Self { child })
    }
}

impl Drop for Split {
    fn drop(&mut self) {
        let _ = self
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kill();
    }
}

fn parse(line: &str) -> Option<News> {
    let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
    Some(match kind {
        "at" => {
            let (share, words) = rest.split_once(' ')?;
            News::At(words.into(), share.parse().ok()?)
        }
        "ready" => News::Ready(rest.parse().ok()?),
        "better" => News::Better,
        "failed" => News::Failed(rest.into()),
        _ => return None,
    })
}

fn tell(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

/// What the second copy does.
pub fn work(song: &Path, folder: &Path) {
    // Ends with the app that started it.
    std::thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        std::process::exit(0);
    });
    if let Err(error) = split(song, folder) {
        tell(&format!("failed {}", error.replace('\n', " ")));
    }
}

fn file(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.wav"))
}

/// Swaps the new file in whole, so nobody ever reads half of one.
fn store(folder: &Path, name: &str, audio: &[Frame]) -> Result<(), String> {
    let part = folder.join(format!("{name}.part"));
    files::write(&part, audio, RATE)
        .and_then(|()| std::fs::rename(&part, file(folder, name)))
        .map_err(|error| format!("{name} can't be saved: {error}"))
}

fn split(song: &Path, folder: &Path) -> Result<(), String> {
    let audio = files::read(song)?;
    let song = resample(&audio.frames, f64::from(audio.rate) / f64::from(RATE));
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let run = |model: usize, words: &str| {
        let folder = weights::folder(model, |share| {
            tell(&format!("at {share} Getting the splitter, once"));
        })?;
        tell("at 0 Warming up");
        let mut network = Network::open(&folder)?;
        network.split(&song, |share| tell(&format!("at {share} {words}")))
    };
    let first = run(0, "Splitting")?;
    for ((_, name), audio) in PARTS.iter().zip(&first) {
        store(folder, name, audio)?;
    }
    tell(&format!("ready {}", song.len()));
    // Each of these networks is trained for one part.
    // `_` would keep the other parts alive, hundreds of MB for a long song, while three
    // more networks run.
    let [drums, bass, other, vocals] = first;
    drop((drums, bass, other));
    let [drums, ..] = run(1, "Cleaning the drums")?;
    store(folder, "Drums", &drums)?;
    let [_, bass, ..] = run(2, "Cleaning the bass")?;
    store(folder, "Bass", &bass)?;
    // Two opinions on a voice are better than either alone.
    let [_, _, _, second] = run(3, "Cleaning the vocals")?;
    let both = vocals.iter().zip(&second);
    let both: Vec<Frame> = both
        .map(|(a, b)| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
        .collect();
    store(folder, "Vocals", &both)?;
    tell("better");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn understands_its_second_copy() {
        assert_eq!(
            parse("at 0.5 Splitting it"),
            Some(News::At("Splitting it".into(), 0.5))
        );
        assert_eq!(parse("ready 5"), Some(News::Ready(5)));
        assert_eq!(
            parse("failed no room"),
            Some(News::Failed("no room".into()))
        );
        assert_eq!(parse("warning: something"), None);
    }

    #[test]
    fn a_copy_that_dies_is_reported() {
        let (send, news) = channel();
        let nowhere = Path::new("/nowhere");
        // A program that ends at once without a word.
        let quick = if cfg!(windows) {
            r"C:\Windows\System32\whoami.exe"
        } else {
            "/usr/bin/true"
        };
        let split = Split::start(Path::new(quick), nowhere, nowhere, move |one| {
            let _ = send.send(one);
        });
        assert!(matches!(news.recv().unwrap(), News::Failed(_)));
        drop(split);
    }
}
