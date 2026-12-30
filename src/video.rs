use super::*;
mod layouts;
mod metrics;
mod mosaic;
pub(super) mod rtsp;
mod settings;
pub(super) use mosaic::Mosaic;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

const LIMIT: usize = 6 * 1024 * 1024;
#[derive(Default)]
struct JpegStream {
    bytes: Vec<u8>,
    prev: u8,
    received: usize,
    skip: usize,
    segment: Option<Option<u8>>,
}
impl JpegStream {
    fn push(
        &mut self,
        part: &[u8],
        mut frame: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        for &b in part {
            self.received += 1;
            if self.received > LIMIT {
                return Err("Quadro ausente ou maior que 6 MB.".into());
            }
            if self.bytes.is_empty() {
                if self.prev == 255 && b == 216 {
                    self.bytes.extend([255, 216]);
                }
            } else {
                self.bytes.push(b);
                // APP and comment segments may contain a complete thumbnail JPEG.
                if self.skip > 0 {
                    self.skip -= 1;
                    self.prev = 0;
                    continue;
                }
                if let Some(first) = self.segment.take() {
                    if let Some(hi) = first {
                        self.skip = (u16::from_be_bytes([hi, b]) as usize).saturating_sub(2);
                    } else {
                        self.segment = Some(Some(b));
                    }
                    self.prev = 0;
                    continue;
                }
                if self.prev == 255 && matches!(b, 0xe0..=0xef | 0xfe) {
                    self.segment = Some(None);
                } else if self.prev == 255 && b == 217 {
                    frame(&self.bytes)?;
                    self.bytes.clear();
                    self.received = 0;
                }
            }
            self.prev = b;
        }
        Ok(())
    }
}

#[cfg(test)]
fn decode_frame(data: &[u8]) -> Result<egui::ColorImage, String> {
    decode_sized(data, false)
}
fn decode_sized(data: &[u8], small: bool) -> Result<egui::ColorImage, String> {
    let reader = || image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Jpeg);
    let (w, h) = reader()
        .into_dimensions()
        .map_err(|_| "Cabeçalho JPEG inválido.")?;
    let max_pixels = if small { 4_200_000 } else { 13_000_000 };
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w as u64 * h as u64 > max_pixels {
        return Err("Resolução muito alta. Selecione o fluxo extra.".into());
    }
    let mut image = reader()
        .decode()
        .map_err(|_| "Não foi possível decodificar o vídeo JPEG.")?;
    let (max_w, max_h) = if small { (640, 360) } else { (1920, 1080) };
    if w > max_w || h > max_h {
        image = image.resize(max_w, max_h, image::imageops::FilterType::Nearest);
    }
    let rgb = image.into_rgb8();
    Ok(egui::ColorImage::from_rgb(
        [rgb.width() as usize, rgb.height() as usize],
        rgb.as_raw(),
    ))
}

fn receive(
    mut input: impl BufRead,
    small: bool,
    mut on_image: impl FnMut(egui::ColorImage),
) -> Result<(), String> {
    let mut parser = JpegStream::default();
    let mut part = [0u8; 32768];
    let mut last = None::<Instant>;
    let closed = "A transmissão foi interrompida.";
    loop {
        let mut tag = [0u8];
        input.read_exact(&mut tag).map_err(|_| closed)?;
        if tag[0] != b'@' {
            let mut line = vec![tag[0]];
            input
                .take(8192)
                .read_until(b'\n', &mut line)
                .map_err(|_| closed)?;
            let msg = serde_json::from_slice::<Value>(&line)
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_owned));
            return Err(msg
                .filter(|v| {
                    matches!(
                        v.as_str(),
                        "O painel não confirmou a autenticação para o vídeo."
                            | "A câmera não forneceu uma foto JPEG."
                            | "Fluxo MJPEG indisponível. Experimente outro perfil ou Fotos."
                            | "Sem resposta do painel. Confira a conexão, a porta e o protocolo."
                            | "Acesso recusado. Confira o usuário, a senha e a permissão de vídeo."
                            | "O dispositivo encerrou o fluxo MJPEG."
                            | "A conexão de rede mudou. Confira a placa e o IPv4."
                    )
                })
                .unwrap_or_else(|| closed.into()));
        }
        let mut len = [0; 4];
        input.read_exact(&mut len).map_err(|_| closed)?;
        let n = u32::from_le_bytes(len) as usize;
        if n == 0 || n > part.len() {
            return Err("Bloco de vídeo inválido.".into());
        }
        input.read_exact(&mut part[..n]).map_err(|_| closed)?;
        parser.push(&part[..n], |bytes| {
            if last
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(if small { 165 } else { 65 }))
            {
                last = Some(Instant::now());
                on_image(decode_sized(bytes, small)?);
            }
            Ok(())
        })?;
    }
}

