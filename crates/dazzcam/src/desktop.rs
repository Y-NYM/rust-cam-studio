use super::*;
use super::desktop_camera::{CameraEvent, CameraFeed};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicI8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const SURFACE: Color32=Color32::from_rgb(24,25,28);
const BORDER: Color32=Color32::from_rgb(49,51,57);
const ACCENT: Color32=Color32::from_rgb(91,210,219);
const MUTED: Color32=Color32::from_rgb(164,167,176);
const SAVE_QUEUE_CAPACITY: usize = 4;

enum DesktopResult {
    Opened(Result<(RgbaImage,PathBuf),String>),
    Preview {
        revision: u64,
        compare: bool,
        source: Arc<RgbaImage>,
        image: egui::ColorImage,
    },
    Saved { capture: bool, result: Result<((u32, u32), PathBuf), String> },
    Mixed(Result<RgbaImage,String>),
}

struct PreviewJob {
    context: egui::Context,
    revision: u64,
    compare: bool,
    source: Arc<RgbaImage>,
    profile: Profile,
    mirror: bool,
    aspect: f32,
    zoom: f32,
    live: bool,
}

struct SaveJob {
    context: egui::Context,
    path: PathBuf,
    content: SaveContent,
    max_side: u32,
    capture: bool,
}

#[derive(Clone)]
struct PhotoInput {
    source: Arc<RgbaImage>,
    profile: Profile,
    mirror: bool,
    aspect: f32,
    zoom: f32,
}

impl PhotoInput {
    fn render(&self, cache: &TexCache, max_side: u32) -> RgbaImage {
        render_photo(&self.source, &self.profile, cache, self.mirror, self.aspect, self.zoom, max_side, false)
    }
}

enum SaveContent {
    Photo(PhotoInput),
    Strip(Box<[PhotoInput; film_strip::SHOTS]>),
}

struct PhotoSaver {
    jobs: Option<mpsc::SyncSender<SaveJob>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl PhotoSaver {
    fn start(results: Sender<DesktopResult>, cache: Arc<TexCache>) -> Self {
        let (jobs, pending) = mpsc::sync_channel::<SaveJob>(SAVE_QUEUE_CAPACITY);
        let worker = std::thread::spawn(move || {
            while let Ok(job) = pending.recv() {
                let result = (|| {
                    let image = match job.content {
                        SaveContent::Photo(photo) => photo.render(&cache, job.max_side),
                        SaveContent::Strip(inputs) => {
                            let frame = cache.rgba(film_strip::FRAME).ok_or("Не удалось загрузить рамку 135 NE")?;
                            let photos: Vec<_> = inputs.iter().map(|input| input.render(&cache, job.max_side)).collect();
                            film_strip::compose(&photos, &frame, job.max_side)?
                        }
                    };
                    photo::save_to_path(&image, &job.path)?;
                    Ok((image.dimensions(), job.path))
                })();
                let _ = results.send(DesktopResult::Saved { capture: job.capture, result });
                job.context.request_repaint();
            }
        });
        Self { jobs: Some(jobs), worker: Some(worker) }
    }

    fn submit(&self, job: SaveJob) -> Result<(), &'static str> {
        match self.jobs.as_ref().expect("photo saver is running").try_send(job) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err("Подождите, сохраняются предыдущие снимки"),
            Err(mpsc::TrySendError::Disconnected(_)) => Err("Не удалось запустить сохранение снимка"),
        }
    }
}

impl Drop for PhotoSaver {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn default_output_directory() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::picture_dir)
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Rust Cam")
}

fn photo_filename(profile: &str) -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("RustCam_{profile}_{timestamp}_{}_{sequence}.jpg", std::process::id())
}

fn consume_shutter(input: &mut egui::InputState) -> bool {
    if !input.focused { return false; }
    let mut shutter = false;
    input.events.retain(|event| {
        if let egui::Event::Key {
            key: egui::Key::Space | egui::Key::Enter,
            pressed: true, repeat, modifiers, ..
        } = event {
            if modifiers.is_none() {
                shutter |= !repeat;
                return false;
            }
        }
        true
    });
    shutter
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: egui::Key, repeat: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat, modifiers }
    }

    #[test]
    fn capture_shortcut_accepts_both_keys_and_discards_repeats() {
        let mut input = egui::InputState::default();
        input.focused = true;
        for shutter in [egui::Key::Space, egui::Key::Enter] {
            input.events = vec![key(shutter, false, egui::Modifiers::NONE)];
            assert!(consume_shutter(&mut input));
            assert!(input.events.is_empty());

            input.events = vec![key(shutter, true, egui::Modifiers::NONE)];
            assert!(!consume_shutter(&mut input));
            assert!(input.events.is_empty());
        }
        input.events = vec![key(egui::Key::Enter, false, egui::Modifiers::CTRL)];
        assert!(!consume_shutter(&mut input));
        assert_eq!(input.events.len(), 1);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum DesktopPanel {
    Catalog,
    Controls,
}

fn render_photo(
    source: &RgbaImage, profile: &Profile, cache: &TexCache,
    mirror: bool, aspect: f32, zoom: f32, max_side: u32, live: bool,
) -> RgbaImage {
    let source = super::desktop_camera::orient_image(source, mirror);
    let source = if zoom > 1.0 {
        std::borrow::Cow::Owned(crop_center(&source, 1.0 / zoom))
    } else {
        source
    };
    let options = RenderOptions { max_side, aspect, seed: 5 };
    if live {
        dazz_core::render::render_live(&source, profile, cache, options)
    } else {
        render(&source, profile, cache, options)
    }
}

fn preview_worker(
    jobs: Receiver<PreviewJob>, results: Sender<DesktopResult>, cache: Arc<TexCache>,
) {
    let mut limit = 640;
    let mut fast_frames = 0;
    while let Ok(job) = jobs.recv() {
        let start = Instant::now();
        let image = render_photo(
            &job.source, &job.profile, &cache, job.mirror, job.aspect,
            job.zoom, if job.live { limit } else { 1000 }, job.live,
        );
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize], image.as_raw(),
        );
        if job.live {
            let elapsed = start.elapsed();
            if elapsed > Duration::from_millis(26) {
                limit = (limit - 128).max(384);
                fast_frames = 0;
            } else if elapsed < Duration::from_millis(12) {
                fast_frames += 1;
                if fast_frames >= 20 {
                    limit = (limit + 128).min(640);
                    fast_frames = 0;
                }
            } else {
                fast_frames = 0;
            }
        }
        if results.send(DesktopResult::Preview {
            revision: job.revision, compare: job.compare, source: job.source, image,
        }).is_err() {
            break;
        }
        job.context.request_repaint();
    }
}

