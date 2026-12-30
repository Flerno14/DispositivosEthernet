use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
};

#[derive(Default, Clone, Deserialize, serde::Serialize, PartialEq)]
#[serde(default)]
struct Labels {
    alias: String,
    client: String,
    site: String,
    groups: String,
}
fn groups(text: &str) -> impl Iterator<Item = &str> {
    text.split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}
fn clean_groups(text: &str) -> String {
    let mut seen = BTreeSet::new();
    groups(text)
        .filter(|g| seen.insert(g.to_lowercase()))
        .collect::<Vec<_>>()
        .join(", ")
}
impl Labels {
    fn clean(&mut self) {
        self.alias = self.alias.trim().into();
        self.client = self.client.trim().into();
        self.site = self.site.trim().into();
        self.groups = clean_groups(&self.groups);
    }
}

#[derive(Default, Clone, Deserialize, serde::Serialize, PartialEq)]
#[serde(default)]
struct Record {
    moves: Vec<Move>,
    labels: Labels,
    ip: String,
    model: String,
    serial: String,
    kind: String,
    seen: String,
    firmware: String,
    fw_time: String,
    fw_source: String,
    date: String,
    mask: String,
    gateway: String,
    source: String,
}
#[derive(PartialEq)]
struct Filter(String, String, String, String, bool, bool, bool);
#[derive(Clone, Deserialize, serde::Serialize, PartialEq)]
struct Move {
    when: String,
    from: String,
    to: String,
    source: String,
}
mod backup;
type Records = BTreeMap<String, Record>;
#[derive(Default)]
struct Edit {
    key: String,
    labels: Labels,
    remove: bool,
}
#[derive(Default, Copy, Clone, PartialEq)]
enum CatalogOrder {
    Address,
    Name,
    #[default]
    Client,
    Last,
}

