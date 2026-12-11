use image::{DynamicImage, ImageDecoder, RgbaImage, imageops};
use std::io::Cursor;

pub fn decode(bytes:&[u8])->Result<RgbaImage,String>{
    let mut reader=image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e|e.to_string())?;
    let mut limits=image::Limits::default();limits.max_alloc=Some(256*1024*1024);limits.max_image_width=Some(16000);limits.max_image_height=Some(16000);reader.limits(limits);
    let mut decoder=reader.into_decoder().map_err(|e|e.to_string())?;
    let orientation=decoder.orientation().map_err(|e|e.to_string())?;
    let mut image=DynamicImage::from_decoder(decoder).map_err(|e|e.to_string())?;image.apply_orientation(orientation);Ok(image.to_rgba8())
}
pub fn collage(images:&[RgbaImage])->Result<RgbaImage,String>{
    if images.len()!=4{return Err("A collage requires four photos".into());}
    let width=images[0].width().min(900).max(1);let height=(width as f32*images[0].height() as f32/images[0].width().max(1) as f32).round().max(1.0) as u32;
    let gap=12;let mut output=RgbaImage::from_pixel(width*2+gap*3,height*2+gap*3,image::Rgba([242,240,235,255]));
    for (i,img) in images.iter().enumerate(){let tile=imageops::resize(img,width,height,imageops::FilterType::Triangle);imageops::overlay(&mut output,&tile,(gap+(i as u32%2)*(width+gap)) as i64,(gap+(i as u32/2)*(height+gap)) as i64);}
    Ok(output)
}
pub fn stamp(image:&mut RgbaImage,date:&str){
    const DIGITS:[u16;10]=[0b111_101_101_101_111,0b010_110_010_010_111,0b111_001_111_100_111,0b111_001_111_001_111,0b101_101_111_001_001,0b111_100_111_001_111,0b111_100_111_101_111,0b111_001_001_001_001,0b111_101_111_101_111,0b111_101_111_001_111];
    let digits:Vec<u8>=date.bytes().filter(|c|c.is_ascii_digit()).take(6).collect();if digits.len()!=6{return;}
    let scale=(image.width()/450).clamp(2,16);let x0=image.width().saturating_sub(32*scale+3*scale);let y0=image.height().saturating_sub(8*scale);
    for (i,d) in digits.iter().enumerate(){let cell=i as u32+(i as u32/2);let glyph=DIGITS[(d-b'0') as usize];
        for y in 0..5 {for x in 0..3 {if glyph&(1<<(14-y*3-x))!=0{for yy in 0..scale{for xx in 0..scale{let px=x0+(cell*4+x)*scale+xx;let py=y0+y*scale+yy;if px<image.width() && py<image.height(){image.put_pixel(px,py,image::Rgba([239,147,61,255]));}}}}}}
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn collage_keeps_all_four_cells(){let images:Vec<_>=[10,50,100,200].iter().map(|&v|RgbaImage::from_pixel(40,60,image::Rgba([v,0,0,255]))).collect();let out=collage(&images).unwrap();assert_eq!(out.dimensions(),(116,156));assert_eq!(out.get_pixel(20,20)[0],10);assert_eq!(out.get_pixel(75,20)[0],50);assert_eq!(out.get_pixel(20,95)[0],100);assert_eq!(out.get_pixel(75,95)[0],200);}
    #[test]fn date_stamp_is_bounded(){let mut img=RgbaImage::new(320,480);stamp(&mut img,"261126");assert!(img.pixels().any(|p|p[0]==239));let mut tiny=RgbaImage::new(2,2);stamp(&mut tiny,"261126");}
    #[test]fn malformed_import_is_rejected(){assert!(decode(b"not an image").is_err());}
}
