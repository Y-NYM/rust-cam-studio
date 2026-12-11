//! CPU film-simulation pipeline.
//!
//! Full-resolution photo processing. Live Android preview/video use the GPU.

use std::sync::{Arc, Weak};

use image::{imageops, RgbaImage};

use crate::profile::{Grade, Profile, FISHEYE_APERTURE, IDENTITY};

/// Supplies decoded textures (grain, vignette, frames, leaks) by file name.
pub trait Textures {
    fn rgba(&self, name: &str) -> Option<Arc<RgbaImage>>;

    fn has_alpha(&self, _name: &str, image: &RgbaImage) -> bool {
        has_alpha(image)
    }

    fn instant_frame(&self, name: &str) -> Option<Arc<InstantFrame>> {
        self.rgba(name).and_then(InstantFrame::new).map(Arc::new)
    }
}

/// Empty provider, useful for tests and for the `ORIGINAL` profile.
pub struct NoTextures;

impl Textures for NoTextures {
    fn rgba(&self, _name: &str) -> Option<Arc<RgbaImage>> {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    /// Longest output side in pixels.
    pub max_side: u32,
    /// Output aspect ratio (width / height). `0.0` keeps the source ratio.
    pub aspect: f32,
    /// Changes grain/leak placement without touching the grade.
    pub seed: u64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { max_side: 1000, aspect: 0.0, seed: 7 }
    }
}

/// Render `src` through `profile`.
pub fn render(
    src: &RgbaImage,
    profile: &Profile,
    tex: &dyn Textures,
    opts: RenderOptions,
) -> RgbaImage {
    render_with_resize(src, profile, tex, opts, imageops::FilterType::Lanczos3)
}

/// Render the same recipe with a cheaper resize for moving camera frames.
pub fn render_live(src: &RgbaImage, profile: &Profile, tex: &dyn Textures, opts: RenderOptions) -> RgbaImage {
    render_with_resize(src, profile, tex, opts, imageops::FilterType::Triangle)
}

fn render_with_resize(
    src: &RgbaImage,
    profile: &Profile,
    tex: &dyn Textures,
    opts: RenderOptions,
    filter: imageops::FilterType,
) -> RgbaImage {
    let aspect = if opts.aspect > 0.0 {
        opts.aspect
    } else {
        src.width() as f32 / src.height().max(1) as f32
    };
    let img = downscale(crop_to_aspect(src, aspect), opts.max_side.max(32), filter);

    let grade = &profile.grade;
    if *grade == Grade::NEUTRAL || img.is_empty() {
        return img.into_owned();
    }
    let img = img.into_owned();
    let (w, h) = img.dimensions();
    let (wu, hu) = (w as usize, h as usize);

    // 1. Scene light (linear) through the lens.
    let mut px = to_linear(&img);
    let alpha = if grade.fisheye > 0.001 || grade.ca.abs() > 0.01 {
        let warped = lens_geometry(&px, &img, grade);
        px = warped.0;
        warped.1
    } else {
        None
    };
    if grade.parallax > 0.0 {
        parallax(&mut px, wu, hu, grade.parallax);
    }
    lens_effects(&mut px, w, h, grade);
    if grade.soft > 0.0 {
        soften(&mut px, wu, hu, grade.soft);
    }
    if grade.corner_soft > 0.0 {
        corner_soften(&mut px, wu, hu, grade.corner_soft);
    }
    if grade.bloom > 0.0 {
        bloom(&mut px, wu, hu, grade.bloom, grade.bloom_threshold);
    }

    // 2. Exposure: user EV + recipe stops, frame flicker, on-camera flash.
    let mut gain = grade.exposure_gain();
    if grade.flicker > 0.0 {
        gain *= (grade.flicker * (hash01(opts.seed as u32, 0x51, 0x7) * 2.0 - 1.0)).exp2();
    }
    apply_light(&mut px, wu, hu, gain, grade.flash);

    // 3. Capture medium: spectral response, white balance, halation, smear.
    apply_response(&mut px, grade);
    if grade.halation > 0.0 {
        halation(&mut px, wu, hu, grade.halation);
    }
    if grade.smear > 0.0 {
        ccd_smear(&mut px, wu, hu, grade.smear);
    }

    // 4. Characteristic curve and print grade (display space).
    apply_tone(&mut px, grade);

    // 5. In-camera / tape processing.
    if grade.sharpen > 0.0 {
        sharpen(&mut px, wu, hu, grade.sharpen);
    }
    if grade.chroma_blur > 0.01 {
        chroma_bandwidth(&mut px, wu, hu, grade.chroma_blur);
    }
    if grade.chroma.abs() > 0.01 {
        chroma_shift(&mut px, wu, hu, grade.chroma);
    }
    if grade.tape > 0.0 {
        tape(&mut px, wu, hu, grade.tape, opts.seed);
    }

    // 6. Grain, noise and print overlays.
    apply_grain(&mut px, w, h, grade, tex, opts.seed);
    if grade.noise > 0.0 {
        sensor_noise(&mut px, w, h, grade.noise, opts.seed);
    }
    apply_vignette(&mut px, w, h, grade, tex);
    apply_leak(&mut px, w, h, grade, tex, opts.seed);
    apply_mask(&mut px, w, h, grade, tex);
    let instant_frame = grade.frame
        .filter(|name| matches!(*name, "instsq_frame01.png" | "instc_frame01.png" | "dslide_frame01.png"))
        .and_then(|name| tex.instant_frame(name));
    if instant_frame.is_none() {
        apply_frame(&mut px, w, h, grade, tex);
    }
    apply_scanlines(&mut px, w, h, grade.scanlines);

    let image = from_f32(px, &img, alpha.as_deref());
    instant_frame.and_then(|frame| compose_instant_frame(&image, &frame, opts.max_side))
        .unwrap_or(image)
}

// The instant-print PNG has two transparent regions: its photo window and
// padding outside the paper. Only the enclosed region may reveal the photo.
pub struct InstantFrame {
    texture: Arc<RgbaImage>,
    outside: Vec<bool>,
    paper: (u32, u32, u32, u32),
    window: (u32, u32, u32, u32),
}

impl InstantFrame {
pub fn new(frame: Arc<RgbaImage>) -> Option<Self> {
    let (fw, fh) = frame.dimensions();
    if fw == 0 || fh == 0 { return None; }
    let mut outside = vec![false; (fw * fh) as usize];
    let mut queue = std::collections::VecDeque::new();
    for y in 0..fh { for x in 0..fw {
        if (x == 0 || y == 0 || x + 1 == fw || y + 1 == fh) && frame.get_pixel(x,y)[3] < 128 {
            outside[(y*fw+x) as usize] = true;
            queue.push_back((x,y));
        }
    }}
    while let Some((x,y)) = queue.pop_front() {
        for (nx,ny) in [(x.wrapping_sub(1),y),(x+1,y),(x,y.wrapping_sub(1)),(x,y+1)] {
            if nx < fw && ny < fh {
                let index = (ny*fw+nx) as usize;
                if !outside[index] && frame.get_pixel(nx,ny)[3] < 128 {
                    outside[index] = true;
                    queue.push_back((nx,ny));
                }
            }
        }
    }
    let mut paper = (fw,fh,0,0);
    let mut window = (fw,fh,0,0);
    for (x,y,pixel) in frame.enumerate_pixels() {
        if pixel[3] > 0 {
            paper.0=paper.0.min(x);paper.1=paper.1.min(y);paper.2=paper.2.max(x+1);paper.3=paper.3.max(y+1);
        }
        if pixel[3] < 128 && !outside[(y*fw+x) as usize] {
            window.0=window.0.min(x);window.1=window.1.min(y);window.2=window.2.max(x+1);window.3=window.3.max(y+1);
        }
    }
    if paper.2 <= paper.0 || paper.3 <= paper.1 || window.2 <= window.0 || window.3 <= window.1 { return None; }
    Some(Self { texture: frame, outside, paper, window })
}
}

