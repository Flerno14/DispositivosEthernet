use super::*;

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
    fn report(&self) -> (String, usize) {
        let query = self.query.trim().to_lowercase();
        let mut text=String::from("\u{feff}Consulta;Arquivo;Situação;Modelo;Série;Hardware;Firmware;Método;Criação UTC;Bytes;SHA-256\r\n");
        let mut n = 0;
        for row in self.rows.iter().filter(|r| matches(r, &query, self.issues)) {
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
        let before = (lib.query.clone(), lib.issues);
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
            ui.checkbox(&mut lib.issues, "Só pendências");
            if ui.button("Limpar filtros").clicked() {
                lib.query.clear();
                lib.issues = false;
            }
        });
        if before.0 != lib.query || before.1 != lib.issues {
            lib.page = 0;
        }
        let q = lib.query.trim().to_lowercase();
        let issues = lib
            .rows
            .iter()
            .filter(|row| row["receipt"].is_null())
            .count();
        let count = lib
            .rows
            .iter()
            .filter(|row| matches(row, &q, lib.issues))
            .count();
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
        for (i, row) in lib
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| matches(r, &q, lib.issues))
            .skip(lib.page * PAGE)
            .take(PAGE)
        {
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
}
