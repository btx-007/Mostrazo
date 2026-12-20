//! Photoshop documents, as PhotoCraft saves them (.psd, and .psb for very large ones).
//!
//! Behind all its layers such a file holds the finished picture once more. Only that is read, and
//! when a small view is enough, only some of its rows. The file is deliberately not memory-mapped:
//! that could get in the way of PhotoCraft saving it at the same moment.

use crate::{
    decode::{Raster, fit, jpeg},
    meta::Meta,
};
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

struct Document {
    large: bool, // .psb
    channels: usize,
    w: usize,
    h: usize,
    depth: u16,
    mode: u16,
    icc: Option<Vec<u8>>,
    meta: Meta,
    /// Small preview, a JPEG.
    preview: Option<Vec<u8>>,
    /// The finished picture was left out when saving.
    no_picture: bool,
    /// The first channel after the colours says how opaque the picture is.
    transparent: bool,
    /// Where the finished picture starts.
    picture: u64,
}

pub(crate) fn read(path: &Path, view: [u32; 2]) -> Result<(Raster, Meta)> {
    let mut file = File::open(path)?;
    let doc = document(&mut file)?;
    let raster = match picture(path, &mut file, &doc, view) {
        Ok(raster) => raster,
        Err(error) => {
            let small = doc.preview.as_ref().and_then(|data| jpeg(data, view).ok());
            let mut raster = small.ok_or(error)?;
            raster.full = [doc.w, doc.h];
            raster
        }
    };
    Ok((raster, doc.meta))
}

fn bytes<const N: usize>(file: &mut File) -> Result<[u8; N]> {
    let mut b = [0; N];
    file.read_exact(&mut b)?;
    Ok(b)
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A length, which takes twice the space in some places of large documents.
fn length(file: &mut File, wide: bool) -> Result<u64> {
    Ok(if wide { u64::from_be_bytes(bytes(file)?) } else { u32::from_be_bytes(bytes(file)?).into() })
}

fn document(file: &mut File) -> Result<Document> {
    let size = file.metadata()?.len();
    let head: [u8; 26] = bytes(file)?;
    let version = u16_at(&head, 4).unwrap_or(0);
    ensure!(head.starts_with(b"8BPS") && matches!(version, 1 | 2), "not a Photoshop document");
    let large = version == 2;
    let field = |at| u16_at(&head, at).unwrap_or(0);
    let side = |at| u32_at(&head, at).unwrap_or(0) as usize;
    let mut doc = Document {
        large,
        channels: field(12).into(),
        w: side(18),
        h: side(14),
        depth: field(22),
        mode: field(24),
        icc: None,
        meta: Meta::default(),
        preview: None,
        no_picture: false,
        transparent: false,
        picture: 0,
    };
    ensure!((1..=300_000).contains(&doc.w) && (1..=300_000).contains(&doc.h), "impossible image size");

    let palette = length(file, false)?;
    file.seek(SeekFrom::Current(palette as i64))?;

    let len = length(file, false)?;
    ensure!(len <= size, "damaged file");
    let mut resources = vec![0; len as usize];
    file.read_exact(&mut resources)?;
    for (id, data) in Resources(&resources) {
        match id {
            1036 => doc.preview = data.get(28..).map(<[u8]>::to_vec),
            1039 => doc.icc = Some(data.to_vec()),
            1057 => doc.no_picture = data.get(4) == Some(&0),
            1058 => doc.meta = Meta::from_exif_block(data).unwrap_or_default(),
            _ => {}
        }
    }
    // The pixels are stored the way the editor showed them, whatever the camera noted down.
    doc.meta.orientation = 0;

    let layers = length(file, large)?;
    let start = file.stream_position()?;
    doc.picture = start.checked_add(layers).filter(|p| *p < size).context("the file is incomplete")?;
    doc.transparent = layers > 0 && transparent(file, large, doc.picture).unwrap_or(false);
    Ok(doc)
}

/// Goes through the "image resources": numbered blocks with everything that is not pixels.
struct Resources<'a>(&'a [u8]);