type Slot = Arc<Mutex<Option<Result<egui::ColorImage, String>>>>;
struct Stream {
    child: Child,
    slot: Slot,
    seen: Instant,
    reader: Option<std::thread::JoinHandle<()>>,
    signals: Arc<Mutex<metrics::Signals>>,
    monitor: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(m) = self.monitor.take() {
            let _ = m.join();
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}
impl Stream {
    fn start(req: Value, ctx: egui::Context, small: bool) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let child = Command::new(exe)
            .arg("--rede")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Não foi possível abrir o leitor de vídeo. {e}"))?;
        Self::attach(child, format!("{req}\n").as_bytes(), false, small, ctx)
    }
    fn attach(
        child: Child,
        input: &[u8],
        rtsp_mode: bool,
        small: bool,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        let mut s = Self {
            child,
            slot: Default::default(),
            seen: Instant::now(),
            reader: None,
            signals: Default::default(),
            monitor: None,
        };
        if let Some(err) = s.child.stderr.take() {
            let signals = s.signals.clone();
            s.monitor = Some(std::thread::spawn(move || metrics::monitor(err, signals)));
        }
        s.child
            .stdin
            .take()
            .unwrap()
            .write_all(input)
            .map_err(|_| "Falha ao iniciar vídeo.")?;
        let output = s.child.stdout.take().unwrap();
        let slot = s.slot.clone();
        s.reader = Some(std::thread::spawn(move || {
            let show = |image| {
                *slot.lock().unwrap() = Some(Ok(image));
                ctx.request_repaint();
            };
            let reader = BufReader::new(output);
            let result = if rtsp_mode {
                rtsp::receive(reader, show)
            } else {
                receive(reader, small, show)
            };
            if let Err(e) = result {
                *slot.lock().unwrap() = Some(Err(e));
                ctx.request_repaint();
            }
        }));
        Ok(s)
    }
}

