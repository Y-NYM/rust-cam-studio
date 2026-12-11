use eframe::egui;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::{Read, Write}, path::PathBuf, sync::{mpsc, Arc, atomic::{AtomicU64, Ordering}}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

const FEED: &str = "https://api.github.com/repos/Y-NYM/rust-cam-studio/releases?per_page=30";
const DOWNLOADS: &str = "https://github.com/Y-NYM/rust-cam-studio/releases/download/";
const DAY: u64 = 86400;

#[derive(Clone, Debug)]
struct Release { version: String, name: String, url: String, digest: String, size: u64 }
enum Event { Checked(Result<Option<Release>, String>), Downloaded(Result<PathBuf, String>) }

pub(super) struct Updates {
    tx: mpsc::Sender<Event>, rx: mpsc::Receiver<Event>,
    next_check: Instant, checking: bool, downloading: bool,
    available: Option<Release>, deferred_version: String, remind_at: u64,
    progress: Arc<AtomicU64>, ready: Option<PathBuf>, error: Option<String>, prefs: PathBuf,
}
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }

fn version(text: &str) -> Option<[u32;3]> {
    let parts: Vec<_> = text.strip_prefix('v').unwrap_or(text).split('.').collect();
    if parts.len()!=3 {return None;}
    let mut result=[0;3];
    for (i,p) in parts.iter().enumerate() {if p.is_empty() || !p.bytes().all(|b|b.is_ascii_digit()){return None;}result[i]=p.parse().ok()?;}
    Some(result)
}
fn release(json: &Value, installed: &str, asset_name: &str) -> Result<Option<Release>, String> {
    if json["draft"].as_bool().unwrap_or(false) || json["prerelease"].as_bool().unwrap_or(false) {return Ok(None);}
    let tag=json["tag_name"].as_str().ok_or("Missing release version")?;
    let incoming=version(tag).ok_or("Invalid release version")?;
    if incoming<=version(installed).ok_or("Invalid installed version")? {return Ok(None);}
    let Some(asset)=json["assets"].as_array().and_then(|assets|assets.iter().find(|a|a["name"]==asset_name)) else {return Ok(None);};
    let url=asset["browser_download_url"].as_str().ok_or("Missing download URL")?;
    let digest=asset["digest"].as_str().and_then(|d|d.strip_prefix("sha256:")).ok_or("Missing SHA-256")?;
    let size=asset["size"].as_u64().ok_or("Missing download size")?;
    if !url.starts_with(DOWNLOADS) || url.contains("..") || !url.ends_with(&format!("/{asset_name}"))
        || digest.len()!=64 || !digest.bytes().all(|c|c.is_ascii_hexdigit()) || size==0 || size>500*1024*1024 {return Err("Invalid update asset".into());}
    Ok(Some(Release{version:tag.trim_start_matches('v').into(),name:asset_name.into(),url:url.into(),digest:digest.to_ascii_lowercase(),size}))
}

fn newest_release(feed: &Value, installed: &str, asset_name: &str) -> Result<Option<Release>, String> {
    let releases = feed.as_array().ok_or("Invalid release feed")?;
    let mut newest: Option<Release> = None;
    let mut invalid = None;
    for entry in releases.iter().filter(|entry| {
        entry["assets"].as_array().is_some_and(|assets| {
            assets.iter().any(|asset| asset["name"] == asset_name)
        })
    }) {
        match release(entry, installed, asset_name) {
            Ok(Some(candidate)) => {
                if newest.as_ref().is_none_or(|current| version(&candidate.version) > version(&current.version)) {
                    newest = Some(candidate);
                }
            }
            Ok(None) => {}
            Err(error) => invalid = Some(error),
        }
    }
    if newest.is_none() {
        if let Some(error) = invalid {
            return Err(error);
        }
    }
    Ok(newest)
}

