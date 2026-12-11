//! Prints 3x4 region means of every profile for one sample (JSON), used to
//! compare the CPU pipeline with the GPU shader harness.
//!
//! `cargo run -p dazz-core --example region_means --release -- sample5.jpg`

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dazz_core::{render, RenderOptions, Textures, PROFILES};
use image::RgbaImage;

struct Files {
    root: PathBuf,
    cache: std::cell::RefCell<HashMap<String, Option<Arc<RgbaImage>>>>,
}

impl Textures for Files {
    fn rgba(&self, name: &str) -> Option<Arc<RgbaImage>> {
        if let Some(hit) = self.cache.borrow().get(name) {
            return hit.clone();
        }
        let loaded = image::open(self.root.join(name)).ok().map(|i| Arc::new(i.to_rgba8()));
        self.cache.borrow_mut().insert(name.to_owned(), loaded.clone());
        loaded
    }
}

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let assets = manifest.join("../dazzcam/assets");
    let sample = std::env::args().nth(1).unwrap_or_else(|| "sample5.jpg".into());
    let src = image::open(assets.join("samples").join(sample)).unwrap().to_rgba8();
    let tex = Files { root: assets.join("tex"), cache: Default::default() };
    let mut out = Vec::new();
    for p in PROFILES {
        let mut p = *p;
        p.grade.frame = None;
        p.grade.mask = None;
        let img = render(&src, &p, &tex, RenderOptions { max_side: 320, aspect: 0.75, seed: 3 });
        let (w, h) = img.dimensions();
        let mut cells = Vec::new();
        for gy in 0..4 {
            for gx in 0..3 {
                let mut s = [0f64; 3];
                let mut n = 0.0;
                for y in gy * h / 4..(gy + 1) * h / 4 {
                    for x in gx * w / 3..(gx + 1) * w / 3 {
                        let q = img.get_pixel(x, y);
                        for i in 0..3 { s[i] += q[i] as f64; }
                        n += 1.0;
                    }
                }
                cells.push(format!("[{:.1},{:.1},{:.1}]", s[0] / n, s[1] / n, s[2] / n));
            }
        }
        out.push(format!("\"{}\":[{}]", p.key, cells.join(",")));
    }
    println!("{{{}}}", out.join(","));
}