pub(super) struct DesktopState {
    updates: super::updates::Updates,
    has_source: bool,
    source_name: String,
    source_path: Option<PathBuf>,
    search: String,
    group: String,
    compact_panel: Option<DesktopPanel>,
    pub output_dir: PathBuf,
    aspect: f32,
    zoom: f32,
    max_side: u32,
    compare: bool,
    preview_dirty: bool,
    preview_busy: bool,
    preview: Option<TextureHandle>,
    compare_requested: bool,
    displayed_source: Option<Arc<RgbaImage>>,
    preview_tx: mpsc::SyncSender<PreviewJob>,
    saver: PhotoSaver,
    pending_captures: usize,
    strip: Vec<PhotoInput>,
    settings_due: Option<Instant>,
    last_saved: Option<PathBuf>,
    history: Vec<PathBuf>,
    result_tx: Sender<DesktopResult>,
    result_rx: Receiver<DesktopResult>,
    camera: Option<CameraFeed>,
    camera_names: Vec<String>,
    camera_index: usize,
    camera_permission: Arc<AtomicI8>,
    camera_waiting: bool,
    camera_received: bool,
    camera_has_frame: bool,
    shutter_id: Option<egui::Id>,
    camera_source: bool,
    mirror: bool,
    start_camera: bool,
    message: String,
    initial_file: Option<PathBuf>,
    screenshot_path: Option<PathBuf>,
}

pub fn data_directory()->PathBuf {
    if let Some(path)=std::env::var_os("RUSTCAM_DATA_DIR"){return PathBuf::from(path);}
    dirs::data_local_dir().unwrap_or_else(||PathBuf::from(".")).join("RustCam")
}

impl DesktopState {
    pub(super) fn new(saved:&SavedState)->Self {
        let output_dir=std::env::var_os("RUSTCAM_OUTPUT_DIR").map(PathBuf::from)
            .or_else(||saved.get("desktop.output").map(PathBuf::from))
            .unwrap_or_else(default_output_directory);
        let (result_tx,result_rx)=mpsc::channel();
        let (preview_tx, preview_rx) = mpsc::sync_channel(1);
        let textures = Arc::new(TexCache::new());
        let worker_textures = textures.clone();
        let preview_results = result_tx.clone();
        std::thread::spawn(move || preview_worker(preview_rx, preview_results, worker_textures));
        let saver = PhotoSaver::start(result_tx.clone(), textures);
        let args:Vec<_>=std::env::args_os().skip(1).collect();
        let initial_file=args.first().map(PathBuf::from).filter(|p|p.is_file());
        let screenshot_path=args.iter().position(|arg|arg=="--screenshot").and_then(|i|args.get(i+1)).map(PathBuf::from);
        let history=std::fs::read_dir(&output_dir).into_iter().flatten().filter_map(Result::ok).map(|e|e.path())
            .filter(|p|p.extension().and_then(|s|s.to_str()).is_some_and(|e|matches!(e.to_ascii_lowercase().as_str(),"jpg"|"jpeg"|"png"))).collect::<Vec<_>>();
        let mut result=Self{updates:super::updates::Updates::new(),has_source:false,source_name:String::new(),source_path:None,search:String::new(),group:"Все".into(),compact_panel:None,output_dir,
            aspect:saved.f32("desktop.aspect",0.0),zoom:1.0,max_side:saved.usize("desktop.max_side",4096).clamp(1600,16000) as u32,
            compare:false,preview_dirty:false,preview_busy:false,preview:None,compare_requested:false,
            displayed_source:None,preview_tx,saver,pending_captures:0,strip:Vec::new(),settings_due:None,last_saved:None,history,
            result_tx,result_rx,camera:None,camera_names:Vec::new(),camera_index:0,camera_permission:Arc::new(AtomicI8::new(0)),
            camera_waiting:false,camera_received:false,camera_has_frame:false,shutter_id:None,camera_source:false,mirror:saved.bool("desktop.mirror",true),start_camera:args.iter().any(|arg|arg=="--webcam"),message:"Откройте фото или включите веб-камеру".into(),initial_file,screenshot_path};
        result.history.sort_by_key(|p|std::cmp::Reverse(std::fs::metadata(p).and_then(|m|m.modified()).unwrap_or(UNIX_EPOCH)));
        result.history.truncate(12);result
    }
}

impl DazzApp {
    fn desktop_strip(&self) -> bool {
        self.desktop.camera.is_some() && self.film_strip_active()
    }

    fn desktop_changed(&mut self) {
        self.render_rev=self.render_rev.wrapping_add(1);self.desktop.preview_dirty=true;
        if self.desktop.camera.is_some() {
            self.desktop.camera_has_frame = false;
        }
        if !self.desktop_strip() {
            self.desktop.strip.clear();
        }
        self.saved.set("desktop.mirror",self.desktop.mirror);
        self.saved.set("desktop.aspect",self.desktop.aspect);self.saved.set("desktop.max_side",self.desktop.max_side);
        self.desktop.settings_due=Some(Instant::now()+Duration::from_millis(300));
    }

    fn desktop_open(&mut self,path:PathBuf) {
        if self.busy{return;}
        self.desktop.strip.clear();
        self.desktop.camera=None;self.desktop.camera_waiting=false;self.desktop.camera_has_frame=false;self.busy=true;
        self.desktop.message="Открываем фотографию…".into();
        let tx=self.desktop.result_tx.clone();
        std::thread::spawn(move||{
            let result=std::fs::read(&path).map_err(|e|e.to_string()).and_then(|bytes|photo::decode(&bytes)).map(|image|(image,path));
            let _=tx.send(DesktopResult::Opened(result));
        });
    }

