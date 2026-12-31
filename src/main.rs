#![windows_subsystem = "windows"]
mod activity;
mod batch;
mod bridge;
mod credentials;
mod csv_dialog;
mod device_list;
mod display;
mod favorites;
mod firewall;
mod inventory;
mod ip_picker;
mod startup;
mod updater;
use device_list::{DeviceList, SortBy};
mod encoder;
mod health;
mod maintenance;
mod network_check;
mod connectivity;
mod backup_library;
mod navigation;
mod profiles;
mod plan;
mod monitor;
mod range_plan;
mod reports;
mod restart;
mod review;
mod runtime;
mod storage;
mod timeline;
mod video;
mod workspace;
use bridge::{Bridge, Reply};
use eframe::egui::{self, Color32, RichText, Vec2};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const DEFAULT_WEB: bool = true;
fn form_field(ui: &mut egui::Ui, label: &str, value: &mut String, secret: bool) -> bool {
    caption(ui, label);
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .password(secret)
            .margin(egui::Margin::symmetric(8, 7)),
    )
    .changed()
}
fn login_fields(ui: &mut egui::Ui, label: &str, user: &mut String, password: &mut String) -> bool {
    let mut changed = false;
    ui.columns(2, |cols| {
        changed |= form_field(&mut cols[0], label, user, false);
        changed |= form_field(&mut cols[1], "Senha", password, true);
    });
    changed
}
fn form_step(ui: &mut egui::Ui, step: &str, title: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(25., 25.), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 12., DARK_GREEN);
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            step,
            egui::FontId::proportional(14.),
            Color32::WHITE,
        );
        ui.heading(title);
    });
}
fn protocol_selector(ui: &mut egui::Ui, web: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(web, true, "Painel web (CGI)");
        ui.selectable_value(web, false, "ONVIF");
    });
}
const NEW_DEVICE: Color32 = Color32::from_rgb(166, 86, 0);
const GREEN: Color32 = Color32::from_rgb(0, 168, 75);
const INK: Color32 = Color32::from_rgb(51, 51, 51);
const SLATE: Color32 = Color32::from_rgb(92, 101, 118);
const WALL: Color32 = Color32::from_rgb(247, 247, 247);
const BORDER: Color32 = Color32::from_rgb(212, 214, 219);
const SELECT: Color32 = Color32::from_rgb(228, 246, 236);
const DARK_GREEN: Color32 = Color32::from_rgb(0, 111, 51);

#[derive(Clone, Default, PartialEq, Deserialize)]
struct Link {
    #[serde(default)]
    mask: String,
    #[serde(default)]
    routers: Vec<String>,
    id: String,
    name: String,
    description: String,
    wireless: bool,
    up: bool,
    ip: String,
}
impl Link {
    fn wifi_notice(&self) -> Option<&'static str> {
        match (self.wireless, self.up, self.ip.is_empty()) {
            (true, false, _) => Some(
                "Wi-Fi desconectado. Conecte-se à rede Wi-Fi das câmeras antes de iniciar a busca.",
            ),
            (true, true, true) => Some(
                "Wi-Fi conectado. Aguarde a atribuição de um endereço IPv4 para iniciar a busca.",
            ),
            _ => None,
        }
    }
    fn usable(&self) -> bool {
        self.up && !self.ip.is_empty()
    }
    fn label(&self) -> String {
        format!(
            "{}   ·   {}",
            self.name,
            if self.ip.is_empty() {
                if self.wireless && !self.up {
                    "Desconectado"
                } else if self.wireless {
                    "Wi-Fi sem IPv4"
                } else {
                    self.description.as_str()
                }
            } else {
                self.ip.as_str()
            }
        )
    }
}
#[derive(Clone, Deserialize)]
struct Device {
    info: std::collections::BTreeMap<String, String>,
    ip: String,
    mac: String,
    model: String,
    source: String,
    onvif: String,
    web: String,
    outside: bool,
}
#[derive(Clone, Deserialize)]
struct Port {
    mac: String,
    token: String,
    label: String,
    address: String,
    prefix: Option<u8>,
    gateway: Option<String>,
    dhcp: Option<bool>,
    multiple: bool,
}
#[derive(Deserialize)]
struct Scan {
    devices: Vec<Device>,
    warnings: Vec<String>,
}
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Discovery,
    Configuration,
    Maintenance,
    Credentials,
    History,
    Inventory,
    Batch,
}

