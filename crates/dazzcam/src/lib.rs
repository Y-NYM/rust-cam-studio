//! Dazz Cam style camera UI, rebuilt in Rust with egui.
//!
//! The layout, film carousel, shutter, viewfinder chrome and darkroom are
//! drawn from scratch so the same code runs on desktop and Android.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
};
use eframe::CreationContext;
use image::{imageops, ImageEncoder, RgbaImage};
use rust_embed::RustEmbed;

use dazz_core::{render, Profile, RenderOptions, Textures, PROFILES};
use dazz_core::film_strip;

#[cfg(target_os = "android")]
mod android;
mod photo;
mod reference_ui;
mod panels;
mod settings;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
mod desktop_camera;
#[cfg(target_os = "windows")]
mod windows_camera;
#[cfg(not(target_os = "android"))]
mod updates;

use settings::{
    blend_layers, camera_group, default_aspect, display_name, focal_options,
    frame_fraction, legacy_keys, option_sets, wb_from_uv, wb_to_grade, CameraOptions, FocalOption,
    LensInfo, Panel, SavedState, WbPreset, WB_TEMP_MAX, WB_TEMP_MIN, WB_TINT_MAX, WB_TINT_MIN,
};

#[derive(RustEmbed)]
#[folder = "assets/"]
struct Assets;