    fn desktop_open_dialog(&mut self) {
        if let Some(path)=rfd::FileDialog::new().set_title("Открыть фотографию").add_filter("Фотографии",&["jpg","jpeg","png"]).pick_file(){self.desktop_open(path);}
    }

    fn desktop_start_camera(&mut self, ctx: &egui::Context) {
        self.desktop.strip.clear();
        if self.desktop.camera.is_some()||self.desktop.camera_waiting {
            self.desktop.camera=None;self.desktop.camera_waiting=false;self.desktop.camera_has_frame=false;
            self.desktop.message="Камера остановлена".into();return;
        }
        #[cfg(target_os="macos")]
        if self.desktop.camera_permission.load(Ordering::Relaxed)!=1 {
            let permission=self.desktop.camera_permission.clone();self.desktop.camera_waiting=true;
            permission.store(0, Ordering::Relaxed);
            nokhwa::nokhwa_initialize(move|granted|permission.store(if granted{1}else{-1},Ordering::Relaxed));
            self.desktop.message="Разрешите доступ к камере в системном запросе".into();return;
        }
        self.desktop.camera_received = false;
        self.desktop.camera_has_frame = false;
        self.desktop.displayed_source = None;
        ctx.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
        self.desktop.camera=Some(CameraFeed::start(self.desktop.camera_index, ctx.clone()));
        self.desktop.message="Подключаем камеру…".into();
    }

    fn desktop_capture(&mut self, ctx: &egui::Context) {
        if self.busy || self.desktop.camera.is_none() || !self.desktop.camera_has_frame { return; }
        let Some(source) = self.desktop.displayed_source.clone() else { return; };
        let path = self.desktop.output_dir.join(photo_filename(self.profile().key));
        let mut shot = self.desktop_photo_input(source);
        if self.desktop_strip() {
            shot.profile.grade.frame = None;
            shot.aspect = film_strip::APERTURE_ASPECT;
            if self.desktop.strip.len() < film_strip::SHOTS - 1 {
                self.desktop.strip.push(shot);
                self.desktop.message = format!("135 NE · снято {} из {}", self.desktop.strip.len(), film_strip::SHOTS);
                return;
            }
            let inputs = Box::new([self.desktop.strip[0].clone(), self.desktop.strip[1].clone(), shot]);
            if self.desktop_save(ctx, SaveContent::Strip(inputs), path, true) {
                self.desktop.strip.clear();
            }
        } else {
            self.desktop_save(ctx, SaveContent::Photo(shot), path, true);
        }
    }

    fn desktop_double_exposure(&mut self){
        let Some(paths)=rfd::FileDialog::new().set_title("Выберите два фото для двойной экспозиции").add_filter("Фотографии",&["jpg","jpeg","png"]).pick_files() else{return;};
        if paths.len()!=2{self.desktop.message="Для двойной экспозиции выберите ровно два фото".into();return;}
        self.desktop.strip.clear();
        self.desktop.camera=None;self.desktop.camera_waiting=false;self.desktop.camera_has_frame=false;self.busy=true;let tx=self.desktop.result_tx.clone();
        std::thread::spawn(move||{
            let result=(||{let a=photo::decode(&std::fs::read(&paths[0]).map_err(|e|e.to_string())?)?;let b=photo::decode(&std::fs::read(&paths[1]).map_err(|e|e.to_string())?)?;Ok(blend_layers(&a,&b))})();
            let _=tx.send(DesktopResult::Mixed(result));
        });
    }

    fn desktop_aspect(&self, profile: &Profile)->f32 {
        if self.desktop.aspect>0.0 {self.desktop.aspect}
        else { automatic_aspect(profile) }
    }

    fn desktop_export(&mut self,ctx:&egui::Context,save_as:bool) {
        if self.busy||!self.desktop.has_source{return;}
        if self.desktop_strip() {
            self.desktop.message="135 NE сохранится после трёх снимков".into();
            return;
        }
        let name=photo_filename(self.profile().key);
        let path=if save_as {
            let Some(path)=rfd::FileDialog::new().set_title("Сохранить обработанное фото").set_directory(&self.desktop.output_dir)
                .set_file_name(&name).add_filter("JPEG",&["jpg","jpeg"]).add_filter("PNG без потерь",&["png"]).save_file() else{return;};path
        }else{self.desktop.output_dir.join(name)};
        self.desktop_save(ctx, SaveContent::Photo(self.desktop_photo_input(self.source.clone())), path, false);
    }

    fn desktop_photo_input(&self, source: Arc<RgbaImage>) -> PhotoInput {
        let profile = self.adjusted_profile();
        PhotoInput {
            source, profile,
            mirror: self.desktop.camera_source && self.desktop.mirror,
            aspect: self.desktop_aspect(&profile),
            zoom: self.desktop.zoom,
        }
    }

    fn desktop_save(&mut self, ctx: &egui::Context, content: SaveContent, path: PathBuf, capture: bool) -> bool {
        let job = SaveJob {
            context: ctx.clone(), path, content, capture, max_side: self.desktop.max_side,
        };
        match self.desktop.saver.submit(job) {
            Ok(()) => {
                if capture {
                    self.desktop.pending_captures += 1;
                } else {
                    self.busy = true;
                }
                self.desktop.message = "Сохраняем фотографию…".into();
                true
            }
            Err(message) => {
                self.desktop.message = message.into();
                false
            }
        }
    }