pub(super) struct Preview {
    small: bool,
    preferences_open: bool,
    details_open: bool,
    waiting: bool,
    last_metrics: String,
    stats: metrics::Stats,
    device: Device,
    user: String,
    password: String,
    notice: String,
    channel: u16,
    profile: u8,
    rtsp: bool,
    port: u16,
    custom: bool,
    path: String,
    stream: Option<Stream>,
    texture: Option<egui::TextureHandle>,
}
impl Preview {
    fn new(device: Device) -> Self {
        Self {
            device,
            small: false,
            preferences_open: false,
            details_open: false,
            waiting: false,
            last_metrics: String::new(),
            stats: Default::default(),
            user: String::new(),
            password: String::new(),
            notice: String::new(),
            channel: 1,
            profile: 1,
            rtsp: false,
            port: 554,
            custom: false,
            path: String::new(),
            stream: None,
            texture: None,
        }
    }
    fn diagnostics(&self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&self.device.ip);
            ui.monospace(&self.device.mac);
        });
        let mode = if self.rtsp {
            "RTSP"
        } else {
            "Painel web · CGI"
        };
        let profile = match self.profile {
            0 => "Principal",
            1 => "Extra",
            _ => "Fotos",
        };
        if self.rtsp && self.custom {
            ui.label("RTSP · Caminho personalizado");
        } else {
            ui.label(format!("{mode} · Canal {} · {profile}", self.channel));
        }
        if self.rtsp {
            ui.label(format!("Porta RTSP {}", self.port));
        }
        if let Some(s) = &self.stream {
            ui.label(self.metrics());
            if self.texture.is_some() {
                ui.label(format!(
                    "Última imagem há {:.1} s",
                    s.seen.elapsed().as_secs_f32()
                ));
            }
        } else if !self.last_metrics.is_empty() {
            ui.label(format!("Última leitura · {}", self.last_metrics));
        }
        if !self.notice.is_empty() {
            ui.separator();
            ui.add(
                egui::Label::new(self.notice.as_str())
                    .wrap()
                    .selectable(true),
            );
            if ui.button("Copiar mensagem").clicked() {
                ui.ctx().copy_text(self.notice.clone());
            }
        }
    }
    fn stop(&mut self) {
        if self.texture.is_some() {
            self.last_metrics = self.measurements();
        }
        self.stream = None;
        self.texture = None;
        self.password.clear();
    }
    fn poll(&mut self, ctx: &egui::Context) -> Result<bool, String> {
        let Some(s) = &mut self.stream else {
            return Ok(false);
        };
        let latest = s.slot.lock().unwrap().take();
        if let Some(result) = latest {
            let image = result.map_err(|e| {
                s.signals
                    .lock()
                    .unwrap()
                    .fault
                    .map(str::to_owned)
                    .unwrap_or(e)
            })?;
            self.stats.frame();
            s.seen = Instant::now();
            if let Some(tex) = &mut self.texture {
                tex.set(image, egui::TextureOptions::LINEAR);
            } else {
                self.texture =
                    Some(ctx.load_texture("camera", image, egui::TextureOptions::LINEAR));
                return Ok(true);
            }
        } else if self.texture.is_some() && s.seen.elapsed() > Duration::from_secs(4) {
            return Err("Transmissão interrompida. Nenhum quadro novo em 4 segundos.".into());
        } else if s.seen.elapsed() > Duration::from_secs(if self.rtsp { 20 } else { 12 }) {
            return Err(s
                .signals
                .lock()
                .unwrap()
                .fault
                .unwrap_or("Sem imagens. Confira o acesso, o canal e o perfil de vídeo.")
                .into());
        }
        Ok(false)
    }
}

impl Device {
    pub(super) fn has_video(&self) -> bool {
        let kind = self.detail("kind").trim().to_ascii_uppercase();
        let model = self.model.trim().to_ascii_uppercase();
        // Switches Smart TS can advertise a placeholder local input.
        if kind == "TS"
            || kind.contains("SWITCH")
            || model.contains("SWITCH")
            || model
                .strip_prefix("SMART S")
                .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
            || matches!(self.source.as_str(), "Cache ARP" | "Resposta ICMP")
        {
            return false;
        }
        let inputs = [self.detail("videoInputs"), self.detail("remoteVideoInputs")];
        inputs
            .iter()
            .any(|n| matches!(n.parse::<u16>(), Ok(1..=4096)))
            || (inputs.iter().all(|n| n.is_empty()) && self.detail("onvifVideo") == "yes")
    }
}

#[test]
fn channel_visibility() {
    let mut d:Device=serde_json::from_value(serde_json::json!({"ip":"192.0.2.10","mac":"","source":"SDK","info":{},"onvif":"","web":"http://192.0.2.10","outside":false,"model":""})).unwrap();
    for (kind, model, local, remote, expected) in [
        ("TS", "SMART S2110G-HPA", "1", "0", false),
        ("TS", "", "1", "0", false),
        ("", "SMART S2120G-PA 135W", "1", "0", false),
        ("SWITCH", "X", "1", "0", false),
        ("IPC", "VIP", "1", "0", true),
        ("NVR", "X", "0", "32", true),
        ("VMS", "X", "0", "0", false),
        ("", "X", "65535", "", false),
        ("", "X", "", "", false),
    ] {
        d.model = model.into();
        for (key, value) in [
            ("kind", kind),
            ("videoInputs", local),
            ("remoteVideoInputs", remote),
        ] {
            d.info.insert(key.into(), value.into());
        }
        assert_eq!(d.has_video(), expected, "{kind} {model}");
        assert_eq!(mosaic::eligible(&d), expected);
    }
    d.source = "ONVIF".into();
    d.info.insert("onvifVideo".into(), "yes".into());
    assert!(d.has_video());
    d.info.insert("videoInputs".into(), "0".into());
    assert!(!d.has_video());
    d.source = "Cache ARP".into();
    d.info.insert("videoInputs".into(), "1".into());
    assert!(!d.has_video());
}

