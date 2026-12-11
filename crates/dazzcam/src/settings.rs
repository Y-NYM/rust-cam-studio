//! Pure UI/behaviour models shared by the camera screen and the Android bridge.
//!
//! Everything here is deliberately dependency-free so it can be unit-tested on
//! the desktop without an emulator. Values marked "approximate" are engineering
//! proposals derived from the reference video/PNGs, not recovered Dazz source.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

// --------------------------------------------------------------------- panels

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Panel {
    #[default]
    None,
    Ev,
    Focal,
    Wb,
    Timer,
    Menu,
}

// ---------------------------------------------------------------------- lenses

#[derive(Clone, Copy, Debug)]
pub struct LensInfo {
    /// 35 mm-equivalent focal length of the main (1x) camera.
    pub base_equiv: f32,
    pub min_zoom: f32,
    pub max_zoom: f32,
}

impl Default for LensInfo {
    fn default() -> Self {
        Self { base_equiv: 24.0, min_zoom: 1.0, max_zoom: 8.0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FocalOption {
    pub mm: u32,
    /// Digital zoom needed to reach this field of view.
    pub zoom: f32,
    pub available: bool,
    /// Badge printed under the circle in the reference (only some values have one).
    pub badge: Option<&'static str>,
}

/// The five values observed in the reference. Availability is device-dependent:
/// on a phone without an ultra-wide lens 13/24 mm are shown disabled instead of
/// faking a wider image.
pub const FOCAL_PRESETS: [u32; 5] = [13, 24, 35, 50, 120];

pub fn focal_options(info: LensInfo) -> Vec<FocalOption> {
    let base = info.base_equiv.max(1.0);
    let lo = info.min_zoom.min(1.0).max(0.1);
    let hi = info.max_zoom.max(lo);
    FOCAL_PRESETS
        .iter()
        .map(|&mm| {
            let zoom = mm as f32 / base;
            let available = zoom >= lo - 0.02 && zoom <= hi + 0.02;
            let badge = match mm {
                13 => Some("0.5x"),
                24 => Some("1x"),
                120 => Some("5x"),
                _ => None,
            };
            FocalOption { mm, zoom, available, badge }
        })
        .collect()
}

/// Inner Frame-mode crop as a fraction of the viewport.
///
/// Derived from the reference frames: 31 mm -> 0.76, 35 mm -> 0.69,
/// 40 mm -> 0.61, 43 mm -> 0.56. Those are all close to `24 / focal`.
/// This is an observed approximation, not a recovered formula.
pub fn frame_fraction(focal_mm: f32) -> f32 {
    (24.0 / focal_mm.max(1.0)).clamp(0.22, 0.92)
}

// ---------------------------------------------------------------- white balance

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WbPreset {
    #[default]
    Manual,
    Auto,
    Daylight,
    Tungsten,
}

pub const WB_TEMP_MIN: f32 = 2000.0;
pub const WB_TEMP_MAX: f32 = 10000.0;
pub const WB_TINT_MIN: f32 = -100.0;
pub const WB_TINT_MAX: f32 = 100.0;

/// Map the two observed WB axes onto the approximate grade fields.
/// Low Kelvin cools the picture (as seen at 2200 K in the video), high Kelvin
/// warms it. Positive tint pushes magenta. Approximate, documented limitation:
/// the original manual AWB kernel is not recovered.
pub fn wb_to_grade(temp_k: f32, tint: f32) -> (f32, f32) {
    let t = ((temp_k - 5500.0) / 4500.0 * 0.85).clamp(-0.9, 0.9);
    let g = (tint / 100.0 * 0.5).clamp(-0.5, 0.5);
    (t, g)
}

pub fn wb_marker_uv(temp_k: f32, tint: f32) -> (f32, f32) {
    let u = ((temp_k - WB_TEMP_MIN) / (WB_TEMP_MAX - WB_TEMP_MIN)).clamp(0.0, 1.0);
    let v = (0.5 - tint / 200.0).clamp(0.0, 1.0);
    (u, v)
}

pub fn wb_from_uv(u: f32, v: f32) -> (f32, f32) {
    let u = u.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let temp = WB_TEMP_MIN + u * (WB_TEMP_MAX - WB_TEMP_MIN);
    let tint = (0.5 - v) * 200.0;
    (temp, tint)
}

pub fn wb_preset_values(preset: WbPreset) -> Option<(f32, f32)> {
    match preset {
        WbPreset::Auto => Some((5500.0, 0.0)),
        WbPreset::Daylight => Some((5500.0, 0.0)),
        WbPreset::Tungsten => Some((3200.0, 0.0)),
        WbPreset::Manual => None,
    }
}

// ------------------------------------------------------------------------ EV

// ------------------------------------------------------------- camera grouping

pub fn is_video_camera(key: &str) -> bool {
    matches!(
        key,
        "v8mm" | "v16mm" | "voriginal" | "vinstss" | "dam" | "vclassic" | "vhs" | "vfuns" | "dcr" | "kino"
    )
}

pub fn camera_group(key: &str) -> &'static str {
    match key {
        k if is_video_camera(k) => "VIDEO",
        "instc" | "instsq" | "instsqc" | "paf" => "INST COLLECTION",
        "ndfilter" | "fisheyew" | "fisheyef" | "flashc" | "prism" | "stars" => "ACCESSORY",
        _ => "DIGITAL",
    }
}

pub fn legacy_keys() -> [&'static str; 6] {
    ["dexp", "nt16", "vinstss", "puli", "kv88", "135sr"]
}

/// Names in the casing used by the reference UI (profiles themselves store
/// upper-case display names).
pub fn display_name(key: &str) -> &'static str {
    match key {
        "original" => "Original",
        "dclassic" => "D Classic",
        "dblack" => "D Black",
        "d3d" => "D3D",
        "dhalf" => "D Half",
        "dfuns" => "D Funs",
        "ir" => "IR",
        "classicu" => "Classic U",
        "hoga" => "HOGA",
        "dqs" => "D QS",
        "s67" => "S 67",
        "collage" => "Collage",
        "slidep" => "Slide P",
        "golf" => "Golf",
        "ccdr" => "CCD R",
        "cpm35" => "CPM35",
        "135sr" => "135 SR",
        "srx" => "SRX",
        "grdr" => "GRD R",
        "puli" => "Puli",
        "kv88" => "KV88",
        "kv80" => "KV80 R",
        "fxn" => "FXN R",
        "fqs" => "FQS",
        "dam" => "DAM",
        "vclassic" => "V Classic",
        "v16mm" => "16mm",
        "v8mm" => "8mm",
        "vhs" => "VHS",
        "vfuns" => "V Funs",
        "dcr" => "DCR",
        "kino" => "Kino",
        "glow" => "Glow",
        "voriginal" => "Original V",
        "submit" => "Submit",
        "paf" => "PAF R",
        "ofm" => "OFM",
        "nt16" => "NT16",
        "instc" => "Inst C",
        "instsq" => "Inst SQ",
        "instsqc" => "Inst SQC",
        "vinstss" => "Inst SS",
        "dexp" => "D Exp",
        "135ne" => "135 NE",
        "dslide" => "D Slide",
        "sclassic" => "S Classic",
        "ndfilter" => "ND Filter",
        "fisheye" => "Fisheye",
        "fisheyew" => "Fisheye W",
        "fisheyef" => "Fisheye F",
        "prism" => "Prism",
        "flashc" => "Flash C",
        "stars" => "Star",
        _ => "Camera",
    }
}

/// True when the trailing `R` is printed blue/violet in the reference.
pub fn blue_r(key: &str) -> bool {
    matches!(key, "ccdr" | "kv80" | "grdr" | "fxn" | "paf")
}

pub fn default_aspect(key: &str, video_mode: bool) -> f32 {
    if matches!(key, "instsq" | "instsqc") {
        1.0
    } else if video_mode || is_video_camera(key) {
        16.0 / 9.0
    } else {
        3.0 / 4.0
    }
}

// ------------------------------------------------------- per-camera options

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CameraOptions {
    pub color: usize,
    pub frame: usize,
    pub perforations: usize,
    pub jitter: usize,
    pub halation: usize,
}

impl CameraOptions {
    pub fn to_line(self) -> String {
        format!(
            "{},{},{},{},{}",
            self.color, self.frame, self.perforations, self.jitter, self.halation
        )
    }
    pub fn from_line(line: &str) -> Self {
        let mut values = [0usize; 5];
        for (slot, part) in values.iter_mut().zip(line.split(',')) {
            *slot = part.trim().parse().unwrap_or(0);
        }
        Self {
            color: values[0],
            frame: values[1],
            perforations: values[2],
            jitter: values[3],
            halation: values[4],
        }
    }
}

pub struct OptionSet {
    pub title: &'static str,
    pub choices: &'static [&'static str],
    /// Which `CameraOptions` field this set writes to.
    pub slot: usize,
}

