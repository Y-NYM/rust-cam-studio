use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use eframe::egui;
use jni::{JNIEnv, JavaVM, objects::{GlobalRef, JObject, JClass, JByteArray, JByteBuffer, JString, JValue, JFloatArray}, sys::{jint,jboolean,jfloat}};
use dazz_core::{Profile,Textures};
use super::{Assets,TexCache,settings::LensInfo};

static VM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY: Mutex<Option<GlobalRef>> = Mutex::new(None);
static FRAME: Mutex<Option<egui::ColorImage>> = Mutex::new(None);
static UI: Mutex<Option<egui::Context>> = Mutex::new(None);
static EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
static FILM_TEXTURES: Mutex<Option<[Option<&'static str>;5]>> = Mutex::new(None);
pub enum Event { Photo(Vec<u8>,bool,f32), PhotoFailed, Imported(Vec<u8>), Error(String), Recording(bool), Video(PathBuf,PathBuf), Back }

fn wake_ui() {
    let ctx = UI.lock().ok().and_then(|ui| ui.clone());
    if let Some(ctx) = ctx {
        // An immediate egui repaint schedules two passes. One pass is enough
        // for a new camera frame or an event from the Java worker threads.
        ctx.request_repaint_after(std::time::Duration::from_millis(1));
    }
}

fn post(event: Event) {
    if let Ok(mut queue) = EVENTS.lock() {
        if queue.len() >= 32 {
            // Never let repeated driver errors hide recording/capture completion.
            if let Some(i) = queue.iter().position(|e| matches!(e, Event::Error(_))) {
                queue.remove(i);
            } else {
                return;
            }
        }
        queue.push_back(event);
    }
    wake_ui();
}
pub fn poll()->Vec<Event>{EVENTS.lock().map(|mut q|q.drain(..).collect()).unwrap_or_default()}
pub fn frame() -> Option<egui::ColorImage> { FRAME.lock().ok()?.take() }
pub fn clear_ui() {
    if let Ok(mut ui) = UI.lock() { *ui = None; }
    if let Ok(mut frame) = FRAME.lock() { *frame = None; }
}
pub fn bind_activity(vm:*mut std::ffi::c_void,activity:*mut std::ffi::c_void)->Result<(),String>{
    let vm=unsafe{JavaVM::from_raw(vm.cast())}.map_err(|e|e.to_string())?;
    let mut env=vm.attach_current_thread().map_err(|e|e.to_string())?;
    let object=unsafe{JObject::from_raw(activity.cast())};
    let global=env.new_global_ref(object).map_err(|e|e.to_string())?;
    drop(env);let _=VM.set(vm);*ACTIVITY.lock().map_err(|e|e.to_string())?=Some(global);
    clear_ui();
    if let Ok(mut events) = EVENTS.lock() { events.clear(); }
    if let Ok(mut names)=FILM_TEXTURES.lock(){*names=None;}
    Ok(())
}
pub fn init(ctx: &egui::Context)->Result<(),String>{
    *UI.lock().map_err(|e|e.to_string())? = Some(ctx.clone());
    with(|env,activity|{let shader=env.new_string(include_str!("film.glsl"))?;env.call_method(activity,"configure","(Ljava/lang/String;)V",&[JValue::Object(&shader)])?;Ok(())})
}
fn with<T>(call:impl FnOnce(&mut JNIEnv<'_>,&JObject<'_>)->jni::errors::Result<T>)->Result<T,String>{
    let vm=VM.get().ok_or("Android VM unavailable")?;let reference=ACTIVITY.lock().map_err(|e|e.to_string())?;let activity=reference.as_ref().ok_or("Android activity unavailable")?;
    let mut env=vm.attach_current_thread().map_err(|e|e.to_string())?;
    let result=call(&mut env,activity.as_obj()).map_err(|e|e.to_string());
    if env.exception_check().unwrap_or(false){let _=env.exception_describe();let _=env.exception_clear();}
    result
}
pub fn call(name:&str){if let Err(e)=with(|env,a|{env.call_method(a,name,"()V",&[])?;Ok(())}){post(Event::Error(e));}}
pub fn request(name:&str)->bool{with(|env,a|env.call_method(a,name,"()Z",&[])?.z()).unwrap_or(false)}
pub fn editing(value:bool){let _=with(|env,a|{env.call_method(a,"setEditing","(Z)V",&[JValue::Bool(value as u8)])?;Ok(())});}
pub fn flash(value:u8){let _=with(|env,a|{env.call_method(a,"setFlash","(I)V",&[JValue::Int(value as i32)])?;Ok(())});}
pub fn zoom(value:f32){let _=with(|env,a|{env.call_method(a,"setZoom","(F)V",&[JValue::Float(value)])?;Ok(())});}
/// Tap-to-focus/meter at display-normalised coordinates (0..1, top-left).
/// Java performs the sensor-orientation and front-mirror mapping because only
/// the activity knows the active sensor orientation.
pub fn focus_at(u:f32,v:f32){let _=with(|env,a|{env.call_method(a,"focusAt","(FF)V",&[JValue::Float(u.clamp(0.0,1.0)),JValue::Float(v.clamp(0.0,1.0))])?;Ok(())});}
/// Roll of the device around the screen normal, in degrees (bubble level).
pub fn roll()->f32{with(|env,a|env.call_method(a,"levelRoll","()F",&[])?.f()).unwrap_or(0.0).clamp(-90.0,90.0)}
/// Real 35 mm-equivalent focal length of the active rear/front camera plus the
/// digital-zoom range. `None` means the characteristics are not available yet.
pub fn lens_info()->Option<LensInfo>{
    with(|env,a|->jni::errors::Result<Option<LensInfo>>{
        let value=env.call_method(a,"lensInfo","()[F",&[])?.l()?;
        if value.is_null(){return Ok(None);}
        let array=JFloatArray::from(value);
        let mut values=[0.0f32;3];
        env.get_float_array_region(&array,0,&mut values)?;
        if values[0]>1.0&&values[2]>=values[1]{
            Ok(Some(LensInfo{base_equiv:values[0],min_zoom:values[1].max(0.1),max_zoom:values[2].max(values[1])}))
        }else{Ok(None)}
    }).ok().flatten()
}
pub fn zoom_limit()->f32{with(|env,a|env.call_method(a,"maxZoom","()F",&[])?.f()).unwrap_or(1.0).clamp(1.0,8.0)}
pub fn status()->String{with(|env,a|{let value=env.call_method(a,"cameraStatus","()Ljava/lang/String;",&[])?.l()?;Ok(env.get_string(&JString::from(value))?.to_string_lossy().into_owned())}).unwrap_or_else(|_|"Camera starting".into())}
pub fn date_stamp()->String{with(|env,a|{let value=env.call_method(a,"dateStamp","()Ljava/lang/String;",&[])?.l()?;Ok(env.get_string(&JString::from(value))?.to_string_lossy().into_owned())}).unwrap_or_default()}
pub fn save_photo(bytes:&[u8],name:&str)->Result<(),String>{with(|env,a|{let data=env.byte_array_from_slice(bytes)?;let name=env.new_string(name)?;env.call_method(a,"savePhoto","([BLjava/lang/String;)Ljava/lang/String;",&[JValue::Object(&data),JValue::Object(&name)])?;Ok(())})}
pub fn share(path:&std::path::Path,play:bool){let _=with(|env,a|{let name=env.new_string(path.to_string_lossy())?;env.call_method(a,"shareFile","(Ljava/lang/String;Z)V",&[JValue::Object(&name),JValue::Bool(play as u8)])?;Ok(())});}

pub fn set_film(profile:&Profile,textures:&TexCache,aspect:f32){
    let g=profile.grade;let names=[g.grain,g.vignette,g.leak,g.mask,g.frame];
    let Ok(mut previous)=FILM_TEXTURES.lock() else{return;};
    let changed:Vec<bool>=names.iter().enumerate().map(|(i,name)|previous.as_ref().is_none_or(|old|old[i]!=*name)).collect();
    let files:Vec<Option<Vec<u8>>>=names.iter().enumerate().map(|(i,name)|if changed[i]{name.and_then(|n|Assets::get(&format!("tex/{n}")).map(|f|f.data.into_owned()))}else{None}).collect();
    let has=|i:usize|if names[i].is_some(){1.0}else{0.0};
    let has_alpha = |n: &str| textures.rgba(n).is_some_and(|img| textures.has_alpha(n, &img));
    let alpha = g.frame.is_some_and(has_alpha);
    let mask_alpha = g.mask.is_some_and(has_alpha);
    let uniforms=g.gpu_uniforms([has(0),has(1),has(2),has(3),has(4)],alpha,mask_alpha);
    let result=with(|env,a|{
        env.with_local_frame(24,|env|->jni::errors::Result<()>{
            let values=env.new_float_array(uniforms.len() as i32)?;env.set_float_array_region(&values,0,&uniforms)?;
            let class=env.find_class("[B")?;let array=env.new_object_array(5,class,JObject::null())?;
            for (i,file) in files.iter().enumerate(){if changed[i]{let data=env.byte_array_from_slice(file.as_deref().unwrap_or_default())?;env.set_object_array_element(&array,i as i32,data)?;}}
            env.call_method(a,"setFilm","([F[[BF)V",&[JValue::Object(&values),JValue::Object(&array),JValue::Float(aspect)])?;Ok(())
        })
    });
    if let Err(e)=result{post(Event::Error(format!("Film: {e}")));}else{*previous=Some(names);}
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativePreview(
    env: JNIEnv, _class: JClass, data: JByteBuffer, w: jint, h: jint,
) {
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 1_500_000 { return; }
    let size = [w as usize, h as usize];
    let bytes = size[0] * size[1] * 4;
    let Ok(capacity) = env.get_direct_buffer_capacity(&data) else { return; };
    if capacity < bytes { return; }
    let Ok(address) = env.get_direct_buffer_address(&data) else { return; };
    // SAFETY: the Java GL thread owns this direct buffer, completes glReadPixels
    // before calling us and only reuses it after we return. No slice escapes.
    let rgba = unsafe { std::slice::from_raw_parts(address, bytes) };
    let image = super::preview_from_gl(size, rgba);
    let Ok(mut latest) = FRAME.try_lock() else { return; };
    let notify = latest.replace(image).is_none();
    drop(latest);
    if notify { wake_ui(); }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativePhoto(
    env: JNIEnv, _class: JClass, data: JByteArray, front: jboolean, hardware_ev: jfloat,
) {
    match env.convert_byte_array(data) {
        Ok(bytes) if bytes.len() <= 64 * 1024 * 1024 => {
            post(Event::Photo(bytes, front != 0, hardware_ev));
        }
        _ => post(Event::PhotoFailed),
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativePhotoFailed(_env:JNIEnv,_class:JClass){post(Event::PhotoFailed);}
#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativeImported(env:JNIEnv,_class:JClass,data:JByteArray){
    if let Ok(bytes)=env.convert_byte_array(data){if bytes.len()<=64*1024*1024{post(Event::Imported(bytes));}}
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativeError(mut env:JNIEnv,_class:JClass,text:JString){if let Ok(s)=env.get_string(&text){post(Event::Error(s.to_string_lossy().into_owned()));}}
#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativeRecording(_env:JNIEnv,_class:JClass,active:jboolean){post(Event::Recording(active!=0));}
#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativeVideo(mut env:JNIEnv,_class:JClass,path:JString,thumb:JString){
    let path=env.get_string(&path).map(|s|PathBuf::from(s.to_string_lossy().into_owned()));
    let thumb=env.get_string(&thumb).map(|s|PathBuf::from(s.to_string_lossy().into_owned()));
    if let (Ok(p),Ok(t))=(path,thumb){post(Event::Video(p,t));}
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_cam_dazz_rust_DazzActivity_nativeBack(_env:JNIEnv,_class:JClass){post(Event::Back);}