const BG: Color32 = Color32::from_rgb(0, 0, 0);
const INK: Color32 = Color32::from_rgb(242, 240, 235);
const DIM: Color32 = Color32::from_rgb(138, 136, 130);
const FAINT: Color32 = Color32::from_rgb(64, 63, 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ratio {
    R34,
    R11,
    R169,
    R43,
}

impl Ratio {
    fn aspect(self) -> f32 {
        match self {
            Ratio::R34 => 3.0 / 4.0,
            Ratio::R11 => 1.0,
            Ratio::R169 => 16.0 / 9.0,
            Ratio::R43 => 4.0 / 3.0,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Ratio::R34 => "3:4",
            Ratio::R11 => "1:1",
            Ratio::R169 => "16:9",
            Ratio::R43 => "4:3",
        }
    }

    fn next(self) -> Self {
        match self {
            Ratio::R34 => Ratio::R11,
            Ratio::R11 => Ratio::R169,
            Ratio::R169 => Ratio::R43,
            Ratio::R43 => Ratio::R34,
        }
    }

    fn index(self) -> u8 {
        match self {
            Ratio::R34 => 0,
            Ratio::R11 => 1,
            Ratio::R169 => 2,
            Ratio::R43 => 3,
        }
    }

    fn from_index(index: usize) -> Self {
        match index {
            1 => Ratio::R11,
            2 => Ratio::R169,
            3 => Ratio::R43,
            _ => Ratio::R34,
        }
    }

    fn from_aspect(aspect: f32) -> Self {
        if (aspect - 1.0).abs() < 0.02 {
            Ratio::R11
        } else if (aspect - 16.0 / 9.0).abs() < 0.02 {
            Ratio::R169
        } else if (aspect - 4.0 / 3.0).abs() < 0.02 {
            Ratio::R43
        } else {
            Ratio::R34
        }
    }
}

struct TexCache {
    map: Mutex<HashMap<String, Option<Arc<TextureEntry>>>>,
}

struct TextureEntry {
    image: Arc<RgbaImage>,
    alpha: OnceLock<bool>,
    instant: OnceLock<Option<Arc<dazz_core::render::InstantFrame>>>,
}

impl TexCache {
    fn new() -> Self {
        Self { map: Mutex::new(HashMap::new()) }
    }

    fn get(&self, name: &str) -> Option<Arc<TextureEntry>> {
        let mut map = self.map.lock().unwrap();
        if let Some(hit) = map.get(name) {
            return hit.clone();
        }
        let loaded = Assets::get(&format!("tex/{name}"))
            .and_then(|f| image::load_from_memory(&f.data).ok())
            .map(|img| Arc::new(TextureEntry {
                image: Arc::new(img.into_rgba8()),
                alpha: OnceLock::new(),
                instant: OnceLock::new(),
            }));
        map.insert(name.to_owned(), loaded.clone());
        loaded
    }
}

impl Textures for TexCache {
    fn rgba(&self, name: &str) -> Option<Arc<RgbaImage>> {
        self.get(name).map(|entry| entry.image.clone())
    }

    fn has_alpha(&self, name: &str, image: &RgbaImage) -> bool {
        let has_alpha = || image.pixels().any(|pixel| pixel[3] < 250);
        self.get(name).map_or_else(has_alpha, |entry| *entry.alpha.get_or_init(has_alpha))
    }

    fn instant_frame(&self, name: &str) -> Option<Arc<dazz_core::render::InstantFrame>> {
        let entry = self.get(name)?;
        entry.instant.get_or_init(|| {
            dazz_core::render::InstantFrame::new(entry.image.clone()).map(Arc::new)
        }).clone()
    }
}

struct GalleryItem {
    tex: Option<TextureHandle>,
    path: Option<PathBuf>,
    video: Option<PathBuf>,
}

/// The MP4 is the actual gallery item. Its JPEG is an optional sidecar and
/// may be written later, or be absent when the device cannot extract a frame.
fn gallery_items(files: impl IntoIterator<Item = (PathBuf, SystemTime, u64)>) -> Vec<GalleryItem> {
    let mut by_stem = HashMap::new();
    for (path, modified, len) in files {
        if len == 0 { continue; }
        let Some(ext) = path.extension() else { continue; };
        let video = ext.eq_ignore_ascii_case("mp4");
        if !video && !ext.eq_ignore_ascii_case("jpg") { continue; }
        let (time, item) = by_stem.entry(path.with_extension("")).or_insert_with(|| {
            (modified, GalleryItem { tex: None, path: None, video: None })
        });
        if video {
            *time = modified;
            item.video = Some(path);
        } else {
            item.path = Some(path);
        }
    }
    let mut items: Vec<_> = by_stem.into_iter().collect();
    items.sort_unstable_by(|(a, (ta, _)), (b, (tb, _))| tb.cmp(ta).then_with(|| b.cmp(a)));
    items.into_iter().map(|(_, (_, item))| item).collect()
}

enum WorkResult {
    Imported(Result<RgbaImage, String>),
    Shot(Result<(RgbaImage, Option<PathBuf>, Option<String>), String>),
    Layer(Result<RgbaImage, String>),
    StripFrame(RgbaImage, String),
    DoubleExposure(Result<(RgbaImage, Option<PathBuf>, Option<String>), String>),
}
enum ShotInput {
    Encoded(Vec<u8>, bool),
    Image(RgbaImage),
}

enum ShotOut {
    Layer(RgbaImage),
    StripFrame(RgbaImage, String),
    Saved(RgbaImage, Option<PathBuf>, Option<String>),
}

struct Toast {
    text: String,
    until: f64,
}

pub struct DazzApp {
    #[cfg(not(target_os = "android"))]
    desktop: desktop::DesktopState,
    icons: HashMap<String, TextureHandle>,
    lens: Option<usize>,
    frame_on: bool,
    film_strength: f32,
    selected: usize,
    ratio: Ratio,
    grid: bool,
    level_on: bool,
    level_roll: f32,
    flash_mode: u8,
    timer_secs: u8,
    timer_at: Option<f64>,
    flash_until: f64,
    flash_big_until: f64,

    panel: Panel,
    advanced_open: bool,
    options_open: bool,
    manager_open: bool,
    legacy_open: bool,
    options_scroll: f32,
    manager_scroll: f32,

    ev: f32,
    ev_auto: bool,
    wb_temp: f32,
    wb_tint: f32,
    wb_preset: WbPreset,
    lens_info: LensInfo,
    focal_mm: u32,
    frame_mode: bool,
    focus_mark: Option<(Pos2, f64)>,

    dexp_on: bool,
    dexp_layers: Vec<RgbaImage>,
    dexp_tex: Option<TextureHandle>,

    hidden: HashSet<String>,
    camera_order: Vec<String>,
    camera_options: HashMap<String, CameraOptions>,
    saved: SavedState,
    settings_save_at: Option<f64>,
    pinch_mm: Option<f32>,
    render_rev: u64,

    samples: Vec<Arc<RgbaImage>>,
    source: Arc<RgbaImage>,
    source_idx: Option<usize>,

    textures: TexCache,
    preview: Option<TextureHandle>,
    preview_key: Option<(usize, Option<usize>, Ratio, u64)>,
    shot_tex: Option<TextureHandle>,

    strip_offset: f32,
    sheet_open: bool,
    sheet_scroll: f32,
    gallery: Vec<GalleryItem>,
    darkroom_open: bool,
    viewer: Option<usize>,
    viewer_tex: Option<TextureHandle>,

    toast: Option<Toast>,
    vcr: FontFamily,
    data_dir: Option<PathBuf>,
    live: bool,
    mode: usize,
    recording: bool,
    recording_pending: bool,
    recording_since: f64,
    busy: bool,
    pending: Option<(Profile, f32, bool, String, f32)>,
    collage: Vec<RgbaImage>,
    film_strip_frames: Vec<RgbaImage>,
    work_tx: Sender<WorkResult>,
    work_rx: Receiver<WorkResult>,
    gallery_scroll: f32,
    zoom: f32,
    warmth: f32,
    saturation: f32,
    grain: f32,
    date_on: bool,
}

impl DazzApp {
    pub fn new(cc: &CreationContext<'_>, data_dir: Option<PathBuf>) -> Self {
        install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        // Android always starts with the live camera. Its import button opens
        // the document picker, so it never needs the six decoded demo images.
        let (samples, source) = if cfg!(target_os = "android") {
            (Vec::new(), Arc::new(RgbaImage::new(1, 1)))
        } else {
            let samples = load_samples();
            let source = samples.first().cloned().unwrap_or_else(|| Arc::new(placeholder_image()));
            (samples, source)
        };

        let saved = data_dir
            .as_ref()
            .map(|dir| SavedState::load(&dir.join("settings.txt")))
            .unwrap_or_default();
        let selected_key = saved.get("selected").unwrap_or(if cfg!(target_os="android"){"instsqc"}else{"original"});
        let selected = PROFILES
            .iter()
            .position(|p| p.key == selected_key)
            .unwrap_or_else(|| PROFILES.iter().position(|p| p.key == "instsqc").unwrap_or(0));
        let selected_key = PROFILES[selected].key;
        let mode = if selected_key == "collage" {
            2
        } else if settings::is_video_camera(selected_key) {
            1
        } else {
            0
        };
        let ratio = match saved.get("ratio") {
            Some(_) => Ratio::from_index(saved.usize("ratio", 0)),
            None => Ratio::from_aspect(default_aspect(selected_key, mode == 1)),
        };

        let (work_tx, work_rx) = mpsc::channel();
        let mut app = DazzApp {
            #[cfg(not(target_os = "android"))]
            desktop: desktop::DesktopState::new(&saved),
            icons: HashMap::new(),
            lens: None,
            frame_on: true,
            film_strength: 1.0,
            selected,
            ratio,
            grid: false,
            level_on: false,
            level_roll: 0.0,
            flash_mode: 0,
            timer_secs: 0,
            timer_at: None,
            flash_until: 0.0,
            flash_big_until: 0.0,

            panel: Panel::None,
            advanced_open: false,
            options_open: false,
            manager_open: false,
            legacy_open: false,
            options_scroll: 0.0,
            manager_scroll: 0.0,

            ev: 0.0,
            ev_auto: true,
            wb_temp: 5500.0,
            wb_tint: 0.0,
            wb_preset: WbPreset::Manual,
            lens_info: LensInfo::default(),
            focal_mm: 35,
            frame_mode: true,
            focus_mark: None,

            dexp_on: false,
            dexp_layers: Vec::new(),
            dexp_tex: None,

            hidden: HashSet::new(),
            camera_order: Vec::new(),
            camera_options: HashMap::new(),
            saved: saved.clone(),
            settings_save_at: None,
            pinch_mm: None,
            render_rev: 0,

            samples,
            source,
            source_idx: Some(0),
            textures: TexCache::new(),
            preview: None,
            preview_key: None,
            shot_tex: None,
            strip_offset: 0.0,
            sheet_open: false,
            sheet_scroll: 0.0,
            gallery: Vec::new(),
            darkroom_open: false,
            viewer: None,
            viewer_tex: None,
            toast: None,
            vcr: FontFamily::Proportional,
            data_dir,
            live: cfg!(target_os = "android"),
            mode,
            recording: false,
            recording_pending: false,
            recording_since: 0.0,
            busy: false,
            pending: None,
            collage: Vec::new(),
            film_strip_frames: Vec::new(),
            work_tx,
            work_rx,
            gallery_scroll: 0.0,
            zoom: 1.0,
            warmth: 0.0,
            saturation: 1.0,
            grain: 1.0,
            date_on: false,
        };

        app.hidden = saved.hidden_set("hidden");
        app.camera_order = saved.get("order").unwrap_or("").split(',')
            .filter(|key| PROFILES.iter().any(|p|p.key==*key)).map(str::to_owned).collect();
        if app.camera_order.is_empty() {
            app.camera_order = ["v8mm","voriginal","dam","vclassic","vinstss","nt16","kv88","dclassic","ccdr","instsqc"].into_iter().map(str::to_owned).collect();
        }
        for profile in PROFILES {if !app.camera_order.iter().any(|k|k==profile.key) {app.camera_order.push(profile.key.to_owned());}}
        for key in saved.keys("opt.") {
            let camera = key.trim_start_matches("opt.").to_owned();
            let line = saved.get(&key).unwrap_or("").to_owned();
            app.camera_options.insert(camera, CameraOptions::from_line(&line));
        }
        app.ev = saved.f32("ev", 0.0).clamp(-6.0, 6.0);
        app.ev_auto = saved.bool("ev_auto", true);
        app.wb_temp = saved.f32("wb_temp", 5500.0).clamp(WB_TEMP_MIN, WB_TEMP_MAX);
        app.wb_tint = saved.f32("wb_tint", 0.0).clamp(WB_TINT_MIN, WB_TINT_MAX);
        app.wb_preset = match saved.usize("wb_preset", 0) {
            1 => WbPreset::Auto,
            2 => WbPreset::Daylight,
            3 => WbPreset::Tungsten,
            _ => WbPreset::Manual,
        };
        app.grid = saved.bool("grid", false);
        app.frame_on = saved.bool("frame_on",true);
        app.lens = saved.get("lens").and_then(|key|PROFILES.iter().position(|p|p.key==key));
        app.level_on = saved.bool("level", false);
        app.frame_mode = saved.bool("frame_mode", true);
        app.film_strength = saved.f32("film", 1.0).clamp(0.0, 1.0);
        app.warmth = saved.f32("warmth", 0.0).clamp(-1.0, 1.0);
        app.saturation = saved.f32("saturation", 1.0).clamp(0.0, 2.0);
        app.grain = saved.f32("grain", 1.0).clamp(0.0, 2.0);
        app.date_on = saved.bool("date", false);
        app.focal_mm = saved.usize("focal", 35).clamp(10, 200) as u32;

        // Never start on a camera that is hidden in the manager.
        if app.hidden.contains(app.profile().key) {
            if let Some(index) = PROFILES.iter().position(|p| !app.hidden.contains(p.key)) {
                app.selected = index;
                app.ratio = Ratio::from_aspect(default_aspect(
                    app.profile().key,
                    settings::is_video_camera(app.profile().key),
                ));
            } else {
                app.hidden.clear();
            }
        }
        app.update_zoom_from_focal();

        app.load_reference_icons(&cc.egui_ctx);
        if !app.live && cfg!(target_os = "android") {
            app.rebuild_preview(&cc.egui_ctx);
        }
        #[cfg(target_os = "android")]
        {
            if let Err(e) = android::init(&cc.egui_ctx) {
                app.toast(e, 0.0);
            }
            app.sync_film();
        }
        app.reload_gallery(&cc.egui_ctx);
        app
    }

    fn profile(&self) -> &'static Profile {
        &PROFILES[self.selected.min(PROFILES.len() - 1)]
    }

    fn film_strip_active(&self) -> bool {
        self.profile().key == film_strip::PROFILE && self.frame_on && self.film_strength > 0.0
    }

    /// Aspect of the live preview container. The reference app keeps a fixed
    /// ~0.85 portrait viewfinder for photo cameras (the saved photo still uses
    /// `ratio`), so the preview is deliberately not the output aspect.
    fn preview_aspect(&self) -> f32 {
        if self.live && self.film_strip_active() && !self.dexp_on {
            film_strip::APERTURE_ASPECT
        } else if matches!(self.profile().key, "instsq" | "instsqc") {
            1.0
        } else if self.mode == 1 {
            16.0 / 9.0
        } else {
            0.85
        }
    }

    fn adjusted_profile(&self) -> Profile {
        let mut p = *self.profile();
        if p.key=="original" {p.grade=dazz_core::Grade::NEUTRAL;}
        let (wb_temp, wb_tint) = wb_to_grade(self.wb_temp, self.wb_tint);
        p.grade.grain_amount *= self.grain;
        if let Some(i) = self.lens {
            let g = PROFILES[i].grade;
            p.grade = p.grade.with_accessory(g);
        }
        // Per-camera options. Only KV88 has groups confirmed by the reference;
        // the parameter mapping is an explicit approximation (see report).
        let options = self
            .camera_options
            .get(self.profile().key)
            .copied()
            .unwrap_or_default();
        // KG200 = Kodak Gold 200: warm golden consumer negative.
        if options.color == 1 {
            p.grade.saturation *= 1.06;
            p.grade.contrast *= 1.03;
            p.grade.temperature += 0.12;
            p.grade.tint -= 0.02;
        }
        if options.frame == 1 {
            p.grade.frame = Some("s67_frame_t1.png");
        }
        if options.perforations == 1 {
            p.grade.frame = Some("135ne_frame_cut2.png");
        }
        // Film jitter: frame-to-frame exposure flicker, not a ghost image.
        if options.jitter == 1 {
            p.grade.flicker += 0.1;
        }
        // Halation: red glow from the film base around highlights.
        if options.halation == 1 {
            p.grade.halation = (p.grade.halation + 0.3).min(0.8);
        }
        if !self.frame_on {
            p.grade.frame = None;
            p.grade.mask = None;
        }
        p.grade = p.grade.with_strength(self.film_strength);
        // Camera2 keeps AE enabled; apply EV once, independently of film strength.
        p.grade.exposure_ev = self.ev;
        p.grade.temperature += wb_temp + self.warmth;
        p.grade.tint += wb_tint;
        p.grade.saturation *= self.saturation;
        p
    }

    fn sync_film(&self) {
        #[cfg(target_os = "android")]
        {
            let mut profile = self.adjusted_profile();
            if self.mode != 1 {
                profile.grade.frame = None;
            }
            android::set_film(&profile, &self.textures, self.preview_aspect());
        }
    }

    fn update_zoom_from_focal(&mut self) {
        let base = self.lens_info.base_equiv.max(1.0);
        let low = self.lens_info.min_zoom.min(1.0).max(0.1);
        let high = self.lens_info.max_zoom.max(low);
        let zoom = (self.focal_mm as f32 / base).clamp(low, high);
        self.focal_mm = (zoom * base).round() as u32;
        // Frame mode crops the saved image once, rather than also zooming the sensor.
        self.zoom = if self.frame_mode && self.mode != 1 { 1.0 } else { zoom };
        #[cfg(target_os = "android")]
        android::zoom(self.zoom);
    }

    fn refresh_lens_info(&mut self) {
        #[cfg(target_os = "android")]
        if let Some(info) = android::lens_info() {
            if info.base_equiv > 1.0 && (self.preview.is_none()
                || (info.base_equiv - self.lens_info.base_equiv).abs() > 0.05
                || (info.max_zoom - self.lens_info.max_zoom).abs() > 0.05) {
                self.lens_info = info;
                self.update_zoom_from_focal();
            }
        }
    }

    fn focal_options(&self) -> Vec<FocalOption> {
        focal_options(self.lens_info)
    }

    fn save_settings(&mut self) {
        self.settings_save_at = None;
        let Some(dir) = &self.data_dir else { return };
        self.saved.set("selected", self.profile().key);
        self.saved.set("ratio", self.ratio.index());
        self.saved.set("grid", if self.grid { 1 } else { 0 });
        self.saved.set("level", if self.level_on { 1 } else { 0 });
        self.saved.set("frame_mode", if self.frame_mode { 1 } else { 0 });
        self.saved.set("frame_on",if self.frame_on{1}else{0});
        self.saved.set("lens",self.lens.map(|i|PROFILES[i].key).unwrap_or(""));
        self.saved.set("ev", self.ev);
        self.saved.set("ev_auto", if self.ev_auto { 1 } else { 0 });
        self.saved.set("wb_temp", self.wb_temp);
        self.saved.set("wb_tint", self.wb_tint);
        self.saved.set(
            "wb_preset",
            match self.wb_preset {
                WbPreset::Manual => 0,
                WbPreset::Auto => 1,
                WbPreset::Daylight => 2,
                WbPreset::Tungsten => 3,
            },
        );
        self.saved.set("film", self.film_strength);
        self.saved.set("warmth", self.warmth);
        self.saved.set("saturation", self.saturation);
        self.saved.set("grain", self.grain);
        self.saved.set("date", if self.date_on { 1 } else { 0 });
        self.saved.set("focal", self.focal_mm);
        self.saved.set_hidden("hidden", &self.hidden);
        self.saved.set("order", self.camera_order.join(","));
        for key in self.saved.keys("opt.") {
            if !self.camera_options.contains_key(&key[4..]) {
                self.saved.remove(&key);
            }
        }
        for (camera, options) in &self.camera_options {
            self.saved.set(&format!("opt.{camera}"), options.to_line());
        }
        let _ = self.saved.save(&dir.join("settings.txt"));
    }

    fn select_camera(&mut self, index: usize, ctx: &egui::Context) {
        if self.recording || self.recording_pending {
            self.toast("Stop recording before switching cameras",ctx.input(|i|i.time));
            return;
        }
        if index >= PROFILES.len() {
            return;
        }
        let key = PROFILES[index].key;
        self.selected = index;
        self.mode = if key == "collage" {
            2
        } else if settings::is_video_camera(key) {
            1
        } else {
            0
        };
        self.ratio = Ratio::from_aspect(default_aspect(key, self.mode == 1));
        self.collage.clear();
        self.film_strip_frames.clear();
        self.clear_dexp();
        self.panel = Panel::None;
        self.timer_at = None;
        self.render_rev = self.render_rev.wrapping_add(1);
        self.preview_key = None;
        self.update_zoom_from_focal();
        if self.live {
            self.sync_film();
        } else {
            self.rebuild_preview(ctx);
        }
        self.save_settings();
    }

    fn camera_option(&self, slot: usize) -> usize {
        let options = self
            .camera_options
            .get(self.profile().key)
            .copied()
            .unwrap_or_default();
        match slot {
            0 => options.color,
            1 => options.frame,
            2 => options.perforations,
            3 => options.jitter,
            _ => options.halation,
        }
    }

    fn set_camera_option(&mut self, slot: usize, value: usize, ctx: &egui::Context) {
        let key = self.profile().key;
        let entry = self.camera_options.entry(key.to_owned()).or_default();
        match slot {
            0 => entry.color = value,
            1 => entry.frame = value,
            2 => entry.perforations = value,
            3 => entry.jitter = value,
            _ => entry.halation = value,
        }
        self.render_rev = self.render_rev.wrapping_add(1);
        self.preview_key = None;
        if self.live {
            self.sync_film();
        } else {
            self.rebuild_preview(ctx);
        }
        self.save_settings();
    }

    fn clear_dexp(&mut self) {
        self.dexp_layers.clear();
        self.dexp_tex = None;
        self.dexp_on = false;
    }

    fn add_dexp_layer(&mut self, layer: RgbaImage, ctx: &egui::Context) {
        if self.dexp_layers.len() >= 2 {
            return;
        }
        self.dexp_layers.push(layer);
        if self.dexp_layers.len() == 1 {
            let small = thumbnail(&self.dexp_layers[0]);
            self.dexp_tex = Some(ctx.load_texture(
                "dexp-layer",
                egui::ColorImage::from_rgba_unmultiplied(
                    [small.width() as usize, small.height() as usize],
                    small.as_raw(),
                ),
                TextureOptions::LINEAR,
            ));
        }
        if self.dexp_layers.len() == 2 {
            self.finish_dexp(ctx);
        }
    }

    fn finish_dexp(&mut self, ctx: &egui::Context) {
        let Some(first) = self.dexp_layers.first().cloned() else { return };
        let Some(second) = self.dexp_layers.get(1).cloned() else { return };
        let tx = self.work_tx.clone();
        let dir = self.output_dir();
        let ctx = ctx.clone();
        let date = {
            #[cfg(target_os = "android")]
            {
                if self.date_on {
                    android::date_stamp()
                } else {
                    String::new()
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                String::new()
            }
        };
        self.busy = true;
        std::thread::spawn(move || {
            let result = (|| -> Result<_, String> {
                let mut image = blend_layers(&first, &second);
                let (path, warning) = photo::save(&mut image, &dir, &date)?;
                Ok((image, Some(path), warning))
            })();
            let _ = tx.send(WorkResult::DoubleExposure(result));
            ctx.request_repaint();
        });
        self.dexp_layers.clear();
        self.dexp_tex = None;
    }

    fn rebuild_preview(&mut self, ctx: &egui::Context) {
        if self.live {
            self.sync_film();
            return;
        }
        let opts = RenderOptions { max_side: 1024, aspect: self.preview_aspect(), seed: 5 };
        let mut profile = self.adjusted_profile();
        // Match live preview: the print border is composed only for the saved photo.
        profile.grade.frame = None;
        let img = render(&self.source, &profile, &self.textures, opts);
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        );
        let tex = ctx.load_texture("viewfinder", color, TextureOptions::LINEAR);
        self.preview = Some(tex);
        self.preview_key = Some((self.selected, self.source_idx, self.ratio, self.render_rev));
    }

    fn ensure_preview(&mut self, ctx: &egui::Context) {
        if self.live {
            return;
        }
        let key = (self.selected, self.source_idx, self.ratio, self.render_rev);
        if self.preview_key != Some(key) {
            self.rebuild_preview(ctx);
        }
    }

    fn set_filter(&mut self, index: usize, ctx: &egui::Context) {
        self.select_camera(index, ctx);
    }

    fn cycle_source(&mut self, ctx: &egui::Context) {
        if self.samples.is_empty() {
            return;
        }
        let next = match self.source_idx {
            Some(i) => (i + 1) % self.samples.len(),
            None => 0,
        };
        self.live=false;
        self.film_strip_frames.clear();
        #[cfg(target_os="android")] android::editing(true);
        self.source = self.samples[next].clone();
        self.source_idx = Some(next);
        self.rebuild_preview(ctx);
    }

    fn set_source(&mut self, img: RgbaImage, ctx: &egui::Context) {
        self.live=false;
        self.film_strip_frames.clear();
        #[cfg(target_os="android")] android::editing(true);
        self.source = Arc::new(img);
        self.source_idx = None;
        self.rebuild_preview(ctx);
    }

    fn output_dir(&self) -> PathBuf {
        let base = self
            .data_dir
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("dazz-out")
    }

    fn save_jpeg(&self, img: &RgbaImage) -> std::io::Result<PathBuf> {
        let dir = self.output_dir();
        std::fs::create_dir_all(&dir)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = dir.join(format!("DAZZ_{stamp}.jpg"));
        let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
        let file = File::create(&path)?;
        let mut writer = BufWriter::new(file);
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 92);
        enc.write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        Ok(path)
    }

    fn capture(&mut self, ctx: &egui::Context) {
        if self.busy || self.recording_pending {
            return;
        }
        let now = ctx.input(|i| i.time);
        // A second shutter tap during the countdown cancels it instead of
        // queueing another photo.
        if self.timer_at.is_some() {
            self.timer_at = None;
            self.toast("TIMER CANCELLED", now);
            return;
        }
        #[cfg(target_os = "android")]
        if self.mode == 1 {
            if !self.live {
                self.toast("Return to camera to record video", now);
                return;
            }
            if android::request("toggleVideo") {
                self.recording_pending = true;
            }
            return;
        }
        let date = {
            #[cfg(target_os = "android")]
            {
                if self.date_on {
                    android::date_stamp()
                } else {
                    String::new()
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                String::new()
            }
        };
        let frame = if self.frame_mode {
            frame_fraction(self.focal_mm as f32)
        } else {
            1.0
        };
        self.pending = Some((
            self.adjusted_profile(),
            self.ratio.aspect(),
            self.mode == 2,
            date,
            frame,
        ));
        self.busy = true;
        if self.live {
            #[cfg(target_os = "android")]
            if !android::request("takePhoto") {
                self.pending = None;
                self.busy = false;
            }
            #[cfg(not(target_os = "android"))]
            {
                self.start_shot(ShotInput::Image(self.source.as_ref().clone()), ctx);
            }
        } else {
            self.start_shot(ShotInput::Image(self.source.as_ref().clone()), ctx);
        }
    }

    fn toast(&mut self, text: impl Into<String>, now: f64) {
        self.toast = Some(Toast { text: text.into(), until: now + 1.8 });
    }

    // ---------------------------------------------------------------- layout

    fn metrics(ui: &Ui) -> (Rect, f32, f32, f32) {
        let full = ui.max_rect();
        let w = full.width().min(430.0);
        let x0 = full.center().x - w * 0.5;
        let s = w / 390.0;
        (full, x0, w, s)
    }

    fn draw(&mut self, ui: &mut Ui) {
        let (full, x0, w, s) = Self::metrics(ui);
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let p = ui.painter().clone();
        p.rect_filled(full, CornerRadius::ZERO, BG);

        let vf=self.reference_camera(ui,&p,full,x0,w,s,now);
        let mode_rect=Rect::from_min_size(pos2(x0,full.bottom()-180.0*s),vec2(w,30.0*s));
        // Timer countdown.
        if let Some(at) = self.timer_at {
            let left = at - now;
            if left <= 0.0 {
                self.timer_at = None;
                self.capture(&ctx);
            } else {
                let secs = left.ceil() as i32;
                p.text(
                    vf.center(),
                    Align2::CENTER_CENTER,
                    secs.to_string(),
                    FontId::new(64.0 * s, self.vcr.clone()),
                    Color32::from_white_alpha(220),
                );
                ctx.request_repaint_after_secs((left - f64::from(secs - 1)).max(0.001) as f32);
            }
        }

        if now < self.flash_until {
            let t = ((self.flash_until - now) / 0.22).clamp(0.0, 1.0);
            p.rect_filled(full, CornerRadius::ZERO, Color32::from_white_alpha((t * 210.0) as u8));
            ctx.request_repaint();
        }

        if let Some(t) = &self.toast {
            if now < t.until {
                let alpha = ((t.until - now) / 0.5).clamp(0.0, 1.0);
                let color = Color32::from_white_alpha((255.0 * alpha) as u8);
                let galley = p.layout(t.text.clone(), FontId::proportional((13.0 * s).max(12.0)),
                    color, (w - 40.0 * s).max(1.0));
                let bottom = pos2(full.center().x, mode_rect.top() - 4.0 * s);
                let size = galley.size() + vec2(20.0 * s, 12.0 * s);
                let rect = Align2::CENTER_BOTTOM.anchor_size(bottom, size);
                p.rect_filled(
                    rect,
                    CornerRadius::same((13.0 * s) as u8),
                    Color32::from_black_alpha((225.0 * alpha) as u8),
                );
                p.galley(rect.center() - galley.size() * 0.5, galley, color);
                ctx.request_repaint_after_secs(((t.until - now - 0.5).max(1.0 / 30.0)) as f32);
            } else {
                self.toast = None;
            }
        }

        // Drag & drop a photo (desktop).
        let dropped: Option<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .next()
        });
        if let Some(path) = dropped {
            if let Ok(img) = image::open(path) {
                self.set_source(img.to_rgba8(), &ctx);
                self.toast("IMPORTED", now);
            }
        }

        if self.sheet_open {
            self.reference_sheet(ui, &ctx, full, x0, w, s, now);
        }
        if self.manager_open {
            self.reference_manager(ui, &ctx, full, x0, w, s, now);
        }
        if self.legacy_open {
            self.reference_legacy(ui, &ctx, full, x0, w, s, now);
        }
        if self.options_open {
            self.reference_options(ui, &ctx, full, x0, w, s, now);
        }
        if self.darkroom_open {
            self.draw_darkroom(ui, &ctx, full, x0, w, s, now);
        }
        if let Some(idx) = self.viewer {
            self.draw_viewer(ui, &ctx, full, s, idx);
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {self.handle_back(&ctx);}
        if self.advanced_open {self.draw_advanced(&ctx);}
    }

    fn draw_darkroom(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        full: Rect,
        x0: f32,
        w: f32,
        s: f32,
        _now: f64,
    ) {
        let p = ui.painter().clone();
        p.rect_filled(full, CornerRadius::ZERO, BG);
        let header = Rect::from_min_max(
            pos2(x0, full.top() + 20.0 * s),
            pos2(x0 + w, full.top() + 70.0 * s),
        );
        p.text(
            header.center(),
            Align2::CENTER_CENTER,
            "DARKROOM",
            FontId::new(15.0 * s, self.vcr.clone()),
            INK,
        );
        let back = Rect::from_center_size(
            pos2(x0 + 28.0 * s, header.center().y),
            vec2(40.0 * s, 40.0 * s),
        );
        if ui.interact(back, Id::new("darkroom-back"), Sense::click()).clicked() {
            self.darkroom_open = false;
            #[cfg(target_os="android")] android::editing(!self.live);
            return;
        }
        draw_back(&p, back.center(), 8.0 * s, INK);

        if self.gallery.is_empty() {
            p.text(
                full.center(),
                Align2::CENTER_CENTER,
                "NO SHOTS YET",
                FontId::new(12.0 * s, self.vcr.clone()),
                FAINT,
            );
            return;
        }

        let cols = 3usize;
        let pad = 12.0 * s;
        let cell = (w - pad * 2.0 - pad * (cols as f32 - 1.0)) / cols as f32;
        let top = header.bottom() + 18.0 * s;
        let area=Rect::from_min_max(pos2(x0,top),pos2(x0+w,full.bottom()));
        let response=ui.interact(area,Id::new("gallery-scroll"),Sense::drag());
        let maximum=(((self.gallery.len()+2)/3) as f32*(cell+pad)-area.height()).max(0.0);
        if response.dragged(){self.gallery_scroll-=response.drag_delta().y;}
        if response.hovered(){self.gallery_scroll-=ui.input(|i|i.smooth_scroll_delta.y);}
        self.gallery_scroll=self.gallery_scroll.clamp(0.0,maximum);
        let first=((self.gallery_scroll/(cell+pad)) as usize)*3;
        let end = (first + ((area.height()/(cell+pad)).ceil() as usize + 1)*cols).min(self.gallery.len());
        for i in first..end { self.load_gallery_thumb(i,ctx); }
        let p=p.with_clip_rect(area);
        let mut clicked = None;
        for (i, item) in self.gallery.iter().enumerate().take(end).skip(first) {
            let row = i / cols;
            let col = i % cols;
            let rect = Rect::from_min_size(
                pos2(
                    x0 + pad + col as f32 * (cell + pad),
                    top + row as f32 * (cell + pad)-self.gallery_scroll,
                ),
                vec2(cell, cell),
            );
            if !rect.intersects(area){continue;}
            if let Some(tex)=&item.tex {p.image(
                tex.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );}
            if item.video.is_some(){p.text(rect.center(),Align2::CENTER_CENTER,"PLAY",FontId::new(10.0*s,self.vcr.clone()),INK);}
            p.rect_stroke(
                rect,
                CornerRadius::same((6.0 * s) as u8),
                Stroke::new(1.0, Color32::from_white_alpha(30)),
                StrokeKind::Inside,
            );
            if ui
                .interact(rect, Id::new(("shot", i)), Sense::click())
                .clicked()
            {
                clicked = Some(i);
            }
        }
        if let Some(i) = clicked {
            #[cfg(target_os="android")]
            if let Some(path)=&self.gallery[i].video {android::share(path,true);return;}
            self.viewer = Some(i);
            self.viewer_tex = None;
        }
        let _ = ctx;
    }

    fn draw_viewer(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        full: Rect,
        s: f32,
        idx: usize,
    ) {
        let p = ui.painter().clone();
        p.rect_filled(full, CornerRadius::ZERO, BG);
        if self.viewer_tex.is_none() {
            if let Some(item) = self.gallery.get(idx) {
                if let Some(path) = &item.path {
                    if let Ok(img) = image::open(path) {
                        let rgba = img.to_rgba8();
                        let color = egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        );
                        self.viewer_tex =
                            Some(ctx.load_texture("viewer", color, TextureOptions::LINEAR));
                    }
                }
            }
        }
        if let Some(tex) = &self.viewer_tex {
            let aspect = tex.size_vec2().x / tex.size_vec2().y.max(1.0);
            let area = Rect::from_min_max(
                pos2(full.left() + 8.0 * s, full.top() + 54.0 * s),
                pos2(full.right() - 8.0 * s, full.bottom() - 40.0 * s),
            );
            p.image(
                tex.id(),
                fit_rect(area, aspect),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let close = Rect::from_center_size(
            pos2(full.right() - 28.0 * s, full.top() + 30.0 * s),
            vec2(40.0 * s, 40.0 * s),
        );
        if ui.interact(close, Id::new("viewer-close"), Sense::click()).clicked() {
            self.viewer = None;
            self.viewer_tex = None;
        }
        draw_close(&p, close.center(), 8.0 * s, INK);
        let share=Rect::from_center_size(pos2(full.center().x,full.bottom()-24.0*s),vec2(100.0*s,36.0*s));
        p.text(share.center(),Align2::CENTER_CENTER,"SHARE",FontId::new(11.0*s,self.vcr.clone()),INK);
        if ui.interact(share,Id::new("share-photo"),Sense::click()).clicked(){
            #[cfg(target_os="android")]
            if let Some(path)=self.gallery.get(idx).and_then(|i|i.path.as_ref()){android::share(path,false);}
        }
    }
}

