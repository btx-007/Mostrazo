//! File -> pixels ready for the GPU.
//!
//! The speed comes from never producing more pixels than asked for: JPEGs are decoded directly at
//! 1/2, 1/4 or 1/8 size when that is enough, and raw files are shown through the JPEG that the
//! camera embedded. Only without a usable one is the raw data itself developed.

use crate::meta::Meta;
use anyhow::{Result, bail};
use egui::{Color32, ColorImage};
use fast_image_resize as fir;
use image::{DynamicImage, ImageDecoder, ImageReader};
use memchr::memmem;
use rayon::prelude::*;
use std::{io::Cursor, path::Path, sync::LazyLock};
use turbojpeg::{Colorspace, Decompressor, PixelFormat, ScalingFactor};

/// Asking for a view this large means "I want to see every pixel". No screen is that big.
pub const ZOOM_VIEW: u32 = 8192;

pub struct Decoded {
    pub image: ColorImage,
    /// Size of the complete picture, upright. `image` may be smaller.
    pub full: [usize; 2],
    pub meta: Meta,
}

/// Pixels as stored in the file: not yet upright, RGBA with premultiplied alpha.
pub(crate) struct Raster {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub full: [usize; 2],
    pub icc: Option<Vec<u8>>,
}

fn is_raw(ext: &str) -> bool {
    !matches!(ext, "TIF" | "TIFF" | "JPG" | "JPEG") && rawler::decoders::supported_extensions().contains(&ext)
}

fn is_psd(ext: &str) -> bool {
    matches!(ext, "PSD" | "PSB")
}

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_ascii_uppercase()
}

pub fn is_supported(path: &Path) -> bool {
    let ext = extension(path);
    matches!(ext.as_str(), "JPG" | "JPEG" | "JPE" | "JFIF" | "PNG" | "BMP" | "DIB" | "TIF" | "TIFF")
        || is_psd(&ext)
        || is_raw(&ext)
}

/// Decodes `path` so that it fits into `view` (width, height in pixels), never enlarged.
pub fn decode(path: &Path, view: [u32; 2]) -> Result<Decoded> {
    let ext = extension(path);
    let (raster, meta) = if is_psd(&ext) {
        crate::psd::read(path, view)?
    } else if is_raw(&ext) {
        raw(path, view)?
    } else {
        let data = std::fs::read(path)?;
        let meta = Meta::from_file_bytes(&data).unwrap_or_default();
        let raster = if data.starts_with(&[0xFF, 0xD8]) {
            // The general decoder also knows the rare kinds that turbojpeg does not (CMYK).
            jpeg(&data, unrotated(view, meta.orientation)).or_else(|_| other(&data))?
        } else {
            other(&data)?
        };
        (raster, meta)
    };
    finish(raster, meta, view)
}

/// Like `decode`, but a decoder that panics on a damaged file does no harm, and errors are text.
pub fn decode_safely(path: &Path, view: [u32; 2]) -> Result<Decoded, String> {
    match std::panic::catch_unwind(|| decode(path, view)) {
        Ok(result) => result.map_err(|e| format!("{e:#}")),
        Err(_) => Err("damaged or unsupported file".into()),
    }
}

/// `view` as seen from the stored pixels: orientations 5 to 8 swap width and height.
fn unrotated([w, h]: [u32; 2], orientation: u32) -> [u32; 2] {
    if orientation >= 5 { [h, w] } else { [w, h] }
}

/// Size of a `w` x `h` picture fitted into `view`, never enlarged.
pub fn fit([w, h]: [usize; 2], view: [u32; 2]) -> [usize; 2] {
    let scale = (view[0] as f64 / w as f64).min(view[1] as f64 / h as f64).min(1.0);
    [w, h].map(|v| ((v as f64 * scale).round() as usize).max(1))
}