    fn desktop_poll(&mut self,ctx:&egui::Context) {
        if let Some(due) = self.desktop.settings_due {
            let now = Instant::now();
            if due <= now {
                self.desktop.settings_due = None;
                self.save_settings();
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
        let compare = self.desktop.compare || self.desktop.camera.is_none() && ctx.input(|i| {
            i.key_down(egui::Key::Space) && !i.modifiers.command
        }) && !ctx.egui_wants_keyboard_input();
        if self.desktop.compare_requested != compare {
            self.desktop.compare_requested = compare;
            self.desktop.preview_dirty = true;
        }
        while let Ok(result)=self.desktop.result_rx.try_recv(){match result{
            DesktopResult::Opened(result)=>{self.busy=false;match result{
                Ok((image,path))=>{
                    self.desktop.camera_source=false;self.desktop.displayed_source=None;
                    self.source=Arc::new(image);self.desktop.source_name=path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.desktop.source_path=Some(path);self.desktop.has_source=true;self.desktop.zoom=1.0;
                    self.desktop.message="Фото открыто".into();self.desktop_changed();
                },Err(error)=>self.desktop.message=format!("Не удалось открыть фото: {error}"),
            }},
            DesktopResult::Preview { revision, compare, source, image } => {
                self.desktop.preview_busy=false;
                if revision == self.render_rev && compare == self.desktop.compare_requested {
                    if let Some(texture) = &mut self.desktop.preview {
                        texture.set(image, TextureOptions::LINEAR);
                    } else {
                        self.desktop.preview = Some(ctx.load_texture("desktop-preview", image, TextureOptions::LINEAR));
                    }
                    if self.desktop.camera.is_some() && self.desktop.camera_received {
                        self.desktop.displayed_source = Some(source);
                        self.desktop.camera_has_frame = true;
                    }
                }
            },
            DesktopResult::Mixed(result)=>{self.busy=false;match result{
                Ok(image)=>{self.desktop.camera_source=false;self.desktop.displayed_source=None;self.source=Arc::new(image);self.desktop.has_source=true;self.desktop.source_name="Двойная экспозиция · 2 фото".into();self.desktop.source_path=None;self.desktop.zoom=1.0;self.desktop.message="Два фото смешаны. Выберите плёнку и сохраните результат.".into();self.desktop_changed();},
                Err(error)=>self.desktop.message=format!("Не удалось смешать фото: {error}"),
            }},
            DesktopResult::Saved { capture, result } => {
                if capture {
                    self.desktop.pending_captures -= 1;
                } else {
                    self.busy=false;
                }
                match result {
                Ok(((width, height),path))=>{
                    self.desktop.message=format!("Сохранено: {} · {width} × {height}",path.file_name().unwrap_or_default().to_string_lossy());
                    self.desktop.last_saved=Some(path.clone());self.desktop.history.retain(|p|p!=&path);self.desktop.history.insert(0,path);self.desktop.history.truncate(12);
                },Err(error)=>self.desktop.message=format!("Не удалось сохранить фото: {error}"),
            }},
        }}
        if self.desktop.camera_waiting {
            match self.desktop.camera_permission.load(Ordering::Relaxed) {
                1=>{self.desktop.camera_waiting=false;self.desktop_start_camera(ctx);},
                -1=>{self.desktop.camera_waiting=false;self.desktop.message="Доступ к камере не разрешён. Можно открыть фото с диска.".into();},_=>{}
            }
        }
        let mut camera_error=None;
        if let Some(feed)=&self.desktop.camera {
            while let Ok(event)=feed.events.try_recv(){match event{
                CameraEvent::Devices(names,index)=>{self.desktop.camera_names=names;self.desktop.camera_index=index;},
                CameraEvent::Ready(description)=>{self.desktop.message=description;},
                CameraEvent::Error(error)=>camera_error=Some(error),
            }}
            if let Some(image)=feed.latest.lock().ok().and_then(|mut slot|slot.take()) {
                self.source=Arc::new(image);
                if !self.desktop.camera_received {
                    self.render_rev = self.render_rev.wrapping_add(1);
                    self.desktop.camera_received = true;
                    self.desktop.has_source=true;
                    self.desktop.camera_source=true;
                    self.desktop.source_name="Прямой эфир · камера".into();
                    self.desktop.source_path=None;
                }
                self.desktop.preview_dirty=true;
            }
        }
        if let Some(error)=camera_error{self.desktop.camera=None;self.desktop.camera_has_frame=false;self.desktop.strip.clear();self.desktop.message=error;}
        if self.desktop.has_source&&self.desktop.preview_dirty&&!self.desktop.preview_busy {
            let mut profile = self.adjusted_profile();
            let aspect = if self.desktop_strip() {
                profile.grade.frame = None;
                film_strip::APERTURE_ASPECT
            } else {
                self.desktop_aspect(&profile)
            };
            if compare {
                profile.grade = dazz_core::Grade::NEUTRAL;
            }
            let job = PreviewJob {
                context: ctx.clone(), revision: self.render_rev, compare,
                source: self.source.clone(), profile, aspect,
                mirror: self.desktop.camera_source && self.desktop.mirror,
                zoom: self.desktop.zoom, live: self.desktop.camera.is_some() && self.desktop.camera_received,
            };
            self.desktop.preview_busy = self.desktop.preview_tx.try_send(job).is_ok();
            self.desktop.preview_dirty = false;
        }
    }

    pub(super) fn desktop_ui(&mut self,ui:&mut Ui) {
        let ctx=ui.ctx().clone();self.desktop_poll(&ctx);
        if let Some(rect)=ctx.input(|i|i.viewport().inner_rect){
            self.saved.set("desktop.width",rect.width());self.saved.set("desktop.height",rect.height());
        }
        if let Some(path)=self.desktop.initial_file.take(){self.desktop_open(path);}
        if !self.busy && std::mem::take(&mut self.desktop.start_camera){self.desktop_start_camera(&ctx);}
        let focus = ctx.memory(|memory| memory.focused());
        if self.desktop.camera.is_some() && (focus.is_none() || focus == self.desktop.shutter_id)
            && !egui::Popup::is_any_open(&ctx)
            && ctx.input_mut(consume_shutter)
        {
            self.desktop_capture(&ctx);
        }
        if let Some(path)=ctx.input(|i|i.raw.dropped_files.first().map(|f|f.path().to_path_buf())){self.desktop_open(path);}
        let (open,save,quick)=ctx.input(|i|{
            let command=i.modifiers.command;
            (command&&i.key_pressed(egui::Key::O),command&&!i.modifiers.shift&&i.key_pressed(egui::Key::S),command&&i.modifiers.shift&&i.key_pressed(egui::Key::S))
        });
        if open && !self.busy {self.desktop_open_dialog();}if save{self.desktop_export(&ctx,true);}if quick{self.desktop_export(&ctx,false);}
        let visuals=&mut ui.style_mut().visuals;
        visuals.panel_fill=SURFACE;visuals.window_fill=SURFACE;visuals.selection.bg_fill=ACCENT.gamma_multiply(0.3);visuals.selection.stroke.color=ACCENT;
        visuals.widgets.inactive.bg_fill=Color32::from_gray(39);visuals.widgets.inactive.fg_stroke.color=Color32::from_gray(225);
        self.desktop_layout(ui);
        self.desktop.updates.ui(&ctx,self.busy);
        if !self.busy&&(!self.desktop.preview_busy||self.desktop.camera_has_frame)&&self.desktop.initial_file.is_none()
            && !self.desktop.camera_waiting
            && (self.desktop.camera.is_none()||self.desktop.camera_has_frame)
            && (!self.desktop.has_source||self.desktop.preview.is_some()) {
            if let Some(path)=self.desktop.screenshot_path.take() {
                let close=std::env::args().any(|v|v=="--exit-after-screenshot");let context=ctx.clone();
                ctx.request_screenshot(move|image|{
                    let bytes:Vec<u8>=image.pixels.iter().flat_map(|pixel|pixel.to_array()).collect();
                    if let Some(parent)=path.parent(){let _=std::fs::create_dir_all(parent);}
                    if let Some(output)=RgbaImage::from_raw(image.width() as u32,image.height() as u32,bytes){let _=output.save(&path);}
                    if close{context.send_viewport_cmd(egui::ViewportCommand::Close);}
                });
            }
        }
        if self.busy||self.desktop.camera_waiting {ctx.request_repaint_after(Duration::from_millis(40));}
        if (self.desktop.preview_dirty && !self.desktop.preview_busy && self.desktop.has_source)
            || self.desktop.compare != self.desktop.compare_requested && !ctx.input(|i| i.key_down(egui::Key::Space))
        {
            ctx.request_repaint();
        }
        if let Some(due) = self.desktop.settings_due {
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
        }
    }

    fn desktop_layout(&mut self,ui:&mut Ui) {
        let compact = ui.available_width() < 960.0;
        let strip = self.desktop_strip();
        let can_export = !strip && self.desktop.has_source && !self.busy;
        ui.painter().rect_filled(ui.max_rect(),CornerRadius::ZERO,Color32::from_rgb(17,18,21));
        ui.add_space(8.0);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 0)).show(ui, |ui| ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("RUST CAM").strong().size(21.0));
            ui.label(egui::RichText::new("STUDIO").size(11.0).color(ACCENT));
            ui.add_space(22.0);
            if ui.add_enabled(!self.busy,egui::Button::new("Открыть фото").min_size(vec2(116.0,32.0))).on_hover_text("Ctrl / Cmd + O · можно перетащить файл в окно").clicked(){self.desktop_open_dialog();}
            let label=if self.desktop.camera.is_some()||self.desktop.camera_waiting{"Выключить камеру"}else{"Камера"};
            if ui.add_enabled(!self.busy,egui::Button::new(label).min_size(vec2(112.0,32.0))).clicked(){self.desktop_start_camera(ui.ctx());}
            if ui.add_enabled(can_export,egui::Button::new(egui::RichText::new("Сохранить…").strong().color(Color32::BLACK)).fill(ACCENT).min_size(vec2(130.0,34.0))).on_hover_text("Ctrl / Cmd + S").clicked(){self.desktop_export(ui.ctx(),true);}
            if ui.add_enabled(can_export,egui::Button::new("Быстро сохранить").min_size(vec2(130.0,34.0))).on_hover_text("Ctrl / Cmd + Shift + S · в выбранную папку").clicked(){self.desktop_export(ui.ctx(),false);}
        }));
        if compact {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                for (label, panel) in [("Камеры и плёнки", DesktopPanel::Catalog), ("Настройки", DesktopPanel::Controls)] {
                    let selected = self.desktop.compact_panel == Some(panel);
                    if ui.selectable_label(selected, label).clicked() {
                        self.desktop.compact_panel = if selected { None } else { Some(panel) };
                    }
                }
            });
        }
        ui.add_space(10.0);ui.separator();
        let status_lines = ui.painter().layout(
            self.desktop.message.clone(), FontId::proportional(13.0), MUTED,
            (ui.available_width() - 44.0).max(50.0),
        ).size().y;
        egui::Panel::bottom("desktop-status").exact_size((status_lines + 16.0).clamp(32.0, 88.0)).frame(egui::Frame::new().fill(SURFACE).inner_margin(8.0)).show(ui,|ui|{
            ui.horizontal(|ui| {
                if self.busy || self.desktop.pending_captures > 0 || (self.desktop.preview_busy && self.desktop.preview.is_none()) { ui.spinner(); }
                ui.add(egui::Label::new(egui::RichText::new(&self.desktop.message).size(13.0).color(MUTED)).wrap())
                    .on_hover_text(&self.desktop.message);
            });
        });
        if !compact || self.desktop.compact_panel == Some(DesktopPanel::Catalog) {
            egui::Panel::left("desktop-cameras").exact_size(if ui.available_width()>1100.0{244.0}else{212.0})
                .resizable(false).frame(egui::Frame::new().fill(SURFACE).inner_margin(14.0)).show(ui,|ui|self.desktop_catalog(ui));
        }
        if !compact || self.desktop.compact_panel == Some(DesktopPanel::Controls) {
            egui::Panel::right("desktop-controls").exact_size(264.0).resizable(false)
                .frame(egui::Frame::new().fill(SURFACE).inner_margin(16.0)).show(ui,|ui|self.desktop_controls(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::from_rgb(17,18,21)).inner_margin(18.0)).show(ui,|ui| {
            let title=if self.desktop.has_source{self.desktop.source_name.as_str()}else{"Рабочая область"};
            ui.add(egui::Label::new(egui::RichText::new(title).strong().size(14.0)).truncate()).on_hover_text(title);
            if self.desktop.has_source {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.desktop.compare,false,"Результат");
                    ui.selectable_value(&mut self.desktop.compare,true,"Исходник");
                });
            }
            ui.add_space(10.0);
            let mut available=ui.available_rect_before_wrap();
            if self.desktop.camera.is_some()||self.desktop.camera_waiting {available.max.y-=78.0;}
            if self.desktop.has_source {
                if let Some(texture)=self.desktop.preview.as_ref() {
                    let photo=fit_rect(available.shrink(8.0),texture.aspect_ratio());
                    ui.painter().image(texture.id(),photo,Rect::from_min_max(pos2(0.0,0.0),pos2(1.0,1.0)),Color32::WHITE);
                    if self.grid {for i in 1..3 {let t=i as f32/3.0;
                        ui.painter().line_segment([pos2(photo.left()+photo.width()*t,photo.top()),pos2(photo.left()+photo.width()*t,photo.bottom())],Stroke::new(1.0,Color32::from_white_alpha(85)));
                        ui.painter().line_segment([pos2(photo.left(),photo.top()+photo.height()*t),pos2(photo.right(),photo.top()+photo.height()*t)],Stroke::new(1.0,Color32::from_white_alpha(85)));
                    }}
                }else{ui.painter().text(available.center(),Align2::CENTER_CENTER,"Готовим превью…",FontId::proportional(15.0),MUTED);}
            }else{
                ui.painter().rect_stroke(available.shrink(16.0),CornerRadius::same(12),Stroke::new(1.0,BORDER),StrokeKind::Inside);
                let text = if self.desktop.camera.is_some() || self.desktop.camera_waiting {
                    "Ожидаем первый кадр с камеры…"
                } else {
                    "Включите камеру или откройте фото JPEG / PNG"
                };
                centered_text(ui.painter(), available.shrink(26.0), text, 16.0, MUTED);
            }
            if self.desktop.camera.is_some()||self.desktop.camera_waiting {
                let rect=Rect::from_min_size(pos2(available.left(),available.bottom()+12.0),vec2(available.width(),62.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect),|ui|{
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center),|ui|{
                        let label = if strip {
                            format!("Снять кадр {} из {}", self.desktop.strip.len()+1, film_strip::SHOTS)
                        } else {
                            "Сделать снимок".into()
                        };
                        let hint = if strip { "Три кадра сохранятся одним снимком" } else { "Снимок автоматически сохранится в выбранную папку" };
                        let shutter = ui.add_enabled(self.desktop.camera_has_frame&&!self.busy,
                            egui::Button::new(egui::RichText::new(label).strong().color(Color32::BLACK)).fill(ACCENT).min_size(vec2(190.0,42.0)))
                            .on_hover_text(hint);
                        self.desktop.shutter_id = Some(shutter.id);
                        if shutter.clicked() { self.desktop_capture(ui.ctx()); }
                        ui.label(egui::RichText::new(if strip { "Пробел или Enter · 135 NE" } else { "Пробел или Enter" }).size(13.0).color(MUTED));
                    });
                });
            }
        });
    }

    fn desktop_catalog(&mut self,ui:&mut Ui) {
        ui.label(egui::RichText::new("Камеры и плёнки").strong().size(16.0));ui.add_space(10.0);
        ui.add(egui::TextEdit::singleline(&mut self.desktop.search)
            .hint_text(egui::RichText::new("Найти камеру…").color(MUTED))
            .desired_width(f32::INFINITY));
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui|{for group in ["Все","Фото","Inst","Видео","Линзы"]{ui.selectable_value(&mut self.desktop.group,group.to_owned(),group);}});
        ui.add_space(10.0);ui.separator();
        let query=self.desktop.search.to_lowercase();
        let indices:Vec<usize>=self.camera_order.iter().filter_map(|key|PROFILES.iter().position(|p|p.key==key)).filter(|index|{
            let key=PROFILES[*index].key;let group=camera_group(key);
            let show=match self.desktop.group.as_str(){"Фото"=>group=="DIGITAL","Inst"=>group=="INST COLLECTION","Видео"=>group=="VIDEO","Линзы"=>group=="ACCESSORY",_=>true};
            show&&(query.is_empty()||display_name(key).to_lowercase().contains(&query)||key.contains(&query))
        }).collect();
        egui::ScrollArea::vertical().id_salt("desktop-camera-list").auto_shrink([false,false]).show(ui,|ui|{
            let card_w=(ui.available_width()-8.0)/2.0;
            for row in indices.chunks(2){ui.horizontal(|ui|{
                for &index in row {
                    let key=PROFILES[index].key;let accessory=camera_group(key)=="ACCESSORY";
                    let selected=if accessory{self.lens==Some(index)}else{self.selected==index};
                    let (rect,response)=ui.allocate_exact_size(vec2(card_w,92.0),Sense::click());
                    response.widget_info(||egui::WidgetInfo::selected(egui::Role::Button,true,selected,display_name(key)));
                    let fill=if selected{Color32::from_rgb(39,64,69)}else if response.hovered(){Color32::from_gray(46)}else{Color32::from_gray(32)};
                    ui.painter().rect_filled(rect,CornerRadius::same(8),fill);
                    if selected{ui.painter().rect_stroke(rect,CornerRadius::same(8),Stroke::new(1.2,ACCENT),StrokeKind::Inside);}
                    let asset=if accessory {
                        format!("ui/{}.png",match key{"ndfilter"=>"lens_ndfilter","fisheyew"=>"lens_fisheyew","flashc"=>"lens_flashc","prism"=>"lens_prism","stars"=>"lens_star",_=>"lens_fisheyef"})
                    }else{super::reference_ui::camera_asset(key)};
                    self.reference_icon(ui.painter(),&asset,Rect::from_center_size(rect.center()-vec2(0.0,9.0),vec2(56.0,50.0)),Color32::WHITE);
                    let caption = Rect::from_min_max(
                        pos2(rect.left() + 5.0, rect.bottom() - 31.0),
                        pos2(rect.right() - 5.0, rect.bottom() - 3.0),
                    );
                    centered_text(ui.painter(), caption, display_name(key), 12.0, Color32::WHITE);
                    let response = response.on_hover_text(display_name(key));
                    if response.clicked(){
                        if accessory {self.lens=if selected{None}else{Some(index)};}else{self.selected=index;self.mode=0;}
                        self.desktop_changed();
                        if self.desktop.camera.is_some() && response.clicked_by(egui::PointerButton::Primary) {
                            response.surrender_focus();
                        }
                    }
                }
            });ui.add_space(4.0);}
            if indices.is_empty(){ui.label(egui::RichText::new("Камеры не найдены").color(MUTED));}
        });
    }

    fn desktop_controls(&mut self,ui:&mut Ui) {
        egui::ScrollArea::vertical().id_salt("desktop-adjustments").auto_shrink([false,false]).show(ui,|ui|{
            ui.label(egui::RichText::new("Съёмка").strong());
            if !self.desktop.camera_names.is_empty(){
                let previous=self.desktop.camera_index;
                let name = self.desktop.camera_names.get(self.desktop.camera_index).cloned().unwrap_or_default();
                egui::ComboBox::from_id_salt("desktop-webcams").selected_text(&name).width(210.0).truncate().show_ui(ui,|ui|{
                    for (index,name) in self.desktop.camera_names.iter().enumerate(){ui.selectable_value(&mut self.desktop.camera_index,index,name);}
                }).response.on_hover_text(name);
                if previous!=self.desktop.camera_index {self.desktop.camera=None;self.desktop_start_camera(ui.ctx());}
            }
            ui.label(egui::RichText::new("Встроенная или USB-камера\nЭффект виден до снимка").size(12.0).color(MUTED));
            if ui.checkbox(&mut self.desktop.mirror,"Отразить по горизонтали").on_hover_text("Одинаково в превью и на сохранённом снимке. Только для веб-камеры.").changed(){self.desktop_changed();}
            if self.desktop.camera.is_none()&&!self.desktop.camera_waiting&&ui.add_enabled(!self.busy,egui::Button::new("Включить камеру")).clicked(){self.desktop_start_camera(ui.ctx());}
            ui.add_space(10.0);ui.separator();ui.add_space(10.0);
            ui.label(egui::RichText::new(display_name(self.profile().key)).strong().size(19.0));
            ui.label(egui::RichText::new("Настройки фотографии").size(12.0).color(MUTED));
            ui.add_space(16.0);let mut changed=false;
            ui.label(egui::RichText::new("Эффект").strong());
            changed|=ui.add(egui::Slider::new(&mut self.film_strength,0.0..=1.0).text("Сила").fixed_decimals(2)).changed();
            changed|=ui.add_enabled(self.profile().grade.grain.is_some() && self.film_strength > 0.0,egui::Slider::new(&mut self.grain,0.0..=2.0).text("Зерно").fixed_decimals(2)).changed();
            changed|=ui.add(egui::Slider::new(&mut self.saturation,0.0..=2.0).text("Цвет").fixed_decimals(2)).changed();
            let grade = self.profile().grade;
            let lens_has_frame = self.lens.is_some_and(|index| {
                let grade = PROFILES[index].grade;
                grade.frame.is_some() || grade.mask.is_some()
            });
            let has_frame=grade.frame.is_some()||grade.mask.is_some()||lens_has_frame||self.camera_option(1)>0||self.camera_option(2)>0;
            changed|=ui.add_enabled(has_frame && self.film_strength > 0.0,egui::Checkbox::new(&mut self.frame_on,"Плёночная рамка")).changed();
            if ui.add_enabled(!self.busy,egui::Button::new("Двойная экспозиция…")).clicked(){self.desktop_double_exposure();}
            if let Some(lens)=self.lens {ui.horizontal_wrapped(|ui|{ui.label(format!("Линза: {}",display_name(PROFILES[lens].key)));if ui.small_button("Убрать").clicked(){self.lens=None;changed=true;}});}
            ui.add_space(12.0);ui.separator();ui.add_space(10.0);ui.label(egui::RichText::new("Свет и баланс белого").strong());
            ui.horizontal(|ui| {
                changed |= ui.add(egui::Slider::new(&mut self.ev, -6.0..=6.0).text("EV").step_by(0.1)
                    .custom_formatter(|ev, _| format!("{ev:+.1}")))
                    .on_hover_text("Экспокоррекция в ступенях. Плюс осветляет, минус затемняет.").changed();
                if ui.small_button("Сброс").on_hover_text("Вернуть 0 EV").clicked() {
                    self.ev = 0.0;
                    changed = true;
                }
            });
            changed|=ui.add(egui::Slider::new(&mut self.wb_temp,2000.0..=10000.0).text("K").step_by(100.0)).changed();
            changed|=ui.add(egui::Slider::new(&mut self.wb_tint,-100.0..=100.0).text("Оттенок").fixed_decimals(0)).changed();
            if ui.small_button("Нейтральный баланс").clicked(){self.wb_temp=5500.0;self.wb_tint=0.0;changed=true;}
            ui.add_space(12.0);ui.separator();ui.add_space(10.0);ui.label(egui::RichText::new("Кадрирование").strong());
            if self.desktop_strip() {
                ui.label(egui::RichText::new("Формат ячейки 135 NE").color(MUTED));
                if !self.desktop.strip.is_empty() && ui.small_button("Начать серию заново").clicked() {
                    self.desktop.strip.clear();
                    self.desktop.message="135 NE · серия сброшена".into();
                }
            } else {
                let previous=self.desktop.aspect;
                egui::ComboBox::from_id_salt("desktop-aspect").selected_text(aspect_name(self.desktop.aspect)).width(210.0).show_ui(ui,|ui|{
                    for (label,value) in [("Авто",0.0),("Квадрат · 1:1",1.0),("Портрет · 3:4",0.75),("Альбом · 4:3",4.0/3.0),("Широкий · 16:9",16.0/9.0)]{ui.selectable_value(&mut self.desktop.aspect,value,label);}
                });
                changed|=previous!=self.desktop.aspect;
            }
            changed|=ui.add(egui::Slider::new(&mut self.desktop.zoom,1.0..=3.0).text("Приблизить").fixed_decimals(2)).changed();
            ui.checkbox(&mut self.grid,"Сетка на превью");
            if self.profile().key=="kv88" {
                ui.add_space(12.0);ui.separator();ui.label(egui::RichText::new("Параметры KV88").strong());
                for set in option_sets("kv88") {let mut value=self.camera_option(set.slot);let old=value;
                    ui.label(set.title);
                    egui::ComboBox::from_id_salt(("desktop-kv88",set.slot)).selected_text(set.choices[value.min(set.choices.len()-1)]).width(210.0).show_ui(ui,|ui|{
                        for (index,label) in set.choices.iter().enumerate(){ui.selectable_value(&mut value,index,*label);}
                    });
                    if value!=old {let key=self.profile().key;let entry=self.camera_options.entry(key.into()).or_default();match set.slot{0=>entry.color=value,1=>entry.frame=value,2=>entry.perforations=value,3=>entry.jitter=value,_=>entry.halation=value};changed=true;}
                }
            }
            ui.add_space(12.0);ui.separator();ui.add_space(10.0);ui.label(egui::RichText::new("Сохранение").strong());
            let previous=self.desktop.max_side;
            egui::ComboBox::from_id_salt("desktop-resolution").selected_text(if self.desktop.max_side==16000{"Исходное разрешение".into()}else{format!("До {} px",self.desktop.max_side)}).width(210.0).show_ui(ui,|ui|{
                for (text,value) in [("До 1600 px",1600),("До 2560 px",2560),("До 4096 px",4096),("Исходное разрешение",16000)]{ui.selectable_value(&mut self.desktop.max_side,value,text);}
            });changed|=previous!=self.desktop.max_side;
            ui.label(egui::RichText::new("JPEG — высокое качество\nPNG — без потерь").size(12.0).color(MUTED));
            if ui.button("Выбрать папку сохранения…").clicked(){
                if let Some(path)=rfd::FileDialog::new().set_directory(&self.desktop.output_dir).pick_folder(){
                    self.desktop.output_dir=path;
                    self.saved.set("desktop.output",self.desktop.output_dir.to_string_lossy());
                    changed=true;
                }
            }
            ui.add(egui::Label::new(egui::RichText::new(self.desktop.output_dir.to_string_lossy()).size(11.0).color(MUTED)).wrap());
            if ui.button("Открыть папку").clicked(){
                match std::fs::create_dir_all(&self.desktop.output_dir){
                    Ok(())=>reveal_folder(&self.desktop.output_dir),
                    Err(error)=>self.desktop.message=format!("Не удалось открыть папку: {error}"),
                }
            }
            if self.saved.get("desktop.output").is_some() && ui.small_button("Папка по умолчанию").clicked(){
                self.desktop.output_dir=default_output_directory();
                self.saved.remove("desktop.output");
                changed=true;
            }
            ui.add_space(12.0);
            if ui.button("Сбросить настройки фото").clicked(){self.ev=0.0;self.wb_temp=5500.0;self.wb_tint=0.0;self.warmth=0.0;self.film_strength=1.0;self.saturation=1.0;self.grain=1.0;self.frame_on=true;self.lens=None;self.desktop.zoom=1.0;self.desktop.aspect=0.0;self.camera_options.remove(self.profile().key);changed=true;}
            if !self.desktop.history.is_empty(){ui.add_space(12.0);ui.separator();ui.label(egui::RichText::new("Последние сохранения").strong());
                for path in self.desktop.history.clone().into_iter().take(6){if ui.add(egui::Button::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate()).on_hover_text(path.to_string_lossy()).clicked(){reveal_folder(&path);}}
            }
            if changed{self.desktop_changed();}
        });
    }
}

