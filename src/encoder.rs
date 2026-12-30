use super::*;
use std::collections::{BTreeSet, VecDeque};

#[derive(Default, Clone, PartialEq)]
struct Draft {
    codec: String,
    size: String,
    fps: u32,
    rate: u32,
}
fn number(v: &Value) -> u32 {
    v.as_u64().and_then(|x| x.try_into().ok()).unwrap_or(0)
}
fn items<'a>(p: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    p[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}
impl Draft {
    fn propose(&self, p: &Value) -> Result<Value, &'static str> {
        let mut v = p["current"].clone();
        if !v.is_object() {
            return Err("Sem leitura");
        }
        for (key, list, val, msg) in [
            ("codec", "codecs", &self.codec, "Codec incompatível"),
            ("size", "sizes", &self.size, "Resolução incompatível"),
        ] {
            if !val.is_empty() && v[key] != val.as_str() {
                if !items(p, list).any(|x| x == val) {
                    return Err(msg);
                }
                v[key] = json!(val);
            }
        }
        if self.fps > 0 && v["fps"].as_f64() != Some(self.fps as f64) {
            if self.fps > number(&p["maxFps"]) {
                return Err("FPS fora do limite");
            }
            v["fps"] = json!(self.fps);
        }
        if self.rate > 0 && number(&v["rate"]) != self.rate {
            let min = number(&p["minRate"]);
            if min == 0 || !(min..=number(&p["maxRate"])).contains(&self.rate) {
                return Err("Bitrate fora do limite");
            }
            v["rate"] = json!(self.rate);
        }
        if v == p["current"] {
            return Err("Sem alterações");
        }
        Ok(v)
    }
}
fn summary(v: &Value) -> String {
    format!(
        "{} · {} · {} FPS · {} kbps",
        v["codec"].as_str().unwrap_or("—"),
        v["size"].as_str().unwrap_or("—"),
        v["fps"],
        v["rate"]
    )
}
struct Row {
    d: Device,
    p: Value,
    approved: bool,
    status: String,
    confirmed: bool,
}
impl Row {
    fn eligible(&self) -> bool {
        !self.d.blocked()
            && self.d.detail("initialization") != "new"
            && !self.d.detail("serial").trim().is_empty()
            && batch::valid_url(&self.d, &self.d.web)
    }
}
#[derive(PartialEq, Copy, Clone)]
enum Stage {
    Login,
    Review,
    Confirm,
    Done,
}
pub(super) struct Editor {
    rows: Vec<Row>,
    stage: Stage,
    stream: u8,
    user: String,
    password: String,
    notice: String,
    draft: Draft,
    link: Link,
    queue: VecDeque<usize>,
    active: Option<usize>,
    writing: bool,
}
impl Editor {
    pub(super) fn new(devices: Vec<Device>) -> Self {
        Self {
            rows: devices
                .into_iter()
                .map(|d| Row {
                    d,
                    p: Value::Null,
                    approved: false,
                    status: String::new(),
                    confirmed: false,
                })
                .collect(),
            stage: Stage::Login,
            stream: 0,
            user: String::new(),
            password: String::new(),
            notice: String::new(),
            draft: Draft::default(),
            link: Link::default(),
            queue: VecDeque::new(),
            active: None,
            writing: false,
        }
    }
    fn flow(&self) -> &'static str {
        if self.stream == 0 {
            "Principal"
        } else {
            "Extra 1"
        }
    }
    fn begin(&mut self, write: bool) {
        self.writing = write;
        self.stage = if write { Stage::Done } else { Stage::Review };
        self.queue.clear();
        for (i, r) in self.rows.iter_mut().enumerate() {
            if !r.eligible() {
                r.status = "Confira série, endereço web, inicialização ou conflito de IP.".into();
            } else if !write || (r.approved && self.draft.propose(&r.p).is_ok()) {
                r.status = "Na fila".into();
                self.queue.push_back(i);
            } else if !r.p.is_null() {
                r.status = "Ignorada · sem aprovação ou alteração compatível".into();
            }
        }
    }
    fn stop(&mut self) {
        for i in self.queue.drain(..) {
            self.rows[i].status = "Cancelada antes do envio".into();
        }
    }
    fn next(&mut self) -> Option<Value> {
        let i = self.queue.pop_front()?;
        let r = &mut self.rows[i];
        let d = &r.d;
        let mut q = json!({"op":"encoder_review","adapter":self.link.id,"local":self.link.ip,"mode":"web","url":d.web,"previous":d.ip,"serial":d.detail("serial"),"user":self.user.trim(),"password":self.password,"stream":self.stream});
        if self.writing {
            q["op"] = json!("encoder_apply");
            q["encoderBefore"] = r.p["current"].clone();
            q["encoderNext"] = self.draft.propose(&r.p).ok()?;
        }
        self.active = Some(i);
        r.status = if self.writing {
            "Aplicando e conferindo…"
        } else {
            "Consultando… "
        }
        .into();
        Some(q)
    }
    fn controls(&mut self, ui: &mut egui::Ui) {
        let old = self.draft.clone();
        ui.horizontal_wrapped(|ui| {
            for (key, title, field) in [
                ("codecs", "Codec", &mut self.draft.codec),
                ("sizes", "Resolução", &mut self.draft.size),
            ] {
                let options = self
                    .rows
                    .iter()
                    .flat_map(|r| items(&r.p, key))
                    .collect::<BTreeSet<_>>();
                ui.vertical(|ui| {
                    caption(ui, title);
                    egui::ComboBox::from_id_salt(key)
                        .width(128.)
                        .selected_text(if field.is_empty() {
                            "Manter"
                        } else {
                            field.as_str()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(field, String::new(), "Manter");
                            for v in options {
                                ui.selectable_value(field, v.to_owned(), v);
                            }
                        });
                });
            }
            for (label, value, initial) in [
                ("FPS", &mut self.draft.fps, 25),
                ("Bitrate (kbps)", &mut self.draft.rate, 2048),
            ] {
                ui.vertical(|ui| {
                    let mut enabled = *value != 0;
                    if ui.checkbox(&mut enabled, label).changed() {
                        *value = if enabled { initial } else { 0 };
                    }
                    if enabled {
                        ui.add(egui::DragValue::new(value).range(1..=i32::MAX as u32));
                    } else {
                        caption(ui, "Manter");
                    }
                });
            }
        });
        if old != self.draft {
            for r in &mut self.rows {
                r.approved = false;
            }
        }
    }
}
impl App {
    fn encoder_send(&mut self, mut e: Editor) {
        if let Some(q) = e.next() {
            if self.bridge.tx.send(q).is_ok() {
                self.busy = "encoder".into();
                self.encoder = Some(e);
                return;
            }
            if let Some(i) = e.active.take() {
                e.rows[i].status = "Componente indisponível".into();
            }
            e.stop();
        }
        self.busy.clear();
        if e.writing || e.rows.iter().all(|r| r.p.is_null()) {
            e.password.clear();
        }
        self.encoder = Some(e);
    }
    pub(super) fn encoder_reply(&mut self, reply: Reply) {
        let Some(mut e) = self.encoder.take() else {
            return;
        };
        let Some(i) = e.active.take() else {
            self.encoder = Some(e);
            return;
        };
        let flow = e.flow();
        let r = &mut e.rows[i];
        let d = &r.d;
        let mut ok = false;
        r.status = match reply.result {
            Ok(v)
                if v["ip"] == d.ip
                    && v["serial"] == d.detail("serial")
                    && v["stream"] == e.stream
                    && v["profile"]["current"].is_object() =>
            {
                if !e.writing {
                    r.p = v["profile"].clone();
                    ok = true;
                    "Leitura concluída".into()
                } else {
                    ok = v["confirmed"] == true
                        && e.draft
                            .propose(&r.p)
                            .is_ok_and(|expected| expected == v["profile"]["current"]);
                    r.confirmed = ok;
                    format!(
                        "{} · {}",
                        if ok {
                            "Alteração confirmada"
                        } else {
                            "Divergência na releitura"
                        },
                        summary(&v["profile"]["current"])
                    )
                }
            }
            Err(err) if err.before_send || !e.writing => {
                if err.message.contains("recusado") {
                    "Acesso recusado. Confira as credenciais.".into()
                } else if err.message.contains("mudou desde") {
                    "Configuração mudou. Consulte novamente.".into()
                } else if err.message.contains("desativado") {
                    "Fluxo indisponível ou desativado.".into()
                } else {
                    "Sem alteração enviada. Confira série, acesso e suporte CGI.".into()
                }
            }
            _ => "Sem confirmação. Consulte o fluxo antes de repetir.".into(),
        };
        let mut log = format!("{flow} · {}", r.status);
        if e.writing {
            if let Ok(next) = e.draft.propose(&r.p) {
                log = format!(
                    "{flow} · {} → {} · {}",
                    summary(&r.p["current"]),
                    summary(&next),
                    r.status
                );
            }
        }
        self.activity.record_classified(
            &reply.op,
            d.ip.clone(),
            &log,
            &d.mac,
            d.detail("serial"),
            !ok,
        );
        self.encoder_send(e);
    }

