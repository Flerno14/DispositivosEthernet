use super::*;
mod connection_log;
use connection_log::Sample;
use std::{
    collections::{HashMap, VecDeque},
    fs,
    net::Ipv4Addr,
    path::PathBuf,
};

pub(super) fn now() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[derive(Clone, PartialEq, Deserialize, serde::Serialize)]
struct Event {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connection: Option<Sample>,
    #[serde(default)]
    serial: String,
    #[serde(default)]
    mac: String,
    when: String,
    action: String,
    target: String,
    result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attention: Option<bool>,
}
impl Event {
    fn requires_attention(&self) -> bool {
        self.attention
            .unwrap_or_else(|| needs_attention(&self.result))
    }
}

fn needs_attention(result: &str) -> bool {
    [
        "Falha",
        "Parcial",
        "Pendente",
        "Sem confirmação",
        "Interrompida",
        "Resultado desconhecido",
        "Retorno do painel não confirmado",
        "Componente indisponível",
        "Consulta interrompida",
        "Espera encerrada pelo usuário",
    ]
    .iter()
    .any(|prefix| result.starts_with(prefix))
}
#[derive(Default)]
pub(super) struct Activity {
    pub(super) archive: reports::Archive,
    events: VecDeque<Event>,
    baseline: VecDeque<Event>,
    unsaved: usize,
    path: Option<PathBuf>,
    search: String,
    pub(super) clear: bool,
    attention: bool,
    warning: String,
    target: String,
    pub(super) refreshed: String,
    pub(super) scan_link: String,
    pub(super) partial_scan: bool,
    absent: Vec<String>,
    before_partial: Option<Vec<Device>>,
    pub(super) unconfirmed: Vec<Device>,
    export: Option<(String, usize)>,
    pub(super) last_batch: Option<(String, usize)>,
    pub(super) exporting_batch: bool,
    pub(super) exporting_connections: bool,
    pub(super) connections_tab: bool,
    connections: connection_log::report::Filters,
    scope: Option<(String, String, Option<(u32, u32)>, range_plan::Extras)>,
}

pub(super) fn safe_ip(url: &str) -> Option<String> {
    let host = url
        .trim()
        .split("://")
        .last()?
        .split([':', '/', '?', '#'])
        .next()?;
    host.parse::<Ipv4Addr>().ok().map(|ip| ip.to_string())
}

fn action(op: &str) -> Option<&'static str> {
    Some(match op {
        "encoder_review" => "Consulta de codificação",
        "encoder_apply" => "Configuração de vídeo",
        "video" => "Visualização de vídeo",
        "availability" => "Disponibilidade na rede",
        "connectivity" => "Teste de conectividade",
        "scan" => "Busca de dispositivos",
        "details" => "Consulta da ficha",
        "reconcile" => "Conferência de série",
        "model" => "Consulta de modelo",
        "ports" => "Leitura de interfaces",
        "apply" => "Configuração IPv4",
        "verify_mac" => "Confirmação de rede e MAC",
        "backup_library" => "Biblioteca de backups locais",
        "backup_review" => "Consulta de backup da câmera",
        "camera_backup" => "Backup protegido da câmera",
        "ntp_review" => "Consulta NTP",
        "ntp_apply" => "Configuração NTP",
        "initialize" => "Inicialização",
        "restore" => "Restauração",
        "firmware" => "Envio de firmware",
        "sync_clock" => "Sincronismo da hora",
        "reboot" => "Reinício",
        "timeline" => "Eventos e agenda",
        "storage_health" => "Cartões e discos",
        "health" => "Vídeo e cartão",
        "return_status" => "Retorno da câmera",
        "clock_review" => "Consulta do relógio",
        "maintenance_identity" => "Identificação da câmera",
        "panel" => "Abertura do painel",
        "vendor_wizard" => "Assistente do IP Utility",
        "export_csv" => "Exportação CSV",
        "discard" => "Descarte de confirmação",
        _ => return None,
    })
}