fn compose_instant_frame(photo: &RgbaImage, layout: &InstantFrame, max_side: u32) -> Option<RgbaImage> {
    let InstantFrame { texture: frame, outside, paper, window } = layout;
    let (fw, fh) = frame.dimensions();
    let (pw,ph) = (paper.2-paper.0,paper.3-paper.1);
    let (ww,wh) = (window.2-window.0,window.3-window.1);
    let photo = crop_to_aspect(photo, ww as f32 / wh as f32);
    let scale = (photo.width() as f32 / ww as f32)
        .min(photo.height() as f32 / wh as f32)
        .min(max_side.max(1) as f32 / pw.max(ph) as f32);
    let (w,h) = (((pw as f32*scale).round() as u32).max(1),((ph as f32*scale).round() as u32).max(1));
    Some(RgbaImage::from_fn(w,h,|x,y| {
        let tx=paper.0 as f32+x as f32/(w-1).max(1) as f32*(pw-1) as f32;
        let ty=paper.1 as f32+y as f32/(h-1).max(1) as f32*(ph-1) as f32;
        let overlay=sample_tex(frame,tx/(fw-1).max(1) as f32,ty/(fh-1).max(1) as f32);
        let inside=tx>=window.0 as f32-1.0 && tx<=window.2 as f32
            && ty>=window.1 as f32-1.0 && ty<=window.3 as f32
            && !outside[(ty.round() as u32*fw+tx.round() as u32) as usize];
        let base=if inside {sample_tex(&photo,(tx-window.0 as f32)/(ww-1).max(1) as f32,(ty-window.1 as f32)/(wh-1).max(1) as f32)} else {[0.0;4]};
        let mut rgba=[0,0,0,255];
        for i in 0..3 {rgba[i]=((base[i]*(1.0-overlay[3])+overlay[i]*overlay[3])*255.0).round().clamp(0.0,255.0) as u8;}
        image::Rgba(rgba)
    }))
}

pub(crate) fn crop_to_aspect(src: &RgbaImage, aspect: f32) -> std::borrow::Cow<'_, RgbaImage> {
    let (w, h) = src.dimensions();
    let current = w as f32 / h.max(1) as f32;
    if (current - aspect).abs() < 0.001 {
        return std::borrow::Cow::Borrowed(src);
    }
    if current > aspect {
        let nw = ((h as f32) * aspect).round().max(1.0) as u32;
        let x = (w - nw) / 2;
        std::borrow::Cow::Owned(imageops::crop_imm(src, x, 0, nw, h).to_image())
    } else {
        let nh = ((w as f32) / aspect).round().max(1.0) as u32;
        let y = (h - nh) / 2;
        std::borrow::Cow::Owned(imageops::crop_imm(src, 0, y, w, nh).to_image())
    }
}

