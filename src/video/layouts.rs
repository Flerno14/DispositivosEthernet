use super::*;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Camera {
    mac: String,
    serial: String,
    rtsp: bool,
    port: u16,
    channel: u16,
    profile: u8,
}
type Layout = Vec<Option<Camera>>;
type Saved = BTreeMap<String, Layout>;

impl Camera {
    fn capture(p: &Preview) -> Result<Self, &'static str> {
        if p.rtsp && p.custom {
            return Err("Use um perfil padrão. Caminhos RTSP personalizados não são salvos.");
        }
        let mac = favorites::normalized_mac(&p.device.mac).ok_or("Falta um MAC válido.")?;
        Ok(Self {
            mac,
            serial: p.device.detail("serial").trim().into(),
            rtsp: p.rtsp,
            port: p.port,
            channel: p.channel,
            profile: p.profile,
        })
    }
    fn resolve(&self, devices: &[Device]) -> Result<Preview, &'static str> {
        if self.port == 0
            || !(1..=256).contains(&self.channel)
            || self.profile > if self.rtsp { 1 } else { 2 }
            || favorites::normalized_mac(&self.mac).as_ref() != Some(&self.mac)
        {
            return Err("Configuração inválida.");
        }
        let mut matches = devices
            .iter()
            .filter(|d| favorites::normalized_mac(&d.mac).as_ref() == Some(&self.mac));
        let d = matches.next().ok_or("MAC ausente na busca atual.")?;
        if matches.next().is_some()
            || !mosaic::eligible(d)
            || devices.iter().filter(|x| x.ip == d.ip).count() != 1
        {
            return Err("Identidade ambígua ou câmera indisponível.");
        }
        if !self.serial.is_empty() && !self.serial.eq_ignore_ascii_case(d.detail("serial").trim()) {
            return Err("Número de série não confirmado.");
        }
        let mut p = Preview::new(d.clone());
        p.small = true;
        p.waiting = true;
        p.rtsp = self.rtsp;
        p.port = self.port;
        p.channel = self.channel;
        p.profile = self.profile;
        p.notice = "Identidade conferida. Informe o acesso para iniciar.".into();
        Ok(p)
    }
}
#[derive(Default)]
pub(super) struct Library {
    pub open: bool,
    name: String,
    saved: Saved,
    remove: Option<String>,
    pub note: String,
    invalid: bool,
}
impl Library {
    pub fn show(&mut self, path: Option<&Path>) {
        self.open = true;
        self.remove = None;
        self.note.clear();
        let result = path.and_then(|p| match std::fs::read(p) {
            Ok(v) => serde_json::from_slice(&v).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Saved::new()),
            _ => None,
        });
        let result = result.filter(|s| s.values().all(|v| mosaic::side(v.len()).is_some()));
        self.invalid = result.is_none();
        self.saved = result.unwrap_or_default();
        if self.invalid {
            self.note = "Não foi possível ler os mosaicos deste perfil. Arquivo preservado.".into();
        }
    }
    fn save(&mut self, path: &Path, tiles: &[Option<Preview>]) -> Result<(), String> {
        let name = self.name.trim().to_owned();
        if name.is_empty() || name.chars().count() > 40 || name.contains("://") {
            return Err("Escolha um nome de até 40 caracteres.".into());
        }
        if mosaic::side(tiles.len()).is_none() {
            return Err("Tamanho inválido.".into());
        }
        let mut layout: Layout = vec![None; tiles.len()];
        let mut seen = std::collections::HashSet::new();
        for (i, tile) in tiles.iter().enumerate() {
            if let Some(p) = tile {
                let c = Camera::capture(p).map_err(|e| format!("Quadro {} · {e}", i + 1))?;
                if !seen.insert(c.mac.clone()) {
                    return Err("MAC repetido no mosaico.".into());
                }
                layout[i] = Some(c);
            }
        }
        if seen.is_empty() {
            return Err("Adicione uma câmera antes de salvar.".into());
        }
        let mut duplicate = false;
        self.saved = storage::update(path, |entries: &mut Saved| {
            if entries
                .keys()
                .any(|n| n.to_lowercase() == name.to_lowercase())
            {
                duplicate = true;
            } else {
                entries.insert(name, layout);
            }
        })
        .map_err(|_| "Não foi possível salvar o mosaico.")?;
        if duplicate {
            return Err("Nome em uso. Escolha outro nome.".into());
        }
        self.name.clear();
        Ok(())
    }
    pub fn panel(
        &mut self,
        ui: &mut egui::Ui,
        path: Option<&Path>,
        tiles: &mut Vec<Option<Preview>>,
        devices: &[Device],
    ) {
        ui.horizontal(|ui| {
            ui.heading("Mosaicos salvos");
            if ui.button("Voltar").clicked() {
                self.open = false;
            }
        });
        let Some(path) = path.filter(|_| !self.invalid) else {
            ui.label(&self.note);
            return;
        };
        caption(ui,"Salva posições e perfis de vídeo sem dados de acesso. Ao abrir, confira cada câmera e inicie o vídeo.");
        let busy = tiles.iter().any(Option::is_some);
        if busy {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .char_limit(40)
                        .hint_text("Nome do mosaico")
                        .desired_width(220.),
                );
                if primary(ui, "Salvar mosaico", !self.name.trim().is_empty()) {
                    self.note = self
                        .save(path, tiles)
                        .err()
                        .unwrap_or_else(|| "Mosaico salvo.".into());
                }
            });
            caption(ui, "Use Parar todas antes de abrir outro mosaico.");
        }
        if !self.note.is_empty() {
            ui.label(&self.note);
        }
        if self.saved.is_empty() {
            caption(ui, "Nenhum mosaico salvo neste perfil.");
        }
        let mut delete = None;
        for (name, layout) in &self.saved {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                let Some(n) = mosaic::side(layout.len()) else {
                    ui.label("Tamanho inválido.");
                    return;
                };
                caption(
                    ui,
                    &format!(
                        "{n}×{n} · {} de {}",
                        layout.iter().flatten().count(),
                        layout.len()
                    ),
                );
                if ui.add_enabled(!busy, egui::Button::new("Abrir")).clicked() {
                    tiles.resize_with(layout.len(), || None);
                    let mut issues = Vec::new();
                    let mut seen = std::collections::HashSet::new();
                    for (i, slot) in layout.iter().enumerate() {
                        if let Some(cam) = slot {
                            match cam.resolve(devices) {
                                Ok(p) if seen.insert(&cam.mac) => tiles[i] = Some(p),
                                Ok(_) => issues.push(format!("Quadro {} · MAC repetido.", i + 1)),
                                Err(e) => issues.push(format!("Quadro {} · {e}", i + 1)),
                            }
                        }
                    }
                    self.note = issues.join(" ");
                    self.open = !self.note.is_empty();
                }
                if self.remove.as_ref() == Some(name) {
                    if ui.button("Confirmar exclusão").clicked() {
                        delete = Some(name.clone());
                    }
                    if ui.button("Cancelar").clicked() {
                        self.remove = None;
                    }
                } else if ui.button("Excluir").clicked() {
                    self.remove = Some(name.clone());
                }
            });
        }
        if let Some(name) = delete {
            self.remove = None;
            match storage::update(path, |s: &mut Saved| {
                s.remove(&name);
            }) {
                Ok(s) => {
                    self.saved = s;
                    self.note = "Mosaico excluído.".into();
                }
                Err(_) => self.note = "Não foi possível excluir.".into(),
            }
        }
    }
}
#[test]
fn follow_identity_without_secrets() {
    let mut d:Device=serde_json::from_value(json!({"ip":"192.0.2.3","mac":"02-00-00-00-00-01","source":"SDK","info":{"serial":"S1","videoInputs":"1"},"onvif":"","web":"http://192.0.2.3","outside":false,"model":"X"})).unwrap();
    let mut p = Preview::new(d.clone());
    p.user = "demo-user".into();
    p.password = "secret-test".into();
    p.path = "/private".into();
    p.rtsp = true;
    p.channel = 3;
    let mut lib = Library::default();
    lib.name = "Sala".into();
    let root = std::env::temp_dir().join(format!("layout-test-{}", std::process::id()));
    let path = root.join("test.json");
    let mut tiles = vec![None, Some(p), None, None];
    lib.save(&path, &tiles).unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    for s in [
        "192.0.2.3",
        "demo-user",
        "secret-test",
        "private",
        "password",
    ] {
        assert!(!raw.contains(s));
    }
    lib.show(Some(&path));
    for n in [9, 16] {
        tiles.resize_with(n, || None);
        let pos = tiles.iter().position(Option::is_some).unwrap();
        tiles.swap(pos, n - 1);
        lib.name = n.to_string();
        lib.save(&path, &tiles).unwrap();
        lib.show(Some(&path));
        let slots = &lib.saved[&n.to_string()];
        assert_eq!(slots.len(), n);
        assert!(slots[n - 1].is_some());
    }
    assert_eq!(lib.saved["Sala"].len(), 4);
    let c = lib.saved["Sala"][1].as_ref().unwrap();
    d.ip = "192.0.2.9".into();
    d.web = "http://192.0.2.9".into();
    d.mac = "02:00:00:00:00:01".into();
    let restored = c.resolve(&[d.clone()]).unwrap();
    assert_eq!(restored.device.ip, d.ip);
    assert!(
        restored.waiting
            && restored.stream.is_none()
            && restored.user.is_empty()
            && restored.password.is_empty()
            && restored.channel == 3
    );
    assert!(c.resolve(&[d.clone(), d.clone()]).is_err());
    d.info.remove("serial");
    assert!(c.resolve(&[d.clone()]).is_err());
    d.info.insert("serial".into(), "S2".into());
    assert!(c.resolve(&[d.clone()]).is_err());
    d.info.insert("serial".into(), "S1".into());
    d.mac = "02:00:00:00:00:02".into();
    assert!(c.resolve(&[d]).is_err());
    std::fs::write(&path, br#"{"bad":[null]}"#).unwrap();
    lib.show(Some(&path));
    assert!(lib.invalid);
    for f in [path.clone(), path.with_extension("lock")] {
        std::fs::remove_file(f).unwrap();
    }
    std::fs::remove_dir(root).unwrap();
}