struct App {
    monitor: monitor::Monitor,
    plan: Option<plan::Plan>,
    updates: updater::Updates,
    picker: ip_picker::Picker,
    display: display::Scale,
    firewall: firewall::Panel,
    review: review::Review,
    profiles: profiles::Profiles,
    inventory: inventory::Inventory,
    batch: batch::Batch,
    preview: Option<video::Preview>,
    mosaic: Option<video::Mosaic>,
    activity: activity::Activity,
    vault: credentials::Vault,
    map_view: bool,
    dense_list: bool,
    scanned_range: Option<(u32, u32)>,
    list: DeviceList,
    maintenance: maintenance::Form,
    backups: backup_library::Library,
    connectivity: connectivity::State,
    encoder: Option<encoder::Editor>,
    health: Option<health::Check>,
    restart_login: Option<(String, String)>,
    restart: Option<restart::Watch>,
    conflict_view: Option<String>,
    details: Option<usize>,
    review_login: (String, String),
    info_user: String,
    info_password: String,
    info_status: String,
    info_ready: bool,
    bridge: Bridge,
    scan_control: bridge::ScanControl,
    scan_start: Instant,
    links: Vec<Link>,
    link: usize,
    devices: Vec<Device>,
    chosen: Option<usize>,
    page: Page,
    web: bool,
    url: String,
    user: String,
    password: String,
    ports: Vec<Port>,
    edit_access: bool,
    port: Option<usize>,
    address: String,
    mask: String,
    gateway: String,
    dhcp: bool,
    verification: Option<Value>,
    retry_user: String,
    retry_password: String,
    discard_pending: bool,
    confirm: bool,
    busy: String,
    polling: bool,
    last_poll: Instant,
    status: String,
    error: bool,
    scanned: bool,
    include_local: bool,
    more_ranges: Vec<range_plan::Row>,
    scanned_extra: range_plan::Extras,
    custom_range: bool,
    range_start: String,
    range_end: String,
    range_end_edited: bool,
}
impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        navigation::style(&cc.egui_ctx);
        let control = bridge::ScanControl::default();
        let mut app = Self::with_bridge(Bridge::new(control.clone()));
        app.display = display::Scale::load();
        app.updates = updater::Updates::load();
        app.firewall.enabled = true;
        app.scan_control = control;
        app.activity = activity::Activity::open();
        app.profiles = profiles::Profiles::open();
        app.list.favorites = favorites::Favorites::open();
        app.inventory = inventory::Inventory::open(&app.list.favorites);
        app
    }
    fn with_bridge(bridge: Bridge) -> Self {
        Self {
            monitor: Default::default(),
            plan: None,
            picker: Default::default(),
            display: Default::default(),
            updates: Default::default(),
            firewall: Default::default(),
            scan_control: Default::default(),
            scan_start: Instant::now(),
            review: Default::default(),
            profiles: Default::default(),
            batch: Default::default(),
            inventory: Default::default(),
            preview: None,
            mosaic: None,
            activity: Default::default(),
            vault: Default::default(),
            map_view: false,
            dense_list: true,
            scanned_range: None,
            list: Default::default(),
            maintenance: Default::default(),
            backups: Default::default(),
            connectivity: Default::default(),
            encoder: None,
            health: None,
            restart_login: None,
            restart: None,
            conflict_view: None,
            details: None,
            review_login: Default::default(),
            info_user: String::new(),
            info_password: String::new(),
            info_status: String::new(),
            info_ready: false,
            bridge,
            links: vec![],
            link: 0,
            devices: vec![],
            chosen: None,
            page: Page::Discovery,
            web: DEFAULT_WEB,
            url: String::new(),
            user: String::new(),
            password: String::new(),
            ports: vec![],
            edit_access: false,
            port: None,
            address: String::new(),
            mask: String::new(),
            gateway: String::new(),
            dhcp: false,
            verification: None,
            retry_user: String::new(),
            retry_password: String::new(),
            discard_pending: false,
            confirm: false,
            busy: String::new(),
            polling: false,
            last_poll: Instant::now() - Duration::from_secs(5),
            status: "Consultando interfaces de rede…".into(),
            error: false,
            scanned: false,
            include_local: false,
            more_ranges: Vec::new(),
            scanned_extra: Default::default(),
            custom_range: false,
            range_start: String::new(),
            range_end: String::new(),
            range_end_edited: false,
        }
    }
    fn connection(&self) -> Link {
        self.links.get(self.link).cloned().unwrap_or_default()
    }
    fn clear_ports(&mut self) {
        self.picker.close();
        self.ports.clear();
        self.edit_access = false;
        self.port = None;
        self.confirm = false;
    }
    fn clear_link(&mut self) {
        self.connectivity=Default::default();
        self.set_protocol(DEFAULT_WEB);
        self.batch = Default::default();
        self.preview = None;
        self.mosaic = None;
        self.activity.reset_view();
        self.inventory.reset_live();
        self.review_login = Default::default();
        self.vault.reset();
        self.maintenance = Default::default();
        self.conflict_view = None;
        self.details = None;
        self.info_password.clear();
        self.retry_password.clear();
        self.discard_pending = false;
        self.devices.clear();
        self.chosen = None;
        self.url.clear();
        self.clear_ports();
        self.scanned_extra = Default::default();
        self.scanned_range = None;
        self.password.clear();
        self.scanned = false;
    }
    fn select_device(&mut self, i: usize) {
        self.connectivity=Default::default();
        self.review_login = Default::default();
        self.vault.reset();
        self.maintenance = Default::default();
        self.chosen = Some(i);
        self.set_protocol(DEFAULT_WEB);
        self.url = if self.web {
            self.devices[i].web.clone()
        } else {
            self.devices[i].onvif.clone()
        };
        self.password.clear();
        self.clear_ports();
    }
    fn set_protocol(&mut self, web: bool) {
        if self.web == web {
            return;
        }
        self.web = web;
        self.user.clear();
        self.password.clear();
        self.clear_ports();
        if let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) {
            self.url = if web { d.web.clone() } else { d.onvif.clone() };
        }
    }
    fn enter_configuration(&mut self) {
        self.set_protocol(DEFAULT_WEB);
        self.page = Page::Configuration;
    }
    fn select_port(&mut self, i: usize) {
        self.port = Some(i);
        self.edit_access = false;
        let p = &self.ports[i];
        self.address = p.address.clone();
        self.dhcp = !p.token.starts_with("sdk:") && p.dhcp.unwrap_or(false);
        self.mask = p
            .prefix
            .filter(|n| (1..=32).contains(n))
            .map(|n| std::net::Ipv4Addr::from(u32::MAX << (32 - n)).to_string())
            .unwrap_or_default();
        self.gateway = p.gateway.clone().unwrap_or_default();
    }
    fn own_sdk_cache(port: &Port, d: &Device) -> bool {
        port.token.starts_with("sdk:")
            && d.source == "Cache ARP"
            && !d.blocked()
            && favorites::normalized_mac(&port.mac)
                .is_some_and(|m| favorites::normalized_mac(&d.mac).as_ref() == Some(&m))
    }
    fn destination_error(&self, port: &Port) -> Option<String> {
        if port.token.starts_with("sdk:") {
            if self.dhcp || self.address.trim() == port.address || self.gateway.trim().is_empty() {
                return Some("Informe um novo IP fixo e o gateway da rede selecionada.".into());
            }
            if self.user.trim().is_empty()
                || self.password.is_empty()
                || self.user.len() > 15
                || self.password.len() > 15
            {
                return Some("Confira o acesso. O SDK aceita até 15 bytes por campo.".into());
            }
        }
        if self.dhcp {
            return None;
        }
        let ip = self.address.trim();
        if self.links.iter().any(|l| l.ip == ip && !ip.is_empty()) {
            return Some("Esse IP já pertence a uma interface local.".into());
        }
        if let Some(d) = self
            .devices
            .iter()
            .find(|d| d.ip == ip && !Self::own_sdk_cache(port, d))
        {
            let mismatch = matches!((favorites::normalized_mac(&port.mac),favorites::normalized_mac(&d.mac)),(Some(a),Some(b)) if a!=b);
            if port.address != ip || d.blocked() || mismatch {
                let reason = if d.source == "Cache ARP" {
                    "aparece no cache ARP"
                } else {
                    "já consta na busca"
                };
                return Some(format!(
                    "{ip} {reason} · {} {}. Confira o destino e repita a busca.",
                    d.model, d.mac
                ));
            }
        } else if self.activity.unconfirmed.iter().any(|d| d.ip == ip) {
            return Some(format!(
                "O endereço {ip} ficou sem confirmação. Repita a busca antes de aplicar."
            ));
        }
        None
    }
    fn reviewable(&self) -> Option<(&Device, &str)> {
        let d = self.devices.get(self.chosen?)?;
        let mac = favorites::normalized_mac(&d.mac)?;
        let old = self.inventory.known_serial(&mac);
        if d.conflict()
            || !d.blocked()
            || !different_serial(old, d.detail("serial"))
            || activity::safe_ip(&d.web).as_deref() != Some(d.ip.as_str())
            || self
                .devices
                .iter()
                .filter(|x| {
                    x.ip == d.ip || favorites::normalized_mac(&x.mac).as_ref() == Some(&mac)
                })
                .count()
                != 1
        {
            return None;
        }
        Some((d, old))
    }
    fn sdk_interface_available(&self) -> bool {
        self.web
            && self.connection().usable()
            && self
                .chosen
                .and_then(|i| self.devices.get(i))
                .is_some_and(|d| {
                    d.outside
                        && !d.blocked()
                        && d.detail("initialization") != "new"
                        && !matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP" | "")
                        && !d.detail("serial").trim().is_empty()
                        && favorites::normalized_mac(&d.mac).is_some()
                        && d.web == self.url
                        && batch::valid_url(d, &d.web)
                })
    }
    fn request(&mut self, op: &str) {
        let sdk_ports = op == "sdk_ports" || (op == "ports" && self.sdk_interface_available());
        let op = if op == "web_ports" { "ports" } else { op };
        let op = if sdk_ports { "ports" } else { op };
        if self.busy == "scan" || (op == "scan" && !self.busy.is_empty()) {
            return;
        }
        if matches!(op, "ports" | "apply" | "model" | "panel") {
            if let Some(d) = self.blocked_target() {
                self.status = d.warning();
                self.error = true;
                return;
            }
        }
        let automatic = op == "verify_after_apply";
        let op = if automatic { "verify_mac" } else { op };
        let link = self.connection();
        let mut req = json!({"op":op,"adapter":link.id,"local":link.ip,"url":self.url,"mode":if self.web{"web"}else{"onvif"}});
        if op == "details" {
            let Some(device) = self.details.and_then(|i| self.devices.get(i)) else {
                return;
            };
            if device.blocked() {
                return;
            }
            req["url"] = json!(device.web);
            req["mode"] = json!("web");
            req["user"] = json!(self.info_user);
            req["password"] = json!(self.info_password);
            self.info_status = "Consultando o equipamento…".into();
        }
        if matches!(
            op,
            "initialize"
                | "restore"
                | "firmware"
                | "maintenance_identity"
                | "backup_review"
                | "camera_backup"
                | "clock_review"
                | "ntp_review"
                | "ntp_apply"
                | "sync_clock"
                | "reboot"
        ) {
            let Some(device) = self.chosen.and_then(|i| self.devices.get(i)) else {
                return;
            };
            if device.blocked() {
                self.error = true;
                self.status = device.warning();
                return;
            }
            let web = self.maintenance.web();
            req["url"] = json!(if web { &device.web } else { &device.onvif });
            req["previous"] = json!(device.ip);
            req["mode"] = json!(if web { "web" } else { "onvif" });
            if op == "ntp_apply" {
                let Some(settings) = self.maintenance.proposal() else {
                    self.error = true;
                    self.status = "Confira os dados NTP.".into();
                    return;
                };
                req["ntp"] = settings;
                req["originalNtp"] = self.maintenance.original.clone();
            }
            if matches!(op, "sync_clock" | "ntp_apply") {
                self.review.clock = None;
            }
            if op == "sync_clock" {
                req["disableNtp"] = json!(!web && self.maintenance.disable_ntp);
            }
            req["mac"] = json!(device.mac);
            req["serial"] = json!(if matches!(
                op,
                "restore" | "firmware" | "sync_clock" | "reboot" | "ntp_apply"
            ) {
                self.maintenance.serial.as_str()
            } else {
                device.detail("serial")
            });
            req["user"] = json!(if op == "initialize" {
                "admin"
            } else {
                self.maintenance.user.trim()
            });
            req["password"] = json!(self.maintenance.password);
            req["email"] = json!(self.maintenance.email.trim());
            if web
                && self.maintenance.view().0 == 4
                && matches!(op, "maintenance_identity" | "reboot")
            {
                req["rpcRestart"] = json!(self.maintenance.rpc);
                req["sdkRestart"] = json!(!self.maintenance.rpc && !self.maintenance.legacy_cgi);
                req["restartPort"] = json!(self.maintenance.restart_port);
            }
            if op == "maintenance_identity" && self.maintenance.view().0 == 4 {
                req["rebootReview"] = json!(true);
            }
            if matches!(op, "backup_review" | "camera_backup") {
                let f = &self.maintenance;
                if f.view().0 != 6
                    || f.endpoint(device).is_empty()
                    || (!f.endpoint(device).starts_with("https://") && !f.allow_http)
                {
                    self.error = true;
                    self.status =
                        "Confira o acesso da câmera e o transporte antes de continuar.".into();
                    return;
                }
                req["allowHttp"] = json!(f.allow_http);
                req["sdkBackup"] = json!(f.sdk_backup);
                req["backupPort"] = json!(f.service_port(device));
                if op == "camera_backup" {
                    let v = &f.reviewed;
                    if v["ip"] != device.ip
                        || v["serial"] != f.serial
                        || f.serial.trim().is_empty()
                        || different_serial(&f.serial, device.detail("serial"))
                        || v["url"] != f.endpoint(device)
                        || v["method"] != f.backup_method()
                        || v["backupPort"] != f.service_port(device)
                        || v["mac"] != device.mac
                        || !matches!(v["transport"].as_str(), Some("http" | "https"))
                    {
                        self.error = true;
                        self.status = "Identidade alterada. Consulte o suporte novamente.".into();
                        return;
                    }
                    req["serial"] = json!(f.serial);
                    req["reviewedModel"] = v["model"].clone();
                    req["reviewedHardware"] = v["hardware"].clone();
                    req["reviewedFirmware"] = v["firmware"].clone();
                    req["backupTransport"] = v["transport"].clone();
                }
                self.maintenance.reviewed = Value::Null;
                self.maintenance.receipt = Value::Null;
            }
            if matches!(op, "firmware" | "restore")
                || (op == "maintenance_identity"
                    && self.maintenance.needs_file()
                    && !self.maintenance.check_return)
            {
                req["file"] = json!(self.maintenance.file.trim());
            }
            if matches!(op, "firmware" | "restore") {
                let before = &self.maintenance.reviewed;
                if !review::valid_file(before)
                    || before["path"] != self.maintenance.file.trim()
                    || before["serial"] != self.maintenance.serial
                    || before["ip"] != device.ip
                    || before["operation"] != op
                {
                    self.error = true;
                    self.status =
                        "Revise o arquivo e a identidade da câmera antes de enviar.".into();
                    return;
                }
                req["fileHash"] = before["artifact"]["sha256"].clone();
                req["reviewedModel"] = before["model"].clone();
                req["reviewedHardware"] = before["hardware"].clone();
                req["reviewedFirmware"] = before["firmware"].clone();
            }
            if op == "maintenance_identity" && self.maintenance.check_return {
                let Some((_, old, _)) = self
                    .review
                    .upload
                    .as_ref()
                    .filter(|(mac, _, _)| mac == &device.mac)
                else {
                    return;
                };
                req["serial"] = old["serial"].clone();
            }
        }
        if op == "scan" && self.custom_range {
            let ranges = match self.ranges() {
                Ok(v) => v.into_iter().map(range_plan::text).collect::<Vec<_>>(),
                Err(e) => {
                    self.status = e;
                    self.error = true;
                    return;
                }
            };
            if ranges.len() == 1 && !self.include_local {
                req["range"] = json!(ranges[0]);
            } else {
                req["ranges"] = json!(ranges);
                req["includeLocal"] = json!(self.include_local);
            }
        }
        if !sdk_ports && matches!(op, "ports" | "apply" | "model") {
            req["user"] = json!(self.user);
            req["password"] = json!(self.password);
        }
        if sdk_ports {
            let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) else {
                return;
            };
            if !self.sdk_interface_available() {
                self.error = true;
                self.status = "Atualize a busca local e confira a identidade da câmera.".into();
                return;
            }
            req["sdkNetwork"] = json!(true);
            req["mac"] = json!(d.mac);
            req["previous"] = json!(d.ip);
            req["serial"] = json!(d.detail("serial"));
            req["password"] = Value::Null;
        }
        if op == "apply" && self.verification.is_some() {
            self.status = "Conclua ou descarte a verificação anterior.".into();
            self.error = true;
            return;
        }
        if op == "apply" {
            let Some(p) = self.port.and_then(|i| self.ports.get(i)) else {
                return;
            };
            if let Some(reason) = self.destination_error(p) {
                self.status = reason;
                self.error = true;
                return;
            }
            req["occupied"] = json!(self
                .devices
                .iter()
                .chain(&self.activity.unconfirmed)
                .filter(|d| !Self::own_sdk_cache(p, d))
                .map(|d| &d.ip)
                .collect::<Vec<_>>());
            let selected = self.chosen.and_then(|i| self.devices.get(i));
            let device = selected.filter(|d| d.ip == p.address);
            let mac = if p.mac.trim().is_empty() {
                device
                    .filter(|d| {
                        d.source.contains("DHDiscover") || d.source.contains("SDK Intelbras/Dahua")
                    })
                    .map_or("", |d| d.mac.as_str())
            } else {
                &p.mac
            };
            req["mac"] = json!(mac);
            req["previous"] = json!(p.address);
            let gateway = self.gateway.trim();
            let change = !self.dhcp && gateway != p.gateway.as_deref().unwrap_or("");
            if p.token.starts_with("sdk:") {
                let Some(d) = device.filter(|d| !d.blocked() && d.web == self.url && self.web)
                else {
                    self.error = true;
                    self.status = "Selecione novamente o equipamento da busca local.".into();
                    return;
                };
                req["sdkNetwork"] = json!(true);
                req["serial"] = json!(d.detail("serial"));
            }
            if change || p.token.starts_with("sdk:") {
                req["gateway"] = json!(gateway);
            }
            self.review.network = None;
            self.verification = Some(
                json!({"op":"verify_mac","mac":mac,"previous":p.address,"token":p.token,"gateway":req["gateway"],"oldGateway":p.gateway,"oldPrefix":p.prefix,"oldDhcp":p.dhcp,"prefix":mask_prefix(&self.mask).unwrap_or(0),"mode":req["mode"],"url":self.url,"adapter":link.id,"local":link.ip,"dhcp":self.dhcp,"address":self.address.trim(),"panel":device.map(|d|&d.web),"onvif":device.map(|d|&d.onvif)}),
            );
            req["token"] = json!(p.token);
            req["address"] = json!(self.address.trim());
            req["prefix"] = json!(mask_prefix(&self.mask).unwrap_or(0));
            req["dhcp"] = json!(self.dhcp);
        }
        if op == "verify_mac" {
            let Some(previous) = &self.verification else {
                return;
            };
            if !link.usable() || previous["adapter"] != link.id {
                self.error = true;
                self.status = "Selecione a interface original para verificar o MAC.".into();
                return;
            }
            let mac = previous["mac"].as_str().and_then(favorites::normalized_mac);
            if mac.is_none()
                || self.devices.iter().any(|d| {
                    d.blocked()
                        && (favorites::normalized_mac(&d.mac) == mac
                            || previous["address"] == d.ip
                            || previous["previous"] == d.ip)
                })
            {
                self.error = true;
                self.status="MAC indisponível ou identidade em conflito. Confira o inventário e refaça a busca.".into();
                return;
            }
            req = previous.clone();
            self.review.network = None;
            req["verifyOnly"] = json!(
                !automatic && previous["finishGateway"] != true || previous["verifyOnly"] == true
            );
            if let Some(p) = &mut self.verification {
                p["finishGateway"] = json!(false);
            }
            req["local"] = json!(link.ip);
            if matches!(req["mode"].as_str(), Some("web" | "onvif")) {
                if automatic {
                    req["user"] = json!(self.user);
                    req["password"] = json!(self.password);
                } else {
                    req["user"] = json!(self.retry_user.trim());
                    req["password"] = json!(self.retry_password);
                    self.retry_password.clear();
                }
            }
        }
        if op == "panel" {
            if let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) {
                if self.url == d.onvif {
                    req["url"] = json!(d.web);
                }
            }
        }
        if !matches!(op, "links" | "scan") {
            req["conflicts"] = json!(self
                .devices
                .iter()
                .filter(|d| d.blocked())
                .map(|d| &d.ip)
                .collect::<Vec<_>>());
        }
        if op == "reconcile" {
            let Some((d, _)) = self.reviewable() else {
                return;
            };
            if self.review_login.0.trim().is_empty() || self.review_login.1.is_empty() {
                return;
            }
            req["mode"] = json!("web");
            req["url"] = json!(d.web);
            req["previous"] = json!(d.ip);
            req["conflicts"] = json!(self
                .devices
                .iter()
                .filter(|x| x.blocked() && x.ip != d.ip)
                .map(|x| &x.ip)
                .collect::<Vec<_>>());
            req["user"] = json!(self.review_login.0.trim());
            req["password"] = json!(self.review_login.1);
            self.review_login = Default::default();
        }
        if op == "export_csv" {
            req = json!({"op":op,"report":self.activity.exporting_batch});
        }
        if op == "connectivity" {
            req = self.connectivity.request();
            if req.is_null() { return; }
        }
        if op == "backup_library" {
            req = json!({"op": op, "file": self.backups.next});
        }
        if op == "check_backup" {
            req = json!({"op":op});
            self.maintenance.receipt = Value::Null;
        }
        if op == "compatibility" {
            req = json!({"op":"compatibility"});
            self.review.diagnostics = Value::Null;
        }
        if op == "scan" {
            self.firewall.refresh();
            self.scan_control.begin();
            self.scan_start = Instant::now();
        }
        self.activity.begin(op, &req);
        if op != "export_csv" && self.bridge.tx.send(req).is_err() {
            self.activity
                .record(op, String::new(), "Falha de comunicação");
            if op == "apply" {
                self.verification = None;
            }
            self.status = "Componente de rede indisponível.".into();
            self.error = true;
            return;
        }
        if op == "links" {
            self.polling = true;
            self.last_poll = Instant::now();
            return;
        }
        if op == "reboot" {
            // The confirmation dialog clears its inputs before the asynchronous reply.
            self.restart_login = self.maintenance.web().then(|| {
                (
                    std::mem::take(&mut self.maintenance.user),
                    std::mem::take(&mut self.maintenance.password),
                )
            });
        }
        self.busy = op.into();
        self.error = false;
        self.status = match op {
            "scan" if self.custom_range && self.include_local => {
                "Buscando na rede local e nas faixas IPv4…"
            }
            "scan" if self.custom_range => "Consultando faixas pelo SDK, DHDiscover e ICMP…",
            "model" => "Consultando o modelo informado pelo equipamento…",
            "reconcile" => "Conferindo a série pelo painel web…",
            "details" => "Lendo informações do equipamento…",
            "scan" => "Buscando por ONVIF e DHDiscover…",
            "sync_clock" => "Ajustando e conferindo o relógio da câmera…",
            "reboot" => "Solicitando reinício da câmera…",
            "clock_review" | "maintenance_identity" => "Verificando a identidade da câmera…",
            "ntp_review" => "Consultando o servidor e a configuração NTP…",
            "ntp_apply" => "Gravando e relendo a configuração NTP…",
            "vendor_wizard" => "Abrindo o IP Utility Next…",
            "export_csv" if self.activity.exporting_connections => "Escolha onde salvar o relatório de conectividade…",
            "export_csv" if self.backups.exporting => "Escolha onde salvar o relatório de backups…",
            "export_csv" => "Escolha onde salvar o inventário…",
            "compatibility" => "Verificando componentes locais…",
            "pick_file" => "Selecionando arquivo…",
            "initialize" => "Inicializando a conta admin…",
            "restore" => "Enviando o backup de configuração…",
            "backup_review" => "Conferindo a identidade da câmera…",
            "camera_backup" => "Baixando e verificando a cópia protegida…",
            "connectivity" => "Testando conectividade sem autenticação…",
            "backup_library" => "Verificando backups locais…",
            "check_backup" => "Verificando arquivo local…",
            "firmware" => "Enviando firmware. Mantenha a câmera ligada…",
            "ports" => "Lendo interfaces do equipamento…",
            "apply" => "Aplicando configuração IPv4…",
            "verify_mac" => "Conferindo MAC, IP, máscara, gateway e DHCP…",
            _ => "Abrindo painel web…",
        }
        .into();
        if op == "scan" {
            self.begin_scan();
        }
        if op == "ports" {
            self.clear_ports();
        }
    }
    fn accept_reply(&mut self, reply: Reply) -> Result<(), String> {
        let op = reply.op.as_str();
        if op == "links" {
            self.polling = false;
        } else {
            self.busy.clear();
        }
        let mut login = if op == "reboot" {
            self.restart_login.take()
        } else {
            None
        };
        let data = reply.result.map_err(|e| {
            if op == "initialize" {
                self.maintenance.review = false;
                if !e.before_send {
                    self.maintenance.password.clear();
                    self.maintenance.repeat.clear();
                }
            }
            if op == "reboot" && !e.before_send {
                self.watch_restart(self.maintenance.serial.clone(), login.take());
                self.maintenance = Default::default();
            }
            if matches!(op, "backup_review" | "camera_backup") {
                self.maintenance.password.clear();
                self.maintenance.review = false;
                self.maintenance.reviewed = Value::Null;
            }
            if matches!(op, "firmware" | "restore" | "maintenance_identity") {
                self.maintenance.reviewed = Value::Null;
                self.maintenance.review = false;
                self.maintenance.check_return = false;
            }
            if op == "apply" {
                self.clear_ports();
                if e.before_send {
                    self.verification = None;
                } else {
                    self.keep_uncertain(e.mac.as_deref());
                    return format!(
                        "Resultado desconhecido. Confira a rede antes de repetir. {}",
                        e.message
                    );
                }
            }
            e.message
        })?;
        match op {
            "reconcile" => {
                let (d, saved) = self
                    .reviewable()
                    .ok_or("Seleção alterada. Repita a busca.")?;
                let sn = data["serial"].as_str().unwrap_or("").trim();
                if data["ip"] != d.ip || sn.is_empty() {
                    return Err("Resposta sem identidade confirmada.".into());
                }
                self.status=format!("MAC {} · Série cadastrada {} · Busca {} · Painel {}. Confira o cadastro no Inventário e repita a busca.",d.mac,saved,d.detail("serial"),sn);
            }
            "links" => {
                let links: Vec<Link> = decode(data)?;
                let old = self.connection();
                self.link = links
                    .iter()
                    .position(|x| x.id == old.id && x.ip == old.ip)
                    .or_else(|| links.iter().position(|x| x.id == old.id))
                    .unwrap_or(0);
                if !self.profiles.preferred().is_empty()
                    && (old.id.is_empty() || !links.iter().any(|l| l.id == old.id))
                {
                    self.link = links
                        .iter()
                        .position(|l| l.id == self.profiles.preferred())
                        .unwrap_or(usize::MAX);
                }
                let initial = self.status == "Consultando interfaces de rede…";
                self.links = links;
                if old != self.connection()
                    || initial
                    || self.status.starts_with("Falha ao iniciar Rede.exe")
                {
                    self.clear_link();
                    self.error = false;
                    self.status = if self.links.is_empty() {
                        "Nenhuma interface Ethernet ou Wi-Fi encontrada."
                    } else if self.connection().usable() {
                        "Pronto para buscar dispositivos."
                    } else if self.connection().up {
                        "Interface conectada. Aguardando IPv4."
                    } else {
                        "A interface selecionada está desconectada."
                    }
                    .into();
                }
            }
            "scan" => {
                let scan: Scan = decode(data)?;
                self.merge_scan(scan.devices, !scan.warnings.is_empty())?;
                let live = self
                    .devices
                    .iter()
                    .filter(|d| d.source != "Cache ARP")
                    .count();
                self.status = format!(
                    "{live} com resposta de descoberta · {} somente no cache ARP.",
                    self.devices.len() - live
                );
                if !scan.warnings.is_empty() {
                    self.status += &format!(" Busca parcial: {}", scan.warnings.join(" / "));
                    self.error = true;
                }
            }
            "model" => {
                let ip = data["ip"].as_str().ok_or("Resposta sem IP")?;
                let model = data["model"].as_str().ok_or("Resposta sem modelo")?;
                if let Some(i) = self.devices.iter().position(|d| d.ip == ip) {
                    self.devices[i].model = model.to_owned();
                    self.inventory
                        .observe(&mut self.devices, Some(i), &activity::now());
                }
                self.status = format!("Modelo de {ip}: {model}");
            }
            "details" => {
                self.info_password.clear();
                self.info_ready = false;
                let d = self
                    .details
                    .and_then(|i| self.devices.get_mut(i))
                    .filter(|d| Some(d.ip.as_str()) == data["ip"].as_str() && !d.blocked())
                    .ok_or("A resposta não corresponde à ficha aberta. Repita a busca.")?;
                let fields = data["fields"]
                    .as_object()
                    .ok_or("Resposta sem dados da câmera.")?;
                let field =
                    |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("").trim();
                let mac = favorites::normalized_mac(field("mac"));
                let known = favorites::normalized_mac(&d.mac);
                let saved = self
                    .inventory
                    .known_serial(known.as_deref().or(mac.as_deref()).unwrap_or(""));
                let prior = if d.detail("serial").is_empty() {
                    saved
                } else {
                    d.detail("serial")
                };
                if different_serial(saved, field("serial"))
                    || different_serial(d.detail("serial"), field("serial"))
                    || (!field("mac").is_empty() && known.is_some() && known != mac)
                {
                    let message=format!("Identidade divergente em {}. MAC e série anteriores ({}, {}) e recebidos ({}, {}). Confira a interface e repita a busca.",d.ip,d.mac,prior,field("mac"),field("serial"));
                    self.inventory.reset_live();
                    d.clear_firmware();
                    for key in ["alias", "client", "site", "groups", "catalog_web"] {
                        d.info.remove(key);
                    }
                    d.info.insert("inventory_issue".into(), message.clone());
                    self.info_ready = false;
                    self.info_password.clear();
                    self.password.clear();
                    self.review_login = Default::default();
                    self.vault.reset();
                    d.info.insert("conflict".into(), "true".into());
                    d.info
                        .insert("change".into(), "Identidade divergente".into());
                    self.clear_ports();
                    self.maintenance = Default::default();
                    self.batch = Default::default();
                    return Err(message);
                }
                if !field("firmware").is_empty() {
                    d.clear_firmware();
                    d.mark_firmware(&activity::now(), "Painel web");
                } else if !d.detail("firmware").is_empty() {
                    d.info
                        .insert("fw_state".into(), "Última versão conhecida".into());
                }
                for (k, v) in fields {
                    if let Some(s) = v.as_str().map(str::trim).filter(|v| !v.is_empty()) {
                        match k.as_str() {
                            "model" => d.model = s.into(),
                            "mac" => {
                                if let Some(value) = mac.as_ref() {
                                    if favorites::normalized_mac(&d.mac).as_ref() != Some(value) {
                                        d.info.insert(
                                            "mac_origins".into(),
                                            "Painel web (CGI)".into(),
                                        );
                                    }
                                    d.mac = value.clone();
                                }
                            }
                            "date"
                                if field("firmware").is_empty()
                                    && !d.detail("firmware").is_empty() => {}
                            _ => {
                                d.info.insert(k.clone(), s.into());
                            }
                        }
                    }
                }
                if mac.is_some() && !field("serial").is_empty() {
                    d.info.insert("catalog_web".into(), "true".into());
                }
                self.inventory
                    .observe(&mut self.devices, self.details, &activity::now());
                self.list.favorites.refresh(&self.devices);
                self.info_ready = true;
                self.info_status = data["message"].as_str().unwrap_or_default().into();
                self.status = self.info_status.clone();
            }
            "ports" => {
                self.ports = decode(data)?;
                self.status = match self.ports.len() {
                    0 => "O equipamento não informou interfaces IPv4.",
                    1 => {
                        self.select_port(0);
                        if self.ports[0].token.starts_with("sdk:"){self.edit_access=self.user.trim().is_empty()||self.password.is_empty();"Rede lida pelo SDK. Informe o acesso atual da câmera para aplicar o novo IP."}else{"Confira os parâmetros antes de aplicar."}
                    }
                    _ => "Selecione a interface do equipamento.",
                }
                .into();
            }
            "apply" => {
                if data["uncertain"] == true || !data["reboot"].is_boolean() {
                    self.clear_ports();
                    self.keep_uncertain(data["mac"].as_str());
                    return Err("Resultado desconhecido. Confira a rede antes de repetir.".into());
                }
                let pending = self.verification.take();
                self.clear_ports();
                self.status = data["message"]
                    .as_str()
                    .unwrap_or("Alteração enviada.")
                    .into();
                if let Some(mut pending) = pending {
                    if let Some(mac) = data["mac"].as_str().filter(|s| !s.is_empty()) {
                        pending["mac"] = json!(mac);
                        pending["outcome"] = json!(self.status);
                        pending["finishGateway"] = json!(
                            data["reboot"] == true
                                && pending["mode"] == "onvif"
                                && pending["gateway"].is_string()
                        );
                        self.retry_user = self.user.clone();
                        self.retry_password.clear();
                        self.discard_pending = false;
                        self.verification = Some(pending);
                        if data["reboot"] == true {
                            self.status.push_str(
                                " Reinicie o equipamento e clique em Verificar rede novamente.",
                            );
                        } else {
                            self.request("verify_after_apply");
                        }
                    } else {
                        self.status.push_str(" MAC da interface indisponível. Faça uma nova busca para conferir o endereço.");
                        if data["reboot"] == true {
                            self.status.push_str(" A câmera solicitou reinício.");
                        }
                    }
                }
            }
            "verify_mac" => {
                let Some(pending) = self.verification.as_ref() else {
                    return Ok(());
                };
                self.status = format!(
                    "{} {}",
                    pending["outcome"].as_str().unwrap_or(""),
                    data["message"].as_str().unwrap_or("")
                );
                if data["confirmed"] == true {
                    let ip = data["ip"].as_str().ok_or("Resposta sem IP")?;
                    let mac = data["mac"].as_str().ok_or("Resposta sem MAC")?;
                    let same_mac = |m: &str| m.replace(':', "-").eq_ignore_ascii_case(mac);
                    if !pending["mac"].as_str().is_some_and(same_mac)
                        || (pending["dhcp"] != true && pending["address"] != ip)
                        || pending["adapter"] != self.connection().id
                    {
                        return Err("Resposta incompatível com a confirmação pendente.".into());
                    }
                    if self
                        .devices
                        .iter()
                        .any(|d| d.ip == ip && !d.mac.is_empty() && !same_mac(&d.mac))
                    {
                        return Err(
                            "Outro MAC consta neste endereço. Atualize a busca antes de confirmar."
                                .into(),
                        );
                    }
                    let mut actual = data["network"].clone();
                    if !actual.is_object() {
                        actual = json!({});
                    }
                    actual["observed"] = json!(ip);
                    let confirmed =
                        data["networkConfirmed"] == true && review::confirmed(pending, &actual);
                    self.review.network = Some((pending.clone(), actual));
                    let use_web = pending["mode"] == "web";
                    let selected = self.chosen.and_then(|i| self.devices.get(i));
                    let keep = selected
                        .filter(|d| !same_mac(&d.mac) && d.ip != ip)
                        .map(|d| (d.ip.clone(), d.mac.clone()));
                    let follow = keep.is_none()
                        && (selected.is_some()
                            || self.url.is_empty()
                            || pending["url"] == self.url);
                    let mut info = std::collections::BTreeMap::new();
                    if confirmed {
                        let network = &data["network"];
                        if let Some(n) = network["prefix"].as_u64().filter(|n| (1..=32).contains(n))
                        {
                            info.insert(
                                "mask".into(),
                                std::net::Ipv4Addr::from(u32::MAX << (32 - n)).to_string(),
                            );
                        }
                        if let Some(gateway) = network["gateway"].as_str() {
                            info.insert(
                                "gateway".into(),
                                if gateway.is_empty() {
                                    "Sem gateway"
                                } else {
                                    gateway
                                }
                                .into(),
                            );
                        }
                    }
                    let model = self
                        .devices
                        .iter()
                        .chain(&self.activity.unconfirmed)
                        .find(|d| d.mac.replace(':', "-").eq_ignore_ascii_case(mac))
                        .map(|d| {
                            if !d.blocked() {
                                d.copy_firmware_history(&mut info);
                                for key in ["serial", "kind"] {
                                    if let Some(v) = d.info.get(key) {
                                        info.insert(key.into(), v.clone());
                                    }
                                }
                            }
                            if let Some(state) = d.info.get("initialization") {
                                info.insert("initialization".into(), state.clone());
                            }
                            d.model.clone()
                        })
                        .unwrap_or_default();
                    self.batch = Default::default();
                    self.activity.unconfirmed.retain(|d| !same_mac(&d.mac));
                    self.devices.retain(|d| {
                        !d.mac.replace(':', "-").eq_ignore_ascii_case(mac) && d.ip != ip
                    });
                    self.devices.push(Device {
                        ip: ip.into(),
                        mac: mac.into(),
                        model,
                        info,
                        source: data["source"].as_str().unwrap_or_default().into(),
                        web: data["panel"].as_str().unwrap_or_default().into(),
                        onvif: data["onvif"].as_str().unwrap_or_default().into(),
                        outside: data["outside"] == true,
                    });
                    let updated = self.devices.len() - 1;
                    self.inventory
                        .observe(&mut self.devices, Some(updated), &activity::now());
                    self.list.favorites.refresh(&self.devices);
                    if follow {
                        self.chosen = Some(self.devices.len() - 1);
                        self.clear_ports();
                        self.maintenance = Default::default();
                        self.set_protocol(use_web);
                        self.url = data["url"].as_str().unwrap_or_default().into();
                    } else {
                        self.chosen = keep.and_then(|(addr, m)| {
                            self.devices.iter().position(|d| d.ip == addr && d.mac == m)
                        });
                    }
                    if !confirmed {
                        if data["networkConfirmed"] == true {
                            self.status =
                                "Conferência incompleta. Verifique os campos pendentes.".into();
                        }
                        self.error = true;
                    } else {
                        self.error = false;
                        self.verification = None;
                    }
                } else {
                    self.error = true;
                }
            }
            "compatibility" => {
                self.review.diagnostics = data;
                self.review.diagnostics["when"] = json!(activity::now());
                self.status = "Diagnóstico local concluído.".into();
            }
            "sync_clock" | "reboot" | "ntp_apply" => {
                if op != "reboot" {
                    if let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) {
                        let mut measured = data.clone();
                        measured["when"] = json!(activity::now());
                        measured["serial"] = json!(self.maintenance.serial);
                        measured["ip"] = json!(d.ip);
                        self.review.clock = Some((d.mac.clone(), measured));
                    }
                }
                if op == "reboot" && data["message"].is_string() {
                    self.watch_restart(self.maintenance.serial.clone(), login.take());
                }
                self.maintenance = Default::default();
                self.status = data["message"]
                    .as_str()
                    .ok_or("Resposta sem confirmação")?
                    .into();
                if op == "reboot" {
                    self.clear_ports();
                }
            }
            "connectivity" => self.finish_connectivity(&data)?,
            "backup_library" => self.status = self.backups.receive(data)?,
            "check_backup" | "camera_backup" => {
                if data["cancelled"] == true {
                    self.status = "Verificação cancelada.".into();
                    return Ok(());
                }
                if data["file"].as_str().is_none() || !review::valid_file(&json!({"artifact":data}))
                {
                    return Err("Comprovante de backup inválido.".into());
                }
                self.maintenance.receipt = data;
                self.status = if op == "camera_backup" {
                    "Cópia da câmera protegida e verificada."
                } else {
                    "Integridade da cópia local verificada."
                }
                .into();
            }
            "backup_review" | "clock_review" | "maintenance_identity" | "ntp_review" => {
                if let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) {
                    if data["ip"].as_str() == Some(d.ip.as_str()) {
                        let sn = data["serial"].as_str().unwrap_or("").trim();
                        if sn.is_empty() || different_serial(sn, d.detail("serial")) {
                            return Err("Série divergente. Repita a descoberta.".into());
                        }
                        if op == "maintenance_identity" && self.maintenance.check_return {
                            self.maintenance.check_return = false;
                            self.maintenance.password.clear();
                            let (_, old, new) = self
                                .review
                                .upload
                                .as_mut()
                                .filter(|(mac, old, _)| {
                                    mac == &d.mac
                                        && !different_serial(
                                            old["serial"].as_str().unwrap_or(""),
                                            sn,
                                        )
                                })
                                .ok_or("Retorno divergente da revisão.")?;
                            *new = Some(data.clone());
                            self.status = format!(
                                "Identidade relida · Série {}. Confira os dados em Manutenção.",
                                old["serial"].as_str().unwrap_or("")
                            );
                            return Ok(());
                        }
                        if op == "maintenance_identity" && self.maintenance.view().0 == 4 {
                            self.maintenance.restart_port = data["port"]
                                .as_u64()
                                .and_then(|n| u16::try_from(n).ok())
                                .unwrap_or_default();
                        }
                        if op == "maintenance_identity" && self.maintenance.needs_file() {
                            if !review::valid_file(&data) {
                                return Err("Não foi possível validar o arquivo.".into());
                            }
                            self.maintenance.reviewed = data.clone();
                            self.maintenance.reviewed["path"] = json!(self.maintenance.file.trim());
                            self.maintenance.reviewed["operation"] =
                                json!(self.maintenance.file_op());
                        }
                        if op == "backup_review" {
                            if self.maintenance.view().0 != 6
                                || !matches!(data["transport"].as_str(), Some("http" | "https"))
                            {
                                return Err("Consulte o suporte ao backup novamente.".into());
                            }
                            self.maintenance.reviewed = data.clone();
                            self.maintenance.reviewed["mac"] = json!(d.mac);
                            self.maintenance.reviewed["url"] = json!(self.maintenance.endpoint(d));
                            self.maintenance.reviewed["method"] =
                                json!(self.maintenance.backup_method());
                            self.maintenance.reviewed["backupPort"] =
                                json!(self.maintenance.service_port(d));
                        }
                        if op == "ntp_review" {
                            self.maintenance.load_ntp(&data["ntp"])?;
                        }
                        if op == "clock_review" {
                            self.maintenance.ntp_active = data["ntpActive"]
                                .as_bool()
                                .ok_or("Modo do relógio não informado.")?;
                            self.maintenance.disable_ntp = false;
                        }
                        self.maintenance.serial =
                            data["serial"].as_str().ok_or("Resposta sem série")?.into();
                        self.maintenance.identity = format!(
                            "Modelo {} · Série {} · Firmware {}",
                            data["model"].as_str().unwrap_or("—"),
                            self.maintenance.serial,
                            data["firmware"].as_str().unwrap_or("—")
                        );
                        if let Some(hw) = data["hardware"].as_str() {
                            self.maintenance
                                .identity
                                .push_str(&format!(" · ID de hardware {hw}"));
                        }
                        if let Some(clock) = data["clock"].as_str() {
                            self.maintenance.identity.push_str(&format!("\n{clock}"));
                        }
                        self.maintenance.review = true;
                        self.status =
                            "Identidade consultada. Revise os dados antes de confirmar.".into();
                    }
                }
            }
            "vendor_wizard" => {
                self.maintenance.password.clear();
                self.maintenance.repeat.clear();
                if let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) {
                    self.status = format!(
                        "No IP Utility Next, selecione {} (MAC {}) e clique em Inicializar.",
                        d.ip, d.mac
                    );
                }
            }
            "export_csv" => self.save_inventory(&data)?,
            "pick_file" => {
                if let Some(path) = data["file"].as_str() {
                    self.maintenance.file = path.into();
                }
                self.status.clear();
            }
            "initialize" | "firmware" | "restore" => {
                if let Some(d) = self.chosen.and_then(|i| self.devices.get_mut(i)) {
                    if op != "initialize" {
                        self.review.upload =
                            Some((d.mac.clone(), self.maintenance.reviewed.clone(), None));
                    }
                    d.clear_firmware();
                    self.inventory.invalidate(d);
                    if op == "initialize" {
                        d.info.insert("initialization".into(), "ready".into());
                    } else {
                        d.info.remove("initialization");
                    }
                }
                self.password.clear();
                self.maintenance = Default::default();
                self.clear_ports();
                self.status = match op {
                    "initialize" => "Inicialização confirmada pelo SDK. Confira a rede antes de entrar com a nova senha.",
                    "restore" => {
                        "Backup aceito. Após o reinício, busque a câmera e confira a configuração."
                    }
                    _ => {
                        "Arquivo aceito. Aguarde o reinício e confira a versão na ficha da câmera."
                    }
                }
                .into();
            }
            "panel" => self.status = "Painel solicitado no navegador.".into(),
            _ => {}
        }
        Ok(())
    }
    fn device_modal(&mut self, ctx: &egui::Context) -> Option<egui::Rect> {
        if let Some(ip) = self.conflict_view.as_deref() {
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::new("conflict-view")).show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 80.).clamp(260., 490.));
                ui.heading("Conferir identificação");
                ui.colored_label(Color32::DARK_RED, format!("{ip} · Acesso bloqueado"));
                egui::ScrollArea::vertical()
                    .id_salt(("conflict", ip))
                    .max_height((ctx.screen_rect().height() - 180.).max(130.))
                    .show(ui, |ui| {
                        if let Some(d) = self.devices.iter().find(|d| d.ip == ip && d.blocked()) {
                            ui.label(d.warning());
                        }
                        for d in self.devices.iter().filter(|d| d.ip == ip) {
                            ui.separator();
                            if !d.model.is_empty() {
                                ui.strong(&d.model);
                            }
                            detail_row(ui, "MAC", &d.mac);
                            detail_row(ui, "Fontes", d.detail("origins"));
                            for (key, label) in
                                [("mac_origins", "Origem do MAC"), ("serial", "Série")]
                            {
                                if !d.detail(key).is_empty() {
                                    detail_row(ui, label, d.detail(key));
                                }
                            }
                        }
                    });
                ui.separator();
                caption(
                    ui,
                    "Dados da última busca, inclusive equipamentos fora do filtro.",
                );
                close = ui.button("Fechar").clicked();
            });
            if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.conflict_view = None;
            }
            return Some(modal.response.rect);
        }
        if let Some(index) = self.details {
            let d = self.devices[index].clone();
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::new("device-info")).show(ctx, |ui| {
                if !self.info_ready {
                    egui::Frame::new().inner_margin(15).show(ui, |ui| {
                        ui.set_width((ctx.screen_rect().width() - 90.).clamp(260., 354.));
                        ui.heading("Acessar ficha do dispositivo");
                        ui.label(RichText::new(&d.web).color(DARK_GREEN).strong());
                        ui.separator();
                        let idle = self.busy.is_empty();
                        ui.add_enabled_ui(idle, |ui| {
                            self.vault.fill(
                                ui,
                                true,
                                Some(&d),
                                &mut self.info_user,
                                &mut self.info_password,
                                &mut self.info_status,
                            );
                            caption(ui, "Usuário do painel web");
                            let user = ui.add(
                                egui::TextEdit::singleline(&mut self.info_user)
                                    .desired_width(f32::INFINITY)
                                    .margin(egui::Margin::symmetric(9, 8)),
                            );
                            caption(ui, "Senha");
                            let password = ui.add(
                                egui::TextEdit::singleline(&mut self.info_password)
                                    .password(true)
                                    .desired_width(f32::INFINITY)
                                    .margin(egui::Margin::symmetric(9, 8)),
                            );
                            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if enter && user.lost_focus() {
                                password.request_focus();
                            }
                            let valid = idle
                                && !d.blocked()
                                && !self.info_user.trim().is_empty()
                                && !self.info_password.is_empty();
                            ui.add_space(6.);
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 36.),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().button_padding = egui::vec2(13., 8.);
                                    if primary(ui, "Entrar e consultar", valid)
                                        || (valid && enter && password.lost_focus())
                                    {
                                        self.request("details");
                                    }
                                    if ui.button("Cancelar").clicked() {
                                        close = true;
                                    }
                                },
                            );
                        });
                        if !self.info_status.is_empty() {
                            egui::ScrollArea::vertical().max_height(64.).show(ui, |ui| {
                                ui.label(&self.info_status);
                            });
                        }
                    });
                    return;
                }
                ui.set_width((ctx.screen_rect().width() - 75.).clamp(230., 600.));
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Ficha do dispositivo");
                    ui.colored_label(DARK_GREEN, &d.ip);
                });
                let missing = missing_details(&d);
                if !missing.is_empty() {
                    caption(
                        ui,
                        &format!("Dados não disponíveis · {}", missing.join(", ")),
                    );
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height((ctx.screen_rect().height() - 160.).max(145.))
                    .show(ui, |ui| {
                        for (section, fields) in INFO_GROUPS {
                            if !fields
                                .iter()
                                .any(|(key, _)| !d.detail(key).trim().is_empty())
                            {
                                continue;
                            }
                            ui.add_space(4.);
                            ui.label(RichText::new(*section).strong().color(DARK_GREEN));
                            for &(key, label) in *fields {
                                let value = d.detail(key);
                                if !value.trim().is_empty() {
                                    detail_row(ui, label, value);
                                }
                            }
                            ui.add_space(4.);
                        }
                        ui.separator();
                        if !self.info_status.is_empty() {
                            ui.label(&self.info_status);
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.busy.is_empty(),
                            egui::Button::new("Verificar vídeo e cartão"),
                        )
                        .clicked()
                    {
                        self.health = Some(health::Check::new(d.clone()));
                    }
                    if ui.add_enabled(self.busy.is_empty(), egui::Button::new("Diagnóstico de cartões e discos")).clicked() {
                self.health=Some(health::Check::disks(d.clone()));
            }
            if ui
                        .add_enabled(
                            self.busy.is_empty(),
                            egui::Button::new("Eventos e reinício automático"),
                        )
                        .clicked()
                    {
                        self.health = Some(health::Check::events(d.clone()));
                    }
                    if ui.button("Consultar novamente").clicked() {
                        self.info_ready = false;
                        self.info_status.clear();
                        self.info_password.clear();
                        self.vault.reset();
                    }
                    if ui.button("Copiar ficha").clicked() {
                        let mut lines = vec![format!("IP: {}", d.ip)];
                        for (_, fields) in INFO_GROUPS {
                            for &(key, label) in *fields {
                                let value = d.detail(key);
                                lines.push(format!(
                                    "{label}: {}",
                                    if value.is_empty() {
                                        "Não informado"
                                    } else {
                                        value
                                    }
                                ));
                            }
                        }
                        ctx.copy_text(lines.join("\r\n"));
                    }
                    if ui.button("Fechar").clicked() {
                        close = true;
                    }
                });
            });
            if close || (self.busy.is_empty() && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
                self.details = None;
                self.info_password.clear();
            }
            return Some(modal.response.rect);
        }
        None
    }
    fn filters_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Busca de dispositivos");
        card(ui, |ui| {
            self.profiles_ui(ui);
            let link = self.connection();
            ui.separator();
            caption(ui, "Interface de rede");
            ui.horizontal_wrapped(|ui| {
                let old = self.link;
                egui::ComboBox::from_id_salt("link")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(if self.link >= self.links.len() {
                        "Selecione uma interface".into()
                    } else {
                        link.label()
                    })
                    .show_ui(ui, |ui| {
                        for (i, l) in self.links.iter().enumerate() {
                            ui.selectable_value(&mut self.link, i, l.label());
                        }
                    });
                if old != self.link {
                    self.clear_link();
                    self.status = "Interface alterada.".into();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.custom_range, false, "Busca local");
                ui.selectable_value(&mut self.custom_range, true, "Faixa IPv4");
            });
            let (range_ready, enter) = if self.custom_range {
                self.range_editor(ui)
            } else {
                (true, false)
            };
            let link = self.connection();
            if let Some(message) = link.wifi_notice() {
                egui::Frame::new()
                    .fill(Color32::from_rgb(255, 246, 225))
                    .stroke((1., Color32::from_rgb(231, 191, 116)))
                    .corner_radius(6)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(message)
                                .color(Color32::from_rgb(125, 69, 0))
                                .strong(),
                        );
                    });
            }
            let expected = self.profiles.preferred();
            if !expected.is_empty() && expected != link.id {
                ui.colored_label(
                    NEW_DEVICE,
                    "Interface diferente da preferida. Confira a rede selecionada.",
                );
            }
            let can_search = ui.is_enabled()
                && self.preview.is_none()
                && self.mosaic.is_none()
                && self.conflict_view.is_none()
                && self.details.is_none()
                && link.usable()
                && range_ready;
            let refreshing = self.scanned
                && self.scanned_range == self.current_range()
                && self.scanned_extra == self.extras()
                && (!self.custom_range || range_ready);
            let clicked = full_action(
                ui,
                if refreshing {
                    "Atualizar busca"
                } else {
                    "Buscar dispositivos"
                },
                can_search && self.busy.is_empty(),
            );
            if can_search && self.busy.is_empty() && (clicked || enter) {
                self.request("scan");
            }
            self.firewall_button(ui);
            if !link.id.is_empty() && link.wifi_notice().is_none() {
                ui.add(egui::Label::new(
                    RichText::new(if link.usable() {
                        "Conectado"
                    } else if link.up {
                        "Aguardando IPv4"
                    } else {
                        "Sem conexão"
                    })
                    .color(if link.usable() { DARK_GREEN } else { SLATE }),
                ))
                .on_hover_text(&link.description);
                ui.add(
                    egui::Label::new(RichText::new(&link.description).size(13.).color(SLATE))
                        .truncate(),
                )
                .on_hover_text(&link.description);
            }
        });
    }
    fn blocked_target(&self) -> Option<&Device> {
        let ip = activity::safe_ip(&self.url);
        self.devices
            .iter()
            .enumerate()
            .find(|(i, d)| {
                d.blocked() && (self.chosen == Some(*i) || ip.as_deref() == Some(d.ip.as_str()))
            })
            .map(|(_, d)| d)
    }
    fn keep_uncertain(&mut self, mac: Option<&str>) {
        if let Some(p) = &mut self.verification {
            if let Some(m) = mac.and_then(favorites::normalized_mac) {
                p["mac"] = json!(m);
            }
            p["verifyOnly"] = json!(true);
            p["outcome"] = json!("Resultado desconhecido");
        }
        self.retry_user = self.user.clone();
        self.password.clear();
        self.retry_password.clear();
        self.discard_pending = false;
    }
    fn config_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(d) = self.chosen.and_then(|i| self.devices.get(i)) {
            if let Some(action) = self.network_check_ui(ui, d, "configuration") { self.apply_check_action(action); return; }
        }
        if let Some((plan, actual)) = &self.review.network {
            card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!(
                        "Última leitura · MAC {}",
                        plan["mac"].as_str().unwrap_or("—")
                    ));
                });
                review::network_ui(ui, plan, Some(actual));
            });
        }
        if let Some(p) = self.verification.as_ref().filter(|p| p["mac"].is_string()) {
            let uncertain = p["verifyOnly"] == true;
            let finish = p["finishGateway"] == true;
            let has_mac = p["mac"]
                .as_str()
                .and_then(favorites::normalized_mac)
                .is_some();
            let same =
                has_mac && self.connection().usable() && p["adapter"] == self.connection().id;
            let web = p["mode"] == "web";
            let target = if p["dhcp"] == true {
                "DHCP"
            } else {
                p["address"].as_str().unwrap_or("")
            };
            let title = format!(
                "Verificação de rede pendente · {} · {}",
                p["mac"].as_str().unwrap_or(""),
                target
            );
            if self.review.network.is_none() {
                card(ui, |ui| review::network_ui(ui, p, Some(&Value::Null)));
            }
            card(ui, |ui| {
                ui.strong(title);
                if uncertain {
                    ui.colored_label(NEW_DEVICE,"Resultado desconhecido. A verificação apenas consulta a rede, sem reenviar alterações.");
                }
                if !has_mac {
                    caption(ui,"MAC indisponível. Confira o equipamento manualmente antes de descartar a pendência.");
                } else if !same {
                    caption(
                        ui,
                        "Volte à interface de rede original para retomar a verificação.",
                    );
                } else {
                    caption(
                        ui,
                        if !finish && !web {
                            "Informe o acesso ONVIF para reler a rede."
                        } else if web {
                            "Informe o acesso ao painel web para reler a configuração."
                        } else {
                            "Informe o acesso ONVIF para concluir o gateway e conferir a rede."
                        },
                    );
                    login_fields(
                        ui,
                        "Usuário",
                        &mut self.retry_user,
                        &mut self.retry_password,
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if primary(
                        ui,
                        if finish {
                            "Concluir gateway e conferir"
                        } else {
                            "Verificar rede novamente"
                        },
                        same && !self.retry_user.trim().is_empty()
                            && !self.retry_password.is_empty(),
                    ) {
                        self.discard_pending = false;
                        self.request("verify_mac");
                    }
                    if self.discard_pending {
                        if ui.button("Confirmar descarte").clicked() {
                            self.activity.record("discard", String::new(), "Descartada");
                            self.verification = None;
                            self.retry_password.clear();
                            self.discard_pending = false;
                            self.status =
                                "Verificação descartada. A mudança na câmera não foi desfeita."
                                    .into();
                        }
                        if ui.button("Cancelar").clicked() {
                            self.discard_pending = false;
                        }
                    } else if ui.button("Descartar pendência").clicked() {
                        self.discard_pending = true;
                    }
                });
            });
        }
        let short = ui.ctx().screen_rect().height() < 550.;
        form_card(ui, |ui| {
            if !self.ports.is_empty() && !self.edit_access {
                ui.horizontal_wrapped(|ui| {
                    form_step(ui, "1", "Acesso");
                    ui.colored_label(
                        DARK_GREEN,
                        if self.ports.iter().any(|p| p.token.starts_with("sdk:")) {
                            "SDK Intelbras/Dahua"
                        } else if self.web {
                            "Painel web (CGI)"
                        } else {
                            "ONVIF"
                        },
                    );
                    if ui.button("Editar acesso").clicked() {
                        self.edit_access = true;
                    }
                });
                if !short || self.chosen.is_none() {
                    caption(ui, &self.url);
                }
                return;
            }
            ui.horizontal_wrapped(|ui| {
                form_step(ui, "1", "Acesso");
                if !self.ports.is_empty() && ui.button("Recolher").clicked() {
                    self.edit_access = false;
                }
            });
            let mut web = self.web;
            protocol_selector(ui, &mut web);
            self.set_protocol(web);
            caption(ui, "IPv4 ou URL do equipamento");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.url)
                        .hint_text("192.168.1.108")
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(8, 7)),
                )
                .changed()
            {
                self.chosen = None;
                self.password.clear();
                self.clear_ports();
            }
            if let Some(d) = self.blocked_target() {
                ui.colored_label(Color32::DARK_RED, d.warning());
                return;
            }
            let mut changed = self.vault.fill(
                ui,
                self.web,
                self.chosen.and_then(|i| self.devices.get(i)),
                &mut self.user,
                &mut self.password,
                &mut self.status,
            );
            changed |= login_fields(
                ui,
                if self.web {
                    "Usuário do painel web"
                } else {
                    "Usuário ONVIF"
                },
                &mut self.user,
                &mut self.password,
            );
            if changed && !self.ports.iter().any(|p| p.token.starts_with("sdk:")) {
                self.clear_ports();
            }
            let sdk = self.sdk_interface_available();
            if self.web {
                if let Some(d) = self
                    .chosen
                    .and_then(|i| self.devices.get(i))
                    .filter(|d| d.outside && !d.blocked())
                {
                    caption(
                        ui,
                        if sdk {
                            "Fora da sub-rede. O SDK lê o IP, a máscara e o gateway sem senha. Informe o acesso atual para aplicar alterações."
                        } else if d.detail("initialization") == "new" {
                            "Após inicializar a câmera, atualize a busca local para confirmar o estado."
                        } else {
                            "Fora da sub-rede. Atualize a busca local para confirmar MAC e série. O CGI requer acesso ao painel web."
                        },
                    );
                }
            }
            ui.horizontal_wrapped(|ui| {
                let direct = self.connection().usable()
                    && !self.url.trim().is_empty()
                    && !self.user.trim().is_empty();
                if primary(
                    ui,
                    if sdk {
                        "Ler interfaces · SDK"
                    } else {
                        "Ler interfaces"
                    },
                    sdk || direct,
                ) {
                    self.request("ports");
                }
                if sdk
                    && ui
                        .add_enabled(direct, egui::Button::new("Ler via CGI"))
                        .clicked()
                {
                    self.request("web_ports");
                }
                if ui
                    .add_enabled(
                        self.connection().usable()
                            && !self.url.trim().is_empty()
                            && !self.user.trim().is_empty(),
                        egui::Button::new("Consultar modelo"),
                    )
                    .clicked()
                {
                    self.request("model");
                }
                if ui
                    .add_enabled(
                        !self.url.trim().is_empty(),
                        egui::Button::new("Abrir painel web"),
                    )
                    .clicked()
                {
                    self.request("panel");
                }
            });
        });
        form_card(ui, |ui| {
            if short
                && self.port.is_some_and(|i| {
                    !self.ports[i].multiple && !self.ports[i].token.starts_with("sdk:")
                })
            {
                ui.horizontal_wrapped(|ui| {
                    form_step(ui, "2", "Rede IPv4");
                    ui.checkbox(&mut self.dhcp, "Obter endereço por DHCP");
                });
            } else {
                form_step(ui, "2", "Rede IPv4");
            }
            if self.ports.is_empty() {
                ui.label("Leia as interfaces para carregar a configuração atual.");
                return;
            }
            if !short {
                caption(ui, "Interface do equipamento");
            }
            let mut selected = self.port;
            egui::ComboBox::from_id_salt("port")
                .width(ui.available_width())
                .truncate()
                .selected_text(
                    self.port
                        .map(|i| self.ports[i].label.as_str())
                        .unwrap_or("Selecione a interface"),
                )
                .show_ui(ui, |ui| {
                    for (i, p) in self.ports.iter().enumerate() {
                        ui.selectable_value(&mut selected, Some(i), &p.label);
                    }
                });
            if selected != self.port {
                if let Some(i) = selected {
                    self.select_port(i);
                }
            }
            let Some(i) = self.port else { return };
            if self.ports[i].multiple {
                ui.label("Esta interface possui vários IPv4 fixos. Edite pelo painel web.");
                return;
            }
            if self.ports[i].token.starts_with("sdk:") {
                caption(ui, "SDK · escolha um IP fixo livre na rede desta placa. Confirmação por MAC e releitura pelo painel web.");
            } else if !short {
                ui.checkbox(&mut self.dhcp, "Obter endereço por DHCP");
            }
            if self.dhcp {
                ui.label("A rede selecionada precisa ter um servidor DHCP.");
            } else {
                let editable = self.web || self.ports[i].gateway.is_some();
                ui.columns(3, |cols| {
                    form_field(&mut cols[0], "Endereço IPv4", &mut self.address, false);
                    form_field(&mut cols[1], "Máscara de sub-rede", &mut self.mask, false);
                    caption(&mut cols[2], "Gateway IPv4");
                    cols[2].add_enabled(
                        editable,
                        egui::TextEdit::singleline(&mut self.gateway)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(8, 7))
                            .hint_text("Sem gateway"),
                    );
                });
                if ui
                    .add_enabled(
                        self.busy.is_empty() && !self.polling && !self.ports[i].multiple,
                        egui::Button::new("Escolher IP no mapa"),
                    )
                    .clicked()
                {
                    self.open_picker(i);
                }
                if !self.web && editable {
                    caption(ui, "No ONVIF, o gateway vale para todo o equipamento.");
                }
                if !editable {
                    ui.label("Gateway indisponível para edição por ONVIF. Consulte pelo painel web (CGI).");
                }
            }
            let validation = if self.dhcp {
                Ok(())
            } else {
                validate_static(
                    &self.address,
                    &self.mask,
                    &self.gateway,
                    self.gateway.trim() != self.ports[i].gateway.as_deref().unwrap_or("")
                        || self.ports[i].address != self.address.trim()
                        || self.ports[i].prefix != mask_prefix(&self.mask),
                )
            };
            let destination_error = self.destination_error(&self.ports[i]);
            let validation = validation.and(destination_error.as_deref().map_or(Ok(()), Err));
            if let Err(reason) = validation {
                ui.colored_label(egui::Color32::DARK_RED, reason);
            }
            ui.separator();
            let mac = &self.ports[i].mac;
            if !mac.is_empty() {
                caption(ui, &format!("MAC da interface · {mac}"));
            }
            if self.verification.is_some() {
                caption(
                    ui,
                    "Conclua ou descarte a verificação pendente antes de alterar a rede.",
                );
            }
            if primary(
                ui,
                "Revisar alteração",
                validation.is_ok() && self.verification.is_none(),
            ) {
                self.confirm = true;
            }
        });
    }
}
fn mask_prefix(mask: &str) -> Option<u8> {
    let bits = u32::from(mask.trim().parse::<std::net::Ipv4Addr>().ok()?);
    let prefix = bits.leading_ones();
    (prefix > 0 && bits.count_ones() == prefix).then_some(prefix as u8)
}
fn validate_static(
    address: &str,
    mask: &str,
    gateway: &str,
    check_gateway: bool,
) -> Result<(), &'static str> {
    let prefix =
        mask_prefix(mask).ok_or("Informe uma máscara contínua, por exemplo 255.255.255.0.")?;
    let host = |s: &str| {
        let ip = s.trim().parse::<std::net::Ipv4Addr>().ok()?;
        if !matches!(ip.octets()[0],1..=126|128..=223) {
            return None;
        }
        let value = u32::from(ip);
        let hosts = !(u32::MAX << (32 - prefix));
        if prefix < 31 && (value & hosts == 0 || value & hosts == hosts) {
            return None;
        }
        Some(value)
    };
    let ip = host(address).ok_or("Informe um IPv4 de equipamento válido para essa máscara.")?;
    if check_gateway && !gateway.trim().is_empty() {
        let gw = host(gateway).ok_or("Informe um gateway IPv4 válido para essa máscara.")?;
        if gw == ip || (ip ^ gw) & (u32::MAX << (32 - prefix)) != 0 {
            return Err(
                "O gateway deve estar na mesma sub-rede e ter um IP diferente do equipamento.",
            );
        }
    }
    Ok(())
}
fn range_field(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) -> egui::Response {
    caption(ui, label);
    let width = ui.available_width().min(230.);
    ui.add(
        egui::TextEdit::singleline(value)
            .id_salt(label)
            .hint_text(hint)
            .desired_width(width),
    )
}
fn suggested_end(start: &str) -> String {
    let Some((prefix, _)) = start.trim().rsplit_once('.') else {
        return String::new();
    };
    let candidate = format!("{prefix}.0");
    if candidate.parse::<std::net::Ipv4Addr>().is_ok() {
        format!("{prefix}.")
    } else {
        String::new()
    }
}
fn validate_range(start: &str, end: &str) -> Result<(), &'static str> {
    use std::net::Ipv4Addr;
    let parse = |s: &str| {
        s.trim()
            .parse::<Ipv4Addr>()
            .ok()
            .filter(|ip| matches!(ip.octets()[0], 1..=126 | 128..=223))
            .map(u32::from)
    };
    if start.trim().is_empty() || end.trim().is_empty() {
        return Err("Preencha os dois campos. Limite de 1.024 endereços.");
    }
    let first = parse(start).ok_or("Informe um IPv4 inicial válido.")?;
    let last = parse(end).ok_or("Informe um IPv4 final válido.")?;
    let span = last
        .checked_sub(first)
        .ok_or("O IP final deve ser igual ou superior ao inicial.")?;
    if span >= 1024 {
        return Err("A faixa pode conter até 1.024 endereços.");
    }
    Ok(())
}
fn decode<T: serde::de::DeserializeOwned>(data: Value) -> Result<T, String> {
    serde_json::from_value(data).map_err(|e| e.to_string())
}
const INFO_GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "Identificação",
        &[
            ("model", "Modelo"),
            ("kind", "Tipo"),
            ("serial", "Número de série"),
        ],
    ),
    (
        "Rede",
        &[
            ("mac", "MAC"),
            ("mac_origins", "Origem do MAC"),
            ("origins", "Fontes da busca"),
            ("port", "Porta de serviço"),
            ("mask", "Máscara de sub-rede"),
            ("gateway", "Gateway"),
        ],
    ),
    (
        "Firmware",
        &[
            ("firmware", "Versão"),
            ("date", "Data da versão"),
            ("fw_state", "Estado"),
            ("fw_time", "Última leitura"),
            ("fw_source", "Origem"),
        ],
    ),
];

