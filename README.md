# Mostrazo

A very fast, minimalist image viewer, written in Rust. Made for Windows; there are untested packages for macOS and Linux.

- Opens **JPEG, PNG, BMP, TIFF**, **PSD/PSB** (PhotoCraft, Photoshop) and **camera raw** files (NEF, CR2, CR3, ARW, RW2, RAF, ORF, DNG and more)
- Fullscreen, with an **EXIF bar** above the image and large **thumbnails** of the folder below; both can be hidden
- Opens the current image in **PhotoCraft** with one key

## Install

Download it from the [latest release](https://github.com/btx-007/Mostrazo/releases/latest). On Windows, take the `.msi`
(installs for your user, without administrator rights) or the `portable.exe`. They are not signed, so Windows may warn
about an unknown publisher: choose *More info*, then *Run anyway*.

To open images by double-click, right-click one in Explorer and choose *Open with > Choose another app > Mostrazo*,
then *Always*.

## Use

Start Mostrazo with an image or a folder, or drop one on the window.

| Key | |
|---|---|
| Left, Right, Space | previous / next image |
| Home, End | first / last image |
| Mouse wheel, + and − | zoom; drag to move |
| Click, Z | 100 % / fit to screen, at the clicked spot |
| **E** | **open in PhotoCraft** |
| I | show / hide the EXIF bar |
| T | show / hide the thumbnails |
| H | image only |
| O | open a file |
| F, F11 | fullscreen / window |
| S, F1 | settings and shortcuts |
| Esc | quit |

After an image has been changed in another program, Mostrazo reloads it as soon as you return.

## Settings

PhotoCraft is found by itself in the usual install folders. If [Silverazo](https://github.com/btx-007/Silverazo) or
[Colorazo](https://github.com/btx-007/Colorazo) is installed as well, Mostrazo uses its launcher, so that images open in
the PhotoCraft window linked to it. To use something else, set the path in the settings (S), or in
`%APPDATA%\mostrazo\config.toml`:

```toml
photocraft_path = 'D:\Apps\PhotoCraft\photocraft.exe'
```

## How PSD files are shown

Mostrazo shows the finished picture that is stored in the file next to the layers; it has no layer list. RGB and grey
documents with 8 or 16 bits work. For others (CMYK, 32 bits, or saved without *Maximize Compatibility*) only the small
built-in preview can be shown, if there is one.

## How raw files are shown

Mostrazo shows the JPEG that the camera stored inside the raw file: it appears at once and looks as it did on the
camera. Some cameras only store a small one. Then zooming in develops the raw data itself, which takes about a second
and can look flatter, because the camera's own processing is missing.

Colours are converted from the embedded profile to sRGB. The profile of the monitor is not taken into account.

## Build

Needs [Rust](https://rustup.rs), the Visual Studio C++ build tools, [CMake](https://cmake.org) and
[NASM](https://nasm.us) (the last two for libjpeg-turbo).

```
cargo build --release
cargo test --release
cargo run --release --example bench -- photo.jpg photo.nef
```

The installers are made by the scripts in `scripts/`, on GitHub by `.github/workflows/package.yml`. Pushing a version tag
such as `v0.1.0` publishes a release.

## License

Apache-2.0. Raw support comes from [rawler](https://github.com/dnglab/dnglab), which is LGPL-2.1.
