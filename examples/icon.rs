//! Draws the program icon: cargo run --example icon
//! Writes assets/icon.png (window) and assets/icon.ico (exe file).

use image::{Rgba, RgbaImage, imageops};

fn main() {
    let big = RgbaImage::from_fn(1024, 1024, |x, y| {
        let (x, y) = (x as f32 / 1024.0, y as f32 / 1024.0);
        // Distance to a rounded rectangle: negative inside
        let inside = |cx: f32, cy: f32, w: f32, h: f32, r: f32| {
            let (dx, dy) = (((x - cx).abs() - w + r).max(0.0), ((y - cy).abs() - h + r).max(0.0));
            dx.hypot(dy) < r
        };
        let amber = Rgba([255, 176, 60, 255]);
        if inside(0.5, 0.41, 0.34, 0.22, 0.04) {
            // The picture: sun and two hills
            let hill = |cx: f32, top: f32| y > top + (x - cx).abs() * 0.9;
            if (x - 0.67).hypot(y - 0.32) < 0.055 || hill(0.38, 0.36) || hill(0.64, 0.47) {
                Rgba([24, 24, 26, 255])
            } else {
                amber
            }
        } else if [0.24, 0.5, 0.76].iter().any(|cx| inside(*cx, 0.76, 0.08, 0.06, 0.02)) {
            amber // The thumbnails
        } else if inside(0.5, 0.5, 0.48, 0.48, 0.18) {
            Rgba([24, 24, 26, 255])
        } else {
            Rgba([24, 24, 26, 0])
        }
    });
    let png = |size| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        imageops::resize(&big, size, size, imageops::FilterType::Triangle)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    };
    std::fs::write("assets/icon.png", png(256)).unwrap();

    // An .ico is a small table followed by the PNG files.
    let sizes = [16u32, 24, 32, 48, 64, 256];
    let images = sizes.map(png);
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (size, image) in sizes.iter().zip(&images) {
        ico.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]); // 256 is written as 0
        ico.extend((image.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += image.len() as u32;
    }
    ico.extend(images.concat());
    std::fs::write("assets/icon.ico", ico).unwrap();
}