pub(super) const PLAY_WIDTH: f32 = 34.;
pub(super) fn play_button(ui: &mut egui::Ui, d: &Device) -> bool {
    if !d.has_video() {
        return false;
    }
    let enabled = !d.blocked() && d.detail("initialization") != "new" && !d.web.is_empty();
    let resp = ui.add_enabled(
        enabled,
        egui::Button::new("").min_size(egui::vec2(PLAY_WIDTH, 30.)),
    );
    let c = resp.rect.center();
    let color = if enabled { DARK_GREEN } else { SLATE };
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-4., -7.),
            c + egui::vec2(7., 0.),
            c + egui::vec2(-4., 7.),
        ],
        color,
        egui::Stroke::NONE,
    ));
    resp.on_hover_text(if enabled {
        "Visualizar vídeo"
    } else {
        "Verifique a inicialização e possíveis conflitos"
    })
    .clicked()
}

impl App {
    pub(super) fn open_preview(&mut self, index: usize) {
        let d = &self.devices[index];
        if self.preview.is_none()
            && self.mosaic.is_none()
            && self.busy.is_empty()
            && d.has_video()
            && !d.blocked()
            && d.detail("initialization") != "new"
            && !d.web.is_empty()
        {
            self.preview = Some(self.camera_preview(d, false));
        }
    }