fn missing_details(d: &Device) -> Vec<&'static str> {
    INFO_GROUPS
        .iter()
        .flat_map(|(_, fields)| fields.iter().copied())
        .filter(|(key, _)| {
            matches!(
                *key,
                "model"
                    | "kind"
                    | "serial"
                    | "mac"
                    | "port"
                    | "mask"
                    | "gateway"
                    | "firmware"
                    | "date"
            ) && d.detail(key).trim().is_empty()
        })
        .map(|(key, label)| match key {
            "firmware" => "Versão do firmware",
            "date" => "Data do firmware",
            _ => label,
        })
        .collect()
}
fn different_serial(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && !b.trim().is_empty() && !a.trim().eq_ignore_ascii_case(b.trim())
}
impl Device {
    fn copy_firmware_history(&self, target: &mut std::collections::BTreeMap<String, String>) {
        if self.detail("firmware").is_empty() {
            return;
        }
        target.remove("date");
        for k in ["firmware", "date", "fw_time", "fw_source"] {
            if let Some(v) = self.info.get(k) {
                target.insert(k.into(), v.clone());
            }
        }
        target.insert("fw_state".into(), "Última versão conhecida".into());
    }
    fn clear_firmware(&mut self) {
        for key in ["firmware", "date", "fw_state", "fw_time", "fw_source"] {
            self.info.remove(key);
        }
    }
    fn mark_firmware(&mut self, when: &str, source: &str) {
        self.info.insert("fw_time".into(), when.into());
        self.info.insert("fw_source".into(), source.into());
        self.info
            .insert("fw_state".into(), "Informado nesta leitura".into());
    }
    fn state(&self) -> (&'static str, Color32) {
        match self.detail("initialization") {
            "ready" => ("Inicializado", DARK_GREEN),
            "new" => ("Não inicializado", NEW_DEVICE),
            _ => ("Estado desconhecido", SLATE),
        }
    }
    fn blocked(&self) -> bool {
        self.conflict() || !self.detail("inventory_issue").is_empty()
    }
    fn warning(&self) -> String {
        let issue = self.detail("inventory_issue");
        if issue.is_empty() {
            return "Conflito de identidade ou IP. Confira os MACs e repita a busca.".into();
        }
        format!("{issue}. Confira o MAC e a série no Inventário. Remova o cadastro antigo somente se confirmar a substituição e repita a busca.")
    }
    fn conflict(&self) -> bool {
        self.detail("conflict") == "true"
    }
    fn detail(&self, key: &str) -> &str {
        match key {
            "model" => &self.model,
            "mac" => &self.mac,
            "origins" => self
                .info
                .get(key)
                .map(String::as_str)
                .unwrap_or(&self.source),
            _ => self.info.get(key).map(String::as_str).unwrap_or(""),
        }
    }
}

