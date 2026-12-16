//! Typing words: searching the sounds, and naming a sound, a sequence or the project.

use super::App;
use crate::project::model::{SequenceId, SoundId};

/// What the typed words go into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The search over the Sounds tab, which filters as it is typed.
    Search,
    /// A new name for a sound.
    Sound(SoundId),
    /// A new name for the project.
    Project,
    /// A new name for a sequence.
    Sequence(SequenceId),
}

/// A key pressed while words are being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextKey {
    Text(String),
    Erase,
    Done,
    Cancel,
}

/// The longest name or search.
const LONGEST: usize = 60;

impl App {
    /// What is being typed, and into what.
    pub fn typing(&self) -> Option<(Field, &str)> {
        self.text
            .as_ref()
            .map(|(field, words)| (*field, words.as_str()))
    }

    /// Starts typing into a field, from what it holds now.
    pub fn start_typing(&mut self, field: Field) {
        if self.typed_tempo().is_some() {
            self.finish_typing_tempo();
        }
        let now = match field {
            Field::Search => self.search.clone(),
            Field::Sound(id) => self
                .project
                .sounds
                .get(&id)
                .map_or_else(String::new, |sound| sound.name.clone()),
            Field::Project => self.project.name.clone(),
            Field::Sequence(id) => self
                .project
                .sequences
                .iter()
                .find(|one| one.id == id)
                .map_or_else(String::new, |one| one.name.clone()),
        };
        self.text = Some((field, now));
        self.changed = true;
    }

    /// Takes one key while words are being typed.
    pub fn type_text(&mut self, key: TextKey) {
        let Some((field, words)) = &mut self.text else {
            return;
        };
        let field = *field;
        match key {
            TextKey::Text(text) => {
                let clean = text.chars().filter(|one| !one.is_control());
                words.extend(clean);
                if words.chars().count() > LONGEST {
                    *words = words.chars().take(LONGEST).collect();
                }
            }
            TextKey::Erase => {
                words.pop();
            }
            TextKey::Done => return self.finish_typing(),
            TextKey::Cancel => {
                self.text = None;
                if field == Field::Search {
                    self.search.clear();
                    self.searched();
                }
            }
        }
        // The search filters while it is typed.
        if let Some((Field::Search, words)) = &self.text
            && *words != self.search
        {
            self.search = words.clone();
            self.searched();
        }
        self.changed = true;
    }

    /// Keeps what was typed: an empty name changes nothing.
    pub fn finish_typing(&mut self) {
        let Some((field, words)) = self.text.take() else {
            return;
        };
        self.changed = true;
        let words = words.trim().to_owned();
        match field {
            Field::Search => self.search = words,
            Field::Sound(_) | Field::Project | Field::Sequence(_) if words.is_empty() => {}
            Field::Sound(id) => {
                self.edit("rename", |project, _| {
                    if let Some(sound) = project.sounds.get_mut(&id) {
                        sound.name = words;
                    }
                });
            }
            Field::Project => self.rename_project(&words),
            Field::Sequence(id) => {
                self.edit("rename", |project, _| {
                    if let Some(one) = project.sequences.iter_mut().find(|one| one.id == id) {
                        one.name = words;
                    }
                });
            }
        }
    }
}
