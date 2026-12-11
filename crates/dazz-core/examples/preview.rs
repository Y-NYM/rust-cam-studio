//! Renders a contact sheet of looks from the real Dazz Cam sample photos.
//!
//! `cargo run -p dazz-core --example preview --release`

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use dazz_core::{render, RenderOptions, Textures, PROFILES};
use image::{imageops, RgbaImage};

struct Files {
    root: PathBuf,
    cache: std::cell::RefCell<HashMap<String, Option<Arc<RgbaImage>>>>,
}

impl Textures for Files {
    fn rgba(&self, name: &str) -> Option<Arc<RgbaImage>> {
        if let Some(hit) = self.cache.borrow().get(name) {
            return hit.clone();
        }
        let path = self.root.join(name);
        let loaded = image::open(path).ok().map(|i| Arc::new(i.to_rgba8()));
        self.cache.borrow_mut().insert(name.to_owned(), loaded.clone());
        loaded
    }
}

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let assets = manifest.join("../dazzcam/assets");
    let out = manifest.join("../../target/preview");
    std::fs::create_dir_all(&out).unwrap();

    let tex = Files { root: assets.join("tex"), cache: Default::default() };
    let picks = [
        "sample1.jpg",
        "sample2.jpg",
        "sample3.jpg",
        "sample4.jpg",
        "sample5.jpg",
        "sample6.jpg",
    ];
    let looks = [
        "dclassic", "dblack", "vhs", "nt16", "dslide", "135ne", "fisheye", "glow", "instc",
        "sclassic",
    ];

    for sample in picks {
        let path = assets.join("samples").join(sample);
        let Ok(src) = image::open(&path) else {
            eprintln!("missing {path:?}");
            continue;
        };
        let src = src.to_rgba8();
        let stem = sample.trim_end_matches(".jpg");
        for look in looks {
            let Some(profile) = PROFILES.iter().find(|p| p.key == look) else { continue };
            let started = Instant::now();
            let img = render(
                &src,
                profile,
                &tex,
                RenderOptions { max_side: 900, aspect: 3.0 / 4.0, seed: 7 },
            );
            let ms = started.elapsed().as_millis();
            let dst = out.join(format!("{stem}-{look}.jpg"));
            let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
            rgb.save(&dst).unwrap();
            println!("{dst:?} {}x{} {ms}ms", img.width(), img.height());
        }
    }

    // One contact sheet with the same photo through every profile.
    let sheet_sample = std::env::args().nth(1).unwrap_or_else(|| "sample5.jpg".into());
    let src = image::open(assets.join("samples").join(&sheet_sample)).unwrap().to_rgba8();
    let cell_w = 220u32;
    let cell_h = 293u32;
    let cols = 8u32;
    let rows = (PROFILES.len() as u32 + cols - 1) / cols;
    let mut sheet = RgbaImage::from_pixel(cols * cell_w, rows * cell_h, image::Rgba([0, 0, 0, 255]));
    for (i, p) in PROFILES.iter().enumerate() {
        let img = render(
            &src,
            p,
            &tex,
            RenderOptions { max_side: cell_w, aspect: 3.0 / 4.0, seed: 3 },
        );
        let x = (i as u32 % cols) * cell_w;
        let y = (i as u32 / cols) * cell_h;
        let fitted = imageops::resize(&img, cell_w, cell_h, imageops::FilterType::Triangle);
        imageops::replace(&mut sheet, &fitted, x as i64, y as i64);
    }
    let dst = out.join("contact-sheet.jpg");
    image::DynamicImage::ImageRgba8(sheet).to_rgb8().save(&dst).unwrap();
    println!("{dst:?}");
}
