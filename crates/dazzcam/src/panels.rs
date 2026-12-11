use super::*;
use super::reference_ui::camera_asset;

const WHITE: Color32 = Color32::WHITE;
const CYAN: Color32 = Color32::from_rgb(23, 194, 230);

fn checkmark(p: &Painter, c: Pos2, s: f32) {
    p.line_segment([c+vec2(-3.0*s,0.0),c+vec2(-0.5*s,2.5*s)],Stroke::new(1.2*s,Color32::BLACK));
    p.line_segment([c+vec2(-0.5*s,2.5*s),c+vec2(3.5*s,-3.0*s)],Stroke::new(1.2*s,Color32::BLACK));
}

fn button(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, text: &str, active: bool, s: f32) -> bool {
    ui.painter().rect_filled(rect, CornerRadius::same((16.0*s) as u8), if active { WHITE } else { Color32::from_gray(38) });
    let p=ui.painter();let c=rect.center();let ink=if active {Color32::BLACK} else {WHITE};
    match text {
        "↶"=>{
            let points=(0..20).map(|i|{let a=(-135.0+i as f32*15.0).to_radians();c+vec2(a.cos(),a.sin())*7.0*s}).collect();
            p.add(egui::Shape::line(points,Stroke::new(1.3*s,ink)));
            p.line_segment([c+vec2(-8.0*s,-1.0*s),c+vec2(-8.0*s,-7.0*s)],Stroke::new(1.3*s,ink));
        },
        "☀"=>{p.circle_stroke(c,4.0*s,Stroke::new(s,ink));for i in 0..8{let a=i as f32*std::f32::consts::TAU/8.0;let d=vec2(a.cos(),a.sin());p.line_segment([c+d*6.0*s,c+d*8.0*s],Stroke::new(s,ink));}},
        "◉"=>{p.circle_stroke(c-vec2(0.0,2.0*s),5.0*s,Stroke::new(s,ink));p.line_segment([c+vec2(-3.0*s,6.0*s),c+vec2(3.0*s,6.0*s)],Stroke::new(2.0*s,ink));},
        "⚙"=>{p.circle_stroke(c,5.0*s,Stroke::new(2.0*s,ink));for i in 0..8{let a=i as f32*std::f32::consts::TAU/8.0;let d=vec2(a.cos(),a.sin());p.line_segment([c+d*6.0*s,c+d*9.0*s],Stroke::new(2.0*s,ink));}},
        "ϟ"=>{p.add(egui::Shape::line(vec![c+vec2(3.0*s,-9.0*s),c+vec2(-4.0*s,1.0*s),c+vec2(4.0*s,1.0*s),c+vec2(-2.0*s,10.0*s)],Stroke::new(1.5*s,ink)));},
        "○"=>{p.circle_stroke(c,8.0*s,Stroke::new(s,ink));p.circle_stroke(c,3.0*s,Stroke::new(s,ink));},
        _=>{p.text(c,Align2::CENTER_CENTER,text,FontId::proportional(12.0*s),ink);},
    }
    ui.interact(rect, Id::unique(id), Sense::click()).clicked()
}

