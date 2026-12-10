//! The Mac menu bar: projects, files and undo live here, so the device keeps its keys for music.

use std::path::PathBuf;

use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewProject,
    /// A row of `App::projects`.
    OpenProject(usize),
    AddSounds,
    Save,
    Export,
    ShowFolder,
    Undo,
    Redo,
    Quit,
}

const PROJECT: &str = "project:";

impl Action {
    fn id(self) -> String {
        match self {
            Self::OpenProject(row) => format!("{PROJECT}{row}"),
            other => format!("{other:?}"),
        }
    }

    pub fn of(id: &MenuId) -> Option<Self> {
        let id = id.as_ref();
        if let Some(row) = id.strip_prefix(PROJECT) {
            return row.parse().ok().map(Self::OpenProject);
        }
        [
            Self::NewProject,
            Self::AddSounds,
            Self::Save,
            Self::Export,
            Self::ShowFolder,
            Self::Undo,
            Self::Redo,
            Self::Quit,
        ]
        .into_iter()
        .find(|action| action.id() == id)
    }
}

pub struct Bar {
    menu: Menu,
    projects: Submenu,
}

fn item(text: &str, action: Action, keys: Option<(Modifiers, Code)>) -> MenuItem {
    let keys = keys.map(|(held, code)| Accelerator::new(Some(held), code));
    MenuItem::with_id(action.id(), text, true, keys)
}

impl Bar {
    /// Builds the menu bar and sends every choice made in it to `chosen`.
    pub fn new(chosen: impl Fn(Action) + Send + Sync + 'static) -> Self {
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(action) = Action::of(&event.id) {
                chosen(action);
            }
        }));
        let command = Modifiers::SUPER;
        let shifted = Modifiers::SUPER | Modifiers::SHIFT;
        let app = Submenu::new("SamplerMPC", true);
        let projects = Submenu::new("Open Project", true);
        let file = Submenu::new("File", true);
        let edit = Submenu::new("Edit", true);
        let window = Submenu::new("Window", true);
        let result = (|| -> muda::Result<Menu> {
            app.append_items(&[
                &PredefinedMenuItem::about(Some("About SamplerMPC"), None),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::show_all(None),
                &PredefinedMenuItem::separator(),
                &item("Quit SamplerMPC", Action::Quit, Some((command, Code::KeyQ))),
            ])?;
            file.append_items(&[
                &item(
                    "New Project",
                    Action::NewProject,
                    Some((command, Code::KeyN)),
                ),
                &projects,
                &PredefinedMenuItem::separator(),
                &item(
                    "Add Sounds…",
                    Action::AddSounds,
                    Some((command, Code::KeyO)),
                ),
                &item("Save", Action::Save, Some((command, Code::KeyS))),
                &item("Export Song", Action::Export, Some((command, Code::KeyE))),
                &PredefinedMenuItem::separator(),
                &item("Show Project in Finder", Action::ShowFolder, None),
            ])?;
            edit.append_items(&[
                &item("Undo", Action::Undo, Some((command, Code::KeyZ))),
                &item("Redo", Action::Redo, Some((shifted, Code::KeyZ))),
            ])?;
            window.append_items(&[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::fullscreen(None),
                &item("Close", Action::Quit, Some((command, Code::KeyW))),
            ])?;
            Menu::with_items(&[&app, &file, &edit, &window])
        })();
        let menu = result.unwrap_or_default();
        #[cfg(target_os = "macos")]
        {
            menu.init_for_nsapp();
            window.set_as_windows_menu_for_nsapp();
        }
        Self { menu, projects }
    }

    /// Lists the projects to open, after `App::projects` without its first row, the new one.
    pub fn list(&self, rows: &[(String, String, Option<PathBuf>)]) {
        while self.projects.remove_at(0).is_some() {}
        for (row, (name, note, _)) in rows.iter().enumerate().skip(1) {
            let text = match note.as_str() {
                "" => name.clone(),
                note => format!("{name}  ({note})"),
            };
            let one = item(&text, Action::OpenProject(row), None);
            one.set_enabled(note != "open");
            let _ = self.projects.append(&one);
        }
    }

    pub fn menu(&self) -> &Menu {
        &self.menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_comes_back_from_its_id() {
        for action in [
            Action::NewProject,
            Action::OpenProject(7),
            Action::AddSounds,
            Action::Save,
            Action::Export,
            Action::ShowFolder,
            Action::Undo,
            Action::Redo,
            Action::Quit,
        ] {
            assert_eq!(Action::of(&MenuId::new(action.id())), Some(action));
        }
        assert_eq!(Action::of(&MenuId::new("nothing")), None);
    }
}
