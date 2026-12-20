//! Mostrazo: a fast, minimalist image viewer.
//!
//! * `decode`: file -> pixels, never more of them than needed for the screen
//! * `meta`:   EXIF summary and orientation
//! * `psd`:    Photoshop documents
//! * `loader`: background threads and the folder listing
//! * `config`: the settings file and finding PhotoCraft
//! * `app`:    the window
//! * `splash`: shows the first image while the graphics driver is still loading

pub mod app;
pub mod config;
pub mod decode;
pub mod loader;
pub mod meta;
pub mod psd;
#[cfg(windows)]
pub mod splash;
