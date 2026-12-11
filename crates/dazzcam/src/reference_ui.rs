use super::*;
const WHITE:Color32=Color32::WHITE;

fn viewfinder_status(painter: &Painter, area: Rect, text: String, scale: f32) {
    let galley = painter.layout(
        text, FontId::proportional((14.0 * scale).max(12.0)), WHITE,
        (area.width() - 32.0 * scale).max(1.0),
    );
    let rect = Rect::from_center_size(area.center(), galley.size() + vec2(16.0, 10.0));
    let painter = painter.with_clip_rect(area);
    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_black_alpha(220));
    painter.galley(rect.center() - galley.size() * 0.5, galley, WHITE);
}

pub(super) fn camera_asset(key:&str)->String {
    let name=match key {"v8mm"=>"camera_8mm","v16mm"=>"camera_16mm","voriginal"=>"camera_originalv","vinstss"=>"camera_instss","dhalf"=>"camera_halfframe","ccdr"=>"camera_ccdlm","fxn"=>"camera_fxnr","135ne"=>"icon_135ne","d3d"=>"icon_d3d","sclassic"=>"S Classic",_=>return format!("cameras/camera_{key}.png")};
    format!("cameras/{name}.png")
}
fn video_camera(key:&str)->bool {matches!(key,"v8mm"|"v16mm"|"voriginal"|"vinstss"|"dam"|"vclassic"|"vhs"|"vfuns"|"dcr"|"kino")}
impl DazzApp {
    pub(super) fn load_reference_icons(&mut self,ctx:&egui::Context){
        for name in Assets::iter().filter(|n|n.starts_with("cameras/")||n.starts_with("ui/")) {
            if let Some(file)=Assets::get(&name) {if let Ok(img)=image::load_from_memory(&file.data){let mut img=img.to_rgba8();
                if name.starts_with("ui/icon_"){let mut bounds=(img.width(),img.height(),0,0);for(x,y,pixel)in img.enumerate_pixels(){if pixel[3]>8{bounds.0=bounds.0.min(x);bounds.1=bounds.1.min(y);bounds.2=bounds.2.max(x+1);bounds.3=bounds.3.max(y+1);}}if bounds.2>bounds.0&&bounds.3>bounds.1{img=imageops::crop_imm(&img,bounds.0,bounds.1,bounds.2-bounds.0,bounds.3-bounds.1).to_image();}}
                let tex=ctx.load_texture(name.to_string(),egui::ColorImage::from_rgba_unmultiplied([img.width()as usize,img.height()as usize],img.as_raw()),TextureOptions::LINEAR);self.icons.insert(name.to_string(),tex);}}
        }
    }
    pub(super) fn reference_icon(&self,p:&Painter,name:&str,rect:Rect,tint:Color32){
        if let Some(tex)=self.icons.get(name){p.image(tex.id(),fit_rect(rect,tex.aspect_ratio()),Rect::from_min_max(pos2(0.0,0.0),pos2(1.0,1.0)),tint);}
    }
    fn ref_button(&self,ui:&mut Ui,name:&str,center:Pos2,size:f32,id:&str,enabled:bool)->bool{
        let r=Rect::from_center_size(center,vec2(size,size));self.reference_icon(ui.painter(),&format!("ui/{name}.png"),r,WHITE);
        enabled&&ui.interact(r.expand(size*0.35),Id::unique(id),Sense::click()).clicked()
    }
    pub(super) fn reference_camera(&mut self,ui:&mut Ui,p:&Painter,full:Rect,x:f32,w:f32,s:f32,now:f64)->Rect {
        let ctx=ui.ctx().clone();let bottom=full.bottom();let center=x+w*0.5;
        let enabled=!(self.sheet_open||self.darkroom_open||self.viewer.is_some()||self.advanced_open||self.options_open||self.manager_open||self.legacy_open||self.recording_pending||self.busy);
        let area=Rect::from_min_max(pos2(x+14.0*s,(bottom-630.0*s).max(full.top()+55.0*s)),pos2(x+w-14.0*s,bottom-205.0*s));
        let vf=if matches!(self.profile().key,"instsq"|"instsqc") {
            let max_side=area.width().min((bottom-300.0*s-full.top()-30.0*s).max(32.0));
            Rect::from_center_size(pos2(center,bottom-300.0*s-max_side*0.5),vec2(max_side,max_side))
        }else{fit_rect(area,self.preview_aspect())};
        p.rect_filled(vf,CornerRadius::same((16.0*s)as u8),Color32::from_gray(5));
        if let Some(tex)=&self.preview {egui::Image::new((tex.id(),tex.size_vec2())).corner_radius((16.0*s)as u8).paint_at(ui,vf);}
        #[cfg(target_os="android")]
        if self.live && self.preview.is_none() && !self.busy { viewfinder_status(p, vf, android::status(), s); }
        let guide=fit_rect(vf,self.ratio.aspect());
        let focus=Rect::from_center_size(guide.center(),guide.size()*frame_fraction(self.focal_mm as f32));
        if self.frame_mode&&self.mode!=1 {
        p.rect_stroke(focus,CornerRadius::same((18.0*s)as u8),Stroke::new(1.3*s,WHITE),StrokeKind::Inside);
        let focal=self.focal_mm;
        p.text(focus.center_top()-vec2(0.0,9.0*s),Align2::CENTER_BOTTOM,format!("{focal}mm"),FontId::proportional(11.0*s),WHITE);
        }
        if self.ref_button(ui,"icon_more",vf.right_top()+vec2(-27.0*s,25.0*s),20.0*s,"ref-more",enabled){self.panel=if self.panel==Panel::Menu{Panel::None}else{Panel::Menu};}
        if self.grid {for i in 1..3{let t=i as f32/3.0;p.line_segment([pos2(vf.left()+vf.width()*t,vf.top()),pos2(vf.left()+vf.width()*t,vf.bottom())],Stroke::new(s,Color32::from_white_alpha(80)));p.line_segment([pos2(vf.left(),vf.top()+vf.height()*t),pos2(vf.right(),vf.top()+vf.height()*t)],Stroke::new(s,Color32::from_white_alpha(80)));}}
        if let Some(tex)=&self.dexp_tex {p.image(tex.id(),vf,Rect::from_min_max(pos2(0.0,0.0),pos2(1.0,1.0)),Color32::from_white_alpha(80));}
        if self.level_on {let angle=self.level_roll.to_radians();let arm=vec2(angle.cos(),angle.sin())*45.0*s;p.line_segment([vf.center()-arm,vf.center()+arm],Stroke::new(1.5*s,if self.level_roll.abs()<2.0{Color32::LIGHT_GREEN}else{WHITE}));}
        if let Some((point,until))=self.focus_mark {if now<until{p.circle_stroke(point,22.0*s,Stroke::new(s,WHITE));ctx.request_repaint_after_secs((until-now) as f32);}}
        if now<self.flash_big_until{self.reference_icon(p,"ui/icon_flash_on.png",Rect::from_center_size(vf.center(),vec2(70.0*s,120.0*s)),WHITE);ctx.request_repaint_after_secs((self.flash_big_until-now) as f32);}
        let cy=vf.bottom()-28.0*s;
        let focal=self.focal_mm;
        for (idx,(dx,width)) in [(-49.0,32.0),(-10.0,32.0),(40.0,54.0)].iter().enumerate(){
            let r=Rect::from_center_size(pos2(center+dx*s,cy),vec2(width*s,32.0*s));p.rect_filled(r,CornerRadius::same((16.0*s)as u8),if idx==1{Color32::from_rgb(27,27,31)}else{Color32::from_rgb(210,210,216)});
            if idx==0{self.reference_icon(p,"ui/icon_temprature.png",r.shrink(7.0*s),Color32::BLACK);}
            else if idx==1{p.text(r.center(),Align2::CENTER_CENTER,focal.to_string(),FontId::proportional(14.0*s),WHITE);}
            else{self.reference_icon(p,"ui/icon_ev_auto.png",Rect::from_center_size(r.center()-vec2(13.0*s,0.0),vec2(17.0*s,21.0*s)),Color32::BLACK);p.text(r.center()+vec2(9.0*s,0.0),Align2::CENTER_CENTER,format!("{:+.1}",self.ev),FontId::proportional(13.0*s),Color32::BLACK);}
            let target=[Panel::Wb,Panel::Focal,Panel::Ev][idx];
            if self.panel==target{p.rect_filled(r,CornerRadius::same((16.0*s)as u8),Color32::from_gray(60));let c=r.center();p.line_segment([c+vec2(-5.0*s,-2.0*s),c+vec2(0.0,3.0*s)],Stroke::new(1.5*s,WHITE));p.line_segment([c+vec2(0.0,3.0*s),c+vec2(5.0*s,-2.0*s)],Stroke::new(1.5*s,WHITE));}
            if enabled&&!self.recording&&ui.interact(r,Id::unique(("ref-pill",idx)),Sense::click()).clicked(){self.panel=if self.panel==target{Panel::None}else{target};if target==Panel::Focal{self.refresh_lens_info();}}
        }
        let hit=Rect::from_min_max(vf.min+vec2(0.0,48.0*s), pos2(vf.right(),cy-20.0*s));
        if enabled&&self.live&&self.panel!=Panel::Menu{let response=ui.interact(hit,Id::unique("ref-focus"),Sense::click());if response.clicked() && self.pinch_mm.is_none(){if let Some(point)=response.interact_pointer_pos(){self.focus_mark=Some((point,now+1.4));
            #[cfg(target_os="android")] {
                if self.preview.is_none() { android::call("requestCamera"); }
                else { android::focus_at((point.x-vf.left())/vf.width(),(point.y-vf.top())/vf.height()); }
            }
        }}}
        #[cfg(target_os="android")]
        if let Some(touch) = ctx.multi_touch().filter(|_| enabled && self.live) {
            // Accumulate small movements instead of rounding each delta to
            // whole millimetres (which made slow pinches feel unresponsive).
            let base = self.lens_info.base_equiv.max(1.0);
            let lo = (base * self.lens_info.min_zoom).clamp(10.0, 200.0);
            let hi = (base * self.lens_info.max_zoom).clamp(lo, 200.0);
            let mm = (self.pinch_mm.unwrap_or(self.focal_mm as f32) * touch.zoom_delta).clamp(lo, hi);
            self.pinch_mm = Some(mm);
            if mm.round() as u32 != self.focal_mm {
                self.focal_mm = mm.round() as u32;
                self.update_zoom_from_focal();
                self.settings_save_at = Some(now + 0.25);
            }
        } else if !ctx.input(|i| i.pointer.any_down()) {
            self.pinch_mm = None;
        }
        let toolbar_y=bottom-153.0*s;
        let names=["icon_importphoto",if self.dexp_on{"icon_doubleexpo_on"}else{"icon_doubleexpo_off"},"icon_timer",if self.flash_mode==0{"icon_flash_off"}else{"icon_flash_on"},"icon_switchcamera"];
        if matches!(self.panel,Panel::None|Panel::Menu){
        for (i,name) in names.iter().enumerate(){
            let c=pos2(x+(60.0+i as f32*67.5)*s,toolbar_y);
            if self.ref_button(ui,name,c,21.0*s,&format!("ref-tool-{i}"),enabled&&!self.recording){match i{
                0=>{#[cfg(target_os="android")] android::call("importPhoto");#[cfg(not(target_os="android"))]self.cycle_source(&ctx);}
                1=>{if self.mode!=0{self.toast("Choose a photo camera for double exposure",now);}else if self.dexp_on{self.clear_dexp();}else{self.dexp_on=true;self.toast("Please take or import 2 photos",now);}}
                2=>{self.panel=Panel::Timer;}
                3=>{self.flash_mode=(self.flash_mode+1)%3;self.flash_big_until=now+0.4;#[cfg(target_os="android")]android::flash(self.flash_mode);self.toast(["FLASH OFF","FLASH ON","FLASH AUTO"][self.flash_mode as usize],now);}
                _=>{if !self.live {self.return_to_camera();}else{#[cfg(target_os="android")]if android::request("flipCamera"){self.zoom=1.0;self.preview=None;self.focus_mark=None;let _=android::frame();}}}
            }}
            if i==2&&self.timer_secs>0 {p.text(c+vec2(12.0*s,12.0*s),Align2::CENTER_CENTER,self.timer_secs.to_string(),FontId::proportional(10.0*s),WHITE);}
            if i==1&&self.mode==2{p.circle_filled(c+vec2(14.0*s,13.0*s),3.0*s,WHITE);}
        }
        }else if enabled{self.reference_panel(ui,x,w,s,bottom,now);}
        let controls_y=bottom-85.0*s;
        let shutter=Rect::from_center_size(pos2(center,controls_y),vec2(72.0*s,72.0*s));
        p.circle_filled(shutter.center(),35.0*s,Color32::from_gray(32));p.circle_stroke(shutter.center(),35.0*s,Stroke::new(s,Color32::from_gray(45)));
        if self.recording{p.rect_filled(Rect::from_center_size(shutter.center(),vec2(28.0*s,28.0*s)),CornerRadius::same((6.0*s)as u8),Color32::RED);}else{p.circle_filled(shutter.center(),29.0*s,if self.mode==1{Color32::from_rgb(245,44,48)}else{WHITE});}
        if enabled&&!self.recording_pending&&ui.interact(shutter,Id::unique("ref-shutter"),Sense::click()).clicked(){if self.timer_at.is_some(){self.capture(&ctx);}else if self.timer_secs>0&&!self.recording&&self.mode!=1{self.timer_at=Some(now+self.timer_secs as f64);}else{self.capture(&ctx);}}
        let gal=Rect::from_center_size(pos2(x+64.0*s,controls_y),vec2(60.0*s,60.0*s));p.rect_filled(gal,CornerRadius::same((13.0*s)as u8),WHITE);
        if let Some(tex)=&self.shot_tex{egui::Image::new((tex.id(),tex.size_vec2())).corner_radius((3.0*s)as u8).paint_at(ui,gal.shrink(6.0*s));}else{self.reference_icon(p,"ui/icon_importphoto.png",gal.shrink(14.0*s),Color32::BLACK);}
        if enabled&&!self.recording&&ui.interact(gal,Id::unique("ref-gallery"),Sense::click()).clicked(){self.reload_gallery(&ctx);self.darkroom_open=true;#[cfg(target_os="android")]android::editing(true);}
        let cam=Rect::from_center_size(pos2(x+333.0*s,controls_y),vec2(70.0*s,70.0*s));self.reference_icon(p,&camera_asset(self.profile().key),cam,WHITE);
        if enabled&&!self.recording&&ui.interact(cam,Id::unique("ref-cameras"),Sense::click()).clicked(){self.panel=Panel::None;self.sheet_open=true;}
        let handle=Rect::from_center_size(pos2(x+333.0*s,bottom-26.0*s),vec2(31.0*s,18.0*s));p.rect_filled(handle,CornerRadius::same((10.0*s)as u8),Color32::from_gray(32));p.line_segment([handle.center()-vec2(7.0*s,0.0),handle.center()+vec2(7.0*s,0.0)],Stroke::new(1.3*s,WHITE));
        if enabled&&!self.recording&&ui.interact(handle.expand(6.0*s),Id::unique("ref-handle"),Sense::click()).clicked(){self.panel=Panel::None;self.sheet_open=true;}
        if self.busy { viewfinder_status(p, vf, "PROCESSING…".into(), s); }
        if self.recording {
            let sec = (now - self.recording_since).max(0.0) as u64;
            let status = Rect::from_center_size(vf.center_top() + vec2(0.0, 25.0 * s), vec2(140.0 * s, 34.0 * s));
            viewfinder_status(p, status.intersect(vf), format!("● REC {:02}:{:02}", sec / 60, sec % 60), s);
        }
        if self.mode==2 {p.text(pos2(center,toolbar_y-26.0*s),Align2::CENTER_CENTER,format!("COLLAGE {}/4",self.collage.len()),FontId::proportional(12.0*s),WHITE);}
        if self.live && self.film_strip_active() && !self.dexp_on {
            p.text(pos2(center,toolbar_y-26.0*s), Align2::CENTER_CENTER,
                format!("135 NE · {}/{}", self.film_strip_frames.len()+1, film_strip::SHOTS),
                FontId::proportional(13.0*s), WHITE);
        }
        if self.dexp_on{p.text(pos2(center,toolbar_y-30.0*s),Align2::CENTER_CENTER,format!("DOUBLE EXPOSURE {}/2",self.dexp_layers.len()),FontId::proportional(11.0*s),WHITE);}
        if self.panel==Panel::Menu&&enabled{self.reference_menu(ui,vf,s,now);}
        vf
    }
    fn reference_row(&mut self,ui:&mut Ui,ctx:&egui::Context,area:Rect,s:f32,video:bool){
        let first: &[&str]=if video{&["v8mm","voriginal","dam","vclassic","vinstss"]}else{&["nt16","kv88","dclassic","ccdr","instsqc"]};
        let mut indices:Vec<usize>=first.iter().filter_map(|key|PROFILES.iter().position(|p|p.key==*key&&!self.hidden.contains(p.key))).collect();
        for(i,profile)in PROFILES.iter().enumerate(){if !self.hidden.contains(profile.key)&&camera_group(profile.key)!="ACCESSORY"&&video_camera(profile.key)==video&&self.icons.contains_key(&camera_asset(profile.key))&&!indices.contains(&i){indices.push(i);}}
        indices.sort_by_key(|i|self.camera_order.iter().position(|k|k==PROFILES[*i].key).unwrap_or(usize::MAX));
        let response=ui.interact(area,Id::unique(("camera-row",video)),Sense::drag());
        let offset=if video{&mut self.strip_offset}else{&mut self.sheet_scroll};
        let spacing=area.width()/5.0;
        if response.dragged(){*offset=(*offset-response.drag_delta().x).clamp(0.0,(indices.len()as f32*spacing-area.width()).max(0.0));}
        *offset=offset.min((indices.len() as f32*spacing-area.width()).max(0.0));
        let offset=*offset;let p=ui.painter().with_clip_rect(area);
        for(col,index)in indices.into_iter().enumerate(){let c=pos2(area.left()+spacing*(col as f32+0.5)-offset,area.top()+38.0*s);let icon=Rect::from_center_size(c,vec2(54.0*s,54.0*s));if !area.intersects(icon){continue;}
            let profile=&PROFILES[index];self.reference_icon(&p,&camera_asset(profile.key),icon,WHITE);
            let _old_label=match profile.key{"v8mm"=>"8mm","voriginal"=>"Original V","vinstss"=>"Inst SS","ccdr"=>"CCD R","dclassic"=>"D Classic","vclassic"=>"V Classic","instsqc"=>"Inst SQC",_=>profile.name};
            let label=display_name(profile.key);let selected=self.selected==index;let label_center=c+vec2(0.0,41.0*s);let font=FontId::proportional(10.0*s);
            let galley=p.layout_no_wrap(label.into(),font.clone(),WHITE);if selected{p.rect_filled(Rect::from_center_size(label_center,galley.size()+vec2(12.0*s,6.0*s)),CornerRadius::same((9.0*s)as u8),WHITE);}
            p.text(label_center,Align2::CENTER_CENTER,label,font,if selected{Color32::BLACK}else{WHITE});
            let hit=Rect::from_center_size(c+vec2(0.0,10.0*s),vec2(spacing,100.0*s)).intersect(area);
            if ui.interact(hit,Id::unique(("ref-camera",index)),Sense::click()).clicked(){self.select_camera(index,ctx);}
        }
    }
    pub(super) fn reference_sheet(&mut self,ui:&mut Ui,ctx:&egui::Context,full:Rect,x:f32,w:f32,s:f32,now:f64){
        let p=ui.painter().clone();p.rect_filled(full,CornerRadius::ZERO,BG);let b=full.bottom();if self.manager_open||self.legacy_open{return;}
        let sample=Rect::from_center_size(pos2(x+258.0*s,b-431.0*s),vec2(80.0*s,26.0*s));p.rect_filled(sample,CornerRadius::same((13.0*s)as u8),Color32::from_gray(38));self.reference_icon(&p,&camera_asset(self.profile().key),Rect::from_center_size(sample.center()-vec2(22.0*s,0.0),vec2(17.0*s,17.0*s)),WHITE);p.text(sample.center()+vec2(10.0*s,0.0),Align2::CENTER_CENTER,"SAMPLE",FontId::proportional(10.0*s),WHITE);
        if ui.interact(sample,Id::unique("ref-sample"),Sense::click()).clicked(){self.cycle_source(ctx);self.live=false;#[cfg(target_os="android")]android::editing(true);self.sheet_open=false;self.toast("SAMPLE — switch camera to return",now);}
        for(cx,name)in[(323.0,"icon_managecamera"),(362.0,"icon_recommended")]{let r=Rect::from_center_size(pos2(x+cx*s,b-431.0*s),vec2(28.0*s,26.0*s));p.rect_filled(r,CornerRadius::same((13.0*s)as u8),Color32::from_gray(37));self.reference_icon(&p,&format!("ui/{name}.png"),r.shrink(7.0*s),WHITE);if ui.interact(r,Id::unique(name),Sense::click()).clicked(){if name=="icon_managecamera"{self.manager_open=true;}else{self.legacy_open=true;}}}
        self.reference_row(ui,ctx,Rect::from_min_size(pos2(x+9.0*s,b-407.0*s),vec2(w-18.0*s,102.0*s)),s,true);
        self.reference_row(ui,ctx,Rect::from_min_size(pos2(x+9.0*s,b-290.0*s),vec2(w-18.0*s,98.0*s)),s,false);
        for y in [304.0,192.0]{p.line_segment([pos2(x+14.0*s,b-y*s),pos2(x+w-14.0*s,b-y*s)],Stroke::new(0.7*s,Color32::from_gray(29)));}
        let lenses=[("lens_fisheyew","fisheyew"),("lens_ndfilter","ndfilter"),("lens_flashc","flashc"),("lens_prism","prism"),("lens_star","stars")];
        for (i,(asset,key))in lenses.iter().enumerate(){let c=pos2(x+(55.0+i as f32*47.0)*s,b-153.0*s);let r=Rect::from_center_size(c,vec2(34.0*s,34.0*s));self.reference_icon(&p,&format!("ui/{asset}.png"),r,WHITE);let idx=PROFILES.iter().position(|profile|profile.key==*key);if self.lens==idx{p.circle_stroke(c,17.0*s,Stroke::new(s,WHITE));}if ui.interact(r,Id::unique(("ref-lens",i)),Sense::click()).clicked(){self.lens=if self.lens==idx{None}else{idx};self.invalidate_render(ctx);self.save_settings();}}
        p.circle_filled(pos2(x+277.0*s,b-153.0*s),1.3*s,Color32::from_gray(60));
        let frame=Rect::from_center_size(pos2(x+309.0*s,b-153.0*s),vec2(33.0*s,33.0*s));p.circle_filled(frame.center(),16.5*s,Color32::from_gray(38));self.reference_icon(&p,"ui/icon_fontcolor.png",frame.shrink(7.0*s),WHITE);p.rect_filled(frame.shrink(11.0*s),CornerRadius::same(1),Color32::from_gray(35));if ui.interact(frame,Id::unique("ref-frame"),Sense::click()).clicked(){self.frame_on=!self.frame_on;self.invalidate_render(ctx);self.save_settings();self.toast(if self.frame_on{"FRAME ON"}else{"FRAME OFF"},now);}
        let strength=Rect::from_center_size(pos2(x+356.0*s,b-153.0*s),vec2(33.0*s,33.0*s));p.circle_filled(strength.center(),16.5*s,Color32::from_rgb(111,52,22));p.text(strength.center(),Align2::CENTER_CENTER,format!("{:.0}",self.film_strength*10.0),FontId::proportional(11.0*s),WHITE);if ui.interact(strength,Id::unique("ref-grain"),Sense::click()).clicked(){self.advanced_open=true;}
        let close=Rect::from_center_size(pos2(x+332.0*s,b-85.0*s),vec2(46.0*s,46.0*s));p.circle_filled(close.center(),23.0*s,Color32::from_gray(30));p.circle_stroke(close.center(),23.0*s,Stroke::new(0.7*s,Color32::from_gray(42)));let c=close.center();p.line_segment([c+vec2(-6.0*s,-2.0*s),c+vec2(0.0,4.0*s)],Stroke::new(2.3*s,WHITE));p.line_segment([c+vec2(0.0,4.0*s),c+vec2(6.0*s,-2.0*s)],Stroke::new(2.3*s,WHITE));if ui.interact(close,Id::unique("ref-close-sheet"),Sense::click()).clicked(){self.sheet_open=false;}
    }
}
