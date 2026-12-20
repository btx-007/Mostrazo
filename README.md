# Mostrazo

A very fast, minimalist image viewer for Windows, written in Rust.

- Opens **JPEG, PNG, BMP, TIFF** and **camera raw** files (NEF, CR2, CR3, ARW, RW2, RAF, ORF, DNG and more)
- Fullscreen, with an **EXIF bar** above the image and large **thumbnails** of the folder below; both can be hidden
- Opens the current image in **PhotoCraft** with one key
- A single exe, no installation

## Use

Start `mostrazo.exe` with an image or a folder, or drop one on the window. To open images by double-click, choose
*Open with > Choose another app* in Explorer and pick `mostrazo.exe`.

| Key | |
|---|---|
| Left, Right, Space | previous / next image |
| Home, End | first / last image |
| Mouse wheel, + and − | zoom; drag to move |
| Double-click, Z | 100 % / fit to screen |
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

PhotoCraft is found by itself in the usual install folders. Otherwise set its path in the settings (S), or in
`%APPDATA%\mostrazo\config.toml`:

```toml
photocraft_path = 'D:\Apps\PhotoCraft\photocraft.exe'
```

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

## License

Apache-2.0. Raw support comes from [rawler](https://github.com/dnglab/dnglab), which is LGPL-2.1.