impl DazzApp {
    fn handle_back(&mut self, ctx: &egui::Context) {
        if self.busy || self.recording_pending {
            return;
        }
        let now = ctx.input(|i| i.time);
        if self.recording {
            self.capture(ctx);
            return;
        }
        if self.timer_at.is_some() {
            self.timer_at = None;
            return;
        }
        if self.advanced_open {
            self.advanced_open = false;
            return;
        }
        if self.options_open {
            self.options_open = false;
            return;
        }
        if self.legacy_open {
            self.legacy_open = false;
            return;
        }
        if self.manager_open {
            self.manager_open = false;
            return;
        }
        if self.panel != Panel::None {
            self.panel = Panel::None;
            return;
        }
        if self.dexp_on {
            self.clear_dexp();
            self.toast("DOUBLE EXPOSURE OFF", now);
            return;
        }
        if self.viewer.is_some() {
            self.viewer = None;
            self.viewer_tex = None;
        } else if self.darkroom_open {
            self.darkroom_open = false;
            #[cfg(target_os = "android")]
            android::editing(!self.live);
        } else if self.sheet_open {
            self.sheet_open = false;
        } else if !self.live {
            self.return_to_camera();
        } else {
            self.save_settings();
            #[cfg(target_os = "android")]
            android::call("finishApp");
        }
    }
    fn return_to_camera(&mut self) {
        self.live = cfg!(target_os = "android");
        self.preview = None;
        self.preview_key = None;
        #[cfg(target_os = "android")]
        {
            // The imported full-size photo is no longer reachable from the UI.
            self.source = Arc::new(RgbaImage::new(1, 1));
            let _ = android::frame();
            android::editing(false);
            self.sync_film();
        }
    }
    fn start_shot(&mut self, input: ShotInput, ctx: &egui::Context) {
        let Some((mut profile, mut aspect, collage, date, frame)) = self.pending.take() else {
            self.busy = false;
            return;
        };
        let dexp = self.dexp_on && self.mode == 0 && !collage;
        let strip = self.live && !dexp && profile.key == film_strip::PROFILE
            && profile.grade.frame == Some(film_strip::FRAME);
        if strip {
            aspect = film_strip::APERTURE_ASPECT;
            profile.grade.frame = None;
        }
        let viewport_aspect = self.preview_aspect();
        let tx = self.work_tx.clone();
        let dir = self.output_dir();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = (|| -> Result<ShotOut, String> {
                let source = match input {
                    ShotInput::Image(image) => image,
                    ShotInput::Encoded(bytes, front) => {
                        let mut img = photo::decode(&bytes)?;
                        if front {
                            imageops::flip_horizontal_in_place(&mut img);
                        }
                        img
                    }
                };
                let source = frame_crop(&source, viewport_aspect, aspect, frame);
                let mut image = render(
                    &source,
                    &profile,
                    &TexCache::new(),
                    RenderOptions {
                        max_side: if collage { 1200 } else { 2560 },
                        aspect,
                        seed: SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos() as u64,
                    },
                );
                if strip {
                    Ok(ShotOut::StripFrame(image, date))
                } else if dexp {
                    Ok(ShotOut::Layer(image))
                } else if collage {
                    Ok(ShotOut::Saved(image, None, None))
                } else {
                    let (path, warning) = photo::save(&mut image, &dir, &date)?;
                    Ok(ShotOut::Saved(image, Some(path), warning))
                }
            })();
            let _ = match outcome {
                Ok(ShotOut::Layer(image)) => tx.send(WorkResult::Layer(Ok(image))),
                Ok(ShotOut::StripFrame(image, date)) => tx.send(WorkResult::StripFrame(image, date)),
                Ok(ShotOut::Saved(image, path, warning)) => {
                    tx.send(WorkResult::Shot(Ok((image, path, warning))))
                }
                Err(error) => {
                    if dexp {
                        tx.send(WorkResult::Layer(Err(error)))
                    } else {
                        tx.send(WorkResult::Shot(Err(error)))
                    }
                }
            };
            ctx.request_repaint();
        });
    }
    fn finish_collage(&mut self,ctx:&egui::Context){
        let images=std::mem::take(&mut self.collage);let tx=self.work_tx.clone();let dir=self.output_dir();let ctx=ctx.clone();self.busy=true;
        #[cfg(target_os="android")] let date=if self.date_on{android::date_stamp()}else{String::new()};
        #[cfg(not(target_os="android"))] let date=String::new();
        std::thread::spawn(move||{let result=photo::collage(&images).and_then(|mut image|{let (path,warning)=photo::save(&mut image,&dir,&date)?;Ok((image,Some(path),warning))});let _=tx.send(WorkResult::Shot(result));ctx.request_repaint();});
    }
    fn finish_film_strip(&mut self, ctx: &egui::Context, date: String) {
        let frames = std::mem::take(&mut self.film_strip_frames);
        let texture = self.textures.rgba(film_strip::FRAME);
        let tx = self.work_tx.clone();
        let dir = self.output_dir();
        let ctx = ctx.clone();
        self.busy = true;
        std::thread::spawn(move || {
            let result = (|| {
                let texture = texture.ok_or("135 NE frame is unavailable")?;
                let mut image = film_strip::compose(&frames, &texture, 2560)?;
                let (path, warning) = photo::save(&mut image, &dir, &date)?;
                Ok((image, Some(path), warning))
            })();
            let _ = tx.send(WorkResult::Shot(result));
            ctx.request_repaint();
        });
    }
    fn poll_media(&mut self,ctx:&egui::Context){
        let now=ctx.input(|i|i.time);
        #[cfg(target_os="android")]
        {
            for event in android::poll(){match event{
                android::Event::Photo(bytes, front, hardware_ev) => {
                    if let Some((profile, ..)) = self.pending.as_mut() {
                        profile.grade.exposure_ev =
                            remaining_ev(profile.grade.exposure_ev, hardware_ev);
                    }
                    self.start_shot(ShotInput::Encoded(bytes, front), ctx);
                }
                android::Event::PhotoFailed=>{if self.pending.take().is_some(){self.busy=false;self.toast("Capture interrupted - try again",now);}}
                android::Event::Imported(bytes)=>{
                    let profile=self.adjusted_profile();
                    let aspect=self.ratio.aspect();
                    let frame=if self.frame_mode{frame_fraction(self.focal_mm as f32)}else{1.0};
                    let dexp=self.dexp_on && self.mode==0;
                    let viewport_aspect=self.preview_aspect();
                    let tx=self.work_tx.clone();let ctx=ctx.clone();self.busy=true;
                    std::thread::spawn(move||{
                        let result=(||->Result<RgbaImage,String>{
                            let source=photo::decode(&bytes)?;
                            if !dexp {return Ok(source);}
                            let source=frame_crop(&source,viewport_aspect,aspect,frame);
                            let mut image=render(&source,&profile,&TexCache::new(),RenderOptions{max_side:2560,aspect,seed:SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64});
                            Ok(image)
                        })();
                        let _=if dexp{tx.send(WorkResult::Layer(result))}else{tx.send(WorkResult::Imported(result))};
                        ctx.request_repaint();
                    });
                }
                android::Event::Error(message)=>{self.toast(message,now);}
                android::Event::Recording(active)=>{self.recording_pending=false;if active && !self.recording{self.recording_since=now;}self.recording=active;}
                // Gallery publication can finish after the next recording starts.
                // Only Event::Recording is authoritative for the shutter and timer.
                android::Event::Video(path, thumbnail) => {
                    let private = thumbnail.as_os_str().is_empty();
                    let thumbnail = (!private && thumbnail.is_file())
                        .then_some(thumbnail);
                    // The user may have opened the gallery while the thumbnail
                    // was being extracted. Update that row instead of duplicating it.
                    let index = if let Some(index) = self.gallery.iter().position(|item| item.video.as_ref() == Some(&path)) {
                        let item = &mut self.gallery[index];
                        if thumbnail.is_some() {
                            item.path = thumbnail;
                            item.tex = None;
                        }
                        index
                    } else {
                        if let Some(viewer) = &mut self.viewer { *viewer += 1; }
                        self.gallery.insert(0, GalleryItem { tex: None, path: thumbnail, video: Some(path) });
                        0
                    };
                    if index == 0 {
                        self.load_gallery_thumb(0, ctx);
                        self.shot_tex = self.gallery[0].tex.clone();
                    }
                    if private {
                        // Keep the publication error from the Java worker visible.
                        if self.toast.as_ref().is_none_or(|toast| toast.until <= now) {
                            self.toast("VIDEO SAVED IN APP", now);
                        }
                    } else {
                        self.toast("VIDEO SAVED", now);
                    }
                }
                android::Event::Back=>self.handle_back(ctx),
            }}
            if self.live && !self.darkroom_open {
                if let Some(color) = android::frame() {
                    if let Some(tex) = self.preview.as_mut() {
                        tex.set(color, TextureOptions::LINEAR);
                    } else {
                        // Lens characteristics are stable for this camera session.
                        self.refresh_lens_info();
                        self.preview = Some(ctx.load_texture("live-camera", color, TextureOptions::LINEAR));
                    }
                }
                if self.level_on { self.level_roll = android::roll(); }
            }
        }
        while let Ok(result)=self.work_rx.try_recv(){
            self.busy=false;
            match result{
                WorkResult::Imported(Ok(image))=>{self.set_source(image,ctx);self.toast("IMPORTED - flip button returns to camera",now);}
                WorkResult::Imported(Err(e))=>self.toast(format!("IMPORT: {e}"),now),
                WorkResult::Layer(Ok(image))=>{
                    let count=self.dexp_layers.len()+1;
                    self.add_dexp_layer(image,ctx);
                    self.flash_until=now+0.12;
                    if count<2{self.toast(format!("DOUBLE EXPOSURE {count}/2"),now);}
                }
                WorkResult::Layer(Err(e))=>self.toast(format!("DOUBLE EXPOSURE: {e}"),now),
                WorkResult::StripFrame(image, date) => {
                    self.flash_until = now + 0.12;
                    self.film_strip_frames.push(image);
                    if self.film_strip_frames.len() == film_strip::SHOTS {
                        self.finish_film_strip(ctx, date);
                    }
                }
                WorkResult::Shot(Ok((image,path,warning)))=>{
                    self.flash_until=now+0.15;
                    if path.is_none(){
                        self.collage.push(image);self.toast(format!("COLLAGE {}/4",self.collage.len()),now);
                        if self.collage.len()==4{self.finish_collage(ctx);}
                    }else{
                        let small=thumbnail(&image);let tex=ctx.load_texture(format!("shot-{}",now),egui::ColorImage::from_rgba_unmultiplied([small.width() as usize,small.height() as usize],small.as_raw()),TextureOptions::LINEAR);
                        self.shot_tex=Some(tex.clone());self.gallery.insert(0,GalleryItem{tex:Some(tex),path,video:None});
                        self.toast(warning.map(|w|format!("Saved privately: {w}")).unwrap_or_else(||"SAVED TO PHOTOS".into()),now);
                    }
                }
                WorkResult::Shot(Err(e))=>self.toast(format!("PHOTO: {e}"),now),
                WorkResult::DoubleExposure(Ok((image,path,warning)))=>{
                    self.flash_until=now+0.15;
                    if let Some(path)=path{
                        let small=thumbnail(&image);let tex=ctx.load_texture(format!("dexp-shot-{now}"),egui::ColorImage::from_rgba_unmultiplied([small.width() as usize,small.height() as usize],small.as_raw()),TextureOptions::LINEAR);
                        self.shot_tex=Some(tex.clone());self.gallery.insert(0,GalleryItem{tex:Some(tex),path:Some(path),video:None});
                        self.toast(warning.map(|w|format!("Saved privately: {w}")).unwrap_or_else(||"DOUBLE EXPOSURE SAVED".into()),now);
                    }
                }
                WorkResult::DoubleExposure(Err(e))=>self.toast(format!("DOUBLE EXPOSURE: {e}"),now),
            }
        }
    }
    fn reload_gallery(&mut self,ctx:&egui::Context){
        let Ok(entries)=std::fs::read_dir(self.output_dir())else{return;};
        self.gallery = gallery_items(entries.filter_map(|entry| {
            let entry = entry.ok()?;
            let meta = entry.metadata().ok()?;
            meta.is_file().then(|| (entry.path(), meta.modified().unwrap_or(UNIX_EPOCH), meta.len()))
        }));
        self.load_gallery_thumb(0,ctx);self.shot_tex=self.gallery.first().and_then(|i|i.tex.clone());
    }
    fn load_gallery_thumb(&mut self,index:usize,ctx:&egui::Context){
        let Some(item)=self.gallery.get_mut(index)else{return;};if item.tex.is_some(){return;}
        let color = if let Some(image) = item.path.as_ref().and_then(|path| image::open(path).ok()) {
            let small = thumbnail(&image.into_rgba8());
            egui::ColorImage::from_rgba_unmultiplied([small.width() as usize,small.height() as usize],small.as_raw())
        } else {
            // Keep the playback target usable and avoid retrying a failed
            // decode on every UI frame. The grid draws PLAY over this tile.
            egui::ColorImage::filled([1, 1], Color32::from_gray(38))
        };
        item.tex = Some(ctx.load_texture(format!("gallery-{index}"), color, TextureOptions::LINEAR));
    }
    fn invalidate_render(&mut self, ctx: &egui::Context) {
        if !self.film_strip_active() {
            self.film_strip_frames.clear();
        }
        self.render_rev = self.render_rev.wrapping_add(1);
        self.preview_key = None;
        if self.live {
            self.sync_film();
        } else {
            self.rebuild_preview(ctx);
        }
    }

    fn draw_advanced(&mut self, ctx: &egui::Context) {
        let mut open = self.advanced_open;
        let mut changed = false;
        egui::Window::new("ADVANCED - ENGINEERING")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Global controls kept from the baseline. The original camera uses the EV/Focal/WB/Timer panels, not this window.");
                changed |= ui.add(egui::Slider::new(&mut self.film_strength, 0.0..=1.0).text("FILM STRENGTH")).changed();
                changed |= ui.add(egui::Slider::new(&mut self.warmth, -1.0..=1.0).text("EXTRA WARMTH")).changed();
                changed |= ui.add(egui::Slider::new(&mut self.saturation, 0.0..=2.0).text("SATURATION")).changed();
                changed |= ui.add(egui::Slider::new(&mut self.grain, 0.0..=2.0).text("GRAIN")).changed();
                changed |= ui.checkbox(&mut self.date_on, "DATE ON PHOTOS").changed();
                changed |= ui.checkbox(&mut self.grid, "GRID").changed();
                changed |= ui.checkbox(&mut self.level_on, "LEVEL").changed();
                if !self.recording
                    && self.collage.is_empty()
                    && ui.button(format!("ASPECT {}", self.ratio.label())).clicked()
                {
                    self.ratio = self.ratio.next();
                    changed = true;
                }
                if ui.button("RESET GLOBAL").clicked() {
                    self.film_strength = 1.0;
                    self.warmth = 0.0;
                    self.saturation = 1.0;
                    self.grain = 1.0;
                    self.ev = 0.0;
                    self.ev_auto = true;
                    self.wb_temp = 5500.0;
                    self.wb_tint = 0.0;
                    self.wb_preset = WbPreset::Manual;
                    changed = true;
                }
            });
        self.advanced_open = open;
        if changed {
            self.invalidate_render(ctx);
            self.save_settings();
        }
    }
}

