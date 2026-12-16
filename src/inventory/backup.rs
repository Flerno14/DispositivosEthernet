use super::*;
use std::{
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    created: String,
    records: Records,
    sha256: String,
}
#[derive(Default)]
pub(super) struct Backups {
    file: Option<PathBuf>,
    preview: Option<(PathBuf, Snapshot, Option<Vec<u8>>)>,
    notice: String,
}
impl Backups {
    pub(super) fn at(file: PathBuf) -> Self {
        Self {
            file: Some(file),
            ..Default::default()
        }
    }
    fn folder(&self) -> Result<PathBuf, String> {
        self.file
            .as_ref()
            .and_then(|f| f.parent())
            .map(|p| p.join("backups-inventario"))
            .ok_or_else(|| "Pasta local indisponível.".into())
    }
}
fn io_msg(_: io::Error) -> String {
    "Não foi possível acessar os arquivos do inventário. Confira o espaço e as permissões.".into()
}
fn checksum(rows: &Records) -> Result<String, String> {
    let data = serde_json::to_vec(rows).map_err(|_| "Não foi possível preparar o inventário.")?;
    video::rtsp::digest(data.as_slice())
        .map_err(|_| "Erro ao calcular a integridade do inventário.".into())
}
fn read(path: &Path) -> Result<Snapshot, String> {
    let raw = fs::read(path).map_err(io_msg)?;
    let s: Snapshot = serde_json::from_slice(&raw).map_err(|_| "Cópia inválida ou incompleta.")?;
    if s.version != 1
        || s.sha256 != checksum(&s.records)?
        || s.records.iter().any(|(k, r)| {
            favorites::normalized_mac(k).as_ref() != Some(k)
                || (!r.ip.is_empty() && r.ip.parse::<std::net::Ipv4Addr>().is_err())
                || r.moves.len() > 100
        })
    {
        return Err("Versão, integridade ou identidade inválida. Cópia recusada.".into());
    }
    Ok(s)
}
fn current(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_msg(e)),
    }
}
fn unique(dir: &Path, kind: &str, extension: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let date = activity::now().replace(':', "-");
    dir.join(format!(
        "{date}-{stamp}-{kind}-{}.{extension}",
        std::process::id()
    ))
}
fn write_new(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io_msg)?;
    f.write_all(data).and_then(|_| f.sync_all()).map_err(io_msg)
}
#[cfg(test)]
#[test]
fn restore_with_rollback_and_reject_changes() {
    let root = std::env::temp_dir().join(format!(
        "inventory-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let file = root.join("inventario.json");
    let mut inv = Inventory::load(file.clone());
    let mac = "02-00-00-00-00-01";
    let mut devices = [Device {
        ip: "10.0.0.1".into(),
        mac: mac.into(),
        model: "Cam".into(),
        source: "SDK".into(),
        web: String::new(),
        onvif: String::new(),
        outside: false,
        info: [("password".into(), "secret-test".into())].into(),
    }];
    inv.observe(&mut devices, None, "first");
    inv.records.get_mut(mac).unwrap().labels = Labels {
        alias: "Portão".into(),
        client: "Cliente A".into(),
        groups: "Entrada, Área externa".into(),
        site: "Loja".into(),
    };
    devices[0].ip = "10.0.0.2".into();
    inv.observe(&mut devices, None, "second");
    let original = inv.records.clone();
    let copy = inv.backup("manual").unwrap();
    let text = fs::read_to_string(&copy).unwrap();
    assert!(!text.contains("secret-test"));
    let bad = copy.with_file_name("corrupt.json");
    fs::write(&bad, text.replace("Portão", "Outro")).unwrap();
    assert!(inv.preview_restore(bad).is_err());
    inv.records.clear();
    inv.save();
    inv.preview_restore(copy.clone()).unwrap();
    fs::write(&file, "{ }").unwrap();
    assert!(inv.restore().is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "{ }");
    let mut inv = Inventory::load(file.clone());
    inv.preview_restore(copy.clone()).unwrap();
    inv.restore().unwrap();
    let restored = Inventory::load(file.clone());
    assert!(restored.records == original);
    assert_eq!(restored.records[mac].moves[0].from, "10.0.0.1");
    let dir = inv.backups.folder().unwrap();
    let rollback = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .contains("antes-de-restaurar")
        })
        .unwrap()
        .path();
    inv.preview_restore(rollback).unwrap();
    inv.restore().unwrap();
    assert!(inv.records.is_empty());
    fs::write(&file, "invalid").unwrap();
    let mut damaged = Inventory::load(file.clone());
    damaged.preview_restore(copy).unwrap();
    damaged.restore().unwrap();
    assert!(damaged.records == original);
    for e in fs::read_dir(&dir).unwrap().flatten() {
        fs::remove_file(e.path()).unwrap();
    }
    fs::remove_dir(dir).unwrap();
    fs::remove_file(file.with_extension("lock")).unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_dir(root).unwrap();
}
impl Inventory {
    fn backup(&self, kind: &str) -> Result<PathBuf, String> {
        let dir = self.backups.folder()?;
        fs::create_dir_all(&dir).map_err(io_msg)?;
        let file = unique(&dir, kind, "json");
        let s = Snapshot {
            version: 1,
            created: activity::now(),
            sha256: checksum(&self.records)?,
            records: self.records.clone(),
        };
        let tmp = file.with_extension("tmp");
        write_new(
            &tmp,
            &serde_json::to_vec(&s).map_err(|_| "Falha ao preparar cópia.")?,
        )?;
        read(&tmp)?;
        fs::rename(tmp, &file).map_err(io_msg)?;
        Ok(file)
    }
    fn preview_restore(&mut self, file: PathBuf) -> Result<(), String> {
        self.backups.preview = None;
        let snapshot = read(&file)?;
        let state = current(self.backups.file.as_ref().ok_or("Pasta indisponível.")?)?;
        if self.path.is_some() && state != self.revision {
            return Err("Outra janela alterou o inventário. Reabra antes de restaurar.".into());
        }
        self.backups.preview = Some((file, snapshot, state));
        Ok(())
    }
    fn restore(&mut self) -> Result<(), String> {
        let (file, preview, previous) = self
            .backups
            .preview
            .take()
            .ok_or("Revise a cópia antes de confirmar.")?;
        let snapshot = read(&file)?;
        if snapshot.sha256 != preview.sha256 {
            return Err("A cópia mudou após a prévia. Revise novamente.".into());
        }
        let path = self.backups.file.clone().ok_or("Pasta indisponível.")?;
        let _guard = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(path.with_extension("lock"))
            .map_err(|_| "Inventário em uso. Tente novamente.")?;
        if current(&path)? != previous {
            return Err("O inventário mudou após a prévia. Reabra antes de restaurar.".into());
        }
        let dir = self.backups.folder()?;
        if self.path.is_none() {
            if let Some(raw) = &previous {
                write_new(&unique(&dir, "original", "invalid"), raw)?;
            }
        }
        self.backup("antes-de-restaurar")?;
        let data =
            serde_json::to_vec(&snapshot.records).map_err(|_| "Erro ao preparar a restauração.")?;
        let temp = unique(&dir, "restauracao", "tmp");
        write_new(&temp, &data)?;
        fs::rename(&temp, &path).map_err(io_msg)?;
        self.path = Some(path);
        self.records = snapshot.records;
        self.revision = Some(data);
        self.warning.clear();
        self.choices = None;
        self.set_profile(self.profile.clone());
        Ok(())
    }
    pub(super) fn backup_ui(&mut self, ui: &mut egui::Ui, enabled: bool) -> bool {
        let mut done = false;
        ui.collapsing("Backup e restauração do inventário",|ui|{
            caption(ui,"Todos os clientes, apelidos, grupos e trocas de IP. Não inclui senhas, perfis de busca, favoritos, operações ou relatórios. A restauração substitui apenas o inventário local.");
            let Ok(dir)=self.backups.folder() else{caption(ui,"Pasta local indisponível.");return};
            ui.horizontal_wrapped(|ui|{
                if primary(ui,"Criar cópia local",!self.records.is_empty()){
                    self.backups.notice=match self.backup("manual"){Ok(_)=>"Cópia salva e verificada.".into(),Err(e)=>e};
                }
                if ui.button("Copiar caminho da pasta").clicked(){ui.ctx().copy_text(dir.display().to_string());}
            });
            if !enabled{caption(ui,"Conclua a operação ou a confirmação pendente antes de restaurar.");}
            if !self.backups.notice.is_empty(){ui.label(&self.backups.notice);}
            if self.backups.preview.is_none(){
                let mut files=fs::read_dir(dir).into_iter().flatten().flatten().map(|e|e.path()).filter(|p|p.extension().is_some_and(|e|e=="json")).collect::<Vec<_>>();
                files.sort();files.reverse();
                if files.is_empty(){caption(ui,"Nenhuma cópia disponível.");}
                egui::ScrollArea::vertical().id_salt("backups").max_height(148.).show(ui,|ui|{
                    for path in files{
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(enabled,egui::Button::new("Revisar")).clicked(){
                                self.backups.notice=self.preview_restore(path.clone()).err().unwrap_or_default();
                            }
                            ui.label(path.file_name().unwrap().to_string_lossy());
                        });
                    }
                });
            }else if let Some((_,s,_))=&self.backups.preview{
                let added=s.records.keys().filter(|k|!self.records.contains_key(*k)).count();
                let removed=self.records.keys().filter(|k|!s.records.contains_key(*k)).count();
                let updated=s.records.iter().filter(|(k,r)|self.records.get(*k).is_some_and(|old|old!=*r)).count();
                ui.strong(format!("{} · {} cadastros · {added} novos · {updated} alterados · {removed} removidos",s.created,s.records.len()));
                ui.colored_label(NEW_DEVICE,"O estado atual será copiado antes da substituição. A busca será limpa.");
                ui.horizontal_wrapped(|ui|{
                    if primary(ui,"Confirmar restauração",enabled){
                        match self.restore(){Ok(())=>{done=true;self.backups.notice="Inventário restaurado.".into();},Err(e)=>self.backups.notice=e}
                    }
                    if ui.button("Cancelar").clicked(){self.backups.preview=None;}
                });
            }
        });
        done
    }
}
