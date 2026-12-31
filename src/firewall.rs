//! Firewall do Windows. A leitura não pede elevação. Uma alteração por processo elevado.
use super::{caption, egui, App, Device, Link, DARK_GREEN, NEW_DEVICE};
use serde::Deserialize;
use std::{
    net::Ipv4Addr,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Receiver},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        SystemInformation::GetSystemDirectoryW,
        Threading::{GetExitCodeProcess, WaitForSingleObject},
    },
    UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
};
const POLICY: &str = include_str!("firewall.ps1");
#[derive(Clone, Deserialize, Debug)]
struct Rule {
    id: String,
    program: String,
    local: String,
    remote: String,
    profile: String,
    current: bool,
    active: bool,
}
#[derive(Deserialize, Debug)]
struct Report {
    enabled: bool,
    allowed: bool,
    blocked: bool,
    profile: String,
    rules: Vec<Rule>,
}
impl Report {
    fn permits(&self) -> bool {
        self.enabled && self.allowed && !self.blocked
    }
    fn existing(&self, local: &str, remote: &str) -> bool {
        self.rules.iter().any(|r| {
            r.current && r.local == local && r.remote == remote && r.profile == self.profile
        })
    }
}
fn profile(p: &str) -> &str {
    match p {
        "Public" => "Público",
        "Private" => "Privado",
        "Domain" => "Domínio",
        _ => "Indefinido",
    }
}
fn host(ip: &str) -> bool {
    ip.parse::<Ipv4Addr>()
        .is_ok_and(|v| matches!(v.octets()[0],1..=126|128..=223))
}
fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|_| "Executável não localizado.".into())
}
fn sysdir() -> Result<PathBuf, String> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err("Diretório do Windows indisponível.".into());
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])))
}
#[derive(Clone, Debug)]
struct Change {
    local: String,
    remote: String,
    profile: String,
    remove: Option<String>,
}
impl Change {
    fn valid(&self) -> bool {
        host(&self.local)
            && host(&self.remote)
            && self.local != self.remote
            && matches!(self.profile.as_str(), "Public" | "Private" | "Domain")
            && self.remove.as_ref().is_none_or(|v| {
                v.strip_prefix("DE-Discovery-")
                    .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
    }
    fn action(&self) -> &str {
        if self.remove.is_some() {
            "remove"
        } else {
            "add"
        }
    }
    fn arguments(&self) -> String {
        format!(
            "--firewall-admin {} {} {} {} {}",
            self.action(),
            self.local,
            self.remote,
            self.profile,
            self.remove.as_deref().unwrap_or("-")
        )
    }
    fn parse(args: &[String]) -> Option<Self> {
        let [action, local, remote, profile, id] = args else {
            return None;
        };
        let remove = match action.as_str() {
            "add" if id == "-" => None,
            "remove" => Some(id.clone()),
            _ => return None,
        };
        let c = Self {
            local: local.clone(),
            remote: remote.clone(),
            profile: profile.clone(),
            remove,
        };
        c.valid().then_some(c)
    }
}
fn run(local: &str, change: Option<&Change>) -> Result<std::process::Output, String> {
    let sys = sysdir()?;
    let base = sys.join("WindowsPowerShell\\v1.0");
    Command::new(base.join("powershell.exe"))
        .current_dir(&sys)
        .creation_flags(0x08000000)
        .env("PSModulePath", base.join("Modules"))
        .env("DE_FW_EXE", exe()?)
        .env("DE_FW_LOCAL", local)
        .env("DE_FW_REMOTE", change.map_or("", |c| c.remote.as_str()))
        .env("DE_FW_PROFILE", change.map_or("", |c| c.profile.as_str()))
        .env(
            "DE_FW_ID",
            change.and_then(|c| c.remove.as_deref()).unwrap_or(""),
        )
        .env("DE_FW_MODE", change.map_or("read", Change::action))
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            POLICY,
        ])
        .output()
        .map_err(|_| "Windows PowerShell indisponível. A busca continua disponível.".into())
}
pub(super) fn admin_entry() {
    let mut a = std::env::args_os().skip(1);
    if a.next().as_deref() != Some(std::ffi::OsStr::new("--firewall-admin")) {
        return;
    }
    let args = a
        .map(|s| s.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let Some(c) = Change::parse(&args) else {
        std::process::exit(21)
    };
    std::process::exit(
        run(&c.local, Some(&c))
            .ok()
            .and_then(|o| o.status.code())
            .unwrap_or(29),
    )
}
fn explain(code: u32) -> String {
    match code{
 22=>"Regra ausente ou modificada. Atualize a consulta.",
 23=>"IP ou perfil de rede mudou ou não foi identificado. Confira a interface.",
 24=>"A política ativa impede a criação. Consulte o administrador.",
 25=>"Esta permissão já existe. Confira se está ativa.",
 26=>"A regra não ficou ativa. A criação foi desfeita.",
 27=>"Falha ao desfazer a criação. Revise as regras do aplicativo no Windows.",
 28=>"O Windows negou acesso à política do firewall.",
 _=>"Não foi possível consultar ou aplicar a política. Verifique as permissões e o módulo NetSecurity."
}.into()
}
fn read(local: &str) -> Result<Report, String> {
    let out = run(local, None)?;
    if !out.status.success() {
        return Err(explain(out.status.code().unwrap_or(29) as u32));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|_| "Resposta do firewall indisponível. Tente atualizar.".into())
}
fn elevate(c: &Change) -> Result<(), String> {
    if !c.valid() {
        return Err("Escopo inválido.".into());
    }
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<_>>();
    let file = wide(exe()?.as_os_str());
    let params = wide(std::ffi::OsStr::new(&c.arguments()));
    let dir = wide(sysdir()?.as_os_str());
    let verb = wide(std::ffi::OsStr::new("runas"));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.lpDirectory = dir.as_ptr();
        let initialized = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let ok = ShellExecuteExW(&mut info);
        let err = std::io::Error::last_os_error();
        if initialized {
            CoUninitialize()
        }
        let h = info.hProcess;
        if ok == 0 || h.is_null() {
            return Err(if err.raw_os_error() == Some(1223) {
                "Autorização cancelada.".into()
            } else {
                format!("Falha ao solicitar autorização. {err}")
            });
        }
        let mut code = 29;
        if WaitForSingleObject(h, u32::MAX) == 0 {
            GetExitCodeProcess(h, &mut code);
        }
        CloseHandle(h);
        if code == 0 {
            Ok(())
        } else {
            Err(explain(code))
        }
    }
}
struct Reply {
    key: String,
    result: Result<Report, String>,
    notice: String,
}
#[derive(Default)]
pub(super) struct Panel {
    pub enabled: bool,
    pub open: bool,
    key: String,
    report: Option<Report>,
    job: Option<Receiver<Reply>>,
    error: String,
    notice: String,
    remote: String,
    confirm: Option<Change>,
    dirty: bool,
    writing: bool,
}
impl Panel {
    pub(super) fn changing(&self) -> bool { self.writing || self.confirm.is_some() }
    pub(super) fn discovery_status(&self,link:&Link,remote:&str)->String{
        if !self.enabled || self.key!=format!("{}|{}|{}",link.id,link.ip,link.up) {return "Firewall local · sem consulta".into();}
        if self.dirty || self.job.is_some(){return "Firewall local · consultando…".into();}
        let Some(r)=&self.report else{return "Firewall local · consulta indisponível".into()};
        let rule=r.rules.iter().find(|x|x.current && x.local==link.ip && x.remote==remote && x.profile==r.profile);
        let info=if !r.enabled{"desativado"}else if r.blocked{"restrição de entrada"}else if !r.allowed{"regras locais restritas"}else if rule.is_some_and(|x|x.active){"regra de descoberta ativa"}else if rule.is_some(){"regra de descoberta inativa"}else{"sem regra específica do aplicativo"};
        format!("Firewall · {} · {info}",profile(&r.profile))
    }
    pub fn refresh(&mut self) {
        self.dirty = true;
    }
    fn start(&mut self, local: String, change: Option<Change>, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.writing = change.is_some();
        self.dirty = false;
        self.error.clear();
        let key = self.key.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let notice =
                if let Some(c) = change {
                    match elevate(&c){
 Ok(()) if c.remove.is_some()=>"Permissão removida.".into(),
 Ok(())=>"Permissão criada e verificada. Atualize a busca para confirmar a câmera.".into(),
 Err(e)=>e,
 }
                } else {
                    String::new()
                };
            let result = read(&local);
            let _ = tx.send(Reply {
                key,
                result,
                notice,
            });
            ctx.request_repaint();
        });
    }
    pub fn tick(&mut self, ctx: &egui::Context, link: Link) {
        if !self.enabled {
            return;
        }
        let key = format!("{}|{}|{}", link.id, link.ip, link.up);
        if self.key != key {
            self.key = key;
            self.dirty = true;
            self.confirm = None;
            self.report = None;
            self.error.clear();
            self.notice.clear();
            self.remote = "192.168.1.108".into();
        }
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(reply) => {
                    self.job = None;
                    self.writing = false;
                    if self.key == reply.key {
                        if !reply.notice.is_empty() {
                            self.notice = reply.notice;
                        }
                        match reply.result {
                            Ok(r) => self.report = Some(r),
                            Err(e) => {
                                self.error = e;
                                self.report = None
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.writing = false;
                    self.error = "Consulta interrompida.".into()
                }
                Err(_) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                    return;
                }
            }
        }
        if self.dirty && link.usable() && host(&link.ip) {
            self.start(link.ip, None, ctx)
        }
    }
}