pub(crate) fn jpeg(data: &[u8], view: [u32; 2]) -> Result<Raster> {
    let mut decoder = Decompressor::new()?;
    decoder.set_accept_warnings(true); // show damaged files as far as they go
    let header = decoder.read_header(data)?;
    if matches!(header.colorspace, Colorspace::CMYK | Colorspace::YCCK) {
        bail!("CMYK JPEG");
    }
    let full = [header.width, header.height];
    let target = fit(full, view);
    let scale = [8, 4, 2]
        .map(|d| ScalingFactor::new(1, d))
        .into_iter()
        .find(|s| s.scale(full[0]) >= target[0] && s.scale(full[1]) >= target[1])
        .unwrap_or(ScalingFactor::new(1, 1));
    decoder.set_scaling_factor(scale)?;
    let (w, h) = (scale.scale(full[0]), scale.scale(full[1]));
    let mut rgba = vec![0; w * h * 4];
    let out = turbojpeg::Image {
        pixels: &mut rgba[..],
        width: w,
        pitch: w * 4,
        height: h,
        format: PixelFormat::RGBA,
    };
    decoder.decompress(data, out)?;
    Ok(Raster { w, h, rgba, full, icc: jpeg_icc(data) })
}

/// PNG, BMP, TIFF and unusual JPEGs.
fn other(data: &[u8]) -> Result<Raster> {
    if matches!(data.get(..4), Some(b"II*\0" | b"MM\0*"))
        && let Ok(raster) = tiff(data)
    {
        return Ok(raster);
    }
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    reader.no_limits();
    let mut decoder = reader.into_decoder()?;
    let icc = decoder.icc_profile().ok().flatten();
    Ok(from_dynamic(DynamicImage::from_decoder(decoder)?, icc))
}

/// The usual TIFFs, 8 or 16 bits grey or RGB without alpha, with their strips or tiles decoded in
/// parallel. An error just means that the general decoder has to do it.
fn tiff(data: &[u8]) -> Result<Raster> {
    use tiff::{ColorType, decoder::Decoder, decoder::DecodingResult, decoder::Limits, tags::Tag};
    let open = || anyhow::Ok(Decoder::new(Cursor::new(data))?.with_limits(Limits::unlimited()));
    let mut decoder = open()?;
    let channels = match decoder.colortype()? {
        ColorType::Gray(8 | 16) => 1,
        ColorType::RGB(8 | 16) => 3,
        _ => bail!("unusual colour type"),
    };
    if decoder.find_tag(Tag::PlanarConfiguration)?.is_some_and(|v| v.into_u16().ok() != Some(1)) {
        bail!("colours stored separately");
    }
    let (w, h) = decoder.dimensions()?;
    let (w, h) = (w as usize, h as usize);
    let (chunk_w, chunk_h) = decoder.chunk_dimensions();
    let (chunk_w, chunk_h) = (chunk_w as usize, chunk_h as usize);
    if w == 0 || h == 0 || chunk_w == 0 || chunk_h == 0 {
        bail!("empty image");
    }
    let icc = decoder.find_tag(Tag::IccProfile)?.and_then(|v| v.into_u8_vec().ok());
    let across = w.div_ceil(chunk_w);

    // One job per row of tiles; a strip is a tile as wide as the image.
    let mut rgba = vec![255; w * h * 4];
    rgba.par_chunks_mut(chunk_h * w * 4).enumerate().try_for_each_init(open, |decoder, (row, out)| {
        let Ok(decoder) = decoder else { bail!("cannot open") };
        for column in 0..across {
            let index = (row * across + column) as u32;
            let columns = chunk_w.min(w - column * chunk_w);
            let rows = out.len() / (w * 4);
            let samples = match decoder.read_chunk(index)? {
                DecodingResult::U8(v) => v,
                DecodingResult::U16(v) => v.iter().map(|s| (s >> 8) as u8).collect(),
                _ => bail!("unusual sample type"),
            };
            if samples.len() != columns * rows * channels {
                bail!("unexpected amount of data");
            }
            for (line, samples) in samples.chunks_exact(columns * channels).enumerate() {
                let start = (line * w + column * chunk_w) * 4;
                let pixels = out[start..start + columns * 4].chunks_exact_mut(4);
                for (pixel, s) in pixels.zip(samples.chunks_exact(channels)) {
                    pixel[..3].copy_from_slice(&if channels == 3 { [s[0], s[1], s[2]] } else { [s[0]; 3] });
                }
            }
        }
        Ok(())
    })?;
    Ok(Raster { w, h, rgba, full: [w, h], icc })
}

fn from_dynamic(image: DynamicImage, icc: Option<Vec<u8>>) -> Raster {
    let alpha = image.color().has_alpha();
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut rgba = image.into_rgba8().into_raw();
    if alpha {
        rgba.par_chunks_mut(1 << 18).for_each(|block| {
            for p in block.chunks_exact_mut(4) {
                let a = p[3] as u16;
                for c in &mut p[..3] {
                    *c = ((*c as u16 * a + 127) / 255) as u8;
                }
            }
        });
    }
    Raster { w, h, rgba, full: [w, h], icc }
}

