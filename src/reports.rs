use super::*;
use std::{
    fs, io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) type Row = [String; 13];
const HEADER:&str="\u{feff}Horário local;Operação;IP;MAC;Modelo;Série;Protocolo;Resultado;Observação;Apelido;Cliente;Local;Grupos\r\n";
pub(super) fn csv(rows: &[Row]) -> (String, usize) {
    let mut out = String::from(HEADER);
    for row in rows {
        out.push_str(
            &row.iter()
                .map(|v| activity::csv_value(v))
                .collect::<Vec<_>>()
                .join(";"),
        );
        out.push_str("\r\n");
    }
    (out, rows.len())
}
#[derive(Deserialize, serde::Serialize)]
struct Report {
    created: String,
    updated: u64,
    finished: bool,
    rows: Vec<Row>,
}
fn clock() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}
fn lock(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path.with_extension("active"))
}
fn store(path: &Path, report: &Report) -> io::Result<()> {
    use io::Write;
    let temp = path.with_extension("tmp");
    let mut f = fs::File::create(&temp)?;
    f.write_all(&serde_json::to_vec(report)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(temp, path)
}
pub(super) struct Journal {
    path: PathBuf,
    created: String,
    _guard: fs::File,
}
impl Journal {
    pub(super) fn write(
        slot: &mut Option<Self>,
        root: Option<&Path>,
        rows: Vec<Row>,
        finished: bool,
    ) -> io::Result<()> {
        let Some(root) = root else {
            if cfg!(test) {
                return Ok(());
            }
            return Err(io::ErrorKind::NotFound.into());
        };
        if slot.is_none() {
            fs::create_dir_all(root)?;
            let path = root.join(format!(
                "{}-{}.json",
                clock().as_nanos(),
                std::process::id()
            ));
            let guard = lock(&path)?;
            if path.exists() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            *slot = Some(Self {
                path,
                created: activity::now(),
                _guard: guard,
            });
        }
        let s = slot.as_ref().unwrap();
        store(
            &s.path,
            &Report {
                created: s.created.clone(),
                updated: clock().as_secs(),
                finished,
                rows,
            },
        )?;
        if finished {
            *slot = None;
        }
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct Archive {
    pub(super) root: Option<PathBuf>,
    entries: Vec<(PathBuf, Report, bool)>,
    selected: Option<PathBuf>,
    client: String,
    remove: bool,
    days: u32,
    draft: u32,
    confirm_days: bool,
    warning: String,
    loaded: bool,
}
impl Report {
    fn filtered(&self, client: &str) -> Vec<Row> {
        self.rows
            .iter()
            .filter(|row| client.is_empty() || row[10] == client)
            .cloned()
            .collect()
    }
}
impl Archive {
    pub(super) fn open(path: Option<&Path>) -> Self {
        let root = path.map(|p| p.with_extension("lotes"));
        let mut a = Self {
            root,
            ..Default::default()
        };
        if let Some(root) = &a.root {
            a.days = fs::read_to_string(root.join("retencao.txt"))
                .ok()
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|v| [30, 90, 180, 365].contains(v))
                .unwrap_or(0);
        }
        a.draft = a.days;
        a
    }
    pub(super) fn changed(&mut self) {
        self.loaded = false;
    }
    fn refresh(&mut self) {
        self.loaded = true;
        self.entries.clear();
        self.warning.clear();
        let Some(root) = &self.root else { return };
        // Read the current policy again so another window can disable expiration.
        self.days = fs::read_to_string(root.join("retencao.txt"))
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|v| [30, 90, 180, 365].contains(v))
            .unwrap_or(0);
        if !self.confirm_days {
            self.draft = self.days;
        }
        let paths = match fs::read_dir(root) {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(_) => {
                self.warning = "Não foi possível abrir a pasta de lotes.".into();
                return;
            }
        };
        for entry in paths.flatten() {
            let path = entry.path();
            if path.extension().and_then(|v| v.to_str()) != Some("json")
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            let guard = lock(&path).ok();
            let Ok(mut r) = fs::read(&path)
                .and_then(|data| serde_json::from_slice::<Report>(&data).map_err(Into::into))
            else {
                self.warning = "Relatório ilegível preservado no disco.".into();
                continue;
            };
            if r.rows.is_empty() {
                continue;
            }
            if self.days > 0
                && r.finished
                && guard.is_some()
                && clock().as_secs().saturating_sub(r.updated) >= self.days as u64 * 86400
            {
                if fs::remove_file(&path).is_ok() {
                    drop(guard);
                    let _ = fs::remove_file(path.with_extension("active"));
                    continue;
                }
                self.warning = "Não foi possível remover um relatório vencido.".into();
            }
            let active = guard.is_none();
            if !r.finished && !active {
                for row in &mut r.rows {
                    match row[7].as_str() {
                        "Em execução" | "Aguardando retorno" => {
                            row[7] = "Sem confirmação".into();
                            row[8] =
                                "Interrupção durante a operação. Confira o equipamento.".into();
                        }
                        "Aprovada" => {
                            row[7] = "Não enviada".into();
                            row[8] = "Interrompida antes do envio".into();
                        }
                        _ => {}
                    }
                }
            }
            self.entries.push((path, r, active));
        }
        self.entries.sort_by(|a, b| b.0.cmp(&a.0));
    }
    fn delete(&mut self, path: &Path) -> io::Result<()> {
        let guard = lock(path)?;
        fs::remove_file(path)?;
        drop(guard);
        let _ = fs::remove_file(path.with_extension("active"));
        self.selected = None;
        self.remove = false;
        self.refresh();
        Ok(())
    }
    fn ui(&mut self, ui: &mut egui::Ui) -> Option<(String, usize)> {
        if !self.loaded {
            self.refresh();
        }
        let mut export = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Atualizar relatórios").clicked() {
                self.refresh();
            }
            ui.label("Manter finalizados");
            egui::ComboBox::from_id_salt("keep")
                .selected_text(if self.draft == 0 {
                    "Sempre".into()
                } else {
                    format!("{} dias", self.draft)
                })
                .show_ui(ui, |ui| {
                    for n in [0, 30, 90, 180, 365] {
                        if ui
                            .selectable_value(
                                &mut self.draft,
                                n,
                                if n == 0 {
                                    "Sempre".into()
                                } else {
                                    format!("{n} dias")
                                },
                            )
                            .changed()
                        {
                            self.confirm_days = true;
                        }
                    }
                });
        });
        if self.confirm_days {
            caption(ui,"Aplicar a retenção pode excluir relatórios finalizados antigos. Lotes interrompidos são preservados.");
            if ui.button("Cancelar mudança de prazo").clicked() {
                self.draft = self.days;
                self.confirm_days = false;
            }
            if ui.button("Aplicar retenção").clicked() {
                if self.root.as_ref().is_some_and(|root| {
                    fs::create_dir_all(root)
                        .and_then(|_| fs::write(root.join("retencao.txt"), self.draft.to_string()))
                        .is_ok()
                }) {
                    self.days = self.draft;
                    self.confirm_days = false;
                    self.refresh();
                } else {
                    self.warning = "Falha ao salvar o prazo.".into();
                }
            }
        }
        if !self.warning.is_empty() {
            ui.colored_label(Color32::DARK_RED, &self.warning);
        }
        if self.entries.is_empty() {
            caption(ui, "Nenhum lote salvo neste perfil.");
            return None;
        }
        let clients = self
            .entries
            .iter()
            .flat_map(|(_, r, _)| r.rows.iter().map(|v| v[10].as_str()))
            .filter(|c| !c.is_empty())
            .collect::<std::collections::BTreeSet<_>>();
        egui::ComboBox::from_id_salt("report_customer")
            .selected_text(if self.client.is_empty() {
                "Todos os clientes"
            } else {
                &self.client
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.client, String::new(), "Todos os clientes");
                for c in clients {
                    ui.selectable_value(&mut self.client, c.to_owned(), c);
                }
            });
        egui::ScrollArea::vertical()
            .id_salt("journal")
            .max_height(156.)
            .show(ui, |ui| {
                for (path, r, active) in &self.entries {
                    let n = r
                        .rows
                        .iter()
                        .filter(|row| self.client.is_empty() || row[10] == self.client)
                        .count();
                    if n == 0 {
                        continue;
                    }
                    let status = if r.finished {
                        "Finalizado"
                    } else if *active {
                        "Em andamento"
                    } else {
                        "Interrompido"
                    };
                    if ui
                        .selectable_label(
                            self.selected.as_ref() == Some(path),
                            format!(
                                "{}  ·  {}  ·  {n} equipamentos  ·  {status}",
                                r.created, r.rows[0][1]
                            ),
                        )
                        .clicked()
                    {
                        self.selected = Some(path.clone());
                        self.remove = false;
                    }
                }
            });
        let Some(path) = self.selected.clone() else {
            return None;
        };
        let (_, r, active) = self.entries.iter().find(|e| e.0 == path)?;
        let rows = r.filtered(&self.client);
        if rows.is_empty() {
            return None;
        }
        if !r.finished && !active {
            ui.colored_label(NEW_DEVICE,"Lote interrompido. Confira os itens sem confirmação. Uma nova operação exige revisão na Central.");
        }
        egui::ScrollArea::vertical()
            .id_salt("journal_rows")
            .max_height(205.)
            .show(ui, |ui| {
                for row in &rows {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(&row[2]);
                        ui.label(&row[3]);
                        ui.label(&row[9]);
                        ui.label(&row[10]);
                        ui.strong(&row[7]);
                        caption(ui, &row[8]);
                    });
                }
            });
        ui.horizontal_wrapped(|ui| {
            if primary(ui, "Exportar seleção · CSV", true) {
                export = Some(csv(&rows));
            }
            if !active && ui.button("Excluir lote").clicked() {
                self.remove = true;
            }
        });
        if self.remove {
            ui.label("Excluir o relatório inteiro, incluindo clientes fora do filtro?");
            if ui.button("Confirmar exclusão do lote").clicked() && self.delete(&path).is_err() {
                self.warning = "Relatório em uso ou indisponível.".into();
            }
            if ui.button("Cancelar exclusão").clicked() {
                self.remove = false;
            }
        }
        export
    }
}
#[cfg(test)]
#[test]
fn reopen_filter_expire_and_delete() {
    let path = std::env::temp_dir().join(format!(
        "archive-{}-{}.json",
        std::process::id(),
        clock().as_nanos()
    ));
    let root = path.with_extension("lotes");
    let row = |client: &str, status: &str| {
        let mut r: Row = Default::default();
        r[10] = client.into();
        r[7] = status.into();
        r
    };
    let rows = vec![row("Cliente A", "Concluída"), row("Cliente B", "Aprovada")];
    let mut slot = None;
    Journal::write(&mut slot, Some(&root), rows.clone(), true).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    Journal::write(&mut slot, Some(&root), rows.clone(), false).unwrap();
    let mut open = Archive::open(Some(&path));
    open.refresh();
    assert_eq!(open.entries.len(), 2);
    let active = open.entries.iter().find(|e| e.2).unwrap().0.clone();
    assert!(open.delete(&active).is_err());
    drop(slot);
    let mut reopened = Archive::open(Some(&path));
    reopened.refresh();
    assert_eq!(reopened.entries.len(), 2);
    for (f, r, locked) in &mut reopened.entries {
        assert!(!*locked);
        if !r.finished {
            assert_eq!(r.rows[1][7], "Não enviada");
        }
        let (data, n) = csv(&r.filtered("Cliente A"));
        assert_eq!(n, 1);
        assert!(data.contains("Cliente A") && !data.contains("Cliente B"));
        r.updated = 1;
        store(f, r).unwrap();
    }
    fs::write(root.join("retencao.txt"), "30").unwrap();
    reopened.refresh();
    assert_eq!(reopened.entries.len(), 1);
    assert!(!reopened.entries[0].1.finished);
    reopened.delete(&active).unwrap();
    assert!(reopened.entries.is_empty());
    fs::remove_file(root.join("retencao.txt")).unwrap();
    fs::remove_dir(root).unwrap();
}
impl App {
    pub(super) fn reports_ui(&mut self, ui: &mut egui::Ui) {
        let mut export = None;
        egui::CollapsingHeader::new("Relatórios de lotes")
            .default_open(false)
            .show(ui, |ui| {
                export = self.activity.archive.ui(ui);
            });
        if let Some(rows) = export {
            self.activity.set_report(rows);
            self.request("export_csv");
        }
    }
}