    pub(super) fn encoder_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.encoder.take() else {
            return;
        };
        let mut start = false;
        let mut close = false;
        let running = e.active.is_some();
        let n = e.rows.len();
        let link = self.connection();
        egui::Modal::new(egui::Id::new("encoder")).show(ctx,|ui|{
 ui.set_width((ctx.screen_rect().width()- 60.).clamp(260.,if e.stage==Stage::Login{490.}else{730.}));
 ui.heading(match e.stage{Stage::Login=>"Configurar vídeo",Stage::Review=>"Ajustes de vídeo",Stage::Confirm=>"Confirmar alterações",Stage::Done=>"Resultado da configuração"});
 caption(ui,&format!("Canal 1 · {} · {} dispositivo(s) · CGI",e.flow(),n));
 ui.separator();
 egui::ScrollArea::vertical().id_salt(e.stage as usize).max_height((ctx.screen_rect().height()-190.).max(100.)).show(ui,|ui|{
 if e.stage==Stage::Login{
 ui.horizontal_wrapped(|ui|{ui.selectable_value(&mut e.stream,0,"Principal");ui.selectable_value(&mut e.stream,1,"Extra 1");});
 if !link.usable(){ui.label("Escolha uma interface conectada em Descoberta.");}
 if n>1{caption(ui,"A mesma conta web será usada nos dispositivos elegíveis abaixo, inclusive os marcados fora do filtro.");}
 self.vault.fill(ui,true,if n==1{Some(&e.rows[0].d)}else{None},&mut e.user,&mut e.password,&mut e.notice);
 caption(ui,"Usuário do painel web");
 ui.add(egui::TextEdit::singleline(&mut e.user).desired_width(f32::INFINITY));
 caption(ui,"Senha");
 ui.add(egui::TextEdit::singleline(&mut e.password).password(true).desired_width(f32::INFINITY));
 if !e.notice.is_empty(){ui.label(&e.notice);}
 }else if !running && e.stage==Stage::Review && e.rows.iter().any(|r|!r.p.is_null()){
 caption(ui,"Escolha o que mudar e marque cada câmera compatível. Editar os valores limpa as aprovações.");
 e.controls(ui);
 }else if e.stage==Stage::Confirm{
 ui.colored_label(NEW_DEVICE,"A transmissão e a gravação podem ser interrompidas brevemente. Confira os valores antes de aplicar.");
 }else if e.stage==Stage::Done && !running{
 let count=e.rows.iter().filter(|r|r.confirmed).count();
 let total=e.rows.iter().filter(|r|r.approved).count();
 ui.strong(format!("{count} de {total} alterações confirmadas"));
 }
 for r in &mut e.rows{
 if e.stage==Stage::Confirm&&!r.approved{continue;}
 ui.separator();
 let proposal=e.draft.propose(&r.p);
 ui.horizontal_wrapped(|ui|{
 if !running&&e.stage==Stage::Review && proposal.is_ok(){ui.checkbox(&mut r.approved,"Aplicar");}
 ui.strong(&r.d.ip);ui.label(&r.d.model);caption(ui,r.d.detail("serial"));
 });
 if e.stage==Stage::Login{
 if !r.eligible(){ui.colored_label(NEW_DEVICE,"Indisponível · confira a série, o painel e os conflitos de IP.");}
 continue;}
 if !r.p.is_null(){
 ui.label(format!("Antes · {} · {}",summary(&r.p["current"]),r.p["control"].as_str().unwrap_or("")));
 if e.stage==Stage::Review&&!running{
 let p=&r.p;
 let fps=number(&p["maxFps"]);let rate=number(&p["minRate"]);
 let f=if fps>0{format!("Até {fps} FPS")}else{"FPS sem limite informado".into()};
 let b=if rate>0{format!("{rate}–{} kbps",p["maxRate"])}else{"Bitrate sem limite informado".into()};
 caption(ui,&format!("{f} · {b}"));
 }
 if !running && (e.stage!=Stage::Done||r.approved){
 match proposal{Ok(v)=>{ui.colored_label(DARK_GREEN,format!("Proposta · {}",summary(&v)));},Err(msg)=>caption(ui,msg)}
 }
 }
 if running||r.p.is_null()||e.stage==Stage::Done{ui.colored_label(if r.confirmed{DARK_GREEN}else{SLATE},&r.status);}
 }
 });
 ui.separator();
 ui.horizontal_wrapped(|ui|{
 if let Some(i)=e.active{
 ui.spinner();ui.label(format!("{} · {} na fila",e.rows[i].d.ip,e.queue.len()));
 if !e.queue.is_empty()&&ui.button("Parar após esta câmera").clicked(){e.stop();}
 return;
 }
 let count=e.rows.iter().filter(|r|r.approved).count();
 match e.stage{
 Stage::Login=>{
 if primary(ui,"Consultar parâmetros",self.busy.is_empty()&&link.usable()&&!e.user.trim().is_empty()&&!e.password.is_empty()&&e.rows.iter().any(Row::eligible)){
 e.link=link;e.begin(false);start=true;
 }}
 Stage::Review=>{
 if primary(ui,&format!("Revisar ({count})"),count>0){e.stage=Stage::Confirm;}
 if ui.button("Voltar").clicked(){let stream=e.stream;e=Editor::new(e.rows.iter().map(|r|r.d.clone()).collect());e.stream=stream;}
 }
 Stage::Confirm=>{
 if primary(ui,&format!("Aplicar em {count}"),count>0&&self.busy.is_empty()&&link==e.link){e.begin(true);start=true;}
 if ui.button("Editar").clicked(){e.stage=Stage::Review;}
 }
 Stage::Done=>{}
 }
 close=ui.button("Fechar").clicked();
 });
 });
        if start {
            self.encoder_send(e);
        } else if !close {
            self.encoder = Some(e);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn profile() -> Value {
        json!({"current":{"codec":"MJPG","size":"704x576","fps":12.5,"rate":512},"codecs":["H.264"],"sizes":["1280x720"],"maxFps":25,"minRate":128,"maxRate":2048})
    }
    #[test]
    fn preserves_unselected_fields() {
        let p = profile();
        let d = Draft {
            rate: 1024,
            ..Default::default()
        };
        let next = d.propose(&p).unwrap();
        assert_eq!(
            next,
            json!({"codec":"MJPG","size":"704x576","fps":12.5,"rate":1024})
        );
        assert!(Draft::default().propose(&p).is_err());
    }
    #[test]
    fn checks_each_profile() {
        let d = Draft {
            codec: "H.264".into(),
            size: "1280x720".into(),
            fps: 25,
            rate: 2048,
        };
        assert!(d.propose(&profile()).is_ok());
        for key in ["codecs", "sizes", "maxFps", "minRate", "maxRate"] {
            let mut p = profile();
            p[key] = Value::Null;
            assert!(d.propose(&p).is_err());
        }
    }
    #[test]
    fn only_approved_compatible_rows_are_queued() {
        let camera = |i| {
            serde_json::from_value(json!({"ip":format!("192.0.2.{i}"),"mac":"","model":"Example","source":"SDK","onvif":"","web":format!("http://192.0.2.{i}/"),"outside":false,"info":{"serial":format!("ABC{i}")}})).unwrap()
        };
        let mut e = Editor::new((1..=4).map(camera).collect());
        for r in &mut e.rows {
            r.p = profile();
            r.approved = true;
        }
        e.rows[0].approved = false;
        e.rows[1].p["maxFps"] = json!(10);
        e.stream = 1;
        e.draft.fps = 20;
        e.begin(true);
        assert_eq!(e.queue.len(), 2);
        let q = e.next().unwrap();
        assert_eq!(q["previous"], "192.0.2.3");
        assert_eq!(q["stream"], 1);
        assert_eq!(q["encoderNext"]["fps"], 20);
        e.stop();
        assert!(e.next().is_none());
    }
}