// ---------------------------------------------------------------------------------------- raw

fn raw(path: &Path, view: [u32; 2]) -> Result<(Raster, Meta)> {
    // SAFETY: the map only lives during this call, and Windows refuses to shorten a mapped file.
    let data = unsafe { memmap2::Mmap::map(&std::fs::File::open(path)?)? };
    let previews = embedded_jpegs(&data);

    // The directories of raw files are near the start; avoid copying the whole file for them.
    let head = &data[..data.len().min(2 << 20)];
    let mut meta = Meta::from_file_bytes(head)
        .into_iter()
        .chain(previews.iter().filter_map(|p| Meta::from_file_bytes(p.data)))
        .find(|m| !m.camera.is_empty() && !m.exposure.is_empty())
        .or_else(|| rawler_meta(path).ok())
        .unwrap_or_default();

    if let Some(largest) = previews.iter().max_by_key(|p| p.w * p.h) {
        let size = largest.w.max(largest.h);
        let wanted = view[0].max(view[1]);
        // Previews this large are always full size, no need to look up the sensor.
        let sensor = if size >= 3500 { None } else { sensor_size(path).ok() };
        let sensor = sensor.filter(|[w, h]| size * 10 < w.max(h) * 7);
        // A small preview is fine for browsing, but not for zooming in to 100 %.
        let usable = match sensor {
            None => size >= 300,
            Some(_) => wanted < ZOOM_VIEW && size >= 1000.min(wanted as usize),
        };
        if usable {
            let target = unrotated(view, meta.orientation);
            // Nikon and others hide the lens name where only rawler finds it. The first such look-up
            // is slow, so do it while decoding, and not at all for thumbnails.
            let ask_lens = meta.lens.is_empty() && wanted >= 1000;
            let (raster, more) = rayon::join(
                || jpeg(best_preview(&previews, largest, target).data, target),
                || if ask_lens { rawler_meta(path).ok() } else { None },
            );
            meta.lens = more.map_or(meta.lens, |m| m.lens);
            if let Ok(mut raster) = raster {
                raster.full = sensor.unwrap_or([largest.w, largest.h]);
                return Ok((raster, meta));
            }
        }
    }
    let image = rawler::analyze::raw_to_srgb(path, &Default::default())?;
    Ok((from_dynamic(image, None), meta))
}

/// The smallest preview that is still large enough.
fn best_preview<'a, 'b>(all: &'b [Preview<'a>], largest: &'b Preview<'a>, view: [u32; 2]) -> &'b Preview<'a> {
    let [w, h] = fit([largest.w, largest.h], view);
    // Small thumbnails often have black bars; only use those shaped like the largest one.
    let ratio = |p: &Preview| p.w as f64 / p.h as f64;
    all.iter()
        .filter(|p| p.w >= w && p.h >= h && (ratio(p) / ratio(largest) - 1.0).abs() < 0.02)
        .min_by_key(|p| p.w * p.h)
        .unwrap_or(largest)
}

fn rawler_meta(path: &Path) -> Result<Meta> {
    let source = rawler::rawsource::RawSource::new(path)?;
    let decoder = rawler::get_decoder(&source)?;
    Ok(Meta::from_rawler(&decoder.raw_metadata(&source, &Default::default())?))
}

fn sensor_size(path: &Path) -> Result<[usize; 2]> {
    let source = rawler::rawsource::RawSource::new(path)?;
    let image = rawler::decode_dummy(&source)?;
    let area = image.crop_area.or(image.active_area).map(|a| [a.d.w, a.d.h]);
    Ok(area.unwrap_or([image.width, image.height]))
}

struct Preview<'a> {
    data: &'a [u8],
    w: usize,
    h: usize,
}

/// Finds the JPEGs inside a raw file. Looking for the JPEG start marker works for every brand,
/// whatever its container looks like.
fn embedded_jpegs(data: &[u8]) -> Vec<Preview<'_>> {
    static START: LazyLock<memmem::Finder> = LazyLock::new(|| memmem::Finder::new(b"\xFF\xD8\xFF"));
    START
        .find_iter(data)
        .filter_map(|at| {
            let data = &data[at..];
            jpeg_size(data).map(|(w, h)| Preview { data, w, h })
        })
        .collect()
}