    pub(super) fn preview_ui(&mut self, ctx: &egui::Context) {
        let link = self.connection();
        let path = self.profiles.video_path();
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        let escape = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
        let mut close = escape && !p.preferences_open && !ctx.memory(|m| m.any_popup_open());
        let mut stop = false;
        match p.poll(ctx) {
            Ok(true) => self.activity.record_for(
                "video",
                p.device.ip.clone(),
                "Imagem recebida",
                &p.device.mac,
                p.device.detail("serial"),
            ),
            Err(e) => {
                p.stop();
                p.notice = e;
                self.activity.record_for(
                    "video",
                    p.device.ip.clone(),
                    "Falha",
                    &p.device.mac,
                    p.device.detail("serial"),
                );
            }
            _ => {}
        }
        if p.details_open {
            egui::Modal::new(egui::Id::new("video-details")).show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 64.).clamp(250., 480.));
                ui.heading("Detalhes do vídeo");
                egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 150.).max(100.))
                    .show(ui, |ui| p.diagnostics(ui));
                if ui.button("Voltar").clicked() || escape {
                    p.details_open = false;
                }
            });
            return;
        }
        egui::Modal::new(egui::Id::new("video-player")).show(ctx,|ui|{
            let area=ctx.screen_rect();
            let width=(area.width()-66.).min(if p.stream.is_some(){1400.}else{460.}).max(260.);
            ui.set_width(width);
            ui.horizontal_wrapped(|ui|{
                ui.heading(if p.small{"Vídeo · Mosaico"}else{"Vídeo"});ui.strong(&p.device.ip);ui.add(egui::Label::new(RichText::new(&p.device.model).color(SLATE)).truncate()).on_hover_text(&p.device.model);
            });
            ui.separator();
            if !p.small && p.stream.is_none() {
                ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(self.busy.is_empty(),egui::Button::new("Configurar vídeo")).clicked(){
                    self.encoder=Some(encoder::Editor::new(vec![p.device.clone()]));
                }
                if ui.add_enabled(self.busy.is_empty(),egui::Button::new("Verificar vídeo e cartão")).clicked(){
                self.health=Some(health::Check::new(p.device.clone()));
                }
                });
            }
            if p.stream.is_some(){
                let size=egui::vec2(width,(width*0.62).min(area.height()-185.).max(120.));
                let (rect,_)=ui.allocate_exact_size(size,egui::Sense::hover());
                ui.painter().rect_filled(rect,5,INK);
                if let Some(tex)=&p.texture{
                    let original=tex.size_vec2();
                    let scaled=original*(size.x/original.x).min(size.y/original.y);
                    ui.painter().image(tex.id(),egui::Rect::from_center_size(rect.center(),scaled),egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
                }else{
                    ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,"Conectando à câmera…",egui::FontId::proportional(17.),Color32::WHITE);
                }
                ui.horizontal_wrapped(|ui|{
                    if ui.button("Detalhes").clicked(){p.details_open=true;}
                    if ui.button("Parar").clicked(){stop=true;}
                    if ui.button("Fechar").clicked(){close=true;}
                    let text=if p.rtsp && p.custom{"RTSP · Caminho personalizado".to_owned()}else{
                        format!("Canal {} · {}",p.channel,if p.rtsp{if p.profile==1{"RTSP extra"}else{"RTSP principal"}}else if p.profile==2{"Fotos · 1 s"}else if p.profile==1{"MJPEG extra"}else{"MJPEG principal"})
                    };
                    caption(ui,&text);
                    caption(ui,&p.metrics());
                });
                ctx.request_repaint_after(Duration::from_millis(250));
            }else{
                let compact=area.height()<540.;
                let mut submit=false;
                egui::ScrollArea::vertical().max_height((area.height()-if p.notice.is_empty(){192.}else{230.}).max(140.)).show(ui,|ui|{
                    if compact {ui.spacing_mut().item_spacing.y=4.;}
                    ui.horizontal_wrapped(|ui|{
                        if ui.selectable_value(&mut p.rtsp,false,"Painel web · CGI").changed(){p.notice.clear();}
                        if ui.selectable_value(&mut p.rtsp,true,"RTSP · H.264 / H.265").changed(){p.profile=p.profile.min(1);p.notice.clear();}
                        // egui 0.31 runs the closure while open, but only returns its value on dismissal.
                        p.preferences_open=false;
                        let _menu=ui.menu_button("Preferências",|ui|{
                            p.preferences_open=true;
                            ui.set_max_width(260.);
                            if path.is_some(){p.settings_ui(ui,path.as_deref());}else{caption(ui,"Pasta local indisponível.");}
                        });
                        #[cfg(test)]
                        ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("video-menu-center"),_menu.response.rect.center()));
                    });
                    if p.rtsp{
                        ui.horizontal_wrapped(|ui|{
                            caption(ui,"Porta RTSP");ui.add(egui::DragValue::new(&mut p.port).range(1..=65535));
                            ui.checkbox(&mut p.custom,"Caminho personalizado");
                        });
                        if p.custom{
                            ui.add(egui::TextEdit::singleline(&mut p.path).desired_width(f32::INFINITY).char_limit(512).hint_text("/stream1"));
                            caption(ui,"Somente o caminho, sem IP ou senha.");
                        }
                    }
                    if !p.rtsp || !p.custom{
                    ui.horizontal_wrapped(|ui|{
                        ui.label("Canal");ui.add(egui::DragValue::new(&mut p.channel).range(1..=256));
                        ui.selectable_value(&mut p.profile,1,if p.rtsp{"Extra"}else{"MJPEG extra"});
                        ui.selectable_value(&mut p.profile,0,"Principal");
                        if !p.rtsp{ui.selectable_value(&mut p.profile,2,"Fotos · 1 s");}
                    });
                    }
                    if p.rtsp{
                        rtsp::preparation_ui(ui);
                        if let Err(reason)=rtsp::path(p){ui.colored_label(NEW_DEVICE,reason);}
                        caption(ui,"RTSP sem criptografia e sem áudio. Use uma rede confiável.");
                    }else{caption(ui,"Use o perfil configurado como MJPEG ou escolha Fotos para atualizações periódicas.");}

                    self.vault.fill(ui,true,Some(&p.device),&mut p.user,&mut p.password,&mut p.notice);
                    ui.columns(2,|cols|{
                        caption(&mut cols[0],if p.rtsp{"Usuário de vídeo"}else{"Usuário do painel web"});
                        let user=cols[0].add(egui::TextEdit::singleline(&mut p.user).desired_width(f32::INFINITY));
                        if user.gained_focus(){user.scroll_to_me(None);}
                        caption(&mut cols[1],"Senha");
                        let password=cols[1].add(egui::TextEdit::singleline(&mut p.password).password(true).desired_width(f32::INFINITY));
                        if password.gained_focus(){password.scroll_to_me(None);}
                        if cols[1].input(|i|i.key_pressed(egui::Key::Enter)){
                            if user.lost_focus(){password.request_focus();}
                            else if password.lost_focus(){submit=true;}
                        }
                    });

                });
                if !p.notice.is_empty(){ui.horizontal(|ui|{
                    if ui.button("Detalhes").clicked(){p.details_open=true;}
                    ui.add(egui::Label::new(&p.notice).truncate());
                });}
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(),36.),egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    ui.spacing_mut().button_padding=egui::vec2(13.,8.);
                    let valid=link.usable()&&!p.user.trim().is_empty()&&!p.password.is_empty() && (!p.rtsp || (rtsp::path(p).is_ok() && rtsp::ready()));
                    if primary(ui,"Iniciar visualização",valid) || (submit && valid){
                        p.last_metrics.clear();p.stats.begin();let stream=if p.rtsp{rtsp::start(p,&link,ctx.clone())}else{
                        let req=json!({"op":"video","adapter":link.id,"local":link.ip,"url":p.device.web,"mode":"web","previous":p.device.ip,"user":p.user.trim(),"password":p.password,"channel":p.channel,"stream":p.profile});
                        Stream::start(req,ctx.clone(),p.small)};
                        p.password.clear();
                        match stream{
                            Ok(s)=>{p.waiting=false;p.stream=Some(s);p.notice.clear();}
                            Err(e)=>{p.notice=e;self.activity.record_for("video",p.device.ip.clone(),"Falha",&p.device.mac,p.device.detail("serial"));}
                        }
                    }
                    if ui.button("Cancelar").clicked(){close=true;}
                });
            }
        });
        if p.small && p.stream.is_some() && !close {
            if let Some(m) = &mut self.mosaic {
                if let Some(i) = m.editing.take() {
                    m.tiles[i] = self.preview.take();
                    return;
                }
            }
        }
        if stop || close {
            if p.stream.is_some() {
                self.activity.record_for(
                    "video",
                    p.device.ip.clone(),
                    "Encerrada",
                    &p.device.mac,
                    p.device.detail("serial"),
                );
            }
            p.stop();
        }
        if close {
            if let Some(m) = &mut self.mosaic {
                if let Some(i) = m.editing.take() {
                    if p.waiting {
                        p.user.clear();
                        m.tiles[i] = self.preview.take();
                    }
                }
            }
            self.preview = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mosaic_jpeg_limit_and_private_error() {
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg)
            .encode(
                &[30, 80, 50].repeat(800 * 450),
                800,
                450,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        assert_eq!(decode_sized(&jpg, true).unwrap().size, [640, 360]);
        assert_eq!(decode_frame(&jpg).unwrap().size, [800, 450]);
        let err = receive(
            Cursor::new(b"{\"error\":\"rtsp://demo:private@localhost\"}\n"),
            false,
            |_| panic!(),
        )
        .unwrap_err();
        assert!(!err.contains("private"));
    }
    #[test]
    fn multipart_and_snapshot() {
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg)
            .encode(
                &[0, 168, 75].repeat(12),
                4,
                3,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        let mut bytes = b"--frame\r\nContent-Type: image/jpeg\r\n\r\n".to_vec();
        bytes.extend(&jpg);
        bytes.extend(b"\r\n--frame\r\n\r\n");
        bytes.extend(&jpg);
        let mut parser = JpegStream::default();
        let mut seen = 0;
        for chunk in bytes.chunks(1) {
            parser
                .push(chunk, |jpeg| {
                    assert_eq!(jpeg, jpg);
                    seen += 1;
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(seen, 2);
        let mut wire = Vec::new();
        for chunk in jpg.chunks(17) {
            wire.push(b'@');
            wire.extend((chunk.len() as u32).to_le_bytes());
            wire.extend(chunk);
        }
        wire.extend(b"{\"ok\":false,\"error\":\"fim\"}\n");
        let mut decoded = None;
        let err = receive(Cursor::new(wire), false, |img| decoded = Some(img)).unwrap_err();
        assert_eq!(err, "A transmissão foi interrompida.");
        assert_eq!(decoded.unwrap().size, [4, 3]);
    }
    #[test]
    fn invalid_frames_and_embedded_thumbnail() {
        let mut parser = JpegStream::default();
        let input = [255, 216, 255, 225, 0, 6, 255, 216, 255, 217, 1, 2, 255, 217];
        let mut seen = 0;
        parser
            .push(&input, |frame| {
                assert_eq!(frame, &input);
                seen += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(seen, 1);
        assert!(decode_frame(&[255, 216, 255, 217]).is_err());
        parser.received = LIMIT;
        assert!(parser.push(&[1], |_| Ok(())).is_err());
        assert!(receive(Cursor::new([b'@', 1, 0, 1, 0]), false, |_| panic!()).is_err());
        assert!(receive(Cursor::new([b'@', 5, 0, 0, 0, 1]), false, |_| panic!()).is_err());
    }
    #[test]
    fn preview_requires_eligible_selection() {
        let mut app = App::with_bridge(Bridge {
            tx: std::sync::mpsc::channel().0,
            rx: std::sync::mpsc::channel().1,
        });
        app.devices.push(Device {
            ip: "10.0.0.9".into(),
            web: "http://10.0.0.9".into(),
            mac: String::new(),
            onvif: String::new(),
            model: "IPC".into(),
            source: "SDK".into(),
            info: [("videoInputs".into(), "1".into())].into(),
            outside: false,
        });
        for (key, value) in [("initialization", "new"), ("conflict", "true")] {
            app.devices[0].info.insert(key.into(), value.into());
            app.open_preview(0);
            assert!(app.preview.is_none());
            app.devices[0].info.remove(key);
        }
        app.open_preview(0);
        assert!(app.preview.as_ref().unwrap().stream.is_none());
        let ctx = egui::Context::default();
        for (w, rtsp_mode, custom) in [
            (525., false, false),
            (1150., false, false),
            (525., true, true),
            (1150., true, false),
        ] {
            let preview = app.preview.as_mut().unwrap();
            preview.rtsp = rtsp_mode;
            preview.custom = custom;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, 430.),
                    )),
                    ..Default::default()
                },
                |ctx| app.preview_ui(ctx),
            );
            assert!(!out.shapes.is_empty());
        }
        let p = app.preview.as_mut().unwrap();
        p.rtsp = false;
        p.password = "sample".into();
        let ctx = egui::Context::default();
        navigation::style(&ctx);
        let frame = |app: &mut App, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(525., 430.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.preview_ui(ctx),
            );
        };
        for _ in 0..6 {
            frame(&mut app, vec![]);
        }
        let pos = ctx.data(|d| {
            d.get_temp::<egui::Pos2>(egui::Id::new("video-menu-center"))
                .unwrap()
        });
        frame(&mut app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        frame(&mut app, vec![]);
        assert!(app.preview.as_ref().unwrap().preferences_open);
        let key = |repeat| egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers: Default::default(),
            }],
            ..Default::default()
        };
        let _ = ctx.run(key(false), |ctx| app.preview_ui(ctx));
        assert_eq!(app.preview.as_ref().unwrap().password, "sample");
        assert!(!app.preview.as_ref().unwrap().preferences_open);
        let _ = ctx.run(key(true), |ctx| app.preview_ui(ctx));
        assert!(app.preview.is_some());
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ctx| app.preview_ui(ctx),
        );
        let _ = ctx.run(key(false), |ctx| app.preview_ui(ctx));
        assert!(app.preview.is_none());
        app.open_preview(0);
        app.clear_link();
        assert!(app.preview.is_none());
    }
}