fn agent(timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(timeout))).https_only(true).build().into()
}
fn check() -> Result<Option<Release>, String> {
    check_for_version(env!("CARGO_PKG_VERSION"))
}
fn check_for_version(installed: &str) -> Result<Option<Release>, String> {
    let mut response=agent(20).get(FEED).header("User-Agent","RustCam-Studio").header("Accept","application/vnd.github+json").call().map_err(|e|e.to_string())?;
    let text=response.body_mut().read_to_string().map_err(|e|e.to_string())?;
    let json:Value=serde_json::from_str(&text).map_err(|e|e.to_string())?;
    let name=if cfg!(target_os="macos"){"RustCam-Studio-macOS-universal.zip"}else{"RustCam-Studio-Windows-x64.zip"};
    newest_release(&json,installed,name)
}
fn verified_copy(input: &mut dyn Read, output: &mut dyn Write, expected: &Release, progress: &AtomicU64) -> Result<(),String> {
    let mut sha=Sha256::new();let mut buffer=[0;65536];let mut total=0u64;
    loop {
        let n=input.read(&mut buffer).map_err(|e|e.to_string())?;if n==0 {break;}
        total+=n as u64;if total>expected.size {return Err("Размер загрузки превышен".into());}
        output.write_all(&buffer[..n]).map_err(|e|e.to_string())?;sha.update(&buffer[..n]);progress.store(total,Ordering::Relaxed);
    }
    if total!=expected.size || format!("{:x}",sha.finalize())!=expected.digest {return Err("Файл не прошёл проверку SHA-256/размера".into());}
    Ok(())
}
fn download(release: &Release, progress: &AtomicU64) -> Result<PathBuf,String> {
    let directory=dirs::download_dir().unwrap_or_else(super::desktop::data_directory).join("Rust Cam Updates").join(&release.version);
    fs::create_dir_all(&directory).map_err(|e|e.to_string())?;
    let path=directory.join(&release.name);
    if path.exists() {
        let mut existing=fs::File::open(&path).map_err(|e|e.to_string())?;
        verified_copy(&mut existing,&mut std::io::sink(),release,progress)?;return Ok(path);
    }
    let temporary=directory.join(format!("{}.{}.part",release.name,SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()));
    let result=(||{
        let mut response=agent(1800).get(&release.url).header("User-Agent","RustCam-Studio").call().map_err(|e|e.to_string())?;
        let mut file=fs::OpenOptions::new().write(true).create_new(true).open(&temporary).map_err(|e|e.to_string())?;
        verified_copy(&mut response.body_mut().as_reader(),&mut file,release,progress)?;
        file.sync_all().map_err(|e|e.to_string())?;drop(file);
        fs::rename(&temporary,&path).map_err(|e|e.to_string())?;Ok(path)
    })();
    if result.is_err(){let _=fs::remove_file(&temporary);}result
}

