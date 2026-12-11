use image::RgbaImage;
use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc, Mutex};
use eframe::egui;
use nokhwa::{pixel_format::{FormatDecoder, RgbAFormat}, utils::{FrameFormat, Resolution}};
#[cfg(not(target_os = "windows"))]
use nokhwa::{Camera, utils::{ApiBackend, CameraFormat, RequestedFormat, RequestedFormatType}};

// Release the previous device before a rapid stop/start or device switch opens it again.
static CAMERA_SESSION: Mutex<()> = Mutex::new(());

pub enum CameraEvent {
    Devices(Vec<String>, usize),
    Ready(String),
    Error(String),
}

pub struct CameraFeed {
    pub latest: Arc<Mutex<Option<RgbaImage>>>,
    pub events: mpsc::Receiver<CameraEvent>,
    stop: Arc<AtomicBool>,
}

pub(super) fn decode_frame(resolution: Resolution, format: FrameFormat, bytes: &[u8]) -> Result<RgbaImage, String> {
    if format == FrameFormat::MJPEG {
        return image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
            .map(|image| image.into_rgba8()).map_err(|error| error.to_string());
    }
    let rgba = RgbAFormat::write_output(format, resolution, bytes).map_err(|error| error.to_string())?;
    RgbaImage::from_raw(resolution.width(), resolution.height(), rgba)
        .ok_or_else(|| "Некорректный кадр камеры".into())
}

pub(super) fn orient_image(image: &RgbaImage, mirror: bool) -> std::borrow::Cow<'_, RgbaImage> {
    if mirror {std::borrow::Cow::Owned(image::imageops::flip_horizontal(image))}
    else {std::borrow::Cow::Borrowed(image)}
}

pub(super) struct Capture {
    output: Arc<Mutex<Option<RgbaImage>>>,
    stop: Arc<AtomicBool>,
    events: mpsc::Sender<CameraEvent>,
    context: egui::Context,
    description: std::cell::RefCell<Option<String>>,
}

impl Capture {
    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub(super) fn devices(&self, names: Vec<String>, selected: usize) -> Result<usize, String> {
        let Some(last) = names.len().checked_sub(1) else {
            return Err("Система не обнаружила встроенную или USB-камеру.".into());
        };
        let selected = selected.min(last);
        self.description.replace(Some(names[selected].clone()));
        self.send(CameraEvent::Devices(names, selected));
        Ok(selected)
    }

    pub(super) fn publish(&self, image: RgbaImage) {
        if self.stopped() {
            return;
        }
        let (width, height) = image.dimensions();
        if let Ok(mut slot) = self.output.lock() {
            *slot = Some(image);
        }
        if let Some(name) = self.description.take() {
            self.send(CameraEvent::Ready(format!("{name} · {width} × {height}")));
        } else {
            self.context.request_repaint();
        }
    }

    fn send(&self, event: CameraEvent) {
        let _ = self.events.send(event);
        self.context.request_repaint();
    }
}

#[cfg(not(target_os = "windows"))]
fn run_native(capture: &Capture, selected: usize) -> Result<(), String> {
    let devices = nokhwa::query(ApiBackend::Auto).map_err(|error| error.to_string())?;
    let selected = capture.devices(devices.iter().map(|d| d.human_name()).collect(), selected)?;
    let index = devices[selected].index();
    let request = RequestedFormat::new::<RgbAFormat>(RequestedFormatType::Closest(
        CameraFormat::new(Resolution::new(1280, 720), FrameFormat::MJPEG, 30),
    ));
    let mut camera = Camera::new(index.clone(), request).or_else(|_| {
        Camera::new(index.clone(), RequestedFormat::new::<RgbAFormat>(RequestedFormatType::None))
    }).map_err(|error| error.to_string())?;
    camera.open_stream().map_err(|error| error.to_string())?;
    while !capture.stopped() {
        let frame = camera.frame().map_err(|error| error.to_string())?;
        let image = decode_frame(frame.resolution(), frame.source_frame_format(), frame.buffer())?;
        capture.publish(image);
    }
    let _ = camera.stop_stream();
    Ok(())
}

