use super::*;
mod coverage;

#[derive(Default)]
pub(super) struct Library {
    open: bool,
    pub(super) running: bool,
    pub(super) exporting: bool,
    total: Option<usize>,
    page: usize,
    names: std::collections::HashSet<String>,
    rows: Vec<Value>,
    pub(super) next: String,
    folder: String,
    query: String,
    issues: bool,
    repeated: bool,
    group: Option<usize>,
    duplicates: Duplicates,
    coverage: coverage::Coverage,
    reference: Option<usize>,
}

fn field<'a>(r: &'a Value, key: &str) -> &'a str {
    r[key].as_str().unwrap_or("")
}
fn matches(row: &Value, query: &str, issues: bool) -> bool {
    let r = &row["receipt"];
    (!issues || r.is_null())
        && (query.is_empty()
            || field(row, "name").to_lowercase().contains(query)
            || ["model", "serial", "firmware", "method", "created"]
                .iter()
                .any(|key| field(r, key).to_lowercase().contains(query)))
}
#[derive(Default)]
struct Duplicates {
    // First loaded row identifies a group for the lifetime of this scan.
    first: std::collections::HashMap<(String, String, String, u64, String), usize>,
    groups: Vec<Option<usize>>,
    counts: std::collections::HashMap<usize, usize>,
    repeated_groups: usize,
    repeated_files: usize,
}

impl Duplicates {
    fn push(&mut self, row: &Value) {
        let r = &row["receipt"];
        let model = field(r, "model").trim();
        let serial = field(r, "serial").trim();
        let method = field(r, "method").trim();
        if model.is_empty()
            || serial.is_empty()
            || method.is_empty()
            || !review::valid_file(&json!({"artifact":r}))
        {
            self.groups.push(None);
            return;
        }
        let key = (
            model.to_owned(),
            serial.to_ascii_uppercase(),
            method.to_owned(),
            r["size"].as_u64().unwrap(),
            field(r, "sha256").to_ascii_lowercase(),
        );
        let id = *self.first.entry(key).or_insert(self.groups.len() + 1);
        self.groups.push(Some(id));
        let count = self.counts.entry(id).or_default();
        *count += 1;
        if *count == 2 {
            self.repeated_groups += 1;
            self.repeated_files += 2;
        } else if *count > 2 {
            self.repeated_files += 1;
        }
    }

    fn group(&self, index: usize) -> Option<(usize, usize)> {
        let id = (*self.groups.get(index)?)?;
        let count = *self.counts.get(&id)?;
        (count > 1).then_some((id, count))
    }
}

fn compare(a: &Value, b: &Value) -> &'static str {
    if field(a, "serial").trim().is_empty()
        || field(a, "model").trim().is_empty()
        || !field(a, "serial").eq_ignore_ascii_case(field(b, "serial"))
        || a["model"] != b["model"]
    {
        "Modelo ou série sem correspondência."
    } else if a["sha256"] == b["sha256"] {
        "Conteúdo idêntico à referência."
    } else if a["method"] != b["method"] {
        "Métodos diferentes. Os formatos podem variar."
    } else {
        "Conteúdo diferente. O hash não identifica quais parâmetros mudaram."
    }
}
impl Library {
    pub(super) fn progress(&mut self, ui: &mut egui::Ui) {
        if let Some(total) = self.total {
            ui.label(format!("{} de {} arquivos", self.rows.len(), total));
        }
        if self.running && ui.button("Pausar").clicked() {
            self.running = false;
        }
        if !self.running {
            ui.label("Pausa ao finalizar a página atual.");
        }
    }
    fn visible(&self, index: usize, query: &str) -> bool {
        let group = self.duplicates.group(index);
        matches(&self.rows[index], query, self.issues)
            && (!self.repeated || group.is_some())
            && self.group.is_none_or(|id| group.is_some_and(|g| g.0 == id))
    }
    fn show_group(&mut self, id: usize) {
        self.group = Some(id);
        self.issues = false;
        self.repeated = true;
        self.query.clear();
        self.page = 0;
    }
    fn report(&self) -> (String, usize) {
        let query = self.query.trim().to_lowercase();
        let mut text=String::from("\u{feff}Consulta;Arquivo;Situação;Modelo;Série;Hardware;Firmware;Método;Criação UTC;Bytes;SHA-256;Grupo na consulta;Cópias no grupo\r\n");
        let mut n = 0;
        for (i, row) in self
            .rows
            .iter()
            .enumerate()
            .filter(|(i, _)| self.visible(*i, &query))
        {
            let (id, copies) = self
                .duplicates
                .group(i)
                .map(|(id, n)| (id.to_string(), n.to_string()))
                .unwrap_or_default();
            let r = &row["receipt"];
            let bytes = r["size"]
                .as_u64()
                .map(|x| x.to_string())
                .unwrap_or_default();
            let fields = [
                if self.next.is_empty() {
                    "Completa"
                } else {
                    "Parcial"
                },
                field(row, "name"),
                if r.is_null() {
                    "Não verificado"
                } else {
                    "Verificado"
                },
                field(r, "model"),
                field(r, "serial"),
                field(r, "hardware"),
                field(r, "firmware"),
                field(r, "method"),
                field(r, "created"),
                &bytes,
                field(r, "sha256"),
                &id,
                &copies,
            ];
            text.push_str(&fields.map(activity::csv_value).join(";"));
            text.push_str("\r\n");
            n += 1;
        }
        (text, n)
    }