/// Calls `f(marker, payload)` for the segments before the image data until it returns true.
fn jpeg_segments<'a>(data: &'a [u8], mut f: impl FnMut(u8, &'a [u8]) -> bool) {
    let mut at = 2;
    while let Some(&[0xFF, marker, hi, lo]) = data.get(at..at + 4) {
        if marker == 0xFF {
            at += 1; // padding
            continue;
        }
        let len = u16::from_be_bytes([hi, lo]) as usize;
        let Some(payload) = data.get(at + 4..at + 2 + len) else { return };
        if marker == 0xDA || f(marker, payload) {
            return;
        }
        at += 2 + len;
    }
}

/// Size of an ordinary 8-bit colour JPEG; None for lossless ones, which hold the raw data itself.
fn jpeg_size(data: &[u8]) -> Option<(usize, usize)> {
    let mut size = None;
    jpeg_segments(data, |marker, p| {
        if let (0xC0..=0xC2, &[8, h1, h0, w1, w0, 3, ..]) = (marker, p) {
            let n = |hi, lo| u16::from_be_bytes([hi, lo]) as usize;
            size = Some((n(w1, w0), n(h1, h0))).filter(|s| s.0 > 0 && s.1 > 0);
        }
        matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
    });
    size
}

/// A colour profile can be split over several APP2 segments.
fn jpeg_icc(data: &[u8]) -> Option<Vec<u8>> {
    let mut parts = Vec::new();
    jpeg_segments(data, |marker, p| {
        if marker == 0xE2
            && let Some([number, _count, part @ ..]) = p.strip_prefix(b"ICC_PROFILE\0")
        {
            parts.push((*number, part));
        }
        false
    });
    parts.sort_by_key(|p| p.0);
    let icc: Vec<u8> = parts.iter().flat_map(|p| p.1).copied().collect();
    (!icc.is_empty()).then_some(icc)
}

// ----------------------------------------------------------------------- size, colour, rotation

fn finish(mut r: Raster, meta: Meta, view: [u32; 2]) -> Result<Decoded> {
    if r.w == 0 || r.h == 0 {
        bail!("empty image");
    }
    let [w, h] = fit([r.w, r.h], unrotated(view, meta.orientation));
    if [w, h] != [r.w, r.h] {
        let pixel = fir::PixelType::U8x4;
        let src = fir::images::ImageRef::new(r.w as u32, r.h as u32, &r.rgba, pixel)?;
        let mut dst = fir::images::Image::new(w as u32, h as u32, pixel);
        let options = fir::ResizeOptions::new()
            .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::Lanczos3))
            .use_alpha(false); // already premultiplied
        fir::Resizer::new().resize(&src, &mut dst, &options)?;
        (r.w, r.h, r.rgba) = (w, h, dst.into_vec());
    }
    if let Some(converted) = r.icc.as_ref().and_then(|icc| to_srgb(&r.rgba, icc, r.w)) {
        r.rgba = converted;
    }
    let mut full = r.full;
    if meta.orientation >= 5 {
        full.swap(0, 1);
    }
    let (size, pixels) = upright(&r, meta.orientation);
    Ok(Decoded { image: ColorImage::new(size, pixels), full, meta })
}

/// None if there is nothing to convert.
fn to_srgb(rgba: &[u8], icc: &[u8], width: usize) -> Option<Vec<u8>> {
    let contains = |name: &[u8]| memmem::find(icc, name).is_some();
    if contains(b"sRGB") || contains(b"s\0R\0G\0B") {
        return None;
    }
    let profile = moxcms::ColorProfile::new_from_slice(icc).ok()?;
    if profile.color_space != moxcms::DataColorSpace::Rgb {
        return None;
    }
    let layout = moxcms::Layout::Rgba;
    let srgb = moxcms::ColorProfile::new_srgb();
    let transform = profile.create_transform_8bit(layout, &srgb, layout, Default::default()).ok()?;
    let mut out = vec![0; rgba.len()];
    let block = width * 4 * 64;
    out.par_chunks_mut(block)
        .zip(rgba.par_chunks(block))
        .try_for_each(|(dst, src)| transform.transform(src, dst))
        .ok()?;
    Some(out)
}

