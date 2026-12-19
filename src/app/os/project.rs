//! The Beat sheet: save, a new beat, open another, export; its name, and making a copy of it
//! or throwing it away.

use super::*;
use crate::app::Field;
use crate::screen::os::{ProjectSpot, ProjectView};

impl App {
    /// Shows the project sheet; with `naming`, its name is ready to be typed over.
    pub fn open_project_sheet(&mut self, naming: bool) {
        self.open_os();
        self.export_choice.open = false;
        self.project_sheet = Some(None);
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
        let asked = self.project_sheet?;
        let typed = match self.typing() {
            Some((Field::Project, words)) => Some(words.to_owned()),
            _ => None,
        };
        Some(ProjectView {
            name: self.project.name.clone(),
            typed,
            trash: asked == Some(ProjectSpot::Trash),
            new: asked == Some(ProjectSpot::New),
            saved: self.save_state(),
            // The other beats, by their place in the list of projects.
            others: (self.projects().into_iter().enumerate())
                .filter(|(at, (_, note, _))| *at > 0 && note != "open")
                .map(|(at, (name, _, _))| (at, name))
                .collect(),
            sounds: self.project.sounds.len(),
            folder: {
                // "~/Music/SamplerMPC/Beat", as the Finder would say it.
                crate::platform::short(&self.folder)
            },
        })
    }

    /// A press while the project sheet is open: it takes every press.
    pub(super) fn project_press(&mut self, hit: Hit) -> bool {
        let Some(asked) = self.project_sheet else {
            return false;
        };
        let Spot::Project(spot) = hit.spot else {
            return true;
        };
        // A key asks once; any other press stops it waiting.
        self.project_sheet = Some(None);
        match spot {
            ProjectSpot::Save => {
                self.save();
                if !self.save_failed {
                    self.say(format!("{} is saved", self.project.name));
                }
            }
            ProjectSpot::New if asked != Some(spot) => self.project_sheet = Some(Some(spot)),
            ProjectSpot::New => {
                self.project_sheet = None;
                self.choose_project(0);
            }
            ProjectSpot::Open(at) => {
                self.project_sheet = None;
                self.choose_project(at);
            }
            ProjectSpot::Export => {
                self.project_sheet = None;
                self.open_export();
            }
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
            ProjectSpot::Trash if asked != Some(spot) => self.project_sheet = Some(Some(spot)),
            ProjectSpot::Trash => {
                self.project_sheet = None;
                self.trash_project();
            }
            ProjectSpot::Close => self.project_sheet = None,
            ProjectSpot::Card | ProjectSpot::Show => {}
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
    fn the_top_bar_beat_key_opens_save_new_open_and_export() {
        use super::super::tests::{find_on, middle};
        let mut app = app();
        let beat = find_on(&mut app, Tab::Main, |spot| {
            *spot == Spot::Project(ProjectSpot::Show)
        });
        app.os_press(beat, middle(beat));
        let view = app.os_project().expect("the Beat sheet is open");
        assert!(view.others.is_empty(), "no other beats yet");
        // Every key on it is drawn, on a small window too.
        let (_, hits) = crate::screen::os::draw(&app.os_view(), (1080, 700), 1.0);
        for spot in [ProjectSpot::Save, ProjectSpot::New, ProjectSpot::Export] {
            assert!(
                hits.iter().any(|hit| hit.spot == Spot::Project(spot)),
                "{spot:?}"
            );
        }
        app.set_level(0.3);
        assert_eq!(app.save_state(), "Saving");
        press(&mut app, ProjectSpot::Save);
        assert_eq!(app.save_state(), "Saved");
        // New asks once first; anything else in between stops it asking.
        let folder = app.folder.clone();
        press(&mut app, ProjectSpot::New);
        assert!(app.os_project().unwrap().new);
        press(&mut app, ProjectSpot::Card);
        assert!(!app.os_project().unwrap().new);
        press(&mut app, ProjectSpot::New);
        press(&mut app, ProjectSpot::New);
        assert_ne!(app.folder, folder, "a new beat");
        assert!(app.os_project().is_none());
        // The beat before is listed to open again.
        app.open_project_sheet(false);
        let others = app.os_project().unwrap().others;
        let (at, _) = others
            .iter()
            .find(|(_, name)| folder.ends_with(name))
            .expect("the first beat is listed")
            .clone();
        press(&mut app, ProjectSpot::Open(at));
        assert_eq!(app.folder, folder);
        // Export opens the export sheet in its place.
        app.open_project_sheet(false);
        press(&mut app, ProjectSpot::Export);
        assert!(app.os_project().is_none() && app.os_export().is_some());
        let _ = std::fs::remove_dir_all(&app.home);
    }

    /// Save and Export are a plain key in the top bar, beside the transport, on a usual
    /// window: not only the small pill in the footer.
    #[test]
    fn save_and_export_is_a_key_in_the_top_bar() {
        use super::super::tests::middle;
        let mut app = app();
        app.open_os();
        let (_, hits) = crate::screen::os::draw(&app.os_view(), (1440, 900), 1.0);
        let key = hits
            .into_iter()
            .find(|hit| hit.spot == Spot::Project(ProjectSpot::Show) && hit.rect[1] < 60.0)
            .expect("drawn in the top bar");
        app.os_press(key, middle(key));
        assert!(app.os_project().is_some());
    }

    /// The touch screen's tempo hint lasts as long as typing does, and a hint from one tab
    /// is gone on the next.
    #[test]
    fn hints_go_with_their_popup_and_their_tab() {
        use super::super::tests::{find_on, middle};
        let mut app = app();
        let tempo = find_on(&mut app, Tab::Main, |spot| *spot == Spot::Tempo);
        app.os_press(tempo, middle(tempo));
        app.os_release(tempo);
        assert_eq!(app.os_view().hint, crate::app::tempo::TOUCH_TEMPO_HINT);
        assert!(!app.os_view().hint.contains("Esc"));
        let set = find_on(&mut app, Tab::Main, |spot| {
            matches!(spot, Spot::TempoSet(_))
        });
        app.os_press(set, middle(set));
        assert_eq!(app.os_view().hint, "");
        app.say("About the Main tab");
        let grid = find_on(&mut app, Tab::Main, |spot| *spot == Spot::Tab(Tab::Grid));
        app.os_press(grid, middle(grid));
        assert_eq!(app.os_view().hint, "");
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