fn detail_row(ui: &mut egui::Ui, label: &str, value: &str) {
    let width = ui.available_width();
    let text = if value.is_empty() {
        RichText::new("Não informado").color(SLATE)
    } else {
        RichText::new(value).monospace().color(INK)
    };
    if width < 340. {
        caption(ui, label);
        ui.add(egui::Label::new(text).wrap().selectable(true));
    } else {
        let label_width = (width * 0.34).min(175.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(label_width, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(label_width);
                    caption(ui, label);
                },
            );
            let remaining = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(remaining, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(remaining);
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                },
            );
        });
    }
}
const EYE_WIDTH: f32 = 38.;
fn eye_button(ui: &mut egui::Ui, d: &Device) -> bool {
    let ip = &d.ip;
    if d.blocked() {
        let label = format!("Ver conflito de identificação em {ip}");
        let button = ui
            .add(
                egui::Button::new(RichText::new("!").strong().color(Color32::DARK_RED))
                    .min_size(egui::vec2(EYE_WIDTH, 30.)),
            )
            .on_hover_text(&label);
        button.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone())
        });
        return button.clicked();
    }
    let response = ui
        .add(egui::Button::new("").min_size(egui::vec2(EYE_WIDTH, 30.)))
        .on_hover_text(format!("Ver informações de {ip}"));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("Ver informações de {ip}"),
        )
    });
    let center = response.rect.center();
    for sign in [-1., 1.] {
        let points = (0..=16)
            .map(|n| {
                let x = n as f32 / 8. - 1.;
                center + egui::vec2(10. * x, sign * 5. * (1. - x * x))
            })
            .collect();
        ui.painter().add(egui::Shape::line(
            points,
            egui::Stroke::new(1.5_f32, DARK_GREEN),
        ));
    }
    ui.painter().circle_filled(center, 2.4, DARK_GREEN);
    response.clicked()
}
fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(13.).color(SLATE));
}
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(21.).strong().color(INK));
    ui.add_space(6.);
}
fn form_card(ui: &mut egui::Ui, draw: impl FnOnce(&mut egui::Ui)) {
    if ui.ctx().screen_rect().height() >= 550. {
        return card(ui, draw);
    }
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke((1., BORDER))
        .corner_radius(8)
        .inner_margin(9)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.;
            draw(ui);
        });
}
fn card(ui: &mut egui::Ui, draw: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke((1., BORDER))
        .corner_radius(8)
        .inner_margin(if ui.available_width() < 320. { 12 } else { 16 })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            draw(ui);
        });
}
fn full_action(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
            .fill(DARK_GREEN)
            .stroke((1., DARK_GREEN))
            .min_size(egui::vec2(ui.available_width(), 36.)),
    )
    .clicked()
}
fn primary(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
            .fill(DARK_GREEN)
            .stroke((1., DARK_GREEN))
            .min_size(Vec2::new(0., 32.)),
    )
    .clicked()
}
impl eframe::App for App {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.picker.close();
        if self.busy == "scan" {
            self.scan_control.stop();
        }
    }
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.display.update(ctx, frame);
        self.firewall.tick(ctx, self.connection());
        // Open on the UI thread, after the click and before rendering the next frame.
        if self.busy == "export_csv" {
            let result = if self.activity.exporting_connections {
                csv_dialog::connections(frame)
            } else if self.backups.exporting {
                csv_dialog::backups(frame)
            } else {
                csv_dialog::choose(frame, self.activity.exporting_batch)
            }
                .map(|file| json!({"file":file}))
                .map_err(bridge::Failure::rejected);
            if let Err(message) = self.receive(Reply {
                op: "export_csv".into(),
                result,
            }) {
                self.status = message;
                self.error = true;
            }
        }
        while let Ok(reply) = self.bridge.rx.try_recv() {
            let details = reply.op == "details";
            if let Err(e) = self.receive(reply) {
                if details {
                    self.info_status = e.clone();
                }
                self.status = e;
                self.error = true;
            }
        }
        self.monitor_tick();
        self.poll_restart();
        self.poll_return();
        if self.busy.is_empty()
            && !self.polling
            && !self.confirm
            && self.conflict_view.is_none()
            && self.details.is_none()
            && self.preview.is_none()
            && self.encoder.is_none()
            && self.health.is_none()
            && self.mosaic.is_none()
            && !self.batch.locked()
            && !self.picker.open
            && self.plan.is_none()
            && !self.updates.open
            && self.last_poll.elapsed() > Duration::from_secs(3)
        {
            self.request("links");
        }
        ctx.request_repaint_after(Duration::from_millis(
            if self.busy.is_empty() && !self.polling {
                350
            } else {
                75
            },
        ));
        self.navigation(ctx);
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(if self.error {
                        Color32::from_rgb(255, 240, 235)
                    } else {
                        Color32::WHITE
                    })
                    .inner_margin(egui::Margin::symmetric(16, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.monitor_status(ui);
                    if self.verification.is_some() && self.page != Page::Configuration {
                        if ui.button("Verificar MAC pendente").clicked() {
                            self.navigate(Page::Configuration);
                        }
                    }
                    if self.busy == "scan" {
                        let stopped = self.scan_control.stopped();
                        let p = self.scan_control.progress();
                        let seconds = self.scan_start.elapsed().as_secs();
                        if ui
                            .add_enabled(
                                !stopped,
                                egui::Button::new(if stopped {
                                    "Cancelando…"
                                } else {
                                    "Cancelar busca"
                                }),
                            )
                            .clicked()
                        {
                            self.scan_control.stop();
                        }
                        ui.spinner();
                        ui.monospace(format!("{:02}:{:02}", seconds / 60, seconds % 60));
                        if !stopped {
                            let narrow = ctx.screen_rect().width() < 650.;
                            if p.total > 0 {
                                ui.strong(if narrow { "ICMP" } else { p.label() });
                                ui.monospace(format!("{} / {}", p.done, p.total));
                                ui.add(
                                    egui::ProgressBar::new(p.done as f32 / p.total as f32)
                                        .desired_width(if narrow { 90. } else { 150. })
                                        .desired_height(9.)
                                        .fill(DARK_GREEN),
                                );
                            } else {
                                ui.strong(p.label());
                            }
                        }
                        return;
                    }
                    if !self.busy.is_empty() {
                        ui.spinner();
                        if self.busy == "backup_library" { self.backups.progress(ui); }
                        self.stop_batch_ui(ui);
                        self.stop_watch_ui(ui);
                    }
                    ui.label(RichText::new(&self.status).color(if self.error {
                        Color32::from_rgb(151, 56, 34)
                    } else {
                        INK
                    }));
                });
            });
        self.batch_footer(ctx);
        self.maintenance_footer(ctx);
        self.workspace_panels(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(WALL).inner_margin(
                if ctx.screen_rect().width() < 850. {
                    10
                } else {
                    16
                },
            ))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt((
                        "workspace",
                        self.page as u8,
                        self.page == Page::History && self.activity.connections_tab,
                        self.map_view,
                        (self.page == Page::Batch).then(|| self.batch.review_position()),
                        (self.page == Page::Maintenance).then(|| self.maintenance.view()),
                        self.page == Page::Configuration
                            && !self.ports.is_empty()
                            && !self.edit_access,
                        self.page == Page::Credentials && self.vault.is_personal(),
                    ))
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_enabled_ui(self.busy.is_empty() && !self.confirm, |ui| {
                            if matches!(
                                self.page,
                                Page::Configuration | Page::Maintenance | Page::Credentials
                            ) {
                                ui.set_max_width(ui.available_width().min(810.));
                                if ctx.screen_rect().height() < 550. {
                                    ui.spacing_mut().item_spacing.y = 5.;
                                }
                                if self.page != Page::Credentials || self.vault.is_personal() {
                                    self.editor_header(ui);
                                }
                            }
                            match self.page {
                                Page::Discovery => self.discover_ui(ui),
                                Page::Credentials => self.credentials_ui(ui),
                                Page::History => self.history_ui(ui),
                                Page::Inventory => self.inventory_ui(ui),
                                Page::Batch => self.batch_ui(ui),
                                Page::Configuration => {
                                    self.config_ui(ui);
                                    self.maintenance_shortcuts(ui);
                                }
                                Page::Maintenance => form_card(ui, |ui| self.maintenance_ui(ui)),
                            }
                        });
                    });
            });
        if self.picker.open {
            self.picker_ui(ctx);
        } else if self.firewall.open {
            self.firewall_modal(ctx);
        } else if self.encoder.is_some() {
            self.encoder_ui(ctx);
        } else if self.health.is_some() {
            self.health_ui(ctx);
        } else {
            self.device_modal(ctx);
            self.mosaic_ui(ctx);
            self.preview_ui(ctx);
        }
        if self.confirm {
            egui::Modal::new(egui::Id::new("confirm")).show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width()-60.).clamp(275.,530.));
                form_step(ui,"3","Conferir alteração de rede");
                egui::ScrollArea::vertical().id_salt("apply-review").max_height((ctx.screen_rect().height()-175.).max(140.)).show(ui,|ui|{
                ui.label(format!("Equipamento: {}", self.url));
                if let Some(i) = self.port {
                    ui.label(format!("Interface: {}", self.ports[i].label));
                }
                if let Some(p)=self.port.and_then(|i|self.ports.get(i)){
                    if p.token.starts_with("sdk:"){ui.colored_label(NEW_DEVICE,"SDK · a câmera poderá ficar temporariamente inacessível.");}
                    if !p.mac.is_empty(){ui.label(format!("MAC da interface · {}",p.mac));}
                    let plan=json!({"previous":p.address,"oldGateway":p.gateway,"oldPrefix":p.prefix,"oldDhcp":p.dhcp,"gateway":if self.gateway.trim().is_empty()&&p.gateway.is_none(){None}else{Some(self.gateway.trim())},"prefix":mask_prefix(&self.mask),"address":self.address.trim(),"dhcp":self.dhcp});
                    review::network_ui(ui,&plan,None);
                }
                });
                ui.colored_label(NEW_DEVICE,"A alteração pode interromper a conexão atual.");
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        self.confirm = false;
                    }
                    if primary(ui, "Confirmar alteração", true) {
                        self.confirm = false;
                        self.request("apply");
                    }
                });
            });
        }
        self.monitor_dialog(ctx);
        self.plan_dialog(ctx,frame);
        self.update_dialog(ctx);
    }
}
fn main() -> eframe::Result {
    firewall::admin_entry();
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--diagnostico")) {
        let b = bridge::Bridge::new(Default::default());
        if b.tx.send(serde_json::json!({"op":"compatibility"})).is_ok() {
            if let Ok(reply) = b.rx.recv() {
                println!(
                    "{}",
                    reply
                        .result
                        .unwrap_or_else(|e| serde_json::json!({"error":e.message}))
                );
            }
        }
        return Ok(());
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--rede")) {
        if let Err(error) = runtime::run() {
            println!("{}", serde_json::json!({"ok":false,"error":error}));
        }
        return Ok(());
    }
    // Use one logical DPI for this window. Windows composes it at the
    // destination monitor's scale without winit resizing it again mid-drag.
    #[link(name = "user32")]
    extern "system" {
        fn SetProcessDPIAware() -> i32;
    }
    unsafe {
        SetProcessDPIAware();
    }
    startup::launch();
    Ok(())
}
fn window_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!(
                "Dispositivos Ethernet {} · {} bits",
                env!("CARGO_PKG_VERSION"),
                usize::BITS
            ))
            .with_icon(egui::IconData {
                rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec(),
                width: 64,
                height: 64,
            })
            .with_inner_size([1150., 740.])
            .with_min_inner_size([525., 430.]),
        ..Default::default()
    }
}
