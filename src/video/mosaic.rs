use super::*;

#[derive(Default)]
pub(crate) struct Mosaic {
    pub(super) tiles: [Option<Preview>; 4],
    pub(super) editing: Option<usize>,
    search: String,
}
fn eligible(d: &Device) -> bool {
    !d.blocked()
        && d.detail("initialization") != "new"
        && !d.web.is_empty()
        && !matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP")
}
fn log(a: &mut activity::Activity, p: &Preview, result: &str) {
    a.record_for(
        "video",
        p.device.ip.clone(),
        result,
        &p.device.mac,
        p.device.detail("serial"),
    );
}
impl Mosaic {
    fn update(&mut self, ctx: &egui::Context, a: &mut activity::Activity) {
        for p in self.tiles.iter_mut().flatten() {
            match p.poll(ctx) {
                Ok(true) => log(a, p, "Imagem recebida · Mosaico"),
                Err(e) => {
                    p.stop();
                    p.notice = e;
                    log(a, p, "Falha · Mosaico");
                }
                _ => {}
            }
        }
    }
    fn stop(&mut self, i: usize, a: &mut activity::Activity) {
        if let Some(mut p) = self.tiles[i].take() {
            if p.stream.is_some() {
                log(a, &p, "Encerrada · Mosaico");
            }
            p.stop();
        }
    }
}
impl App {
    pub(super) fn camera_preview(&self, d: &Device, small: bool) -> Preview {
        let mut p = Preview::new(d.clone());
        p.small = small;
        if let Some(path) = self.profiles.video_path() {
            if let Err(e) = p.restore(&path) {
                p.notice = e;
            }
        }
        p
    }
    pub(crate) fn open_mosaic(&mut self) {
        if self.mosaic.is_none()
            && self.preview.is_none()
            && self.details.is_none()
            && self.busy.is_empty()
            && !self.batch.locked()
        {
            self.mosaic = Some(Mosaic::default());
        }
    }
    pub(crate) fn mosaic_ui(&mut self, ctx: &egui::Context) {
        let Some(m) = self.mosaic.as_mut() else {
            return;
        };
        m.update(ctx, &mut self.activity);
        if self.preview.is_some() {
            return;
        }
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && !ctx.memory(|mem| mem.any_popup_open());
        let mut add = None;
        let mut retry = None;
        let mut stop = None;
        let mut all = false;
        egui::Modal::new(egui::Id::new("mosaic")).show(ctx,|ui|{
            let screen=ctx.screen_rect();
            let width=(screen.width()-58.).clamp(270.,1550.);
            ui.set_width(width);
            ui.horizontal_wrapped(|ui|{
                ui.heading("Mosaico 2×2");
                let active=m.tiles.iter().flatten().filter(|p|p.stream.is_some()).count();
                ui.strong(format!("{active}/4"));
                all=ui.add_enabled(m.tiles.iter().any(Option::is_some),egui::Button::new("Parar todas")).clicked();
                close|=ui.button("Fechar").clicked();
            });
            let rows=self.list.rows(&self.devices);
            let available=rows.into_iter().filter(|&i|{
                let d=&self.devices[i];
                eligible(d) && !m.tiles.iter().flatten().any(|p|p.device.ip==d.ip)
            }).collect::<Vec<_>>();
            caption(ui,"Piloto · até 640 × 360 e 6 fps por câmera. Prefira o fluxo extra.");
            let h=((screen.height()-310.)/2.).min(width*0.27).max(92.);
            egui::ScrollArea::vertical().max_height((screen.height()-142.).max(135.)).show(ui,|ui|{
                for row in 0..2{
                    ui.columns(2,|columns|{
                        for (col,ui) in columns.iter_mut().enumerate(){
                            let i=row*2+col;
                            ui.push_id(i,|ui|{
                                let w=ui.available_width();
                                let p=m.tiles[i].as_ref();
                                let name=if let Some(p)=p{
                                    let d=&p.device;format!("{}  ·  {}",d.ip,if d.detail("alias").is_empty(){&d.model}else{d.detail("alias")})
                                }else{format!("Câmera {}",i+1)};
                                ui.add(egui::Label::new(RichText::new(&name).strong()).truncate()).on_hover_text(name);
                                let (r,_)=ui.allocate_exact_size(egui::vec2(w,h),egui::Sense::hover());
                                ui.painter().rect_filled(r,6,INK);
                                if let Some(tex)=p.and_then(|p|p.texture.as_ref()){
                                    let s=tex.size_vec2();
                                    let target=egui::Rect::from_center_size(r.center(),s*(w/s.x).min(h/s.y));
                                    ui.painter().image(tex.id(),target,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
                                }else{
                                    let label=match p{None=>"Sem câmera",Some(p) if p.stream.is_none()=>"Interrompida",_=>"Conectando…"};
                                    ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,label,egui::FontId::proportional(16.),Color32::WHITE);
                                }
                                if let Some(p)=p{
                                    let text=if p.stream.is_none(){p.notice.clone()}else{p.metrics()};
                                    ui.add(egui::Label::new(&text).truncate()).on_hover_text(text);
                                    ui.horizontal_wrapped(|ui|{
                                        if p.stream.is_none() && ui.button("Reconectar").clicked(){retry=Some(i);}
                                        if ui.button(if p.stream.is_some(){"Parar"}else{"Remover"}).clicked(){stop=Some(i);}
                                    });
                                }else{
                                    egui::ComboBox::from_id_salt("choose").width(w).truncate().selected_text("Selecionar câmera").show_ui(ui,|ui|{
                                        ui.add(egui::TextEdit::singleline(&mut m.search).hint_text("IP, MAC, modelo ou apelido"));
                                        let q=m.search.trim().to_lowercase();
                                        for &idx in &available{
                                            let d=&self.devices[idx];
                                            let label=format!("{}  {}  {}  {}",d.ip,d.detail("alias"),d.model,d.mac);
                                            if label.to_lowercase().contains(&q) && ui.selectable_label(false,label).clicked(){add=Some((i,idx));m.search.clear();}
                                        }
                                        if available.is_empty(){caption(ui,"Nenhuma câmera disponível no filtro atual.");}
                                    });
                                }
                            });
                        }
                    });
                }
            });
        });
        if close || all {
            for i in 0..4 {
                m.stop(i, &mut self.activity);
            }
            if close {
                self.mosaic = None;
            }
        } else if let Some(i) = stop {
            m.stop(i, &mut self.activity);
        } else if let Some(i) = retry {
            m.editing = Some(i);
            self.preview = m.tiles[i].take();
        } else if let Some((i, idx)) = add {
            m.editing = Some(i);
            self.preview = Some(self.camera_preview(&self.devices[idx], true));
        }
        ctx.request_repaint_after(Duration::from_millis(300));
    }
}
#[test]
fn layouts_and_identity() {
    let mut a = App::with_bridge(Bridge {
        tx: std::sync::mpsc::channel().0,
        rx: std::sync::mpsc::channel().1,
    });
    let mut d:Device=serde_json::from_value(json!({"ip":"10.0.0.3","mac":"02-00-00-00-00-01","source":"SDK","info":{},"onvif":"","web":"http://10.0.0.3","outside":false,"model":"X"})).unwrap();
    assert!(eligible(&d));
    d.info.insert("inventory_issue".into(), "conflict".into());
    assert!(!eligible(&d));
    d.info.clear();
    a.devices.push(d);
    a.open_mosaic();
    a.open_preview(0);
    assert!(a.preview.is_none());
    let ctx = egui::Context::default();
    for (w, h) in [(525., 430.), (1440., 900.), (1150., 740.)] {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w, h),
                )),
                ..Default::default()
            },
            |ctx| a.mosaic_ui(ctx),
        );
        assert!(!out.shapes.is_empty());
    }
    a.clear_link();
    assert!(a.mosaic.is_none());
}