fn downscale(img: std::borrow::Cow<'_, RgbaImage>, max_side: u32, filter: imageops::FilterType) -> std::borrow::Cow<'_, RgbaImage> {
    let (w, h) = img.dimensions();
    let longest = w.max(h);
    if longest <= max_side {
        return img;
    }
    let scale = max_side as f32 / longest as f32;
    let nw = ((w as f32) * scale).round().max(1.0) as u32;
    let nh = ((h as f32) * scale).round().max(1.0) as u32;
    std::borrow::Cow::Owned(imageops::resize(img.as_ref(), nw, nh, filter))
}

fn from_f32(px: Vec<[f32; 3]>, source: &RgbaImage, alpha: Option<&[u8]>) -> RgbaImage {
    let mut out = Vec::with_capacity(px.len() * 4);
    for (i, (c, input)) in px.into_iter().zip(source.pixels()).enumerate() {
        out.push((c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        out.push((c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        out.push((c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        out.push(alpha.map_or(input[3], |values| values[i]));
    }
    RgbaImage::from_raw(source.width(), source.height(), out).expect("image buffer size")
}

#[inline]
fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

#[inline]
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn box_blur<const N: usize>(src: &[[f32; N]], w: usize, h: usize, radius: usize) -> Vec<[f32; N]> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![[0.0f32; N]; src.len()];
    let mut out = vec![[0.0f32; N]; src.len()];
    let norm = 1.0 / (radius * 2 + 1) as f32;

    for y in 0..h {
        let row = y * w;
        let mut sum = [0.0f32; N];
        for k in 0..=radius {
            let x = k.min(w - 1);
            for i in 0..N {
                sum[i] += src[row + x][i];
            }
        }
        for i in 0..N { sum[i] += src[row][i] * radius as f32; }
        for x in 0..w {
            for i in 0..N {
                tmp[row + x][i] = sum[i] * norm;
            }
            let add = (x + radius + 1).min(w - 1);
            let sub = x.saturating_sub(radius);
            for i in 0..N {
                sum[i] += src[row + add][i] - src[row + sub][i];
            }
        }
    }

    // Keep a running sum per column while visiting the pixels in row order.
    let mut sums = vec![[0.0f32; N]; w];
    for k in 0..=radius {
        let row = k.min(h - 1) * w;
        for (sum, src) in sums.iter_mut().zip(&tmp[row..][..w]) {
            for i in 0..N { sum[i] += src[i]; }
        }
    }
    for (sum, src) in sums.iter_mut().zip(&tmp[..w]) {
        for i in 0..N { sum[i] += src[i] * radius as f32; }
    }
    for (y, row) in out.chunks_exact_mut(w).enumerate() {
        let add = (y + radius + 1).min(h - 1) * w;
        let sub = y.saturating_sub(radius) * w;
        let incoming = &tmp[add..][..w];
        let outgoing = &tmp[sub..][..w];
        for (((out, sum), incoming), outgoing) in row.iter_mut().zip(&mut sums).zip(incoming).zip(outgoing) {
            for i in 0..N {
                out[i] = sum[i] * norm;
                sum[i] += incoming[i] - outgoing[i];
            }
        }
    }
    out
}

fn sample_tex(t: &RgbaImage, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = t.dimensions();
    if w == 0 || h == 0 {
        return [0.0; 4];
    }
    let x = u.clamp(0.0, 1.0) * (w - 1) as f32;
    let y = v.clamp(0.0, 1.0) * (h - 1) as f32;
    bilinear(t, x, y)
}

fn bilinear(t: &RgbaImage, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = t.dimensions();
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let px = |xx: i32, yy: i32| -> [f32; 4] {
        let xx = xx.clamp(0, w as i32 - 1) as u32;
        let yy = yy.clamp(0, h as i32 - 1) as u32;
        let p = t.get_pixel(xx, yy);
        [
            p[0] as f32 / 255.0,
            p[1] as f32 / 255.0,
            p[2] as f32 / 255.0,
            p[3] as f32 / 255.0,
        ]
    };
    let a = px(x0, y0);
    let b = px(x0 + 1, y0);
    let c = px(x0, y0 + 1);
    let d = px(x0 + 1, y0 + 1);
    let mut out = [0.0; 4];
    for i in 0..4 {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bot = c[i] + (d[i] - c[i]) * fx;
        out[i] = top + (bot - top) * fy;
    }
    out
}

fn has_alpha(t: &RgbaImage) -> bool {
    t.pixels().any(|p| p[3] < 250)
}

fn apply_vignette(px: &mut [[f32; 3]], w: u32, h: u32, g: &Grade, tex: &dyn Textures) {
    if g.vignette_amount <= 0.0 {
        return;
    }
    let ww = w as f32;
    let hh = h as f32;
    if let Some(t) = g.vignette.and_then(|name| tex.rgba(name)) {
        let amount = g.vignette_amount.clamp(0.0, 1.0);
        if t.is_empty() {
            for c in px {
                for v in c { *v *= 1.0 - amount; }
            }
            return;
        }
        let plane = LumaPlane::of(&t);
        let columns: Vec<_> = (0..w)
            .map(|x| SampleAxis::uv(x as f32 / (ww - 1.0).max(1.0), plane.w - 1))
            .collect();
        for (y, row) in px.chunks_exact_mut(w as usize).enumerate() {
            let rows = plane.rows(SampleAxis::uv(y as f32 / (hh - 1.0).max(1.0), plane.h - 1));
            for (c, &x) in row.iter_mut().zip(&columns) {
                let f = 1.0 - amount * (1.0 - rows.sample(x));
                for v in c { *v *= f; }
            }
        }
        return;
    }
    let amount = g.vignette_amount;
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f32 / ww - 0.5) * 2.0;
            let dy = (y as f32 / hh - 0.5) * 2.0;
            let d = (dx * dx + dy * dy).sqrt() / std::f32::consts::SQRT_2;
            let f = 1.0 - amount * smoothstep(0.35, 1.0, d);
            let c = &mut px[(y * w + x) as usize];
            c[0] *= f;
            c[1] *= f;
            c[2] *= f;
        }
    }
}

fn apply_leak(
    px: &mut [[f32; 3]],
    w: u32,
    h: u32,
    g: &Grade,
    tex: &dyn Textures,
    seed: u64,
) {
    let (Some(name), amount) = (g.leak, g.leak_amount) else {
        return;
    };
    if amount <= 0.0 {
        return;
    }
    let Some(t) = tex.rgba(name) else {
        return;
    };
    if t.is_empty() { return; }
    let ww = w as f32;
    let hh = h as f32;
    let ox = (seed % 313) as f32 * 0.031;
    let oy = (seed % 173) as f32 * 0.019;
    let (tw, th) = (t.width() as usize, t.height() as usize);
    let stride = tw * 4;
    let pixels = t.as_raw();
    let columns: Vec<_> = (0..w)
        .map(|x| SampleAxis::tiled(x as f32 / ww + ox, tw - 1))
        .collect();
    for (y, row) in px.chunks_exact_mut(w as usize).enumerate() {
        let y = SampleAxis::tiled(y as f32 / hh + oy, th - 1);
        let top = &pixels[y.lo * stride..][..stride];
        let bottom = &pixels[y.hi * stride..][..stride];
        for (color, &x) in row.iter_mut().zip(&columns) {
            let a = &top[x.lo * 4..][..4];
            let b = &top[x.hi * 4..][..4];
            let c = &bottom[x.lo * 4..][..4];
            let d = &bottom[x.hi * 4..][..4];
            for i in 0..3 {
                let top = interpolate(a[i] as f32 / 255.0, b[i] as f32 / 255.0, x.frac);
                let bottom = interpolate(c[i] as f32 / 255.0, d[i] as f32 / 255.0, x.frac);
                let leak = interpolate(top, bottom, y.frac);
                color[i] = 1.0 - (1.0 - color[i]) * (1.0 - leak * amount);
            }
        }
    }
}

fn apply_mask(px: &mut [[f32; 3]], w: u32, h: u32, g: &Grade, tex: &dyn Textures) {
    let Some(name) = g.mask else {
        return;
    };
    let Some(t) = tex.rgba(name) else {
        return;
    };
    let strength = g.mask_strength.clamp(0.0, 1.0);
    if strength <= 0.0 {
        return;
    }
    let alpha = tex.has_alpha(name, &t);
    let ww = w as f32;
    let hh = h as f32;
    let (scale_x, scale_y) = if name == FISHEYE_APERTURE {
        ((ww / hh).max(1.0), (hh / ww).max(1.0))
    } else {
        (1.0, 1.0)
    };
    for y in 0..h {
        for x in 0..w {
            let u = 0.5 + (x as f32 / (ww - 1.0).max(1.0) - 0.5) * scale_x;
            let v = 0.5 + (y as f32 / (hh - 1.0).max(1.0) - 0.5) * scale_y;
            let p = sample_tex(&t, u, v);
            let m = if alpha { p[3] } else { luma([p[0], p[1], p[2]]) };
            let m = if g.mask_inverted { 1.0 - m } else { m };
            let f = 1.0 - strength * (1.0 - m);
            let c = &mut px[(y * w + x) as usize];
            c[0] *= f;
            c[1] *= f;
            c[2] *= f;
        }
    }
}

fn apply_frame(px: &mut [[f32; 3]], w: u32, h: u32, g: &Grade, tex: &dyn Textures) {
    let Some(name) = g.frame else {
        return;
    };
    let Some(t) = tex.rgba(name) else {
        return;
    };
    let ww = w as f32;
    let hh = h as f32;
    let alpha = tex.has_alpha(name, &t);
    for y in 0..h {
        for x in 0..w {
            let u = x as f32 / (ww - 1.0).max(1.0);
            let v = y as f32 / (hh - 1.0).max(1.0);
            let p = sample_tex(&t, u, v);
            let c = &mut px[(y * w + x) as usize];
            if alpha {
                let a = p[3];
                for i in 0..3 {
                    c[i] = c[i] * (1.0 - a) + p[i] * a;
                }
            } else {
                let l = luma([p[0], p[1], p[2]]);
                for i in 0..3 {
                    c[i] *= l;
                }
            }
        }
    }
}

fn apply_scanlines(px: &mut [[f32; 3]], w: u32, h: u32, amount: f32) {
    if amount <= 0.0 {
        return;
    }
    for y in 0..h {
        let phase = (y as f32 * std::f32::consts::TAU / 3.0).cos() * 0.5 + 0.5;
        let f = 1.0 - amount * phase * 0.65;
        for x in 0..w {
            let c = &mut px[(y * w + x) as usize];
            c[0] *= f;
            c[1] *= f;
            c[2] *= f;
        }
    }
}

// ------------------------------------------------------------ colour space

#[inline]
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// sRGB encoding. Values above 1.0 stay above 1.0 so the film shoulder can
/// still roll them off; negative light is clamped.
#[inline]
pub fn linear_to_srgb(v: f32) -> f32 {
    linear_to_srgb_with_lut(v, srgb_lut())
}

#[inline]
fn linear_to_srgb_with_lut(v: f32, lut: &[f32; 4096]) -> f32 {
    let v = v.max(0.0);
    if v < 1.0 {
        // 4096-entry table with interpolation: exact to ~1e-5, far cheaper than powf.
        let t = v * 4095.0;
        let i = t as usize;
        return lut[i] + (lut[(i + 1).min(4095)] - lut[i]) * (t - i as f32);
    }
    1.055 * v.powf(1.0 / 2.4) - 0.055
}

fn srgb_encode_exact(v: f32) -> f32 {
    if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn srgb_lut() -> &'static [f32; 4096] {
    static LUT: std::sync::OnceLock<Box<[f32; 4096]>> = std::sync::OnceLock::new();
    LUT.get_or_init(|| Box::new(std::array::from_fn(|i| srgb_encode_exact(i as f32 / 4095.0))))
}

/// Wide blur for low-frequency glows: blur a box-downsampled copy and
/// upsample it bilinearly. Equivalent to `passes` box blurs of `radius`.
fn wide_blur<const N: usize>(
    src: &[[f32; N]], w: usize, h: usize, radius: usize, passes: usize,
) -> Vec<[f32; N]> {
    let f = (radius / 3).max(1);
    if f == 1 {
        let mut out = src.to_vec();
        for _ in 0..passes { out = box_blur(&out, w, h, radius); }
        return out;
    }
    let (sw, sh) = (w.div_ceil(f), h.div_ceil(f));
    let mut small = vec![[0.0f32; N]; sw * sh];
    for (y, row) in src.chunks_exact(w).enumerate() {
        let i = y / f * sw;
        for (sum, block) in small[i..][..sw].iter_mut().zip(row.chunks(f)) {
            for p in block {
                for c in 0..N { sum[c] += p[c]; }
            }
        }
    }
    for (y, row) in small.chunks_exact_mut(sw).enumerate() {
        let rows = f.min(h - y * f);
        for (x, p) in row.iter_mut().enumerate() {
            let n = (rows * f.min(w - x * f)) as f32;
            for c in p { *c /= n; }
        }
    }
    let r = ((radius as f32 / f as f32).round() as usize).max(1);
    for _ in 0..passes { small = box_blur(&small, sw, sh, r); }
    let mut out = Vec::with_capacity(w * h);
    let axis = |i: usize, last: usize| {
        SampleAxis::new(((i as f32 + 0.5) / f as f32 - 0.5).clamp(0.0, last as f32), last)
    };
    let columns: Vec<_> = (0..w).map(|x| axis(x, sw - 1)).collect();
    for y in 0..h {
        let y = axis(y, sh - 1);
        let top = &small[y.lo * sw..][..sw];
        let bottom = &small[y.hi * sw..][..sw];
        for &x in &columns {
            out.push(std::array::from_fn(|i| {
                let a = interpolate(top[x.lo][i], top[x.hi][i], x.frac);
                let b = interpolate(bottom[x.lo][i], bottom[x.hi][i], x.frac);
                interpolate(a, b, y.frac)
            }));
        }
    }
    out
}

/// Texture reduced to one luminance plane, cached for the decoded image.
struct LumaPlane {
    w: usize,
    h: usize,
    data: Vec<f32>,
}

impl LumaPlane {
    fn of(t: &Arc<RgbaImage>) -> Arc<LumaPlane> {
        // The weak reference prevents address reuse while a cache entry exists.
        type Cache = std::sync::Mutex<std::collections::HashMap<usize, (Weak<RgbaImage>, Arc<LumaPlane>)>>;
        static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
        let key = Arc::as_ptr(t) as usize;
        let cache = CACHE.get_or_init(Default::default);
        if let Some(hit) = cache.lock().ok().and_then(|c| c.get(&key).map(|(_, plane)| plane.clone())) {
            return hit;
        }
        let data = t.pixels().map(|p| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0).collect();
        let plane = Arc::new(LumaPlane { w: t.width() as usize, h: t.height() as usize, data });
        if let Ok(mut c) = cache.lock() {
            c.retain(|_, (image, _)| image.strong_count() != 0);
            c.insert(key, (Arc::downgrade(t), plane.clone()));
        }
        plane
    }

    #[inline]
    fn rows(&self, y: SampleAxis) -> LumaRows<'_> {
        LumaRows {
            top: &self.data[y.lo * self.w..][..self.w],
            bottom: &self.data[y.hi * self.w..][..self.w],
            fy: y.frac,
        }
    }
}

struct LumaRows<'a> {
    top: &'a [f32],
    bottom: &'a [f32],
    fy: f32,
}

impl LumaRows<'_> {
    #[inline]
    fn sample(&self, x: SampleAxis) -> f32 {
        let top = interpolate(self.top[x.lo], self.top[x.hi], x.frac);
        let bottom = interpolate(self.bottom[x.lo], self.bottom[x.hi], x.frac);
        interpolate(top, bottom, self.fy)
    }
}