fn warning(r: &Report, devices: &[Device], local: &str) -> Option<&'static str> {
    if !r.enabled {
        return None;
    }
    if r.blocked {
        return Some("Possível bloqueio UDP para este aplicativo.");
    }
    if !r.allowed {
        return Some("Política de rede restrita. Consulte o administrador.");
    }
    if r.rules.iter().any(|x| {
        !x.current && x.local == local && x.profile == r.profile && !r.existing(local, &x.remote)
    }) {
        return Some("Há permissão vinculada a outro executável.");
    }
    if devices.iter().any(|d| {
        d.source == "Cache ARP"
            && (d.ip == "192.168.1.108"
                || !d.detail("arp_candidates").is_empty()
                || r.rules.iter().any(|x| x.remote == d.ip))
    }) {
        return Some("Só cache ARP para um possível dispositivo. Confira o firewall.");
    }
    None
}
impl App {
    pub(super) fn firewall_button(&mut self, ui: &mut egui::Ui) {
        let link = self.connection();
        if !link.usable() {
            return;
        }
        let panel = &mut self.firewall;
        let warn = panel
            .report
            .as_ref()
            .and_then(|r| warning(r, &self.devices, &link.ip));
        let title = if panel.job.is_some() {
            "Firewall · verificando…"
        } else if warn.is_some() || !panel.error.is_empty() {
            "Firewall · revisar"
        } else {
            "Firewall do Windows"
        };
        if ui
            .add_enabled(self.busy.is_empty(), egui::Button::new(title))
            .on_hover_text("Diagnóstico e permissões de descoberta UDP")
            .clicked()
        {
            panel.open = true;
            panel.confirm = None;
            panel.refresh();
        }
        if let Some(message) = warn {
            ui.colored_label(NEW_DEVICE, message);
        }
    }
    pub(super) fn firewall_modal(&mut self, ctx: &egui::Context) {
        let link = self.connection();
        let panel = &mut self.firewall;
        let path = exe().map(|v| v.display().to_string()).unwrap_or_default();
        let mut execute = None;
        let response=egui::Modal::new(egui::Id::new("firewall-dialog")).show(ctx,|ui|{
 ui.set_width((ctx.screen_rect().width()-54.).clamp(285.,590.));
 ui.horizontal_wrapped(|ui|{
 ui.heading("Firewall do Windows");
 if ui.add_enabled(panel.job.is_none()&&panel.confirm.is_none(),egui::Button::new("Atualizar diagnóstico")).clicked(){panel.refresh();ctx.request_repaint();}
 });
 ui.separator();
 egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()-160.).max(150.)).show(ui,|ui|{
 ui.set_min_width(ui.available_width());
 ui.strong(link.label());
 if !link.usable(){ui.label("Selecione uma interface conectada.");return}
 if !panel.notice.is_empty(){ui.label(&panel.notice);}
 if !panel.error.is_empty(){ui.colored_label(NEW_DEVICE,&panel.error);}
 if panel.job.is_some()||panel.dirty{
 ui.horizontal_wrapped(|ui|{ui.spinner();ui.label(if panel.writing{"Aguardando autorização ou verificação da alteração…"}else{"Consultando a política de rede…"});});return;
 }
 let Some(r)=&panel.report else{return};
 ui.horizontal_wrapped(|ui|{
 ui.label(format!("Perfil {} · Firewall {}",profile(&r.profile),if r.enabled{"ativo"}else{"desativado"}));
 if r.blocked{ui.colored_label(NEW_DEVICE,"Bloqueio UDP potencial para este executável. Consulte o administrador.");}
 else if !r.allowed{ui.colored_label(NEW_DEVICE,"A política não permite regras locais ou tráfego de entrada.");}
 else if r.enabled{ui.colored_label(DARK_GREEN,"Política permite regras locais");}
 });
 if let Some(c)=panel.confirm.clone(){
 let remove=c.remove.is_some();
 ui.separator();
 ui.heading(if remove{"Remover permissão?"}else{"Permitir descoberta desta câmera?"});
 ui.label(format!("Entrada UDP de {} para {} · perfil {}",c.remote,c.local,profile(&c.profile)));
 ui.label("Portas de origem 37810 e 5050 · porta local dinâmica");
 let program=r.rules.iter().find(|item|Some(&item.id)==c.remove.as_ref()).map(|item|item.program.as_str()).unwrap_or(&path);
 ui.add(egui::Label::new(egui::RichText::new(program).monospace()).wrap());
 ui.label(if remove{"Somente a regra selecionada será removida. A câmera poderá deixar de responder à busca."}else{"A regra permanece após fechar o app. Use apenas em redes autorizadas e em um caminho de confiança. O Windows poderá pedir autorização administrativa."});
 ui.horizontal_wrapped(|ui|{
 if ui.button("Voltar").clicked(){panel.confirm=None}
 if ui.button(if remove{"Confirmar remoção"}else{"Confirmar permissão"}).clicked(){execute=Some(c);panel.confirm=None;panel.notice.clear();}
 });
 return
 }
 ui.separator();
 ui.strong("Permissão de descoberta");
 caption(ui,"O firewall pode impedir respostas UDP. Uma entrada no cache ARP, sozinha, não comprova bloqueio.");
 ui.add(egui::Label::new(egui::RichText::new(&path).small()).wrap());
 if r.enabled{
 ui.horizontal_wrapped(|ui|{
 ui.label("IPv4 da câmera");
 ui.add(egui::TextEdit::singleline(&mut panel.remote).desired_width(145.).char_limit(15));
 let ip=panel.remote.trim();
 let valid=host(ip)&&ip!=link.ip;
 let exists=r.existing(&link.ip,ip);
 if ui.add_enabled(r.permits()&&valid&&!exists,egui::Button::new("Revisar permissão")).clicked(){
 panel.confirm=Some(Change{local:link.ip.clone(),remote:ip.into(),profile:r.profile.clone(),remove:None});
 }
 if !valid {ui.label("Informe um IPv4 individual diferente do PC.");}
 else if exists {ui.label("Já existe uma regra para este endereço.");}
 });
 caption(ui,"Sugestão de fábrica · 192.168.1.108. Confira o IP antes de autorizar.");
 }else{ui.label("Firewall desativado neste perfil. Não é necessário criar uma regra.");}
 ui.separator();
 ui.strong(format!("Regras gerenciadas pelo aplicativo ({})",r.rules.len()));
 if r.rules.is_empty(){caption(ui,"Nenhuma regra criada pelo aplicativo. Outras regras do Windows são preservadas.");}
 for rule in &r.rules{
 ui.separator();
 ui.horizontal_wrapped(|ui|{
 ui.strong(format!("{} → {} · {}",rule.remote,rule.local,profile(&rule.profile)));
 ui.label(if !rule.current{"Outra versão ou caminho"}else if !rule.active{"Inativa"}else if rule.local!=link.ip||rule.profile!=r.profile||!r.enabled{"Fora do perfil ou IP ativo"}else{"Ativa"});
 if ui.button("Remover…").clicked(){
 panel.confirm=Some(Change{local:rule.local.clone(),remote:rule.remote.clone(),profile:rule.profile.clone(),remove:Some(rule.id.clone())});
 }
 if !rule.current&&r.permits()&&rule.local==link.ip&&rule.profile==r.profile&&!r.existing(&link.ip,&rule.remote)&&ui.button("Revisar para esta versão").clicked(){
 panel.confirm=Some(Change{local:link.ip.clone(),remote:rule.remote.clone(),profile:r.profile.clone(),remove:None});
 }
 });
 ui.add(egui::Label::new(egui::RichText::new(&rule.program).small()).wrap());
 }
 });
 ui.separator();
 if ui.add_enabled(!panel.writing,egui::Button::new("Fechar")).clicked(){panel.open=false;}
 });
        if response.should_close() && !panel.writing {
            panel.open = false;
        }
        if let Some(change) = execute {
            panel.start(link.ip, Some(change), ctx);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn admin_args_are_closed() {
        let mut c = Change {
            local: "10.100.20.11".into(),
            remote: "192.168.1.108".into(),
            profile: "Public".into(),
            remove: None,
        };
        for id in [
            None,
            Some("DE-Discovery-0123456789abcdef0123456789abcdef".to_string()),
        ] {
            c.remove = id;
            let args = c
                .arguments()
                .split_whitespace()
                .skip(1)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            assert!(Change::parse(&args).is_some());
        }
        c.remove = Some("*".into());
        assert!(!c.valid());
        c.remove = None;
        for ip in [
            "192.168.1.0/24",
            "127.0.0.1",
            "10.100.20.11",
            "*",
            "255.255.255.255",
            "224.0.0.1",
            "1.2.3.4;exit",
        ] {
            c.remote = ip.into();
            assert!(!c.valid())
        }
    }
    #[test]
    fn update_needs_own_rule() {
        let mut r:Report=serde_json::from_str(r#"{"enabled":true,"blocked":false,"allowed":true,"profile":"Public","rules":[{"id":"old","program":"previous","current":false,"active":true,"remote":"192.168.1.108","local":"10.100.20.11","profile":"Public"}]}"#).unwrap();
        assert!(warning(&r, &[], "10.100.20.11").is_some());
        r.rules[0].current = true;
        assert!(r.existing("10.100.20.11", "192.168.1.108"));
        assert!(warning(&r, &[], "10.100.20.11").is_none());
        r.blocked = true;
        assert!(!r.permits());
        r.blocked = false;
        r.allowed = false;
        assert!(!r.permits());
    }
    #[test]
    #[ignore = "consulta local sem alteração"]
    fn read_windows() {
        let ip = std::env::var("DE_TEST_LOCAL").unwrap();
        assert!(read(&ip).is_ok());
    }
}