impl CameraFeed {
    pub fn start(selected: usize, context: egui::Context) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let capture = Capture {
            output: latest.clone(),
            stop: stop.clone(),
            events: tx,
            context,
            description: Default::default(),
        };
        std::thread::spawn(move || {
            let _session = CAMERA_SESSION.lock().unwrap_or_else(|error| error.into_inner());
            if capture.stopped() { return; }
            #[cfg(target_os = "windows")]
            let result = super::windows_camera::run(&capture, selected);
            #[cfg(not(target_os = "windows"))]
            let result = run_native(&capture, selected);
            if let Err(error) = result {
                if !capture.stopped() {
                    capture.send(CameraEvent::Error(format!(
                        "Не удалось получить изображение с камеры. Проверьте, что камера подключена, свободна и разрешена в настройках конфиденциальности.\n{error}"
                    )));
                }
            }
        });
        Self{latest,events,stop}
    }
}

impl Drop for CameraFeed {fn drop(&mut self){self.stop.store(true,Ordering::Relaxed);}}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_webcam_mjpeg_without_optional_nokhwa_decoder() {
        let image=image::RgbImage::from_pixel(16,12,image::Rgb([180,80,30]));let mut bytes=Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes,95).encode_image(&image).unwrap();
        let resolution = Resolution::new(16, 12);
        let decoded=decode_frame(resolution, FrameFormat::MJPEG, &bytes).unwrap();assert_eq!(decoded.dimensions(),(16,12));
        assert!(decoded.pixels().all(|p|p[3]==255&&(p[0] as i16-180).abs()<5));
        assert!(decode_frame(resolution, FrameFormat::MJPEG, b"bad frame").is_err());
    }

    #[test]
    fn camera_orientation_changes_only_horizontal_direction() {
        let mut image=RgbaImage::new(2,2);
        image.put_pixel(0,0,image::Rgba([255,0,0,255]));image.put_pixel(1,0,image::Rgba([0,0,255,255]));
        image.put_pixel(0,1,image::Rgba([0,255,0,255]));image.put_pixel(1,1,image::Rgba([255,255,255,255]));
        let mirrored=orient_image(&image,true);
        assert_eq!(mirrored.get_pixel(0,0),image.get_pixel(1,0));assert_eq!(mirrored.get_pixel(0,1),image.get_pixel(1,1));
        assert_eq!(orient_image(&mirrored,true).as_ref(),&image);assert_eq!(orient_image(&image,false).as_ref(),&image);
    }

    #[test]
    #[ignore = "Requires a connected physical webcam and camera permission"]
    fn physical_webcam_stream_and_restart() {
        for _ in 0..2 {
            let feed=CameraFeed::start(0, egui::Context::default());
            let started=std::time::Instant::now();
            let deadline=started+std::time::Duration::from_secs(20);
            let mut frames=0;
            let mut warmup=started;
            while frames<34 {
                while let Ok(event)=feed.events.try_recv(){
                    match event {
                        CameraEvent::Error(error) => panic!("{error}"),
                        CameraEvent::Ready(description) => eprintln!("{description}: first frame in {:?}", started.elapsed()),
                        CameraEvent::Devices(..) => {}
                    }
                }
                if let Some(image)=feed.latest.lock().unwrap().take(){
                    assert!(image.width()>0&&image.height()>0);
                    frames+=1;
                    if frames == 4 { warmup = std::time::Instant::now(); }
                }
                assert!(std::time::Instant::now()<deadline,"Timed out waiting for physical camera frames");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            eprintln!("Capture rate: {:.1} FPS", 30.0 / warmup.elapsed().as_secs_f64());
        }
    }
}
