//! Tiles every image in a folder into one sheet (alphabetical order).
//!
//! `cargo run -p dazz-core --example tile -- <dir> <out.jpg> [cell]`

use image::{imageops, RgbaImage};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&args[1]);
    let out = &args[2];
    let cell: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(160);
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("jpg" | "png"))).collect();
    files.sort();
    let cols = 8u32;
    let rows = (files.len() as u32).div_ceil(cols);
    let mut sheet = RgbaImage::from_pixel(cols * cell, rows * cell, image::Rgba([60, 60, 60, 255]));
    for (i, f) in files.iter().enumerate() {
        println!("{i:2}: {}", f.file_name().unwrap().to_string_lossy());
        let img = image::open(f).unwrap().to_rgba8();
        let fitted = imageops::resize(&img, cell - 4, cell - 4, imageops::FilterType::Triangle);
        imageops::overlay(&mut sheet, &fitted, ((i as u32 % cols) * cell + 2) as i64, ((i as u32 / cols) * cell + 2) as i64);
    }
    image::DynamicImage::ImageRgba8(sheet).to_rgb8().save(out).unwrap();
}
