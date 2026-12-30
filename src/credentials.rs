use super::*;
use std::{collections::HashMap, io, ptr};
use windows_sys::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};

#[derive(Default, Clone, serde::Serialize, Deserialize)]
struct Login {
    user: String,
    password: String,
}

fn target(web: bool, mac: Option<&str>) -> Option<String> {
    let id = match mac {
        None => "default".to_owned(),
        Some(raw) => {
            let id = raw.replace([':', '-'], "").to_ascii_uppercase();
            if id.len() != 12
                || !id.bytes().all(|b| b.is_ascii_hexdigit())
                || id == "000000000000"
                || u8::from_str_radix(&id[..2], 16).ok()? & 1 != 0
            {
                return None;
            }
            id
        }
    };
    Some(format!(
        "DispositivosEthernet/v1/{}/{id}",
        if web { "CGI" } else { "ONVIF" }
    ))
}
fn individual(web: bool, d: Option<&Device>) -> Option<String> {
    let d = d?;
    if d.blocked() || d.source == "Cache ARP" {
        return None;
    }
    let key = target(web, Some(&d.mac))?;
    let serial = d.detail("serial").trim().to_ascii_uppercase();
    if serial.is_empty() {
        return Some(key);
    }
    Some(format!(
        "{key}/{}",
        serial
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>()
    ))
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn failure() -> String {
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(1168) {
        "Nenhuma credencial salva para este perfil.".into()
    } else {
        format!("Gerenciador de Credenciais do Windows: {error}")
    }
}

// Only read our own exact target after an explicit click. No enumeration.
fn read(key: &str) -> Result<Login, String> {
    let mut raw = ptr::null_mut();
    unsafe {
        if CredReadW(wide(key).as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) == 0 {
            return Err(failure());
        }
        let c = &*raw;
        let result = if c.CredentialBlob.is_null()
            || c.CredentialBlobSize == 0
            || c.CredentialBlobSize > 2560
        {
            None
        } else {
            serde_json::from_slice(std::slice::from_raw_parts(
                c.CredentialBlob,
                c.CredentialBlobSize as usize,
            ))
            .ok()
        };
        CredFree(raw.cast());
        result.ok_or_else(|| "Credencial inválida. Salve o perfil novamente.".into())
    }
}
fn write(key: &str, login: &Login) -> Result<(), String> {
    let mut blob = serde_json::to_vec(login).map_err(|_| "Dados inválidos.")?;
    if blob.len() > 2560 {
        return Err("Credencial muito longa para o Windows.".into());
    }
    let mut name = wide(key);
    let mut user = wide(&login.user);
    let mut c: CREDENTIALW = unsafe { std::mem::zeroed() };
    c.Type = CRED_TYPE_GENERIC;
    c.Persist = CRED_PERSIST_LOCAL_MACHINE;
    c.UserName = user.as_mut_ptr();
    c.TargetName = name.as_mut_ptr();
    c.CredentialBlob = blob.as_mut_ptr();
    c.CredentialBlobSize = blob.len() as u32;
    let ok = unsafe { CredWriteW(&c, 0) };
    blob.fill(0);
    if ok == 0 {
        Err(failure())
    } else {
        Ok(())
    }
}
fn forget(key: &str) -> Result<(), String> {
    if unsafe { CredDeleteW(wide(key).as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
        && io::Error::last_os_error().raw_os_error() != Some(1168)
    {
        return Err(failure());
    }
    Ok(())
}

pub(super) struct Vault {
    session: HashMap<String, Login>,
    draft: Login,
    personal: bool,
    web: bool,
    remember: bool,
    deleting: bool,
    feedback: String,
}
impl Default for Vault {
    fn default() -> Self {
        Self {
            session: HashMap::new(),
            draft: Login::default(),
            personal: false,
            web: DEFAULT_WEB,
            remember: false,
            deleting: false,
            feedback: String::new(),
        }
    }
}
fn apply_profile(
    login: Result<Login, String>,
    user: &mut String,
    password: &mut String,
    notice: &mut String,
) -> bool {
    match login {
        Ok(login) => {
            *user = login.user;
            *password = login.password;
            *notice = "Credencial preenchida. Confira o destino.".into();
            true
        }
        Err(msg) => {
            *notice = if user.is_empty() && password.is_empty() {
                msg
            } else {
                format!("Campos mantidos. {msg}")
            };
            false
        }
    }
}

impl Vault {
    pub(super) fn is_personal(&self) -> bool {
        self.personal
    }
    pub(super) fn reset(&mut self) {
        self.web = DEFAULT_WEB;
        self.clear_draft();
    }
    fn clear_draft(&mut self) {
        self.draft = Login::default();
        self.remember = false;
        self.deleting = false;
        self.feedback.clear();
    }
    fn load(&self, key: &str) -> Result<Login, String> {
        self.session
            .get(key)
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| read(key))
    }
    fn save(&mut self, key: String) -> Result<(), String> {
        self.draft.user = self.draft.user.trim().to_owned();
        if self.draft.user.is_empty()
            || self.draft.password.is_empty()
            || self.draft.user.contains('\0')
        {
            return Err("Informe usuário e senha.".into());
        }
        if self.remember {
            write(&key, &self.draft)?;
            self.session.remove(&key);
        } else {
            self.session.insert(key, self.draft.clone());
        }
        self.draft.password.clear();
        Ok(())
    }
    pub(super) fn fill(
        &self,
        ui: &mut egui::Ui,
        web: bool,
        d: Option<&Device>,
        user: &mut String,
        password: &mut String,
        notice: &mut String,
    ) -> bool {
        if d.is_some_and(Device::blocked) {
            return false;
        }
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let personal = individual(web, d);
            for (label, key) in [
                ("Usar da câmera", personal),
                ("Usar padrão", target(web, None)),
            ] {
                if let Some(key) = key {
                    if ui.button(label).clicked() {
                        changed |= apply_profile(self.load(&key), user, password, notice);
                    }
                }
            }
        });
        changed
    }
}
impl App {
    pub(super) fn credentials_ui(&mut self, ui: &mut egui::Ui) {
        let device = self.chosen.and_then(|i| self.devices.get(i));
        let v = &mut self.vault;
        let short = ui.ctx().screen_rect().height() < 550.;
        if !short {
            ui.heading("Credenciais");
            caption(
                ui,
                "Escolha o perfil e o protocolo antes de preencher os dados de acesso.",
            );
        }
        form_card(ui, |ui| {
            let old = (v.personal, v.web);
            ui.columns(2, |cols| {
                caption(&mut cols[0], "Perfil");
                cols[0].horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut v.personal, false, "Padrão");
                    ui.selectable_value(&mut v.personal, true, "Por câmera");
                });
                caption(&mut cols[1], "Tipo de conexão");
                protocol_selector(&mut cols[1], &mut v.web);
            });
            ui.separator();
            if old != (v.personal, v.web) {
                v.clear_draft();
            }
            if let Some(d) = device.filter(|d| v.personal && d.blocked()) {
                ui.colored_label(Color32::DARK_RED, d.warning());
                return;
            }
            let Some(key) = (if v.personal {
                individual(v.web, device)
            } else {
                target(v.web, None)
            }) else {
                caption(ui,"Selecione uma câmera com MAC identificado, sem conflito e com resposta direta.");
                return;
            };
            let scope = if v.personal {
                let d = device.unwrap();
                format!("Câmera {} · {}", d.ip, d.mac)
            } else {
                "Perfil padrão · Uso em qualquer câmera".to_owned()
            };
            ui.label(RichText::new(&scope).color(DARK_GREEN).strong());
            if v.personal && !short {
                caption(ui,"O vínculo usa MAC e série. Se a série for identificada depois, salve o perfil novamente.");
            }
            login_fields(
                ui,
                if v.web {
                    "Usuário do painel web"
                } else {
                    "Usuário ONVIF"
                },
                &mut v.draft.user,
                &mut v.draft.password,
            );
            ui.separator();
            if !short {
                ui.strong("Armazenamento");
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut v.remember, false, "Somente nesta sessão");
                ui.selectable_value(&mut v.remember, true, "Salvar no Windows");
            });
            caption(
                ui,
                if v.remember {
                    "Substitui o perfil salvo no Gerenciador de Credenciais do Windows."
                } else {
                    "Válido até fechar o aplicativo. O perfil salvo no Windows será mantido."
                },
            );
            ui.horizontal_wrapped(|ui| {
                if primary(
                    ui,
                    if v.personal {
                        "Salvar para esta câmera"
                    } else {
                        "Salvar perfil padrão"
                    },
                    !v.draft.user.trim().is_empty() && !v.draft.password.is_empty(),
                ) {
                    v.deleting = false;
                    v.feedback = match v.save(key.clone()) {
                        Ok(()) => if v.remember {
                            "Perfil salvo no Windows."
                        } else {
                            "Perfil salvo nesta sessão."
                        }
                        .into(),
                        Err(msg) => msg,
                    };
                }
                if ui
                    .button(RichText::new("Esquecer perfil").color(Color32::DARK_RED))
                    .clicked()
                {
                    v.deleting = true;
                }
            });
            if v.deleting {
                ui.label(format!(
                    "Remover da sessão e do Windows?  {scope} · {}",
                    if v.web { "Painel web" } else { "ONVIF" }
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Confirmar remoção").clicked() {
                        v.session.remove(&key);
                        v.clear_draft();
                        v.feedback = forget(&key)
                            .err()
                            .unwrap_or_else(|| "Perfil removido.".into());
                        self.password.clear();
                        self.info_password.clear();
                        self.retry_password.clear();
                        self.maintenance = Default::default();
                    }
                    if ui.button("Cancelar").clicked() {
                        v.deleting = false;
                    }
                });
            }
            if !v.feedback.is_empty() {
                ui.label(&v.feedback);
            }
        });
        caption(ui,"Em Configuração, Ficha, Vídeo ou Manutenção, escolha Usar padrão ou Usar da câmera. Confira o destino antes de enviar.");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_profile_preserves_both_fields() {
        let (mut u, mut p, mut notice) = ("manual".into(), "sample".into(), String::new());
        assert!(!apply_profile(
            Err("Perfil ausente".into()),
            &mut u,
            &mut p,
            &mut notice
        ));
        assert_eq!((&*u, &*p), ("manual", "sample"));
        assert!(notice.contains("mantidos") && !notice.contains(&p));
        assert!(apply_profile(
            Ok(Login {
                user: "novo".into(),
                password: "example".into()
            }),
            &mut u,
            &mut p,
            &mut notice
        ));
        assert_eq!((&*u, &*p), ("novo", "example"));
    }
    #[test]
    fn switching_profile_clears_login_and_delete_state() {
        let mut v = Vault::default();
        v.remember = true;
        v.deleting = true;
        v.draft.user = "sample".into();
        v.draft.password = "sample".into();
        v.personal = true;
        v.web = false;
        v.reset();
        assert!(v.is_personal() && v.web);
        assert!(
            v.draft.user.is_empty() && v.draft.password.is_empty() && !v.deleting && !v.remember
        );
    }
    #[test]
    fn regression551_vault_lookup() {
        let d = Device {
            ip: "10.0.0.11".into(),
            mac: "02-00-00-00-00-01".into(),
            model: "X".into(),
            source: "SDK".into(),
            web: String::new(),
            onvif: String::new(),
            outside: false,
            info: [("inventory_issue".into(), "divergent".into())].into(),
        };
        assert!(individual(true, Some(&d)).is_none());
        let mut d = d;
        d.info.clear();
        let old = individual(true, Some(&d)).unwrap();
        d.info.insert("serial".into(), "A".into());
        let a = individual(true, Some(&d)).unwrap();
        d.info.insert("serial".into(), "B".into());
        let b = individual(true, Some(&d)).unwrap();
        assert_ne!(a, b);
        assert_ne!(old, b);
    }
    use super::*;
    #[test]
    fn web_first_and_explicit_onvif() {
        let mut vault = Vault::default();
        assert!(vault.web);
        vault.web = false;
        vault.draft.password = "sample".into();
        vault.clear_draft();
        assert!(!vault.web && vault.draft.password.is_empty());
        vault.reset();
        assert!(vault.web);
    }
    #[test]
    fn windows_private_profile_roundtrip() {
        // A unique synthetic profile, unrelated to configured cameras or accounts.
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let key = format!("DispositivosEthernet/test/{}/{nonce}", std::process::id());
        let login = Login {
            user: "teste local".into(),
            password: "simulação-測試".into(),
        };
        write(&key, &login).unwrap();
        let loaded = read(&key);
        forget(&key).unwrap();
        let saved = loaded.unwrap();
        assert!(saved.user == login.user && saved.password == login.password);
        assert!(read(&key).is_err());
    }
    #[test]
    fn separate_accounts() {
        let mac = "02:00:00:00:00:07";
        let key = target(true, Some(mac)).unwrap();
        assert_eq!(Some(key.clone()), target(true, Some("02-00-00-00-00-07")));
        assert_ne!(Some(key.clone()), target(false, Some(mac)));
        assert_ne!(Some(key.clone()), target(true, None));
        for bad in ["", "00:00:00:00:00:00", "FF:FF:FF:FF:FF:FF", "invalid"] {
            assert!(target(true, Some(bad)).is_none());
        }
        let mut v = Vault::default();
        v.draft = Login {
            user: "operator".into(),
            password: "example".into(),
        };
        v.save(key.clone()).unwrap();
        v.reset();
        assert!(v.draft.password.is_empty());
        assert_eq!(v.load(&key).unwrap().user, "operator");
        assert!(Vault::default().session.is_empty());
    }
}