    pub(super) fn receive(&mut self, data: Value) -> Result<String, String> {
        let rows = data["rows"]
            .as_array()
            .ok_or("Lista de backups indisponível.")?;
        let next = data["next"].as_str().ok_or("Página inválida.")?;
        if rows.len() > 24
            || (!next.is_empty() && (rows.is_empty() || next == self.next))
            || rows.iter().any(|row| {
                let r = &row["receipt"];
                field(row, "name").is_empty()
                    || row.get("receipt").is_none()
                    || (!r.is_null()
                        && (!review::valid_file(&json!({"artifact":r}))
                            || field(r, "file").is_empty()))
            })
        {
            return Err("Página de backups inválida. Atualize a biblioteca.".into());
        }
        let total = data["total"].as_u64().map(|x| x as usize);
        if let Some(n) = total {
            let loaded = self.rows.len() + rows.len();
            let mut seen = std::collections::HashSet::new();
            if self.total.is_some_and(|t| t != n)
                || loaded > n
                || (loaded == n) != next.is_empty()
                || (!next.is_empty() && rows.last().is_none_or(|r| field(r, "name") != next))
                || rows.iter().any(|r| {
                    let name = field(r, "name");
                    self.names.contains(name) || !seen.insert(name)
                })
            {
                return Err("A pasta mudou durante a consulta. Atualize a biblioteca.".into());
            }
        }
        self.total = total;
        self.folder = field(&data, "folder").to_owned();
        self.next = next.to_owned();
        for row in rows {
            if self.names.insert(field(row, "name").to_owned()) {
                self.duplicates.push(row);
                self.rows.push(row.clone());
            }
        }
        if self.next.is_empty() {
            self.running = false;
        }
        let issues = self.rows.iter().filter(|r| r["receipt"].is_null()).count();
        Ok(format!(
            "{} · {} arquivos · {} pendências",
            if self.next.is_empty() {
                "Consulta completa"
            } else {
                "Consulta parcial"
            },
            self.rows.len(),
            issues
        ))
    }
    fn reset(&mut self) {
        self.rows.clear();
        self.names.clear();
        self.duplicates = Duplicates::default();
        self.group = None;
        self.page = 0;
        self.total = None;
        self.running = true;
        self.reference = None;
        self.next.clear();
        self.folder.clear();
    }
}
impl App {
    pub(super) fn library_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let idle = self.busy.is_empty();
        let lib = &mut self.backups;
        if !lib.open {
            if self
                .chosen
                .and_then(|i| self.devices.get(i))
                .is_some_and(|d| !self.maintenance.is_menu(d.detail("initialization")))
            {
                return false;
            }
            if ui
                .add_enabled(idle, egui::Button::new("Biblioteca de backups"))
                .clicked()
            {
                *lib = Library {
                    open: true,
                    running: true,
                    ..Default::default()
                };
                self.request("backup_library");
                return true;
            }
            return false;
        }
        let mut fetch = false;
        let mut export = false;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Backups de câmeras");
            if ui.add_enabled(idle, egui::Button::new("Voltar")).clicked() {
                *lib = Default::default();
            }
            if ui
                .add_enabled(idle, egui::Button::new("Atualizar"))
                .clicked()
            {
                lib.reset();
                fetch = true;
            }
            if !lib.folder.is_empty() && ui.button("Copiar pasta").clicked() {
                ui.ctx().copy_text(lib.folder.clone());
            }
        });
        if !lib.open {
            return true;
        }
        caption(ui,"Cópias locais desta conta do Windows, por modificação mais recente. A verificação de integridade não comprova a restauração.");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut lib.coverage.open, false, "Arquivos");
            ui.selectable_value(&mut lib.coverage.open, true, "Cobertura da descoberta");
        });
        if lib.coverage.open {
            if !lib.next.is_empty()
                && ui
                    .add_enabled(idle, egui::Button::new("Retomar consulta"))
                    .clicked()
            {
                lib.running = true;
                fetch = true;
            }
            let full = lib.next.is_empty() && !lib.folder.is_empty() && !lib.running;
            let csv = lib
                .coverage
                .ui(ui, &self.devices, &lib.rows, full, idle && !fetch);
            if fetch {
                self.request("backup_library");
            } else if let Some((text, n)) = csv {
                lib.exporting = true;
                self.export_catalog(text, n);
            }
            return true;
        }
        let before = (lib.query.clone(), lib.issues, lib.repeated, lib.group);
        let serial = self
            .chosen
            .and_then(|i| self.devices.get(i))
            .filter(|d| !d.blocked())
            .map(|d| d.detail("serial").trim())
            .unwrap_or("");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut lib.query)
                    .desired_width(ui.available_width().min(300.))
                    .hint_text("Modelo, série, firmware, data ou método"),
            );
            if !serial.is_empty() && ui.button("Usar série selecionada").clicked() {
                lib.query = serial.into();
            }
            if ui.checkbox(&mut lib.issues, "Só pendências").changed() {
                lib.repeated = false;
                lib.group = None;
            }
            if ui.checkbox(&mut lib.repeated, "Só repetidas").changed() {
                lib.issues = false;
                lib.group = None;
            }
            if ui.button("Limpar filtros").clicked() {
                lib.query.clear();
                lib.issues = false;
                lib.repeated = false;
                lib.group = None;
            }
        });
        if let Some(id) = lib.group {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Grupo {id}"));
                if ui.button("Todos os grupos").clicked() {
                    lib.group = None;
                }
            });
        }
        if before.0 != lib.query
            || before.1 != lib.issues
            || before.2 != lib.repeated
            || before.3 != lib.group
        {
            lib.page = 0;
        }
        let q = lib.query.trim().to_lowercase();
        let issues = lib
            .rows
            .iter()
            .filter(|row| row["receipt"].is_null())
            .count();
        let visible: Vec<_> = (0..lib.rows.len())
            .filter(|&i| lib.visible(i, &q))
            .collect();
        let count = visible.len();
        if lib.repeated || lib.duplicates.repeated_groups > 0 {
            caption(ui,&format!("Na consulta · {} arquivos em {} grupos com mesmo modelo, série, método, tamanho e SHA-256.",lib.duplicates.repeated_files,lib.duplicates.repeated_groups));
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{count} de {} arquivos carregados", lib.rows.len()));
            ui.label(format!("{issues} pendências"));
            if !lib.next.is_empty() && ui.add_enabled(idle, egui::Button::new("Retomar")).clicked()
            {
                lib.running = true;
                fetch = true;
            }
            if ui
                .add_enabled(idle && count > 0, egui::Button::new("Exportar CSV"))
                .on_hover_text(
                    "Exportar todos os resultados filtrados, incluindo série e nome do arquivo.",
                )
                .clicked()
            {
                export = true;
            }
            if self.busy == "backup_library" {
                ui.spinner();
                ui.label("Verificando…");
            }
        });
        if !lib.next.is_empty() {
            caption(
                ui,
                "Resultado parcial. Os filtros e o CSV incluem apenas os arquivos já consultados.",
            );
        }
        const PAGE: usize = 24;
        let pages = count.div_ceil(PAGE);
        lib.page = lib.page.min(pages.saturating_sub(1));
        if pages > 1 {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(lib.page > 0, egui::Button::new("Anterior"))
                    .clicked()
                {
                    lib.page -= 1;
                }
                ui.label(format!("Página {} de {}", lib.page + 1, pages));
                if ui
                    .add_enabled(lib.page + 1 < pages, egui::Button::new("Próxima"))
                    .clicked()
                {
                    lib.page += 1;
                }
            });
        }
        if let Some(i) = lib.reference {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Referência · {}", field(&lib.rows[i], "name")));
                if ui.button("Remover referência").clicked() {
                    lib.reference = None;
                }
            });
        }
        if count == 0 && idle && !fetch {
            caption(
                ui,
                if lib.folder.is_empty() {
                    "Consulta indisponível. Tente atualizar."
                } else if lib.rows.is_empty() {
                    "Nenhuma cópia .debackup na pasta local."
                } else {
                    "Nenhum resultado entre os arquivos carregados."
                },
            );
        }
        let mut show = None;
        for &i in visible.iter().skip(lib.page * PAGE).take(PAGE) {
            let row = &lib.rows[i];
            let r = &row["receipt"];
            ui.separator();
            if r.is_null() {
                ui.colored_label(
                    Color32::DARK_RED,
                    "Não verificado · arquivo inválido ou inacessível nesta conta",
                );
                ui.add(egui::Label::new(field(row, "name")).wrap().selectable(true));
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(field(r, "model"));
                ui.label(format!("Série {}", field(r, "serial")));
                ui.colored_label(DARK_GREEN, format!("Verificado · {}", field(r, "method")));
            });
            if let Some((id, n)) = lib.duplicates.group(i) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Grupo {id} · {n} cópias"));
                    if lib.group.is_none()
                        && ui
                            .button("Ver grupo")
                            .on_hover_text(
                                "Limpar a pesquisa e mostrar todos os arquivos deste grupo.",
                            )
                            .clicked()
                    {
                        show = Some(id);
                    }
                });
            }
            let date = field(r, "created");
            ui.label(format!(
                "{} UTC · Firmware {} · {} bytes",
                date.get(..19).unwrap_or(date).replace('T', " "),
                field(r, "firmware"),
                r["size"]
            ));
            if let Some(idx) = lib.reference {
                if i != idx {
                    caption(ui, compare(&lib.rows[idx]["receipt"], r));
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(lib.reference == Some(i), "Referência")
                    .clicked()
                {
                    lib.reference = if lib.reference == Some(i) {
                        None
                    } else {
                        Some(i)
                    };
                }
                if ui.button("Copiar caminho").clicked() {
                    ui.ctx().copy_text(field(r, "file").into());
                }
            });
            ui.push_id(field(row, "name"), |ui| {
                ui.collapsing("Detalhes", |ui| {
                    ui.label(format!("Hardware {}", field(r, "hardware")));
                    ui.add(egui::Label::new(field(r, "file")).wrap().selectable(true));
                    ui.add(
                        egui::Label::new(format!("SHA-256 {}", field(r, "sha256")))
                            .wrap()
                            .selectable(true),
                    );
                })
            });
        }
        if let Some(id) = show {
            lib.show_group(id);
        }
        if fetch {
            self.request("backup_library");
        } else if export {
            let (text, n) = lib.report();
            lib.exporting = true;
            self.export_catalog(text, n);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Value {
        json!({"name":"entry.debackup","receipt":{"serial":"Demo123","method":"SDK","file":"entry.debackup","model":"A","size":77,"sha256":"b".repeat(64)}})
    }
    #[test]
    fn paging_and_filters() {
        let mut l = Library::default();
        let page = json!({"rows":[sample(),{"name":"bad.debackup","receipt":null}],"next":"bad.debackup","folder":"local"});
        l.receive(page.clone()).unwrap();
        assert!(l.receive(page).is_err());
        assert!(matches(&l.rows[0], "demo", false));
        assert!(!matches(&l.rows[0], "", true));
        assert!(matches(&l.rows[1], "bad", true));
        assert!(l
            .receive(json!({"rows":[{"name":"x","receipt":{}}],"next":""}))
            .is_err());
        l.receive(json!({"rows":[sample()],"next":"","folder":"local"}))
            .unwrap();
        assert_eq!(l.rows.len(), 2);
        l.reference = Some(1);
        l.reset();
        assert!(l.reference.is_none() && l.rows.is_empty());
    }
    #[test]
    fn compare_only_same_camera() {
        let a = sample()["receipt"].clone();
        let mut b = a.clone();
        assert!(compare(&a, &b).contains("idêntico"));
        b["sha256"] = json!("a".repeat(64));
        assert!(compare(&a, &b).contains("diferente"));
        b["method"] = json!("CGI");
        assert!(compare(&a, &b).contains("Métodos"));
        b["serial"] = json!("other");
        assert!(compare(&a, &b).contains("sem correspondência"));
    }

    #[test]
    fn auto_scan_pause_resume() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        app.backups.reset();
        app.request("backup_library");
        assert_eq!(rx.try_recv().unwrap()["file"], "");
        let page = |name: &str, next: &str| Reply {
            op: "backup_library".into(),
            result: Ok(
                json!({"rows":[{"name":name,"receipt":null}],"total":3,"next":next,"folder":"local"}),
            ),
        };
        app.receive(page("a", "a")).unwrap();
        assert_eq!(rx.try_recv().unwrap()["file"], "a");
        app.backups.running = false;
        app.receive(page("b", "b")).unwrap();
        assert!(rx.try_recv().is_err() && app.busy.is_empty());
        assert!(app.backups.report().0.contains("Parcial"));
        app.backups.running = true;
        app.request("backup_library");
        assert_eq!(rx.try_recv().unwrap()["file"], "b");
        app.receive(page("c", "")).unwrap();
        assert_eq!(app.backups.report().1, 3);
        assert!(app.backups.report().0.contains("Completa"));
        assert!(!app.backups.running && app.busy.is_empty() && rx.try_recv().is_err());
    }
    #[test]
    fn report_all_pages_and_filtered_issues() {
        let mut l = Library::default();
        let mut rows = vec![];
        for i in 0..24 {
            let mut r = sample();
            r["name"] = json!(i.to_string());
            r["receipt"]["file"] = json!("private");
            rows.push(r);
        }
        l.receive(json!({"rows":rows,"next":"23","total":25}))
            .unwrap();
        assert!(l
            .receive(json!({"rows":[sample()],"next":"","total":26}))
            .is_err());
        assert!(l
            .receive(json!({"rows":[{"name":"0","receipt":null}],"next":"","total":25}))
            .is_err());
        l.receive(json!({"rows":[{"name":"=bad.debackup","receipt":null}],"next":"","total":25}))
            .unwrap();
        let (csv, n) = l.report();
        assert_eq!(n, 25);
        assert!(csv.contains("'=bad.debackup") && !csv.contains("private"));
        l.issues = true;
        assert_eq!(l.report().1, 1);
        l.issues = false;
        l.query = "DEMO".into();
        assert_eq!(l.report().1, 24);
        l.query = "bad".into();
        assert_eq!(l.report().1, 1);
    }
    #[test]
    fn offline_library() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        app.backups.open = true;
        app.request("backup_library");
        assert_eq!(
            rx.try_recv().unwrap(),
            json!({"op":"backup_library","file":""})
        );
        app.backups
            .receive(json!({"rows":[sample()],"next":"","folder":"local"}))
            .unwrap();
        let ctx = egui::Context::default();
        for w in [310., 800.] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, 570.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.maintenance_ui(ui);
                    });
                },
            );
        }
    }
    #[test]
    fn repeated_across_pages_and_group_export() {
        let mut l = Library::default();
        l.repeated = true;
        l.receive(json!({"rows":[sample()],"next":"entry.debackup","total":3}))
            .unwrap();
        assert_eq!(l.report().1, 0);
        let mut next = sample();
        next["name"] = json!("second.debackup");
        next["receipt"]["serial"] = json!("demo123");
        next["receipt"]["sha256"] = json!("B".repeat(64));
        l.receive(json!({"rows":[next],"next":"second.debackup","total":3}))
            .unwrap();
        assert_eq!(l.duplicates.group(0), Some((1, 2)));
        assert!(l.report().0.contains("Parcial"));
        l.receive(json!({"rows":[{"name":"bad","receipt":null}],"next":"","total":3}))
            .unwrap();
        l.query = "second".into();
        assert_eq!(l.report().1, 1);
        l.page = 9;
        l.show_group(1);
        assert_eq!(l.page, 0);
        let (csv, n) = l.report();
        assert_eq!(n, 2);
        assert_eq!(csv.matches(";\"1\";\"2\"\r\n").count(), 2);
        assert!(!csv.contains("bad"));
        l.reset();
        assert!(l.group.is_none() && l.duplicates.groups.is_empty());
    }
    #[test]
    fn matching_bytes_require_same_source_and_identity() {
        let mut index = Duplicates::default();
        index.push(&sample());
        for (key, value) in [
            ("model", json!("B")),
            ("serial", json!("")),
            ("serial", json!("Other")),
            ("method", json!("ONVIF")),
            ("size", json!(78)),
            ("sha256", json!("a".repeat(64))),
        ] {
            let mut r = sample();
            r["receipt"][key] = value;
            index.push(&r);
        }
        assert_eq!(index.repeated_groups, 0);
        index.push(&sample());
        index.push(&sample());
        assert_eq!((index.repeated_groups, index.repeated_files), (1, 3));
    }
}