impl DazzApp {
    pub(super) fn reference_panel(&mut self, ui:&mut Ui, x:f32, w:f32, s:f32, b:f32, now:f64) {
        let ctx=ui.ctx().clone(); let p=ui.painter().clone(); let y=b-148.0*s; let mut changed=false;
        match self.panel {
            Panel::Ev => {
                if button(ui,Rect::from_center_size(pos2(x+39.0*s,y),vec2(34.0*s,34.0*s)),"ev-reset","↶",false,s) {self.ev=0.0;self.ev_auto=true;changed=true;}
                if button(ui,Rect::from_center_size(pos2(x+80.0*s,y),vec2(34.0*s,34.0*s)),"ev-auto","A",self.ev_auto,s) {self.ev=0.0;self.ev_auto=true;changed=true;}
                let r=Rect::from_min_size(pos2(x+114.0*s,y-11.0*s),vec2(w-139.0*s,22.0*s));
                p.rect_filled(r,CornerRadius::same((6.0*s) as u8),Color32::from_gray(48));
                let px=r.left()+(self.ev+6.0)/12.0*r.width();
                p.rect_filled(Rect::from_center_size(pos2(px,y),vec2(9.0*s,20.0*s)),CornerRadius::same((4.0*s) as u8),WHITE);
                p.text(pos2(px,y-20.0*s),Align2::CENTER_BOTTOM,format!("{:+.1}",self.ev),FontId::proportional(11.0*s),WHITE);
                let response=ui.interact(r.expand2(vec2(0.0,10.0*s)),Id::unique("ev-slider"),Sense::click_and_drag());
                if response.clicked() || response.dragged() {
                    if let Some(point) = response.interact_pointer_pos() {
                        let ev = ((point.x - r.left()) / r.width() * 12.0 - 6.0).clamp(-6.0, 6.0);
                        changed |= ev != self.ev || self.ev_auto;
                        self.ev = ev;
                        self.ev_auto = false;
                    }
                }
            }
            Panel::Focal => {
                for (i,option) in self.focal_options().into_iter().enumerate() {
                    let c=pos2(x+(105.0+i as f32*44.0)*s,y);let r=Rect::from_center_size(c,vec2(35.0*s,35.0*s));
                    let active=self.focal_mm==option.mm;let ink=if option.available {WHITE} else {Color32::from_gray(100)};
                    p.circle_filled(c,17.5*s,if active {WHITE} else {Color32::from_gray(35)});
                    p.text(c,Align2::CENTER_CENTER,option.mm.to_string(),FontId::proportional(12.0*s),if active {Color32::BLACK} else {ink});
                    if let Some(badge)=option.badge {p.text(c+vec2(0.0,23.0*s),Align2::CENTER_CENTER,badge,FontId::proportional(8.0*s),ink);}
                    if ui.interact(r,Id::unique(("focal",i)),Sense::click()).clicked() {
                        if option.available {self.focal_mm=option.mm;self.update_zoom_from_focal();changed=true;}
                        else {self.toast("This focal length is unavailable on the active lens",now);}
                    }
                }
            }
            Panel::Wb => {
                let r=Rect::from_center_size(pos2(x+129.0*s,y),vec2(138.0*s,42.0*s));
                for row in 0..12 {for col in 0..40 {
                    let u=col as f32/39.0;let v=row as f32/11.0;
                    let color=Color32::from_rgb((65.0+185.0*u) as u8,(100.0+125.0*v) as u8,(230.0-150.0*u) as u8);
                    p.rect_filled(Rect::from_min_max(pos2(r.left()+col as f32*r.width()/40.0,r.top()+row as f32*r.height()/12.0),pos2(r.left()+(col+1) as f32*r.width()/40.0,r.top()+(row+1) as f32*r.height()/12.0)),CornerRadius::ZERO,color);
                }}
                let (u,v)=settings::wb_marker_uv(self.wb_temp,self.wb_tint);
                p.circle_stroke(pos2(r.left()+u*r.width(),r.top()+v*r.height()),5.0*s,Stroke::new(2.0*s,WHITE));
                p.text(r.center_top()-vec2(0.0,6.0*s),Align2::CENTER_BOTTOM,format!("{:.0}K  {:+.0}",self.wb_temp,self.wb_tint),FontId::proportional(10.0*s),WHITE);
                let response=ui.interact(r,Id::unique("wb-gradient"),Sense::click_and_drag());
                if response.clicked() || response.dragged() {
                    if let Some(point) = response.interact_pointer_pos() {
                        let wb = wb_from_uv((point.x-r.left())/r.width(), (point.y-r.top())/r.height());
                        changed |= wb != (self.wb_temp, self.wb_tint) || self.wb_preset != WbPreset::Manual;
                        (self.wb_temp, self.wb_tint) = wb;
                        self.wb_preset = WbPreset::Manual;
                    }
                }
                for (i,(label,preset)) in [("A",WbPreset::Auto),("☀",WbPreset::Daylight),("◉",WbPreset::Tungsten)].into_iter().enumerate() {
                    if button(ui,Rect::from_center_size(pos2(x+(232.0+i as f32*42.0)*s,y),vec2(33.0*s,33.0*s)),("wb-preset",i),label,self.wb_preset==preset,s) {
                        self.wb_preset=preset;
                        if let Some(values)=settings::wb_preset_values(preset) {(self.wb_temp,self.wb_tint)=values;}
                        changed=true;
                    }
                }
            }
            Panel::Timer => {
                for (i,(label,secs)) in [("Off",0),("3s",3),("10s",10),("?",255)].into_iter().enumerate() {
                    if button(ui,Rect::from_center_size(pos2(x+(94.0+i as f32*67.0)*s,y),vec2(45.0*s,36.0*s)),("timer",i),label,self.timer_secs==secs,s) {
                        if secs==255 {self.toast("Loop timer function is not identified",now);}
                        else {self.timer_secs=secs;self.panel=Panel::None;}
                    }
                }
            }
            _ => {}
        }
        if changed {
            self.invalidate_render(&ctx);
            // Update the preview immediately, but coalesce settings.txt writes
            // while the finger moves. The UI flushes on release or inactivity.
            self.settings_save_at = Some(now + 0.25);
        }
    }