fn to_linear(img: &RgbaImage) -> Vec<[f32; 3]> {
    let lut: [f32; 256] = std::array::from_fn(|v| srgb_to_linear(v as f32 / 255.0));
    img.pixels().map(|p| [lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]]).collect()
}

/// Integer hash to `[0, 1)`.
#[inline]
fn hash01(x: u32, y: u32, s: u32) -> f32 {
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth value noise in `[0, 1)` with features about one unit wide.
fn value_noise(x: f32, y: f32, s: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (ix, iy) = (x0 as i32 as u32, y0 as i32 as u32);
    let a = hash01(ix, iy, s);
    let b = hash01(ix.wrapping_add(1), iy, s);
    let c = hash01(ix, iy.wrapping_add(1), s);
    let d = hash01(ix.wrapping_add(1), iy.wrapping_add(1), s);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

#[derive(Clone, Copy)]
struct SampleAxis {
    lo: usize,
    hi: usize,
    frac: f32,
}

impl SampleAxis {
    #[inline]
    fn new(position: f32, last: usize) -> Self {
        let lo = position as usize;
        Self { lo, hi: (lo + 1).min(last), frac: position - lo as f32 }
    }

    fn uv(value: f32, last: usize) -> Self {
        Self::new(value.clamp(0.0, 1.0) * last as f32, last)
    }

    fn tiled(value: f32, last: usize) -> Self {
        Self::new(value.rem_euclid(1.0) * last as f32, last)
    }
}

#[inline]
fn interpolate(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}

struct LinearSample {
    indices: [usize; 4],
    fx: f32,
    fy: f32,
}

impl LinearSample {
    #[inline]
    fn new(w: usize, h: usize, x: f32, y: f32) -> Self {
        let x = SampleAxis::new(x.clamp(0.0, (w - 1) as f32), w - 1);
        let y = SampleAxis::new(y.clamp(0.0, (h - 1) as f32), h - 1);
        let (top, bottom) = (y.lo * w, y.hi * w);
        Self {
            indices: [top + x.lo, top + x.hi, bottom + x.lo, bottom + x.hi],
            fx: x.frac,
            fy: y.frac,
        }
    }

    #[inline]
    fn sample(&self, value: impl Fn(usize) -> f32) -> f32 {
        let [a, b, c, d] = self.indices;
        interpolate(
            interpolate(value(a), value(b), self.fx),
            interpolate(value(c), value(d), self.fx),
            self.fy,
        )
    }
}

fn box_blur_h(src: &[[f32; 3]], w: usize, h: usize, radius: usize) -> Vec<[f32; 3]> {
    if radius == 0 || w == 0 {
        return src.to_vec();
    }
    let mut out = vec![[0.0f32; 3]; src.len()];
    let norm = 1.0 / (radius * 2 + 1) as f32;
    for y in 0..h {
        let row = y * w;
        let mut sum = [0.0f32; 3];
        for k in 0..=radius {
            let x = k.min(w - 1);
            for i in 0..3 { sum[i] += src[row + x][i]; }
        }
        for i in 0..3 { sum[i] += src[row][i] * radius as f32; }
        for x in 0..w {
            for i in 0..3 { out[row + x][i] = sum[i] * norm; }
            let add = (x + radius + 1).min(w - 1);
            let sub = x.saturating_sub(radius);
            for i in 0..3 { sum[i] += src[row + add][i] - src[row + sub][i]; }
        }
    }
    out
}

/// Distance from the frame centre, 1.0 at the corners.
#[inline]
fn corner_radius(x: usize, y: usize, w: usize, h: usize) -> f32 {
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
    ((dx * dx + dy * dy) / (cx * cx + cy * cy).max(1.0)).sqrt()
}

// ------------------------------------------------------------------- lens

/// Fisheye projection and lateral chromatic aberration in one resample.
///
/// The fisheye is an equisolid-angle projection (`r = 2f sin(θ/2)`) of the
/// rectilinear source (`r = f tan θ`). A circular fisheye (with the aperture
/// mask) fits the image circle to the short side; a full-frame fisheye fits
/// it to the diagonal. Lateral CA scales red outwards and blue inwards,
/// growing with the square of the radius as in real lenses.
fn lens_geometry(
    src: &[[f32; 3]],
    image: &RgbaImage,
    g: &Grade,
) -> (Vec<[f32; 3]>, Option<Vec<u8>>) {
    let (w, h) = image.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    let (cx, cy) = ((w as f32 - 1.0) * 0.5, (h as f32 - 1.0) * 0.5);
    let half_diag = (cx * cx + cy * cy).sqrt().max(1.0);
    let circular = g.mask == Some(FISHEYE_APERTURE);
    let norm = if circular { cx.min(cy).max(1.0) } else { half_diag };
    let theta_max = (g.fisheye.max(0.0) * 2.6).min(1.45);
    let (sin_half, tan_max) = ((theta_max * 0.5).sin(), theta_max.tan());
    let ca = g.ca * w as f32 / 1000.0 / half_diag;
    let mut out = Vec::with_capacity(src.len());
    let rgba = image.as_raw();
    let mut alpha = rgba.chunks_exact(4).any(|p| p[3] != 255)
        .then(|| Vec::with_capacity(src.len()));
    for y in 0..hu {
        let dy = (y as f32 - cy) / norm;
        for x in 0..wu {
            let dx = (x as f32 - cx) / norm;
            let f = if theta_max > 1e-3 {
                let rd = (dx * dx + dy * dy).sqrt();
                if rd > 1e-6 {
                    let theta = (2.0 * (rd * sin_half).min(0.9999).asin()).min(1.5);
                    theta.tan() / tan_max / rd
                } else {
                    1.0
                }
            } else {
                1.0
            };
            let (sx, sy) = (dx * norm * f, dy * norm * f);
            let green = LinearSample::new(wu, hu, cx + sx, cy + sy);
            if let Some(alpha) = &mut alpha {
                alpha.push((green.sample(|i| rgba[i * 4 + 3] as f32) + 0.5) as u8);
            }
            if ca.abs() < 1e-6 {
                out.push(std::array::from_fn(|c| green.sample(|i| src[i][c])));
                continue;
            }
            let r2 = (sx * sx + sy * sy) / (half_diag * half_diag);
            let red = 1.0 + ca * r2;
            let blue = 1.0 - ca * r2;
            out.push([
                LinearSample::new(wu, hu, cx + sx * red, cy + sy * red).sample(|i| src[i][0]),
                green.sample(|i| src[i][1]),
                LinearSample::new(wu, hu, cx + sx * blue, cy + sy * blue).sample(|i| src[i][2]),
            ]);
        }
    }
    (out, alpha)
}

/// Multi-lens stereo camera: neighbouring lenses add offset ghost images.
fn parallax(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let d = (amount * 0.012 * w as f32).round().max(1.0) as usize;
    let src = px.to_vec();
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let left = src[row + x.saturating_sub(d)];
            let right = src[row + (x + d).min(w - 1)];
            for i in 0..3 {
                px[row + x][i] = src[row + x][i] * 0.6 + (left[i] + right[i]) * 0.2;
            }
        }
    }
}