impl Activity {
    pub(super) fn open() -> Self {
        Self::from_path(std::env::var_os("LOCALAPPDATA").map(|root| {
            PathBuf::from(root)
                .join("DispositivosEthernet")
                .join("historico.json")
        }))
    }
    pub(super) fn from_path(path: Option<PathBuf>) -> Self {
        let mut state = Self {
            archive: reports::Archive::open(path.as_deref()),
            path,
            ..Self::default()
        };
        if let Some(path) = &state.path {
            match fs::read(path) {
                Ok(data) => match serde_json::from_slice::<VecDeque<Event>>(&data) {
                    Ok(mut items) => {
                        items.truncate(500);
                        state.baseline = items.clone();
                        state.events = items;
                    }
                    Err(_) => {
                        state.warning =
                            "Histórico anterior inválido. Novos registros apenas nesta sessão."
                                .into();
                        state.path = None;
                    }
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    state.warning =
                        "Falha ao abrir histórico. Registros apenas nesta sessão.".into();
                    state.path = None;
                }
            }
        } else {
            state.warning = "Pasta local indisponível. Histórico apenas nesta sessão.".into();
        }
        state
    }
    fn persist(&mut self) {
        if let Some(path) = &self.path {
            let clearing = self.events.is_empty();
            let mut stale = false;
            let result = storage::update(path, |disk: &mut VecDeque<Event>| {
                if clearing {
                    stale = *disk != self.baseline;
                    if !stale {
                        disk.clear();
                    }
                } else {
                    for event in self.events.iter().take(self.unsaved).rev() {
                        disk.push_front(event.clone());
                    }
                    disk.truncate(500);
                }
            });
            match result {
                Ok(events) => {
                    self.unsaved = 0;
                    self.baseline = events.clone();
                    self.events = events;
                    self.warning = if stale {
                        "Histórico alterado em outra janela. Confira os registros antes de limpar."
                            .into()
                    } else {
                        String::new()
                    };
                }
                Err(_) => {
                    self.warning = "Falha ao atualizar o histórico no disco.".into();
                    if clearing {
                        self.events = self.baseline.clone();
                        self.unsaved = 0;
                    }
                }
            }
        }
    }
    pub(super) fn record(&mut self, op: &str, target: String, result: &str) {
        self.record_for(op, target, result, "", "")
    }
    pub(super) fn record_for(
        &mut self,
        op: &str,
        target: String,
        result: &str,
        mac: &str,
        serial: &str,
    ) {
        self.record_classified(op, target, result, mac, serial, needs_attention(result));
    }
    pub(super) fn record_classified(
        &mut self,
        op: &str,
        target: String,
        result: &str,
        mac: &str,
        serial: &str,
        attention: bool,
    ) {
        self.record_event(op, target, result, mac, serial, attention, None);
    }
    fn record_event(&mut self,op:&str,target:String,result:&str,mac:&str,serial:&str,attention:bool,connection:Option<Sample>){
        if let Some(name) = action(op) {
            self.events.push_front(Event {
                connection,
                attention: Some(attention),
                mac: favorites::normalized_mac(mac).unwrap_or_default(),
                serial: serial.to_owned(),
                when: now(),
                action: name.into(),
                target,
                result: result.into(),
            });
            self.unsaved = (self.unsaved + 1).min(500);
            self.events.truncate(500);
            self.persist();
        }
    }
    pub(super) fn set_report(&mut self, report: (String, usize)) {
        self.exporting_batch = true;
        self.export = Some(report);
    }
    fn for_camera<'a>(&'a self, mac: &'a str, serial: &'a str) -> impl Iterator<Item = &'a Event> {
        self.events.iter().filter(move |e| {
            !mac.is_empty() && e.mac == mac && !different_serial(&e.serial, serial)
        })
    }
    pub(super) fn add_local_events(
        &self,
        d: &Device,
        from: &str,
        to: &str,
        entries: &mut Vec<(String, bool, String)>,
    ) {
        let Some(mac) = favorites::normalized_mac(&d.mac) else {
            return;
        };
        for e in self.for_camera(&mac, d.detail("serial")) {
            if e.when.as_str() >= from && e.when.as_str() <= to && !e.serial.is_empty() {
                entries.push((
                    e.when.clone(),
                    false,
                    format!("{} · {}", e.action, e.result),
                ));
            }
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0));
    }
    pub(super) fn device_log(&self, ui: &mut egui::Ui, mac: &str, serial: &str) {
        let mut found = false;
        for e in self.for_camera(mac, serial) {
            found = true;
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&e.when);
                ui.strong(&e.action);
                ui.label(&e.target);
                caption(ui, &e.result);
            });
        }
        if !found {
            caption(ui, "Nenhuma operação associada a este MAC no perfil atual.");
        }
    }
    pub(super) fn reset_view(&mut self) {
        self.before_partial = None;
        self.unconfirmed.clear();
        self.refreshed.clear();
        self.scan_link.clear();
        self.partial_scan = false;
        self.absent.clear();
    }
    pub(super) fn begin(&mut self, op: &str, req: &Value) {
        if action(op).is_none() {
            return;
        }
        self.target = match op {
            "scan" if req["ranges"].is_array() => {
                let ranges = req["ranges"].as_array().unwrap();
                format!(
                    "{}{} faixa(s) · {}",
                    if req["includeLocal"] == true {
                        "Local + "
                    } else {
                        ""
                    },
                    ranges.len(),
                    ranges
                        .iter()
                        .take(4)
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            "scan" => req["range"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Local · {}", req["local"].as_str().unwrap_or(""))),
            "export_csv" | "vendor_wizard" => String::new(),
            "verify_mac" if req["dhcp"] == true => "DHCP".into(),
            "verify_mac" => req["address"]
                .as_str()
                .and_then(safe_ip)
                .unwrap_or_default(),
            _ => req["url"].as_str().and_then(safe_ip).unwrap_or_default(),
        };
    }
}

fn identity(d: &Device) -> String {
    if d.mac.is_empty() {
        format!("ip:{}", d.ip)
    } else {
        favorites::normalized_mac(&d.mac).unwrap_or_else(|| d.mac.replace(':', "-").to_uppercase())
    }
}

pub(super) fn csv_value(v: &str) -> String {
    let clean = v.replace(['\n', '\r', '\t', '\0'], " ");
    let prefix = if clean
        .trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}')
        .starts_with(['=', '+', '-', '@'])
    {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", clean.replace('"', "\"\""))
}
fn csv(devices: &[Device], rows: &[usize], when: &str) -> String {
    let mut out=String::from("\u{feff}IP;Modelo;Tipo;MAC;Porta;Máscara;Gateway;Número de série;Firmware;Data do firmware;Inicialização;Origem;Conflito de IP;Fora da sub-rede;Mudança;Última busca;Estado do firmware;Leitura do firmware;Origem do firmware;Apelido;Cliente;Local;Grupos\r\n");
    for &i in rows {
        let d = &devices[i];
        let fields = [
            &d.ip[..],
            &d.model,
            d.detail("kind"),
            &d.mac,
            d.detail("port"),
            d.detail("mask"),
            d.detail("gateway"),
            d.detail("serial"),
            d.detail("firmware"),
            d.detail("date"),
            d.state().0,
            d.detail("origins"),
            if d.conflict() {
                "Possível"
            } else {
                "Não detectado"
            },
            if d.outside { "Sim" } else { "Não" },
            d.detail("change"),
            when,
            d.detail("fw_state"),
            d.detail("fw_time"),
            d.detail("fw_source"),
            d.detail("alias"),
            d.detail("client"),
            d.detail("site"),
            d.detail("groups"),
        ];
        out.push_str(
            &fields
                .into_iter()
                .map(csv_value)
                .collect::<Vec<_>>()
                .join(";"),
        );
        out.push_str("\r\n");
    }
    out
}

impl App {
    pub(super) fn begin_scan(&mut self) {
        self.connectivity = Default::default();
        let link = self.connection();
        self.activity.scope = Some((link.id, link.ip, self.current_range(), self.extras()));
    }
    pub(super) fn current_range(&self) -> Option<(u32, u32)> {
        if self.custom_range {
            workspace::bounds(&self.range_start, &self.range_end)
        } else {
            None
        }
    }
    #[cfg(test)]
    fn update_devices(&mut self, next: Vec<Device>) -> Result<(), String> {
        self.merge_scan(next, false)
    }
    pub(super) fn merge_scan(
        &mut self,
        mut next: Vec<Device>,
        partial: bool,
    ) -> Result<(), String> {
        let (id, ip, range, extra) = self
            .activity
            .scope
            .take()
            .ok_or("Busca sem interface de origem.")?;
        let link = self.connection();
        if id != link.id || ip != link.ip {
            return Err("Interface alterada durante a busca. Busque novamente.".into());
        }
        let compare = self.scanned && range == self.scanned_range && extra == self.scanned_extra;
        if !compare {
            self.activity.before_partial = None;
        }
        if partial && compare && self.activity.before_partial.is_none() {
            self.activity.before_partial = Some(self.devices.clone());
        }
        let old = self.chosen.and_then(|i| self.devices.get(i));
        let mut chosen = None;
        self.activity.absent.clear();
        let pending = std::mem::take(&mut self.activity.unconfirmed);
        let when = now();
        for d in &mut next {
            if !d.detail("firmware").is_empty() {
                d.mark_firmware(&when, &d.source.clone());
            }
        }
        if compare {
            let mut previous = HashMap::new();
            for d in self.devices.iter().chain(&pending) {
                previous.insert((identity(d), d.ip.clone()), d);
            }
            let mut counts = HashMap::new();
            for d in &next {
                *counts.entry(identity(d)).or_insert(0usize) += 1;
            }
            let mut by_id = HashMap::new();
            for d in self.devices.iter().chain(&pending) {
                by_id
                    .entry(identity(d))
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(d));
            }
            for (i, d) in next.iter_mut().enumerate() {
                let key = identity(d);
                let matching = previous.remove(&(key.clone(), d.ip.clone())).or_else(|| {
                    if counts[&key] != 1 {
                        return None;
                    }
                    let item = by_id.get(&key).copied().flatten()?;
                    previous.remove(&(key.clone(), item.ip.clone()))
                });

                if let Some(before) = matching {
                    if different_serial(before.detail("serial"), d.detail("serial")) {
                        continue;
                    }
                    if old.is_some_and(|o| std::ptr::eq(o, before)) {
                        chosen = Some(i);
                    }
                    if favorites::normalized_mac(&d.mac).is_some()
                        && !d.conflict()
                        && !before.blocked()
                        && counts[&key] == 1
                    {
                        if d.model.is_empty() && d.source != "Cache ARP" {
                            d.model.clone_from(&before.model);
                        }
                        for k in ["serial", "kind"] {
                            if d.detail(k).is_empty() && !before.detail(k).is_empty() {
                                d.info.insert(k.into(), before.detail(k).into());
                            }
                        }
                        if d.detail("firmware").is_empty() {
                            before.copy_firmware_history(&mut d.info);
                        }
                    }
                }
            }
            // Compare against the last complete scan even across consecutive partial responses.
            let baseline = self
                .activity
                .before_partial
                .as_deref()
                .unwrap_or(&self.devices);
            let mut reference = HashMap::new();
            let mut unique = HashMap::new();
            for d in baseline {
                let key = identity(d);
                reference.insert((key.clone(), d.ip.clone()), d);
                unique
                    .entry(key)
                    .and_modify(|item| *item = None)
                    .or_insert(Some(d.ip.clone()));
            }
            for d in &mut next {
                let key = identity(d);
                let found = reference.remove(&(key.clone(), d.ip.clone())).or_else(|| {
                    if counts[&key] != 1 {
                        return None;
                    }
                    reference.remove(&(key.clone(), unique.get(&key)?.clone()?))
                });
                let change = match found {
                    None => "Novo".into(),
                    Some(old) if different_serial(old.detail("serial"), d.detail("serial")) => {
                        "Número de série alterado".into()
                    }
                    Some(old) if d.source == "Cache ARP" && old.source != "Cache ARP" => {
                        "Agora só no cache".into()
                    }
                    Some(old) if old.ip != d.ip => format!("IP anterior {}", old.ip),
                    Some(old) if old.source == "Cache ARP" && d.source != "Cache ARP" => {
                        "Voltou a responder".into()
                    }
                    _ => String::new(),
                };
                d.info.remove("change");
                if !change.is_empty() {
                    d.info.insert("change".into(), change);
                }
            }
            if partial {
                self.activity.unconfirmed = previous.into_values().cloned().collect();
                self.activity
                    .unconfirmed
                    .sort_by_key(|d| d.ip.parse::<Ipv4Addr>().ok());
            } else {
                self.activity.absent = reference
                    .values()
                    .map(|d| format!("{}   {}   {}", d.ip, d.model, d.mac))
                    .collect();
                self.activity.absent.sort();
                self.activity.before_partial = None;
            }
        }
        self.clear_ports();
        self.maintenance = Default::default();
        self.password.clear();
        self.url.clear();
        self.chosen = None;
        self.batch = Default::default();
        self.review_login = Default::default();
        self.devices = next;
        self.inventory.observe(&mut self.devices, None, &when);
        self.list.favorites.refresh(&self.devices);
        if let Some(i) = chosen {
            self.select_device(i);
        }
        self.scanned_range = range;
        self.scanned_extra = extra;
        self.scanned = true;
        self.activity.scan_link = link.label();
        self.activity.partial_scan = partial;
        self.activity.refreshed = when;
        Ok(())
    }

    pub(super) fn receive(&mut self, reply: Reply) -> Result<(), String> {
        if self.plan.as_ref().is_some_and(|p|p.running()) && matches!(reply.op.as_str(),"ports"|"apply"|"verify_mac"){self.plan_reply(reply);return Ok(())}
        if matches!(reply.op.as_str(), "encoder_review" | "encoder_apply") {
            self.encoder_reply(reply);
            return Ok(());
        }
        if self.health.as_ref().is_some_and(|h| h.running())
            && matches!(
                reply.op.as_str(),
                "return_status" | "media_check" | "timeline" | "storage_health"
            )
        {
            self.health_reply(reply);
            return Ok(());
        }
        if self.restart.is_some() && matches!(reply.op.as_str(), "return_status" | "media_check") {
            self.restart_reply(reply);
            return Ok(());
        }
        if self.batch.pending() && reply.op != "links" {
            self.batch_reply(reply);
            return Ok(());
        }
        if reply.op == "scan" && self.scan_control.stopped() {
            self.busy.clear();
            self.activity.scope = None;
            self.error = false;
            self.status = if self.scanned {
                "Busca cancelada. Resultados anteriores mantidos."
            } else {
                "Busca cancelada."
            }
            .into();
            let target = std::mem::take(&mut self.activity.target);
            self.activity.record("scan", target, "Cancelada");
            return Ok(());
        }
        let op = reply.op.clone();
        let target = if action(&op).is_some() {
            std::mem::take(&mut self.activity.target)
        } else {
            String::new()
        };
        let cancelled = op == "export_csv"
            && reply
                .result
                .as_ref()
                .is_ok_and(|data| data["file"].is_null());
        let mac = if op == "connectivity" {
            self.connectivity.request()["mac"].as_str().unwrap_or_default().to_owned()
        } else if matches!(op.as_str(), "apply" | "verify_mac") {
            self.verification
                .as_ref()
                .and_then(|p| p["mac"].as_str())
                .unwrap_or("")
                .to_owned()
        } else {
            self.devices
                .iter()
                .find(|d| d.ip == target && !d.blocked())
                .map(|d| d.mac.clone())
                .unwrap_or_default()
        };
        let key = favorites::normalized_mac(&mac).unwrap_or_default();
        let mut serial = self.inventory.known_serial(&key).to_owned();
        let method = self.maintenance.restart_method();
        let unconfirmed = matches!(op.as_str(), "reboot" | "initialize")
            && reply.result.as_ref().is_err_and(|e| !e.before_send);
        let sample = if op=="connectivity" {
            let req=self.connectivity.request();
            if let Some(d)=self.chosen.and_then(|i|self.devices.get(i)){
                serial=d.detail("serial").trim().into();
            }
            reply.result.as_ref().ok().and_then(|v|Sample::capture(&req,v))
        } else {None};
        let result = self.accept_reply(reply);
        let sample=sample.filter(|_|result.is_ok());
        if op == "backup_library" {
            if result.is_err() {
                self.backups.running = false;
            } else if self.backups.running && !self.backups.next.is_empty() {
                self.request("backup_library");
                if self.busy == "backup_library" { return Ok(()); }
                self.backups.running = false;
                return Err(self.status.clone());
            }
        }
        if serial.is_empty() && op != "connectivity" {
            serial = self.inventory.known_serial(&key).to_owned();
        }
        let uncertain = op == "apply"
            && self
                .verification
                .as_ref()
                .is_some_and(|p| p["verifyOnly"] == true);
        let attention = sample.as_ref().is_some_and(Sample::attention) || uncertain
            || result.is_err()
            || (op == "scan" && self.error)
            || (op == "verify_mac" && self.verification.is_some());
        let outcome = if uncertain || unconfirmed {
            "Resultado desconhecido".into()
        } else if result.is_err() {
            "Falha".into()
        } else if cancelled {
            "Cancelada".into()
        } else {
            match op.as_str() {
                "scan" => format!(
                    "{} · {} registros",
                    if self.error { "Parcial" } else { "Concluída" },
                    self.devices.len()
                ),
                "backup_library" | "connectivity" => self.status.clone(),
                "apply" => "Enviada · conferir rede".into(),
                "verify_mac" if self.verification.is_some() => "Pendente".into(),
                "verify_mac" => "Confirmada".into(),
                "firmware" | "restore" | "reboot" => "Solicitação aceita".into(),
                "export_csv" => self
                    .activity
                    .export
                    .as_ref()
                    .map(|(_, n)| format!("{n} registros"))
                    .unwrap_or_default(),
                _ => "Concluída".into(),
            }
        };
        let outcome = if op == "reboot" {
            format!("{method} · {outcome}")
        } else {
            outcome
        };
        if op == "export_csv" {
            self.backups.exporting = false;
            self.activity.exporting_connections = false;
            self.activity.export = None;
            self.activity.exporting_batch = false;
        }
        self.activity
            .record_event(&op, target, &outcome, &mac, &serial, attention, sample);
        result
    }
    pub(super) fn save_inventory(&mut self, data: &Value) -> Result<(), String> {
        let Some(name) = data["file"].as_str() else {
            self.status = "Exportação cancelada.".into();
            return Ok(());
        };
        let path = PathBuf::from(name);
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
        {
            return Err("Escolha um arquivo .csv.".into());
        }
        let (text, n) = self
            .activity
            .export
            .as_ref()
            .ok_or("Inventário indisponível.")?;
        fs::write(path, text).map_err(|e| format!("Falha ao gravar CSV: {e}"))?;
        self.status = format!("CSV salvo · {n} registros · {name}");
        Ok(())
    }
    pub(super) fn export_catalog(&mut self, text: String, n: usize) {
        self.activity.exporting_batch = false;
        self.activity.export = Some((text, n));
        self.request("export_csv");
    }
    pub(super) fn export_rows(&mut self, rows: &[usize]) {
        self.activity.exporting_batch = false;
        self.activity.export = Some((
            csv(&self.devices, rows, &self.activity.refreshed),
            rows.len(),
        ));
        self.request("export_csv");
    }
    pub(super) fn inventory_bar(&mut self, ui: &mut egui::Ui, rows: &[usize]) {
        if !self.activity.refreshed.is_empty() && ui.available_width() > 700. {
            caption(ui, &format!("Última busca · {}", self.activity.refreshed));
        }
        if !self.activity.unconfirmed.is_empty() {
            egui::CollapsingHeader::new(format!(
                "Sem confirmação nesta busca · {}",
                self.activity.unconfirmed.len()
            ))
            .show(ui, |ui| {
                caption(ui, "Dados anteriores. Repita a busca para habilitar ações.");
                egui::ScrollArea::vertical()
                    .id_salt("unconfirmed")
                    .max_height(140.)
                    .show(ui, |ui| {
                        for d in &self.activity.unconfirmed {
                            ui.label(format!("{}   {}   {}", d.ip, d.model, d.mac));
                        }
                    });
            });
        }
        let changed = rows
            .iter()
            .filter(|&&i| !self.devices[i].detail("change").is_empty())
            .count();
        if changed > 0 || !self.activity.absent.is_empty() {
            egui::CollapsingHeader::new(format!(
                "Mudanças · {changed} no filtro · {} ausentes na busca",
                self.activity.absent.len()
            ))
            .show(ui, |ui| {
                for &i in rows {
                    let d = &self.devices[i];
                    if !d.detail("change").is_empty() {
                        ui.label(format!("{}   {}   {}", d.ip, d.mac, d.detail("change")));
                    }
                }
                if !self.activity.absent.is_empty() {
                    caption(
                        ui,
                        "Não encontrados nesta busca. A ausência não confirma desconexão.",
                    );
                    for absent in &self.activity.absent {
                        ui.label(absent);
                    }
                }
            });
        }
    }
    pub(super) fn export_batch(&mut self) {
        if let Some(report) = self.activity.last_batch.clone() {
            self.activity.exporting_batch = true;
            self.activity.export = Some(report);
            self.request("export_csv");
        }
    }
    pub(super) fn history_ui(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Histórico de operações");
        caption(ui, &format!("Perfil de busca · {}", self.profiles.label()));
        ui.horizontal_wrapped(|ui|{
            ui.selectable_value(&mut self.activity.connections_tab,false,"Operações");
            ui.selectable_value(&mut self.activity.connections_tab,true,"Conectividade");
        });
        if self.activity.connections_tab {
            self.activity.clear=false;
            if let Some((csv,n))=self.activity.connection_report(ui) {
                self.activity.exporting_connections=true;
                self.export_catalog(csv,n);
            }
            return;
        }
        self.reports_ui(ui);
        ui.separator();
        let a = &mut self.activity;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Operações · {}", a.events.len()));
            caption(ui, "Até 500 registros · hora local");
            ui.menu_button("Gerenciar", |ui| {
                if ui
                    .add_enabled(
                        !a.events.is_empty(),
                        egui::Button::new(
                            RichText::new("Apagar histórico…").color(Color32::DARK_RED),
                        ),
                    )
                    .clicked()
                {
                    a.clear = true;
                    ui.close_menu();
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut a.search)
                    .hint_text("Buscar no histórico")
                    .desired_width((ui.available_width() - 250.).clamp(160., 360.)),
            )
            .on_hover_text("Data, operação, IP, MAC, série ou resultado");
            ui.toggle_value(&mut a.attention, "Requer atenção");
            if ui.button("Limpar filtros").clicked() {
                a.search.clear();
                a.attention = false;
                a.clear = false;
            }
        });
        if a.clear {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(Color32::DARK_RED,format!("Apagar todo o histórico ({} registros), inclusive os que estão fora do filtro?",a.events.len()));
                if ui.button("Manter histórico").clicked(){a.clear=false;}
                if ui.button("Confirmar exclusão").clicked() {
                    a.events.clear();
                    a.last_batch = None;
                    a.clear = false;
                    a.persist();
                }

            });
        }
        if !a.warning.is_empty() {
            ui.colored_label(Color32::DARK_RED, &a.warning);
        }
        let query = a.search.trim().to_lowercase();
        let mut shown = 0;
        card(ui, |ui| {
            for (index,e) in a.events.iter().enumerate() {
                if (a.attention && !e.requires_attention())
                    || ![&e.when, &e.action, &e.target, &e.result, &e.mac, &e.serial]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&query))
                {
                    continue;
                }
                if shown > 0 {
                    ui.separator();
                }
                shown += 1;
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(&e.when);
                    ui.strong(&e.action);
                    if !e.mac.is_empty() {
                        ui.monospace(&e.mac);
                        if !e.serial.is_empty() {
                            caption(ui, &e.serial);
                        }
                    }
                    if !e.target.is_empty() {
                        ui.label(&e.target);
                    }
                    let color = if e.result.starts_with("Falha") {
                        Color32::DARK_RED
                    } else if e.requires_attention() {
                        NEW_DEVICE
                    } else {
                        SLATE
                    };
                    ui.colored_label(color, &e.result);
                    if matches!(e.action.as_str(),"Vídeo e cartão"|"Eventos e agenda"|"Cartões e discos") {
                        let target=health::match_device(&self.devices,&e.mac,&e.serial);
                        if ui.add_enabled(target.is_some() && self.busy.is_empty(),egui::Button::new("Verificar novamente")).on_disabled_hover_text("Aguarde a operação ou atualize a busca para confirmar MAC e série.").clicked(){
                            self.health=target.cloned().map(|d|if e.action=="Cartões e discos"{health::Check::disks(d)}else if e.action=="Eventos e agenda"{health::Check::events(d)}else{health::Check::new(d)});
                        }
                    }
                });
                a.connection_details(ui,index);
            }
            if shown == 0 {
                caption(
                    ui,
                    if a.events.is_empty() {
                        "Nenhuma operação registrada."
                    } else {
                        "Nenhum resultado. Limpe os filtros para ver todo o histórico."
                    },
                );
            }
        });
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn missing_camera_fields() {
        let mut d = device(1, 11);
        d.info.clear();
        let absent = missing_details(&d);
        assert!(absent.contains(&"Versão do firmware") && absent.contains(&"Número de série"));
        assert!(absent.contains(&"Data do firmware"));
        assert!(!absent.contains(&"Versão") && !absent.contains(&"Data da versão"));
        d.info.insert("date".into(), "2026-01-01".into());
        assert!(!missing_details(&d).contains(&"Data do firmware"));
        assert!(!absent.contains(&"Origem") && !absent.contains(&"MAC"));
        d.info.insert("serial".into(), "ABC".into());
        assert!(!missing_details(&d).contains(&"Número de série"));
    }
    #[test]
    fn cancellation_discards_even_a_completed_scan() {
        let mut a = setup();
        let previous = a.devices[0].ip.clone();
        let when = a.activity.refreshed.clone();
        a.busy = "scan".into();
        a.begin_scan();
        a.scan_control.stop();
        a.receive(Reply {
            op: "scan".into(),
            result: Ok(json!({"devices":[],"warnings":[]})),
        })
        .unwrap();
        assert_eq!(a.devices[0].ip, previous);
        assert_eq!(a.activity.refreshed, when);
        assert!(a.busy.is_empty() && a.activity.scope.is_none());
        assert_eq!(a.activity.events[0].result, "Cancelada");
        a.scan_control.begin();
        a.begin_scan();
        a.receive(Reply {
            op: "scan".into(),
            result: Ok(json!({"devices":[],"warnings":[]})),
        })
        .unwrap();
        assert!(a.devices.is_empty());
    }
    #[test]
    fn legacy_and_structured_results() {
        for (msg, expected) in [
            ("Resultado desconhecido", true),
            ("Retorno do painel não confirmado no prazo.", true),
            ("Componente indisponível.", true),
            ("Sem confirmação", true),
            ("Falha · Mosaico", true),
            ("Pendente", true),
            ("Concluída", false),
            (
                "Consulta interrompida. Verifique a interface e o painel.",
                true,
            ),
            ("Espera encerrada pelo usuário.", true),
            ("Painel voltou a responder após indisponibilidade.", false),
        ] {
            let event: Event =
                serde_json::from_value(json!({"when":"","action":"","target":"","result":msg}))
                    .unwrap();
            assert_eq!(event.requires_attention(), expected, "{msg}");
        }
        let mut a = Activity::from_path(None);
        a.record_classified("return_status", "".into(), "Texto alterado", "", "", true);
        let event: Event =
            serde_json::from_slice(&serde_json::to_vec(&a.events[0]).unwrap()).unwrap();
        assert!(event.requires_attention());
    }
    #[test]
    fn attention_results() {
        assert!(needs_attention("Parcial · 2"));
        assert!(needs_attention("Falha"));
        assert!(!needs_attention("Imagem recebida"));
    }
    #[test]
    fn regression551_identity() {
        let mut a = setup();
        details(&mut a, json!({"serial":"A","firmware":"VA"})).unwrap();
        a.clear_link();
        a.begin_scan();
        a.update_devices(vec![device(1, 11)]).unwrap();
        assert_eq!(a.devices[0].detail("serial"), "");
        assert!(details(&mut a, json!({"serial":"B"})).is_err());
        let d = &a.devices[0];
        assert!(!a.info_ready && d.blocked());
        assert_eq!(a.inventory.known_serial(&d.mac), "A");
        assert!(!csv(&a.devices, &[0], "now").contains("VA"));
        for key in [
            "firmware",
            "date",
            "fw_source",
            "fw_time",
            "alias",
            "client",
        ] {
            assert_eq!(d.detail(key), "");
        }
    }
    #[test]
    fn regression551_mismatch_access() {
        let mut a = setup();
        details(&mut a, json!({"serial":"A"})).unwrap();
        a.clear_link();
        a.begin_scan();
        let mut d = device(1, 11);
        d.info.insert("serial".into(), "B".into());
        a.update_devices(vec![d]).unwrap();
        a.select_device(0);
        assert!(!a.devices[0].detail("inventory_issue").is_empty());
        let (tx, rx) = std::sync::mpsc::channel();
        a.bridge.tx = tx;
        for op in [
            "maintenance_identity",
            "panel",
            "apply",
            "model",
            "ports",
            "details",
        ] {
            a.details = Some(0);
            a.request(op);
            assert!(rx.try_recv().is_err());
        }
        a.open_preview(0);
        assert!(a.preview.is_none());
        a.request("reconcile");
        assert!(rx.try_recv().is_err());
        a.review_login = ("review".into(), "sample".into());
        a.request("reconcile");
        let r = rx.try_recv().unwrap();
        assert_eq!(r["op"], "reconcile");
        assert!(a.review_login.1.is_empty());
        a.receive(Reply {
            op: "reconcile".into(),
            result: Ok(json!({"ip":"10.0.0.11","serial":"B"})),
        })
        .unwrap();
        assert!(a.devices[0].blocked());
        assert_eq!(a.inventory.known_serial(&a.devices[0].mac), "A");
        a.chosen = None;
        a.url = "http://10.0.0.11:80/".into();
        a.request("ports");
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn regression551_history() {
        let path = temp("json");
        let mut a = Activity::from_path(Some(path.clone()));
        let mut b = Activity::from_path(Some(path.clone()));
        a.record("scan", "A".into(), "ok");
        b.record("scan", "B".into(), "ok");
        let c = Activity::from_path(Some(path.clone()));
        fs::remove_file(path).unwrap();
        assert_eq!(c.events.len(), 2);
        assert_eq!(c.events[0].target, "B");
        assert!(b.warning.is_empty());
    }
    #[test]
    fn regression551_uncertain() {
        let mut a = setup();
        a.verification =
            Some(json!({"mac":a.devices[0].mac,"op":"verify_mac","address":"10.0.0.20"}));
        assert!(a
            .receive(Reply {
                op: "apply".into(),
                result: Err("Tempo esgotado. Resultado desconhecido.".into())
            })
            .is_err());
        let p = a.verification.as_ref().unwrap();
        assert_eq!(p["verifyOnly"], true);
        assert!(p.get("password").is_none());
        assert_eq!(a.activity.events[0].result, "Resultado desconhecido");
        assert!(a
            .receive(Reply {
                op: "apply".into(),
                result: Err(bridge::Failure::rejected("ocupado".into()))
            })
            .is_err());
        assert!(a.verification.is_none());
        assert_eq!(a.activity.events[0].result, "Falha");
    }
    #[test]
    fn regression551_selection() {
        let mut a = setup();
        details(&mut a, json!({"serial":"A"})).unwrap();
        a.details = None;
        a.select_device(0);
        a.begin_scan();
        let mut d = device(1, 11);
        d.info.insert("serial".into(), "B".into());
        a.update_devices(vec![d]).unwrap();
        assert!(!a.devices[0].detail("inventory_issue").is_empty());
        assert!(a.chosen.is_none());
    }
    use super::*;
    fn device(id: u8, n: u8) -> Device {
        Device {
            ip: format!("10.0.0.{n}"),
            mac: format!("02-00-00-00-00-{id:02X}"),
            model: format!("Modelo {id}"),
            source: "SDK".into(),
            web: format!("http://10.0.0.{n}/"),
            onvif: format!("http://10.0.0.{n}/onvif"),
            outside: false,
            info: Default::default(),
        }
    }
    fn setup() -> App {
        let mut app = App::with_bridge(Bridge {
            tx: std::sync::mpsc::channel().0,
            rx: std::sync::mpsc::channel().1,
        });
        app.begin_scan();
        app.update_devices(vec![device(1, 11), device(2, 12)])
            .unwrap();
        app.select_device(0);
        app
    }
    #[test]
    fn web_verification_reuses_auth_without_saving_password() {
        let mut a = setup();
        let (tx, rx) = std::sync::mpsc::channel();
        a.bridge.tx = tx;
        a.links.push(Link {
            id: "demo".into(),
            ip: "10.0.0.9".into(),
            up: true,
            ..Default::default()
        });
        a.user = "test".into();
        a.password = "sample".into();
        a.verification = Some(
            json!({"op":"verify_mac","adapter":"demo","mode":"web","token":"eth0","address":"10.0.0.13","mac":a.devices[0].mac}),
        );
        a.request("verify_after_apply");
        let cmd = rx.try_recv().unwrap();
        assert_eq!(cmd["password"], "sample");
        assert_eq!(cmd["token"], "eth0");
        assert!(a.verification.as_ref().unwrap().get("password").is_none());
        a.retry_password = "fresh".into();
        a.request("verify_mac");
        assert_eq!(rx.try_recv().unwrap()["password"], "fresh");
        assert!(a.retry_password.is_empty());
    }
    #[test]
    fn sdk_network_rejects_ambiguous_or_missing_identity() {
        let mut app = setup();
        app.links.push(Link {
            id: "test".into(),
            ip: "192.0.2.3".into(),
            up: true,
            ..Default::default()
        });
        app.devices[0].info.insert("serial".into(), "SIM".into());
        assert!(!app.sdk_interface_available());
        app.devices[0].outside = true;
        assert!(app.sdk_interface_available());
        app.devices[0]
            .info
            .insert("initialization".into(), "new".into());
        assert!(!app.sdk_interface_available());
        app.devices[0]
            .info
            .insert("initialization".into(), "ready".into());
        app.devices[0]
            .info
            .insert("inventory_issue".into(), "duplicate".into());
        assert!(!app.sdk_interface_available());
        app.devices[0].info.remove("inventory_issue");
        app.devices[0].source = "Cache ARP".into();
        assert!(!app.sdk_interface_available());
        app.devices[0].source = "SDK".into();
        let (tx, rx) = std::sync::mpsc::channel();
        app.bridge.tx = tx;
        app.user = "test".into();
        app.password = "sample".into();
        app.request("web_ports");
        let r = rx.try_recv().unwrap();
        assert_eq!(r["op"], "ports");
        assert!(r["sdkNetwork"].is_null());
        assert_eq!(r["mode"], "web");
    }
    #[test]
    fn sdk_network_review_send_and_readback() {
        let mut app = setup();
        let (tx, rx) = std::sync::mpsc::channel();
        app.bridge.tx = tx;
        app.links.push(Link {
            id: "test".into(),
            ip: "192.0.2.3".into(),
            up: true,
            ..Default::default()
        });
        app.devices[0].info.insert("serial".into(), "SIM".into());
        app.devices[0].outside = true;
        app.user.clear();
        app.password.clear();
        assert!(app.sdk_interface_available());
        app.request("ports");
        let request = rx.try_recv().unwrap();
        assert_eq!(request["op"], "ports");
        assert_eq!(request["sdkNetwork"], true);
        assert!(request["user"].is_null());
        assert!(request["password"].is_null());
        let mac = app.devices[0].mac.clone();
        app.accept_reply(Reply{op:"ports".into(),result:Ok(json!([{"token":"sdk:test","mac":mac,"label":"SDK","address":"10.0.0.11","prefix":24,"gateway":"10.0.0.1","dhcp":false,"multiple":false}]))}).unwrap();
        assert!(app.edit_access);
        app.gateway = "192.0.2.1".into();
        app.address = "192.0.2.8".into();
        app.request("apply");
        assert!(rx.try_recv().is_err());
        app.user = "test".into();
        app.password = "sample".into();
        let mut cached = device(1, 8);
        cached.ip = app.address.clone();
        cached.source = "Cache ARP".into();
        app.devices.push(cached);
        app.request("apply");
        let write = rx.try_recv().unwrap();
        assert_eq!(write["serial"], "SIM");
        assert_eq!(write["sdkNetwork"], true);
        assert_eq!(write["token"], "sdk:test");
        assert!(!write["occupied"]
            .as_array()
            .unwrap()
            .contains(&write["address"]));
        app.accept_reply(Reply {
            op: "apply".into(),
            result: Ok(json!({"mac":mac,"reboot":false,"uncertain":false})),
        })
        .unwrap();
        let verify = rx.try_recv().unwrap();
        assert_eq!(verify["op"], "verify_mac");
        assert_eq!(verify["token"], "sdk:test");
        assert_eq!(verify["gateway"], "192.0.2.1");
        assert_eq!(verify["mode"], "web");
    }
    #[test]
    fn occupied_destination_never_queued() {
        let mut app = setup();
        let (tx, rx) = std::sync::mpsc::channel();
        app.bridge.tx = tx;
        app.links.push(Link {
            id: "demo".into(),
            ip: "10.0.0.9".into(),
            up: true,
            ..Default::default()
        });
        app.ports = vec![Port {
            mac: app.devices[0].mac.clone(),
            token: "eth0".into(),
            label: "net".into(),
            address: "10.0.0.11".into(),
            prefix: Some(24),
            gateway: Some("10.0.0.1".into()),
            dhcp: Some(false),
            multiple: false,
        }];
        app.select_port(0);
        assert!(app.destination_error(&app.ports[0]).is_none());
        for ip in ["10.0.0.12", "10.0.0.9"] {
            app.address = ip.into();
            app.request("apply");
            assert!(rx.try_recv().is_err() && app.error && app.verification.is_none());
        }
        app.devices[1].source = "Cache ARP".into();
        app.address = "10.0.0.12".into();
        assert!(app
            .destination_error(&app.ports[0])
            .unwrap()
            .contains("ARP"));
        app.dhcp = true;
        assert!(app.destination_error(&app.ports[0]).is_none());
        app.dhcp = false;
        app.address = "10.0.0.23".into();
        app.request("apply");
        let req = rx.try_recv().unwrap();
        assert_eq!(req["occupied"], json!(["10.0.0.11", "10.0.0.12"]));
        assert_eq!(req["mac"], "02-00-00-00-00-01");
        let p = app.verification.as_ref().unwrap();
        assert_eq!(p["mac"], req["mac"]);
        assert_eq!(p["previous"], "10.0.0.11");
        assert!(app
            .receive(Reply {
                op: "apply".into(),
                result: Ok(json!({"uncertain":true,"reboot":false}))
            })
            .is_err());
        assert!(rx.try_recv().is_err());
        app.retry_password = "sample".into();
        app.request("verify_mac");
        let check = rx.try_recv().unwrap();
        assert_eq!(check["op"], "verify_mac");
        assert_eq!(check["verifyOnly"], true);
        assert!(app.verification.as_ref().unwrap().get("password").is_none());
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn concurrent_history_and_stale_clear() {
        let path = temp("json");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let threads = ["A", "B"].map(|target| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut state = Activity::from_path(Some(path));
                barrier.wait();
                for i in 0..10 {
                    state.record("scan", format!("{target}{i}"), "ok");
                }
                assert!(state.warning.is_empty());
            })
        });
        for t in threads {
            t.join().unwrap();
        }
        let mut stale = Activity::from_path(Some(path.clone()));
        assert_eq!(stale.events.len(), 20);
        assert_eq!(
            stale
                .events
                .iter()
                .map(|e| &e.target)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            20
        );
        Activity::from_path(Some(path.clone())).record("scan", "C".into(), "ok");
        stale.events.clear();
        stale.persist();
        assert_eq!(stale.events.len(), 21);
        assert!(!stale.warning.is_empty());
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_file(path).unwrap();
    }
    fn details(app: &mut App, fields: Value) -> Result<(), String> {
        app.details = Some(0);
        app.receive(Reply {
            op: "details".into(),
            result: Ok(json!({"ip":"10.0.0.11","fields":fields})),
        })
    }
    #[test]
    fn mismatched_identity_is_not_merged() {
        for fields in [
            json!({"mac":"02-00-00-00-00-99","model":"wrong"}),
            json!({"serial":"S2","model":"wrong"}),
        ] {
            let mut a = setup();
            a.devices[0].info.insert("serial".into(), "S1".into());
            assert!(details(&mut a, fields).is_err());
            assert!(!a.info_ready && a.devices[0].conflict());
            assert_eq!(a.devices[0].mac, "02-00-00-00-00-01");
            assert_eq!(a.devices[0].detail("serial"), "S1");
            assert_eq!(a.devices[0].model, "Modelo 1");
        }
        let mut a = setup();
        details(&mut a, json!({"mac":"02:00:00:00:00:01","serial":"S1"})).unwrap();
        assert!(a.info_ready && !a.devices[0].conflict());
    }
    #[test]
    fn changed_filter_survives_partial_scans() {
        let mut app = setup();
        for partial in [true, true, false] {
            app.begin_scan();
            app.merge_scan(vec![device(1, 21), device(3, 13)], partial)
                .unwrap();
            assert_eq!(app.devices[0].detail("change"), "IP anterior 10.0.0.11");
            assert_eq!(app.devices[1].detail("change"), "Novo");
            assert_eq!(app.activity.absent.is_empty(), partial);
        }
        app.begin_scan();
        app.update_devices(vec![device(1, 21), device(3, 13)])
            .unwrap();
        assert!(app.devices.iter().all(|d| d.detail("change").is_empty()));
    }
    #[test]
    fn partial_scan_recovers_without_false_absences() {
        let mut app = setup();
        for _ in 0..2 {
            app.begin_scan();
            app.receive(Reply {
                op: "scan".into(),
                result: Ok(json!({"devices":[],"warnings":["timeout"]})),
            })
            .unwrap();
            assert!(
                app.devices.is_empty() && app.chosen.is_none() && app.activity.absent.is_empty()
            );
            assert_eq!(app.activity.unconfirmed.len(), 2);
        }
        app.begin_scan();
        app.merge_scan(vec![device(1, 11)], true).unwrap();
        assert_eq!(app.activity.unconfirmed.len(), 1);
        app.begin_scan();
        app.update_devices(vec![device(1, 11), device(2, 12)])
            .unwrap();
        assert!(app.activity.unconfirmed.is_empty() && app.activity.absent.is_empty());
        assert_eq!(app.devices[1].detail("change"), "");
    }
    #[test]
    fn firmware_history_in_csv_and_invalidation() {
        let mut a = setup();
        details(
            &mut a,
            json!({"serial":"S1","firmware":"V1","date":"2026-01-02"}),
        )
        .unwrap();
        let stamp = a.devices[0].detail("fw_time").to_owned();
        assert!(!stamp.is_empty());
        let mut cached = device(1, 11);
        cached.source = "Cache ARP".into();
        a.begin_scan();
        a.update_devices(vec![cached]).unwrap();
        a.begin_scan();
        a.update_devices(vec![device(1, 11)]).unwrap();
        let text = csv(&a.devices, &[0], "today");
        for value in [
            "V1",
            "2026-01-02",
            "Última versão conhecida",
            "Painel web",
            &stamp,
        ] {
            assert!(text.contains(value));
        }
        details(&mut a, json!({"firmware":"V2"})).unwrap();
        assert_eq!(a.devices[0].detail("date"), "");
        assert_eq!(a.devices[0].detail("firmware"), "V2");
        a.receive(Reply {
            op: "firmware".into(),
            result: Ok(json!({})),
        })
        .unwrap();
        assert_eq!(a.devices[0].detail("firmware"), "");
        assert_eq!(a.devices[0].detail("fw_time"), "");
    }
    #[test]
    fn web_defaults_and_manual_protocol() {
        let mut app = setup();
        assert!(app.web);
        assert_eq!(app.url, app.devices[0].web);
        let (tx, rx) = std::sync::mpsc::channel();
        app.bridge.tx = tx;
        app.request("model");
        let request = rx.try_recv().unwrap();
        assert_eq!(request["mode"], "web");
        assert_eq!(request["url"], app.devices[0].web);
        app.busy.clear();
        app.set_protocol(false);
        assert_eq!(app.url, app.devices[0].onvif);
        app.password = "temporary".into();
        app.enter_configuration();
        assert!(app.web && app.password.is_empty());
        app.set_protocol(false);
        app.select_device(1);
        assert!(app.web);
        assert_eq!(app.url, app.devices[1].web);
    }
    fn temp(ext: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "ethernet-test-{}-{}.{ext}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    #[test]
    fn refresh_preserves_selection_and_scope() {
        let mut app = setup();
        app.map_view = true;
        app.list.query = "Modelo".into();
        app.list.descending = true;
        app.begin_scan();
        app.update_devices(vec![device(3, 11), device(1, 20)])
            .unwrap();
        assert_eq!(app.chosen, Some(1));
        assert!(app.url.contains("10.0.0.20"));
        assert_eq!(app.devices[0].detail("change"), "Novo");
        assert_eq!(app.devices[1].detail("change"), "IP anterior 10.0.0.11");
        assert_eq!(app.activity.absent.len(), 1);
        assert!(app.map_view && app.list.descending && app.list.query == "Modelo");
        let mut cached = device(1, 20);
        cached.source = "Cache ARP".into();
        app.begin_scan();
        app.update_devices(vec![cached]).unwrap();
        assert_eq!(app.devices[0].detail("change"), "Agora só no cache");
        app.custom_range = true;
        app.range_start = "10.0.0.1".into();
        app.range_end = "10.0.0.99".into();
        app.begin_scan();
        app.update_devices(vec![device(4, 19)]).unwrap();
        assert!(app.activity.absent.is_empty() && app.chosen.is_none());
        assert_eq!(app.devices[0].detail("change"), "");
    }
    #[test]
    fn failed_search_keeps_previous_results() {
        let mut app = setup();
        app.begin_scan();
        assert!(app
            .receive(Reply {
                op: "scan".into(),
                result: Err("test".into())
            })
            .is_err());
        assert_eq!(app.devices.len(), 2);
        assert_eq!(app.chosen, Some(0));
        assert_eq!(app.activity.events[0].result, "Falha");
    }
    #[test]
    fn export_stays_in_ui_and_cancel_releases_selection() {
        let mut app = setup();
        let (tx, rx) = std::sync::mpsc::channel();
        app.bridge.tx = tx;
        app.export_rows(&[0]);
        assert!(rx.try_recv().is_err());
        assert_eq!(app.busy, "export_csv");
        assert_eq!(app.activity.export.as_ref().unwrap().1, 1);
        app.receive(Reply {
            op: "export_csv".into(),
            result: Ok(json!({"file":null})),
        })
        .unwrap();
        assert!(app.busy.is_empty() && app.activity.export.is_none());
        assert_eq!(app.status, "Exportação cancelada.");
    }
    #[test]
    fn filtered_csv_roundtrip() {
        let mut app = setup();
        app.devices.push(device(3, 15));
        app.devices[0].model = "  =câmera;\"A\"".into();
        app.devices[2].model = "Câmera B".into();
        app.devices[2]
            .info
            .insert("password".into(), "private".into());
        app.list.query = "câmera".into();
        app.list.descending = true;
        let rows = app.list.rows(&app.devices);
        let content = csv(&app.devices, &rows, "2026-12-15");
        app.activity.export = Some((content, rows.len()));
        let path = temp("csv");
        app.receive(Reply {
            op: "export_csv".into(),
            result: Ok(json!({"file":path})),
        })
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert!(text.starts_with("\u{feff}IP;Modelo;"));
        assert_eq!(text.lines().count(), 3);
        assert!(text.lines().nth(1).unwrap().contains("10.0.0.15"));
        assert!(text.contains("'  =câmera;\"\"A\"\""));
        assert!(!text.contains("private") && !text.contains("10.0.0.12"));
    }
    #[test]
    fn device_history_separates_reused_addresses_and_serials() {
        let file = temp("json");
        let mut a = Activity::from_path(Some(file.clone()));
        for (mac, sn, ip) in [
            ("02:00:00:00:00:01", "A", "10.0.0.3"),
            ("02-00-00-00-00-01", "A", "10.0.0.4"),
            ("02-00-00-00-00-02", "C", "10.0.0.3"),
            ("02-00-00-00-00-01", "B", "10.0.0.4"),
        ] {
            a.record_for("details", ip.into(), "ok", mac, sn);
        }
        let b = Activity::from_path(Some(file.clone()));
        assert_eq!(
            b.for_camera("02-00-00-00-00-01", "A")
                .map(|e| e.target.as_str())
                .collect::<Vec<_>>(),
            ["10.0.0.4", "10.0.0.3"]
        );
        fs::remove_file(file.with_extension("lock")).unwrap();
        fs::remove_file(file).unwrap();
    }
    #[test]
    fn limited_history_without_credentials() {
        let mut app = setup();
        for _ in 0..502 {
            app.activity.record("scan", String::new(), "Concluída");
        }
        assert_eq!(app.activity.events.len(), 500);
        let path = temp("json");
        app.activity.path = Some(path.clone());
        app.activity.begin("details",&json!({"url":"http://10.0.0.8:80/path?token=secret","password":"secret","user":"private"}));
        let _ = app.receive(Reply {
            op: "details".into(),
            result: Err("secret".into()),
        });
        let text = fs::read_to_string(&path).unwrap();
        let mut saved = Activity::from_path(Some(path.clone()));
        assert_eq!(saved.events.len(), 500);
        assert_eq!(saved.events[0].target, "10.0.0.8");
        assert!(!text.contains("secret") && !text.contains("private"));
        saved.events.clear();
        saved.persist();
        let cleared = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(cleared, "[]");
    }
}
