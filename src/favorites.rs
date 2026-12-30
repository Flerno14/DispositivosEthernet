use super::*;
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Clone, PartialEq, Deserialize, serde::Serialize)]
struct Saved {
    ip: String,
    model: String,
}
#[derive(Default)]
pub(super) struct Favorites {
    entries: BTreeMap<String, Saved>,
    original: BTreeMap<String, Saved>,
    path: Option<PathBuf>,
    pub(super) only: bool,
    warning: String,
}

fn key(d: &Device) -> Option<String> {
    normalized_mac(&d.mac)
}

pub(super) fn normalized_mac(value: &str) -> Option<String> {
    let mac = value
        .trim()
        .replace([':', '-', '.'], "")
        .to_ascii_uppercase();
    if mac.len() != 12
        || !mac.bytes().all(|b| b.is_ascii_hexdigit())
        || mac == "000000000000"
        || u8::from_str_radix(&mac[..2], 16).ok()? & 1 != 0
    {
        return None;
    }
    Some(
        (0..12)
            .step_by(2)
            .map(|i| &mac[i..i + 2])
            .collect::<Vec<_>>()
            .join("-"),
    )
}

impl Favorites {
    pub(super) fn saved(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.entries
            .iter()
            .map(|(k, v)| (k.as_str(), v.ip.as_str(), v.model.as_str()))
    }
    pub(super) fn open() -> Self {
        Self::load(std::env::var_os("LOCALAPPDATA").map(|p| {
            PathBuf::from(p)
                .join("DispositivosEthernet")
                .join("favoritos.json")
        }))
    }
    fn load(path: Option<PathBuf>) -> Self {
        let mut state = Self {
            path,
            ..Default::default()
        };
        if let Some(p) = &state.path {
            match fs::read(p).and_then(|data| serde_json::from_slice(&data).map_err(Into::into)) {
                Ok(items) => {
                    state.entries = items;
                    state.original = state.entries.clone();
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    state.path = None;
                    state.warning =
                        "Não foi possível abrir os favoritos. Alterações apenas nesta sessão."
                            .into();
                }
            }
        } else {
            state.warning = "Pasta local indisponível. Favoritos apenas nesta sessão.".into();
        }
        state
    }
    fn save(&mut self) {
        if self.entries.is_empty() {
            self.only = false;
        }
        let Some(path) = &self.path else {
            return;
        };
        let mut stale = false;
        let result = storage::update(path, |disk: &mut BTreeMap<String, Saved>| {
            for key in self.original.keys() {
                if !self.entries.contains_key(key) {
                    disk.remove(key);
                }
            }
            for (key, val) in &self.entries {
                let before = self.original.get(key);
                if before == Some(val) {
                    continue;
                }
                if disk.get(key) == before {
                    disk.insert(key.clone(), val.clone());
                } else if disk.get(key) != Some(val) {
                    stale = true;
                }
            }
        });
        match result {
            Ok(items) => {
                self.entries = items;
                self.original = self.entries.clone();
                if self.entries.is_empty() {
                    self.only = false;
                }
                self.warning = if stale {
                    "Favoritos alterados em outra janela. Mantida a alteração já salva.".into()
                } else {
                    String::new()
                };
            }
            Err(_) => {
                self.warning =
                    "Falha ao salvar favoritos no disco. As alterações estão na memória.".into()
            }
        }
    }
    pub(super) fn contains(&self, d: &Device) -> bool {
        !self.entries.is_empty() && key(d).is_some_and(|k| self.entries.contains_key(&k))
    }
    fn toggle(&mut self, d: &Device) {
        let Some(k) = key(d) else {
            return;
        };
        if self.entries.remove(&k).is_none() {
            self.entries.insert(
                k,
                Saved {
                    ip: d.ip.clone(),
                    model: d.model.clone(),
                },
            );
        }
        self.save();
    }
    pub(super) fn refresh(&mut self, devices: &[Device]) {
        if self.entries.is_empty() {
            return;
        }
        let mut dirty = false;
        for d in devices {
            if d.conflict()
                || !d.detail("inventory_issue").is_empty()
                || matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP")
                || d.detail("mac_origins") == "Cache ARP"
            {
                continue;
            }
            let Some(k) = key(d) else {
                continue;
            };
            if let Some(item) = self.entries.get_mut(&k) {
                if item.ip != d.ip {
                    item.ip.clone_from(&d.ip);
                    dirty = true;
                }
                if !d.model.is_empty() && item.model != d.model {
                    item.model.clone_from(&d.model);
                    dirty = true;
                }
            }
        }
        if dirty {
            self.save();
        }
    }
    pub(super) fn button(&mut self, ui: &mut egui::Ui, d: &Device) {
        let valid = key(d).is_some();
        let active = self.contains(d);
        let label = if !valid {
            "MAC indisponível. Consulte a ficha para identificar o dispositivo."
        } else if active {
            "Remover dos favoritos"
        } else {
            "Adicionar aos favoritos"
        };
        let resp = ui
            .add_enabled(
                valid,
                egui::Button::new("")
                    .min_size(egui::vec2(29., 30.))
                    .frame(false),
            )
            .on_disabled_hover_text(label)
            .on_hover_text(label);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, valid, label));
        let center = resp.rect.center();
        let color = if !valid {
            BORDER
        } else if active || resp.hovered() {
            Color32::from_rgb(204, 135, 0)
        } else {
            SLATE
        };
        let points: Vec<_> = (0..10)
            .map(|i| {
                let a = std::f32::consts::PI * (i as f32 / 5. - 0.5);
                center + egui::vec2(a.cos(), a.sin()) * if i % 2 == 0 { 10. } else { 4.9 }
            })
            .collect();
        if active {
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(center, color);
            for p in &points {
                mesh.colored_vertex(*p, color);
            }
            for n in 0..10 {
                mesh.add_triangle(0, n + 1, (n + 1) % 10 + 1);
            }
            ui.painter().add(mesh);
        }
        ui.painter()
            .add(egui::Shape::closed_line(points, (1.5, color)));
        if resp.clicked() {
            self.toggle(d);
        }
    }
    pub(super) fn filter(&mut self, ui: &mut egui::Ui) {
        ui.toggle_value(&mut self.only, "Favoritos")
            .on_hover_text("Mostrar apenas os dispositivos favoritos");
        if !self.warning.is_empty() {
            ui.colored_label(Color32::DARK_RED, &self.warning);
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn regression551_favorites() {
        let path = std::env::temp_dir().join(format!(
            "regression551-fav-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut a = Favorites::load(Some(path.clone()));
        let mut b = Favorites::load(Some(path.clone()));
        a.toggle(&device("10.0.0.11", "02-AA-BB-CC-DD-01"));
        b.toggle(&device("10.0.0.12", "02-AA-BB-CC-DD-02"));
        let d = device("10.0.0.11", "02-AA-BB-CC-DD-01");
        assert_eq!(b.entries.len(), 2);
        a.toggle(&d);
        b.refresh(&[device("10.0.0.13", "02-AA-BB-CC-DD-01")]);
        let c = Favorites::load(Some(path.clone()));
        fs::remove_file(path).unwrap();
        assert_eq!(c.entries.len(), 1);
        assert!(!c.contains(&d));
    }
    use super::*;
    fn device(ip: &str, mac: &str) -> Device {
        Device {
            ip: ip.into(),
            mac: mac.into(),
            model: "VIP".into(),
            source: "SDK".into(),
            outside: false,
            web: "http://example.invalid".into(),
            onvif: String::new(),
            info: Default::default(),
        }
    }
    #[test]
    fn stale_addresses_never_move_saved_ip() {
        let mac = "02-AA-BB-CC-DD-01";
        let mut f = Favorites::default();
        f.toggle(&device("10.0.0.108", mac));
        let mut a = device("192.168.1.108", mac);
        let mut b = device("192.168.243.108", mac);
        a.source = "Cache ARP".into();
        b.source = "Cache ARP".into();
        f.refresh(&[a, b]);
        assert_eq!(f.entries[mac].ip, "10.0.0.108");
        let mut weak = device("192.168.1.108", mac);
        weak.source = "ONVIF".into();
        weak.info.insert("mac_origins".into(), "Cache ARP".into());
        f.refresh(&[weak]);
        assert_eq!(f.entries[mac].ip, "10.0.0.108");
        f.refresh(&[device("192.168.1.108", mac)]);
        assert_eq!(f.entries[mac].ip, "192.168.1.108");
    }
    #[test]
    fn local_and_range_share_favorite_identity() {
        let mut fav = Favorites::default();
        let mut local = device("192.0.2.10", "");
        local.source = "DHDiscover".into();
        fav.toggle(&local);
        assert!(fav.entries.is_empty());
        local.mac = "02-AB-CD-12-34-56".into();
        local.info.insert(
            "origins".into(),
            "SDK Intelbras/Dahua + DHDiscover + Cache ARP".into(),
        );
        local.info.insert(
            "mac_origins".into(),
            "SDK Intelbras/Dahua + Cache ARP".into(),
        );
        fav.toggle(&local);
        for mac in ["02abcd123456", "02:ab:cd:12:34:56", "02ab.cd12.3456"] {
            assert!(fav.contains(&device("192.0.2.23", mac)));
        }
        assert!(!fav.contains(&device("192.0.2.10", "02-AB-CD-12-34-57")));
        assert!(local.detail("origins").contains("DHDiscover"));
        assert!(!local.detail("mac_origins").contains("DHDiscover"));
    }
    #[test]
    fn favorite_reopens_and_follows_mac() {
        let path = std::env::temp_dir().join(format!(
            "fav-test-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let first = device("10.0.0.11", "02-AA-BB-CC-DD-01");
        let mut fav = Favorites::load(Some(path.clone()));
        fav.toggle(&first);
        let moved = device("10.0.0.42", "02:aa:bb:cc:dd:01");
        let replacement = device("10.0.0.11", "02-AA-BB-CC-DD-02");
        let mut list = DeviceList {
            favorites: Favorites::load(Some(path.clone())),
            ..Default::default()
        };
        list.favorites.only = true;
        let devices = [replacement, moved];
        list.favorites.refresh(&devices);
        assert_eq!(list.rows(&devices), [1]);
        list.query = "10.0.0.11".into();
        assert!(list.rows(&devices).is_empty());
        let mut reopened = Favorites::load(Some(path.clone()));
        assert_eq!(reopened.entries["02-AA-BB-CC-DD-01"].ip, "10.0.0.42");
        assert!(!fs::read_to_string(&path)
            .unwrap()
            .contains("example.invalid"));
        reopened.toggle(&devices[1]);
        assert!(Favorites::load(Some(path.clone())).entries.is_empty());
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn no_ambiguous_favorite_updates() {
        let mut fav = Favorites::default();
        for mac in ["", "00-00-00-00-00-00", "ff:ff:ff:ff:ff:ff", "bad"] {
            fav.toggle(&device("10.0.0.1", mac));
        }
        assert!(fav.entries.is_empty());
        let mac = "02-01-02-03-04-05";
        fav.toggle(&device("10.0.0.11", mac));
        let mut other = device("10.0.0.15", mac);
        other.info.insert("conflict".into(), "true".into());
        let mut stale = device("10.0.0.16", mac);
        stale.source = "Cache ARP".into();
        fav.refresh(&[other, stale]);
        assert_eq!(fav.entries[mac].ip, "10.0.0.11");
    }
}
impl App {
    pub(super) fn saved_devices(&mut self, ui: &mut egui::Ui) {
        let fav = &mut self.list.favorites;
        if fav.entries.is_empty() {
            return;
        }
        let mut remove = None;
        let mut select = None;
        egui::CollapsingHeader::new(format!("Favoritos salvos ({})", fav.entries.len()))
            .id_salt(("saved", self.scanned))
            .default_open(!self.scanned)
            .show(ui, |ui| {
                caption(
                    ui,
                    "O IP salvo só muda quando a busca confirma a identidade do equipamento.",
                );
                for (mac, item) in &fav.entries {
                    let matches = self
                        .devices
                        .iter()
                        .filter(|d| key(d).as_ref() == Some(mac))
                        .collect::<Vec<_>>();
                    let current = self.devices.iter().position(|d| {
                        key(d).as_ref() == Some(mac)
                            && !matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP")
                            && d.detail("mac_origins") != "Cache ARP"
                            && d.detail("inventory_issue").is_empty()
                            && !d.conflict()
                    });
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if self.scanned && current.is_none() {
                            caption(ui, "Último IP salvo");
                        }
                        ui.strong(&item.ip);
                        if let Some(alias) = self.inventory.alias(mac) {
                            ui.strong(alias);
                        }
                        ui.label(&item.model);
                        ui.monospace(mac);
                        if ui
                            .button(if current.is_none() {
                                "Copiar IP salvo"
                            } else {
                                "Copiar IP"
                            })
                            .clicked()
                        {
                            ui.ctx().copy_text(item.ip.clone());
                        }
                        if let Some(i) = current {
                            if ui.button("Localizar").clicked() {
                                select = Some(i);
                            }
                        } else if let Some(d) = matches.first() {
                            if !d.detail("arp_candidates").is_empty() {
                                ui.colored_label(
                                    Color32::DARK_RED,
                                    format!(
                                        "IP não confirmado · Cache ARP ({})",
                                        d.detail("arp_candidates")
                                    ),
                                );
                            } else if matches.len() == 1 && !d.blocked() {
                                caption(
                                    ui,
                                    &format!("IP não confirmado · {} ({})", d.ip, d.source),
                                );
                            } else {
                                caption(ui, "Identidade não confirmada");
                            }
                        } else if self.scanned {
                            caption(ui, "Fora dos resultados");
                        }
                        if ui.button("Remover").clicked() {
                            remove = Some(mac.clone());
                        }
                    });
                }
            });
        if let Some(k) = remove {
            fav.entries.remove(&k);
            fav.save();
        }
        if let Some(i) = select {
            self.list.client.clear();
            self.list.group.clear();
            self.list.reset_status();
            self.list.query = self.devices[i].mac.clone();
            self.map_view = false;
            if self.chosen != Some(i) {
                self.select_device(i);
            }
        }
    }
}