impl<'a> Iterator for Resources<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let b = self.0;
        let id = u16_at(b, 4)?;
        let name = *b.get(6)? as usize + 1;
        let at = 6 + name + name % 2;
        let len = u32_at(b, at)? as usize;
        let data = b.get(at + 4..)?.get(..len)?;
        self.0 = b.get(at + 4 + len + len % 2..).unwrap_or_default();
        Some((id, data))
    }
}

/// A negative number of layers means that the finished picture comes with its transparency.
fn transparent(file: &mut File, large: bool, end: u64) -> Result<bool> {
    if length(file, large)? > 0 {
        return Ok(i16::from_be_bytes(bytes(file)?) < 0);
    }
    // 16-bit documents keep their layers in one of the blocks after an otherwise empty section.
    let mask = length(file, false)?;
    file.seek(SeekFrom::Current(mask as i64))?;
    while file.stream_position()? + 12 < end {
        let [_, _, _, _, key @ ..]: [u8; 8] = bytes(file)?;
        let wide = large
            && matches!(
                &key,
                b"LMsk"
                    | b"Lr16"
                    | b"Lr32"
                    | b"Layr"
                    | b"Mt16"
                    | b"Mt32"
                    | b"Mtrn"
                    | b"Alph"
                    | b"FMsk"
                    | b"lnk2"
                    | b"FEid"
                    | b"FXid"
                    | b"PxSD"
            );
        let len = length(file, wide)?;
        match &key {
            b"Mt16" | b"Mtrn" => return Ok(true),
            b"Lr16" | b"Layr" if len >= 2 => return Ok(i16::from_be_bytes(bytes(file)?) < 0),
            _ => file.seek(SeekFrom::Current(len.next_multiple_of(4) as i64))?,
        };
    }
    Ok(false)
}

/// Averaging this many rows is enough for a thumbnail.
const ROWS: usize = 4;

/// Reads the finished picture, reduced to 1/2, 1/3, 1/4 ... of its size if `view` allows.
fn picture(path: &Path, file: &mut File, doc: &Document, view: [u32; 2]) -> Result<Raster> {
    let &Document { w, h, channels, large, .. } = doc;
    ensure!(!doc.no_picture, "saved without a finished picture (Photoshop: \"Maximize Compatibility\")");
    let colours = match doc.mode {
        1 | 8 => 1, // grey, duotone
        3 => 3,
        4 => bail!("CMYK documents are not supported"),
        _ => bail!("this colour mode is not supported"),
    };
    let sample = match doc.depth {
        8 => 1,
        16 => 2,
        depth => bail!("{depth} bits per channel are not supported"),
    };
    ensure!(channels >= colours, "damaged file");
    let used = colours + (doc.transparent && channels > colours) as usize;
    let row_len = w * sample;

    // Where the rows of each channel start, one channel after the other, and where the last one ends.
    file.seek(SeekFrom::Start(doc.picture))?;
    let packed = match u16::from_be_bytes(bytes(file)?) {
        0 => false,
        1 => true,
        _ => bail!("unusual compression"),
    };
    let rows = channels * h;
    let mut at = doc.picture + 2;
    let mut starts = Vec::new();
    let size = file.metadata()?.len();
    if packed {
        let width = if large { 4 } else { 2 };
        ensure!(at + (rows * width) as u64 <= size, "the file is incomplete");
        let mut table = vec![0; rows * width];
        file.read_exact(&mut table)?;
        at += table.len() as u64;
        starts.reserve(rows + 1);
        starts.push(at);
        for len in table.chunks_exact(width) {
            at += len.iter().fold(0, |n, b| n << 8 | *b as u64);
            starts.push(at);
        }
    } else {
        at += (rows * row_len) as u64;
    }
    ensure!(at <= size, "the file is incomplete");
    let start = |row: usize| if packed { starts[row] } else { doc.picture + 2 + (row * row_len) as u64 };

    let [fit_w, fit_h] = fit([w, h], view);
    let n = (w / fit_w).min(h / fit_h).max(1);
    let (out_w, out_h) = (w / n, h / n);
    let (first, count) = (n.saturating_sub(ROWS) / 2, n.min(ROWS));

    struct Job {
        file: File,
        data: Vec<u8>,
        row: Vec<u8>,
        sums: Vec<u32>,
    }
    let open = || {
        let file = File::open(path)?;
        anyhow::Ok(Job { file, data: Vec::new(), row: vec![0; row_len], sums: vec![0; out_w] })
    };
    let total = (count * n) as u32;
    let mut rgba = vec![255; out_w * out_h * 4];
    // Several rows at a time, because every job opens the file once.
    let lines = out_h.div_ceil(rayon::current_num_threads() * 4).max(1);
    rgba.par_chunks_mut(lines * out_w * 4).enumerate().try_for_each(|(block, out)| {
        let mut job = open()?;
        for channel in 0..used {
            for (line, out) in out.chunks_exact_mut(out_w * 4).enumerate() {
                let top = channel * h + (block * lines + line) * n + first;
                job.data.resize((start(top + count) - start(top)) as usize, 0);
                job.file.seek(SeekFrom::Start(start(top)))?;
                job.file.read_exact(&mut job.data)?;
                job.sums.fill(0);
                for r in top..top + count {
                    let data =
                        &job.data[(start(r) - start(top)) as usize..(start(r + 1) - start(top)) as usize];
                    let row = if packed {
                        unpack(data, &mut job.row);
                        &job.row[..]
                    } else {
                        data
                    };
                    // Of 16 bits, the upper 8 come first.
                    for (sum, group) in job.sums.iter_mut().zip(row.chunks_exact(n * sample)) {
                        *sum += group.iter().step_by(sample).map(|v| *v as u32).sum::<u32>();
                    }
                }
                let values = job.sums.iter().map(|sum| ((sum + total / 2) / total) as u8);
                for (pixel, value) in out.chunks_exact_mut(4).zip(values) {
                    if channel == colours {
                        // The picture is stored on white: take that white away again.
                        pixel[3] = value;
                        for c in &mut pixel[..3] {
                            *c = c.saturating_sub(255 - value);
                        }
                    } else if colours == 1 {
                        pixel[..3].fill(value);
                    } else {
                        pixel[channel] = value;
                    }
                }
            }
        }
        anyhow::Ok(())
    })?;
    Ok(Raster { w: out_w, h: out_h, rgba, full: [w, h], icc: doc.icc.clone() })
}

