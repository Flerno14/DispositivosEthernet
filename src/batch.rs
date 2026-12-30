use super::*;
use std::collections::HashSet;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Operation {
    #[default]
    Clock,
    Reboot,
}
impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::Clock => "Sincronizar hora",
            Self::Reboot => "Reiniciar câmeras",
        }
    }
    fn warning(self) -> &'static str {
        match self{
        Self::Clock=>"Usa o relógio do PC. Confira o fuso local para CGI. Câmeras com NTP ativo ficam fora do ajuste manual.",
        Self::Reboot=>"Cada câmera ficará temporariamente indisponível. A aceitação do pedido não confirma o retorno do vídeo."
    }
    }
    fn op(self, review: bool) -> &'static str {
        match (self, review) {
            (Self::Clock, true) => "clock_review",
            (Self::Reboot, true) => "maintenance_identity",
            (Self::Clock, false) => "sync_clock",
            (Self::Reboot, false) => "reboot",
        }
    }
}
#[derive(PartialEq, Clone, Copy, Default)]
enum Stage {
    #[default]
    Select,
    Review,
    Confirm,
    Running,
    Paused,
    Finished,
}
#[derive(PartialEq, Clone, Copy, Default)]
enum Status {
    #[default]
    Waiting,
    Checked,
    Approved,
    Skipped,
    Sent,
    Checking,
    Accepted,
    Unknown,
    Done,
    Failed,
    Stopped,
}
impl Status {
    fn attention(self) -> bool {
        matches!(
            self,
            Self::Failed | Self::Unknown | Self::Accepted | Self::Stopped
        )
    }
    fn label(self) -> &'static str {
        match self {
            Self::Waiting => "A revisar",
            Self::Checked => "Identidade consultada",
            Self::Approved => "Aprovada",
            Self::Skipped => "Ignorada",
            Self::Sent => "Em execução",
            Self::Checking => "Aguardando retorno",
            Self::Accepted => "Pedido aceito",
            Self::Unknown => "Sem confirmação",
            Self::Done => "Concluída",
            Self::Failed => "Falha",
            Self::Stopped => "Cancelada",
        }
    }
}
#[derive(Default)]
struct Item {
    timeline: reports::Timeline,
    onvif: bool,
    legacy_cgi: bool,
    rpc: bool,
    restart_port: u16,
    index: usize,
    status: Status,
    serial: String,
    identity: String,
    note: String,
    when: String,
    reason: &'static str,
    evidence: String,
    user: String,
    password: String,
}
impl Item {
    fn trace(&mut self, event: &'static str) {
        self.timeline.push([activity::now(), event.into()]);
    }
    fn clear_login(&mut self) {
        self.password = String::new();
        self.user.clear();
    }
}
struct ReturnCheck {
    media_pending: bool,
    media: String,
    index: usize,
    since: Instant,
    next: Instant,
    recovery: restart::Recovery,
}
#[derive(Default)]
pub(super) struct Batch {
    journal: Option<reports::Journal>,
    marked: HashSet<usize>,
    items: Vec<Item>,
    stage: Stage,
    operation: Operation,
    cursor: usize,
    active: Option<usize>,
    link: Link,
    stop: bool,
    discard: bool,
    skip_wait: bool,

