use crate::render::crop_to_aspect;
use image::{imageops, Rgba, RgbaImage};
use std::ops::Range;

pub const PROFILE: &str = "135ne";
pub const FRAME: &str = "135ne_frame_cut2.png";
pub const SHOTS: usize = 3;
pub const APERTURE_ASPECT: f32 = 337.0 / 499.0;

#[derive(Clone)]
struct Aperture {
    x: Range<u32>,
    y: Range<u32>,
}

fn apertures(frame: &RgbaImage) -> Option<[Aperture; SHOTS]> {
    let (width, height) = frame.dimensions();
    if width == 0 || height < SHOTS as u32 {
        return None;
    }
    let center = width / 2;
    let clear = |x, y| frame.get_pixel(x, y)[3] < 128;
    let mut start = None;
    let mut rows = Vec::new();
    for y in 0..=height {
        if y < height && clear(center, y) {
            start.get_or_insert(y);
        } else if let Some(top) = start.take() {
            if y - top >= height / 8 {
                rows.push(top..y);
            }
        }
    }
    let rows: [Range<u32>; SHOTS] = rows.try_into().ok()?;
    Some(rows.map(|y| {
        let mid = (y.start + y.end) / 2;
        let left = (0..center).rev().find(|&x| !clear(x, mid)).map_or(0, |x| x + 1);
        let right = (center..width).find(|&x| !clear(x, mid)).unwrap_or(width);
        Aperture { x: left..right, y }
    }))
}

/// Fill the three windows with separate images, in shutter order from top to bottom.
pub fn compose(shots: &[RgbaImage], frame: &RgbaImage, max_side: u32) -> Result<RgbaImage, String> {
    if shots.len() != SHOTS || shots.iter().any(|shot| shot.width() == 0 || shot.height() == 0) {
        return Err("135 NE requires three photos".into());
    }
    let windows = apertures(frame).ok_or("135 NE frame does not have three windows")?;
    let sources: Vec<_> = shots.iter().zip(&windows)
        .map(|(shot, window)| crop_to_aspect(shot, window.x.len() as f32 / window.y.len() as f32))
        .collect();

    let mut scale = max_side.max(32) as f32 / frame.width().max(frame.height()) as f32;
    for (source, window) in sources.iter().zip(&windows) {
        scale = scale.min(source.width() as f32 / window.x.len() as f32)
            .min(source.height() as f32 / window.y.len() as f32);
    }
    let scaled = |coordinate: u32| (coordinate as f32 * scale).round() as u32;
    let mut output = RgbaImage::from_pixel(
        scaled(frame.width()).max(1), scaled(frame.height()).max(1), Rgba([8, 8, 8, 255]),
    );
    for (source, window) in sources.iter().zip(windows) {
        let x = scaled(window.x.start);
        let y = scaled(window.y.start);
        let width = (scaled(window.x.end) - x).max(1);
        let height = (scaled(window.y.end) - y).max(1);
        let tile = imageops::resize(source.as_ref(), width, height, imageops::FilterType::Lanczos3);
        imageops::overlay(&mut output, &tile, x.into(), y.into());
    }
    let overlay = imageops::resize(frame, output.width(), output.height(), imageops::FilterType::Triangle);
    imageops::overlay(&mut output, &overlay, 0, 0);
    Ok(output)
}