fn upright(r: &Raster, orientation: u32) -> ([usize; 2], Vec<Color32>) {
    let (w, h) = (r.w, r.h);
    let src: &[Color32] = bytemuck::cast_slice(&r.rgba);
    if !(2..=8).contains(&orientation) {
        return ([w, h], src.to_vec());
    }
    // Where the pixel at (x, y) of the upright picture comes from.
    let from = |x: usize, y: usize| match orientation {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        _ => (w - 1 - y, x),
    };
    let [dw, dh] = if orientation >= 5 { [h, w] } else { [w, h] };
    let mut dst = vec![Color32::BLACK; dw * dh];
    dst.par_chunks_mut(dw).enumerate().for_each(|(y, row)| {
        for (x, pixel) in row.iter_mut().enumerate() {
            let (sx, sy) = from(x, y);
            *pixel = src[sy * w + sx];
        }
    });
    ([dw, dh], dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_orientations() {
        // 3 x 2, the red channel numbers the pixels: 0 1 2 / 3 4 5
        let rgba = (0..6).flat_map(|i| [i, 0, 0, 255]).collect();
        let raster = Raster { w: 3, h: 2, rgba, full: [3, 2], icc: None };
        let expected: [(u32, [usize; 2], [u8; 6]); 8] = [
            (1, [3, 2], [0, 1, 2, 3, 4, 5]),
            (2, [3, 2], [2, 1, 0, 5, 4, 3]),
            (3, [3, 2], [5, 4, 3, 2, 1, 0]),
            (4, [3, 2], [3, 4, 5, 0, 1, 2]),
            (5, [2, 3], [0, 3, 1, 4, 2, 5]),
            (6, [2, 3], [3, 0, 4, 1, 5, 2]),
            (7, [2, 3], [5, 2, 4, 1, 3, 0]),
            (8, [2, 3], [2, 5, 1, 4, 0, 3]),
        ];
        for (orientation, size, want) in expected {
            let (s, p) = upright(&raster, orientation);
            let got: Vec<u8> = p.iter().map(|c| c.r()).collect();
            assert_eq!((s, &got[..]), (size, &want[..]), "orientation {orientation}");
        }
    }

    #[test]
    fn fitting() {
        assert_eq!(fit([6000, 4000], [2880, 1800]), [2700, 1800]);
        assert_eq!(fit([100, 50], [2880, 1800]), [100, 50]);
        assert_eq!(fit([10000, 1], [100, 100]), [100, 1]);
    }

    fn picture_rgba(picture: &image::RgbImage) -> image::RgbaImage {
        DynamicImage::from(picture.clone()).into_rgba8()
    }

    #[test]
    fn plain_formats_and_damaged_files() {
        let dir = std::env::temp_dir().join(format!("mostrazo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let picture = image::RgbImage::from_fn(640, 400, |x, _| {
            if x < 320 { image::Rgb([200, 30, 30]) } else { image::Rgb([30, 30, 200]) }
        });
        for ext in ["jpg", "png", "bmp", "tiff"] {
            let file = dir.join(format!("a.{ext}"));
            picture.save(&file).unwrap();
            assert!(is_supported(&file));
            if ext == "tiff" {
                // Both ways of reading a TIFF have to agree.
                let data = std::fs::read(&file).unwrap();
                assert!(tiff(&data).unwrap().rgba == *picture_rgba(&picture), "tiff");
            }
            for (view, size) in [([64, 64], [64, 40]), ([2000, 2000], [640, 400])] {
                let d = decode(&file, view).unwrap();
                assert_eq!((d.image.resolution(), d.full), (size, [640, 400]), "{ext}");
                let left = d.image.pixels()[size[0] * (size[1] / 2) + 5];
                assert!(left.r() > 190 && left.b() < 45, "{ext}: {left:?}");
            }
        }
        // Transparent pixels end up see-through (black background), opaque ones unchanged.
        let file = dir.join("alpha.png");
        let alpha = |x, _| image::Rgba([255, 255, 255, if x < 2 { 0 } else { 255 }]);
        image::RgbaImage::from_fn(4, 4, alpha).save(&file).unwrap();
        let d = decode(&file, [100, 100]).unwrap();
        assert_eq!(d.image.pixels()[0], Color32::TRANSPARENT);
        assert_eq!(d.image.pixels()[3], Color32::WHITE);

        for (name, bytes) in [("a.jpg", &b"\xFF\xD8\xFFnonsense"[..]), ("b.nef", b""), ("c.rw2", b"IIU\0xx")]
        {
            std::fs::write(dir.join(name), bytes).unwrap();
            assert!(decode_safely(&dir.join(name), [100, 100]).is_err(), "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