/// PackBits: runs of equal bytes are stored once. Whatever is missing in a damaged row stays black.
fn unpack(mut data: &[u8], row: &mut [u8]) {
    let mut at = 0;
    while let Some((&control, rest)) = data.split_first() {
        data = rest;
        let left = row.len() - at;
        let len = match control {
            0..=127 => {
                let len = (control as usize + 1).min(left).min(data.len());
                row[at..at + len].copy_from_slice(&data[..len]);
                data = &data[len..];
                len
            }
            128 => 0,
            _ => {
                let Some((&value, rest)) = data.split_first() else { break };
                data = rest;
                let len = (257 - control as usize).min(left);
                row[at..at + len].fill(value);
                len
            }
        };
        at += len;
        if at == row.len() {
            return;
        }
    }
    row[at..].fill(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{decode, decode_safely, is_supported};
    use egui::Color32;

    const W: usize = 60;
    const H: usize = 40;

    #[derive(Clone, Copy, Debug)]
    struct Kind {
        large: bool,
        depth: u16,
        packed: bool,
        mode: u16,
        alpha: bool,
        merged: bool,
    }

    /// Left half 200, 30, 30 and opaque; right half 30, 30, 200 and, if wanted, transparent.
    fn document(k: Kind) -> Vec<u8> {
        let colours = if k.mode == 1 { 1 } else { 3 };
        let channels = colours + k.alpha as usize;
        let mut f = b"8BPS".to_vec();
        let wide = |f: &mut Vec<u8>, n: usize| {
            if k.large { f.extend((n as u64).to_be_bytes()) } else { f.extend((n as u32).to_be_bytes()) }
        };
        f.extend([0, 1 + k.large as u8, 0, 0, 0, 0, 0, 0, 0, channels as u8]);
        f.extend((H as u32).to_be_bytes());
        f.extend((W as u32).to_be_bytes());
        f.extend(k.depth.to_be_bytes());
        f.extend(k.mode.to_be_bytes());
        f.extend([0; 4]);
        // One resource with a name of odd length, then the version information.
        let mut r = b"8BIM\x03\xED\x02ab\0\0\0\0\x03xyz\0".to_vec();
        r.extend(b"8BIM\x04\x21\0\0\0\0\0\x05\0\0\0\x01");
        r.extend([k.merged as u8, 0]);
        f.extend((r.len() as u32).to_be_bytes());
        f.extend(r);
        // Layers: only their number matters here.
        let count = (if k.alpha { -1i16 } else { 1 }).to_be_bytes();
        let mut layers = Vec::new();
        if k.depth == 16 {
            wide(&mut layers, 0);
            layers.extend([0; 4]);
            layers.extend(b"8BIMabcd\0\0\0\x03xyz\0");
            layers.extend(b"8BIMLr16");
            wide(&mut layers, 4);
        } else {
            wide(&mut layers, 4);
        }
        layers.extend(count);
        layers.extend([0; 2]);
        wide(&mut f, layers.len());
        f.extend(layers);

        f.extend([0, k.packed as u8]);
        let half = W / 2 * k.depth as usize / 8;
        let mut pixels = Vec::new();
        for channel in 0..channels {
            let (left, right) = match channel {
                c if c == colours => (255, 0),
                0 => (200, if k.alpha { 255 } else { 30 }),
                1 => (30, if k.alpha { 255 } else { 30 }),
                _ => (30, if k.alpha { 255 } else { 200 }),
            };
            for _ in 0..H {
                let start = pixels.len();
                if k.packed {
                    pixels.extend([(257 - half) as u8, left, 128, half as u8 - 1]);
                } else {
                    pixels.extend(vec![left; half]);
                }
                pixels.extend(vec![right; half]);
                if k.packed {
                    let len = pixels.len() - start;
                    if k.large {
                        f.extend((len as u32).to_be_bytes())
                    } else {
                        f.extend((len as u16).to_be_bytes())
                    }
                }
            }
        }
        f.extend(pixels);
        f
    }

    #[test]
    fn documents() {
        let dir = std::env::temp_dir().join(format!("mostrazo-psd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.psd");
        assert!(is_supported(&file) && is_supported(Path::new("b.PSB")));
        let plain = Kind { large: false, depth: 8, packed: true, mode: 3, alpha: false, merged: true };
        for bits in 0..32 {
            let on = |bit| bits >> bit & 1 == 1;
            let k = Kind {
                large: on(0),
                depth: if on(1) { 16 } else { 8 },
                packed: on(2),
                mode: if on(3) { 1 } else { 3 },
                alpha: on(4),
                merged: true,
            };
            std::fs::write(&file, document(k)).unwrap();
            for (view, size) in [([500, 500], [60, 40]), ([30, 30], [30, 20]), ([6, 6], [6, 4])] {
                let d = decode(&file, view).unwrap();
                assert_eq!((d.image.resolution(), d.full), (size, [W, H]), "{k:?}");
                let left = if k.mode == 1 { Color32::from_gray(200) } else { Color32::from_rgb(200, 30, 30) };
                let right = match (k.alpha, k.mode) {
                    (true, _) => Color32::TRANSPARENT,
                    (_, 1) => Color32::from_gray(30),
                    _ => Color32::from_rgb(30, 30, 200),
                };
                // Both ends of the last row
                let row = &d.image.pixels()[size[0] * (size[1] - 1)..];
                assert_eq!((row[0], row[size[0] - 1]), (left, right), "{k:?} {view:?}");
            }
        }
        // Broken files and those without a picture give a message.
        std::fs::write(&file, document(Kind { merged: false, ..plain })).unwrap();
        let message = decode_safely(&file, [99, 99]).err().unwrap();
        assert!(message.contains("finished picture"), "{message}");
        let good = document(plain);
        for len in (0..good.len()).step_by(41) {
            std::fs::write(&file, &good[..len]).unwrap();
            assert!(decode_safely(&file, [99, 99]).is_err(), "{len} bytes");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damaged_rows() {
        let mut row = [9; 6];
        unpack(&[1, 7, 8, 254, 5], &mut row);
        assert_eq!(row, [7, 8, 5, 5, 5, 0]);
        unpack(&[127, 1, 2], &mut row);
        assert_eq!(row, [1, 2, 0, 0, 0, 0]);
        unpack(&[129, 3], &mut row);
        assert_eq!(row, [3; 6]);
    }
}
