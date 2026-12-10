pub mod desktop;
mod migrate;
pub use migrate::{data_directory, gui_instance};

use crate::Result;
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

pub fn data_root() -> Result<PathBuf> {
    if let Some(root) = env::var_os("BG_PR3A_DATA").or_else(|| env::var_os("TGMANAGER_DATA")) {
        return Ok(root.into());
    }
    #[cfg(windows)]
    let base = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")));
    data_directory(&base.ok_or("Cần chỉ định --data-dir")?)
}

pub fn background(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub fn open(path: &Path) -> Result<()> {
    #[cfg(windows)]
    let mut command = {
        let mut c = Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(not(windows))]
    let mut command = Command::new("xdg-open");
    background(&mut command);
    command.arg(path).spawn()?;
    Ok(())
}

pub fn display_server() -> &'static str {
    if cfg!(windows) {
        "Win32"
    } else if env::var_os("WAYLAND_DISPLAY").is_some() {
        "Wayland"
    } else if env::var_os("DISPLAY").is_some() {
        "X11"
    } else {
        "headless"
    }
}

pub fn desktop_executable(profile: &Path, configured: &str) -> Option<PathBuf> {
    if configured != "auto" {
        return Some(PathBuf::from(configured)).filter(|p| p.is_file());
    }
    if cfg!(windows) {
        let base = [env::var_os("APPDATA"), env::var_os("LOCALAPPDATA")];
        return [
            Some(profile.join("Telegram.exe")),
            profile.parent().map(|p| p.join("Telegram.exe")),
        ]
        .into_iter()
        .chain(
            base.into_iter()
                .map(|p| p.map(|x| PathBuf::from(x).join("Telegram Desktop/Telegram.exe"))),
        )
        .flatten()
        .find(|p| p.is_file());
    }
    env::var_os("PATH")
        .into_iter()
        .flat_map(|value| env::split_paths(&value).collect::<Vec<_>>())
        .flat_map(|dir| [dir.join("Telegram"), dir.join("telegram-desktop")])
        .find(|p| p.is_absolute() && p.is_file())
}
