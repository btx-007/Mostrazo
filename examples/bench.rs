//! Decoding times without the window:
//!     cargo run --release --example bench -- photo.jpg photo.nef

use mostrazo::decode::{ZOOM_VIEW, decode};
use std::{path::PathBuf, time::Instant};

fn main() {
    println!("{:>8} {:>8} {:>8}   [ms]", "thumb", "screen", "100 %");
    for file in std::env::args_os().skip(1).map(PathBuf::from) {
        let mut note = String::new();
        for view in [[420, 300], [2880, 1800], [ZOOM_VIEW, ZOOM_VIEW]] {
            let _ = decode(&file, view); // warm up
            let mut best = f64::MAX;
            for _ in 0..5 {
                let start = Instant::now();
                match decode(&file, view) {
                    Ok(d) => note = format!("{:?} {:?}", d.full, d.meta),
                    Err(e) => note = format!("{e:#}"),
                }
                best = best.min(start.elapsed().as_secs_f64() * 1000.0);
            }
            print!("{best:8.1} ");
        }
        println!("  {} {note}", file.file_name().unwrap_or_default().to_string_lossy());
    }
}
