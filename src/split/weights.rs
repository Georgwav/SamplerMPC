//! The networks' weights. They come from their authors on the first split, are
//! checked, and are then laid out the way the network's graph expects them.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

const GRAPH: &[u8] = include_bytes!("network/graph.onnx");
const LAYOUT: &str = include_str!("network/weights.json");
const BYTES: u64 = 84_025_440;
const FROM: &str = "https://huggingface.co/adefossez";
/// All four parts, then the ones trained for drums, bass and vocals.
const MODELS: [(&str, &str); 4] = [
    (
        "HTDemucs/resolve/cbc8a9b1a87023b7fd74e7b3412e6321c0eab003/955717e8",
        "d9fa14133cfcc034a6758923bb3a8ca9f8dfd0b582134643bbf83f72c17576dd",
    ),
    (
        "HTDemucs-ft/resolve/d74ac89c3a1e874fc78f152555cf4d8533f06cd4/f7e0c4bc",
        "2c85ab3c62dd6edd8e0b965e38b16fd1cdde357cc25de6b6bc9ce7c83f60925f",
    ),
    (
        "HTDemucs-ft/resolve/d74ac89c3a1e874fc78f152555cf4d8533f06cd4/d12395a8",
        "5b01a97567ae9a3178a6236fb520251045c03eb8834bc8c24a4eec11d6c8fb56",
    ),
    (
        "HTDemucs-ft/resolve/d74ac89c3a1e874fc78f152555cf4d8533f06cd4/04573f0d",
        "68854b0d7c2b3274723b5761f6fd9f5aec5f1bcd3f0de7c1669546fdb7871b7c",
    ),
];

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Move {
    Same,
    Turn,
    Flip,
}

#[derive(Deserialize)]
struct Entry {
    shape: Vec<usize>,
    data_offsets: (usize, usize),
}

/// The folder of a network that is ready to run, fetched first if need be.
pub fn folder(model: usize, progress: impl Fn(f32)) -> Result<PathBuf, String> {
    let (path, sum) = MODELS[model];
    let all = crate::project::store::support().join("splitter");
    let folder = all.join(&sum[..12]);
    if folder.join("graph.onnx").exists() {
        return Ok(folder);
    }
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let download = folder.join("download");
    fetch(&format!("{FROM}/{path}.safetensors"), &download, progress)?;
    let data = fs::read(&download).map_err(|error| error.to_string())?;
    let found: String = Sha256::digest(&data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if found != sum {
        let _ = fs::remove_file(&download);
        return Err("The splitter arrived damaged. Try again".into());
    }
    let weights = arrange(&data).ok_or("The splitter can't be read")?;
    // The graph goes last: once it is there, everything is.
    fs::write(folder.join("weights"), weights)
        .and_then(|()| fs::write(folder.join("graph.part"), GRAPH))
        .and_then(|()| fs::rename(folder.join("graph.part"), folder.join("graph.onnx")))
        .and_then(|()| fs::remove_file(&download))
        .map_err(|error| format!("The splitter can't be saved: {error}"))?;
    Ok(folder)
}

/// Continues where an earlier try stopped.
fn fetch(url: &str, to: &Path, progress: impl Fn(f32)) -> Result<(), String> {
    let size = || fs::metadata(to).map_or(0, |found| found.len());
    if size() == BYTES {
        return Ok(());
    }
    let mut curl = Command::new("/usr/bin/curl")
        .args(["-fsL", "--retry", "3", "-C", "-", "-o"])
        .arg(to)
        .arg(url)
        .spawn()
        .map_err(|error| error.to_string())?;
    loop {
        progress(size() as f32 / BYTES as f32);
        match curl.try_wait() {
            Ok(Some(done)) if done.success() => return Ok(()),
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            _ => return Err("The splitter can't be downloaded. Check your internet".into()),
        }
    }
}

fn arrange(data: &[u8]) -> Option<Vec<u8>> {
    let length = u64::from_le_bytes(data.get(..8)?.try_into().ok()?) as usize;
    let mut header: HashMap<String, serde_json::Value> =
        serde_json::from_slice(data.get(8..8 + length)?).ok()?;
    header.remove("__metadata__");
    let layout: Vec<(String, Move, usize)> = serde_json::from_str(LAYOUT).ok()?;
    let mut weights = Vec::new();
    for (name, how, offset) in layout {
        let entry: Entry = serde_json::from_value(header.get(&name)?.clone()).ok()?;
        let (from, to) = entry.data_offsets;
        let values: Vec<f32> = data
            .get(8 + length + from..8 + length + to)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|half| widen(u16::from_le_bytes(*half)))
            .collect();
        weights.resize(offset, 0);
        let mut put = |value: f32| weights.extend(value.to_le_bytes());
        match (how, entry.shape.as_slice()) {
            (Move::Same, _) => values.into_iter().for_each(put),
            (Move::Turn, &[rows, columns]) => {
                for column in 0..columns {
                    (0..rows).for_each(|row| put(values[row * columns + column]));
                }
            }
            (Move::Flip, &[a, b, c]) => {
                for j in 0..b {
                    for i in 0..a {
                        (0..c).rev().for_each(|k| put(values[(i * b + j) * c + k]));
                    }
                }
            }
            _ => return None,
        }
    }
    weights.resize(weights.len().next_multiple_of(4096), 0);
    Some(weights)
}

/// A 16-bit float as a 32-bit one.
fn widen(half: u16) -> f32 {
    let sign = if half >> 15 == 1 { -1.0 } else { 1.0 };
    let (exponent, fraction) = (i32::from(half >> 10 & 31), f32::from(half & 1023));
    match exponent {
        0 => sign * fraction * 2f32.powi(-24),
        _ => sign * (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widens_halves() {
        for (half, full) in [
            (0x3C00, 1.0),
            (0xC000, -2.0),
            (0x3555, 0.333_251_95),
            (0, 0.0),
        ] {
            assert_eq!(widen(half), full);
        }
        assert_eq!(widen(1), 2f32.powi(-24));
    }
}