const KV88_OPTIONS: &[OptionSet] = &[
    OptionSet { title: "Color Profile", choices: &["None", "KG200"], slot: 0 },
    OptionSet { title: "Frame", choices: &["None", "Frame"], slot: 1 },
    OptionSet { title: "Perforations", choices: &["None", "Perforations"], slot: 2 },
    OptionSet { title: "Jitter", choices: &["None", "Jitter"], slot: 3 },
    OptionSet { title: "Halation", choices: &["None", "Halation"], slot: 4 },
];

/// Only KV88's option groups are visible in the reference. Other cameras return
/// an empty slice instead of inheriting invented options.
pub fn option_sets(key: &str) -> &'static [OptionSet] {
    match key {
        "kv88" => KV88_OPTIONS,
        _ => &[],
    }
}

// ------------------------------------------------------------- double exposure

/// Explicit fallback: the original blend is not recovered, so both layers are
/// averaged at 50 % after their own grade. Documented in the UI/report.
pub fn blend_layers(a: &image::RgbaImage, b: &image::RgbaImage) -> image::RgbaImage {
    use image::Rgba;
    let (w,h)=a.dimensions();
    if w==0 || h==0 || b.width()==0 || b.height()==0 {return image::RgbaImage::new(0,0);}
    let b=image::DynamicImage::ImageRgba8(b.clone())
        .resize_to_fill(w,h,image::imageops::FilterType::Triangle).to_rgba8();
    let mut out = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let pa = a.get_pixel(x.min(a.width() - 1), y.min(a.height() - 1));
            let pb = b.get_pixel(x.min(b.width() - 1), y.min(b.height() - 1));
            out.put_pixel(
                x,
                y,
                Rgba([
                    ((pa[0] as u16 + pb[0] as u16) / 2) as u8,
                    ((pa[1] as u16 + pb[1] as u16) / 2) as u8,
                    ((pa[2] as u16 + pb[2] as u16) / 2) as u8,
                    255,
                ]),
            );
        }
    }
    out
}

