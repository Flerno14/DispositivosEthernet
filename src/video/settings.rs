use super::*;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, serde::Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Profile {
    serial: String,
    rtsp: bool,
    port: u16,
    channel: u16,
    profile: u8,
}
type Entries = BTreeMap<String, Profile>;
fn key(d: &Device) -> Option<String> {
    if d.blocked() || matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP") {
        return None;
    }
    favorites::normalized_mac(&d.mac)
}
fn read(path: &Path) -> Result<Entries, String> {
    match fs::read(path) {
        Ok(s) => {
            serde_json::from_slice(&s).map_err(|_| "Perfis inválidos. Arquivo preservado.".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(_) => Err("Não foi possível ler os perfis de vídeo.".into()),
    }
}
impl Preview {
    pub(super) fn restore(&mut self, path: &Path) -> Result<(), String> {
        let Some(mac) = key(&self.device) else {
            return Ok(());
        };
        let Some(p) = read(path)?.remove(&mac) else {
            return Ok(());
        };
        if !p
            .serial
            .trim()
            .eq_ignore_ascii_case(self.device.detail("serial").trim())
        {
            return Err("Série diferente ou não confirmada. Perfil de vídeo não aplicado.".into());
        }
        if p.port == 0 || !(1..=256).contains(&p.channel) || p.profile > if p.rtsp { 1 } else { 2 }
        {
            return Err("Parâmetros de vídeo inválidos.".into());
        }
        self.channel = p.channel;
        self.profile = p.profile;
        self.rtsp = p.rtsp;
        self.port = p.port;
        self.notice = "Perfil de vídeo carregado. Confira o acesso.".into();
        Ok(())
    }
    fn persist(&self, path: &Path, remove: bool) -> Result<(), String> {
        let mac = key(&self.device).ok_or("Perfil exige MAC confirmado.")?;
        if !remove && self.custom && self.rtsp {
            return Err("Caminhos personalizados não são gravados.".into());
        }
        let profile = Profile {
            serial: self.device.detail("serial").trim().into(),
            rtsp: self.rtsp,
            channel: self.channel,
            port: self.port,
            profile: self.profile,
        };
        let mut conflict = false;
        storage::update(path, |entries: &mut Entries| {
            if entries
                .get(&mac)
                .is_some_and(|p| !p.serial.eq_ignore_ascii_case(&profile.serial))
            {
                conflict = true;
                return;
            }
            if remove {
                entries.remove(&mac);
            } else {
                entries.insert(mac, profile);
            }
        })
        .map_err(|_| "Não foi possível atualizar os perfis de vídeo.")?;
        if conflict {
            return Err("Série divergente. Perfil anterior preservado.".into());
        }
        Ok(())
    }
    pub(super) fn settings_ui(&mut self, ui: &mut egui::Ui, path: Option<&Path>) {
        let Some(path) = path else { return };
        if key(&self.device).is_none() {
            caption(
                ui,
                "Salvar perfil requer identificação por MAC sem conflitos.",
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let save = ui
                .add_enabled(
                    !(self.rtsp && self.custom),
                    egui::Button::new("Salvar perfil"),
                )
                .clicked();
            let remove = ui.button("Remover perfil").clicked();
            if save || remove {
                self.notice = match self.persist(path, remove) {
                    Ok(()) if remove => "Perfil removido.".into(),
                    Ok(()) => "Preferências de vídeo salvas.".into(),
                    Err(e) => e,
                };
            }
        });
        caption(ui,"Somente protocolo, porta, canal e fluxo. Credenciais e caminhos personalizados ficam fora do perfil.");
    }
}
#[test]
fn camera_profile_without_credentials() {
    let path = std::env::temp_dir().join(format!(
        "video-prefs-{}.json",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut p=Preview::new(serde_json::from_value(json!({"ip":"10.0.0.3","mac":"02-00-00-00-00-01","source":"SDK","info":{"serial":"A"},"onvif":"","web":"http://10.0.0.3","outside":false,"model":"X"})).unwrap());
    p.user = "example".into();
    p.password = "sample".into();
    p.path = "/token".into();
    p.rtsp = true;
    p.port = 8554;
    p.channel = 4;
    p.profile = 0;
    p.persist(&path, false).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    for forbidden in ["10.0.0.3", "user", "example", "token", "password", "sample"] {
        assert!(!raw.contains(forbidden));
    }
    let mut other = Preview::new(p.device.clone());
    other.device.ip = "10.0.0.4".into();
    other.restore(&path).unwrap();
    assert!(
        other.rtsp
            && other.channel == 4
            && other.port == 8554
            && other.profile == 0
            && other.password.is_empty()
    );
    other.device.info.insert("serial".into(), "B".into());
    assert!(other.restore(&path).is_err() && other.persist(&path, false).is_err());
    p.custom = true;
    assert!(p.persist(&path, false).is_err());
    p.persist(&path, true).unwrap();
    assert!(read(&path).unwrap().is_empty());
    fs::remove_file(path.with_extension("lock")).unwrap();
    fs::remove_file(path).unwrap();
}