fn lens_effects(px: &mut [[f32; 3]], w: u32, h: u32, g: &Grade) {
    if g.prism <= 0.0 && g.star <= 0.0 { return; }
    let source = px.to_vec();
    let threshold = srgb_to_linear(g.bloom_threshold.clamp(0.0, 0.99));
    let sample = |x: i32, y: i32| source[(y.clamp(0, h as i32 - 1) as u32 * w + x.clamp(0, w as i32 - 1) as u32) as usize];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let c = &mut px[(y as u32 * w + x as u32) as usize];
            if g.prism > 0.0 {
                // Dispersion: the displaced images are split into colours.
                let d = (w as f32 * 0.035).round().max(1.0) as i32;
                let a = sample(x + d, y - d / 2);
                let b = sample(x - d, y + d / 2);
                let ghost = [a[0], (a[1] + b[1]) * 0.5, b[2]];
                for i in 0..3 { c[i] = c[i] * (1.0 - g.prism * 0.28) + ghost[i] * g.prism * 0.28; }
            }
            if g.star > 0.0 {
                // Cross-screen filter: thin diagonal rays, only from highlights.
                for step in 1..=10 {
                    let d = (step as f32 * w as f32 * 0.006).round().max(1.0) as i32;
                    for (dx, dy) in [(d, d), (-d, d), (d, -d), (-d, -d)] {
                        let b = sample(x + dx, y + dy);
                        let light = ((luma(b) - threshold) / (1.0 - threshold).max(0.01)).clamp(0.0, 1.0);
                        for i in 0..3 { c[i] += b[i] * light * g.star * (11 - step) as f32 / 150.0; }
                    }
                }
            }
        }
    }
}

fn soften(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let radius = (w.min(h) / 140).max(1);
    let blurred = box_blur(px, w, h, radius);
    let a = amount.clamp(0.0, 1.0);
    for (dst, b) in px.iter_mut().zip(blurred.iter()) {
        for i in 0..3 { dst[i] += (b[i] - dst[i]) * a; }
    }
}

/// Field curvature / spherical aberration of simple lenses: sharp centre,
/// increasingly smeared corners.
fn corner_soften(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let radius = (w.min(h) / 160).max(1);
    let blurred = wide_blur(px, w, h, radius, 2);
    let a = amount.clamp(0.0, 1.0);
    for y in 0..h {
        for x in 0..w {
            let k = a * smoothstep(0.25, 1.0, corner_radius(x, y, w, h));
            let i = y * w + x;
            for c in 0..3 { px[i][c] += (blurred[i][c] - px[i][c]) * k; }
        }
    }
}

/// Diffusion glow: highlights spread in their own colour.
fn bloom(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32, threshold: f32) {
    let t = srgb_to_linear(threshold.clamp(0.0, 0.99));
    let hi: Vec<[f32; 3]> = px.iter().map(|c| {
        let k = ((luma(*c) - t) / (1.0 - t)).clamp(0.0, 1.0);
        [c[0] * k, c[1] * k, c[2] * k]
    }).collect();
    let radius = (w.min(h) / 90).max(2);
    let blurred = wide_blur(&hi, w, h, radius, 2);
    for (dst, b) in px.iter_mut().zip(blurred.iter()) {
        for i in 0..3 { dst[i] += b[i] * amount * 1.2; }
    }
}

// --------------------------------------------------------------- exposure

/// Exposure gain and on-camera flash. Flash light falls off with distance
/// from the axis, adding more light in the centre than at the corners.
fn apply_light(px: &mut [[f32; 3]], w: usize, h: usize, gain: f32, flash: f32) {
    if flash <= 0.0 && (gain - 1.0).abs() < 1e-6 { return; }
    let f = flash.clamp(0.0, 1.0);
    if f == 0.0 || f.is_nan() {
        for c in px {
            for v in c { *v *= gain; }
        }
        return;
    }
    for y in 0..h {
        for x in 0..w {
            let r = corner_radius(x, y, w, h);
            let light = 1.0 + f * 1.6 / (1.0 + 5.0 * r * r);
            let c = &mut px[y * w + x];
            for v in c.iter_mut() { *v *= gain * light; }
        }
    }
}

// ------------------------------------------------------------ capture medium

/// White balance multipliers in linear light (display-space `1 ± 0.18 t`).
fn white_balance(g: &Grade) -> [f32; 3] {
    let tint_rb = 1.0 + 0.05 * g.tint;
    [
        ((1.0 + 0.18 * g.temperature) * tint_rb).max(0.0).powf(2.2),
        (1.0 - 0.10 * g.tint).max(0.0).powf(2.2),
        ((1.0 - 0.18 * g.temperature) * tint_rb).max(0.0).powf(2.2),
    ]
}

/// Spectral response of the emulsion / sensor and white balance.
fn apply_response(px: &mut [[f32; 3]], g: &Grade) {
    let m = g.matrix;
    let wb = white_balance(g);
    if m == IDENTITY && wb == [1.0; 3] { return; }
    for c in px.iter_mut() {
        let [r, gg, b] = *c;
        *c = [
            ((m[0] * r + m[1] * gg + m[2] * b) * wb[0]).max(0.0),
            ((m[3] * r + m[4] * gg + m[5] * b) * wb[1]).max(0.0),
            ((m[6] * r + m[7] * gg + m[8] * b) * wb[2]).max(0.0),
        ];
    }
}

/// Halation: bright light passes the emulsion, reflects off the film base
/// and re-exposes mostly the red-sensitive layer in a wide halo.
fn halation(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let hi: Vec<[f32; 1]> = px.iter().map(|c| {
        let l = luma(*c);
        let k = ((l - 0.35) / 0.65).clamp(0.0, 1.0);
        [l * k * k]
    }).collect();
    let radius = (w.min(h) / 45).max(2);
    let blurred = wide_blur(&hi, w, h, radius, 3);
    const TINT: [f32; 3] = [1.6, 0.45, 0.12];
    for (dst, b) in px.iter_mut().zip(blurred.iter()) {
        for i in 0..3 { dst[i] += b[0] * amount * TINT[i]; }
    }
}

/// CCD smear: charge from very bright points leaks along the whole column
/// while it is read out, drawing a vertical streak.
fn ccd_smear(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let mut column = vec![0.0f32; w];
    for y in 0..h {
        for x in 0..w {
            column[x] += ((luma(px[y * w + x]) - 0.85) / 0.15).max(0.0);
        }
    }
    let streak: Vec<f32> = (0..w).map(|x| {
        let a = column[x.saturating_sub(1)];
        let b = column[x];
        let c = column[(x + 1).min(w - 1)];
        (a * 0.25 + b * 0.5 + c * 0.25) / h as f32 * amount * 4.0
    }).collect();
    for y in 0..h {
        for x in 0..w {
            for v in px[y * w + x].iter_mut() { *v += streak[x]; }
        }
    }
}

// -------------------------------------------------------------------- tone

/// Characteristic curve in display space. `toe` and `shoulder` are 0 for a
/// digital sensor (hard clip). The film shoulder approaches white without ever
/// clipping, so over-exposed highlights keep detail; the toe never crushes to zero.
#[inline]
pub fn film_curve(x: f32, contrast: f32, toe: f32, shoulder: f32) -> f32 {
    let mut y = (x - 0.5) * contrast + 0.5;
    if shoulder > 0.0 {
        let s = shoulder.min(1.0);
        let k = 1.0 - 0.3 * s;
        let range = 0.3 * s;
        if y > k { y = k + range * (1.0 - (-(y - k) / range).exp()); }
    }
    if toe > 0.0 {
        let k = 0.25 * toe.min(1.0);
        if y < k { y = k * ((y - k) / k).exp(); }
    }
    y
}

fn apply_tone(px: &mut [[f32; 3]], g: &Grade) {
    let fade_lift = g.fade * 0.14;
    let lut = srgb_lut();
    for c in px.iter_mut() {
        for i in 0..3 {
            let mut x = linear_to_srgb_with_lut(c[i], lut) * g.exposure * g.gain[i] + g.lift[i];
            x = x.max(0.0);
            if (g.gamma[i] - 1.0).abs() > 0.0001 {
                x = x.powf(1.0 / g.gamma[i]);
            }
            x = film_curve(x, g.contrast, g.toe, g.shoulder);
            if fade_lift > 0.0 {
                x = fade_lift + x * (1.0 - fade_lift);
            }
            c[i] = x;
        }
        if (g.saturation - 1.0).abs() > 0.0001 {
            let l = luma(*c);
            for x in c.iter_mut() { *x = l + (*x - l) * g.saturation; }
        }
        if g.mono > 0.0 {
            let l = luma(*c);
            for x in c.iter_mut() { *x += (l - *x) * g.mono; }
        }
        if g.split > 0.0 {
            let l = luma(*c).clamp(0.0, 1.0);
            for i in 0..3 {
                c[i] += (g.shadow_tint[i] * (1.0 - l) + g.highlight_tint[i] * l) * g.split * 0.28;
            }
        }
    }
}