    checking: Option<ReturnCheck>,
    paused_at: Option<usize>,
    saw_offline: bool,
    pause_clock: bool,
    attention_only: bool,
    marked_only: bool,
}
pub(super) fn valid_url(d: &Device, address: &str) -> bool {
    ["http://", "https://"].iter().any(|s| {
        address.strip_prefix(s).is_some_and(|url| {
            let host = url.split('/').next().unwrap_or("");
            !host.contains('@')
                && host.split(':').next() == Some(d.ip.as_str())
                && d.ip.parse::<std::net::Ipv4Addr>().is_ok()
        })
    })
}
fn blocked(d: &Device) -> Option<&'static str> {
    if d.conflict() {
        Some("Conflito de IP")
    } else if !d.detail("inventory_issue").is_empty() {
        Some("Confira a identidade no inventário")
    } else if d.detail("initialization") == "new" {
        Some("Inicialização pendente")
    } else if matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP") {
        Some("Sem identificação da câmera")
    } else if !valid_url(d, &d.web) && !valid_url(d, &d.onvif) {
        Some("Endereço incompatível")
    } else {
        None
    }
}
impl Batch {
    fn keep_visible(&mut self, rows: &[usize]) {
        let visible: HashSet<_> = rows.iter().copied().collect();
        self.marked.retain(|i| visible.contains(i));
        if self.marked.is_empty() {
            self.marked_only = false;
        }
    }
    fn review_failures(&self, devices: &[Device]) -> Self {
        let marked: HashSet<_> = self
            .items
            .iter()
            .filter(|i| matches!(i.status, Status::Failed | Status::Stopped))
            .filter(|i| {
                devices.get(i.index).is_some_and(|d| {
                    blocked(d).is_none() && !different_serial(&i.serial, d.detail("serial"))
                })
            })
            .map(|i| i.index)
            .collect();
        Self {
            operation: self.operation,
            marked_only: !marked.is_empty(),
            marked,
            ..Default::default()
        }
    }
    pub(super) fn marked_for_monitor(&self, i:usize)->bool {self.marked.contains(&i)}
    pub(super) fn review_position(&self) -> (u8, usize) {
        (self.stage as u8, self.cursor)
    }
    pub(super) fn locked(&self) -> bool {
        matches!(
            self.stage,
            Stage::Review | Stage::Confirm | Stage::Running | Stage::Paused
        )
    }
    pub(super) fn pending(&self) -> bool {
        self.active.is_some()
    }
    fn count(&self, status: Status) -> usize {
        self.items.iter().filter(|i| i.status == status).count()
    }
    fn rows(&self, devices: &[Device]) -> Vec<reports::Row> {
        self.items
            .iter()
            .map(|item| {
                let d = &devices[item.index];
                let fields = [
                    item.when.as_str(),
                    self.operation.label(),
                    d.ip.as_str(),
                    d.mac.as_str(),
                    d.model.as_str(),
                    if item.serial.is_empty() {
                        d.detail("serial")
                    } else {
                        item.serial.as_str()
                    },
                    restart::protocol(
                        item.onvif,
                        self.operation != Operation::Reboot || item.legacy_cgi,
                        item.rpc,
                    ),
                    item.status.label(),
                    if item.evidence.is_empty() {
                        item.reason
                    } else {
                        item.evidence.as_str()
                    },
                    d.detail("alias"),
                    d.detail("client"),
                    d.detail("site"),
                    d.detail("groups"),
                ];
                fields.map(str::to_owned)
            })
            .collect()
    }
    fn checkpoint(
        &mut self,
        devices: &[Device],
        archive: &mut reports::Archive,
        finished: bool,
    ) -> Result<(), String> {
        let rows = self.rows(devices);
        archive.changed();
        reports::Journal::write(
            &mut self.journal,
            archive.root.as_deref(),
            rows,
            self.items.iter().map(|i| i.timeline.clone()).collect(),
            finished,
        )
        .map_err(|_| {
            "Não foi possível salvar o relatório do lote. Confira o armazenamento local."
                .to_string()
        })
    }
    fn monitor(&mut self, index: usize) {
        let now = Instant::now();
        let offline = self.paused_at == Some(index) && self.saw_offline;
        self.stage = Stage::Running;
        self.paused_at = None;
        self.items[index].trace("Verificação do retorno iniciada");
        self.items[index].status = Status::Checking;
        self.checking = Some(ReturnCheck {
            media_pending: false,
            media: String::new(),
            index,
            since: now,
            next: now,
            recovery: restart::Recovery::resumed(offline),
        });
    }
    fn advance(&mut self) {
        self.discard = false;
        if let Some(n) = self.items.iter().position(|i| i.status == Status::Waiting) {
            self.cursor = n;
        } else {
            self.stage = Stage::Confirm;
        }
    }
    fn decide(&mut self, yes: bool) {
        let item = &mut self.items[self.cursor];
        if yes {
            if item.status != Status::Checked || item.serial.is_empty() {
                return;
            }
            item.trace("Aprovada individualmente");
            item.status = Status::Approved;
        } else {
            item.clear_login();
            item.trace("Ignorada na revisão");
            item.status = Status::Skipped;
            item.when = activity::now();
            item.reason = "Ignorada na revisão";
        }
        self.advance();
    }
}
impl App {
    fn prepare_batch(&mut self) {
        if self.batch.stage != Stage::Select
            || !self.connection().usable()
            || !self.busy.is_empty()
            || self.verification.is_some()
        {
            return;
        }
        let order = DeviceList {
            sort: self.list.sort,
            descending: self.list.descending,
            ..Default::default()
        }
        .rows(&self.devices);
        let rows: Vec<Item> = order
            .into_iter()
            .filter(|&i| self.batch.marked.contains(&i) && blocked(&self.devices[i]).is_none())
            .map(|index| Item {
                index,
                ..Default::default()
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        self.batch.link = self.connection();
        self.batch.items = rows;
        self.batch.stage = Stage::Review;
        self.batch.cursor = 0;
        self.error = false;
        self.status = "Confira o endereço, o protocolo e a identidade de cada câmera.".into();
    }
    fn batch_send(&mut self, n: usize, review: bool) -> Result<(), String> {
        let link = self.connection();
        let b = &mut self.batch;
        if !self.busy.is_empty() || b.active.is_some() || link != b.link || !link.usable() {
            return Err("Interface indisponível ou alterada.".into());
        }
        let item = &mut b.items[n];
        let d = &self.devices[item.index];
        if let Some(reason) = blocked(d) {
            return Err(reason.into());
        }
        if item.password.is_empty() || item.user.trim().is_empty() {
            return Err("Informe as credenciais desta câmera.".into());
        }
        if review {
            if b.stage != Stage::Review || b.cursor != n || item.status != Status::Waiting {
                return Err("Revisão inválida.".into());
            }
        } else if b.stage != Stage::Running
            || item.status != Status::Approved
            || item.serial.is_empty()
        {
            return Err("Aprovação individual ausente.".into());
        }
        let op = b.operation.op(review);
        let serial = if review {
            d.detail("serial")
        } else {
            &item.serial
        };
        let url = if item.onvif { &d.onvif } else { &d.web };
        if !valid_url(d, url) {
            return Err("Endereço incompatível com o protocolo selecionado.".into());
        }
        let req = json!({"op":op,"mode":if item.onvif{"onvif"}else{"web"},"adapter":link.id,"local":link.ip,"url":url,"previous":d.ip,"mac":d.mac,"serial":serial,
        "sdkRestart":b.operation==Operation::Reboot && !item.onvif && !item.legacy_cgi && !item.rpc,"restartPort":item.restart_port,"rpcRestart":b.operation==Operation::Reboot && item.rpc && !item.onvif && !item.legacy_cgi,"rebootReview":review && b.operation==Operation::Reboot,"user":item.user.trim(),"password":item.password,"conflicts":self.devices.iter().filter(|d|d.blocked()).map(|d|&d.ip).collect::<Vec<_>>()});
        if !review {
            item.trace("Execução autorizada · preparando envio");
            item.status = Status::Sent;
            item.when = activity::now();
            b.checkpoint(&self.devices, &mut self.activity.archive, false)?;
        }
        self.bridge
            .tx
            .send(req)
            .map_err(|_| "Componente de rede indisponível.")?;
        if !review && (b.operation != Operation::Reboot || b.skip_wait || b.items[n].onvif) {
            b.items[n].clear_login();
        }
        b.active = Some(n);
        self.busy = op.into();
        self.error = false;
        self.status = format!(
            "{} · {} · {} de {}",
            if review {
                "Consultando identidade"
            } else {
                b.operation.label()
            },
            d.ip,
            n + 1,
            b.items.len()
        );
        Ok(())
    }
    fn start_batch(&mut self) {
        let b = &mut self.batch;
        if b.stage != Stage::Confirm
            || b.count(Status::Approved) == 0
            || b.items
                .iter()
                .any(|i| !matches!(i.status, Status::Approved | Status::Skipped))
        {
            return;
        }
        b.stage = Stage::Running;
        b.stop = false;
        b.discard = false;
        self.next_batch();
    }
    fn next_batch(&mut self) {
        if self.batch.stage != Stage::Running
            || self.batch.active.is_some()
            || self.batch.checking.is_some()
        {
            return;
        }
        if !self.batch.stop {
            if let Err(e) = self
                .batch
                .checkpoint(&self.devices, &mut self.activity.archive, false)
            {
                self.error = true;
                self.status = e;
                self.batch.stage = Stage::Paused;
                return;
            }
            if let Some(n) = self
                .batch
                .items
                .iter()
                .position(|i| i.status == Status::Approved)
            {
                match self.batch_send(n, false) {
                    Ok(()) => return,
                    Err(msg) => {
                        let item = &mut self.batch.items[n];
                        item.status = Status::Failed;
                        item.note = msg;
                        item.when = activity::now();
                        item.trace("Falha antes do envio");
                        item.reason = "Comando não enviado";
                    }
                }
            }
        }
        let b = &mut self.batch;
        for item in &mut b.items {
            item.clear_login();
            if item.status == Status::Approved {
                item.status = Status::Stopped;
                item.when = activity::now();
                item.trace("Cancelada antes do envio");
                item.reason = "Cancelada antes do envio";
            }
        }
        b.stage = Stage::Finished;
        self.activity.last_batch = Some(reports::csv(&b.rows(&self.devices)));
        let saved = b.checkpoint(&self.devices, &mut self.activity.archive, true);
        self.error = b.count(Status::Failed) + b.count(Status::Unknown) > 0;
        self.status = format!(
            "{} · {} concluídas · {} aceitas · {} sem confirmação · {} falhas · {} ignoradas · {} canceladas",
            b.operation.label(),
            b.count(Status::Done),
            b.count(Status::Accepted),
            b.count(Status::Unknown),
            b.count(Status::Failed),
            b.count(Status::Skipped),
            b.count(Status::Stopped)
        );
        if let Err(msg) = saved {
            self.error = true;
            self.status.push_str(&format!(" {msg}"));
        }
        self.clear_ports();
        self.maintenance = Default::default();
    }
    pub(super) fn poll_return(&mut self) {
        if !self.busy.is_empty() || self.batch.active.is_some() {
            return;
        }
        let Some(check) = &self.batch.checking else {
            return;
        };
        let n = check.index;
        if self.batch.stop {
            self.end_monitor(false, "Espera encerrada pelo usuário.");
            return;
        }
        if check.since.elapsed() >= Duration::from_secs(restart::LIMIT) {
            self.end_monitor(false, "Retorno do painel não confirmado no prazo.");
            return;
        }
        if Instant::now() < check.next {
            return;
        }
        let d = &self.devices[self.batch.items[n].index];
        let item = &self.batch.items[n];
        let mut req = check.recovery.request(d, &item.serial, item.restart_port);
        req["adapter"] = json!(self.batch.link.id);
        req["local"] = json!(self.batch.link.ip);
        if self.bridge.tx.send(req).is_err() {
            self.end_monitor(false, "Componente indisponível.");
            return;
        }
        self.batch.active = Some(n);
        self.busy = "return_status".into();
    }
    fn end_monitor(&mut self, ok: bool, note: &'static str) {
        let Some(check) = self.batch.checking.take() else {
            return;
        };
        let b = &mut self.batch;
        let item = &mut b.items[check.index];
        item.status = if ok { Status::Done } else { Status::Unknown };
        item.when = activity::now();
        item.trace(note);
        item.reason = note;
        item.clear_login();
        item.note = format!("{note} · {} · {}", check.media, check.recovery.summary());
        item.evidence = item.note.clone();
        let ip = &self.devices[item.index].ip;
        self.activity.record_classified(
            "return_status",
            format!("Lote · {ip}"),
            &format!(
                "{} · {}",
                restart::protocol(item.onvif, item.legacy_cgi, item.rpc),
                item.note
            ),
            &self.devices[item.index].mac,
            &item.serial,
            !ok || check.recovery.repeated(),
        );
        self.status = format!("{ip} · {}", item.note);
        self.error = !ok;
        if !ok && !b.stop {
            b.stage = Stage::Paused;
            b.saw_offline = check.recovery.offline;
            b.paused_at = Some(check.index);
            if let Err(e) = b.checkpoint(&self.devices, &mut self.activity.archive, false) {
                self.status = e;
                self.error = true;
            }
        } else {
            self.next_batch();
        }
    }
    fn return_reply(&mut self, reply: Reply) {
        let check = self.batch.checking.as_mut().unwrap();
        let ip = &self.devices[self.batch.items[check.index].index].ip;
        if check.media_pending {
            let (ok, text) = restart::report_media(reply, ip);
            check.media = text;
            self.end_monitor(
                ok,
                if ok {
                    restart::MEDIA_OK
                } else {
                    restart::MEDIA_PENDING
                },
            );
            return;
        }
        if check.since.elapsed().as_secs() >= restart::LIMIT {
            self.end_monitor(false, "Retorno não confirmado em 10 min.");
            return;
        }
        let Some(data) = reply
            .result
            .ok()
            .filter(|v| reply.op == "return_status" && v["ip"] == *ip)
        else {
            self.end_monitor(false, "Consulta interrompida. Confira a interface.");
            return;
        };
        let repeated = check.recovery.repeated();
        let result = check.recovery.observe(&data, Instant::now());
        if !repeated && check.recovery.repeated() {
            self.batch.items[check.index]
                .trace("Quedas repetidas. Possível reinicialização anormal");
        }
        match result {
            Err(e) => self.end_monitor(false, e),
            Ok(true) => {
                let n = check.index;
                let item = &mut self.batch.items[n];
                if self.batch.stop {
                    self.end_monitor(false, "Espera encerrada.");
                    return;
                }
                if item.onvif || item.password.is_empty() {
                    self.end_monitor(
                        false,
                        "Serviços confirmados. Vídeo e cartão exigem conta do painel.",
                    );
                    return;
                }
                let d = &self.devices[item.index];
                let mut q = check.recovery.request(d, &item.serial, item.restart_port);
                q["adapter"] = json!(self.batch.link.id);
                q["local"] = json!(self.batch.link.ip);
                let req = restart::media_request(
                    q,
                    std::mem::take(&mut item.user),
                    std::mem::take(&mut item.password),
                );
                if self.bridge.tx.send(req).is_err() {
                    self.end_monitor(false, restart::MEDIA_PENDING);
                    return;
                }
                check.media_pending = true;
                self.batch.active = Some(n);
                self.busy = "media_check".into();
                self.status = format!("{ip} · {}", restart::CHECKING);
            }
            Ok(false) => {
                check.next = Instant::now() + Duration::from_secs(4);
                self.status = format!(
                    "{ip} · {} · {} s",
                    check.recovery.summary(),
                    check.since.elapsed().as_secs()
                );
            }
        }
    }
    fn resume_remaining(&mut self, stop: bool) {
        if self.batch.stage != Stage::Paused {
            return;
        }
        if let Some(n) = self.batch.paused_at {
            self.batch.items[n].clear_login();
        }
        self.batch.stage = Stage::Running;
        self.batch.stop = stop;
        self.batch.paused_at = None;
        self.next_batch();
    }
    pub(super) fn batch_reply(&mut self, reply: Reply) {
        let b = &mut self.batch;
        let Some(n) = b.active.take() else {
            return;
        };
        self.busy.clear();
        if b.checking.is_some() {
            self.return_reply(reply);
            return;
        }
        let review = b.stage == Stage::Review;
        let duplicate = review
            && reply
                .result
                .as_ref()
                .ok()
                .and_then(|data| data["serial"].as_str())
                .is_some_and(|serial| {
                    b.items.iter().any(|other| {
                        other.status == Status::Approved
                            && other.serial.eq_ignore_ascii_case(serial.trim())
                    })
                });
        let item = &mut b.items[n];
        let d = &self.devices[item.index];
        let ip = d.ip.clone();
        if !review {
            item.when = activity::now();
        }
        let unknown = !reply.result.as_ref().is_err_and(|e| e.before_send);
        let result = reply.result.map_err(|e|e.message).and_then(|data| {
            if reply.op != b.operation.op(review) {
                return Err("Resposta incompatível com a operação.".into());
            }
            if review {
                let serial = data["serial"].as_str().unwrap_or("").trim();
                if duplicate {
                    return Err("Esta série já foi aprovada em outro endereço do lote.".into());
                }
                let known = d.detail("serial").trim();
                if data["ip"] != ip
                    || serial.is_empty()
                    || (!known.is_empty() && !known.eq_ignore_ascii_case(serial))
                {
                    return Err("IP ou série divergente. Faça uma nova descoberta.".into());
                }
                if b.operation == Operation::Clock && data["clock"].as_str().is_none() {
                    return Err("A câmera não informou a hora atual.".into());
                }
                if b.operation==Operation::Clock && data["ntpActive"]!=false{
                    return Err("NTP ativo ou modo desconhecido. Revise o relógio em Manutenção ou ignore esta câmera.".into());
                }
                item.serial = serial.to_owned();
item.restart_port=data["port"].as_u64().and_then(|p|u16::try_from(p).ok()).unwrap_or_default();
                item.identity = format!(
                    "{} · Série {} · Firmware {}\n{}",
                    data["model"].as_str().unwrap_or("Modelo não informado"),
                    serial,
                    data["firmware"].as_str().unwrap_or("—"),
                    data["clock"].as_str().unwrap_or("")
                );
                if b.operation==Operation::Reboot && item.restart_port>0 {item.identity.push_str(&format!(" · Porta SDK {}",item.restart_port));}
                item.status = Status::Checked;
                item.note.clear();
            } else {
                item.note = data["message"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Sem confirmação da câmera.")?
                    .into();
                if b.operation==Operation::Clock && data["beforeSeconds"].is_number()&&data["afterSeconds"].is_number(){
                    item.evidence=review::clock_text(&data);
                }
                item.status = if b.operation==Operation::Reboot{Status::Accepted}else{Status::Done};
                item.reason=if b.operation==Operation::Reboot{"Reinício aceito, retorno não verificado"}else{"Hora confirmada por releitura"};
            }
            Ok(())
        });
        let attention = result.is_err();
        let outcome = match result {
            Err(msg) => {
                item.clear_login();
                item.note = msg;
                if !review && b.operation == Operation::Reboot {
                    item.note
                        .push_str(" Confira o retorno da câmera antes de repetir.");
                }
                if !review {
                    item.status = if unknown {
                        Status::Unknown
                    } else {
                        Status::Failed
                    };
                    item.reason = if unknown {
                        "Confira o estado antes de repetir"
                    } else {
                        "Falha na execução"
                    };
                }
                self.error = true;
                self.status = format!("{} · {}", ip, item.note);
                if item.status == Status::Unknown {
                    "Sem confirmação"
                } else {
                    "Falha"
                }
            }
            Ok(()) if review => {
                self.status = "Identidade recebida. Revise antes de aprovar.".into();
                "Revisada"
            }
            Ok(()) if b.operation == Operation::Reboot => "Reinício aceito",
            Ok(()) => "Hora confirmada",
        };
        item.trace(if review && attention {
            "Falha na consulta de identidade"
        } else if review {
            "Identidade consultada"
        } else {
            outcome
        });
        self.activity.record_classified(
            &reply.op,
            format!("Lote · {ip}"),
            &format!(
                "{} · {outcome}",
                restart::protocol(
                    item.onvif,
                    b.operation != Operation::Reboot || item.legacy_cgi,
                    item.rpc
                )
            ),
            &d.mac,
            if item.serial.is_empty() {
                d.detail("serial")
            } else {
                &item.serial
            },
            attention,
        );
        if !review {
            if !b.stop {
                if item.status == Status::Accepted && !b.skip_wait {
                    b.monitor(n);
                    if let Err(e) = b.checkpoint(&self.devices, &mut self.activity.archive, false) {
                        self.error = true;
                        self.status = e;
                        return;
                    }
                    self.status =
                        format!("{ip} · Reinício aceito. Aguardando queda e retorno do painel.");
                    return;
                }
                if item.status == Status::Unknown
                    || (item.status == Status::Failed && b.pause_clock)
                {
                    b.stage = Stage::Paused;
                    b.paused_at = None;
                    if let Err(e) = b.checkpoint(&self.devices, &mut self.activity.archive, false) {
                        self.error = true;
                        self.status = e;
                    }
                    return;
                }
            }
            self.next_batch();
        }
    }
    pub(super) fn stop_batch_ui(&mut self, ui: &mut egui::Ui) {
        if self.batch.stage == Stage::Running {
            if self.batch.stop {
                ui.strong("Parando após a câmera atual…");
            } else if ui.button("Parar após esta câmera").clicked() {
                self.batch.stop = true;
            }
        }
    }

    pub(super) fn batch_footer(&mut self, ctx: &egui::Context) {
        if self.page != Page::Batch || self.batch.stage != Stage::Select || self.devices.is_empty()
        {
            return;
        }
        let rows = self.list.rows(&self.devices);
        let count = self.batch.marked.len();
        let hidden = count.saturating_sub(
            rows.iter()
                .filter(|i| self.batch.marked.contains(i))
                .count(),
        );
        let mut review = false;
        egui::TopBottomPanel::bottom("batch-tools")
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin::symmetric(12, 7)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                ui.add_enabled_ui(self.busy.is_empty() && !self.confirm, |ui| {
                    let narrow = ui.available_width() < 690.;
                    let counter = |ui: &mut egui::Ui| {
                        ui.label(
                            RichText::new(format!("{count} marcados"))
                                .strong()
                                .color(DARK_GREEN),
                        );
                        if hidden > 0 {
                            ui.colored_label(Color32::DARK_RED, format!("{hidden} fora do filtro"));
                        }
                    };
                    if narrow {
                        ui.horizontal(counter);
                    }
                    ui.horizontal(|ui| {
                        if !narrow {
                            counter(ui);
                            ui.separator();
                        }
                        for op in [Operation::Clock, Operation::Reboot] {
                            ui.selectable_value(&mut self.batch.operation, op, op.label());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            review = primary(
                                ui,
                                "Revisar lote",
                                count > 0
                                    && self.connection().usable()
                                    && self.verification.is_none(),
                            );
                        });
                    });
                    if self.verification.is_some() {
                        ui.colored_label(
                            NEW_DEVICE,
                            "Conclua ou descarte a confirmação por MAC antes de preparar um lote.",
                        );
                    } else if !self.connection().usable() {
                        caption(ui, "Reconecte a interface de rede para revisar o lote.");
                    } else if count > 0 {
                        caption(ui, self.batch.operation.warning());
                    }
                });
            });
        if review {
            self.prepare_batch();
        }
    }
    pub(super) fn batch_ui(&mut self, ui: &mut egui::Ui) {
        if ui.ctx().screen_rect().height() < 550. {
            ui.spacing_mut().item_spacing.y = 4.;
        }
        if self.devices.is_empty() {
            ui.heading("Central de equipamentos");
        }
        if self.devices.is_empty() {
            caption(ui, "Faça uma busca para montar o inventário da rede.");
            if primary(ui, "Ir para descoberta", true) {
                self.page = Page::Discovery;
            }
            return;
        }
        if self.batch.stage == Stage::Select {
            let eligible = self.devices.iter().filter(|d| blocked(d).is_none()).count();
            let conflicts = self.devices.iter().filter(|d| d.conflict()).count();
            let new = self
                .devices
                .iter()
                .filter(|d| d.detail("initialization") == "new")
                .count();
            ui.horizontal_wrapped(|ui| {
                ui.heading("Central");
                if ui.add_enabled(self.busy.is_empty(),egui::Button::new("Monitorar")).on_hover_text("Verificar a presença dos marcados ou favoritos na rede local").clicked(){self.monitor.open=true;}
                if ui.add_enabled(self.busy.is_empty() && self.verification.is_none() && self.plan.is_none() && self.connection().usable(),egui::Button::new("Rede por planilha")).on_hover_text("Importar CSV ou XLSX e revisar mudanças de IP pelo SDK").clicked(){self.plan=Some(Default::default());}
                ui.separator();
                caption(ui, &format!("{} encontrados", self.devices.len()));
                ui.colored_label(DARK_GREEN, format!("{eligible} elegíveis"));
                if new > 0 {
                    ui.colored_label(NEW_DEVICE, format!("{new} a inicializar"));
                }
                if conflicts > 0 {
                    ui.colored_label(Color32::DARK_RED, format!("{conflicts} em conflito"));
                }
            });
            if self.batch.marked.is_empty() {
                self.batch.marked_only = false;
            }
            if !self.batch.marked_only {
                self.search_ui(ui);
                self.organization_filters(ui);
            }
            let rows = self.list.rows(&self.devices);
            let selected: Vec<_> = DeviceList {
                sort: self.list.sort,
                descending: self.list.descending,
                ..Default::default()
            }
            .rows(&self.devices)
            .into_iter()
            .filter(|i| self.batch.marked.contains(i))
            .collect();
            let hidden = selected.len().saturating_sub(
                rows.iter()
                    .filter(|i| self.batch.marked.contains(i))
                    .count(),
            );
            ui.horizontal_wrapped(|ui| {
                if !self.batch.marked_only
                    && ui
                        .button("Marcar elegíveis")
                        .on_hover_text("Marcar os elegíveis do filtro atual")
                        .clicked()
                {
                    self.batch.marked.extend(
                        rows.iter()
                            .copied()
                            .filter(|&i| blocked(&self.devices[i]).is_none()),
                    );
                }
                if !selected.is_empty() {
                    let label = if self.batch.marked_only {
                        "Voltar ao filtro".to_string()
                    } else {
                        format!("Ver marcados ({})", selected.len())
                    };
                    ui.toggle_value(&mut self.batch.marked_only, label);
                }
                if hidden > 0
                    && ui
                        .button(format!("Desmarcar fora do filtro ({hidden})"))
                        .clicked()
                {
                    self.batch.keep_visible(&rows);
                }
                if !selected.is_empty() {
                    if ui.add_enabled(self.busy.is_empty(), egui::Button::new(format!("Configurar vídeo ({})", selected.len()))).clicked() {
                        self.encoder = Some(encoder::Editor::new(selected.iter().map(|&i| self.devices[i].clone()).collect()));
                    }
                    ui.menu_button("Seleção", |ui| {
                        if ui.button("Desmarcar todos").clicked() {
                            self.batch.marked.clear();
                            ui.close_menu();
                        }
                        if ui.button("Exportar marcados · CSV").clicked() {
                            ui.close_menu();
                            self.export_rows(&selected);
                        }
                    });
                }
            });
            let rows = if self.batch.marked_only {
                if hidden > 0 {
                    caption(ui, "Exibindo também os marcados fora do filtro original.");
                }
                selected
            } else {
                rows
            };
            let available = ui.available_width() - 16.;
            if available >= 760. {
                let title_w = ((available - 264.) * 0.38).min(350.);
                let (r, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 26.),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(r, 3, Color32::from_rgb(229, 235, 233));
                for (offset, label) in [
                    (8., "Selecionar · IP"),
                    (196., "Equipamento"),
                    (202. + title_w, "MAC"),
                    (357. + title_w, "Origem / situação"),
                ] {
                    ui.painter().text(
                        r.left_center() + egui::vec2(offset, 0.),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(13.),
                        INK,
                    );
                }
            }
            ui.spacing_mut().item_spacing.y = 3.;
            if rows.is_empty() {
                caption(ui, "Nenhum equipamento corresponde ao filtro.");
            }
            for i in rows {
                let d = &self.devices[i];
                let reason = blocked(d);
                let mut checked = self.batch.marked.contains(&i);
                let mut open = false;
                let fill = if checked { SELECT } else { Color32::WHITE };
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let w = ui.available_width();
                        let wide = w >= 760.;

                        let title = if d.detail("alias").is_empty() {
                            d.model.clone()
                        } else {
                            format!("{} · {}", d.detail("alias"), d.model)
                        };
                        let org = ["client", "site", "groups"]
                            .map(|k| d.detail(k))
                            .into_iter()
                            .filter(|v| !v.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        let source = if org.is_empty() {
                            d.detail("origins").to_string()
                        } else {
                            format!("{org} · {}", d.detail("origins"))
                        };
                        let text = |ui: &mut egui::Ui, width: f32, val: &str, color: Color32| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(width, 20.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(width);
                                    ui.add(
                                        egui::Label::new(RichText::new(val).color(color))
                                            .truncate(),
                                    )
                                    .on_hover_text(val);
                                },
                            );
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            ui.allocate_ui_with_layout(
                                egui::vec2(147., 32.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(147.);
                                    if ui
                                        .add_enabled(
                                            reason.is_none(),
                                            egui::Checkbox::new(
                                                &mut checked,
                                                RichText::new(&d.ip).strong(),
                                            ),
                                        )
                                        .changed()
                                    {
                                        if checked {
                                            self.batch.marked.insert(i);
                                        } else {
                                            self.batch.marked.remove(&i);
                                        }
                                    }
                                },
                            );
                            self.list.favorites.button(ui, d);
                            let free = w - 264.;
                            let title_w = if wide { (free * 0.38).min(350.) } else { free };
                            text(ui, title_w, &title, INK);
                            if wide {
                                text(
                                    ui,
                                    149.,
                                    if d.mac.is_empty() {
                                        "MAC pendente"
                                    } else {
                                        &d.mac
                                    },
                                    SLATE,
                                );
                                text(
                                    ui,
                                    (free - title_w - 161.).max(70.),
                                    reason.unwrap_or(&source),
                                    if reason.is_some() { NEW_DEVICE } else { SLATE },
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    open = ui
                                        .button("Abrir")
                                        .on_hover_text("Localizar na descoberta")
                                        .clicked();
                                },
                            );
                        });
                        if !wide {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().interact_size.y = 18.;
                                ui.monospace(if d.mac.is_empty() {
                                    "MAC pendente"
                                } else {
                                    &d.mac
                                });
                                text(
                                    ui,
                                    ui.available_width(),
                                    reason.unwrap_or(&source),
                                    if reason.is_some() { NEW_DEVICE } else { SLATE },
                                );
                            });
                        }
                    });
                if open {
                    self.select_device(i);
                    self.page = Page::Discovery;
                    return;
                }
            }
            return;
        }
        let b = &mut self.batch;
        let total = b.items.len();
        let approved = b.count(Status::Approved);
        ui.horizontal_wrapped(|ui| {
            ui.heading(b.operation.label());
            ui.separator();
            ui.colored_label(
                DARK_GREEN,
                match b.stage {
                    Stage::Review => "Revisão individual",
                    Stage::Confirm => "Confirmação do lote",
                    Stage::Running => "Em execução",
                    Stage::Paused => "Fila pausada",
                    Stage::Finished => "Resultado do lote",
                    Stage::Select => "Seleção",
                },
            );
        });
        if b.stage == Stage::Review {
            let n = b.cursor;
            let skipped = b.count(Status::Skipped);
            let reviewed = approved + skipped;
            let item = &mut b.items[n];
            let d = &self.devices[item.index];
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Câmera {} de {total}", n + 1));
                caption(
                    ui,
                    &format!("Revisadas {reviewed} · Aprovadas {approved} · Ignoradas {skipped}"),
                );
            });
            let (r, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.), egui::Sense::hover());
            ui.painter().rect_filled(r, 2, BORDER);
            if reviewed > 0 {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        r.min,
                        egui::vec2(r.width() * reviewed as f32 / total as f32, 5.),
                    ),
                    2,
                    DARK_GREEN,
                );
            }
            let mut check = false;
            let mut decision = None;
            form_card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.heading(&d.ip);
                    inventory::labels_ui(ui, d);
                    ui.strong(&d.model);
                    ui.monospace(&d.mac);
                });
                if item.status == Status::Waiting && b.operation == Operation::Reboot {
                    let choice = restart::select(ui, d, item.onvif, item.legacy_cgi, item.rpc);
                    if choice != (item.onvif, item.legacy_cgi, item.rpc) {
                        item.clear_login();
                        item.note.clear();
                        (item.onvif, item.legacy_cgi, item.rpc) = choice;
                    }
                    caption(ui, if item.onvif { &d.onvif } else { &d.web });
                } else if item.status == Status::Waiting {
                    let mut web = !item.onvif;
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut web, true, "Painel web (CGI)");
                        ui.selectable_value(&mut web, false, "ONVIF");
                        caption(ui, if web { &d.web } else { &d.onvif });
                    });
                    if web == item.onvif {
                        item.clear_login();
                        item.note.clear();
                        item.onvif = !web;
                    }
                }
                if item.status == Status::Checked {
                    caption(ui, if item.onvif { &d.onvif } else { &d.web });
                    caption(
                        ui,
                        restart::protocol(
                            item.onvif,
                            b.operation != Operation::Reboot || item.legacy_cgi,
                            item.rpc,
                        ),
                    );
                    ui.label(&item.identity);
                    ui.colored_label(NEW_DEVICE, b.operation.warning());
                    ui.horizontal_wrapped(|ui| {
                        if primary(ui, "Aprovar esta câmera", true) {
                            decision = Some(true);
                        }
                        if ui.button("Ignorar esta câmera").clicked() {
                            decision = Some(false);
                        }
                        if ui.button("Revisar acesso").clicked() {
                            item.trace("Revisão de acesso reaberta");
                            item.status = Status::Waiting;
                            item.clear_login();
                            item.serial.clear();
                            item.identity.clear();
                        }
                    });
                } else {
                    caption(ui,"Confira a identidade antes de aprovar. A execução exige confirmação do lote.");
                    self.vault.fill(
                        ui,
                        !item.onvif,
                        Some(d),
                        &mut item.user,
                        &mut item.password,
                        &mut item.note,
                    );
                    ui.scope(|ui| {
                        ui.set_max_width(ui.available_width().min(530.));
                        login_fields(
                            ui,
                            if item.onvif {
                                "Usuário ONVIF"
                            } else {
                                "Usuário web"
                            },
                            &mut item.user,
                            &mut item.password,
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        check = primary(
                            ui,
                            "Consultar identidade",
                            !item.user.trim().is_empty() && !item.password.is_empty(),
                        );
                        if ui.button("Ignorar esta câmera").clicked() {
                            decision = Some(false);
                        }
                    });
                    if !item.note.is_empty() {
                        ui.label(&item.note);
                    }
                }
            });
            if let Some(yes) = decision {
                b.decide(yes);
            }
            if check {
                if let Err(e) = self.batch_send(n, true) {
                    self.status = e;
                    self.error = true;
                }
                return;
            }
        } else {
            let finished = b.stage == Stage::Finished;
            if b.stage == Stage::Confirm {
                ui.colored_label(NEW_DEVICE, b.operation.warning());
                if b.operation == Operation::Reboot {
                    let mut wait = !b.skip_wait;
                    ui.checkbox(
                        &mut wait,
                        "Aguardar a queda e o retorno do painel antes da próxima câmera",
                    );
                    b.skip_wait = !wait;
                    if wait {
                        caption(ui,"Até 10 min por câmera e depois teste de vídeo e cartão com a conta da câmera. A fila pausa sem confirmação. ONVIF requer conferência manual.");
                    } else {
                        ui.colored_label(NEW_DEVICE,"A fila avançará assim que o pedido for aceito. Várias câmeras podem ficar indisponíveis juntas.");
                    }
                } else {
                    ui.checkbox(
                        &mut b.pause_clock,
                        "Pausar também em falhas de sincronização",
                    );
                    caption(ui, "Um resultado sem confirmação sempre pausa a fila.");
                }
                ui.strong(format!("{approved} de {total} aprovadas · somente as aprovadas serão executadas, uma por vez."));
                if primary(
                    ui,
                    &format!("Confirmar execução em {approved} câmera(s)"),
                    approved > 0,
                ) {
                    self.start_batch();
                    return;
                }
            } else {
                let done = b.count(Status::Done);
                let failed = b.count(Status::Failed);
                let accepted = b.count(Status::Accepted);
                let unknown = b.count(Status::Unknown);
                let processed = done
                    + failed
                    + accepted
                    + unknown
                    + b.count(Status::Skipped)
                    + b.count(Status::Stopped);
                ui.add(
                    egui::ProgressBar::new(processed as f32 / total as f32)
                        .desired_height(6.)
                        .fill(SLATE),
                );
                ui.horizontal_wrapped(|ui| {
                    for (label, count) in [
                        ("Processadas", processed),
                        ("Concluídas", done),
                        ("Aceitas", accepted),
                        ("Sem confirmação", unknown),
                        ("Falhas", failed),
                        ("Ignoradas", b.count(Status::Skipped)),
                        ("Canceladas", b.count(Status::Stopped)),
                    ] {
                        if label == "Processadas" {
                            ui.strong(format!("{label} {count}/{total}"));
                        } else if count > 0 {
                            ui.label(format!("{label} {count}"));
                        }
                    }
                });
                if let Some(check) = &b.checking {
                    if check.media_pending {
                        ui.label(restart::CHECKING);
                    } else {
                        let seconds = restart::LIMIT;
                        ui.label(format!(
                            "Verificando {} · {} s restantes",
                            self.devices[b.items[check.index].index].ip,
                            seconds.saturating_sub(check.since.elapsed().as_secs())
                        ));
                    }
                    if ui
                        .button("Interromper espera e cancelar restantes")
                        .clicked()
                    {
                        b.stop = true;
                    }
                }
                if b.stage == Stage::Paused {
                    ui.colored_label(NEW_DEVICE,"Fila pausada. Confira a câmera antes de seguir. Nenhuma alteração será repetida.");
                    if let Some(index) = b.paused_at {
                        let item = &mut b.items[index];
                        if !item.onvif {
                            caption(ui,"Para conferir vídeo e cartão novamente, informe a conta da câmera. Nenhum reinício será enviado.");
                            login_fields(
                                ui,
                                "Usuário do painel",
                                &mut item.user,
                                &mut item.password,
                            );
                        }
                        if !item.onvif
                            && ui
                                .add_enabled(
                                    !item.password.is_empty() && !item.user.trim().is_empty(),
                                    egui::Button::new("Verificar retorno novamente"),
                                )
                                .clicked()
                        {
                            b.monitor(index);
                            return;
                        }
                    }
                    if ui
                        .button(if approved > 0 {
                            "Continuar com as próximas aprovadas"
                        } else {
                            "Finalizar relatório"
                        })
                        .clicked()
                    {
                        self.resume_remaining(false);
                        return;
                    }
                    if approved > 0 && ui.button("Cancelar restantes").clicked() {
                        self.resume_remaining(true);
                        return;
                    }
                }
                if finished {
                    let unresolved = b.items.iter().filter(|i| i.status.attention()).count();
                    if unresolved > 0 {
                        ui.colored_label(
                            NEW_DEVICE,
                            format!("Lote encerrado com pendências · {unresolved} de {total}"),
                        );
                    } else {
                        ui.colored_label(DARK_GREEN, "Lote encerrado sem pendências");
                    }
                    let (export, new) = ui
                        .horizontal_wrapped(|ui| {
                            (
                                primary(
                                    ui,
                                    "Exportar relatório · CSV",
                                    self.activity.last_batch.is_some(),
                                ),
                                ui.button("Preparar outro lote").clicked(),
                            )
                        })
                        .inner;
                    if export {
                        self.export_batch();
                        return;
                    }
                    if new {
                        self.batch = Batch::default();
                        return;
                    }
                }
            }
            if finished {
                let count = b.items.iter().filter(|i| i.status.attention()).count();
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut b.attention_only, false, format!("Todas ({total})"));
                    ui.selectable_value(
                        &mut b.attention_only,
                        true,
                        format!("Requer atenção ({count})"),
                    );
                });
                if count > 0 {
                    let retry = b.review_failures(&self.devices);
                    if !retry.marked.is_empty() && ui.button(format!("Separar falhas e cancelamentos ({})",retry.marked.len())).on_hover_text("Voltar à seleção sem enviar comandos. Todas as identidades e aprovações serão solicitadas novamente.").clicked(){
                        self.batch=retry;
                        self.status="Nova seleção preparada. Confira e aprove cada equipamento novamente.".into();
                        self.error=false;
                        return;
                    }
                    if b.count(Status::Unknown) + b.count(Status::Accepted) > 0 {
                        caption(ui,"Confira os pedidos aceitos ou sem confirmação antes de repetir. Eles ficam fora da nova seleção.");
                    }
                }
                if b.attention_only && count == 0 {
                    caption(ui, "Nenhuma câmera requer atenção.");
                }
            }
            let mut revisit = None;
            for (n, item) in b.items.iter().enumerate() {
                if finished && b.attention_only && !item.status.attention() {
                    continue;
                }
                let d = &self.devices[item.index];
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&d.ip);
                    ui.label(&d.model);
                    ui.monospace(&d.mac);
                    if !item.serial.is_empty() {
                        caption(
                            ui,
                            restart::protocol(
                                item.onvif,
                                b.operation != Operation::Reboot || item.legacy_cgi,
                                item.rpc,
                            ),
                        );
                        caption(ui, &format!("Série {}", item.serial));
                    }
                    let color = match item.status {
                        Status::Done | Status::Approved => DARK_GREEN,
                        Status::Failed | Status::Unknown => Color32::DARK_RED,
                        Status::Accepted | Status::Stopped => NEW_DEVICE,
                        _ => SLATE,
                    };
                    ui.colored_label(color, item.status.label());
                    if b.stage == Stage::Confirm && ui.button("Revisar novamente").clicked() {
                        revisit = Some(n);
                    }
                });
                if !item.note.is_empty() {
                    caption(ui, &item.note);
                }
                if finished || b.stage == Stage::Paused {
                    ui.push_id(("trace", n), |ui| reports::timeline_ui(ui, &item.timeline));
                }
            }
            if let Some(n) = revisit {
                b.items[n].trace("Decisão anterior revogada");
                let timeline = std::mem::take(&mut b.items[n].timeline);
                b.items[n] = Item {
                    timeline,
                    index: b.items[n].index,
                    ..Default::default()
                };
                b.cursor = n;
                b.stage = Stage::Review;
            }
        }
        let b = &mut self.batch;
        if matches!(b.stage, Stage::Review | Stage::Confirm) {
            ui.separator();
            if b.discard {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Confirmar descarte do lote").clicked() {
                        self.batch = Batch::default();
                        self.status = "Lote descartado sem executar alterações.".into();
                    } else if ui.button("Voltar").clicked() {
                        self.batch.discard = false;
                    }
                });
            } else if ui.button("Descartar lote").clicked() {
                b.discard = true;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn selection_is_safe_and_requires_new_approval() {
        let (mut a, rx) = setup(Operation::Reboot);
        a.batch.keep_visible(&[0, 2]);
        assert_eq!(a.batch.marked, HashSet::from([0, 2]));
        a.prepare_batch();
        a.batch.items[0].status = Status::Failed;
        a.batch.items[1].status = Status::Unknown;
        let retry = a.batch.review_failures(&a.devices);
        assert_eq!(retry.marked, HashSet::from([0]));
        assert!(retry.items.is_empty() && retry.marked_only && retry.stage == Stage::Select);
        a.batch.items[0].status = Status::Accepted;
        assert!(a.batch.review_failures(&a.devices).marked.is_empty());
        a.batch = retry;
        a.prepare_batch();
        a.start_batch();
        assert!(rx.try_recv().is_err() && a.batch.stage == Stage::Review);
    }
    #[test]
    fn unresolved_results() {
        for s in [
            Status::Unknown,
            Status::Failed,
            Status::Accepted,
            Status::Stopped,
        ] {
            assert!(s.attention());
        }
        for s in [Status::Done, Status::Skipped] {
            assert!(!s.attention());
        }
    }
    #[test]
    fn interruption_keeps_previous_result_without_resend() {
        use std::fs;
        let (mut app, rx) = setup(Operation::Clock);
        let path = std::env::temp_dir().join(format!(
            "batch-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        app.activity = activity::Activity::from_path(Some(path.clone()));
        app.prepare_batch();
        for sn in ["a", "b", "c"] {
            check(&mut app, &rx, sn);
            app.batch.decide(true);
        }
        app.start_batch();
        assert_eq!(rx.try_recv().unwrap()["serial"], "a");
        app.receive(Reply {
            op: "sync_clock".into(),
            result: Ok(json!({"message":"ok"})),
        })
        .unwrap();
        assert_eq!(rx.try_recv().unwrap()["serial"], "b");
        drop(app);
        let root = path.with_extension("lotes");
        let file = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().unwrap() == "json")
            .unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("sample") && !text.contains("synthetic"));
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["rows"][0][7], "Concluída");
        assert_eq!(v["timelines"][0][0][1], "Identidade consultada");
        assert_eq!(v["timelines"][0][1][1], "Aprovada individualmente");
        assert_eq!(v["timelines"][0][3][1], "Hora confirmada");
        assert_eq!(v["rows"][1][7], "Em execução");
        assert_eq!(v["rows"][2][7], "Aprovada");
        let (mut reopened, requests) = setup(Operation::Clock);
        reopened.activity = activity::Activity::from_path(Some(path.clone()));
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| reopened.history_ui(ui));
        });
        assert!(requests.try_recv().is_err() && reopened.batch.items.is_empty());
        fs::remove_file(file.with_extension("active")).unwrap();
        fs::remove_file(file).unwrap();
        fs::remove_dir(root).unwrap();
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn regression551_clock_timeout() {
        let (mut a, rx) = setup(Operation::Clock);
        a.prepare_batch();
        for sn in ["a", "b", "c"] {
            check(&mut a, &rx, sn);
            a.batch.decide(true);
        }
        a.start_batch();
        assert_eq!(rx.try_recv().unwrap()["serial"], "a");
        a.receive(Reply {
            op: "sync_clock".into(),
            result: Err("The operation has timed out.".into()),
        })
        .unwrap();
        assert_eq!(a.batch.count(Status::Unknown), 1);
        assert!(rx.try_recv().is_err());
    }
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    fn setup(operation: Operation) -> (App, Receiver<Value>) {
        let (tx, rx) = channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: channel().1,
        });
        app.links.push(Link {
            id: "local".into(),
            ip: "10.0.0.8".into(),
            up: true,
            ..Default::default()
        });
        app.page = Page::Batch;
        app.devices = (1..=3)
            .map(|n| Device {
                ip: format!("10.0.0.{n}"),
                web: format!("http://10.0.0.{n}/"),
                onvif: format!("http://10.0.0.{n}/onvif/device_service"),
                mac: format!("02-00-00-00-00-0{n}"),
                model: "Test".into(),
                source: "ONVIF".into(),
                outside: false,
                info: Default::default(),
            })
            .collect();
        app.batch.operation = operation;
        app.batch.marked.extend(0..3);
        (app, rx)
    }
    fn check(app: &mut App, rx: &Receiver<Value>, sn: &str) {
        let n = app.batch.cursor;
        let item = &mut app.batch.items[n];
        let ip = app.devices[item.index].ip.clone();
        item.user = "synthetic".into();
        item.password = "sample".into();
        app.batch_send(n, true).unwrap();
        let cmd = rx.try_recv().unwrap();
        assert_eq!(cmd["op"], app.batch.operation.op(true));
        app.receive(Reply {
            op: cmd["op"].as_str().unwrap().into(),
            result: Ok(json!({"ip":ip,"serial":sn,"clock":"UTC","ntpActive":false,"model":"IPC"})),
        })
        .unwrap();
    }
    fn render(app: &mut App) {
        let ctx = egui::Context::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(525., 430.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.batch_ui(ui));
            },
        );
    }
    #[test]
    fn explicit_review_only_and_failure_isolated() {
        let (mut app, rx) = setup(Operation::Clock);
        app.prepare_batch();
        app.batch.decide(true);
        app.start_batch();
        assert!(rx.try_recv().is_err() && app.batch.cursor == 0);
        check(&mut app, &rx, "a");
        render(&mut app);
        app.batch.decide(true);
        app.batch.decide(false);
        check(&mut app, &rx, "c");
        app.batch.decide(true);
        render(&mut app);
        assert!(rx.try_recv().is_err() && app.batch.stage == Stage::Confirm);
        app.start_batch();
        let first = rx.try_recv().unwrap();
        assert_eq!(first["serial"], "a");
        assert_eq!(first["op"], "sync_clock");
        assert_eq!(first["mode"], "web");
        assert!(rx.try_recv().is_err());
        app.receive(Reply {
            op: "sync_clock".into(),
            result: Err(bridge::Failure::rejected("indisponível".into())),
        })
        .unwrap();
        let next = rx.try_recv().unwrap();
        assert_eq!(next["serial"], "c");
        app.receive(Reply {
            op: "sync_clock".into(),
            result: Ok(json!({"message":"ok"})),
        })
        .unwrap();
        assert_eq!(app.batch.count(Status::Failed), 1);
        assert_eq!(app.batch.count(Status::Done), 1);
        assert_eq!(app.batch.count(Status::Skipped), 1);
        assert!(
            app.batch.stage == Stage::Finished
                && app.batch.items.iter().all(|i| i.password.is_empty())
        );
        render(&mut app);
    }
    #[test]
    fn reboot_waits_for_interruption_and_stability() {
        let (mut a, rx) = running_reboot();
        for online in [true, true, false, true, false, true] {
            probe(&mut a, &rx, online);
            assert!(rx.try_recv().is_err());
        }
        probe(&mut a, &rx, true);
        confirm_media(&mut a, &rx);
        let second = rx.try_recv().unwrap();
        assert_eq!(second["op"], "reboot");
        assert_eq!(second["sdkRestart"], true);
        assert_eq!(second["serial"], "b");
        assert_eq!(a.batch.count(Status::Done), 1);
    }
    fn confirm_media(a: &mut App, rx: &Receiver<Value>) {
        let q = rx.try_recv().unwrap();
        assert_eq!(q["op"], "media_check");
        assert_eq!(q["serial"], "a");
        assert!(a.batch.items[0].password.is_empty());
        assert!(rx.try_recv().is_err());
        a.receive(Reply{op:"media_check".into(),result:Ok(json!({"ip":q["previous"],"card":"growing","until":"2026-12-22 10:10:10","live":20,"playback":30}))}).unwrap();
    }
    #[test]
    fn incomplete_card_pauses_without_resending() {
        let (mut a, rx) = running_reboot();
        for up in [false, true, true] {
            probe(&mut a, &rx, up);
        }
        let q = rx.try_recv().unwrap();
        assert_eq!(q["op"], "media_check");
        a.receive(Reply {
            op: "media_check".into(),
            result: Ok(json!({"ip":q["previous"],"card":"pending","live":50})),
        })
        .unwrap();
        assert!(a.batch.stage == Stage::Paused && a.batch.items[0].status == Status::Unknown);
        assert!(rx.try_recv().is_err() && a.batch.items[0].password.is_empty());
        assert!(a.batch.items[0].evidence.contains("Ao vivo"));
    }
    fn running_reboot() -> (App, Receiver<Value>) {
        let (mut a, rx) = setup(Operation::Reboot);
        a.prepare_batch();
        for serial in ["a", "b", "c"] {
            check(&mut a, &rx, serial);
            a.batch.decide(true);
        }
        a.start_batch();
        assert_eq!(rx.try_recv().unwrap()["serial"], "a");
        a.receive(Reply {
            op: "reboot".into(),
            result: Ok(json!({"message":"aceito"})),
        })
        .unwrap();
        assert!(a.batch.checking.is_some() && rx.try_recv().is_err());
        (a, rx)
    }
    fn probe(a: &mut App, rx: &Receiver<Value>, online: bool) {
        let check = a.batch.checking.as_mut().unwrap();
        check.next = Instant::now();
        if check.recovery.stable.is_some() {
            check.recovery.stable = Some(Instant::now() - Duration::from_secs(181));
        }
        a.poll_return();
        let cmd = rx.try_recv().unwrap();
        assert_eq!(cmd["op"], "return_status");
        assert!(cmd.get("password").is_none() && cmd.get("user").is_none());
        a.receive(Reply {
            op: "return_status".into(),
            result: Ok(json!({"ip":cmd["previous"],"online":online,"identity":online,"sdk":online,"rtsp":online})),
        })
        .unwrap();
    }
    #[test]
    fn resume_monitor_only_and_export_without_secrets() {
        let (mut a, rx) = running_reboot();
        probe(&mut a, &rx, false);
        a.batch.checking.as_mut().unwrap().since =
            Instant::now() - Duration::from_secs(restart::LIMIT + 1);
        a.poll_return();
        assert!(a.batch.stage == Stage::Paused && rx.try_recv().is_err());
        render(&mut a);
        a.batch.items[0].user = "synthetic".into();
        a.batch.items[0].password = "sample".into();
        a.batch.monitor(0);
        probe(&mut a, &rx, true);
        probe(&mut a, &rx, true);
        confirm_media(&mut a, &rx);
        assert_eq!(rx.try_recv().unwrap()["serial"], "b");
        a.devices[0].model = "=test".into();
        a.receive(Reply {
            op: "reboot".into(),
            result: Err("private raw error".into()),
        })
        .unwrap();
        assert!(a.batch.stage == Stage::Paused && rx.try_recv().is_err());
        a.resume_remaining(true);
        assert!(
            a.batch.stage == Stage::Finished && a.batch.items.iter().all(|i| i.password.is_empty())
        );
        let (csv, n) = a.activity.last_batch.as_ref().unwrap();
        assert_eq!(*n, 3);
        assert_eq!(csv.lines().count(), 4);
        for word in ["Concluída", "Sem confirmação", "Cancelada", "'=test"] {
            assert!(csv.contains(word));
        }
        for word in ["synthetic", "sample", "private raw error"] {
            assert!(!csv.contains(word));
        }
        a.batch = Default::default();
        a.export_batch();
        assert_eq!(a.busy, "export_csv");
        assert!(a.activity.exporting_batch && rx.try_recv().is_err());
        let path = std::env::temp_dir().join(format!("batch-{}-{}.csv",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        a.receive(Reply {
            op: "export_csv".into(),
            result: Ok(json!({"file":path})),
        }).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(saved, a.activity.last_batch.as_ref().unwrap().0);
        assert!(!a.activity.exporting_batch && a.busy.is_empty());
    }
    #[test]
    fn continue_after_timeout_never_resends_write() {
        let (mut a, rx) = running_reboot();
        a.batch.checking.as_mut().unwrap().since =
            Instant::now() - Duration::from_secs(restart::LIMIT + 1);
        a.poll_return();
        a.resume_remaining(false);
        assert_eq!(rx.try_recv().unwrap()["serial"], "b");
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn stop_reboot_after_current() {
        let (mut app, rx) = setup(Operation::Reboot);
        app.prepare_batch();
        for sn in ["a", "b", "c"] {
            check(&mut app, &rx, sn);
            app.batch.decide(true);
        }
        app.start_batch();
        assert_eq!(rx.try_recv().unwrap()["op"], "reboot");
        app.batch.stop = true;
        app.receive(Reply {
            op: "reboot".into(),
            result: Ok(json!({"message":"aceito"})),
        })
        .unwrap();
        assert!(rx.try_recv().is_err());
        assert_eq!(app.batch.count(Status::Stopped), 2);
        assert!(app.batch.items.iter().all(|i| i.password.is_empty()));
    }
    #[test]
    fn clock_batch_preserves_ntp_and_protocol() {
        let (mut app, rx) = setup(Operation::Clock);
        app.prepare_batch();
        let item = &mut app.batch.items[0];
        item.user = "test".into();
        item.password = "sample".into();
        let ip = app.devices[item.index].ip.clone();
        app.batch_send(0, true).unwrap();
        let req = rx.try_recv().unwrap();
        assert_eq!(req["mode"], "web");
        assert_eq!(req["previous"], ip);
        app.receive(Reply {
            op: "clock_review".into(),
            result: Ok(json!({"ip":ip,"serial":"A","clock":"local","ntpActive":true})),
        })
        .unwrap();
        app.batch.decide(true);
        assert_eq!(app.batch.cursor, 0);
        assert!(app.batch.items[0].status == Status::Waiting && rx.try_recv().is_err());
        app.batch.items[0].onvif = true;
        app.batch.items[0].user = "test".into();
        app.batch.items[0].password = "sample".into();
        app.batch_send(0, true).unwrap();
        assert_eq!(rx.try_recv().unwrap()["mode"], "onvif");
    }
    #[test]
    fn reject_conflict_mismatch_and_duplicate() {
        let (mut app, rx) = setup(Operation::Reboot);
        app.devices[2].info.insert("conflict".into(), "true".into());
        app.devices[0]
            .info
            .insert("serial".into(), "expected".into());
        app.prepare_batch();
        assert_eq!(app.batch.items.len(), 2);
        check(&mut app, &rx, "wrong");
        app.batch.decide(true);
        assert!(app.batch.cursor == 0 && app.batch.items[0].password.is_empty());
        check(&mut app, &rx, "expected");
        app.batch.decide(true);
        check(&mut app, &rx, "expected");
        app.batch.decide(true);
        assert!(app.batch.items[1].status == Status::Waiting);
        app.batch.decide(false);
        app.links[0].id = "other".into();
        app.start_batch();
        assert!(rx.try_recv().is_err());
        assert_eq!(app.batch.count(Status::Failed), 1);
    }
}
