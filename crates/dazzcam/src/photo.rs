pub use dazz_core::photo::{decode,collage,stamp};
use image::{DynamicImage,RgbaImage};
use std::{io::Write,path::{Path,PathBuf},time::{SystemTime,UNIX_EPOCH}};

pub fn save(image:&mut RgbaImage,directory:&Path,date:&str)->Result<(PathBuf,Option<String>),String>{
    if !date.is_empty(){stamp(image,date);}
    std::fs::create_dir_all(directory).map_err(|e|e.to_string())?;
    let id=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();let name=format!("DAZZ_{id}.jpg");let path=directory.join(&name);
    let rgb=DynamicImage::ImageRgba8(image.clone()).to_rgb8();let mut bytes=Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes,94).encode(rgb.as_raw(),rgb.width(),rgb.height(),image::ExtendedColorType::Rgb8).map_err(|e|e.to_string())?;
    let temporary=path.with_extension("jpg.part");
    let written=(||->std::io::Result<()>{
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(&bytes)?;file.sync_all()?;drop(file);
        std::fs::rename(&temporary,&path)
    })();
    if let Err(error)=written{let _=std::fs::remove_file(&temporary);return Err(error.to_string());}
    #[cfg(target_os="android")]
    let warning=super::android::save_photo(&bytes,&name).err();
    #[cfg(not(target_os="android"))]
    let warning=None;
    Ok((path,warning))
}

#[cfg(not(target_os="android"))]
pub fn save_to_path(image:&RgbaImage,path:&Path)->Result<(),String>{
    let extension=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(extension.as_str(),"jpg"|"jpeg"|"png"){return Err("Выберите формат JPEG или PNG".into());}
    if let Some(parent)=path.parent(){std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;}
    let mut bytes=Vec::new();
    if extension=="png" {
        use image::ImageEncoder;
        image::codecs::png::PngEncoder::new(&mut bytes).write_image(image.as_raw(),image.width(),image.height(),image::ExtendedColorType::Rgba8).map_err(|e|e.to_string())?;
    }else{
        let rgb=DynamicImage::ImageRgba8(image.clone()).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes,94).encode(rgb.as_raw(),rgb.width(),rgb.height(),image::ExtendedColorType::Rgb8).map_err(|e|e.to_string())?;
    }
    let temporary=path.with_extension(format!("{}.part",SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()));
    let result=(||->std::io::Result<()>{
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(&bytes)?;file.sync_all()?;drop(file);std::fs::rename(&temporary,path)
    })();
    if let Err(e)=result{let _=std::fs::remove_file(temporary);return Err(e.to_string());}Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_photos_are_complete_unique_jpegs() {
        let dir=std::env::temp_dir().join(format!("rustcam-save-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let mut image=RgbaImage::from_pixel(64,48,image::Rgba([40,90,170,255]));
        let (first,warning)=save(&mut image,&dir,"").unwrap();
        assert!(warning.is_none());
        let bytes=std::fs::read(&first).unwrap();
        let decoded=decode(&bytes).unwrap();
        assert_eq!(decoded.dimensions(),(64,48));
        let pixel=decoded.get_pixel(32,24);
        for (actual,expected) in pixel.0[..3].iter().zip([40u8,90,170]) {assert!((*actual as i16-expected as i16).abs()<=3);}
        let (second,_)=save(&mut image,&dir,"").unwrap();
        assert_ne!(first,second);
        assert_eq!(std::fs::read(&first).unwrap(),bytes);
        assert!(std::fs::read_dir(&dir).unwrap().all(|p|p.unwrap().path().extension().unwrap()=="jpg"));
        std::fs::remove_file(first).unwrap();std::fs::remove_file(second).unwrap();std::fs::remove_dir(dir).unwrap();
    }

    #[cfg(not(target_os="android"))]
    #[test]
    fn desktop_png_export_is_lossless_and_replaces_complete_file() {
        let dir=std::env::temp_dir().join(format!("rustcam-png-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let path=dir.join("result.png");
        let mut image=RgbaImage::from_pixel(32,24,image::Rgba([12,85,170,255]));
        save_to_path(&image,&path).unwrap();assert_eq!(decode(&std::fs::read(&path).unwrap()).unwrap(),image);
        image.put_pixel(0,0,image::Rgba([200,30,10,128]));
        save_to_path(&image,&path).unwrap();assert_eq!(decode(&std::fs::read(&path).unwrap()).unwrap(),image);
        assert!(save_to_path(&image,&dir.join("bad.txt")).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(),1);
        std::fs::remove_file(path).unwrap();std::fs::remove_dir(dir).unwrap();
    }
}
