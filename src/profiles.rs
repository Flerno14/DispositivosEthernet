use super::*;
use device_list::StatusFilter;
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Default, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
struct Profile {
    client: String,
    site: String,
    adapter: String,
    custom: bool,
    include_local: bool,
    more_ranges: Vec<range_plan::Row>,
    start: String,
    end: String,
    query: String,
    filter_client: String,
    group: String,
    status: StatusFilter,
    sort: SortBy,
    descending: bool,
    favorites: bool,
    map: bool,
}
impl Profile {
    fn label(&self) -> String {
        if self.site.is_empty() {
            self.client.clone()
        } else {
            format!("{} · {}", self.client, self.site)
        }
    }
}
type Catalog = BTreeMap<u64, Profile>;
#[derive(Default)]
pub(super) struct Profiles {
    root: Option<PathBuf>,
    items: Catalog,
    active: Option<u64>,
    client: String,
    site: String,
    warning: String,
    remove: bool,
}
impl Profiles {
    pub(super) fn video_path(&self) -> Option<PathBuf> {
        self.root.as_ref().map(|r| {
            r.join(match self.active {
                Some(id) => format!("video-{id}.json"),
                None => "video.json".into(),
            })
        })
    }
    pub(super) fn open() -> Self {
        let root =
            std::env::var_os("LOCALAPPDATA").map(|r| PathBuf::from(r).join("DispositivosEthernet"));
        let mut s = Self {
            root,
            ..Default::default()
        };
        if let Some(root) = &s.root {
            match fs::read(root.join("perfis.json"))
                .and_then(|b| serde_json::from_slice(&b).map_err(Into::into))
            {
                Ok(items) => s.items = items,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    s.warning = "Não foi possível abrir os perfis. Arquivo preservado.".into()
                }
            }
        } else {
            s.warning = "Pasta local indisponível.".into();
        }
        s
    }
    fn current(&self) -> Option<&Profile> {
        self.items.get(&self.active?)
    }
    pub(super) fn label(&self) -> String {
        self.current()
            .map(Profile::label)
            .unwrap_or_else(|| "Geral".into())
    }
    pub(super) fn preferred(&self) -> &str {
        self.current().map_or("", |p| &p.adapter)
    }
    fn history(&self) -> activity::Activity {
        activity::Activity::from_path(self.root.as_ref().map(|r| match self.active {
            Some(id) => r.join(format!("historico-{id}.json")),
            None => r.join("historico.json"),
        }))
    }
    fn store(&mut self, id: u64, profile: Option<Profile>) -> bool {
        let Some(root) = &self.root else { return false };
        let mut stale = false;
        match storage::update(&root.join("perfis.json"), |items: &mut Catalog| {
            if self.items.get(&id) != items.get(&id)
                || profile.as_ref().is_some_and(|p| {
                    items.iter().any(|(k, v)| {
                        *k != id
                            && v.client.to_lowercase() == p.client.to_lowercase()
                            && v.site.to_lowercase() == p.site.to_lowercase()
                    })
                })
            {
                stale = true;
                return;
            }
            if let Some(p) = profile {
                items.insert(id, p);
            } else {
                items.remove(&id);
            }
        }) {
            Ok(items) if !stale => {
                self.items = items;
                self.warning.clear();
                true
            }
            Ok(_) => {
                self.warning="Perfil duplicado ou modificado em outra janela. Reabra o aplicativo para atualizar.".into();
                false
            }
            Err(_) => {
                self.warning = "Não foi possível salvar os perfis. Confira o arquivo local.".into();
                false
            }
        }
    }
}
#[cfg(test)]
#[test]
fn old_profile_uses_one_interval_without_local() {
    let p: Profile = serde_json::from_value(
        json!({"custom":true,"start":"192.0.2.1","end":"192.0.2.20","client":"Teste"}),
    )
    .unwrap();
    assert!(p.custom && !p.include_local && p.more_ranges.is_empty());
}
#[test]
fn switch_clients_without_scan() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut a = App::with_bridge(Bridge {
        tx,
        rx: std::sync::mpsc::channel().1,
    });
    let root = std::env::temp_dir().join(format!(
        "clients-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    a.profiles.root = Some(root.clone());
    a.links = ["eth", "wifi"]
        .map(|id| Link {
            id: id.into(),
            ip: "10.0.0.8".into(),
            up: true,
            ..Default::default()
        })
        .to_vec();
    a.custom_range = true;
    a.range_start = "10.0.0.1".into();
    a.range_end = "10.0.0.99".into();
    a.include_local = true;
    let mut row = range_plan::Row::default();
    row.start = "10.1.0.1".into();
    row.end = "10.1.0.60".into();
    a.more_ranges.push(row);
    a.profiles.client = "A".into();
    a.profiles.site = "Pátio".into();
    a.list.query = "VIP".into();
    a.list.status = StatusFilter::Conflict;
    a.map_view = true;
    a.password = "test-only".into();
    a.save_profile();
    let first = a.profiles.active.unwrap();
    a.activity.record("scan", "10.0.0.9".into(), "a");
    a.profiles.client = "B".into();
    a.link = 1;
    a.list.status = StatusFilter::All;
    a.list.query.clear();
    a.custom_range = false;
    a.map_view = false;
    a.save_profile();
    let second = a.profiles.active.unwrap();
    assert_ne!(first, second);
    assert!(!a.include_local && a.more_ranges.is_empty());
    a.activity.record("scan", "10.0.0.9".into(), "b");
    let saved = fs::read_to_string(root.join("perfis.json")).unwrap();
    assert!(!saved.contains("test-only") && !saved.contains("password"));
    a.profiles.items = serde_json::from_str(&saved).unwrap();
    a.scanned = true;
    a.password = "sample".into();
    a.activate_profile(Some(first));
    assert!(a.custom_range && a.map_view && a.password.is_empty() && !a.scanned);
    assert_eq!(a.range_end, "10.0.0.99");
    assert!(a.include_local && a.more_ranges.len() == 1);
    assert_eq!(a.more_ranges[0].end, "10.1.0.60");
    assert_eq!(a.list.query, "VIP");
    assert_eq!(a.link, 0);
    assert!(a.list.status == StatusFilter::Conflict);
    a.verification = Some(json!({}));
    a.activate_profile(Some(second));
    assert_eq!(a.profiles.active, Some(first));
    a.verification = None;
    a.links.pop();
    a.activate_profile(Some(second));
    assert!(!a.connection().usable());
    assert!(rx.try_recv().is_err());
    for (id, res) in [(first, "a"), (second, "b")] {
        let file = root.join(format!("historico-{id}.json"));
        let rows: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["result"], res);
        fs::remove_file(file.with_extension("lock")).unwrap();
        fs::remove_file(file).unwrap();
    }
    fs::remove_file(root.join("perfis.json")).unwrap();
    fs::remove_file(root.join("perfis.lock")).unwrap();
    fs::remove_dir(root).unwrap();
}
impl App {
    fn can_switch(&self) -> bool {
        self.busy.is_empty()
            && !self.confirm
            && self.verification.is_none()
            && self.preview.is_none()
            && self.mosaic.is_none()
            && self.details.is_none()
            && !self.batch.locked()
    }
    fn activate_profile(&mut self, id: Option<u64>) {
        if !self.can_switch() || id.is_some_and(|k| !self.profiles.items.contains_key(&k)) {
            return;
        }
        self.clear_link();
        self.review = Default::default();
        self.profiles.active = id;
        self.profiles.remove = false;
        let p = self.profiles.current().cloned().unwrap_or_default();
        self.profiles.client = p.client.clone();
        self.profiles.site = p.site.clone();
        self.activity = self.profiles.history();
        self.inventory.set_profile(id.map(|_| (p.client, p.site)));
        if id.is_some() {
            self.link = self
                .links
                .iter()
                .position(|l| l.id == p.adapter)
                .unwrap_or(usize::MAX);
        } else if self.link >= self.links.len() {
            self.link = 0;
        }
        self.custom_range = p.custom;
        self.include_local = p.include_local;
        self.more_ranges = p.more_ranges;
        for r in &mut self.more_ranges {
            r.restore();
        }
        self.range_start = p.start;
        self.range_end = p.end;
        self.range_end_edited =
            !self.range_end.is_empty() && self.range_end != suggested_end(&self.range_start);
        self.list.query = p.query;
        self.list.group = p.group;
        self.list.client = p.filter_client;
        self.list.status = p.status;
        self.list.sort = p.sort;
        self.list.descending = p.descending;
        self.list.favorites.only = p.favorites;
        self.map_view = p.map;
        self.error = false;
        self.status = format!(
            "{} · Confira a interface e clique em Buscar dispositivos.",
            self.profiles.label()
        );
    }
    fn save_profile(&mut self) {
        if !self.can_switch() {
            return;
        }
        let client = self.profiles.client.trim().to_owned();
        let site = self.profiles.site.trim().to_owned();
        let adapter = self.connection().id;
        if client.is_empty() || adapter.is_empty() || self.ranges().is_err() {
            self.profiles.warning =
                "Informe cliente, interface e faixas válidas para salvar.".into();
            return;
        }
        let profile = Profile {
            client,
            site,
            adapter,
            custom: self.custom_range,
            include_local: self.custom_range && self.include_local,
            more_ranges: if self.custom_range {
                self.more_ranges.clone()
            } else {
                vec![]
            },
            start: self.range_start.trim().into(),
            end: self.range_end.trim().into(),
            query: self.list.query.clone(),
            group: self.list.group.clone(),
            filter_client: self.list.client.clone(),
            status: self.list.status,
            sort: self.list.sort,
            descending: self.list.descending,
            favorites: self.list.favorites.only,
            map: self.map_view,
        };
        let key = self
            .profiles
            .items
            .iter()
            .find(|(_, p)| {
                p.client.to_lowercase() == profile.client.to_lowercase()
                    && p.site.to_lowercase() == profile.site.to_lowercase()
            })
            .map(|(k, _)| *k);
        if key.is_some() && key != self.profiles.active {
            self.profiles.warning =
                "Já existe um perfil para esse cliente e local. Selecione-o para atualizar.".into();
            return;
        }
        let id = key.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64
        });
        if self.profiles.store(id, Some(profile)) {
            if self.profiles.active != Some(id) {
                self.activate_profile(Some(id));
            }
            self.status = "Perfil salvo neste computador.".into();
        }
    }
    pub(super) fn profiles_ui(&mut self, ui: &mut egui::Ui) {
        let enabled = self.can_switch();
        if !self.profiles.warning.is_empty() {
            ui.colored_label(Color32::DARK_RED, &self.profiles.warning);
        }
        ui.add_enabled_ui(enabled,|ui|{
            caption(ui,"Perfil de busca");
            let mut selected=self.profiles.active;
            egui::ComboBox::from_id_salt("customer_profile").width(ui.available_width()).truncate().selected_text(self.profiles.label()).show_ui(ui,|ui|{
                ui.selectable_value(&mut selected,None,"Geral");
                let mut rows=self.profiles.items.iter().collect::<Vec<_>>();
                rows.sort_by_cached_key(|(_,p)|p.label().to_lowercase());
                for (k,p) in rows{ui.selectable_value(&mut selected,Some(*k),p.label());}
            });
            if selected!=self.profiles.active{self.activate_profile(selected);}
            ui.collapsing("Gerenciar perfis",|ui|{
                ui.add(egui::TextEdit::singleline(&mut self.profiles.client).hint_text("Cliente").char_limit(80));
                ui.add(egui::TextEdit::singleline(&mut self.profiles.site).hint_text("Local (opcional)").char_limit(80));
                caption(ui,"Salva interface, modo local, faixas e filtros atuais. Novos cadastros recebem cliente e local. Trocar de perfil limpa a busca e separa o histórico.");
                let update=self.profiles.current().is_some_and(|p|p.client.to_lowercase()==self.profiles.client.trim().to_lowercase()&&p.site.to_lowercase()==self.profiles.site.trim().to_lowercase());
                if primary(ui,if update{"Atualizar perfil"}else{"Criar e selecionar"},enabled){self.save_profile();}
                if let Some(id)=self.profiles.active{
                    if self.profiles.remove{
                        caption(ui,"Remover o perfil? Os cadastros permanecem. O histórico ficará arquivado no disco e fora do menu.");
                        if ui.button("Confirmar remoção").clicked()&&self.profiles.store(id,None){self.activate_profile(None);}
                        if ui.button("Cancelar").clicked(){self.profiles.remove=false;}
                    }else if ui.button("Remover perfil").clicked(){self.profiles.remove=true;}
                }
            });
        });
        if !enabled && self.verification.is_some() {
            caption(
                ui,
                "Conclua ou descarte a confirmação de rede antes de trocar de perfil.",
            );
        }
    }
}