fn catalog_fields(width: f32) -> [f32; 4] {
    // Available space after the selection column, end actions and inner margins.
    let space = width - 40. - if width >= 760. { 249. } else { 107. };
    let client = if width >= 760. {
        (space * 0.24).clamp(122., 285.)
    } else {
        0.
    };
    let seen = if width >= 960. { 164. } else { 0. };
    [150., space - 150. - client - seen, client, seen]
}
fn cell(ui: &mut egui::Ui, x: f32, w: f32, first: &str, second: &str, color: Color32) {
    if w <= 0. {
        return;
    }
    let top = ui.max_rect().top() + if second.is_empty() { 16. } else { 6. };
    let mut col = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
        egui::pos2(ui.max_rect().left() + x, top),
        egui::vec2(w - 8., 41.),
    )));
    col.spacing_mut().item_spacing.y = 2.;
    col.add(
        egui::Label::new(
            RichText::new(if first.is_empty() { "—" } else { first })
                .color(color)
                .strong(),
        )
        .truncate(),
    )
    .on_hover_text(first);
    if !second.is_empty() {
        col.add(egui::Label::new(RichText::new(second).color(SLATE).size(13.)).truncate())
            .on_hover_text(second);
    }
}
#[derive(Default)]
pub(super) struct Inventory {
    sort: CatalogOrder,
    reverse: bool,
    backups: backup::Backups,
    cached: Option<(Filter, std::rc::Rc<Vec<String>>)>,
    choices: Option<std::rc::Rc<(BTreeSet<String>, BTreeSet<String>)>>,
    live_cache: Option<std::rc::Rc<BTreeMap<String, usize>>>,
    details: Option<String>,
    site: String,
    missing: bool,
    profile: Option<(String, String)>,
    records: Records,
    path: Option<PathBuf>,
    revision: Option<Vec<u8>>,
    pub(super) warning: String,
    query: String,
    client: String,
    group: String,
    current_only: bool,
    unassigned: bool,
    edit: Option<Edit>,
    selected: BTreeSet<String>,
    bulk: Labels,
    reviewing: bool,
}
fn reliable(d: &Device) -> bool {
    !d.conflict()
        && (d.detail("catalog_web") == "true"
            || !matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP" | ""))
}
fn counts(devices: &[Device]) -> BTreeMap<String, usize> {
    let mut map = BTreeMap::new();
    for d in devices {
        if let Some(k) = favorites::normalized_mac(&d.mac) {
            *map.entry(k).or_default() += 1;
        }
    }
    map
}
impl Inventory {
    pub(super) fn plan_alias(&mut self,key:&str,alias:&str,devices:&mut [Device])->bool {
        let Some(row)=self.records.get_mut(key) else{return false};
        if different_serial(&row.serial,devices.iter().find(|d|favorites::normalized_mac(&d.mac).as_deref()==Some(key)).map_or("",|d|d.detail("serial"))){return false}
        row.labels.alias=alias.into(); self.annotate(devices); self.save(); self.warning.is_empty()
    }
    pub(super) fn saved_ips(&self) -> impl Iterator<Item = &str> {
        self.records.values().map(|row| row.ip.as_str())
    }
    pub(super) fn open(fav: &favorites::Favorites) -> Self {
        let Some(root) = std::env::var_os("LOCALAPPDATA") else {
            return Self {
                warning: "Pasta local indisponível. Inventário apenas nesta sessão.".into(),
                ..Default::default()
            };
        };
        let mut s = Self::load(
            PathBuf::from(root)
                .join("DispositivosEthernet")
                .join("inventario.json"),
        );
        if s.revision.is_none() && s.warning.is_empty() {
            for (mac, ip, model) in fav.saved() {
                if let Some(key) = favorites::normalized_mac(mac) {
                    s.records.insert(
                        key,
                        Record {
                            ip: ip.into(),
                            model: model.into(),
                            source: "Favorito anterior".into(),
                            ..Default::default()
                        },
                    );
                }
            }
            if !s.records.is_empty() {
                s.save();
            }
        }
        s
    }
    fn load(path: PathBuf) -> Self {
        let mut s = Self {
            backups: backup::Backups::at(path.clone()),
            path: Some(path.clone()),
            ..Default::default()
        };
        match fs::read(path) {
            Ok(bytes) => {
                match serde_json::from_slice::<Records>(&bytes) {
                    Ok(rows)
                        if rows
                            .keys()
                            .all(|k| favorites::normalized_mac(k).as_ref() == Some(k)) =>
                    {
                        s.records = rows;
                        s.revision = Some(bytes);
                    }
                    _ => {
                        s.path = None;
                        s.warning="Inventário inválido. Arquivo preservado. Alterações apenas nesta sessão.".into();
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                s.path = None;
                s.warning="Não foi possível abrir o inventário. Arquivo preservado. Alterações apenas nesta sessão.".into();
            }
        }
        s
    }
    pub(super) fn reset_live(&mut self) {
        self.live_cache = None;
        self.cached = None;
    }
    pub(super) fn set_profile(&mut self, profile: Option<(String, String)>) {
        self.reset_live();
        self.reset_bulk();
        self.edit = None;
        self.details = None;
        self.query.clear();
        self.group.clear();
        self.current_only = false;
        self.missing = false;
        self.unassigned = false;
        (self.client, self.site) = profile.clone().unwrap_or_default();
        self.profile = profile;
    }
    fn save(&mut self) {
        self.reset_live();
        self.choices = None;
        let Some(path) = &self.path else {
            return;
        };
        let write = || -> io::Result<Vec<u8>> {
            fs::create_dir_all(path.parent().unwrap())?;
            let _lock = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(0)
                .open(path.with_extension("lock"))?;
            let current = match fs::read(path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            if current != self.revision {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            let bytes = serde_json::to_vec(&self.records)?;
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&tmp, &bytes)?;
            fs::rename(tmp, path)?;
            Ok(bytes)
        };
        match write(){
            Ok(bytes)=>{self.revision=Some(bytes);self.warning.clear();}
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>self.warning="Outra instância alterou o inventário. Alterações apenas na memória. Exporte o CSV antes de reabrir.".into(),
            Err(_)=>self.warning="Erro ao salvar o inventário. Alterações apenas na memória. Exporte o CSV antes de fechar.".into(),
        }
    }
    pub(super) fn observe(&mut self, devices: &mut [Device], only: Option<usize>, when: &str) {
        self.reset_live();
        let count = counts(devices);
        let mut dirty = false;
        for (i, d) in devices.iter_mut().enumerate() {
            let Some(key) = favorites::normalized_mac(&d.mac) else {
                continue;
            };
            if only.is_some_and(|n| n != i) || !reliable(d) || count[&key] != 1 {
                continue;
            }
            let new_record = !self.records.contains_key(&key);
            let row = self.records.entry(key).or_default();
            if different_serial(&row.serial, d.detail("serial")) {
                continue;
            }
            let old = row.clone();
            if let Some((client, site)) = &self.profile {
                if new_record {
                    row.labels.client = client.clone();
                    row.labels.site = site.clone();
                }
            }
            if row.ip != d.ip {
                if !row.ip.is_empty() && !d.ip.is_empty() {
                    row.moves.insert(
                        0,
                        Move {
                            when: when.into(),
                            from: row.ip.clone(),
                            to: d.ip.clone(),
                            source: d.source.clone(),
                        },
                    );
                    row.moves.truncate(100);
                }
                row.mask.clear();
                row.gateway.clear();
            }
            row.ip = d.ip.clone();
            row.seen = when.into();
            row.source = if d.detail("catalog_web") == "true" {
                "Painel web".into()
            } else {
                d.source.clone()
            };
            for (field, val) in [
                (&mut row.model, d.model.as_str()),
                (&mut row.serial, d.detail("serial")),
                (&mut row.kind, d.detail("kind")),
                (&mut row.mask, d.detail("mask")),
                (&mut row.gateway, d.detail("gateway")),
            ] {
                if !val.is_empty() {
                    *field = val.into();
                }
            }
            if !d.detail("firmware").is_empty() && d.detail("fw_state") != "Última versão conhecida"
            {
                row.firmware = d.detail("firmware").into();
                row.date = d.detail("date").into();
                row.fw_time = d.detail("fw_time").into();
                row.fw_source = d.detail("fw_source").into();
            }
            dirty |= old != *row;
        }
        self.annotate(devices);
        if dirty {
            self.save();
        }
    }
    pub(super) fn invalidate(&mut self, d: &Device) {
        if let Some(r) = favorites::normalized_mac(&d.mac).and_then(|k| self.records.get_mut(&k)) {
            if different_serial(&r.serial, d.detail("serial"))
                || !d.detail("inventory_issue").is_empty()
            {
                return;
            }
            r.firmware.clear();
            r.fw_time.clear();
            r.fw_source.clear();
            r.date.clear();
            r.mask.clear();
            r.gateway.clear();
            self.save();
        }
    }
    pub(super) fn known_serial(&self, key: &str) -> &str {
        self.records.get(key).map_or("", |r| r.serial.as_str())
    }
    fn annotate(&self, devices: &mut [Device]) {
        let count = counts(devices);
        for d in devices {
            for k in ["alias", "client", "site", "groups", "inventory_issue"] {
                d.info.remove(k);
            }
            let Some(key) = favorites::normalized_mac(&d.mac) else {
                continue;
            };
            if count[&key] != 1 {
                if d.detail("fw_state") == "Última versão conhecida" {
                    d.clear_firmware();
                }
                d.info
                    .insert("inventory_issue".into(), "MAC repetido".into());
                continue;
            }
            let Some(row) = self.records.get(&key) else {
                continue;
            };
            if different_serial(&row.serial, d.detail("serial")) {
                if d.detail("fw_state") == "Última versão conhecida" {
                    d.clear_firmware();
                }
                d.info.insert(
                    "inventory_issue".into(),
                    format!(
                        "Série recebida {} difere da cadastrada {}",
                        d.detail("serial"),
                        row.serial
                    ),
                );
                continue;
            }
            if !reliable(d) {
                continue;
            }
            let l = &row.labels;
            for (k, v) in [
                ("alias", &l.alias),
                ("client", &l.client),
                ("site", &l.site),
                ("groups", &l.groups),
            ] {
                if !v.is_empty() {
                    d.info.insert(k.into(), v.clone());
                }
            }
            if d.detail("firmware").is_empty() && !row.firmware.is_empty() {
                for (k, v) in [
                    ("firmware", &row.firmware),
                    ("fw_time", &row.fw_time),
                    ("fw_source", &row.fw_source),
                    ("date", &row.date),
                ] {
                    d.info.insert(k.into(), v.clone());
                }
                d.info
                    .insert("fw_state".into(), "Última versão conhecida".into());
            }
        }
    }
    fn visible(&self, live: &BTreeMap<String, usize>) -> Vec<String> {
        let q = self.query.trim().to_lowercase();
        let compact = q.replace([':', '-', '.'], "");
        let mut keys = self
            .records
            .iter()
            .filter(|(key, r)| {
                let l = &r.labels;
                (!self.current_only || live.contains_key(*key))
                    && (!self.missing || !live.contains_key(*key))
                    && (self.site.is_empty() || l.site == self.site)
                    && (!self.unassigned || l.client.is_empty())
                    && (self.client.is_empty() || l.client == self.client)
                    && (self.group.is_empty() || groups(&l.groups).any(|g| g == self.group))
                    && (q.is_empty()
                        || [
                            &r.ip, &r.model, &r.serial, &r.kind, &l.alias, &l.client, &l.site,
                            &l.groups,
                        ]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&q))
                        || (!compact.is_empty()
                            && key.replace('-', "").to_ascii_lowercase().contains(&compact)))
            })
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        let records = &self.records;
        match self.sort {
            CatalogOrder::Address => {
                keys.sort_by_cached_key(|k| records[k].ip.parse::<std::net::Ipv4Addr>().ok())
            }
            CatalogOrder::Name => keys.sort_by_cached_key(|k| {
                let r = &records[k];
                (r.labels.alias.to_lowercase(), r.model.to_lowercase())
            }),
            CatalogOrder::Last => keys.sort_by(|a, b| records[a].seen.cmp(&records[b].seen)),
            CatalogOrder::Client => keys.sort_by_cached_key(|key| {
                let r = &self.records[key];
                (
                    r.labels.client.to_lowercase(),
                    r.labels.site.to_lowercase(),
                    r.labels.alias.to_lowercase(),
                    r.ip.parse::<std::net::Ipv4Addr>().ok(),
                )
            }),
        }
        if self.reverse {
            keys.reverse();
        }
        keys
    }
    fn csv(&self, keys: &[String], live: &BTreeMap<String, usize>) -> String {
        let mut out=String::from("\u{feff}Cliente;Local;Grupos;Apelido;Último IP;MAC;Modelo;Tipo;Série;Última máscara;Último gateway;Último firmware;Data da versão;Leitura do firmware;Origem do firmware;Última observação;Origem;Na busca atual\r\n");
        for k in keys {
            let r = &self.records[k];
            let l = &r.labels;
            let fields: [&str; 18] = [
                &l.client,
                &l.site,
                &l.groups,
                &l.alias,
                &r.ip,
                k,
                &r.model,
                &r.kind,
                &r.serial,
                &r.mask,
                &r.gateway,
                &r.firmware,
                &r.date,
                &r.fw_time,
                &r.fw_source,
                &r.seen,
                &r.source,
                if live.contains_key(k) {
                    "Sim"
                } else {
                    "Sem confirmação"
                },
            ];
            out.push_str(
                &fields
                    .into_iter()
                    .map(activity::csv_value)
                    .collect::<Vec<_>>()
                    .join(";"),
            );
            out.push_str("\r\n");
        }
        out
    }
}

pub(super) fn labels_ui(ui: &mut egui::Ui, d: &Device) {
    if !d.detail("inventory_issue").is_empty() {
        ui.colored_label(NEW_DEVICE, d.detail("inventory_issue"));
        return;
    }
    if !d.detail("alias").is_empty() {
        ui.label(RichText::new(d.detail("alias")).strong().color(DARK_GREEN));
    }
    let parts = ["client", "site", "groups"]
        .map(|k| d.detail(k))
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    if !parts.is_empty() {
        caption(ui, &parts.join(" · "));
    }
}
const FILTER_WIDTH: f32 = 175.;
fn filter_pair(
    ui: &mut egui::Ui,
    client: &mut String,
    group: &mut String,
    clients: &BTreeSet<String>,
    tags: &BTreeSet<String>,
) {
    let width = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    if width < 2. * FILTER_WIDTH + gap {
        dropdown(ui, "Todos os clientes", client, clients, width);
        dropdown(ui, "Todos os grupos", group, tags, width);
    } else {
        let w = ((width - gap) / 2.).floor().min(280.);
        ui.horizontal(|ui| {
            dropdown(ui, "Todos os clientes", client, clients, w);
            dropdown(ui, "Todos os grupos", group, tags, w);
        });
    }
}

fn inventory_filters(
    ui: &mut egui::Ui,
    inv: &mut Inventory,
    clients: &BTreeSet<String>,
    tags: &BTreeSet<String>,
) {
    let width = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let inline = width >= 405. + 2. * FILTER_WIDTH + 2. * gap;
    let search = |ui: &mut egui::Ui, query: &mut String| {
        ui.add(
            egui::TextEdit::singleline(query)
                .hint_text("Apelido, IP, MAC, série, modelo, cliente ou local")
                .desired_width(if inline { 385. } else { (width - 18.).max(1.) })
                .margin(egui::Margin::symmetric(8, 7)),
        );
    };
    if inline {
        ui.horizontal(|ui| {
            search(ui, &mut inv.query);
            filter_pair(ui, &mut inv.client, &mut inv.group, clients, tags);
        });
    } else {
        search(ui, &mut inv.query);
        filter_pair(ui, &mut inv.client, &mut inv.group, clients, tags);
    }
}

fn dropdown(
    ui: &mut egui::Ui,
    name: &str,
    selected: &mut String,
    values: &BTreeSet<String>,
    width: f32,
) {
    let resp = ui
        .allocate_ui_with_layout(
            egui::vec2(width, ui.spacing().interact_size.y),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(width);
                egui::ComboBox::from_id_salt(name)
                    .width(width)
                    .truncate()
                    .selected_text(if selected.is_empty() {
                        name
                    } else {
                        selected.as_str()
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(selected, String::new(), name);
                        for v in values {
                            ui.selectable_value(selected, v.clone(), v);
                        }
                    })
                    .response
            },
        )
        .inner;
    if !selected.is_empty() {
        resp.on_hover_text(selected.as_str());
    }
}
fn options<'a>(
    rows: impl Iterator<Item = (&'a str, &'a str)>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut clients, mut tags) = (BTreeSet::new(), BTreeSet::new());
    for (client, list) in rows {
        if !client.is_empty() {
            clients.insert(client.to_owned());
        }
        tags.extend(groups(list).map(str::to_owned));
    }
    (clients, tags)
}
impl Inventory {
    pub(super) fn alias(&self, key: &str) -> Option<&str> {
        self.records
            .get(key)
            .map(|r| r.labels.alias.as_str())
            .filter(|s| !s.is_empty())
    }
    pub(super) fn edit_key(&self, d: &Device) -> Option<String> {
        let k = favorites::normalized_mac(&d.mac)?;
        let row = self.records.get(&k)?;
        (reliable(d)
            && d.detail("inventory_issue").is_empty()
            && !different_serial(&row.serial, d.detail("serial")))
        .then_some(k)
    }
    pub(super) fn edit_record(&mut self, key: &str) {
        self.reset_bulk();
        if let Some(row) = self.records.get(key) {
            self.edit = Some(Edit {
                key: key.into(),
                labels: row.labels.clone(),
                remove: false,
            });
        }
    }
    fn live(&self, devices: &[Device]) -> BTreeMap<String, usize> {
        let count = counts(devices);
        devices
            .iter()
            .enumerate()
            .filter_map(|(i, d)| {
                let key = self.edit_key(d)?;
                (count[&key] == 1).then_some((key, i))
            })
            .collect()
    }
    fn editor_ui(&mut self, ui: &mut egui::Ui, devices: &mut [Device]) -> bool {
        let Some(mut edit) = self.edit.take() else {
            return false;
        };
        let Some(row) = self.records.get(&edit.key) else {
            return false;
        };
        let (clients, tags) = options(
            self.records
                .values()
                .map(|r| (r.labels.client.as_str(), r.labels.groups.as_str())),
        );
        let mut close = false;
        let mut save = false;
        let mut forget = false;
        card(ui, |ui| {
            ui.heading("Organizar equipamento");
            ui.horizontal_wrapped(|ui| {
                ui.strong(&row.model);
                ui.monospace(&edit.key);
                caption(ui, &format!("Último IP · {}", row.ip));
            });
            ui.separator();
            if edit.remove {
                ui.colored_label(NEW_DEVICE,"Remover este registro e seus dados locais? Uma nova busca poderá cadastrar o equipamento novamente, sem os nomes anteriores.");
                caption(
                    ui,
                    "A câmera, os favoritos e as credenciais permanecem inalterados.",
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Voltar").clicked() {
                        edit.remove = false;
                    }
                    forget = ui.button("Confirmar remoção").clicked();
                });
                return;
            }
            let l = &mut edit.labels;
            for (name, field) in [
                ("Apelido", &mut l.alias),
                ("Cliente", &mut l.client),
                ("Local ou setor", &mut l.site),
                ("Grupos separados por vírgula", &mut l.groups),
            ] {
                caption(ui, name);
                ui.horizontal_wrapped(|ui| {
                    let w = ui.available_width().min(420.);
                    ui.add(
                        egui::TextEdit::singleline(field)
                            .desired_width((w - 20.).max(100.))
                            .char_limit(if name.starts_with("Grupos") { 320 } else { 90 })
                            .margin(egui::Margin::symmetric(8, 6)),
                    );
                    if name == "Cliente" && !clients.is_empty() {
                        ui.menu_button("Usar existente", |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(180.)
                                .show(ui, |ui| {
                                    for v in &clients {
                                        if ui.button(v).clicked() {
                                            field.clone_from(v);
                                            ui.close_menu();
                                        }
                                    }
                                });
                        });
                    }
                    if name.starts_with("Grupos") && !tags.is_empty() {
                        ui.menu_button("Adicionar grupo", |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(180.)
                                .show(ui, |ui| {
                                    for v in &tags {
                                        if ui.button(v).clicked() {
                                            *field = clean_groups(&format!("{field}, {v}"));
                                            ui.close_menu();
                                        }
                                    }
                                });
                        });
                    }
                });
            }
            caption(
                ui,
                "As alterações ficam neste perfil do Windows e não modificam a câmera.",
            );
            ui.horizontal_wrapped(|ui| {
                save = primary(ui, "Salvar alterações", true);
                close = ui.button("Cancelar").clicked();
                if ui.button("Remover do inventário").clicked() {
                    edit.remove = true;
                }
            });
        });
        if save || forget {
            if forget {
                self.records.remove(&edit.key);
                self.selected.remove(&edit.key);
            } else {
                edit.labels.clean();
                self.records.get_mut(&edit.key).unwrap().labels = edit.labels;
            }
            self.client.clear();
            self.group.clear();
            self.unassigned = false;
            self.query.clear();
            self.save();
            self.annotate(devices);
        } else if !close {
            self.edit = Some(edit);
        }
        true
    }
}
impl App {
    pub(super) fn organization_filters(&mut self, ui: &mut egui::Ui) {
        if !self.inventory.warning.is_empty() {
            ui.colored_label(Color32::DARK_RED, &self.inventory.warning);
        }
        use device_list::StatusFilter::*;
        if self.page != Page::Discovery && self.list.status != All {
            let state = match self.list.status {
                Changed => "Mudanças",
                Conflict => "Conflitos",
                Cache => "Cache ARP",
                Pending => "Sem confirmação",
                All => "",
            };
            if ui
                .button(format!("Estado · {state}  ×"))
                .on_hover_text("Remover filtro de estado da descoberta")
                .clicked()
            {
                self.list.reset_status();
            }
        }
        let (clients, tags) = options(
            self.devices
                .iter()
                .chain(&self.activity.unconfirmed)
                .map(|d| (d.detail("client"), d.detail("groups"))),
        );
        let list = &mut self.list;
        if !clients.is_empty()
            || !tags.is_empty()
            || !list.client.is_empty()
            || !list.group.is_empty()
        {
            let summary = [list.client.as_str(), list.group.as_str()]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut controls = |ui: &mut egui::Ui| {
                filter_pair(ui, &mut list.client, &mut list.group, &clients, &tags);
                if (!list.client.is_empty() || !list.group.is_empty())
                    && ui.button("Limpar organização").clicked()
                {
                    list.client.clear();
                    list.group.clear();
                }
            };
            if ui.ctx().screen_rect().height() < 550. || ui.available_width() < 390. {
                egui::CollapsingHeader::new(if summary.is_empty() {
                    "Cliente e grupo".to_owned()
                } else {
                    format!("Filtro · {summary}")
                })
                .id_salt("org-filter")
                .show(ui, |ui| controls(ui));
            } else {
                controls(ui);
            }
        }
    }
    pub(super) fn inventory_ui(&mut self, ui: &mut egui::Ui) {
        if ui.ctx().screen_rect().height() < 540. {
            ui.spacing_mut().item_spacing.y = 4.;
            ui.heading("Inventário permanente");
        } else {
            heading(ui, "Inventário permanente");
        }
        let inv = &mut self.inventory;
        if !inv.warning.is_empty() {
            ui.colored_label(Color32::DARK_RED, &inv.warning);
        }
        if inv.editor_ui(ui, &mut self.devices) {
            return;
        }
        let enabled = self.busy.is_empty()
            && !self.batch.locked()
            && self.verification.is_none()
            && self.details.is_none()
            && self.preview.is_none();
        if inv.backup_ui(ui, enabled) {
            self.clear_link();
            self.status =
                "Inventário restaurado. Faça nova busca para confirmar os dados atuais.".into();
            return;
        }
        if inv.records.is_empty() {
            card(ui, |ui| {
                ui.strong("Nenhum equipamento salvo");
                caption(ui,"Faça uma busca para cadastrar equipamentos com MAC válido. Respostas apenas de cache ou ping e identidades ambíguas ficam de fora.");
                if primary(ui, "Ir para descoberta", true) {
                    self.page = Page::Discovery;
                }
            });
            return;
        }
        if let Some(key) = inv.details.clone() {
            if ui.button("Voltar ao inventário").clicked() {
                inv.details = None;
            }
            if let Some(r) = inv.records.get(&key) {
                card(ui, |ui| {
                    ui.heading(if r.labels.alias.is_empty() {
                        &r.ip
                    } else {
                        &r.labels.alias
                    });
                    for (name, v) in [
                        ("Cliente", &r.labels.client),
                        ("Local", &r.labels.site),
                        ("Grupos", &r.labels.groups),
                        ("IP", &r.ip),
                        ("MAC", &key),
                        ("Última observação", &r.seen),
                        ("Tipo", &r.kind),
                        ("Modelo", &r.model),
                        ("Série", &r.serial),
                        ("Máscara", &r.mask),
                        ("Gateway", &r.gateway),
                        ("Última versão", &r.firmware),
                        ("Data da versão", &r.date),
                        ("Leitura do firmware", &r.fw_time),
                        ("Origem do firmware", &r.fw_source),
                        ("Origem", &r.source),
                    ] {
                        if !v.is_empty() {
                            detail_row(ui, name, v);
                        }
                    }
                });
                ui.heading("Alterações de IP observadas");
                if r.moves.is_empty() {
                    caption(
                        ui,
                        "Nenhuma troca de endereço observada desde a versão 5.7.0.",
                    );
                }
                for change in &r.moves {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(&change.when);
                        ui.strong(format!("{} → {}", change.from, change.to));
                        caption(ui, &change.source);
                    });
                }
                ui.heading("Operações do perfil atual");
                ui.strong(self.profiles.label());
                self.activity.device_log(ui, &key, &r.serial);
                if ui.button("Editar cadastro").clicked() {
                    inv.edit_record(&key);
                }
            } else {
                inv.details = None;
            }
            return;
        }
        if inv.live_cache.is_none() {
            inv.live_cache = Some(std::rc::Rc::new(inv.live(&self.devices)));
        }
        let live = inv.live_cache.as_ref().unwrap().clone();
        let choices = inv
            .choices
            .get_or_insert_with(|| {
                std::rc::Rc::new(options(
                    inv.records
                        .values()
                        .map(|r| (r.labels.client.as_str(), r.labels.groups.as_str())),
                ))
            })
            .clone();
        let (clients, tags) = choices.as_ref();
        if ui.available_width() >= 730. {
            caption(ui,&format!("Clientes · {}     Grupos · {}     Na busca atual · {}     |     Um IP salvo não confirma conexão atual.",clients.len(),tags.len(),live.len()));
        } else {
            caption(
                ui,
                "Dados da última leitura. Um IP salvo não confirma conexão atual.",
            );
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            let compact = ui.available_width() < 720. || ui.ctx().screen_rect().height() < 600.;
            let advanced = |ui: &mut egui::Ui, inv: &mut Inventory| {
                if compact {
                    filter_pair(ui, &mut inv.client, &mut inv.group, clients, tags);
                } else {
                    inventory_filters(ui, inv, clients, tags);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .toggle_value(&mut inv.unassigned, "Sem cliente")
                        .changed()
                    {
                        inv.client.clear();
                    }
                    if ui
                        .toggle_value(&mut inv.current_only, "Na busca atual")
                        .changed()
                    {
                        inv.missing = false;
                    }
                    if ui
                        .toggle_value(&mut inv.missing, "Sem confirmação")
                        .changed()
                    {
                        inv.current_only = false;
                    }
                    if !inv.site.is_empty()
                        && ui.button(format!("Local · {} ×", inv.site)).clicked()
                    {
                        inv.site.clear();
                    }
                    if !compact && ui.button("Limpar filtros").clicked() {
                        inv.query.clear();
                        inv.missing = false;
                        inv.site.clear();
                        inv.client.clear();
                        inv.group.clear();
                        inv.unassigned = false;
                        inv.current_only = false;
                    }
                });
            };
            if compact {
                let count = [
                    !inv.client.is_empty(),
                    !inv.group.is_empty(),
                    !inv.site.is_empty(),
                    inv.unassigned,
                    inv.current_only,
                    inv.missing,
                ]
                .into_iter()
                .filter(|v| *v)
                .count();
                let id = ui.make_persistent_id("advanced-inventory");
                let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut inv.query)
                            .hint_text("IP, MAC, série, modelo, cliente ou apelido")
                            .margin(egui::Margin::symmetric(7, 7))
                            .desired_width((ui.available_width() - 192.).max(85.)),
                    );
                    ui.toggle_value(&mut open, format!("Filtros ({count})"));
                    if ui.button("Limpar").clicked() {
                        inv.query.clear();
                        inv.missing = false;
                        inv.site.clear();
                        inv.client.clear();
                        inv.group.clear();
                        inv.unassigned = false;
                        inv.current_only = false;
                    }
                });
                ui.data_mut(|d| d.insert_temp(id, open));
                if open {
                    advanced(ui, inv);
                }
            } else {
                advanced(ui, inv);
            }
        });
        if !inv.client.is_empty() {
            inv.unassigned = false;
        }
        let filter = Filter(
            inv.query.clone(),
            inv.client.clone(),
            inv.site.clone(),
            inv.group.clone(),
            inv.current_only,
            inv.unassigned,
            inv.missing,
        );
        if !inv.cached.as_ref().is_some_and(|(f, _)| *f == filter) {
            let keys = inv.visible(&live);
            let visible: BTreeSet<_> = keys.iter().collect();
            inv.selected.retain(|k| visible.contains(k));
            inv.reviewing = false;
            inv.cached = Some((filter, std::rc::Rc::new(keys)));
        }
        let keys = inv.cached.as_ref().unwrap().1.clone();
        let mut export = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{} de {} equipamentos",
                keys.len(),
                inv.records.len()
            ));
            export = ui
                .add_enabled(!keys.is_empty(), egui::Button::new("Exportar CSV"))
                .on_hover_text("Exportar os equipamentos filtrados")
                .clicked();
            if ui
                .add_enabled(!keys.is_empty(), egui::Button::new("Marcar filtrados"))
                .clicked()
            {
                inv.selected = keys.iter().cloned().collect();
                inv.reviewing = false;
            }
            if !inv.selected.is_empty() && ui.button("Desmarcar todos").clicked() {
                inv.reset_bulk();
            }
        });
        if export {
            let data = inv.csv(&keys, &live);
            self.export_catalog(data, keys.len());
            return;
        }
        if !inv.selected.is_empty() && inv.bulk_ui(ui, &mut self.devices) {
            return;
        }
        let mut edit = None;
        let mut locate = None;
        let width = ui.available_width();
        if keys.is_empty() {
            caption(ui, "Nenhum equipamento corresponde aos filtros.");
            return;
        }
        let compact = width < 760.;
        let sizes = catalog_fields(width);
        let mut next = None;
        let (bar, _) = ui.allocate_exact_size(egui::vec2(width, 32.), egui::Sense::hover());
        ui.painter()
            .rect_filled(bar, 4, Color32::from_rgb(229, 235, 233));
        let mut x = 40.;
        for ((order, label), w) in [
            (CatalogOrder::Address, "IP / MAC"),
            (CatalogOrder::Name, "Equipamento"),
            (CatalogOrder::Client, "Cliente"),
            (CatalogOrder::Last, "Última leitura"),
        ]
        .into_iter()
        .zip(sizes)
        {
            if w <= 0. {
                continue;
            }
            let r =
                egui::Rect::from_min_size(bar.min + egui::vec2(x, 0.), egui::vec2(w, bar.height()));
            let active = inv.sort == order;
            let resp = ui
                .interact(
                    r,
                    ui.id().with(("sort-catalog", label)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("Ordenar por {label}"));
            let title_rect = ui.painter().text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.),
                if active || resp.hovered() {
                    DARK_GREEN
                } else {
                    INK
                },
            );
            if active {
                let c = title_rect.right_center() + egui::vec2(10., 0.);
                let s = if inv.reverse { 1. } else { -1. };
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        c + egui::vec2(-4., -s * 2.5),
                        c + egui::vec2(4., -s * 2.5),
                        c + egui::vec2(0., s * 2.5),
                    ],
                    DARK_GREEN,
                    egui::Stroke::NONE,
                ));
            }
            if resp.clicked() {
                next = Some(order);
            }
            x += w;
        }
        ui.painter().text(
            bar.right_center() - egui::vec2(if compact { 54. } else { 129. }, 0.),
            egui::Align2::CENTER_CENTER,
            "Ações",
            egui::FontId::proportional(13.),
            INK,
        );
        if let Some(order) = next {
            inv.reverse = if inv.sort == order {
                !inv.reverse
            } else {
                order == CatalogOrder::Last
            };
            inv.sort = order;
            inv.cached = None;
            ui.ctx().request_repaint();
        }
        let height = ui.clip_rect().bottom() - ui.cursor().top();
        egui::ScrollArea::vertical()
            .id_salt("catalog-table")
            .auto_shrink([false, true])
            .max_height(height.max(158.))
            .show(ui, |ui| {
                let pitch = 52.;
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(width, pitch * keys.len() as f32),
                    egui::Sense::hover(),
                );
                let clip = ui.clip_rect();
                let start = ((clip.top() - rect.top()) / pitch).floor().max(0.) as usize;
                let end = (((clip.bottom() - rect.top()) / pitch).ceil().max(0.) as usize)
                    .min(keys.len());
                for index in start..end {
                    let key = &keys[index];
                    let r = &inv.records[key];
                    let l = &r.labels;
                    let bounds = egui::Rect::from_min_size(
                        rect.min + egui::vec2(0., index as f32 * pitch),
                        egui::vec2(width, pitch - 1.),
                    );
                    let mut selected = inv.selected.contains(key);
                    let hover = ui.rect_contains_pointer(bounds);
                    let fill = if selected {
                        SELECT
                    } else if hover {
                        Color32::from_rgb(242, 249, 245)
                    } else {
                        Color32::WHITE
                    };
                    ui.painter().rect_filled(bounds, 0, fill);
                    let mut line =
                        ui.new_child(egui::UiBuilder::new().id_salt(key).max_rect(bounds));
                    line.set_clip_rect(bounds.intersect(clip));
                    let check = egui::Rect::from_min_size(
                        bounds.min + egui::vec2(8., 9.),
                        egui::vec2(25., 32.),
                    );
                    if line
                        .put(check, egui::Checkbox::new(&mut selected, ""))
                        .on_hover_text("Marcar para organizar")
                        .changed()
                    {
                        if selected {
                            inv.selected.insert(key.clone());
                        } else {
                            inv.selected.remove(key);
                        }
                        inv.reviewing = false;
                    }
                    let client = if l.client.is_empty() {
                        "Sem cliente"
                    } else {
                        &l.client
                    };
                    let place = [l.site.as_str(), l.groups.as_str()]
                        .into_iter()
                        .filter(|v| !v.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let name = if l.alias.is_empty() {
                        &r.model
                    } else {
                        &l.alias
                    };
                    let current = live.get(key).copied();
                    let status = if current.is_some() {
                        "Na busca atual"
                    } else {
                        "Sem confirmação"
                    };
                    let sub = if compact {
                        format!("{client} · {status}")
                    } else if sizes[3] == 0. {
                        format!("{status} · {}", r.seen)
                    } else if l.alias.is_empty() {
                        r.kind.clone()
                    } else {
                        r.model.clone()
                    };
                    let mut pos = 40.;
                    for (w, (first, second, color)) in sizes.into_iter().zip([
                        (r.ip.as_str(), key.as_str(), DARK_GREEN),
                        (name.as_str(), sub.as_str(), INK),
                        (client, place.as_str(), INK),
                        (
                            r.seen.as_str(),
                            status,
                            if current.is_some() { DARK_GREEN } else { INK },
                        ),
                    ]) {
                        cell(&mut line, pos, w, first, second, color);
                        pos += w;
                    }
                    let mut actions = line.new_child(
                        egui::UiBuilder::new()
                            .max_rect(egui::Rect::from_min_max(
                                bounds.min + egui::vec2(pos, 0.),
                                bounds.max,
                            ))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    actions.spacing_mut().item_spacing.x = 5.;
                    actions.spacing_mut().button_padding.x = 7.;
                    if !compact {
                        if actions.button("Copiar IP").clicked() {
                            actions.ctx().copy_text(r.ip.clone());
                        }
                        if actions
                            .add_enabled(current.is_some(), egui::Button::new("Localizar"))
                            .on_disabled_hover_text("Ausente da busca atual")
                            .clicked()
                        {
                            locate = current;
                        }
                    }
                    actions.menu_button("Ações", |ui| {
                        if ui.button("Dados salvos").clicked() {
                            inv.details = Some(key.clone());
                            ui.close_menu();
                        }
                        if ui.button("Editar cadastro").clicked() {
                            edit = Some(key.clone());
                            ui.close_menu();
                        }
                        if compact {
                            if ui.button("Copiar IP").clicked() {
                                ui.ctx().copy_text(r.ip.clone());
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    current.is_some(),
                                    egui::Button::new("Localizar na busca"),
                                )
                                .clicked()
                            {
                                locate = current;
                                ui.close_menu();
                            }
                        }
                    });
                }
            });
        if let Some(key) = edit {
            inv.edit_record(&key);
        }
        if let Some(i) = locate {
            self.list.query = self.devices[i].mac.clone();
            self.list.client.clear();
            self.list.group.clear();
            self.list.reset_status();
            self.list.favorites.only = false;
            self.map_view = false;
            self.select_device(i);
            self.page = Page::Discovery;
        }
    }
}

