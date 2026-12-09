//! Pads and keyboards plugged in over MIDI: notes 36 to 51 play the sixteen pads.

use std::sync::mpsc::{Receiver, channel};

/// A note pressed or let go: on, note, velocity.
pub type Note = (bool, u8, u8);

pub struct Midi {
    pub names: Vec<String>,
    notes: Receiver<Note>,
    #[cfg(target_os = "macos")]
    _port: (coremidi::Client, coremidi::InputPort),
}

impl Midi {
    /// Listens to every MIDI input there is; `wake` is called with each note.
    #[cfg(target_os = "macos")]
    #[allow(deprecated)] // the MIDI 1.0 port is all pads and keyboards need
    pub fn open(wake: impl Fn() + Send + 'static) -> Option<Self> {
        let client = coremidi::Client::new("SamplerMPC").ok()?;
        let (send, notes) = channel();
        let heard = move |packets: &coremidi::PacketList| {
            for packet in packets.iter() {
                for message in packet.data().chunks(3) {
                    if let Some(note) = note(message) {
                        let _ = send.send(note);
                        wake();
                    }
                }
            }
        };
        let port = client.input_port("pads", heard).ok()?;
        let mut names = Vec::new();
        for source in coremidi::Sources {
            if port.connect_source(&source).is_ok() {
                names.push(source.display_name().unwrap_or_default());
            }
        }
        (!names.is_empty()).then_some(Self {
            names,
            notes,
            _port: (client, port),
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub fn open(_: impl Fn() + Send + 'static) -> Option<Self> {
        None
    }

    pub fn notes(&self) -> impl Iterator<Item = Note> + '_ {
        self.notes.try_iter()
    }
}

/// A note on or off from a raw message, on any channel; a note on with no velocity is an off.
pub fn note(message: &[u8]) -> Option<Note> {
    match *message {
        [status, note, velocity] if status & 0xF0 == 0x90 => Some((velocity > 0, note, velocity)),
        [status, note, velocity] if status & 0xF0 == 0x80 => Some((false, note, velocity)),
        _ => None,
    }
}

/// The pad a note plays, if any.
pub fn pad(note: u8) -> Option<usize> {
    (36..52).contains(&note).then(|| usize::from(note - 36))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_on_any_channel_play_pads() {
        assert_eq!(note(&[0x99, 36, 100]), Some((true, 36, 100)));
        assert_eq!(note(&[0x90, 40, 0]), Some((false, 40, 0)));
        assert_eq!(note(&[0x83, 51, 64]), Some((false, 51, 64)));
        assert_eq!(note(&[0xB0, 1, 64]), None);
        assert_eq!(pad(36), Some(0));
        assert_eq!(pad(51), Some(15));
        assert_eq!(pad(52), None);
    }
}