// -------------------------------------------------------------- processing

/// Unsharp mask on luminance: digital sharpening / video edge enhancement,
/// with the characteristic bright and dark halos.
fn sharpen(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let radius = (w.max(h) / 900).max(1);
    let blurred = box_blur(px, w, h, radius);
    for (c, b) in px.iter_mut().zip(blurred.iter()) {
        let d = (luma(*c) - luma(*b)) * amount * 1.2;
        for v in c.iter_mut() { *v += d; }
    }
}

/// Video stores colour with a fraction of the luma bandwidth, so colour
/// bleeds sideways past sharp luma edges.
fn chroma_bandwidth(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let radius = (amount * w as f32 / 1000.0).round().max(1.0) as usize;
    let chroma: Vec<[f32; 3]> = px.iter().map(|c| {
        let y = luma(*c);
        [c[0] - y, c[2] - y, 0.0]
    }).collect();
    let chroma = box_blur_h(&box_blur_h(&chroma, w, h, radius), w, h, radius);
    for (c, ch) in px.iter_mut().zip(chroma.iter()) {
        let y = luma(*c);
        let r = y + ch[0];
        let b = y + ch[1];
        let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
        *c = [r, g, b];
    }
}

fn chroma_shift(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32) {
    let shift = (amount * w as f32 / 1000.0).round() as i32;
    if shift == 0 { return; }
    let src = px.to_vec();
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let xr = (x as i32 + shift).clamp(0, w as i32 - 1) as usize;
            let xb = (x as i32 - shift).clamp(0, w as i32 - 1) as usize;
            let red = src[row + xr];
            let blue = src[row + xb];
            let y = luma(src[row + x]);
            let cr = red[0] - luma(red);
            let cb = blue[2] - luma(blue);
            let r = y + cr;
            let b = y + cb;
            let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
            px[row + x] = [r, g, b];
        }
    }
}