// ------------------------------------------------------------ focus mapping

/// Convert a tap inside the displayed preview (0..1, origin top-left) to
/// normalised sensor coordinates for Camera2 metering.
///
/// This is the mathematical inverse for the common portrait preview produced by
/// a 90-degree rear sensor. Front/landscape cases are explicit and still need
/// device verification; they are not silently treated as identical.
pub fn display_to_sensor(u: f32, v: f32, sensor_orientation: i32, front: bool) -> (f32, f32) {
    let u = if front {1.0-u.clamp(0.0,1.0)} else {u.clamp(0.0,1.0)};
    let v = v.clamp(0.0, 1.0);
    let (x, y) = match sensor_orientation.rem_euclid(360) {
        0 => (u, v),
        90 => (v, 1.0 - u),
        180 => (1.0 - u, 1.0 - v),
        270 => (1.0 - v, u),
        _ => (u, v),
    };
    // A front preview is mirrored horizontally for the user; metering must use
    // the unmirrored sensor point.
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
}

// ------------------------------------------------------------- persistence

#[derive(Clone, Debug, Default)]
pub struct SavedState {
    map: BTreeMap<String, String>,
}

impl SavedState {
    pub fn load(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Self {
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                map.insert(key.trim().to_owned(), value.trim().to_owned());
            }
        }
        Self { map }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = String::from("# Rust Cam settings\n");
        for (key, value) in &self.map {
            text.push_str(key);
            text.push('=');
            text.push_str(value);
            text.push('\n');
        }
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, text)?;
        std::fs::rename(temporary, path)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }
    pub fn set(&mut self, key: &str, value: impl ToString) {
        self.map.insert(key.to_owned(), value.to_string());
    }
    pub fn remove(&mut self, key: &str) {
        self.map.remove(key);
    }
    pub fn bool(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Some("1") | Some("true") => true,
            Some("0") | Some("false") => false,
            _ => default,
        }
    }
    pub fn f32(&self, key: &str, default: f32) -> f32 {
        self.get(key)
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(default)
    }
    pub fn usize(&self, key: &str, default: usize) -> usize {
        self.get(key).and_then(|v| v.parse().ok()).unwrap_or(default)
    }
    pub fn keys(&self, prefix: &str) -> Vec<String> {
        self.map
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect()
    }
    pub fn hidden_set(&self, key: &str) -> HashSet<String> {
        self.get(key)
            .map(|v| v.split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect())
            .unwrap_or_default()
    }
    pub fn set_hidden(&mut self, key: &str, hidden: &HashSet<String>) {
        let mut names: Vec<&String> = hidden.iter().collect();
        names.sort();
        let joined = names.into_iter().map(String::as_str).collect::<Vec<_>>().join(",");
        self.set(key, joined);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focal_availability_is_honest() {
        // A 26 mm main camera cannot reach 13/24 mm without an ultra-wide.
        let options = focal_options(LensInfo { base_equiv: 26.0, min_zoom: 1.0, max_zoom: 8.0 });
        assert!(!options[0].available);
        assert!(!options[1].available);
        assert!(options[2].available);
        assert!(options[4].available);
        // A 13 mm main camera can reach 13 mm but not 120 mm at 4x.
        let wide = focal_options(LensInfo { base_equiv: 13.0, min_zoom: 1.0, max_zoom: 4.0 });
        assert!(wide[0].available);
        assert!(!wide[4].available);
    }

    #[test]
    fn frame_fraction_matches_reference_frames() {
        for (focal, expected) in [(31.0, 0.77), (35.0, 0.69), (40.0, 0.60), (43.0, 0.56)] {
            let got = frame_fraction(focal);
            assert!((got - expected).abs() < 0.02, "{focal}mm -> {got}");
        }
    }

    #[test]
    fn wb_round_trips_through_marker() {
        for (temp, tint) in [(2200.0, 48.0), (3200.0, 0.0), (5500.0, -20.0)] {
            let (u, v) = wb_marker_uv(temp, tint);
            let (t2, tint2) = wb_from_uv(u, v);
            assert!((t2 - temp).abs() < 1.0);
            assert!((tint2 - tint).abs() < 1.0);
        }
    }

    #[test]
    fn low_kelvin_cools_the_grade() {
        let (cool, _) = wb_to_grade(2200.0, 0.0);
        let (warm, _) = wb_to_grade(9000.0, 0.0);
        assert!(cool < 0.0);
        assert!(warm > 0.0);
    }

    #[test]
    fn sensor_mapping_rotates_portrait_tap() {
        let (x, y) = display_to_sensor(0.25, 0.75, 90, false);
        assert!((x - 0.75).abs() < 1e-6);
        assert!((y - 0.75).abs() < 1e-6);
        let (fx, fy) = display_to_sensor(0.25, 0.75, 90, true);
        assert!((fx - 0.75).abs() < 1e-6);
        assert!((fy - 0.25).abs() < 1e-6);
    }

    #[test]
    fn options_round_trip() {
        let options = CameraOptions { color: 1, frame: 0, perforations: 1, jitter: 0, halation: 1 };
        assert_eq!(CameraOptions::from_line(&options.to_line()), options);
        assert_eq!(CameraOptions::from_line("garbage"), CameraOptions::default());
    }

    #[test]
    fn saved_state_round_trips() {
        let mut state = SavedState::default();
        state.set("selected", "kv88");
        state.set("wb_temp", 3200.0);
        let mut hidden = HashSet::new();
        hidden.insert("dclassic".to_owned());
        hidden.insert("ccdr".to_owned());
        state.set_hidden("hidden", &hidden);
        let parsed = SavedState::parse(&{
            let path = std::env::temp_dir().join("rust-cam-settings-test.txt");
            state.save(&path).unwrap();
            std::fs::read_to_string(path).unwrap()
        });
        assert_eq!(parsed.get("selected"), Some("kv88"));
        assert_eq!(parsed.f32("wb_temp", 0.0), 3200.0);
        assert_eq!(parsed.hidden_set("hidden"), hidden);
    }

    #[test]
    fn double_exposure_blend_is_average() {
        let a = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let b = image::RgbaImage::from_pixel(2, 2, image::Rgba([30, 40, 50, 255]));
        let out = blend_layers(&a, &b);
        assert_eq!(out.get_pixel(0, 0)[0], 20);
        assert_eq!(out.get_pixel(0, 0)[1], 30);
        assert_eq!(out.get_pixel(0, 0)[2], 40);
    }

    #[test]
    fn double_exposure_fits_mismatched_inputs_and_handles_empty() {
        let a=image::RgbaImage::from_pixel(4,4,image::Rgba([10,20,30,255]));
        let b=image::RgbaImage::from_pixel(8,2,image::Rgba([30,40,50,255]));
        let out=blend_layers(&a,&b);
        assert_eq!(out.dimensions(),a.dimensions());
        assert!(out.pixels().all(|p|p.0==[20,30,40,255]));
        assert_eq!(blend_layers(&a,&image::RgbaImage::new(0,0)).dimensions(),(0,0));
    }

    #[test]
    fn every_legacy_key_is_a_known_camera() {
        for key in legacy_keys() {
            assert_ne!(display_name(key), "Camera", "missing name for {key}");
        }
    }
}
