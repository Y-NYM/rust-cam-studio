//! Film / camera profiles.
//!
//! Every recipe is built from physical properties of the camera, lens and
//! emulsion it imitates, not from a shared "warm + grain" template:
//!
//! * lens: barrel / fisheye projection, lateral chromatic aberration, soft
//!   corners of plastic meniscus lenses, diffusion glow, vignetting;
//! * light: on-camera flash fall-off, ND filters measured in stops;
//! * capture medium: spectral response (linear-light channel matrix), the film
//!   characteristic curve (toe and shoulder) versus a hard digital clip,
//!   halation from the film base, CCD vertical smear, sensor noise;
//! * processing: digital sharpening halos, video chroma bandwidth, tape
//!   head-switching noise, projector/frame flicker, film grain (texture or
//!   procedural, mono or dye-coloured).
//!
//! Textures (grain, vignette, frames, leaks) are the ones shipped in
//! `assets/tex`; the numeric recipes are documented approximations.

pub const FISHEYE_APERTURE: &str = "mask_fisheyef.png";

/// Identity 3x3 matrix (row-major, `out = M * in`).
pub const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

const LR: f32 = 0.2126;
const LG: f32 = 0.7152;
const LB: f32 = 0.0722;

/// Linear-light saturation matrix that keeps luminance constant.
pub const fn saturation_matrix(s: f32) -> [f32; 9] {
    let k = 1.0 - s;
    [
        LR * k + s, LG * k, LB * k,
        LR * k, LG * k + s, LB * k,
        LR * k, LG * k, LB * k + s,
    ]
}

/// Black-and-white emulsion with the given spectral weights (normalised).
pub const fn panchromatic(r: f32, g: f32, b: f32) -> [f32; 9] {
    let n = r + g + b;
    let (r, g, b) = (r / n, g / n, b / n);
    [r, g, b, r, g, b, r, g, b]
}

/// `a * b` for row-major 3x3 matrices.
pub const fn mat_mul(a: [f32; 9], b: [f32; 9]) -> [f32; 9] {
    let mut out = [0.0; 9];
    let mut r = 0;
    while r < 3 {
        let mut c = 0;
        while c < 3 {
            out[r * 3 + c] = a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c];
            c += 1;
        }
        r += 1;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    /// Film recipe gain in the encoded image space (1.0 = neutral).
    pub exposure: f32,
    /// User exposure compensation in stops, applied in linear light.
    pub exposure_ev: f32,
    /// Recipe exposure in stops (ND filters, deliberate over-exposure).
    pub stops: f32,
    /// Contrast (slope) around 0.5 (1.0 = neutral).
    pub contrast: f32,
    /// Film toe: shadows roll off softly instead of crushing (0 = digital).
    pub toe: f32,
    /// Film shoulder: highlights roll off instead of clipping (0 = digital clip).
    pub shoulder: f32,
    /// Colour saturation (1.0 = neutral, 0.0 = grey).
    pub saturation: f32,
    /// Spectral response of the emulsion / sensor, linear light, row-major.
    pub matrix: [f32; 9],
    /// White balance, -1.0 (cool) .. 1.0 (warm).
    pub temperature: f32,
    /// Green/magenta balance, -1.0 (green) .. 1.0 (magenta).
    pub tint: f32,
    /// Per-channel black point lift.
    pub lift: [f32; 3],
    /// Per-channel gamma (1.0 = neutral). Unequal values give film crossover.
    pub gamma: [f32; 3],
    /// Per-channel white gain.
    pub gain: [f32; 3],
    /// Faded-print black lift, 0.0 .. 1.0.
    pub fade: f32,
    /// Monochrome mix, 0.0 .. 1.0.
    pub mono: f32,
    /// Tint pushed into the shadows.
    pub shadow_tint: [f32; 3],
    /// Tint pushed into the highlights.
    pub highlight_tint: [f32; 3],
    /// Split-tone strength, 0.0 .. 1.0.
    pub split: f32,
    /// Lens diffusion glow (colour preserving).
    pub bloom: f32,
    /// Display-space luma where bloom / star rays start.
    pub bloom_threshold: f32,
    /// Red-orange halation from light reflected by the film base.
    pub halation: f32,
    /// Lens softness (blur mix), 0.0 .. 1.0.
    pub soft: f32,
    /// Extra softness towards the corners (plastic meniscus lenses).
    pub corner_soft: f32,
    /// Lateral chromatic aberration, pixels at the frame corner per 1000 px.
    pub ca: f32,
    /// Digital sharpening / video edge enhancement (unsharp mask amount).
    pub sharpen: f32,
    /// Horizontal chroma misregistration in pixels (at 1000 px wide).
    pub chroma: f32,
    /// Video chroma bandwidth: horizontal chroma blur radius per 1000 px.
    pub chroma_blur: f32,
    /// VHS head-switching band and line jitter.
    pub tape: f32,
    /// Interlaced scanline strength.
    pub scanlines: f32,
    /// CCD vertical smear from bright highlights.
    pub smear: f32,
    /// Shadow-weighted colour sensor noise.
    pub noise: f32,
    /// On-camera flash: bright centre, inverse-square fall-off to the edges.
    pub flash: f32,
    /// Frame-to-frame exposure flicker in stops (cine cameras, projectors).
    pub flicker: f32,
    /// Fisheye projection strength (0.0 = rectilinear).
    pub fisheye: f32,
    /// Stereo lens offset ghosting (multi-lens 3D cameras).
    pub parallax: f32,
    pub prism: f32,
    pub star: f32,
    /// Grain texture file name inside `assets/tex`; `None` = procedural grain.
    pub grain: Option<&'static str>,
    pub grain_amount: f32,
    /// How much of the frame width one grain tile covers.
    pub grain_scale: f32,
    /// Procedural grain size in pixels at 1000 px wide.
    pub grain_size: f32,
    /// 0 = silver (mono) grain, 1 = independent dye clouds per layer.
    pub grain_chroma: f32,
    /// Vignette texture file name inside `assets/tex`.
    pub vignette: Option<&'static str>,
    /// Vignette strength (procedural when `vignette` is `None`).
    pub vignette_amount: f32,
    /// Luminance gate mask (white = keep) inside `assets/tex`.
    pub mask: Option<&'static str>,
    pub mask_strength: f32,
    pub mask_inverted: bool,
    /// RGBA frame overlay (transparent window) inside `assets/tex`.
    pub frame: Option<&'static str>,
    /// Light-leak texture, screen-blended.
    pub leak: Option<&'static str>,
    pub leak_amount: f32,
}