fn thumbnail(image:&RgbaImage)->RgbaImage{
    image::DynamicImage::ImageRgba8(imageops::thumbnail(image,360,360)).resize_to_fill(200,200,imageops::FilterType::Triangle).to_rgba8()
}

impl eframe::App for DazzApp {
    fn on_exit(&mut self,_gl:Option<&eframe::glow::Context>){
        #[cfg(target_os = "android")]
        android::clear_ui();
        self.save_settings();
    }
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(not(target_os = "android"))]
        { self.desktop_ui(ui); return; }
        #[cfg(target_os = "android")]
        {
        self.poll_media(&ctx);
        self.ensure_preview(&ctx);
        self.draw(ui);
        if let Some(at) = self.settings_save_at {
            let (now, held) = ctx.input(|i| (i.time, i.pointer.any_down() || i.multi_touch().is_some()));
            if !held || now >= at {
                self.save_settings();
            } else {
                ctx.request_repaint_after_secs((at - now) as f32);
            }
        }
        // Frames and JNI callbacks wake egui. Keep a low-frequency fallback
        // for stalled camera streams, permission changes and recording time.
        if (self.live && !self.darkroom_open) || self.busy || self.recording_pending {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        }
    }
}

/// The camera shader outputs opaque RGBA. Copy bottom-up GL rows straight
/// into egui's top-down texture in one pass, without a second full-size image.
#[cfg(any(target_os = "android", test))]
fn preview_from_gl(size: [usize; 2], rgba: &[u8]) -> egui::ColorImage {
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for row in rgba.rchunks_exact(size[0] * 4) {
        pixels.extend(row.chunks_exact(4).map(|p| {
            Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])
        }));
    }
    egui::ColorImage::new(size, pixels)
}

