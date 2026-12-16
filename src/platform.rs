//! What differs between macOS, Windows and Linux: where things are kept, how a folder is shown,
//! where thrown-away things go, and what the computer's own keys and places are called.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The person's home folder.
pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// The person's Music folder: `~/Music` on macOS and Linux, the Music library on Windows.
pub fn music() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(music) = xdg_user_dir("MUSIC") {
        return music;
    }
    home().join("Music")
}

/// Where an app keeps its own things.
pub fn app_data() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home().join("Library/Application Support")
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join("AppData/Roaming"))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home().join(".local/share"))
    }
}

/// A folder named in `~/.config/user-dirs.dirs`, such as `MUSIC`.
#[cfg(target_os = "linux")]
fn xdg_user_dir(name: &str) -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    let key = format!("XDG_{name}_DIR=");
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix(&key))?;
    let value = line.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home().join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // A Music folder that is the home folder itself means the person has none.
    (path.is_absolute() && path != home()).then_some(path)
}

/// A folder as people read it: "~/Music/SamplerMPC/Beat".
pub fn short(folder: &Path) -> String {
    let home = home();
    match folder.strip_prefix(&home) {
        Ok(inside) if !home.as_os_str().is_empty() => {
            let inside = inside.to_string_lossy();
            #[cfg(windows)]
            let inside = inside.replace('\\', "/");
            format!("~/{inside}")
        }
        _ => folder.to_string_lossy().into_owned(),
    }
}

/// Starts a helper and waits for it on the side, so it leaves no process behind.
fn run(command: &mut Command) {
    if let Ok(mut child) = command.spawn() {
        std::thread::spawn(move || child.wait());
    }
}

/// Opens a folder in the file manager.
pub fn open(folder: &Path) {
    #[cfg(target_os = "macos")]
    run(Command::new("open").arg(folder));
    #[cfg(windows)]
    run(Command::new("explorer").arg(folder));
    #[cfg(not(any(target_os = "macos", windows)))]
    run(Command::new("xdg-open").arg(folder));
}

/// Shows a file in the file manager, picked out where it can.
pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    run(Command::new("open").arg("-R").arg(path));
    #[cfg(windows)]
    {
        // Explorer wants `/select,"C:\a b\c.wav"`: only the path quoted, not the whole word.
        use std::os::windows::process::CommandExt;
        let select = format!("/select,\"{}\"", path.display());
        run(Command::new("explorer").raw_arg(select));
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        // Linux file managers differ; showing the folder it is in works everywhere.
        if let Some(folder) = path.parent() {
            open(folder);
        }
    }
}

/// Moves a file or folder to the Trash (the Recycle Bin on Windows), where it can be taken back.
pub fn trash(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let bin = home().join(".Trash");
        std::fs::create_dir_all(&bin)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        std::fs::rename(path, crate::project::store::free_name(&bin, &name, ""))
    }
    #[cfg(not(target_os = "macos"))]
    {
        trash::delete(path).map_err(|error| io::Error::other(error.to_string()))
    }
}

/// A command for a program that should not flash a console window on Windows.
pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The `curl` that ships with the system: macOS, Windows 10 and later, and nearly every Linux.
pub fn curl() -> Command {
    #[cfg(target_os = "macos")]
    {
        quiet("/usr/bin/curl")
    }
    #[cfg(windows)]
    {
        let system = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let curl = system.join(r"System32\curl.exe");
        quiet(if curl.exists() {
            curl
        } else {
            "curl.exe".into()
        })
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        quiet("curl")
    }
}

/// What the file manager is called.
pub const FILE_MANAGER: &str = if cfg!(target_os = "macos") {
    "Finder"
} else if cfg!(windows) {
    "File Explorer"
} else {
    "file manager"
};

/// What the place for thrown-away things is called.
pub const TRASH: &str = if cfg!(windows) {
    "Recycle Bin"
} else {
    "Trash"
};

/// The key held for menu commands such as undo: Cmd on a Mac, Ctrl elsewhere.
pub const COMMAND: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

/// The key held with a pad key for a soft hit: Option on a Mac, Alt elsewhere.
pub const ALT: &str = if cfg!(target_os = "macos") {
    "Option"
} else {
    "Alt"
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_inside_home_read_from_the_tilde() {
        let folder = home().join("Music").join("SamplerMPC");
        assert_eq!(short(&folder), "~/Music/SamplerMPC");
    }

    #[test]
    fn the_app_keeps_its_things_in_the_systems_place() {
        let data = app_data();
        assert!(data.is_absolute() || home().as_os_str().is_empty());
        #[cfg(target_os = "macos")]
        assert!(data.ends_with("Library/Application Support"));
    }
}