impl Grade {
    pub const NEUTRAL: Grade = Grade {
        exposure: 1.0,
        exposure_ev: 0.0,
        stops: 0.0,
        contrast: 1.0,
        toe: 0.0,
        shoulder: 0.0,
        saturation: 1.0,
        matrix: IDENTITY,
        temperature: 0.0,
        tint: 0.0,
        lift: [0.0; 3],
        gamma: [1.0; 3],
        gain: [1.0; 3],
        fade: 0.0,
        mono: 0.0,
        shadow_tint: [0.0; 3],
        highlight_tint: [0.0; 3],
        split: 0.0,
        bloom: 0.0,
        bloom_threshold: 0.72,
        halation: 0.0,
        soft: 0.0,
        corner_soft: 0.0,
        ca: 0.0,
        sharpen: 0.0,
        chroma: 0.0,
        chroma_blur: 0.0,
        tape: 0.0,
        scanlines: 0.0,
        smear: 0.0,
        noise: 0.0,
        flash: 0.0,
        flicker: 0.0,
        fisheye: 0.0,
        parallax: 0.0,
        prism: 0.0,
        star: 0.0,
        grain: None,
        grain_amount: 0.0,
        grain_scale: 0.55,
        grain_size: 1.2,
        grain_chroma: 0.0,
        vignette: None,
        vignette_amount: 0.0,
        mask: None,
        mask_strength: 1.0,
        mask_inverted: false,
        frame: None,
        leak: None,
        leak_amount: 0.0,
    };

    /// Number of floats sent to the GPU film shader (`uG[17]`).
    pub const GPU_UNIFORMS: usize = 68;

    /// Total linear-light gain: user EV plus recipe stops.
    pub fn exposure_gain(&self) -> f32 {
        let ev = if self.exposure_ev.is_finite() { self.exposure_ev } else { 0.0 };
        let stops = if self.stops.is_finite() { self.stops } else { 0.0 };
        (ev + stops).clamp(-6.0, 6.0).exp2()
    }

    /// Uniform block for `film.glsl`. The first 44 values keep the original layout.
    pub fn gpu_uniforms(&self, has: [f32; 5], alpha: bool, mask_alpha: bool) -> [f32; Self::GPU_UNIFORMS] {
        let g = self;
        let mask_strength = if g.mask_inverted { -g.mask_strength } else { g.mask_strength };
        let mask_mode = if g.mask == Some(FISHEYE_APERTURE) { has[3] * 2.0 } else { has[3] };
        let m = g.matrix;
        [
            g.exposure, g.contrast, g.saturation, g.temperature,
            g.tint, g.fade, g.mono, g.split,
            g.lift[0], g.lift[1], g.lift[2], g.bloom,
            g.gamma[0], g.gamma[1], g.gamma[2], g.bloom_threshold,
            g.gain[0], g.gain[1], g.gain[2], g.soft,
            g.shadow_tint[0], g.shadow_tint[1], g.shadow_tint[2], g.chroma,
            g.highlight_tint[0], g.highlight_tint[1], g.highlight_tint[2], g.scanlines,
            g.grain_amount, g.grain_scale, g.vignette_amount, g.leak_amount,
            mask_strength, g.fisheye, has[0], has[1],
            mask_mode, has[4], has[2], if alpha { 1.0 } else { 0.0 },
            g.star, g.prism, if mask_alpha { 1.0 } else { 0.0 }, g.exposure_gain(),
            m[0], m[1], m[2], g.toe,
            m[3], m[4], m[5], g.shoulder,
            m[6], m[7], m[8], g.halation,
            g.grain_chroma, g.grain_size, g.noise, g.sharpen,
            g.ca, g.corner_soft, g.chroma_blur, g.smear,
            g.flash, g.flicker, g.tape, g.parallax,
        ]
    }

    /// Put a lens / filter accessory in front of a camera.
    pub fn with_accessory(mut self, accessory: Grade) -> Self {
        self.fisheye += accessory.fisheye;
        self.prism += accessory.prism;
        self.star += accessory.star;
        self.exposure *= accessory.exposure;
        self.stops += accessory.stops;
        self.contrast *= accessory.contrast;
        self.saturation *= accessory.saturation;
        self.temperature += accessory.temperature;
        self.tint += accessory.tint;
        self.chroma += accessory.chroma;
        self.ca += accessory.ca;
        self.bloom += accessory.bloom;
        self.flash = (self.flash + accessory.flash).min(1.0);
        self.soft = (self.soft + accessory.soft).min(1.0);
        self.corner_soft = (self.corner_soft + accessory.corner_soft).min(1.0);
        self.vignette_amount = (self.vignette_amount + accessory.vignette_amount).min(1.0);
        self.frame = self.frame.or(accessory.frame);
        if accessory.mask.is_some() {
            self.mask = accessory.mask;
            self.mask_strength = accessory.mask_strength;
            self.mask_inverted = accessory.mask_inverted;
        }
        if accessory.bloom > 0.0 || accessory.star > 0.0 {
            self.bloom_threshold = self.bloom_threshold.min(accessory.bloom_threshold);
        }
        self
    }