/// VHS playback: small per-line timebase jitter plus the head-switching
/// band at the bottom of the frame, where lines tear sideways.
fn tape(px: &mut [[f32; 3]], w: usize, h: usize, amount: f32, seed: u64) {
    let src = px.to_vec();
    let s = seed as u32;
    let band = h - ((h as f32 * 0.045) as usize).max(1).min(h - 1);
    let unit = w as f32 / 1000.0;
    for y in 0..h {
        let mut offset = (hash01(y as u32, s, 0x7a9e) - 0.5) * amount * 1.4 * unit;
        let mut snow = 0.0;
        if y >= band {
            let t = (y - band) as f32 / (h - band).max(1) as f32;
            offset += amount * 22.0 * unit * t * (0.6 + 0.8 * hash01(y as u32, s, 0x33));
            snow = amount * 0.3 * t;
        }
        let row = y * w;
        for x in 0..w {
            let sx = (x as f32 - offset).clamp(0.0, (w - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(w - 1);
            let f = sx - x0 as f32;
            let n = if snow > 0.0 { (hash01(x as u32, y as u32, s ^ 0x5a) - 0.5) * snow } else { 0.0 };
            for i in 0..3 {
                px[row + x][i] = src[row + x0][i] * (1.0 - f) + src[row + x1][i] * f + n;
            }
        }
    }
}

// ------------------------------------------------------------ grain / noise

/// Film grain. Uses the camera's scanned grain texture when it has one,
/// otherwise procedural grain of `grain_size`. `grain_chroma` mixes in
/// independent grain per dye layer (colour negative), 0 = silver grain.
fn apply_grain(px: &mut [[f32; 3]], w: u32, h: u32, g: &Grade, tex: &dyn Textures, seed: u64) {
    if g.grain_amount <= 0.0 { return; }
    let texture = if let Some(name) = g.grain {
        let Some(t) = tex.rgba(name) else { return; };
        if t.is_empty() { return; }
        Some(LumaPlane::of(&t))
    } else {
        None
    };
    if g.grain_chroma > 0.0 {
        grain_pass::<4>(px, w, h, g, texture.as_deref(), seed);
    } else {
        grain_pass::<1>(px, w, h, g, texture.as_deref(), seed);
    }
}

fn grain_pass<const N: usize>(
    px: &mut [[f32; 3]], w: u32, h: u32, g: &Grade, texture: Option<&LumaPlane>, seed: u64,
) {
    let amount = g.grain_amount;
    let chroma = g.grain_chroma.clamp(0.0, 1.0);
    if let Some(t) = texture {
        let scale = g.grain_scale.clamp(0.08, 4.0);
        let ox = (seed % 997) as f32 * 0.0173;
        let oy = (seed % 619) as f32 * 0.0291;
        const OFFSETS: [(f32, f32); 4] = [(0.0, 0.0), (0.37, 0.11), (0.71, 0.53), (0.19, 0.83)];
        let columns: Vec<[SampleAxis; N]> = (0..w).map(|x| {
            let u = x as f32 / (w as f32 * scale) + ox;
            std::array::from_fn(|i| SampleAxis::tiled(u + OFFSETS[i].0, t.w - 1))
        }).collect();
        for (y, row) in px.chunks_exact_mut(w as usize).enumerate() {
            let v = y as f32 / (h as f32 * scale) + oy;
            let rows: [LumaRows<'_>; N] =
                std::array::from_fn(|i| t.rows(SampleAxis::tiled(v + OFFSETS[i].1, t.h - 1)));
            for (c, x) in row.iter_mut().zip(&columns) {
                let samples = std::array::from_fn::<_, N, _>(|i| rows[i].sample(x[i]) - 0.5);
                add_grain(c, samples, amount, chroma);
            }
        }
    } else {
        let size = (g.grain_size * w as f32 / 1000.0).max(0.6);
        let seeds: [u32; N] = std::array::from_fn(|i| seed as u32 ^ (i as u32 * 0x9e37));
        for (y, row) in px.chunks_exact_mut(w as usize).enumerate() {
            let v = y as f32 / size;
            for (x, c) in row.iter_mut().enumerate() {
                let u = x as f32 / size;
                let samples = seeds.map(|s| (value_noise(u, v, s) - 0.5) * 1.7);
                add_grain(c, samples, amount, chroma);
            }
        }
    }
}

#[inline]
fn add_grain<const N: usize>(c: &mut [f32; 3], samples: [f32; N], amount: f32, chroma: f32) {
    let l = luma(*c).clamp(0.0, 1.0);
    let weight = 4.0 * l * (1.0 - l);
    let k = 2.0 * amount * weight * 0.55;
    let mono = samples[0];
    if N == 1 {
        for v in c { *v += mono * k; }
    } else {
        for (v, own) in c.iter_mut().zip(&samples[1..]) {
            *v += (mono * (1.0 - chroma) + own * chroma) * k;
        }
    }
}

/// Digital sensor noise: per-pixel, mostly chroma, strongest in shadows.
fn sensor_noise(px: &mut [[f32; 3]], w: u32, h: u32, amount: f32, seed: u64) {
    let s = seed as u32;
    for y in 0..h {
        for x in 0..w {
            let c = &mut px[(y * w + x) as usize];
            let l = luma(*c).clamp(0.0, 1.0);
            let weight = 0.25 + 0.75 * (1.0 - l) * (1.0 - l);
            let shared = hash01(x, y, s ^ 0x11) - 0.5;
            for i in 0..3 {
                let own = hash01(x, y, s ^ (0x23 + i as u32 * 0x101)) - 0.5;
                c[i] += (shared * 0.35 + own * 0.65) * amount * 0.22 * weight;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::PROFILES;

    #[test]
    fn blur_preserves_constant_images_at_edges() {
        let source=vec![[0.25,0.5,0.75];9*7];
        for radius in [1,3,12] {
            let out=box_blur(&source,9,7,radius);
            for pixel in out {for channel in 0..3 {assert!((pixel[channel]-source[0][channel]).abs()<1e-5);}}
        }
    }

    #[test]
    fn original_and_zero_strength_preserve_transparent_input() {
        let image = RgbaImage::from_pixel(64, 48, image::Rgba([20, 40, 60, 90]));
        let mut profile = crate::PROFILES.iter().find(|profile| profile.key == "instsq").copied().unwrap();
        assert!(profile.grade.frame.is_some());
        profile.grade = profile.grade.with_strength(0.0);
        assert_eq!(profile.grade, Grade::NEUTRAL);
        assert_eq!(render(&image, &profile, &NoTextures, RenderOptions::default()), image);
        profile.grade.exposure = 0.5;
        let adjusted = render(&image, &profile, &NoTextures, RenderOptions::default());
        assert_eq!(adjusted.get_pixel(0, 0).0, [10, 20, 30, 90]);
    }

    #[test]
    fn exposure_scales_linear_light_in_both_directions() {
        let source = RgbaImage::from_pixel(48, 32, image::Rgba([128, 128, 128, 123]));
        let mut profile = PROFILES[0];
        for (ev, expected) in [(-1.0, 92), (0.0, 128), (1.0, 176)] {
            profile.grade.exposure_ev = ev;
            let image = render(&source, &profile, &NoTextures, RenderOptions::default());
            let pixel = image.get_pixel(12, 12).0;
            assert!((pixel[0] as i16 - expected).abs() <= 1, "EV {ev}: {pixel:?}");
            assert_eq!(pixel, [pixel[0], pixel[0], pixel[0], 123]);
        }
        assert_eq!(profile.grade.with_strength(0.0).exposure_gain(), 2.0);
    }

    fn gradient(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([
                (x * 255 / w.max(1)) as u8,
                (y * 255 / h.max(1)) as u8,
                ((x + y) % 256) as u8,
                255,
            ])
        })
    }

    #[test]
    fn renders_every_profile() {
        let src = gradient(96, 128);
        for p in PROFILES {
            let out = render(
                &src,
                p,
                &NoTextures,
                RenderOptions { max_side: 96, aspect: 0.75, seed: 3 },
            );
            assert_eq!(out.dimensions(), (72, 96), "profile {}", p.key);
            assert!(out.pixels().any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0));
        }
    }

    #[test]
    fn crop_respects_aspect() {
        let src = gradient(200, 100);
        let out = render(
            &src,
            &PROFILES[0],
            &NoTextures,
            RenderOptions { max_side: 200, aspect: 1.0, seed: 1 },
        );
        assert_eq!(out.dimensions(), (100, 100));
    }

    #[test]
    fn instant_print_contains_photo_only_in_enclosed_window() {
        let mut frame=RgbaImage::new(16,20);
        for y in 2..18 {for x in 2..14 {frame.put_pixel(x,y,image::Rgba([255,255,255,255]));}}
        for y in 4..12 {for x in 4..12 {frame.put_pixel(x,y,image::Rgba([0,0,0,0]));}}
        // Leave a transparent rounded corner that belongs to the exterior.
        frame.put_pixel(2,2,image::Rgba([0,0,0,0]));
        let photo=RgbaImage::from_fn(8,8,|x,y|image::Rgba([40+x as u8*20,30+y as u8*20,10,255]));
        let frame = InstantFrame::new(Arc::new(frame)).unwrap();
        let out=compose_instant_frame(&photo,&frame,100).unwrap();
        assert_eq!(out.dimensions(),(12,16));
        assert_eq!(out.get_pixel(0,0).0,[0,0,0,255]);
        assert_eq!(out.get_pixel(6,0).0,[255,255,255,255]);
        assert_eq!(out.get_pixel(2,2),photo.get_pixel(0,0));
        assert_eq!(out.get_pixel(9,9),photo.get_pixel(7,7));
        assert_eq!(out.get_pixel(6,14).0,[255,255,255,255]);
        let small=compose_instant_frame(&photo,&frame,8).unwrap();
        assert!(small.width().max(small.height())<=8);
    }

    // ---------------------------------------------------- physical behaviour

    fn camera(key: &str) -> Profile {
        let mut p = *crate::profile::profile_by_key(key).unwrap();
        p.grade.frame = None;
        p.grade.mask = None;
        p
    }

    fn opts(side: u32, aspect: f32) -> RenderOptions {
        RenderOptions { max_side: side, aspect, seed: 11 }
    }

    fn flat(w: u32, h: u32, c: [u8; 3]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, image::Rgba([c[0], c[1], c[2], 255]))
    }

    fn dot(w: u32, h: u32, cx: u32, cy: u32, r: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let d = (x as i64 - cx as i64).pow(2) + (y as i64 - cy as i64).pow(2);
            if d <= (r * r) as i64 { image::Rgba([255, 255, 255, 255]) } else { image::Rgba([0, 0, 0, 255]) }
        })
    }

    fn mean(img: &RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) -> [f32; 3] {
        let mut s = [0.0; 3];
        let mut n = 0.0;
        for y in y0..y1 { for x in x0..x1 {
            let p = img.get_pixel(x, y);
            for i in 0..3 { s[i] += p[i] as f32; }
            n += 1.0;
        }}
        s.map(|v| v / n)
    }

    #[test]
    fn film_shoulder_keeps_overexposed_detail_that_digital_clips() {
        let ramp = RgbaImage::from_fn(256, 16, |x, _| { let v = 128 + x as u8 / 2; image::Rgba([v, v, v, 255]) });
        let levels = |key: &str| {
            let mut p = camera(key);
            p.grade = Grade { contrast: p.grade.contrast, toe: p.grade.toe, shoulder: p.grade.shoulder, exposure_ev: 1.5, ..Grade::NEUTRAL };
            let out = render(&ramp, &p, &NoTextures, opts(256, 16.0));
            let mut v: Vec<u8> = (0..256).map(|x| out.get_pixel(x, 8)[0]).collect();
            v.dedup();
            (v.len(), out.get_pixel(255, 8)[0])
        };
        let (film, film_white) = levels("s67");
        let (digital, digital_white) = levels("ccdr");
        assert!(film > digital * 2, "film {film} vs digital {digital} distinct highlight levels");
        assert_eq!(digital_white, 255);
        assert!(film_white < 255 && film_white > 225, "paper white {film_white}");
    }

    #[test]
    fn infrared_turns_foliage_red_and_keeps_sky_blue() {
        let ir = camera("ir");
        let leaf = render(&flat(32, 32, [60, 140, 40]), &ir, &NoTextures, opts(32, 1.0)).get_pixel(16, 16).0;
        let sky = render(&flat(32, 32, [90, 150, 230]), &ir, &NoTextures, opts(32, 1.0)).get_pixel(16, 16).0;
        assert!(leaf[0] > leaf[1] + 60 && leaf[0] > leaf[2], "foliage {leaf:?}");
        assert!(sky[2] > sky[0] + 40, "sky {sky:?}");
    }

    #[test]
    fn black_and_white_film_is_neutral_and_weights_red_like_panchromatic_film() {
        let p = camera("dblack");
        let red = render(&flat(16, 16, [220, 40, 40]), &p, &NoTextures, opts(16, 1.0)).get_pixel(8, 8).0;
        let blue = render(&flat(16, 16, [40, 40, 220]), &p, &NoTextures, opts(16, 1.0)).get_pixel(8, 8).0;
        assert!(red[0] == red[1] && red[1] == red[2], "{red:?}");
        assert!(red[0] > blue[0] + 30, "red {red:?} blue {blue:?}");
    }

    #[test]
    fn halation_is_red_and_only_on_film_without_antihalation() {
        let src = dot(200, 200, 100, 100, 6);
        let ring = |key: &str| mean(&render(&src, &camera(key), &NoTextures, opts(200, 1.0)), 109, 97, 114, 103);
        let film = ring("nt16");
        assert!(film[0] > film[2] + 6.0 && film[0] > 8.0, "halation ring {film:?}");
        let digital = ring("grdr");
        assert!(digital[0] < 3.0, "digital ring {digital:?}");
    }

    #[test]
    fn ccd_smears_bright_points_along_the_column() {
        let src = dot(200, 200, 100, 150, 8);
        let out = render(&src, &camera("ccdr"), &NoTextures, opts(200, 1.0));
        let column = mean(&out, 99, 5, 102, 40)[1];
        let beside = mean(&out, 40, 5, 43, 40)[1];
        assert!(column > beside + 15.0, "streak {column} vs {beside}");
        let film = render(&src, &camera("s67"), &NoTextures, opts(200, 1.0));
        assert!((mean(&film, 99, 5, 102, 40)[1] - mean(&film, 40, 5, 43, 40)[1]).abs() < 3.0);
    }

    #[test]
    fn flash_lights_the_centre_more_than_the_corners() {
        let out = render(&flat(120, 160, [90, 90, 90]), &camera("flashc"), &NoTextures, opts(160, 0.75));
        let centre = mean(&out, 55, 75, 65, 85)[1];
        let corner = mean(&out, 0, 0, 10, 10)[1];
        assert!(centre > 90.0 + 25.0 && corner >= 90.0 && corner < centre - 25.0,
            "centre {centre} corner {corner}");
    }

    #[test]
    fn vhs_chroma_shift_keeps_a_grey_step_neutral() {
        let src = RgbaImage::from_fn(1000, 8, |x, _| {
            let v = if x < 500 { 45 } else { 200 };
            image::Rgba([v, v, v, 255])
        });
        let mut vhs = camera("vhs");
        assert!(vhs.grade.chroma.abs() >= 1.0);
        vhs.grade = Grade { chroma: vhs.grade.chroma, ..Grade::NEUTRAL };
        let out = render(&src, &vhs, &NoTextures, opts(1000, 125.0));
        for (p, input) in out.pixels().zip(src.pixels()) {
            assert!(p[0].abs_diff(p[2]) <= 1 && p[1].abs_diff(input[1]) <= 1);
        }
    }

    #[test]
    fn lens_geometry_resamples_alpha_with_green() {
        let source = RgbaImage::from_fn(100, 100, |x, y| {
            let value = if (62..76).contains(&x) && (18..82).contains(&y) { 255 } else { 0 };
            image::Rgba([value; 4])
        });
        let mut p = camera("fisheyew");
        p.grade = Grade { fisheye: p.grade.fisheye, ca: p.grade.ca, ..Grade::NEUTRAL };
        let out = render(&source, &p, &NoTextures, opts(100, 1.0));
        assert!(out.pixels().zip(source.pixels()).any(|(p, src)| p[3] != src[3]));
        for p in out.pixels() {
            // A binary green source becomes linear coverage before sRGB encoding.
            let green = srgb_to_linear(p[1] as f32 / 255.0);
            assert!((green * 255.0 - p[3] as f32).abs() <= 2.0);
        }
    }

    #[test]
    fn nd_filter_removes_one_stop_of_light() {
        let src = flat(16, 16, [188, 188, 188]);
        let mut nd = camera("ndfilter");
        nd.grade = Grade { stops: nd.grade.stops, ..Grade::NEUTRAL };
        let v = render(&src, &nd, &NoTextures, opts(16, 1.0)).get_pixel(8, 8)[1] as f32 / 255.0;
        let ratio = srgb_to_linear(v) / srgb_to_linear(188.0 / 255.0);
        assert!((ratio - 0.5).abs() < 0.02, "linear ratio {ratio}");
    }

    #[test]
    fn video_chroma_bleeds_further_than_luma() {
        // Red and blue halves with equal luminance-ish contrast.
        let src = RgbaImage::from_fn(1000, 40, |x, _| if x < 500 { image::Rgba([200, 30, 30, 255]) } else { image::Rgba([30, 30, 200, 255]) });
        let out = render(&src, &camera("vhs"), &NoTextures, opts(1000, 25.0));
        let red_at = |x: u32| out.get_pixel(x, 10)[0] as i32 - out.get_pixel(x, 10)[2] as i32;
        // Six pixels into the blue half the red chroma has still not settled.
        assert!(red_at(506) > red_at(600) + 25, "{} vs {}", red_at(506), red_at(600));
        let phone = render(&src, &camera("original"), &NoTextures, opts(1000, 25.0));
        assert!(phone.get_pixel(506, 10)[2] > 190);
    }

    #[test]
    fn cine_film_has_no_video_colour_artifacts() {
        for key in ["v8mm", "v16mm", "kino"] {
            let g = camera(key).grade;
            assert_eq!((g.chroma, g.chroma_blur, g.scanlines, g.tape), (0.0, 0.0, 0.0, 0.0), "{key}");
            assert!(g.grain_amount > 0.0 && g.flicker > 0.0, "{key}");
        }
    }

    #[test]
    fn fisheye_bends_straight_lines_and_keeps_the_centre() {
        let src = RgbaImage::from_fn(300, 300, |x, _| if (200..204).contains(&x) { image::Rgba([255, 255, 255, 255]) } else { image::Rgba([0, 0, 0, 255]) });
        let out = render(&src, &camera("fisheyew"), &NoTextures, opts(300, 1.0));
        let line_x = |y: u32| (0..300).max_by_key(|&x| out.get_pixel(x, y)[1]).unwrap();
        let (mid, top) = (line_x(150), line_x(30));
        assert!(mid > top + 4, "line should bow outwards in the middle: {mid} vs {top}");
        let centre = render(&dot(300, 300, 150, 150, 3), &camera("fisheyew"), &NoTextures, opts(300, 1.0));
        assert!(centre.get_pixel(150, 150)[1] > 200);
    }

    #[test]
    fn plastic_lens_fringes_colour_in_the_corners_not_the_centre() {
        // White squares in the centre and near the corner.
        let src = RgbaImage::from_fn(400, 400, |x, y| {
            let on = ((190..210).contains(&x) && (190..210).contains(&y)) || ((340..370).contains(&x) && (340..370).contains(&y));
            if on { image::Rgba([255, 255, 255, 255]) } else { image::Rgba([0, 0, 0, 255]) }
        });
        let mut p = camera("hoga");
        p.grade = Grade { ca: p.grade.ca, ..Grade::NEUTRAL };
        let out = render(&src, &p, &NoTextures, opts(400, 1.0));
        let fringe = |x: u32, y: u32| { let c = out.get_pixel(x, y); (c[0] as i32 - c[2] as i32).abs() };
        assert!(fringe(370, 370) > 60 || fringe(371, 371) > 60, "no corner fringe");
        assert!(fringe(210, 210) < 30, "centre fringe {}", fringe(210, 210));
    }

    #[test]
    fn digital_sharpening_overshoots_edges() {
        let src = RgbaImage::from_fn(200, 20, |x, _| { let v = if x < 100 { 70 } else { 170 }; image::Rgba([v, v, v, 255]) });
        let mut p = camera("ccdr");
        p.grade = Grade { sharpen: p.grade.sharpen, ..Grade::NEUTRAL };
        let out = render(&src, &p, &NoTextures, opts(200, 10.0));
        assert!(out.get_pixel(100, 10)[1] > 180 && out.get_pixel(99, 10)[1] < 60);
    }

    #[test]
    fn grain_without_texture_is_procedural_and_colour_film_has_colour_grain() {
        let src = flat(128, 128, [128, 128, 128]);
        let out = render(&src, &camera("fxn"), &NoTextures, opts(128, 1.0));
        let spread = out.pixels().map(|p| p[1]).max().unwrap() - out.pixels().map(|p| p[1]).min().unwrap();
        assert!(spread > 20, "no grain: {spread}");
        assert!(out.pixels().any(|p| p[0].abs_diff(p[2]) > 6), "colour negative grain should be coloured");
        let bw = render(&src, &Profile { grade: Grade { grain_amount: 0.3, ..Grade::NEUTRAL }, ..camera("original") }, &NoTextures, opts(128, 1.0));
        assert!(bw.pixels().all(|p| p[0] == p[1] && p[1] == p[2]), "silver grain must stay neutral");
    }

    #[test]
    fn luma_cache_tracks_the_decoded_image() {
        let mut texture = Arc::new(flat(4, 4, [0; 3]));
        let original = LumaPlane::of(&texture);
        assert!(Arc::ptr_eq(&original, &LumaPlane::of(&texture.clone())));
        let other = Arc::new(flat(4, 4, [255; 3]));
        assert_eq!(LumaPlane::of(&other).data[0], 1.0);
        Arc::make_mut(&mut texture).put_pixel(0, 0, image::Rgba([255; 4]));
        assert_eq!(LumaPlane::of(&texture).data[0], 1.0);
        assert_eq!(original.data[0], 0.0);
    }

    #[test]
    fn neutral_curve_is_identity_and_toe_lifts_blacks_softly() {
        for i in 0..=20 {
            let x = i as f32 / 20.0;
            assert!((film_curve(x, 1.0, 0.0, 0.0) - x).abs() < 1e-6);
        }
        let black = film_curve(0.0, 1.0, 0.6, 0.0);
        assert!(black > 0.03 && black < 0.08, "{black}");
        let mut last = -1.0;
        for i in -40..=160 {
            let y = film_curve(i as f32 / 100.0, 1.2, 0.6, 0.8);
            assert!(y > last, "curve must be monotonic");
            last = y;
        }
    }
}
