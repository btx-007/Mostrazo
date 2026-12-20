//! Settings, stored as a small TOML file that can also be edited by hand.
//! Windows: %APPDATA%\mostrazo\config.toml

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Full path of photocraft.exe, or of a launcher for it. Empty: find it, see `find_photocraft`.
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

    /// The configured PhotoCraft, or else the one found by itself.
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

/// PhotoCraft, preferably through Silverazo or Colorazo: their launchers open the photo in the
/// PhotoCraft window that is linked to them, instead of in a second one without the link.
fn find_photocraft() -> Option<PathBuf> {
    choose(linked_photocraft().into_iter().chain(photocraft_places()), launcher_places())
}

/// A launcher is of no use when there is no PhotoCraft that it could start.
fn choose(
    photocraft: impl IntoIterator<Item = PathBuf>,
    launchers: impl IntoIterator<Item = PathBuf>,
) -> Option<PathBuf> {
    let photocraft = photocraft.into_iter().find(|p| is_program(p))?;
    Some(launchers.into_iter().find(|p| p.is_file()).unwrap_or(photocraft))
}

/// The PhotoCraft that was chosen by hand in the link settings shared by Silverazo and Colorazo.
fn linked_photocraft() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else {
        Config::file().parent()?.parent()?.to_owned()
    };
    chosen_in(&std::fs::read_to_string(base.join("azo-link").join("link.json")).ok()?)
}

fn chosen_in(link_json: &str) -> Option<PathBuf> {
    let link: serde_json::Value = serde_json::from_str(link_json).ok()?;
    link["photocraft_exe"].as_str().filter(|p| !p.is_empty()).map(PathBuf::from)
}

#[cfg(target_os = "macos")]
fn photocraft_places() -> Vec<PathBuf> {
    vec!["/Applications/PhotoCraft.app".into()]
}

#[cfg(target_os = "macos")]
fn launcher_places() -> Vec<PathBuf> {
    [("Silverazo", "silverazo"), ("Colorazo", "colorazo")]
        .map(|(app, exe)| format!("/Applications/{app}.app/Contents/MacOS/{exe}-launch").into())
        .into()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn in_path(name: &str) -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).map(|p| p.join(name)).collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn photocraft_places() -> Vec<PathBuf> {
    in_path("photocraft")
}

#[cfg(not(any(windows, target_os = "macos")))]
fn launcher_places() -> Vec<PathBuf> {
    // Their installers use ~/.local/bin, which is not always in the search path.
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin"));
    ["silverazo-launch", "colorazo-launch"]
        .into_iter()
        .flat_map(|exe| home.iter().map(move |h| h.join(exe)).chain(in_path(exe)))
        .collect()
}

#[cfg(windows)]
fn photocraft_places() -> Vec<PathBuf> {
    let inside = [r"ArtCraft\PhotoCraft\photocraft.exe", r"PhotoCraft\photocraft.exe"];
    [("ProgramFiles", ""), ("LOCALAPPDATA", "Programs")]
        .iter()
        .filter_map(|(var, sub)| Some(Path::new(&std::env::var_os(var)?).join(sub)))
        .flat_map(|base| inside.map(|p| base.join(p)))
        .collect()
}

#[cfg(windows)]
fn launcher_places() -> Vec<PathBuf> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return Vec::new() };
    [r"Silverazo\silverazo-launch.exe", r"Colorazo\colorazo-launch.exe"]
        .map(|p| Path::new(&local).join("Programs").join(p))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_photocraft() {
        let dir = std::env::temp_dir().join(format!("mostrazo-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str| {
            std::fs::write(dir.join(name), b"").unwrap();
            dir.join(name)
        };
        let missing = || dir.join("missing.exe");
        let (photocraft, silverazo, colorazo) = (file("p.exe"), file("s.exe"), file("c.exe"));
        let (p, s, c) = (|| photocraft.clone(), || silverazo.clone(), || colorazo.clone());
        assert_eq!(choose([missing(), p()], [s(), c()]), Some(s()));
        assert_eq!(choose([p()], [missing(), c()]), Some(c()));
        assert_eq!(choose([p()], [missing(), missing()]), Some(p()));
        assert_eq!(choose([missing()], [s(), c()]), None);
        std::fs::remove_dir_all(dir).unwrap();

        assert_eq!(chosen_in(r#"{"photocraft_exe": "D:\\\\p.exe", "port": 1}"#), Some(r"D:\\p.exe".into()));
        assert_eq!(chosen_in(r#"{"photocraft_exe": ""}"#), None);
        assert_eq!(chosen_in("broken"), None);
    }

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