/// JPEG pixels already include the camera's EV step. Preserve only the
/// software correction needed to reach the requested exposure.
#[cfg(any(target_os = "android", test))]
fn remaining_ev(requested: f32, hardware: f32) -> f32 {
    if hardware.is_finite() { requested - hardware } else { requested }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "vcr".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/VCR_OSD_MONO.ttf"
        ))),
    );
    fonts.families.insert(
        FontFamily::Name("vcr".into()),
        vec!["vcr".to_owned(), "ui".to_owned()],
    );
    fonts.font_data.insert("ui".into(),Arc::new(FontData::from_static(include_bytes!("../assets/fonts/UI-Regular.ttf"))));
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0,"ui".into());
    ctx.set_fonts(fonts);
}

fn load_samples() -> Vec<Arc<RgbaImage>> {
    let mut out = Vec::new();
    for i in 1..=8 {
        let Some(file) = Assets::get(&format!("samples/sample{i}.jpg")) else {
            break;
        };
        if let Ok(img) = image::load_from_memory(&file.data) {
            out.push(Arc::new(img.to_rgba8()));
        }
    }
    out
}

fn placeholder_image() -> RgbaImage {
    RgbaImage::from_fn(900, 1200, |x, y| {
        let g = ((x * 255 / 900) as u8).wrapping_add((y * 80 / 1200) as u8);
        image::Rgba([g, g / 2, 120, 255])
    })
}

