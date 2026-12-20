//! Settings, stored as a small TOML file that can also be edited by hand.
//! Windows: %APPDATA%\mostrazo\config.toml

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Full path of photocraft.exe. Empty: look in the usual places.
    pub photocraft_path: String,
    pub fullscreen: bool,
    pub show_info: bool,
    pub show_thumbs: bool,
    /// Height of the thumbnails in points (pixels at 100 % display scaling).
    pub thumb_height: f32,
    /// Size in pixels of the image area last time, so that the first image can be decoded at the
    /// right size before the window is open.
    pub last_view: [u32; 2],
}

impl Default for Config {
    fn default() -> Self {
        Self {
            photocraft_path: String::new(),
            fullscreen: true,
            show_info: true,
            show_thumbs: true,
            thumb_height: 150.0,
            last_view: [1920, 1080],
        }
    }
}

impl Config {
    pub fn file() -> PathBuf {
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA").map(PathBuf::from)
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
        };
        base.unwrap_or_default().join("mostrazo").join("config.toml")
    }

    /// A missing or broken file gives the defaults.
    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let mut config: Self = toml::from_str(text).unwrap_or_default();
        config.thumb_height = config.thumb_height.clamp(80.0, 320.0);
        config.last_view = config.last_view.map(|v| v.clamp(64, 7680));
        config
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let file = Self::file();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, toml::to_string_pretty(self)?)?;
        Ok(())
    }

    /// The configured PhotoCraft, or else the one found in the usual install folders.
    pub fn photocraft(&self) -> Option<PathBuf> {
        let configured = self.photocraft_path.trim().trim_matches('"');
        if configured.is_empty() {
            find_photocraft()
        } else {
            Some(PathBuf::from(configured)).filter(|p| is_program(p))
        }
    }
}

/// On macOS a program is usually a folder named Something.app.
fn is_program(path: &Path) -> bool {
    path.is_file() || (is_mac_app(path) && path.is_dir())
}

fn is_mac_app(path: &Path) -> bool {
    cfg!(target_os = "macos") && path.extension().is_some_and(|e| e == "app")
}

/// The command that opens `file` in `program`.
pub fn open_command(program: &Path, file: &Path) -> std::process::Command {
    let mut command;
    if is_mac_app(program) {
        command = std::process::Command::new("open");
        command.arg("-a").arg(program);
    } else {
        command = std::process::Command::new(program);
    }
    command.arg(file);
    command
}

#[cfg(target_os = "macos")]
fn find_photocraft() -> Option<PathBuf> {
    Some(PathBuf::from("/Applications/PhotoCraft.app")).filter(|p| is_program(p))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn find_photocraft() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|p| p.join("photocraft")).find(|p| is_program(p))
}

#[cfg(windows)]
fn find_photocraft() -> Option<PathBuf> {
    let inside = [r"ArtCraft\PhotoCraft\photocraft.exe", r"PhotoCraft\photocraft.exe"];
    [("ProgramFiles", ""), ("LOCALAPPDATA", "Programs")]
        .iter()
        .filter_map(|(var, sub)| Some(Path::new(&std::env::var_os(var)?).join(sub)))
        .flat_map(|base| inside.map(|p| base.join(p)))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_input() {
        let config = Config {
            photocraft_path: r"D:\Apps\photocraft.exe".into(),
            show_info: false,
            ..Default::default()
        };
        assert_eq!(Config::parse(&toml::to_string_pretty(&config).unwrap()), config);
        assert_eq!(Config::parse("not toml at all ["), Config::default());
        assert_eq!(Config::parse("thumb_height = 9999.0").thumb_height, 320.0);
    }
}