impl Inventory {
    fn reset_bulk(&mut self) {
        self.selected.clear();
        self.bulk = Labels::default();
        self.reviewing = false;
    }
    fn apply_bulk(&mut self, devices: &mut [Device]) {
        if !self.reviewing || self.selected.is_empty() {
            return;
        }
        self.bulk.clean();
        for key in &self.selected {
            let Some(row) = self.records.get_mut(key) else {
                continue;
            };
            let l = &mut row.labels;
            if !self.bulk.client.is_empty() {
                l.client.clone_from(&self.bulk.client);
            }
            if !self.bulk.site.is_empty() {
                l.site.clone_from(&self.bulk.site);
            }
            l.groups = clean_groups(&format!("{}, {}", l.groups, self.bulk.groups));
        }
        self.reset_bulk();
        self.save();
        self.annotate(devices);
        self.client.clear();
        self.group.clear();
        self.unassigned = false;
        self.query.clear();
    }
    fn bulk_ui(&mut self, ui: &mut egui::Ui, devices: &mut [Device]) -> bool {
        let mut apply = false;
        card(ui, |ui| {
            ui.strong(format!("Organizar {} equipamento(s)", self.selected.len()));
            if self.reviewing {
                for (name, v) in [
                    ("Definir cliente", &self.bulk.client),
                    ("Definir local", &self.bulk.site),
                    ("Adicionar grupos", &self.bulk.groups),
                ] {
                    if !v.is_empty() {
                        ui.label(format!("{name} · {v}"));
                    }
                }
                egui::ScrollArea::vertical()
                    .id_salt("review_inventory")
                    .max_height(130.)
                    .show(ui, |ui| {
                        for k in &self.selected {
                            let row = &self.records[k];
                            ui.label(format!(
                                "{}   {}   {}   {}",
                                k, row.ip, row.labels.client, row.labels.alias
                            ));
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Voltar").clicked() {
                        self.reviewing = false;
                    }
                    apply = primary(ui, "Confirmar no inventário", self.reviewing);
                });
            } else {
                caption(ui,"Campos vazios preservam os valores atuais. Novos grupos serão adicionados. Alterar o filtro desmarca itens ocultos.");
                ui.horizontal_wrapped(|ui| {
                    for (hint, field) in [
                        ("Cliente", &mut self.bulk.client),
                        ("Local", &mut self.bulk.site),
                        ("Adicionar grupos", &mut self.bulk.groups),
                    ] {
                        ui.add(
                            egui::TextEdit::singleline(field)
                                .hint_text(hint)
                                .desired_width(175.)
                                .char_limit(90)
                                .margin(egui::Margin::symmetric(8, 6)),
                        );
                    }
                    let changed = !self.bulk.client.trim().is_empty()
                        || !self.bulk.site.trim().is_empty()
                        || groups(&self.bulk.groups).next().is_some();
                    if primary(ui, "Revisar", changed) {
                        self.bulk.clean();
                        self.reviewing = true;
                    }
                });
            }
        });
        if apply {
            self.apply_bulk(devices);
        }
        apply
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn table_layout_and_numeric_order() {
        use super::*;
        for w in [475., 525., 759., 760., 830., 959., 960., 1290., 1920.] {
            let cols = catalog_fields(w);
            assert!(cols[1] >= 140.);
            let used = cols.iter().sum::<f32>() + 40. + if w >= 760. { 249. } else { 107. };
            assert!((used - w).abs() < 1.);
        }
        let mut inv = Inventory::default();
        for (n, ip) in ["192.0.2.101", "192.0.2.20", "192.0.2.2"]
            .iter()
            .enumerate()
        {
            inv.records.insert(
                n.to_string(),
                Record {
                    ip: ip.to_string(),
                    ..Default::default()
                },
            );
        }
        inv.sort = CatalogOrder::Address;
        assert_eq!(inv.visible(&BTreeMap::new()), ["2", "1", "0"]);
        inv.reverse = true;
        assert_eq!(inv.visible(&BTreeMap::new()), ["0", "1", "2"]);
    }
    #[test]
    fn filter_bounds_on_resize() {
        use super::*;
        let ctx = egui::Context::default();
        navigation::style(&ctx);
        let mut inv = Inventory::default();
        inv.client = "Cliente com nome muito extenso ".repeat(4);
        inv.group = "Câmeras do estacionamento ".repeat(4);
        let clients = BTreeSet::from([inv.client.clone()]);
        let groups = BTreeSet::from([inv.group.clone()]);
        for width in [1240., 775., 771., 770., 480., 451., 358., 280., 820.] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 16., 460.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert_eq!(ui.available_width(), width);
                        let bounds = ui
                            .scope(|ui| inventory_filters(ui, &mut inv, &clients, &groups))
                            .response
                            .rect;
                        assert!(bounds.width() <= width + 1., "{width} {bounds:?}");
                        if width < 771. {
                            assert!(bounds.height() >= 62.);
                        } else {
                            assert!(bounds.height() < 50.);
                        }
                    });
                },
            );
        }
        assert_eq!(inv.client, clients.first().unwrap().as_str());
        assert_eq!(inv.group, groups.first().unwrap().as_str());
    }
    #[test]
    fn inventory_frame_timings() {
        for size in [32, 256, 1024] {
            let mut app = App::with_bridge(Bridge {
                tx: std::sync::mpsc::channel().0,
                rx: std::sync::mpsc::channel().1,
            });
            for n in 0..size {
                let mac = format!("02-00-00-00-{:02X}-{:02X}", n / 256, n % 256);
                app.inventory.records.insert(
                    mac,
                    Record {
                        labels: Labels {
                            client: format!("Cliente {}", n % 8),
                            site: format!("Local {}", n % 12),
                            groups: "Externo, Entrada".into(),
                            alias: format!("Portaria {n}"),
                        },
                        model: "VIP 1234".into(),
                        serial: format!("SN{n}"),
                        ip: format!("10.0.{}.{}", n / 256, n % 256),
                        seen: "2026-12-16 08:00".into(),
                        ..Default::default()
                    },
                );
            }
            let ctx = egui::Context::default();
            let mut style = (*ctx.style()).clone();
            style.spacing.item_spacing = egui::vec2(10., 8.);
            style.spacing.interact_size.y = 30.;
            ctx.set_style(style);
            let render = |app: &mut App, offset: f32| {
                let begin = std::time::Instant::now();
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1150., 740.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            egui::ScrollArea::vertical()
                                .vertical_scroll_offset(offset)
                                .show(ui, |ui| app.inventory_ui(ui));
                        });
                    },
                );
                let ms = begin.elapsed().as_secs_f64() * 1000.;
                assert!(out.shapes.len() < 800 && out.shapes.len() > 10);
                ms
            };
            let cold = render(&mut app, 0.);
            let snapshot = app.inventory.cached.as_ref().unwrap().1.clone();
            assert_eq!(snapshot.len(), size);
            let mut times = (0..7).map(|_| render(&mut app, 0.)).collect::<Vec<_>>();
            times.sort_by(f64::total_cmp);
            let mut scroll = (1..=7)
                .map(|i| render(&mut app, (size * i * 130 / 8) as f32))
                .collect::<Vec<_>>();
            scroll.sort_by(f64::total_cmp);
            assert!(std::rc::Rc::ptr_eq(
                &snapshot,
                &app.inventory.cached.as_ref().unwrap().1
            ));
            app.inventory.selected.insert(snapshot[0].clone());
            app.inventory.query = "SN99999".into();
            render(&mut app, 0.);
            assert!(app.inventory.selected.is_empty());
            let mut input = Vec::new();
            for q in ["V", "VI", "VIP", "VIP ", "VIP 1", "VIP 12", "VIP 123"] {
                app.inventory.query = q.into();
                input.push(render(&mut app, 0.));
            }
            input.sort_by(f64::total_cmp);
            println!("BENCH {size} cold={cold:.2} median={:.2} min={:.2} max={:.2} scroll={:.2} input={:.2}",times[3],times[0],times[6],scroll[3],input[3]);
        }
    }
    #[test]
    fn profile_inventory_and_filters() {
        let mut inv = Inventory::default();
        let mut a = [sample(1, 11)];
        let mut b = [sample(2, 11)];
        inv.set_profile(Some(("Cliente A".into(), "Pátio".into())));
        inv.observe(&mut a, None, "a");
        inv.set_profile(Some(("Cliente B".into(), "Loja".into())));
        inv.observe(&mut b, None, "b");
        inv.observe(&mut a, None, "c");
        assert_eq!(a[0].detail("client"), "Cliente A");
        let live = inv.live(&b);
        assert_eq!(inv.visible(&live).len(), 1);
        inv.missing = true;
        assert!(inv.visible(&live).is_empty());
        inv.set_profile(None);
        inv.missing = true;
        assert_eq!(inv.visible(&live), vec!["02-00-00-00-00-01"]);
        let mut list = DeviceList::default();
        use device_list::StatusFilter::*;
        a[0].info.insert("change".into(), "Novo".into());
        b[0].info.insert("inventory_issue".into(), "Revisar".into());
        let mut c = sample(3, 12);
        c.source = "Cache ARP".into();
        let devices = vec![a[0].clone(), b[0].clone(), c];
        for (mode, id) in [(Changed, 0), (Conflict, 1), (Cache, 2)] {
            list.status = mode;
            assert_eq!(list.rows(&devices), vec![id]);
        }
        list.status = Pending;
        list.query = "Loja".into();
        assert!(list.rows(&devices).is_empty());
        assert_eq!(list.pending_rows(&devices), vec![1]);
    }
    use super::*;
    fn sample(id: u8, host: u8) -> Device {
        Device {
            ip: format!("10.0.0.{host}"),
            mac: format!("02:00:00:00:00:{id:02X}"),
            model: "VIP".into(),
            source: "SDK".into(),
            web: String::new(),
            onvif: String::new(),
            outside: false,
            info: [
                ("serial".into(), format!("S{id}")),
                ("password".into(), "test-secret".into()),
            ]
            .into(),
        }
    }
    fn temp_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "ethernet-inv-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    #[test]
    fn inventory_reopens_across_networks() {
        let path = temp_path();
        let mut s = Inventory::load(path.clone());
        let mut devices = [sample(1, 10)];
        devices[0].info.insert("firmware".into(), "V1".into());
        s.observe(&mut devices, None, "first");
        let key = s.edit_key(&devices[0]).unwrap();
        s.records.get_mut(&key).unwrap().labels = Labels {
            alias: "Portaria".into(),
            client: "A".into(),
            site: "Bloco 2".into(),
            groups: "Entrada, Externo".into(),
        };
        s.save();
        assert!(s.warning.is_empty());
        let mut s = Inventory::load(path.clone());
        assert_eq!(s.alias(&key), Some("Portaria"));
        assert!(s.live(&[]).is_empty());
        let mut other = [sample(2, 10)];
        s.observe(&mut other, None, "second");
        assert_eq!(s.records.len(), 2);
        assert_eq!(other[0].detail("alias"), "");
        let mut moved = [sample(1, 44)];
        moved[0].mac = key.clone();
        s.observe(&mut moved, None, "third");
        assert_eq!(s.records[&key].ip, "10.0.0.44");
        assert_eq!(moved[0].detail("alias"), "Portaria");
        assert_eq!(moved[0].detail("firmware"), "V1");
        assert_eq!(moved[0].detail("fw_state"), "Última versão conhecida");
        let mut list = DeviceList::default();
        list.query = "pOrT".into();
        list.client = "A".into();
        list.group = "Externo".into();
        assert_eq!(list.rows(&moved), [0]);
        list.group = "Exter".into();
        assert!(list.rows(&moved).is_empty());
        s.group = "Entrada".into();
        s.client = "A".into();
        s.query = "bloco".into();
        assert_eq!(s.visible(&BTreeMap::new()), [key.clone()]);
        assert!(!fs::read_to_string(&path).unwrap().contains("test-secret"));
        let mut stale = Inventory::load(path.clone());
        s.invalidate(&moved[0]);
        stale.save();
        assert!(!stale.warning.is_empty());
        assert!(Inventory::load(path.clone()).records[&key]
            .firmware
            .is_empty());
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn ambiguous_observations_preserve_inventory() {
        let mut s = Inventory::default();
        s.observe(&mut [sample(1, 10)], None, "first");
        let mut duplicate = [sample(1, 22), sample(1, 23)];
        s.observe(&mut duplicate, None, "duplicate");
        assert!(s.live(&duplicate).is_empty());
        let mut mismatch = sample(1, 30);
        mismatch.info.insert("serial".into(), "S2".into());
        let mut stale = sample(2, 40);
        stale.source = "Cache ARP".into();
        let mut conflict = sample(3, 50);
        conflict.info.insert("conflict".into(), "true".into());
        let mut invalid = sample(4, 60);
        invalid.mac.clear();
        let mut list = [mismatch, stale, conflict, invalid];
        s.observe(&mut list, None, "bad");
        assert!(s.live(&list).is_empty());
        assert_eq!(s.records.len(), 1);
        assert_eq!(s.records.values().next().unwrap().seen, "first");
    }
    #[test]
    fn local_bulk_and_export() {
        let mut s = Inventory::default();
        let mut devices = [sample(1, 20), sample(2, 21), sample(3, 22)];
        s.observe(&mut devices, None, "today");
        let keys = s.visible(&s.live(&devices));
        s.selected = keys[..2].iter().cloned().collect();
        s.bulk.client = "A".into();
        s.bulk.groups = "Portaria, Externo; PORTARIA".into();
        s.apply_bulk(&mut devices);
        assert!(devices[0].detail("client").is_empty());
        s.reviewing = true;
        s.apply_bulk(&mut devices);
        assert_eq!(devices[0].detail("groups"), "Portaria, Externo");
        assert!(devices[2].detail("client").is_empty());
        s.client = "A".into();
        s.group = "Portaria".into();
        s.records.get_mut(&keys[0]).unwrap().labels.alias = "=A;B".into();
        let csv = s.csv(&s.visible(&BTreeMap::new()), &BTreeMap::new());
        assert_eq!(csv.lines().count(), 3);
        assert!(
            csv.contains("'=A;B")
                && csv.contains("Sem confirmação")
                && !csv.contains("test-secret")
        );
    }
    #[test]
    fn damaged_file_is_preserved() {
        let path = temp_path();
        fs::write(&path, "{").unwrap();
        let mut s = Inventory::load(path.clone());
        s.observe(&mut [sample(1, 10)], None, "today");
        assert!(!s.warning.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{");
        fs::remove_file(path).unwrap();
    }
}