/// Centre crop used to make the saved image match the inner Frame-mode guide.
/// This is the only crop applied for Frame mode; Camera2 is not cropped a
/// second time by the same fraction.
fn crop_center(image: &RgbaImage, fraction: f32) -> RgbaImage {
    let fraction = fraction.clamp(0.05, 1.0);
    let (w, h) = image.dimensions();
    let nw = ((w as f32 * fraction).round() as u32).clamp(1, w);
    let nh = ((h as f32 * fraction).round() as u32).clamp(1, h);
    let x = (w - nw) / 2;
    let y = (h - nh) / 2;
    imageops::crop_imm(image, x, y, nw, nh).to_image()
}

// Match the displayed viewport first, then its inner output guide. Cropping
// before grading keeps film borders attached to the final photograph.
fn frame_crop(image: &RgbaImage, viewport: f32, output: f32, fraction: f32) -> RgbaImage {
    let (w,h)=image.dimensions();
    let visible_w=(w as f32).min(h as f32*viewport);
    let visible_h=(h as f32).min(w as f32/viewport);
    let crop_w=visible_w.min(visible_h*output)*fraction.clamp(0.05,1.0);
    let crop_h=visible_h.min(visible_w/output)*fraction.clamp(0.05,1.0);
    let nw=(crop_w.round() as u32).clamp(1,w);
    let nh=(crop_h.round() as u32).clamp(1,h);
    imageops::crop_imm(image,(w-nw)/2,(h-nh)/2,nw,nh).to_image()
}

