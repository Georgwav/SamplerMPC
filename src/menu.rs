//! The Mac menu bar: projects, files and undo live here, so the device keeps its keys for music.
//! Windows and Linux have no menu bar; the same commands come from Ctrl and a letter there.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
use muda::accelerator::{Accelerator, Code, Modifiers};
#[cfg(target_os = "macos")]
use muda::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
#[cfg(not(target_os = "macos"))]
use winit::keyboard::KeyCode;

use crate::app::Key;
#[cfg(target_os = "macos")]
use crate::keys;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewProject,
    /// A row of `App::projects`.
    OpenProject(usize),
    AddSounds,
    Save,
    Export,
    ShowFolder,
    /// The project sheet: rename, copy, throw away.
    ProjectSheet,
    Undo,
    Redo,
    Quit,
    /// A device key, from the Keys menu.
    Press(Key),
}

#[cfg(target_os = "macos")]
const PROJECT: &str = "project:";
#[cfg(target_os = "macos")]
const PRESS: &str = "key:";

#[cfg(target_os = "macos")]
impl Action {
    fn id(self) -> String {
        match self {
            Self::OpenProject(row) => format!("{PROJECT}{row}"),
            Self::Press(key) => {
                let row = keys::all().position(|one| one.key == key).unwrap_or(0);
                format!("{PRESS}{row}")
            }
            other => format!("{other:?}"),
        }
    }

    pub fn of(id: &MenuId) -> Option<Self> {
        let id = id.as_ref();
        if let Some(row) = id.strip_prefix(PROJECT) {
            return row.parse().ok().map(Self::OpenProject);
        }
        if let Some(row) = id.strip_prefix(PRESS) {
            let row: usize = row.parse().ok()?;
            return keys::all().nth(row).map(|one| Self::Press(one.key));
        }
        [
            Self::NewProject,
            Self::AddSounds,
            Self::Save,
            Self::Export,
            Self::ShowFolder,
            Self::ProjectSheet,
            Self::Undo,
            Self::Redo,
            Self::Quit,
        ]
        .into_iter()
        .find(|action| action.id() == id)
    }
}

#[cfg(target_os = "macos")]
pub struct Bar {
    menu: Menu,
    projects: Submenu,
}

#[cfg(target_os = "macos")]
fn item(text: &str, action: Action, keys: Option<(Modifiers, Code)>) -> MenuItem {
    let keys = keys.map(|(held, code)| Accelerator::new(Some(held), code));
    MenuItem::with_id(action.id(), text, true, keys)
}

#[cfg(target_os = "macos")]
/// A line in the Keys menu that only tells.
fn note(text: &str) -> MenuItem {
    MenuItem::new(text, false, None)
}

#[cfg(target_os = "macos")]
/// The Keys menu: every device key with the computer key that presses it, so nobody has to guess.
/// Plain letters can't be menu shortcuts (the menu would take them from the pads), so each line
/// names its key, and choosing it presses that device key. The keys that change what the pads do
/// need Option held, and their lines say so.
fn keys_menu() -> muda::Result<Submenu> {
    let menu = Submenu::new("Keys", true);
    for (index, (group, shortcuts)) in keys::GROUPS.iter().enumerate() {
        if index > 0 {
            menu.append(&PredefinedMenuItem::separator())?;
        }
        menu.append(&note(group))?;
        for one in *shortcuts {
            menu.append(&item(
                &format!("{}    [{}]", one.name, one.label),
                Action::Press(one.key),
                None,
            ))?;
        }
    }
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&note("Pads and Knobs"))?;
    for row in keys::PADS.chunks(4).enumerate() {
        let (at, pads) = row;
        let letters: Vec<_> = pads.iter().map(|(_, label)| *label).collect();
        menu.append(&note(&format!(
            "Pads {} to {}    [{}]",
            at * 4 + 1,
            at * 4 + 4,
            letters.join(" ")
        )))?;
    }
    for line in [
        "Soft hit: hold Option with a pad key    [Option]",
        "Pad modes (Repeat, Levels, Notes, FX, Mute): hold Option too    [Option]",
        "Shift    [Shift]",
        "Undo    [Cmd Z]",
        "Knobs 1, 2, 3 down and up    [5 6, 7 8, 9 0]",
        "Volume down and up    [- =]",
        "Select: turn and push    [Arrows, Return]",
    ] {
        menu.append(&note(line))?;
    }
    Ok(menu)
}

#[cfg(target_os = "macos")]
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
                &item("Export…", Action::Export, Some((command, Code::KeyE))),
                &PredefinedMenuItem::separator(),
                &item(
                    "Rename, Copy or Delete Project…",
                    Action::ProjectSheet,
                    None,
                ),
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
            let shortcuts = keys_menu()?;
            Menu::with_items(&[&app, &file, &edit, &shortcuts, &window])
        })();
        let menu = result.unwrap_or_default();
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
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

#[cfg(all(test, target_os = "macos"))]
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
            Action::ProjectSheet,
            Action::Undo,
            Action::Redo,
            Action::Quit,
            Action::Press(Key::Play),
            Action::Press(Key::Back),
        ] {
            assert_eq!(Action::of(&MenuId::new(action.id())), Some(action));
        }
        assert_eq!(Action::of(&MenuId::new("nothing")), None);
    }
}

/// Off the Mac there is no menu bar to build or fill.
#[cfg(not(target_os = "macos"))]
pub struct Bar;

#[cfg(not(target_os = "macos"))]
impl Bar {
    pub fn new(_chosen: impl Fn(Action) + Send + Sync + 'static) -> Self {
        Self
    }

    pub fn list(&self, _rows: &[(String, String, Option<PathBuf>)]) {}
}

/// What Ctrl and a key do where there is no menu bar: what Cmd and the key do on a Mac.
#[cfg(not(target_os = "macos"))]
pub fn shortcut(code: KeyCode, shift: bool) -> Option<Action> {
    Some(match code {
        KeyCode::KeyN => Action::NewProject,
        KeyCode::KeyO => Action::AddSounds,
        KeyCode::KeyS => Action::Save,
        KeyCode::KeyE => Action::Export,
        KeyCode::KeyZ if shift => Action::Redo,
        KeyCode::KeyZ => Action::Undo,
        KeyCode::KeyY => Action::Redo,
        KeyCode::KeyQ | KeyCode::KeyW => Action::Quit,
        _ => return None,
    })
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn ctrl_keys_do_what_the_mac_menu_does() {
        assert_eq!(shortcut(KeyCode::KeyS, false), Some(Action::Save));
        assert_eq!(shortcut(KeyCode::KeyZ, false), Some(Action::Undo));
        assert_eq!(shortcut(KeyCode::KeyZ, true), Some(Action::Redo));
        assert_eq!(shortcut(KeyCode::KeyY, false), Some(Action::Redo));
        assert_eq!(shortcut(KeyCode::KeyW, false), Some(Action::Quit));
        assert_eq!(shortcut(KeyCode::KeyA, false), None);
    }
}