impl Updates {
    pub(super) fn new() -> Self {
        let prefs=super::desktop::data_directory().join("updates.json");
        let saved:Value=fs::read(&prefs).ok().and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let (tx,rx)=mpsc::channel();
        Self{tx,rx,next_check:Instant::now()+Duration::from_secs(5),checking:false,downloading:false,available:None,
            deferred_version:saved["version"].as_str().unwrap_or("").into(),remind_at:saved["remind_at"].as_u64().unwrap_or(0),
            progress:Arc::new(AtomicU64::new(0)),ready:None,error:None,prefs}
    }
    fn later(&mut self) {
        if let Some(release)=&self.available {self.deferred_version=release.version.clone();self.remind_at=now()+DAY;}
        let result=(||->std::io::Result<()>{
            if let Some(parent)=self.prefs.parent(){fs::create_dir_all(parent)?;}
            fs::write(&self.prefs,serde_json::json!({"version":self.deferred_version,"remind_at":self.remind_at}).to_string())
        })();if let Err(e)=result {log::warn!("Update reminder: {e}");}
    }
    pub(super) fn ui(&mut self, ctx: &egui::Context, busy: bool) {
        while let Ok(event)=self.rx.try_recv(){match event{
            Event::Checked(result)=>{self.checking=false;self.next_check=Instant::now()+Duration::from_secs(if result.is_ok(){6*3600}else{900});match result{Ok(release)=>self.available=release,Err(e)=>log::debug!("Update check: {e}")}},
            Event::Downloaded(result)=>{self.downloading=false;match result{Ok(path)=>self.ready=Some(path),Err(e)=>self.error=Some(e)}}
        }}
        if !self.checking && !self.downloading && self.ready.is_none() && Instant::now()>=self.next_check {
            self.checking=true;let tx=self.tx.clone();let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(Event::Checked(check()));ctx.request_repaint();});
        }
        ctx.request_repaint_after(Duration::from_secs(60));
        if self.downloading {
            egui::Window::new("Загрузка обновления").collapsible(false).resizable(false).show(ctx,|ui|{
                let size=self.available.as_ref().map_or(1,|r|r.size);let done=self.progress.load(Ordering::Relaxed);
                ui.add(egui::ProgressBar::new(done as f32/size as f32).show_percentage());ui.label("Можно продолжать работать с фотографиями.");
            });ctx.request_repaint_after(Duration::from_millis(200));return;
        }
        if let Some(path)=self.ready.clone() {
            let mut dismiss=false;
            egui::Window::new("Обновление скачано").collapsible(false).resizable(false).show(ctx,|ui|{
                ui.label("Архив проверен. Закройте Rust Cam и установите новую версию из архива.");
                ui.label(path.display().to_string());
                if ui.button("Открыть архив").clicked(){
                    let result=if cfg!(target_os="macos"){std::process::Command::new("/usr/bin/open").arg(&path).spawn()}else{std::process::Command::new("explorer.exe").arg(&path).spawn()};
                    if let Err(e)=result{self.error=Some(e.to_string());}else{dismiss=true;}
                }
                if ui.button("Закрыть").clicked(){dismiss=true;}
            });if dismiss{self.later();self.ready=None;}return;
        }
        if let Some(error)=self.error.clone() {
            let mut dismiss=false;egui::Window::new("Обновление не скачано").collapsible(false).show(ctx,|ui|{ui.label(error);dismiss=ui.button("Понятно").clicked();});
            if dismiss{self.error=None;self.later();}return;
        }
        let Some(release)=self.available.clone() else{return;};
        if busy || release.version==self.deferred_version && now()<self.remind_at {return;}
        let mut open=true;let mut accept=false;let mut later=false;
        egui::Window::new("Доступно обновление Rust Cam").open(&mut open).collapsible(false).resizable(false).show(ctx,|ui|{
            ui.label(format!("Версия {} · {} МБ. Скачать сейчас?",release.version,release.size/1024/1024));
            ui.horizontal(|ui|{accept=ui.button("Обновить").clicked();later=ui.button("Позже").clicked();});
        });
        if accept {
            self.downloading=true;self.progress.store(0,Ordering::Relaxed);let progress=self.progress.clone();let tx=self.tx.clone();let ctx=ctx.clone();
            std::thread::spawn(move||{let _=tx.send(Event::Downloaded(download(&release,&progress)));ctx.request_repaint();});
        }else if later || !open {self.later();}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Contacts the public GitHub release feed"]
    fn live_release_feed_uses_valid_tls_and_parses() {
        let installed = std::env::var("RUSTCAM_TEST_INSTALLED_VERSION");
        let release = check_for_version(installed.as_deref().unwrap_or(env!("CARGO_PKG_VERSION"))).unwrap();
        if let Ok(expected) = std::env::var("RUSTCAM_TEST_EXPECTED_UPDATE") {
            let release = release.expect("expected a compatible published release");
            assert_eq!(release.version, expected);
            let mut response = agent(120).get(&release.url).header("User-Agent", "RustCam-Studio").call().unwrap();
            verified_copy(&mut response.body_mut().as_reader(), &mut std::io::sink(), &release, &AtomicU64::new(0)).unwrap();
        }
    }
    fn fixture() -> Value {serde_json::json!({"tag_name":"v0.6.1","assets":[{"name":"RustCam-Studio-Windows-x64.zip","browser_download_url":format!("{DOWNLOADS}v0.6.1/RustCam-Studio-Windows-x64.zip"),"size":3,"digest":format!("sha256:{:x}",Sha256::digest(b"abc"))}]})}
    #[test]
    fn desktop_updates_select_the_highest_supported_stable_version() {
        let name = "RustCam-Studio-Windows-x64.zip";
        let mut new = fixture();
        new["tag_name"] = "v0.6.2".into();
        new["assets"][0]["browser_download_url"] = format!("{DOWNLOADS}v0.6.2/{name}").into();
        let mut prerelease = new.clone();
        prerelease["tag_name"] = "v0.7.0".into();
        prerelease["prerelease"] = true.into();
        let android = serde_json::json!({
            "tag_name": "v0.6.3",
            "assets": [{"name": "Rust-Cam-0.6.3.apk"}],
        });
        let feed = serde_json::json!([android, prerelease, fixture(), new]);
        assert_eq!(newest_release(&feed, "0.6.0", name).unwrap().unwrap().version, "0.6.2");
        assert!(newest_release(&feed, "0.6.2", name).unwrap().is_none());
    }
    #[test] fn versions_assets_and_prereleases_are_checked() {
        let name="RustCam-Studio-Windows-x64.zip";let mut f=fixture();
        assert!(release(&f,"0.6.0",name).unwrap().is_some());assert!(release(&f,"0.6.1",name).unwrap().is_none());
        assert!(version("0.10.0")>version("0.9.9"));assert!(version("0.6.1-beta").is_none());assert!(version("1.2").is_none());
        assert!(release(&f,"0.6.0","RustCam-Studio-macOS-universal.zip").unwrap().is_none());
        f["prerelease"]=true.into();assert!(release(&f,"0.6.0",name).unwrap().is_none());
        f["prerelease"]=false.into();f["assets"][0]["browser_download_url"]="https://example.com/evil.zip".into();assert!(release(&f,"0.6.0",name).is_err());
    }
    #[test] fn damaged_partial_and_oversized_downloads_are_rejected() {
        let expected=release(&fixture(),"0.6.0","RustCam-Studio-Windows-x64.zip").unwrap().unwrap();let progress=AtomicU64::new(0);
        assert!(verified_copy(&mut &b"abc"[..],&mut Vec::new(),&expected,&progress).is_ok());
        for bytes in [&b"abd"[..],&b"ab"[..],&b"abcd"[..]] {assert!(verified_copy(&mut &bytes[..],&mut Vec::new(),&expected,&progress).is_err());}
    }
    #[test] fn malformed_and_missing_checksums_are_rejected() {
        let mut f=fixture();f["assets"][0]["digest"]=Value::Null;assert!(release(&f,"0.6.0","RustCam-Studio-Windows-x64.zip").is_err());
    }
}