    pub(super) fn reference_menu(&mut self,ui:&mut Ui,vf:Rect,s:f32,now:f64) {
        let p=ui.painter().clone();
        let r=Rect::from_min_size(vf.right_top()+vec2(-232.0*s,48.0*s),vec2(216.0*s,152.0*s));
        p.rect_filled(r,CornerRadius::same((26.0*s) as u8),Color32::from_black_alpha(205));
        for (i,(label,active)) in [("ϟ",self.flash_mode>0),("○",self.level_on),("#",self.grid)].into_iter().enumerate() {
            if button(ui,Rect::from_center_size(r.min+vec2((44.0+i as f32*64.0)*s,43.0*s),vec2(45.0*s,45.0*s)),("menu-toggle",i),label,active,s) {
                match i {
                    0=>{self.flash_mode=(self.flash_mode+1)%3;self.flash_big_until=now+0.4; #[cfg(target_os="android")] android::flash(self.flash_mode);},
                    1=>self.level_on=!self.level_on,
                    _=>self.grid=!self.grid,
                }
                self.save_settings();
            }
        }
        if button(ui,Rect::from_center_size(r.min+vec2(83.0*s,109.0*s),vec2(127.0*s,43.0*s)),"zoom-mode",if self.frame_mode {"Zoom Mode / Frame"} else {"Zoom Mode"},self.frame_mode,s) {self.frame_mode=!self.frame_mode;self.update_zoom_from_focal();self.save_settings();}
        if button(ui,Rect::from_center_size(r.min+vec2(178.0*s,109.0*s),vec2(43.0*s,43.0*s)),"camera-options","⚙",false,s) {self.panel=Panel::None;self.options_open=true;self.options_scroll=0.0;}
    }

    fn reference_header(&self,ui:&mut Ui,full:Rect,x:f32,w:f32,s:f32,title:&str)->bool {
        let p=ui.painter();p.rect_filled(full,CornerRadius::ZERO,BG);
        p.text(pos2(x+w*0.5,full.top()+35.0*s),Align2::CENTER_CENTER,title,FontId::proportional(16.0*s),WHITE);
        let r=Rect::from_center_size(pos2(x+28.0*s,full.top()+35.0*s),vec2(44.0*s,44.0*s));draw_back(p,r.center(),8.0*s,WHITE);
        ui.interact(r,Id::unique(("ref-back",title)),Sense::click()).clicked()
    }

    pub(super) fn reference_manager(&mut self,ui:&mut Ui,ctx:&egui::Context,full:Rect,x:f32,w:f32,s:f32,now:f64) {
        if self.legacy_open {return;}
        if self.reference_header(ui,full,x,w,s,"Manage Cameras") {self.manager_open=false;return;}
        let area=Rect::from_min_max(pos2(x+14.0*s,full.top()+72.0*s),pos2(x+w-14.0*s,full.bottom()-76.0*s));
        let response=ui.interact(area,Id::unique("manager-scroll"),Sense::drag());
        let groups=["DIGITAL","VIDEO","INST COLLECTION","ACCESSORY"];
        let content:f32=groups.iter().map(|g| {let n=PROFILES.iter().filter(|p|camera_group(p.key)==*g).count();42.0*s+((n+2)/3) as f32*139.0*s}).sum();
        if response.dragged() {self.manager_scroll-=response.drag_delta().y;}
        if response.hovered() {self.manager_scroll-=ctx.input(|i|i.smooth_scroll_delta.y);}
        self.manager_scroll=self.manager_scroll.clamp(0.0,(content-area.height()).max(0.0));
        let p=ui.painter().with_clip_rect(area);let mut y=area.top()-self.manager_scroll;let card_w=(area.width()-20.0*s)/3.0;
        for group in groups {
            p.text(pos2(area.left()+5.0*s,y+14.0*s),Align2::LEFT_CENTER,group,FontId::proportional(11.0*s),WHITE);y+=35.0*s;
            let mut indices:Vec<usize>=PROFILES.iter().enumerate().filter(|(_,p)|camera_group(p.key)==group).map(|(i,_)|i).collect();
            indices.sort_by_key(|i|self.camera_order.iter().position(|k|k==PROFILES[*i].key).unwrap_or(usize::MAX));
            for (n,index) in indices.iter().copied().enumerate() {
                let r=Rect::from_min_size(pos2(area.left()+(n%3) as f32*(card_w+10.0*s),y+(n/3) as f32*139.0*s),vec2(card_w,128.0*s));if !r.intersects(area) {continue;}
                let key=PROFILES[index].key;let visible=!self.hidden.contains(key);p.rect_filled(r,CornerRadius::same((15.0*s) as u8),Color32::from_gray(27));
                self.reference_icon(&p,&camera_asset(key),Rect::from_center_size(r.center()-vec2(0.0,14.0*s),vec2(57.0*s,57.0*s)),WHITE);
                p.text(r.center()+vec2(0.0,27.0*s),Align2::CENTER_CENTER,display_name(key),FontId::proportional(10.0*s),WHITE);
                let check=Rect::from_center_size(r.right_top()+vec2(-16.0*s,15.0*s),vec2(30.0*s,30.0*s));p.circle_filled(check.center(),7.0*s,if visible {CYAN} else {Color32::from_gray(65)});
                if visible {checkmark(&p,check.center(),s);}
                if ui.interact(check.intersect(area),Id::unique(("visibility",index)),Sense::click()).clicked() {
                    if visible {
                        if PROFILES.iter().filter(|p|camera_group(p.key)!="ACCESSORY"&&!self.hidden.contains(p.key)).count()<=1&&group!="ACCESSORY" {self.toast("Keep at least one camera visible",now);continue;}
                        self.hidden.insert(key.to_owned());
                        if self.selected==index {if let Some(next)=PROFILES.iter().position(|p|camera_group(p.key)!="ACCESSORY"&&!self.hidden.contains(p.key)) {self.select_camera(next,ctx);}}
                        if self.lens==Some(index) {self.lens=None;self.invalidate_render(ctx);}
                    } else {self.hidden.remove(key);}
                    self.save_settings();
                }
                for (direction,label) in [(-1isize,"‹"),(1,"›")] {
                    let arrow=Rect::from_center_size(r.center_bottom()+vec2(direction as f32*22.0*s,-13.0*s),vec2(34.0*s,24.0*s)).intersect(area);
                    if arrow.is_positive() {p.text(arrow.center(),Align2::CENTER_CENTER,label,FontId::proportional(15.0*s),Color32::GRAY);
                        if ui.interact(arrow,Id::unique(("camera-order",index,direction)),Sense::click()).clicked() {
                            let next=n as isize+direction;
                            if next>=0 && (next as usize)<indices.len() {
                                let a=self.camera_order.iter().position(|k|k==key).unwrap();
                                let other=PROFILES[indices[next as usize]].key;
                                let b=self.camera_order.iter().position(|k|k==other).unwrap();
                                self.camera_order.swap(a,b);self.save_settings();
                            }
                        }
                    }
                }
                let select=Rect::from_min_max(r.left_top()+vec2(0.0,32.0*s),r.right_bottom()-vec2(0.0,27.0*s)).intersect(area);
                if ui.interact(select,Id::unique(("manage-select",index)),Sense::click()).clicked() {
                    if group=="ACCESSORY" {self.lens=Some(index);self.invalidate_render(ctx);} else {self.hidden.remove(key);self.select_camera(index,ctx);}
                    self.manager_open=false;self.sheet_open=false;
                }
            }
            y+=((indices.len()+2)/3) as f32*139.0*s+7.0*s;
        }
        if button(ui,Rect::from_center_size(pos2(x+w*0.5,full.bottom()-41.0*s),vec2(w-30.0*s,39.0*s)),"legacy-entry","Legacy Cameras                         6  ›",false,s) {self.legacy_open=true;}
    }

    pub(super) fn reference_legacy(&mut self,ui:&mut Ui,ctx:&egui::Context,full:Rect,x:f32,w:f32,s:f32,_now:f64) {
        if self.reference_header(ui,full,x,w,s,"Legacy Cameras") {self.legacy_open=false;return;}
        let p=ui.painter().clone();let top=full.top()+85.0*s;
        let info=Rect::from_min_size(pos2(x+16.0*s,top),vec2(w-32.0*s,88.0*s));p.rect_filled(info,CornerRadius::same((16.0*s) as u8),Color32::from_gray(27));
        p.text(info.center(),Align2::CENTER_CENTER,"Classic cameras from earlier collections.\nTap a camera to select it.",FontId::proportional(12.0*s),WHITE);
        for (i,key) in legacy_keys().into_iter().enumerate() {
            let c=pos2(x+(72.0+(i%3) as f32*123.0)*s,top+160.0*s+(i/3) as f32*135.0*s);let r=Rect::from_center_size(c,vec2(106.0*s,119.0*s));p.rect_filled(r,CornerRadius::same((15.0*s) as u8),Color32::from_gray(27));
            self.reference_icon(&p,&camera_asset(key),Rect::from_center_size(c-vec2(0.0,10.0*s),vec2(61.0*s,61.0*s)),WHITE);p.text(c+vec2(0.0,39.0*s),Align2::CENTER_CENTER,display_name(key),FontId::proportional(11.0*s),WHITE);
            if ui.interact(r,Id::unique(("legacy-camera",i)),Sense::click()).clicked() {if let Some(index)=PROFILES.iter().position(|p|p.key==key) {self.hidden.remove(key);self.select_camera(index,ctx);self.legacy_open=false;self.manager_open=false;self.sheet_open=false;}}
        }
    }

    pub(super) fn reference_options(&mut self,ui:&mut Ui,ctx:&egui::Context,full:Rect,x:f32,w:f32,s:f32,_now:f64) {
        let p=ui.painter().clone();let sheet=Rect::from_min_max(pos2(x,(full.bottom()-450.0*s).max(full.top())),pos2(x+w,full.bottom()));
        p.rect_filled(sheet,CornerRadius::same((28.0*s) as u8),Color32::from_gray(34));
        let close=Rect::from_center_size(sheet.center_top()+vec2(0.0,15.0*s),vec2(70.0*s,25.0*s));p.line_segment([close.center()-vec2(22.0*s,0.0),close.center()+vec2(22.0*s,0.0)],Stroke::new(4.0*s,Color32::from_gray(80)));
        if ui.interact(close,Id::unique("options-close"),Sense::click()).clicked() {self.options_open=false;}
        let sets=option_sets(self.profile().key);let area=sheet.shrink2(vec2(18.0*s,36.0*s));let p=p.with_clip_rect(area);
        if sets.is_empty() {p.text(area.center(),Align2::CENTER_CENTER,"No verified options for this camera",FontId::proportional(12.0*s),WHITE);return;}
        let response=ui.interact(area,Id::unique("options-scroll"),Sense::drag());if response.dragged() {self.options_scroll-=response.drag_delta().y;}if response.hovered() {self.options_scroll-=ctx.input(|i|i.smooth_scroll_delta.y);}
        self.options_scroll=self.options_scroll.clamp(0.0,(sets.len() as f32*108.0*s-area.height()).max(0.0));
        for (i,set) in sets.iter().enumerate() {
            let y=area.top()+i as f32*108.0*s-self.options_scroll;p.text(pos2(area.left(),y+10.0*s),Align2::LEFT_CENTER,set.title,FontId::proportional(12.0*s),WHITE);
            for (n,label) in set.choices.iter().enumerate() {
                let r=Rect::from_min_size(pos2(area.left()+n as f32*86.0*s,y+29.0*s),vec2(76.0*s,54.0*s));if !r.intersects(area) {continue;}
                let yellow=n>0&&set.slot==0;p.rect_filled(r,CornerRadius::same((13.0*s) as u8),if yellow {Color32::from_rgb(245,212,46)} else {Color32::from_gray(62)});
                p.text(r.center(),Align2::CENTER_CENTER,label,FontId::proportional(10.0*s),if yellow {Color32::BLACK} else {WHITE});
                if self.camera_option(set.slot)==n {p.circle_filled(r.right_bottom()-vec2(5.0*s,5.0*s),7.0*s,WHITE);checkmark(&p,r.right_bottom()-vec2(5.0*s,5.0*s),s);}
                if ui.interact(r.intersect(area),Id::unique(("camera-option",i,n)),Sense::click()).clicked() {self.set_camera_option(set.slot,n,ctx);}
            }
            p.line_segment([pos2(area.left(),y+99.0*s),pos2(area.right(),y+99.0*s)],Stroke::new(s,Color32::from_gray(47)));
        }
    }
}