#[cfg(test)]
mod capture_tests {
    use super::*;

    #[test]
    fn gallery_keeps_movies_without_thumbnails_and_ignores_unfinished_files() {
        let files = [
            ("VIDEO_A.jpg", 8, 2), ("VIDEO_B.mp4", 6, 20), ("VIDEO_A.mp4", 4, 20),
            ("photo.jpg", 5, 4), ("pending-recording.tmp", 9, 12), ("empty.mp4", 7, 0),
        ].map(|(name, seconds, len)| {
            (PathBuf::from(name), UNIX_EPOCH + std::time::Duration::from_secs(seconds), len)
        });
        let items = gallery_items(files);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].video, Some(PathBuf::from("VIDEO_B.mp4")));
        assert!(items[0].path.is_none());
        assert!(items[1].video.is_none());
        assert_eq!(items[1].path, Some(PathBuf::from("photo.jpg")));
        assert_eq!(items[2].video, Some(PathBuf::from("VIDEO_A.mp4")));
        assert_eq!(items[2].path, Some(PathBuf::from("VIDEO_A.jpg")));
    }

    #[test]
    fn gl_preview_preserves_channels_and_reverses_only_rows() {
        let data = [
            255, 0, 0, 255, 0, 255, 0, 255,
            0, 0, 255, 255, 42, 51, 63, 255,
        ];
        let image = preview_from_gl([2, 2], &data);
        assert_eq!(image.size, [2, 2]);
        assert_eq!(image.pixels, [
            Color32::BLUE, Color32::from_rgb(42, 51, 63), Color32::RED, Color32::GREEN,
        ]);
    }

    #[test]
    fn jpeg_exposure_only_adds_the_residual_ev() {
        for (requested, hardware) in [(1.0, 1.0), (-1.25, -1.0), (2.5, 2.0), (-1.0, 0.0)] {
            let residual = remaining_ev(requested, hardware);
            assert!((hardware.exp2() * residual.exp2() - requested.exp2()).abs() < 1e-5);
        }
        assert_eq!(remaining_ev(1.5, f32::NAN), 1.5);
    }

    #[test]
    fn bright_chart_is_visible_through_slide_p_and_fisheye() {
        let source = RgbaImage::from_pixel(240, 180, image::Rgba([128, 128, 128, 255]));
        let cache = TexCache::new();
        let opts = RenderOptions::default();
        for key in ["slidep", "paf", "fisheye"] {
            let profile = PROFILES.iter().find(|p| p.key == key).unwrap();
            let image = render(&source, profile, &cache, opts);
            let mut unmasked = *profile;
            unmasked.grade.mask = None;
            let reference = render(&source, &unmasked, &cache, opts).get_pixel(120, 90)[0];
            let center = image.get_pixel(120, 90)[0];
            assert!(center > 80 && center.abs_diff(reference) <= 3, "{key}: {center} vs {reference}");
            if key == "fisheye" {
                assert_eq!(image.get_pixel(0, 0).0, [0, 0, 0, 255]);
                assert_eq!(image.get_pixel(12, 90).0, [0, 0, 0, 255]);
            }
        }
        let mut slide = *PROFILES.iter().find(|p| p.key == "slidep").unwrap();
        let pixels = [-1.0, 0.0, 1.0].map(|ev| {
            slide.grade.exposure_ev = ev;
            render(&source, &slide, &cache, opts).get_pixel(120, 90)[0]
        });
        assert!(pixels.windows(2).all(|pair| pair[0] + 20 < pair[1]), "{pixels:?}");
    }

    #[test]
    fn d_slide_contains_photo_inside_its_card() {
        let source = RgbaImage::from_pixel(512, 384, image::Rgba([0, 255, 0, 255]));
        let mut profile = PROFILES[0];
        profile.grade.frame = Some("dslide_frame01.png");
        let finished = render(&source, &profile, &TexCache::new(), RenderOptions::default());
        let (width, height) = finished.dimensions();
        assert_eq!(finished.get_pixel(width / 2, height / 2).0, [0, 255, 0, 255]);
        let card = finished.get_pixel(width / 2, height / 8).0;
        assert!(card[0] > 80 && card[1] < 240);
        assert!(finished.enumerate_pixels().all(|(_, y, p)| {
            p[1] < 240 || (y > height / 4 && y < height * 3 / 4)
        }));
    }

    #[test]
    fn film_strip_fills_three_windows_in_capture_order() {
        let frame = TexCache::new().rgba(film_strip::FRAME).unwrap();
        let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        let images = colors.map(|color| RgbaImage::from_pixel(480, 640, image::Rgba(color)));
        assert!(film_strip::compose(&images[..2], &frame, 900).is_err());
        let output = film_strip::compose(&images, &frame, 900).unwrap();
        assert_eq!(output.height(), 900);
        for (i, color) in colors.iter().enumerate() {
            let y = (2 * i as u32 + 1) * output.height() / 6;
            assert_eq!(&output.get_pixel(output.width() / 2, y).0, color);
        }
        assert!(output.get_pixel(output.width() / 2, output.height() / 3)[0] < 100);
    }

    #[cfg(not(target_os="android"))]
    #[test]
    #[ignore = "Writes fixtures for the Android GPU integration harness"]
    fn write_gpu_catalog() {
        let directory=PathBuf::from(std::env::var_os("RUSTCAM_GPU_FIXTURES").expect("fixture path"));
        std::fs::create_dir_all(directory.join("tex")).unwrap();
        let cache=TexCache::new();let mut fixtures=Vec::new();
        for original in PROFILES {
            for strength in [0.0,0.5,1.0] {
                let g=original.grade.with_strength(strength);
                let names=[g.grain,g.vignette,g.leak,g.mask,g.frame];
                let mut has=[0.0;5];
                for (i,name) in names.iter().enumerate(){if let Some(name)=name{
                    let bytes=Assets::get(&format!("tex/{name}")).unwrap();
                    std::fs::write(directory.join("tex").join(name),&bytes.data).unwrap();has[i]=1.0;
                }}
                let alpha=g.frame.and_then(|n|cache.rgba(n)).is_some_and(|img|img.pixels().any(|p|p[3]<250));
                let mask_alpha=g.mask.and_then(|n|cache.rgba(n)).is_some_and(|img|img.pixels().any(|p|p[3]<250));
                fixtures.push(serde_json::json!({"key":original.key,"strength":strength,"textures":names,"uniforms":g.gpu_uniforms(has,alpha,mask_alpha).to_vec()}));
            }
        }
        std::fs::write(directory.join("catalog.json"),serde_json::to_vec(&fixtures).unwrap()).unwrap();
        std::fs::write(directory.join("film.glsl"),include_str!("film.glsl")).unwrap();
    }

    #[test]
    fn every_profile_and_accessory_renders_and_zero_strength_is_neutral() {
        let source=RgbaImage::from_fn(96,128,|x,y|image::Rgba([(x*255/95) as u8,(y*255/127) as u8,((x+y)*255/222) as u8,255]));
        let cache=TexCache::new();let opts=RenderOptions{max_side:128,aspect:0.75,seed:5};
        let neutral=render(&source,&Profile{grade:dazz_core::Grade::NEUTRAL,..PROFILES[0]},&cache,opts);
        let mut combinations=0;
        for original in PROFILES {
            for name in [original.grade.grain,original.grade.vignette,original.grade.leak,original.grade.mask,original.grade.frame].into_iter().flatten() {
                assert!(cache.rgba(name).is_some(),"{}: missing/corrupt texture {name}",original.key);
            }
            for accessory in [None,Some("ndfilter"),Some("fisheyew"),Some("flashc"),Some("prism"),Some("stars")] {
                let mut profile=*original;
                if let Some(key)=accessory {profile.grade=profile.grade.with_accessory(PROFILES.iter().find(|p|p.key==key).unwrap().grade);}
                profile.grade.frame=None;profile.grade.mask=None;
                for strength in [0.0,0.5,1.0] {
                    let mut p=profile;p.grade=p.grade.with_strength(strength);
                    let output=render(&source,&p,&cache,opts);
                    assert_eq!(output.dimensions(),source.dimensions(),"{} {accessory:?}",p.key);
                    assert!(output.pixels().all(|p|p[3]==255));
                    if strength==0.0 {assert_eq!(output,neutral,"zero strength: {} {accessory:?}",p.key);}
                    combinations+=1;
                }
            }
        }
        eprintln!("Validated {combinations} profile/accessory/strength combinations");
    }

    /// Colour chart: hue sweep across, brightness down, plus bright lamps.
    fn chart() -> RgbaImage {
        RgbaImage::from_fn(240, 320, |x, y| {
            let hue = x as f32 / 240.0 * 6.0;
            let v = 1.0 - y as f32 / 320.0;
            let c = |o: f32| ((hue - o).rem_euclid(6.0) - 3.0).abs().clamp(1.0, 2.0) - 1.0;
            let (r, g, b) = (c(0.0), c(2.0), c(4.0));
            let sat = 0.65;
            let px = |k: f32| ((v * (1.0 - sat + sat * k)) * 255.0).round() as u8;
            let lamp = (x as i32 - 60).pow(2) + (y as i32 - 50).pow(2) < 25 || (x as i32 - 180).pow(2) + (y as i32 - 120).pow(2) < 25;
            if lamp { image::Rgba([255, 255, 255, 255]) } else { image::Rgba([px(r), px(g), px(b), 255]) }
        })
    }

    #[test]
    fn every_camera_looks_different_from_every_other() {
        let source = chart();
        let cache = TexCache::new();
        let opts = RenderOptions { max_side: 320, aspect: 0.75, seed: 9 };
        let cameras: Vec<_> = PROFILES.iter().filter(|p| settings::camera_group(p.key) != "ACCESSORY").collect();
        // Compare 24x32 averages so grain does not count as a difference.
        let looks: Vec<Vec<f32>> = cameras.iter().map(|p| {
            let mut p = **p;
            p.grade.frame = None;
            p.grade.mask = None;
            let out = render(&source, &p, &cache, opts);
            imageops::resize(&out, 24, 32, imageops::FilterType::Triangle)
                .pixels().flat_map(|q| [q[0] as f32, q[1] as f32, q[2] as f32]).collect()
        }).collect();
        // Unfiltered cameras may resemble each other, but not any film camera.
        let passthrough = |key: &str| matches!(key, "original" | "voriginal" | "submit");
        let mut closest = Vec::new();
        for i in 0..cameras.len() {
            for j in i + 1..cameras.len() {
                if passthrough(cameras[i].key) && passthrough(cameras[j].key) { continue; }
                let d = looks[i].iter().zip(&looks[j]).map(|(a, b)| (a - b).abs()).sum::<f32>() / looks[i].len() as f32;
                closest.push((d, cameras[i].key, cameras[j].key));
            }
        }
        closest.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (d, a, b) in &closest[..8] { eprintln!("{a:>9} vs {b:<9} mean |Δ| = {d:.2}"); }
        let (d, a, b) = closest[0];
        assert!(d >= 4.0, "{a} and {b} render almost the same picture (mean |Δ| {d:.2}/255)");
    }

    #[test]
    fn star_creates_rays_and_prism_creates_displaced_images() {
        let mut source=RgbaImage::from_pixel(256,256,image::Rgba([0,0,0,255]));
        for y in 126..131 {for x in 126..131 {source.put_pixel(x,y,image::Rgba([255,255,255,255]));}}
        let opts=RenderOptions{max_side:256,aspect:1.0,seed:5};
        let star=Profile{grade:dazz_core::Grade{star:1.0,..dazz_core::Grade::NEUTRAL},..PROFILES[0]};
        let output=render(&source,&star,&dazz_core::render::NoTextures,opts);
        assert!(output.get_pixel(133,133)[0]>0,"No diagonal ray around the highlight");
        let prism=Profile{grade:dazz_core::Grade{prism:1.0,..dazz_core::Grade::NEUTRAL},..PROFILES[0]};
        let output=render(&source,&prism,&TexCache::new(),opts);
        assert!(output.enumerate_pixels().any(|(x,y,p)|source.get_pixel(x,y)[0]==0 && p[0]>0),"No displaced prism image");
    }

    #[test]
    fn saved_crop_matches_inner_guide() {
        let source=RgbaImage::from_fn(400,600,|x,y|image::Rgba([(x/2) as u8,(y/3) as u8,0,255]));
        let out=frame_crop(&source,0.85,1.0,0.6);
        assert_eq!(out.dimensions(),(240,240));
        assert_eq!(out.get_pixel(0,0),source.get_pixel(80,180));
        assert_eq!(out.get_pixel(239,239),source.get_pixel(319,419));
    }

    #[test]
    fn real_inst_sq_frame_preserves_card_shape_and_hides_outer_photo() {
        let source=RgbaImage::from_pixel(400,400,image::Rgba([240,20,20,255]));
        for key in ["instsq","instsqc"] {
            // Inst SQ is monochrome film; this test checks the card shape, so keep colour.
            let mut profile=*PROFILES.iter().find(|p|p.key==key).unwrap();profile.grade.matrix=dazz_core::profile::IDENTITY;let profile=&profile;
            let out=render(&source,profile,&TexCache::new(),RenderOptions{max_side:800,aspect:1.0,seed:5});
            let aspect=out.width() as f32/out.height() as f32;
            assert!((aspect-907.0/1083.0).abs()<0.01,"{key}: {aspect}");
            let is_red=|p:&image::Rgba<u8>|p[0] as u16>p[1] as u16*2&&p[0] as u16>p[2] as u16*2;
            assert!(is_red(out.get_pixel(out.width()/2,out.height()/2)));
            for x in 0..out.width() {assert!(!is_red(out.get_pixel(x,0)));assert!(!is_red(out.get_pixel(x,out.height()-1)));}
            for y in 0..out.height() {assert!(!is_red(out.get_pixel(0,y)));assert!(!is_red(out.get_pixel(out.width()-1,y)));}
        }
    }
}

