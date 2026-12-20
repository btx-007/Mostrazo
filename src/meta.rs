//! The EXIF summary shown above the image, plus the orientation needed to display it upright.

use exif::{In, Reader, Tag, Value};
use std::io::Cursor;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    /// EXIF orientation, 1 to 8. 0 means unknown.
    pub orientation: u32,
    pub camera: String,
    pub lens: String,
    /// Focal length, aperture, shutter speed, ISO, exposure correction: whatever is present.
    pub exposure: Vec<String>,
    pub date: String,
}

impl Meta {
    /// Reads EXIF from a JPEG, TIFF, PNG or TIFF-based raw file.
    pub fn from_file_bytes(data: &[u8]) -> Option<Self> {
        let exif = Reader::new().read_from_container(&mut Cursor::new(data)).ok()?;
        Some(Self::from_exif(&exif))
    }

    /// Reads EXIF that was cut out of its file, as in Photoshop documents.
    pub fn from_exif_block(data: &[u8]) -> Option<Self> {
        let data = data.strip_prefix(b"Exif\0\0").unwrap_or(data);
        Some(Self::from_exif(&Reader::new().read_raw(data.to_vec()).ok()?))
    }

    fn from_exif(exif: &exif::Exif) -> Self {
        let value = |tag| exif.get_field(tag, In::PRIMARY).map(|f| &f.value);
        let text = |tag| match value(tag) {
            Some(Value::Ascii(v)) => {
                let s = v.iter().map(|s| String::from_utf8_lossy(s)).collect::<Vec<_>>().join(" ");
                s.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_owned()
            }
            _ => String::new(),
        };
        let number = |tag| match value(tag)? {
            Value::Rational(v) => v.first().map(|r| r.to_f64()),
            Value::SRational(v) => v.first().map(|r| r.to_f64()),
            v => v.get_uint(0).map(f64::from),
        };

        let mut lens = text(Tag::LensModel);
        if lens.is_empty()
            && let Some(Value::Rational(v)) = value(Tag::LensSpecification)
        {
            lens = lens_spec(&v.iter().map(|r| r.to_f64()).collect::<Vec<_>>());
        }
        let date = [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime]
            .into_iter()
            .map(text)
            .find(|d| !d.is_empty());
        Self {
            orientation: number(Tag::Orientation).unwrap_or(0.0) as u32,
            camera: camera(&text(Tag::Make), &text(Tag::Model)),
            lens,
            exposure: exposure(
                number(Tag::FocalLength),
                number(Tag::FNumber),
                number(Tag::ExposureTime),
                number(Tag::PhotographicSensitivity),
                number(Tag::ExposureBiasValue),
            ),
            date: date.map(|d| nice_date(&d)).unwrap_or_default(),
        }
    }

    /// For raw formats whose container the EXIF reader does not know.
    pub fn from_rawler(md: &rawler::decoders::RawMetadata) -> Self {
        let e = &md.exif;
        let lens = md.lens.as_ref().map(|l| l.lens_name.clone()).or(e.lens_model.clone());
        let date = e.date_time_original.as_ref().or(e.create_date.as_ref());
        Self {
            orientation: e.orientation.unwrap_or(0).into(),
            camera: camera(&md.make, &md.model),
            lens: lens.unwrap_or_default(),
            exposure: exposure(
                e.focal_length.as_ref().map(|r| r.n as f64 / r.d as f64),
                e.fnumber.as_ref().map(|r| r.n as f64 / r.d as f64),
                e.exposure_time.as_ref().map(|r| r.n as f64 / r.d as f64),
                e.iso_speed_ratings.map(f64::from),
                e.exposure_bias.as_ref().map(|r| r.n as f64 / r.d as f64),
            ),
            date: date.map(|d| nice_date(d)).unwrap_or_default(),
        }
    }
}

/// "NIKON CORPORATION" + "NIKON D750" -> "NIKON D750"
fn camera(make: &str, model: &str) -> String {
    let brand = make.split_whitespace().next().unwrap_or("");
    if model.to_lowercase().starts_with(&brand.to_lowercase()) {
        model.to_owned()
    } else {
        format!("{brand} {model}").trim().to_owned()
    }
}

fn lens_spec(v: &[f64]) -> String {
    let &[a, b, wide, tele] = v else { return String::new() };
    if !(a > 0.0 && b > 0.0) {
        return String::new();
    }
    let range = |a: f64, b: f64| {
        if a == b { short(a) } else { format!("{}-{}", short(a), short(b)) }
    };
    let mut s = format!("{} mm", range(a, b));
    if wide > 0.0 && tele > 0.0 {
        s += &format!(" f/{}", range(wide, tele));
    }
    s
}

fn exposure(
    focal: Option<f64>,
    aperture: Option<f64>,
    time: Option<f64>,
    iso: Option<f64>,
    bias: Option<f64>,
) -> Vec<String> {
    let positive = |v: Option<f64>| v.filter(|v| v.is_finite() && *v > 0.0);
    let mut out = Vec::new();
    out.extend(positive(focal).map(|v| format!("{} mm", short(v))));
    out.extend(positive(aperture).map(|v| format!("f/{}", short(v))));
    out.extend(
        positive(time)
            .map(|t| if t < 0.3 { format!("1/{} s", (1.0 / t).round()) } else { format!("{} s", short(t)) }),
    );
    out.extend(positive(iso).map(|v| format!("ISO {v}")));
    out.extend(bias.filter(|b| b.is_finite() && b.abs() > 0.05).map(|b| format!("{b:+.1} EV")));
    out
}

/// At most one decimal, none if it is zero.
fn short(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

/// "2024:05:17 18:03:22" -> "2024-05-17 18:03"
fn nice_date(d: &str) -> String {
    match (d.get(..10), d.get(10..16)) {
        (Some(day), Some(time)) if !day.starts_with("0000") => day.replace(':', "-") + time,
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(camera("NIKON CORPORATION", "NIKON D750"), "NIKON D750");
        assert_eq!(camera("Panasonic", "DC-G9"), "Panasonic DC-G9");
        assert_eq!(
            exposure(Some(50.0), Some(2.8), Some(0.004), Some(200.0), Some(-0.666)),
            ["50 mm", "f/2.8", "1/250 s", "ISO 200", "-0.7 EV"]
        );
        assert_eq!(exposure(Some(0.0), None, Some(2.5), Some(f64::INFINITY), Some(0.0)), ["2.5 s"]);
        assert_eq!(nice_date("2024:05:17 18:03:22"), "2024-05-17 18:03");
        assert_eq!(nice_date("garbage"), "");
        assert_eq!(lens_spec(&[24.0, 70.0, 2.8, 2.8]), "24-70 mm f/2.8");
    }
}
