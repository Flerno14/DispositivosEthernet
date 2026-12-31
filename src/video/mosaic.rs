use super::*;

pub(crate) struct Mosaic {
    pub(super) tiles: Vec<Option<Preview>>,
    pub(super) editing: Option<usize>,
    search: [String; 16],
    manage: Option<usize>,
    library: layouts::Library,
    diagnostic: Option<usize>,
}
pub(super) fn eligible(d: &Device) -> bool {
    d.has_video()
        && !d.blocked()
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

pub(super) fn side(count: usize) -> Option<usize> {
    match count {
        4 => Some(2),
        9 => Some(3),
        16 => Some(4),
        _ => None,
    }
}
impl Default for Mosaic {
    fn default() -> Self {
        Self {
            tiles: (0..4).map(|_| None).collect(),
            editing: None,
            search: Default::default(),
            manage: None,
            library: Default::default(),
            diagnostic: None,
        }
    }
}
impl Mosaic {
    pub(crate) fn resize(&mut self, count: usize) {
        if side(count).is_none()
            || self.tiles.len() == count
            || self.tiles.iter().flatten().count() > count
            || self.editing.is_some()
            || self.manage.is_some()
            || self.diagnostic.is_some()
        {
            return;
        }
        if self.tiles.iter().skip(count).any(Option::is_some) {
            self.tiles.retain(Option::is_some);
        }
        self.tiles.resize_with(count, || None);
        self.search.iter_mut().for_each(String::clear);
    }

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
fn choose(
    ui: &mut egui::Ui,
    search: &mut String,
    available: &[usize],
    devices: &[Device],
) -> Option<usize> {
    ui.add(
        egui::TextEdit::singleline(search)
            .desired_width(f32::INFINITY)
            .hint_text("IP, MAC, modelo ou apelido"),
    );
    let q = search.trim().to_lowercase();
    let mut matched = false;
    for &idx in available {
        let d = &devices[idx];
        let label = format!("{}  {}  {}  {}", d.ip, d.detail("alias"), d.model, d.mac);
        if !q.is_empty() && !label.to_lowercase().contains(&q) {
            continue;
        }
        matched = true;
        if ui.selectable_label(false, label).clicked() {
            return Some(idx);
        }
    }
    if available.is_empty() {
        caption(ui, "Nenhuma câmera disponível no filtro atual.");
    } else if !matched {
        caption(ui, "Nenhum dispositivo corresponde à pesquisa.");
    }
    None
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
        let path = self.profiles.video_path().map(|p| {
            p.with_file_name(format!(
                "mosaicos-{}",
                p.file_name().unwrap().to_string_lossy()
            ))
        });
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && !ctx.memory(|mem| mem.any_popup_open());
        if m.library.open || m.diagnostic.is_some() {
            egui::Modal::new(egui::Id::new("mosaic-panel")).show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 60.).clamp(260., 540.));
                egui::ScrollArea::vertical()
                    .id_salt(m.diagnostic)
                    .auto_shrink([false, false])
                    .min_scrolled_height(
                        (ctx.screen_rect().height() - 76.)
                            .clamp(130., if m.library.open { 330. } else { 246. }),
                    )
                    .max_height(
                        (ctx.screen_rect().height() - 76.)
                            .clamp(130., if m.library.open { 330. } else { 246. }),
                    )
                    .show(ui, |ui| {
                        if let Some(i) = m.diagnostic {
                            ui.horizontal_wrapped(|ui| {
                                ui.heading(format!("Diagnóstico · Quadro {}", i + 1));
                                if ui.button("Voltar").clicked() || close {
                                    m.diagnostic = None;
                                }
                            });
                            if let Some(p) = &m.tiles[i] {
                                p.diagnostics(ui);
                            }
                        } else {
                            m.library
                                .panel(ui, path.as_deref(), &mut m.tiles, &self.devices);
                            if close {
                                m.library.open = false;
                            }
                        }
                    });
            });
            ctx.request_repaint_after(Duration::from_millis(300));
            return;
        }
        let mut add = None;
        let mut retry = None;
        let mut stop = None;
        let mut all = false;
        let rows = self.list.rows(&self.devices);
        let available = rows
            .into_iter()
            .filter(|&i| {
                let d = &self.devices[i];
                eligible(d) && !m.tiles.iter().flatten().any(|p| p.device.ip == d.ip)
            })
            .collect::<Vec<_>>();

        if let Some(i) = m.manage {
            let mut back = close;
            egui::Modal::new(egui::Id::new(("manage", i))).show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 54.).clamp(240., 500.));
                ui.horizontal_wrapped(|ui| {
                    ui.heading(format!("Quadro {}", i + 1));
                    back |= ui.button("Voltar").clicked();
                });
                egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 105.).clamp(100., 340.))
                    .show(ui, |ui| {
                        if let Some(p) = &m.tiles[i] {
                            ui.strong(format!("{}  {}", p.device.ip, p.device.model));
                            ui.horizontal_wrapped(|ui| {
                                if p.stream.is_none()
                                    && ui
                                        .button(if p.waiting { "Iniciar" } else { "Reconectar" })
                                        .clicked()
                                {
                                    retry = Some(i);
                                }
                                if ui
                                    .button(if p.stream.is_some() {
                                        "Parar"
                                    } else {
                                        "Remover"
                                    })
                                    .clicked()
                                {
                                    stop = Some(i);
                                }
                                if ui.button("Detalhes").clicked() {
                                    m.diagnostic = Some(i);
                                }
                            });
                            ui.label(if p.stream.is_some() {
                                p.metrics()
                            } else {
                                p.notice.clone()
                            });
                        } else {
                            add = choose(ui, &mut m.search[i], &available, &self.devices)
                                .map(|idx| (i, idx));
                        }
                    });
            });
            if back || add.is_some() || retry.is_some() || stop.is_some() || m.diagnostic.is_some()
            {
                m.manage = None;
                m.search[i].clear();
            }
            close = false;
        } else {
            egui::Modal::new(egui::Id::new("mosaic")).show(ctx, |ui| {
                let screen = ctx.screen_rect();
                let width = (screen.width() - 40.).clamp(270., 3200.);
                ui.spacing_mut().item_spacing.y = 5.;
                let top = ui.cursor().top();
                ui.set_width(width);
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Mosaico");
                    let used = m.tiles.iter().flatten().count();
                    for n in 2..=4 {
                        let count = n * n;
                        if ui
                            .add_enabled(
                                used <= count,
                                egui::Button::new(format!("{n}×{n}")).selected(m.tiles.len() == count),
                            )
                            .on_disabled_hover_text(format!("Remova {} câmera(s) para reduzir a grade.", used.saturating_sub(count)))
                            .clicked()
                        {
                            m.resize(count);
                        }
                    }
                    let active = m.tiles.iter().flatten().filter(|p| p.stream.is_some()).count();
                    ui.strong(format!("{active}/{}", m.tiles.len()));
                    if ui.button("Mosaicos salvos").clicked() {
                        m.library.show(path.as_deref());
                    }
                    all = ui
                        .add_enabled(m.tiles.iter().any(Option::is_some), egui::Button::new("Parar todas"))
                        .clicked();
                    close |= ui.button("Fechar").clicked();
                });
                let n = side(m.tiles.len()).unwrap();
                let compact = n > 2 || width < 465. || screen.height() < 410.;
                if screen.height() >= 540. {
                    caption(
                        ui,
                        if compact {
                            "Clique em um quadro para escolher ou gerenciar a câmera. Prefira o fluxo extra."
                        } else {
                            "Até 640 × 360 e 6 fps por câmera. Prefira o fluxo extra."
                        },
                    );
                }
                // Size rows from the rendered header and control heights, without a scroll offset.
                let gap = ui.spacing().item_spacing.y;
                let header = ui.cursor().top() - top;
                let title = ui
                    .text_style_height(&egui::TextStyle::Body)
                    .ceil()
                    .max(ui.text_style_height(&egui::TextStyle::Button).ceil());
                let controls = ui.spacing().interact_size.y;
                let row_budget = (screen.height() - 44. - header - gap) * 0.5;
                let h = (row_budget - title - controls - 2. * gap - 4.)
                    .floor()
                    .min((width - ui.spacing().item_spacing.x) * 9. / 32.)
                    .max(1.);
                let h = if compact {
                    ((screen.height() - 48. - header - gap * (n - 1) as f32) / n as f32)
                        .floor()
                        .max(1.)
                        .min(width * 9. / (16. * n as f32))
                } else {
                    h
                };
                for row in 0..n {
                    ui.columns(n, |columns| {
                        for (col, ui) in columns.iter_mut().enumerate() {
                            let i = row * n + col;
                            ui.push_id(i, |ui| {
                                let w = ui.available_width();
                                let p = m.tiles[i].as_ref();
                                let name = if let Some(p) = p {
                                    let d = &p.device;
                                    format!(
                                        "{}  ·  {}",
                                        d.ip,
                                        if d.detail("alias").is_empty() {
                                            &d.model
                                        } else {
                                            d.detail("alias")
                                        }
                                    )
                                } else {
                                    format!("Câmera {}", i + 1)
                                };
                                if !compact {
                                    ui.add(egui::Label::new(RichText::new(&name).strong()).truncate())
                                        .on_hover_text(&name);
                                }
                                let (r, response) =
                                    ui.allocate_exact_size(egui::vec2(w, h), if compact { egui::Sense::click() } else { egui::Sense::hover() });
                                let painter = ui.painter().with_clip_rect(r);
                                ui.painter().rect_filled(r, 6, INK);
                                if let Some(tex) = p.and_then(|p| p.texture.as_ref()) {
                                    let s = tex.size_vec2();
                                    let target = egui::Rect::from_center_size(r.center(), s * (w / s.x).min(h / s.y));
                                    ui.painter().image(
                                        tex.id(),
                                        target,
                                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                        Color32::WHITE,
                                    );
                                } else {
                                    let label = match p {
                                        None if compact => "+ Adicionar",
                                        None => "Sem câmera",
                                        Some(p) if p.waiting => "Pronta para iniciar",
                                        Some(p) if p.stream.is_none() => "Interrompida",
                                        _ => "Conectando…",
                                    };
                                    painter.text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        label,
                                        egui::FontId::proportional(16.),
                                        Color32::WHITE,
                                    );
                                }
                                if compact {
                                    let mut bar = r;
                                    bar.min.y = r.max.y - 21.;
                                    painter.rect_filled(bar, 0, Color32::from_black_alpha(175));
                                    painter.text(
                                        bar.left_center() + egui::vec2(6., 0.),
                                        egui::Align2::LEFT_CENTER,
                                        &name,
                                        egui::FontId::proportional(13.),
                                        Color32::WHITE,
                                    );
                                    if response.hovered() || response.has_focus() {
                                        painter.rect_stroke(r, 5, egui::Stroke::new(2_f32, Color32::LIGHT_GREEN), egui::StrokeKind::Inside);
                                    }
                                    if response.on_hover_text(&name).clicked() {
                                        m.manage = Some(i);
                                    }
                                    return;
                                }
                                if let Some(p) = p {
                                    let text = if p.stream.is_none() { p.notice.clone() } else { p.metrics() };
                                    ui.horizontal(|ui| {
                                        if w < 285. {
                                            ui.spacing_mut().item_spacing.x = 4.;
                                        }
                                        if p.stream.is_none()
                                            && ui
                                                .button(if p.waiting {
                                                    "Iniciar"
                                                } else {
                                                    if w < 285. {
                                                        "Retomar"
                                                    } else {
                                                        "Reconectar"
                                                    }
                                                })
                                                .clicked()
                                        {
                                            retry = Some(i);
                                        }
                                        if ui.button(if p.stream.is_some() { "Parar" } else { "Remover" }).clicked() {
                                            stop = Some(i);
                                        }
                                        if ui.button("Detalhes").clicked() {
                                            m.diagnostic = Some(i);
                                        }
                                        if ui.available_width() > 42. {
                                            ui.add(egui::Label::new(&text).truncate()).on_hover_text(text);
                                        }
                                    });
                                } else {
                                    let picker = egui::ComboBox::from_id_salt("choose")
                                        .close_behavior(egui::popup::PopupCloseBehavior::CloseOnClickOutside)
                                        .width(w)
                                        .truncate()
                                        .selected_text("Selecionar câmera")
                                        .show_ui(ui, |ui| {
                                            if let Some(idx) = choose(ui, &mut m.search[i], &available, &self.devices) {
                                                add = Some((i, idx));
                                                m.search[i].clear();
                                                ui.memory_mut(|mem| mem.close_popup());
                                            }
                                        });
                                    if picker.inner.is_none() {
                                        m.search[i].clear();
                                    }
                                }
                            });
                        }
                    });
                }
            });
        }
        if close || all {
            for i in 0..m.tiles.len() {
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
    let mut d:Device=serde_json::from_value(json!({"ip":"10.0.0.3","mac":"02-00-00-00-00-01","source":"SDK","info":{"videoInputs":"1"},"onvif":"","web":"http://10.0.0.3","outside":false,"model":"X"})).unwrap();
    assert!(eligible(&d));
    d.info.insert("inventory_issue".into(), "conflict".into());
    assert!(!eligible(&d));
    d.info.remove("inventory_issue");
    let mut grid = Mosaic::default();
    grid.resize(16);
    for i in [0, 2, 4, 8, 15] {
        grid.tiles[i] = Some(Preview::new(d.clone()));
    }
    grid.resize(4);
    assert_eq!(grid.tiles.len(), 16);
    grid.resize(9);
    assert_eq!(grid.tiles.len(), 9);
    assert_eq!(grid.tiles.iter().flatten().count(), 5);
    grid.tiles[0] = None;
    grid.resize(4);
    assert_eq!(grid.tiles.iter().flatten().count(), 4);
    a.devices.push(d);
    a.open_mosaic();
    a.open_preview(0);
    assert!(a.preview.is_none());
    let ctx = egui::Context::default();
    ctx.style_mut(|s| {
        s.animation_time = 0.;
        s.spacing.item_spacing = egui::vec2(10., 8.);
        s.spacing.interact_size.y = 30.;
    });
    for count in [4, 9, 16] {
        a.mosaic = Some(Mosaic::default());
        a.mosaic.as_mut().unwrap().resize(count);
        for occupied in [false, true] {
            if occupied {
                for tile in &mut a.mosaic.as_mut().unwrap().tiles {
                    let mut p = Preview::new(a.devices[0].clone());
                    p.notice = "Falha na conexão. ".repeat(18);
                    *tile = Some(p);
                }
            }
            for (w, h) in [
                (1634., 475.),
                (525., 430.),
                (1440., 900.),
                (1150., 740.),
                (800., 450.),
            ] {
                for frame in 0..4 {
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
                    if frame == 3 {
                        let mut rects = Vec::new();
                        for clipped in out.shapes {
                            if let egui::Shape::Rect(s) = clipped.shape {
                                if s.rect.width() > 90.
                                    && s.fill == INK
                                    && s.rect.height() > 45.
                                    && s.rect.width() < w * 0.5
                                {
                                    let visible =
                                        clipped.clip_rect.intersect(ctx.screen_rect()).expand(1.);
                                    assert!(
                                        visible.contains_rect(s.rect),
                                        "{w}×{h} tile {:?}, visible {:?}",
                                        s.rect,
                                        visible
                                    );
                                    assert!(
                                        s.rect.bottom() + if count == 4 { 36. } else { 0. }
                                            <= visible.bottom(),
                                        "footer clipped on {w}×{h}"
                                    );
                                    assert!(rects.iter().all(|r| !s.rect.intersects(*r)));
                                    rects.push(s.rect);
                                }
                            }
                        }
                        assert_eq!(rects.len(), count, "{w}×{h}");
                    }
                }
            }
        }
    }
    a.clear_link();
    assert!(a.mosaic.is_none());
}

#[test]
fn picker_click_filter_and_select() {
    use egui::{Event, Pos2};
    let mut a = App::with_bridge(Bridge {
        tx: std::sync::mpsc::channel().0,
        rx: std::sync::mpsc::channel().1,
    });
    for n in 1..=2 {
        a.devices.push(Device {
            ip: format!("192.0.2.{n}"),
            model: format!("TEST-{n}"),
            mac: format!("02-00-00-00-00-0{n}"),
            web: format!("http://192.0.2.{n}/"),
            onvif: String::new(),
            source: "SDK".into(),
            info: [("videoInputs".into(), "1".into())].into(),
            outside: false,
        });
    }
    let ctx = egui::Context::default();
    ctx.style_mut(|s| s.animation_time = 0.);
    for (count, tile) in [(4, 0), (4, 1), (4, 2), (4, 3), (9, 8), (16, 15)] {
        a.open_mosaic();
        a.mosaic.as_mut().unwrap().resize(count);
        let mut frame = |events| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(1280., 780.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| a.mosaic_ui(ctx),
            );
            out.shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_owned(), t.pos + egui::vec2(4., 6.)))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let click = |pos| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ]
        };
        for _ in 0..4 {
            frame(vec![]);
        }
        let button = frame(vec![])
            .into_iter()
            .filter(|(t, _)| {
                t == if count == 4 {
                    "Selecionar câmera"
                } else {
                    "+ Adicionar"
                }
            })
            .nth(tile)
            .unwrap()
            .1;
        frame(click(button));
        frame(vec![]);
        let field = frame(vec![])
            .into_iter()
            .find(|(t, _)| t.contains("IP, MAC"))
            .unwrap()
            .1;
        frame(click(field));
        frame(vec![Event::Text("test-2".into())]);
        let filtered = frame(vec![]);
        assert_eq!(ctx.memory(|m| m.any_popup_open()), count == 4);
        assert!(!filtered.iter().any(|(t, _)| t.contains("192.0.2.1")));
        let result = filtered
            .into_iter()
            .find(|(t, _)| t.contains("192.0.2.2"))
            .unwrap()
            .1;
        frame(click(result));
        assert!(!ctx.memory(|m| m.any_popup_open()));
        assert_eq!(a.preview.as_ref().unwrap().device.ip, "192.0.2.2");
        assert_eq!(a.mosaic.as_ref().unwrap().editing, Some(tile));
        a.preview = None;
        a.mosaic = None;
    }
}