    /// Blend the recipe towards neutral (`0.0` = neutral, `1.0` = full recipe).
    pub fn with_strength(mut self, strength: f32) -> Self {
        let t = strength.clamp(0.0, 1.0);
        if t <= 0.0 { return Self { exposure_ev: self.exposure_ev, ..Self::NEUTRAL }; }
        if t >= 1.0 { return self; }
        for v in [&mut self.exposure, &mut self.contrast, &mut self.saturation] { *v = 1.0 + (*v - 1.0) * t; }
        for v in [&mut self.stops, &mut self.toe, &mut self.shoulder, &mut self.temperature, &mut self.tint,
            &mut self.fade, &mut self.mono, &mut self.split, &mut self.bloom, &mut self.halation,
            &mut self.soft, &mut self.corner_soft, &mut self.ca, &mut self.sharpen, &mut self.chroma,
            &mut self.chroma_blur, &mut self.tape, &mut self.scanlines, &mut self.smear, &mut self.noise,
            &mut self.flash, &mut self.flicker, &mut self.fisheye, &mut self.parallax, &mut self.prism,
            &mut self.star, &mut self.grain_amount, &mut self.vignette_amount, &mut self.leak_amount] { *v *= t; }
        for (v, id) in self.matrix.iter_mut().zip(IDENTITY) { *v = id + (*v - id) * t; }
        for i in 0..3 {
            self.lift[i] *= t;
            self.gamma[i] = 1.0 + (self.gamma[i] - 1.0) * t;
            self.gain[i] = 1.0 + (self.gain[i] - 1.0) * t;
        }
        if self.mask.is_some() {
            self.mask_strength *= t;
        }
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// Internal camera id, also the thumbnail file stem.
    pub key: &'static str,
    /// Name shown in the camera UI.
    pub name: &'static str,
    /// Shows the small gold PRO badge (cosmetic in this build).
    pub pro: bool,
    pub grade: Grade,
}

const fn g(key: &'static str, name: &'static str, pro: bool, mut grade: Grade) -> Profile {
    if grade.vignette.is_some() && grade.vignette_amount == 0.0 { grade.vignette_amount = 0.55; }
    Profile { key, name, pro, grade }
}

const N: Grade = Grade::NEUTRAL;

// Spectral responses used by several emulsions.
/// Kodak consumer negative: warm, reds and yellows pushed, blues held back.
const KODAK_WARM: [f32; 9] = mat_mul(saturation_matrix(1.08), [1.06, -0.02, -0.04, 0.0, 1.0, 0.0, -0.03, 0.05, 0.98]);
/// Fujicolor: greens separated, cyan-leaning blues, cooler skin.
const FUJI_GREEN: [f32; 9] = [0.96, 0.06, -0.02, -0.02, 1.05, -0.03, -0.02, 0.06, 0.96];
/// Portra: restrained saturation, clean skin tones.
const PORTRA: [f32; 9] = mat_mul(saturation_matrix(0.9), [1.03, -0.01, -0.02, 0.0, 1.0, 0.0, 0.0, 0.03, 0.97]);
/// Colour infrared (Aerochrome-style false colour): IR -> red, red -> green,
/// green -> blue, blue blocked by a yellow filter. IR reflectance is estimated
/// from chlorophyll (green) minus sky (blue), so foliage turns red and sky blue.
const AEROCHROME: [f32; 9] = [0.2, 1.3, -0.45, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
/// CCD sensors with saturated colour filter arrays and aggressive matrices.
const CCD: [f32; 9] = mat_mul(saturation_matrix(1.22), [1.0, 0.0, 0.0, -0.02, 1.02, 0.0, 0.0, -0.03, 1.03]);

pub static PROFILES: &[Profile] = &[
    g("original", "ORIGINAL", false, N),
    // Silver 35 mm point-and-shoot with Kodak Gold 200: golden highlights,
    // soft negative-film latitude, fine consumer grain.
    g("dclassic", "D CLASSIC", true, Grade {
        matrix: KODAK_WARM, temperature: 0.16, contrast: 1.06, toe: 0.45, shoulder: 0.6,
        split: 0.35, shadow_tint: [-0.02, 0.01, 0.04], highlight_tint: [0.07, 0.04, -0.03],
        halation: 0.05, ca: 0.6,
        grain: Some("grain_dclassic.jpg"), grain_amount: 0.22, grain_chroma: 0.25,
        vignette: Some("vignette_dclassic.jpg"), leak: Some("lightleaks2.jpg"), leak_amount: 0.12,
        ..N
    }),
    // Black compact loaded with Kodak Tri-X 400: panchromatic B&W, punchy
    // midtones, heavy silver grain.
    g("dblack", "D BLACK", true, Grade {
        matrix: panchromatic(0.32, 0.58, 0.10), contrast: 1.26, toe: 0.3, shoulder: 0.45,
        grain: Some("grain_120.jpg"), grain_amount: 0.36, grain_scale: 0.42,
        vignette_amount: 0.32, ca: 0.0,
        ..N
    }),
    // Four-lens 3D camera (Nishika-style) on consumer film: each lens sees
    // the scene from a slightly different position, leaving stereo ghosts.
    g("d3d", "D3D", true, Grade {
        parallax: 0.65, matrix: KODAK_WARM, temperature: 0.05, contrast: 1.1, toe: 0.4, shoulder: 0.5,
        corner_soft: 0.3, ca: 1.6,
        grain: Some("grain_d3d1.jpg"), grain_amount: 0.22, grain_chroma: 0.25, vignette_amount: 0.28,
        ..N
    }),
    // Half-frame camera (18x24 mm) with Fujicolor Superia 400: half the
    // negative area, so grain is coarser and the lens is softer.
    g("dhalf", "D HALF", false, Grade {
        matrix: FUJI_GREEN, temperature: 0.02, contrast: 1.04, toe: 0.5, shoulder: 0.6,
        split: 0.3, shadow_tint: [-0.03, 0.04, 0.02], highlight_tint: [0.04, -0.01, 0.03],
        soft: 0.16, corner_soft: 0.2, ca: 0.8,
        grain: Some("grain_135sr.jpg"), grain_amount: 0.3, grain_scale: 0.9, grain_chroma: 0.3,
        vignette_amount: 0.3,
        ..N
    }),
    // Kodak FunSaver-style disposable with Kodak 800 and built-in flash:
    // flash-lit centre, plastic lens with soft colour-fringed corners.
    g("dfuns", "D FUNS", true, Grade {
        flash: 0.55, matrix: KODAK_WARM, saturation: 1.12, temperature: 0.12, contrast: 1.12,
        toe: 0.35, shoulder: 0.45, corner_soft: 0.45, ca: 2.4,
        grain: Some("grain_dfuns.jpg"), grain_amount: 0.32, grain_chroma: 0.35,
        vignette_amount: 0.42, leak: Some("lightleaks6.jpg"), leak_amount: 0.12,
        ..N
    }),
    // Colour infrared film: foliage turns red/magenta, skies deep blue.
    // Infrared film has no anti-halation layer, so highlights bleed.
    g("ir", "IR", true, Grade {
        matrix: AEROCHROME, contrast: 1.14, saturation: 1.18, toe: 0.3, shoulder: 0.5,
        halation: 0.14, grain: Some("grain_IR.jpg"), grain_amount: 0.26, grain_chroma: 0.3,
        ..N
    }),
    // Rangefinder with Kodak UltraMax 400: saturated, warm, contrasty.
    g("classicu", "CLASSIC U", false, Grade {
        matrix: mat_mul(saturation_matrix(1.12), KODAK_WARM), temperature: 0.1, contrast: 1.12,
        toe: 0.35, shoulder: 0.5, halation: 0.05, ca: 0.7,
        grain: Some("grain_120.jpg"), grain_amount: 0.24, grain_chroma: 0.3, vignette_amount: 0.22,
        ..N
    }),
    // Holga 120: single plastic meniscus lens, heavy vignetting, soft
    // smeared corners, light leaks from the loose back; medium-format grain.
    g("hoga", "HOGA", false, Grade {
        contrast: 1.16, saturation: 1.08, temperature: 0.05, toe: 0.35, shoulder: 0.45,
        soft: 0.12, corner_soft: 0.75, ca: 3.0,
        grain: Some("grain_hoga.jpg"), grain_amount: 0.2, grain_scale: 0.4, grain_chroma: 0.2,
        vignette_amount: 0.7, leak: Some("lightleaks1.jpg"), leak_amount: 0.2,
        ..N
    }),
    // Fujifilm QuickSnap Flash 400: Superia greens, magenta highlights,
    // weak flash, plastic lens.
    g("dqs", "D QS", false, Grade {
        flash: 0.35, matrix: FUJI_GREEN, temperature: -0.04, tint: -0.06, contrast: 1.1,
        toe: 0.4, shoulder: 0.5, split: 0.4, shadow_tint: [-0.04, 0.05, 0.03], highlight_tint: [0.05, -0.02, 0.04],
        corner_soft: 0.35, ca: 1.8,
        grain: Some("grain_dqs.jpg"), grain_amount: 0.28, grain_chroma: 0.35, vignette_amount: 0.32,
        ..N
    }),
    // Pentax 67 with Kodak Portra 400: 6x7 negative, so very fine grain,
    // wide latitude, gentle contrast and clean skin tones.
    g("s67", "S67", true, Grade {
        matrix: PORTRA, temperature: 0.07, contrast: 0.95, toe: 0.6, shoulder: 0.8,
        split: 0.25, shadow_tint: [-0.02, 0.02, 0.03], highlight_tint: [0.05, 0.025, -0.01],
        grain: Some("grain_s67.jpg"), grain_amount: 0.14, grain_scale: 0.3, grain_chroma: 0.2,
        vignette_amount: 0.12, frame: Some("s67_frame_t1.png"),
        ..N
    }),
    // Collage of drugstore prints: warm, glossy, slightly lifted blacks.
    g("collage", "COLLAGE", false, Grade {
        contrast: 1.07, toe: 0.4, shoulder: 0.5, saturation: 1.1, temperature: 0.09, fade: 0.05,
        frame: Some("pattern_frame.jpg"), grain: Some("grain_collage.jpg"), grain_amount: 0.14,
        ..N
    }),
    // Slide projector showing Fujichrome Velvia 50: very saturated, deep
    // blacks (reversal film has no soft toe), warm tungsten lamp, hot spot.
    g("slidep", "SLIDE P", true, Grade {
        matrix: saturation_matrix(1.35), contrast: 1.3, shoulder: 0.3, temperature: 0.1,
        lift: [-0.015, -0.015, -0.01], soft: 0.08, flicker: 0.03,
        grain: Some("grain_slidep.jpg"), grain_amount: 0.12, grain_scale: 0.35,
        mask: Some("mask_slidep_01.jpg"), mask_strength: 0.60, mask_inverted: true,
        ..N
    }),
    // 1970s 126 cartridge camera: aged print with a magenta-red cast,
    // faded cyan dye and lifted blacks.
    g("golf", "GOLF", false, Grade {
        contrast: 0.96, toe: 0.6, shoulder: 0.6, saturation: 0.82, fade: 0.16,
        lift: [0.04, 0.012, 0.025], gamma: [1.06, 0.97, 0.95], temperature: 0.08, tint: 0.1,
        corner_soft: 0.3, ca: 1.2, grain_amount: 0.2, grain_size: 1.6, grain_chroma: 0.4,
        vignette_amount: 0.25,
        ..N
    }),
    // 6-megapixel CCD compact (mid-2000s): cool auto white balance,
    // saturated CFA colours, hard highlight clip, vertical CCD smear,
    // in-camera sharpening halos and chroma noise. No film grain.
    g("ccdr", "CCD R", true, Grade {
        matrix: CCD, temperature: -0.12, contrast: 1.16, sharpen: 0.7, smear: 0.7, bloom: 0.06,
        noise: 0.28, grain: Some("grain_ccdr.jpg"), grain_amount: 0.08, grain_chroma: 1.0,
        vignette_amount: 0.12,
        ..N
    }),
    // Premium zoom compact with Kodak ColorPlus 200: golden, muted blues,
    // sharp centre and the strong vignette of a slow compact zoom.
    g("cpm35", "CPM35", true, Grade {
        matrix: mat_mul(saturation_matrix(1.02), [1.05, 0.0, -0.05, 0.0, 1.0, 0.0, 0.02, 0.06, 0.92]),
        temperature: 0.15, contrast: 1.05, toe: 0.5, shoulder: 0.6, fade: 0.06, halation: 0.04, ca: 0.8,
        grain: Some("grain_cpm35.jpg"), grain_amount: 0.22, grain_chroma: 0.3,
        vignette: Some("vignette_cpm35.jpg"),
        ..N
    }),
    // Wide-angle plastic 35 mm toy camera: Lomo-style saturation and
    // contrast, soft colour-fringed corners, strong vignette.
    g("135sr", "135 SR", true, Grade {
        matrix: saturation_matrix(1.15), contrast: 1.14, temperature: 0.06, toe: 0.3, shoulder: 0.45,
        corner_soft: 0.4, ca: 1.6,
        grain: Some("grain_135sr.jpg"), grain_amount: 0.24, grain_chroma: 0.3, vignette_amount: 0.38,
        ..N
    }),
    // Plastic toy camera (Diana-style): dreamy, low contrast, very soft
    // everywhere, cyan shadows, frequent light leaks.
    g("srx", "SRX", false, Grade {
        contrast: 0.92, saturation: 1.05, toe: 0.6, shoulder: 0.6, fade: 0.06,
        split: 0.45, shadow_tint: [-0.05, 0.03, 0.06], highlight_tint: [0.04, 0.02, -0.02],
        soft: 0.28, corner_soft: 0.6, ca: 2.2,
        grain: Some("grain_135sr.jpg"), grain_amount: 0.2, vignette_amount: 0.55,
        leak: Some("lightleaks5.jpg"), leak_amount: 0.16,
        ..N
    }),
    // Ricoh GR-style digital compact: crisp lens, contrasty "positive"
    // rendering, slightly green auto white balance, hard clip, CCD noise.
    g("grdr", "GRDR", false, Grade {
        contrast: 1.14, saturation: 0.94, temperature: -0.04, tint: -0.07, sharpen: 0.5, noise: 0.16,
        vignette_amount: 0.2,
        ..N
    }),
    // Photo booth: frontal flash, high key, smoothed skin, pink cast.
    g("puli", "PULI", false, Grade {
        flash: 0.7, stops: 0.35, contrast: 0.95, shoulder: 0.6, soft: 0.26, bloom: 0.1,
        temperature: 0.04, tint: 0.1, saturation: 1.02,
        ..N
    }),
    // Square medium format with Portra 160: cyan-green shadows, gentle
    // contrast, fine grain.
    g("kv88", "KV88", false, Grade {
        matrix: PORTRA, temperature: -0.03, tint: -0.07, contrast: 1.0, toe: 0.6, shoulder: 0.7, fade: 0.06,
        split: 0.4, shadow_tint: [-0.05, 0.03, 0.04], highlight_tint: [0.03, 0.02, 0.0],
        grain: Some("grain_kv88.jpg"), grain_amount: 0.16, grain_scale: 0.35, grain_chroma: 0.2,
        vignette_amount: 0.18,
        ..N
    }),
    // Square medium format with Kodak Ektar 100: the most saturated colour
    // negative, vivid reds, very fine grain.
    g("kv80", "KV80", false, Grade {
        matrix: mat_mul(saturation_matrix(1.22), [1.04, -0.02, -0.02, 0.0, 1.0, 0.0, -0.02, 0.0, 1.02]),
        temperature: 0.04, contrast: 1.12, toe: 0.35, shoulder: 0.5,
        grain: Some("grain_kv88.jpg"), grain_amount: 0.1, grain_scale: 0.3, vignette_amount: 0.12,
        ..N
    }),
    // Compact with Fujicolor Natura 1600: available-light ISO 1600 film,
    // coarse dye grain, green-teal shadows, soft contrast.
    g("fxn", "FXN", false, Grade {
        matrix: FUJI_GREEN, tint: -0.1, contrast: 1.0, toe: 0.65, shoulder: 0.6, fade: 0.08, saturation: 0.92,
        split: 0.45, shadow_tint: [-0.05, 0.04, 0.03], highlight_tint: [0.04, 0.02, -0.02],
        grain_amount: 0.34, grain_size: 1.9, grain_chroma: 0.35, vignette_amount: 0.18,
        ..N
    }),
    // Daylight Fujifilm disposable with Fujicolor C200: pastel, cyan skies,
    // low contrast, plastic lens.
    g("fqs", "FQS", false, Grade {
        matrix: mat_mul(saturation_matrix(0.92), FUJI_GREEN), temperature: -0.07, contrast: 0.97,
        toe: 0.55, shoulder: 0.55, stops: 0.2, corner_soft: 0.4, ca: 2.0,
        grain_amount: 0.24, grain_size: 1.4, grain_chroma: 0.3, vignette_amount: 0.34,
        ..N
    }),
    // Hi8 camcorder: better luma than VHS, still narrow chroma bandwidth,
    // edge enhancement, mild tape noise.
    g("dam", "DAM", false, Grade {
        contrast: 1.08, saturation: 0.85, temperature: 0.04, tint: -0.06, sharpen: 0.45, chroma_blur: 3.0,
        noise: 0.16, tape: 0.3, scanlines: 0.04, smear: 0.25,
        ..N
    }),
    // 1980s VHS-C camcorder: bleeding oversaturated chroma, soft luma,
    // ringing edges, tape jitter and head-switching noise.
    g("vclassic", "V CLASSIC", false, Grade {
        contrast: 1.04, saturation: 1.16, temperature: 0.06, soft: 0.2, sharpen: 0.5,
        chroma: 1.2, chroma_blur: 6.0, noise: 0.28, tape: 0.6, scanlines: 0.08, vignette_amount: 0.18,
        ..N
    }),
    // 16 mm reversal (Ektachrome-style) in a spring-wound cine camera:
    // contrasty slide colours, film grain, halation, frame flicker, gate.
    g("v16mm", "V 16MM", true, Grade {
        matrix: saturation_matrix(1.15), temperature: -0.03, contrast: 1.18, toe: 0.2, shoulder: 0.45,
        halation: 0.08, soft: 0.1, flicker: 0.08,
        grain: Some("grain_16mm.jpg"), grain_amount: 0.3, grain_chroma: 0.25,
        mask: Some("mask_16mm_01_r.jpg"),
        ..N
    }),
    // Super 8 on Kodachrome-style reversal: warm saturated colour, tiny
    // frame so heavy grain and softness, strong flicker and gate vignette.
    g("v8mm", "V 8MM", true, Grade {
        matrix: mat_mul(saturation_matrix(1.2), KODAK_WARM), temperature: 0.1, contrast: 1.16,
        toe: 0.25, shoulder: 0.45, halation: 0.1, soft: 0.28, corner_soft: 0.35, flicker: 0.15,
        grain: Some("grain8mm_01.jpg"), grain_amount: 0.4, grain_chroma: 0.3, vignette_amount: 0.42,
        ..N
    }),
    // VHS camcorder (SP): ~240 lines of luma, ~30 lines of chroma, colour
    // misregistration, ringing, snow, head-switching band, CCD smear.
    g("vhs", "VHS", true, Grade {
        contrast: 1.06, saturation: 1.1, temperature: 0.04, soft: 0.32, sharpen: 0.65,
        chroma: 2.0, chroma_blur: 8.0, noise: 0.34, tape: 1.0, scanlines: 0.12, bloom: 0.1, smear: 0.3,
        grain: Some("vhs_grain01.jpg"), grain_amount: 0.1, vignette_amount: 0.16,
        ..N
    }),
    // Cheap 1990s toy camcorder: very low resolution, oversaturated,
    // warm, noisy.
    g("vfuns", "V FUNS", false, Grade {
        contrast: 1.08, saturation: 1.3, temperature: 0.1, soft: 0.45, sharpen: 0.2, chroma_blur: 5.0,
        noise: 0.36, tape: 0.3, scanlines: 0.1,
        grain: Some("vhs_grain16.jpg"), grain_amount: 0.14,
        ..N
    }),
    // MiniDV CCD camcorder: cool white balance, crisp edge enhancement,
    // hard clip, CCD smear, 4:1:1 chroma.
    g("dcr", "DCR", true, Grade {
        matrix: CCD, temperature: -0.08, contrast: 1.1, sharpen: 0.7, smear: 0.55, chroma_blur: 2.0,
        noise: 0.2, scanlines: 0.03,
        grain: Some("grain_dcr_01.jpg"), grain_amount: 0.08, grain_chroma: 1.0,
        mask: Some("mask_dcr_1.png"), mask_strength: 0.25,
        ..N
    }),
    // Cinema negative (Vision3-style) printed for projection: long toe and
    // shoulder, teal shadows / warm highlights, halation, light flicker.
    g("kino", "KINO", true, Grade {
        contrast: 1.02, toe: 0.7, shoulder: 0.9, saturation: 0.95,
        split: 0.6, shadow_tint: [-0.06, 0.02, 0.06], highlight_tint: [0.07, 0.03, -0.04],
        halation: 0.12, soft: 0.08, flicker: 0.04, grain_amount: 0.2, grain_size: 1.3, grain_chroma: 0.2,
        vignette_amount: 0.22,
        ..N
    }),
    // Diffusion (Pro-Mist-style) glow: highlights bloom in their own colour,
    // lifted blacks, softened detail.
    g("glow", "GLOW", true, Grade {
        bloom: 0.62, bloom_threshold: 0.6, soft: 0.3, contrast: 0.94, fade: 0.06, shoulder: 0.5,
        saturation: 0.95, split: 0.3, highlight_tint: [0.05, 0.0, 0.02],
        ..N
    }),
    // Phone video: 4:2:0 chroma subsampling and mild sharpening.
    g("voriginal", "V ORIGINAL", false, Grade {
        sharpen: 0.15, chroma_blur: 1.0,
        ..N
    }),
    g("submit", "SUBMIT", false, Grade {
        contrast: 1.02, shoulder: 0.3,
        ..N
    }),
    // Polaroid pack film (peel-apart): low contrast, cool-cyan shadows,
    // creamy highlights, chemical edge falloff.
    g("paf", "PAF", true, Grade {
        contrast: 0.92, toe: 0.7, shoulder: 0.8, saturation: 0.88, fade: 0.1, temperature: 0.02,
        split: 0.5, shadow_tint: [-0.05, 0.02, 0.05], highlight_tint: [0.05, 0.04, 0.0],
        soft: 0.12, grain: Some("grain_paf.jpg"), grain_amount: 0.2,
        mask: Some("mask_paf.jpg"), mask_inverted: true,
        ..N
    }),
    // Manual SLR with Fuji Pro 400H overexposed (rated below box speed): airy pastel
    // greens and cyans, bright skin, sharp prime lens.
    g("ofm", "OFM", true, Grade {
        matrix: mat_mul(saturation_matrix(0.9), FUJI_GREEN), stops: 0.35, tint: -0.04, contrast: 0.98,
        toe: 0.55, shoulder: 0.85, split: 0.3, shadow_tint: [-0.02, 0.02, 0.03], highlight_tint: [0.0, 0.02, 0.02],
        grain: Some("grain_ofm.jpg"), grain_amount: 0.18, grain_chroma: 0.2, vignette_amount: 0.12,
        ..N
    }),
    // Tungsten cinema film (no remjet) in a still camera: daylight scenes
    // go cool, highlights get strong red halation.
    g("nt16", "NT16", true, Grade {
        temperature: -0.18, contrast: 1.04, toe: 0.5, shoulder: 0.8, fade: 0.06, halation: 0.35,
        grain: Some("grain_16mm.jpg"), grain_amount: 0.26, grain_chroma: 0.3,
        mask: Some("mask_16mm_01_r.jpg"), vignette: Some("vignette_nt16.jpg"),
        ..N
    }),
    // Instant mini film: always-on flash, short tonal range that clips
    // highlights early, slightly cool, soft 60 mm plastic lens.
    g("instc", "INST C", true, Grade {
        flash: 0.45, contrast: 1.15, shoulder: 0.2, saturation: 1.05, temperature: -0.03,
        soft: 0.1, grain: Some("grain_instc.jpg"), grain_amount: 0.12, vignette_amount: 0.2,
        frame: Some("instc_frame01.png"), leak: Some("lightleaks_inst_01.jpg"), leak_amount: 0.16,
        ..N
    }),
    // Square instant monochrome film: neutral B&W with flash.
    g("instsq", "INST SQ", true, Grade {
        matrix: panchromatic(0.3, 0.59, 0.11), flash: 0.3, contrast: 1.18, shoulder: 0.25, fade: 0.04,
        soft: 0.08, grain: Some("grain_instc.jpg"), grain_amount: 0.14, vignette_amount: 0.15,
        frame: Some("instsq_frame01.png"),
        ..N
    }),
    // Square instant colour film: warmer, more saturated, flash.
    g("instsqc", "INST SQ C", true, Grade {
        flash: 0.25, contrast: 1.12, shoulder: 0.25, saturation: 1.1, temperature: 0.06,
        soft: 0.08, grain: Some("grain_instc.jpg"), grain_amount: 0.12, vignette_amount: 0.15,
        frame: Some("instsq_frame01.png"), leak: Some("lightleaks_inst_03.jpg"), leak_amount: 0.14,
        ..N
    }),
    // Instant-film video: the instant palette in motion.
    g("vinstss", "V INST SS", false, Grade {
        contrast: 1.14, shoulder: 0.25, saturation: 0.96, temperature: -0.08, tint: 0.05, fade: 0.05, soft: 0.15,
        split: 0.4, shadow_tint: [-0.04, 0.01, 0.06], highlight_tint: [0.04, 0.0, 0.02],
        grain_amount: 0.12, grain_size: 1.2,
        ..N
    }),
    // Expired colour film: base fog lifts blacks with a magenta cast, dye
    // layers lose speed unequally (crossover), heavy grain, low contrast.
    g("dexp", "D EXP", true, Grade {
        contrast: 0.9, toe: 0.7, shoulder: 0.6, saturation: 0.8, fade: 0.2,
        lift: [0.045, 0.015, 0.04], gamma: [1.08, 0.95, 0.9], temperature: 0.05,
        grain: Some("grain_dexp.jpg"), grain_amount: 0.34, grain_chroma: 0.4,
        vignette: Some("vignette_dexp.jpg"), leak: Some("lightleaks4.jpg"), leak_amount: 0.18,
        ..N
    }),
    // Three-frame 35 mm strip on Fujicolor 200: cool greens and cyan
    // skies, moderate contrast.
    g("135ne", "135 NE", true, Grade {
        matrix: mat_mul(saturation_matrix(1.05), FUJI_GREEN), tint: -0.05,
        temperature: -0.05, contrast: 1.06, toe: 0.45, shoulder: 0.55,
        grain: Some("grain_135sr.jpg"), grain_amount: 0.2, grain_chroma: 0.25,
        frame: Some("135ne_frame_cut2.png"),
        ..N
    }),
    // Mounted Ektachrome slide: clean, cool, contrasty reversal film.
    g("dslide", "D SLIDE", true, Grade {
        matrix: saturation_matrix(1.2), temperature: -0.06, contrast: 1.22, shoulder: 0.3,
        lift: [-0.01, -0.01, -0.005],
        grain: Some("grain_slidep.jpg"), grain_amount: 0.1, grain_scale: 0.35,
        frame: Some("dslide_frame01.png"), leak: Some("lightleaks3.jpg"), leak_amount: 0.1,
        ..N
    }),
    // Twin-lens reflex (6x6) with a 1960s colour print: warm, aged, faded
    // blacks, swirly soft corners from a wide-open Tessar.
    g("sclassic", "S CLASSIC", false, Grade {
        matrix: saturation_matrix(0.85), temperature: 0.14, contrast: 0.98, toe: 0.6, shoulder: 0.7,
        fade: 0.12, gamma: [1.02, 1.0, 0.96], corner_soft: 0.2,
        grain: Some("sclassic_grain.jpg"), grain_amount: 0.18, grain_scale: 0.35, vignette_amount: 0.25,
        frame: Some("sclassic_b_f_01.png"),
        ..N
    }),
    // ND2 filter: one stop less light, with the warm cast of a cheap resin ND.
    g("ndfilter", "ND FILTER", true, Grade {
        stops: -1.0, temperature: 0.04, contrast: 0.98, saturation: 0.97,
        ..N
    }),
    // Circular fisheye (equisolid projection) with heavy lateral CA.
    g("fisheye", "FISHEYE F", true, Grade {
        fisheye: 0.42, ca: 1.8, contrast: 1.04, saturation: 1.02,
        vignette_amount: 0.3, mask: Some(FISHEYE_APERTURE),
        ..N
    }),
    // Full-frame (diagonal) fisheye.
    g("fisheyew", "FISHEYE W", true, Grade {
        fisheye: 0.32, ca: 1.2, contrast: 1.03, vignette_amount: 0.26,
        ..N
    }),
    // Multi-facet prism: dispersed ghost images.
    g("prism", "PRISM", true, Grade {
        prism: 0.45, ca: 2.0, contrast: 1.05, saturation: 1.08, bloom: 0.12,
        ..N
    }),
    // Direct on-camera flash: bright subject, dark corners, cool light.
    g("flashc", "FLASH C", false, Grade {
        flash: 0.8, temperature: -0.04, contrast: 1.06,
        ..N
    }),
    // Cross-screen star filter: thin diagonal rays from point lights.
    g("stars", "STARS", true, Grade {
        star: 0.7, bloom: 0.14, bloom_threshold: 0.7, saturation: 1.04,
        ..N
    }),
];

pub fn profile_by_key(key: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.key == key)
}

pub fn index_of(key: &str) -> Option<usize> {
    PROFILES.iter().position(|p| p.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_keys_are_unique() {
        let mut keys: Vec<&str> = PROFILES.iter().map(|p| p.key).collect();
        keys.sort_unstable();
        let len = keys.len();
        keys.dedup();
        assert_eq!(len, keys.len(), "duplicate profile key");
    }

    #[test]
    fn every_asset_reference_looks_like_a_file() {
        for p in PROFILES {
            for name in [p.grade.grain, p.grade.vignette, p.grade.mask, p.grade.frame, p.grade.leak]
                .into_iter()
                .flatten()
            {
                assert!(name.contains('.'), "profile {} references malformed asset {name}", p.key);
            }
        }
    }

    #[test]
    fn no_two_profiles_share_a_recipe() {
        for (i, a) in PROFILES.iter().enumerate() {
            for b in &PROFILES[i + 1..] {
                assert_ne!(a.grade, b.grade, "{} and {} are identical", a.key, b.key);
            }
        }
    }

    #[test]
    fn colour_matrices_keep_neutral_grey_neutral() {
        // Only the colour-infrared false-colour mapping may tint grey.
        for p in PROFILES.iter().filter(|p| p.key != "ir") {
            let m = p.grade.matrix;
            let rows = [m[0] + m[1] + m[2], m[3] + m[4] + m[5], m[6] + m[7] + m[8]];
            for r in rows {
                assert!((r - rows[0]).abs() < 0.02 && (r - 1.0).abs() < 0.03, "{}: {rows:?}", p.key);
            }
        }
    }

    #[test]
    fn strength_interpolates_matrix_and_new_fields() {
        let ir = profile_by_key("ir").unwrap().grade;
        let half = ir.with_strength(0.5);
        assert!((half.matrix[1] - 0.65).abs() < 1e-6);
        assert!((half.halation - ir.halation * 0.5).abs() < 1e-6);
        assert_eq!(ir.with_strength(0.0), Grade::NEUTRAL);
    }
}