fn centered_text(painter: &Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    let galley = painter.layout(text.to_owned(), FontId::proportional(size), color, rect.width().max(1.0));
    painter.with_clip_rect(rect).galley(rect.center() - galley.size() * 0.5, galley, color);
}

fn aspect_name(aspect:f32)->&'static str {if aspect==0.0{"Авто"}else if (aspect-1.0).abs()<0.01{"Квадрат · 1:1"}else if (aspect-0.75).abs()<0.01{"Портрет · 3:4"}else if (aspect-4.0/3.0).abs()<0.01{"Альбом · 4:3"}else{"Широкий · 16:9"}}

fn automatic_aspect(profile: &Profile) -> f32 {
    match profile.grade.frame {
        Some("instsq_frame01.png") => 1.0,
        Some("instc_frame01.png") => 3.0 / 4.0,
        _ => 0.0,
    }
}

fn reveal_folder(path:&Path) {
    #[cfg(target_os="windows")] let mut command=Command::new("explorer.exe");
    #[cfg(target_os="macos")] let mut command=Command::new("open");
    #[cfg(not(any(target_os="windows",target_os="macos")))] let mut command=Command::new("xdg-open");
    let _=command.arg(path).spawn();
}

pub fn render_cli()->Option<Result<(),String>> {
    let args:Vec<_>=std::env::args().skip(1).collect();
    if args.first().map(String::as_str)!=Some("--render"){return None;}
    Some((||{
        let input=args.get(1).ok_or("Укажите исходное фото после --render")?;
        let value=|flag:&str|args.iter().position(|v|v==flag).and_then(|i|args.get(i+1));
        let output=value("--output").ok_or("Укажите --output result.jpg или result.png")?;
        let key=value("--camera").map(String::as_str).unwrap_or("original");
        let mut profile=*PROFILES.iter().find(|p|p.key==key).ok_or("Неизвестная камера")?;
        if key=="original"{profile.grade=dazz_core::Grade::NEUTRAL;}
        let source=photo::decode(&std::fs::read(input).map_err(|e|e.to_string())?)?;
        let aspect = automatic_aspect(&profile);
        let out=render(&source,&profile,&TexCache::new(),RenderOptions{max_side:4096,aspect,seed:5});
        photo::save_to_path(&out,Path::new(output))
    })())
}
