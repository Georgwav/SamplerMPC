//! The project sheet: its name, and making a copy of it or throwing it away.

use super::*;
use crate::app::Field;
use crate::screen::os::{ProjectSpot, ProjectView};

impl App {
    /// Shows the project sheet; with `naming`, its name is ready to be typed over.
    pub fn open_project_sheet(&mut self, naming: bool) {
        self.open_os();
        self.export_choice.open = false;
        self.project_sheet = Some(false);
        if naming {
            self.start_typing(Field::Project);
            // A new name replaces the old one rather than adding to it.
            self.text = Some((Field::Project, String::new()));
        }
        self.changed = true;
    }

    /// Another beat opens: no mode of the pads carries over into it.
    pub(in crate::app) fn end_pad_modes(&mut self) {
        self.copy = Default::default();
        self.erase = Default::default();
        self.mute = false;
        self.soloing = false;
        self.placing = None;
        self.levels = false;
        if let Some(scale) = self.scale.take() {
            self.kept_scale = scale;
        }
        self.xy = false;
        self.xy_from = None;
        self.beats_ask = None;
        self.send(crate::audio::engine::Command::Arp(
            crate::audio::engine::Arp::Off,
        ));
    }

    pub(super) fn os_project(&self) -> Option<ProjectView> {
        let trash = self.project_sheet?;
        let typed = match self.typing() {
            Some((Field::Project, words)) => Some(words.to_owned()),
            _ => None,
        };
        Some(ProjectView {
            name: self.project.name.clone(),
            typed,
            trash,
            sounds: self.project.sounds.len(),
            folder: {
                // "~/Music/SamplerMPC/Beat", as the Finder would say it.
                crate::platform::short(&self.folder)
            },
        })
    }

    /// A press while the project sheet is open: it takes every press.
    pub(super) fn project_press(&mut self, hit: Hit) -> bool {
        let Some(trash) = self.project_sheet else {
            return false;
        };
        let Spot::Project(spot) = hit.spot else {
            return true;
        };
        match spot {
            ProjectSpot::Name => {
                if matches!(self.typing(), Some((Field::Project, _))) {
                    self.finish_typing();
                } else {
                    self.start_typing(Field::Project);
                }
            }
            ProjectSpot::Duplicate => {
                self.project_sheet = None;
                self.duplicate_project();
            }
            // The first press asks, the second throws it away.
            ProjectSpot::Trash if !trash => self.project_sheet = Some(true),
            ProjectSpot::Trash => {
                self.project_sheet = None;
                self.trash_project();
            }
            ProjectSpot::Close => self.project_sheet = None,
            ProjectSpot::Card => {}
        }
        self.changed = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;
    use crate::app::TextKey;

    fn press(app: &mut App, spot: ProjectSpot) {
        let hit = Hit {
            rect: [0.0; 4],
            spot: Spot::Project(spot),
        };
        assert!(app.project_press(hit));
    }

    #[test]
    fn the_trash_key_asks_once_before_it_throws_away() {
        let mut app = app();
        app.open_project_sheet(false);
        assert!(!app.os_project().unwrap().trash);
        press(&mut app, ProjectSpot::Trash);
        assert!(app.os_project().unwrap().trash);
        press(&mut app, ProjectSpot::Close);
        assert!(app.os_project().is_none());
    }

    #[test]
    fn naming_starts_empty_and_an_empty_name_changes_nothing() {
        let mut app = app();
        let name = app.project.name.clone();
        app.open_project_sheet(true);
        assert_eq!(app.os_project().unwrap().typed.as_deref(), Some(""));
        app.type_text(TextKey::Done);
        assert_eq!(app.project.name, name);
    }
}