fn fit_rect(area: Rect, aspect: f32) -> Rect {    if aspect <= 0.0 {
        return area;
    }
    let area_aspect = area.width() / area.height().max(1.0);
    let size = if area_aspect > aspect {
        vec2(area.height() * aspect, area.height())
    } else {
        vec2(area.width(), area.width() / aspect)
    };
    Rect::from_center_size(area.center(), size)
}

fn rounded_color_image(img: &egui::ColorImage, radius: f32) -> egui::ColorImage {
    let [w, h] = [img.size[0], img.size[1]];
    let mut data = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let px = img.pixels[y * w + x];
            let dx = if (x as f32) < radius {
                radius - x as f32
            } else if (x as f32) > w as f32 - radius {
                x as f32 - (w as f32 - radius)
            } else {
                0.0
            };
            let dy = if (y as f32) < radius {
                radius - y as f32
            } else if (y as f32) > h as f32 - radius {
                y as f32 - (h as f32 - radius)
            } else {
                0.0
            };
            let a = if dx > 0.0 && dy > 0.0 {
                let d = (dx * dx + dy * dy).sqrt();
                if d <= radius {
                    255
                } else if d >= radius + 1.0 {
                    0
                } else {
                    ((radius + 1.0 - d) * 255.0) as u8
                }
            } else {
                255
            };
            data.extend_from_slice(&[px.r(), px.g(), px.b(), a]);
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([w, h], &data)
}

// ------------------------------------------------------------------ icons

fn draw_close(p: &Painter, c: Pos2, s: f32, color: Color32) {
    p.line_segment([c + vec2(-s, -s), c + vec2(s, s)], Stroke::new(1.4, color));
    p.line_segment([c + vec2(-s, s), c + vec2(s, -s)], Stroke::new(1.4, color));
}

fn draw_back(p: &Painter, c: Pos2, s: f32, color: Color32) {
    p.line_segment([c + vec2(s * 0.4, -s), c + vec2(-s * 0.6, 0.0)], Stroke::new(1.5, color));
    p.line_segment([c + vec2(-s * 0.6, 0.0), c + vec2(s * 0.4, s)], Stroke::new(1.5, color));
}

// ------------------------------------------------------------------ android

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    if let Err(error)=android::bind_activity(app.vm_as_ptr(),app.activity_as_ptr()){log::error!("Android bridge initialization: {error}");}
    let data_dir = app.internal_data_path();
    let options = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Dazz Cam",
        options,
        Box::new(move |cc| Ok(Box::new(DazzApp::new(cc, data_dir.clone())))),
    );
}

pub fn desktop_options() -> eframe::NativeOptions {
    #[cfg(not(target_os="android"))]
    let saved=SavedState::load(&desktop::data_directory().join("settings.txt"));
    #[cfg(target_os="android")]
    let saved=SavedState::default();
    let args:Vec<_>=std::env::args().collect();
    let dimensions=args.iter().position(|arg|arg=="--window-size").and_then(|i|args.get(i+1))
        .and_then(|s|s.split_once('x')).and_then(|(w,h)|Some((w.parse::<f32>().ok()?,h.parse::<f32>().ok()?)))
        .unwrap_or((saved.f32("desktop.width",1280.0),saved.f32("desktop.height",820.0)));
    let mut viewport=egui::ViewportBuilder::default().with_inner_size([dimensions.0.max(560.0),dimensions.1.max(440.0)])
        .with_min_inner_size([560.0,440.0]).with_clamp_size_to_monitor_size(true).with_title("Rust Cam Studio");
    if let Ok(icon)=image::load_from_memory(include_bytes!("../../../desktop/RustCam.png")) {
        let rgba=icon.resize(128,128,imageops::FilterType::Lanczos3).to_rgba8();
        viewport=viewport.with_icon(egui::IconData{width:rgba.width(),height:rgba.height(),rgba:rgba.into_raw()});
    }
    eframe::NativeOptions {
        viewport,
        ..Default::default()
    }
}

#[cfg(not(target_os="android"))]
pub use desktop::data_directory as desktop_data_directory;
#[cfg(not(target_os="android"))]
pub use desktop::render_cli as desktop_render_cli;
