use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Coverage {
    pub open: bool,
    query: String,
    pending: bool,
    differences: bool,
    limit: u64,
    page: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Firmware {
    NoBackup,
    Partial,
    Missing,
    Historical,
    Same,
    Different,
}
impl Firmware {
    fn label(self) -> &'static str {
        match self {
            Self::NoBackup => "Sem cópia para comparar",
            Self::Partial => "Comparação pendente",
            Self::Missing => "Versão indisponível",
            Self::Historical => "Somente histórico",
            Self::Same => "Versões iguais",
            Self::Different => "Versões diferentes",
        }
    }
}

struct Entry<'a> {
    d: &'a Device,
    status: &'static str,
    latest: Option<&'a Value>,
    count: usize,
    days: Option<u64>,
    limit: u64,
    attention: bool,
    firmware: Firmware,
}

impl Entry<'_> {
    fn compare_firmware(&self, full: bool) -> Firmware {
        if !full {
            return Firmware::Partial;
        }
        let Some(r) = self.latest else {
            return Firmware::NoBackup;
        };
        let device = self.d.detail("firmware").trim();
        let backup = field(r, "firmware").trim();
        if device.is_empty()
            || backup.is_empty()
            || [device, backup].iter().any(|v| {
                matches!(
                    v.to_uppercase().as_str(),
                    "N/A"
                        | "NÃO INFORMADO"
                        | "NAO INFORMADO"
                        | "DESCONHECIDO"
                        | "NÃO DISPONÍVEL"
                        | "UNKNOWN"
                        | "-"
                        | "—"
                )
            })
        {
            return Firmware::Missing;
        }
        if self.d.detail("fw_state") != "Informado nesta leitura" {
            return Firmware::Historical;
        }
        if device.eq_ignore_ascii_case(backup) {
            Firmware::Same
        } else {
            Firmware::Different
        }
    }
    fn assess(&mut self, now: u64, limit: u64, full: bool) {
        self.firmware = self.compare_firmware(full);
        self.limit = limit;
        let Some(r) = self.latest else {
            return;
        };
        self.days = None;
        self.attention = true;
        let Some(t) = r["createdUnix"].as_u64() else {
            self.status = "Data de criação indisponível";
            return;
        };
        let Some(seconds) = now.checked_sub(t) else {
            self.status = "Data futura · conferir relógio";
            return;
        };
        let days = seconds / 86400;
        self.days = Some(days);
        if limit != 0 && days >= limit {
            self.status = if full {
                "Prazo atingido"
            } else {
                "Prazo a confirmar"
            };
        } else {
            self.attention = self.firmware == Firmware::Different;
            self.status = if limit == 0 {
                "Com cópia verificada"
            } else {
                "Dentro do prazo"
            };
        }
    }
}

fn key(s: &str) -> String {
    s.trim().to_ascii_uppercase()
}

fn collect<'a>(devices: &'a [Device], rows: &'a [Value], full: bool) -> Vec<Entry<'a>> {
    let mut identities = HashMap::new();
    for d in devices {
        *identities.entry(key(d.detail("serial"))).or_insert(0usize) += 1;
    }
    let mut receipts: HashMap<String, HashMap<String, (usize, &Value)>> = HashMap::new();
    for row in rows {
        let r = &row["receipt"];
        if r.is_null() {
            continue;
        }
        let serial = key(field(r, "serial"));
        let model = key(field(r, "model"));
        if serial.is_empty() || model.is_empty() {
            continue;
        }
        let entry = receipts
            .entry(serial)
            .or_default()
            .entry(model)
            .or_insert((0, r));
        entry.0 += 1;
        if field(r, "created") > field(entry.1, "created") {
            entry.1 = r;
        }
    }
    devices
        .iter()
        .filter(|d| d.has_video())
        .map(|d| {
            let serial = key(d.detail("serial"));
            let model = key(&d.model);
            let mut item = Entry {
                d,
                status: "",
                latest: None,
                count: 0,
                days: None,
                limit: 0,
                attention: true,
                firmware: Firmware::NoBackup,
            };
            item.status = if d.blocked() {
                "Identidade em conflito"
            } else if serial.is_empty() || model.is_empty() {
                "Identificação incompleta"
            } else if identities.get(&serial) != Some(&1) {
                "Série repetida na busca"
            } else if let Some(&(count, r)) =
                receipts.get(&serial).and_then(|models| models.get(&model))
            {
                item.count = count;
                item.latest = Some(r);
                item.attention = false;
                "Com cópia verificada"
            } else if !full {
                "Consulta pendente"
            } else if receipts.contains_key(&serial) {
                "Conferir modelo"
            } else {
                "Sem cópia verificada"
            };
            item
        })
        .collect()
}

fn report(rows: &[Entry<'_>], full: bool) -> String {
    let mut csv=String::from("\u{feff}Consulta;IP;MAC;Modelo;Série;Apelido;Cliente;Situação;Cópias verificadas;Última criação UTC;Método;Firmware da cópia;Dias completos;Prazo em dias;Firmware do equipamento;Estado da leitura;Origem da leitura;Data da leitura;Comparação de firmware\r\n");
    for row in rows {
        let d = row.d;
        let field_or_blank = |name| row.latest.map(|r| field(r, name)).unwrap_or("");
        let n = row.count.to_string();
        let fields = [
            if full { "Completa" } else { "Parcial" },
            &d.ip,
            &d.mac,
            &d.model,
            d.detail("serial"),
            d.detail("alias"),
            d.detail("client"),
            row.status,
            &n,
            field_or_blank("created"),
            field_or_blank("method"),
            field_or_blank("firmware"),
            &row.days.map(|v| v.to_string()).unwrap_or_default(),
            &if row.limit == 0 {
                String::new()
            } else {
                row.limit.to_string()
            },
            d.detail("firmware"),
            d.detail("fw_state"),
            d.detail("fw_source"),
            d.detail("fw_time"),
            row.firmware.label(),
        ];
        csv.push_str(&fields.map(activity::csv_value).join(";"));
        csv.push_str("\r\n");
    }
    csv
}

impl Coverage {
    fn filtered<'a>(&self, all: Vec<Entry<'a>>) -> Vec<Entry<'a>> {
        let q = self.query.trim().to_lowercase();
        all.into_iter()
            .filter(|item| {
                let d = item.d;
                (!self.pending || item.attention)
                    && (!self.differences || item.firmware == Firmware::Different)
                    && (q.is_empty()
                        || [
                            d.ip.as_str(),
                            d.mac.as_str(),
                            d.model.as_str(),
                            d.detail("serial"),
                            d.detail("alias"),
                            d.detail("client"),
                        ]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&q)))
            })
            .collect()
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        devices: &[Device],
        rows: &[Value],
        full: bool,
        idle: bool,
    ) -> Option<(String, usize)> {
        caption(ui,"Equipamentos com vídeo da última busca. A conferência usa a série e o modelo. A integridade local não comprova a restauração.");
        if !full {
            ui.colored_label(
                NEW_DEVICE,
                "Consulta parcial. Conclua a leitura para confirmar as pendências.",
            );
        }
        let mut all = collect(devices, rows, full);
        if all.is_empty() {
            caption(ui, "Faça uma busca que identifique equipamentos com vídeo.");
            return None;
        }
        let backed = all.iter().filter(|row| row.latest.is_some()).count();
        ui.strong(format!("{} de {} com cópia verificada", backed, all.len()));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("IP, MAC, modelo, série, apelido ou cliente")
                        .desired_width(ui.available_width().min(330.)),
                )
                .changed()
            {
                self.page = 0;
            }
            if ui.checkbox(&mut self.pending, "Só pendências").changed() {
                self.page = 0;
            }
            if ui
                .checkbox(&mut self.differences, "Só firmware divergente")
                .changed()
            {
                self.page = 0;
            }
            if ui.button("Limpar filtros").clicked() {
                self.differences = false;
                self.query.clear();
                self.pending = false;
                self.limit = 0;
                self.page = 0;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Revisar após");
            for (days, label) in [
                (0, "Sem prazo"),
                (7, "7 dias"),
                (30, "30 dias"),
                (90, "90 dias"),
            ] {
                if ui.selectable_value(&mut self.limit, days, label).changed() {
                    self.page = 0;
                }
            }
        });
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        for item in &mut all {
            item.assess(now, self.limit, full);
        }
        let pending = all.iter().filter(|item| item.attention).count();
        caption(ui,&format!("Pendências na busca · {pending} de {}. A idade usa dias completos desde a criação em UTC.",all.len()));
        let compared = all
            .iter()
            .filter(|item| matches!(item.firmware, Firmware::Same | Firmware::Different))
            .count();
        let differences = all
            .iter()
            .filter(|item| item.firmware == Firmware::Different)
            .count();
        caption(ui,&format!("Firmware · {compared} comparados · {differences} divergentes. Versões diferentes não comprovam incompatibilidade."));
        let list = self.filtered(all);
        if list.is_empty() {
            caption(ui, "Nenhum equipamento corresponde aos filtros.");
            return None;
        }
        const PAGE: usize = 20;
        let pages = list.len().div_ceil(PAGE);
        self.page = self.page.min(pages - 1);
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} equipamentos", list.len()));
            save = ui
                .add_enabled(idle, egui::Button::new("Exportar cobertura CSV"))
                .on_hover_text("Inclui a identificação e o cliente de todas as páginas filtradas.")
                .clicked();
            if pages > 1 {
                if ui
                    .add_enabled(self.page > 0, egui::Button::new("Anterior"))
                    .clicked()
                {
                    self.page -= 1;
                }
                ui.label(format!("{} de {pages}", self.page + 1));
                if ui
                    .add_enabled(self.page + 1 < pages, egui::Button::new("Próxima"))
                    .clicked()
                {
                    self.page += 1;
                }
            }
        });
        for item in list.iter().skip(self.page * PAGE).take(PAGE) {
            let d = item.d;
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&d.ip);
                ui.label(&d.model);
                ui.colored_label(
                    if !item.attention {
                        DARK_GREEN
                    } else {
                        NEW_DEVICE
                    },
                    item.status,
                );
            });
            ui.horizontal_wrapped(|ui| {
                for key in ["serial", "alias", "client"] {
                    let text = d.detail(key);
                    if !text.is_empty() {
                        ui.label(text);
                    }
                }
            });
            if let Some(r) = item.latest {
                ui.horizontal_wrapped(|ui| {
                    if item.firmware == Firmware::Different {
                        ui.colored_label(NEW_DEVICE, item.firmware.label());
                    } else {
                        ui.label(item.firmware.label());
                    }
                    if !d.detail("firmware").is_empty() {
                        let source = if d.detail("fw_state") == "Informado nesta leitura" {
                            "Leitura"
                        } else {
                            "Última conhecida"
                        };
                        ui.label(format!("{source} · {}", d.detail("firmware")));
                    }
                    if !field(r, "firmware").is_empty() {
                        ui.label(format!("Cópia · {}", field(r, "firmware")));
                    }
                });
                if let Some(days) = item.days {
                    caption(
                        ui,
                        &match days {
                            0 => "Há menos de 24 horas".into(),
                            1 => "Há 1 dia".into(),
                            n => format!("Há {n} dias"),
                        },
                    );
                }
                let created = field(r, "created");
                caption(
                    ui,
                    &format!(
                        "{} cópias · Mais recente na consulta · {} UTC · {}",
                        item.count,
                        created.get(..19).unwrap_or(created).replace('T', " "),
                        field(r, "method")
                    ),
                );
                if idle && !field(r, "file").is_empty() && ui.button("Copiar caminho").clicked() {
                    ui.ctx().copy_text(field(r, "file").into());
                }
            }
        }
        save.then(|| (report(&list, full), list.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device(serial: &str) -> Device {
        serde_json::from_value(json!({"ip":"192.0.2.10","mac":"","source":"SDK","info":{"serial":serial,"videoInputs":"1","kind":"IPC","alias":"=Entrada","client":"Teste"},"onvif":"","web":"","outside":false,"model":"Modelo A"})).unwrap()
    }
    fn row(serial: &str, date: &str) -> Value {
        json!({"receipt":{"serial":serial,"model":"Modelo A","method":"SDK","created":date,"file":"local-path-secret"}})
    }
    #[test]
    fn newest_by_creation_instead_of_file_order() {
        let devices = [device("Demo")];
        let rows = [
            row("demo", "2026-01-01T00:00:00Z"),
            row("DEMO", "2026-01-03T00:00:00Z"),
            row("Demo", "2026-01-02T00:00:00Z"),
        ];
        let list = collect(&devices, &rows, true);
        assert_eq!(list[0].count, 3);
        let csv = report(&list, true);
        assert!(csv.contains("2026-01-03") && csv.contains("'=Entrada"));
        assert!(!csv.contains("2026-01-02") && !csv.contains("local-path-secret"));
    }
    #[test]
    fn ambiguous_or_incomplete_identity_never_matches() {
        let mut conflict = device("conflict");
        conflict.info.insert("conflict".into(), "true".into());
        let devices = [device("demo"), device("DEMO"), device(""), conflict];
        let rows = [row("Demo", ""), row("", ""), row("conflict", "")];
        let list = collect(&devices, &rows, true);
        assert!(list.iter().all(|item| item.latest.is_none()));
        assert_eq!(list[0].status, "Série repetida na busca");
        assert_eq!(list[2].status, "Identificação incompleta");
        assert_eq!(list[3].status, "Identidade em conflito");
    }
    #[test]
    fn partial_scan_distinguishes_unmatched_models_and_missing_files() {
        let mut switch = device("no-video");
        switch.info.insert("kind".into(), "TS".into());
        let devices = [device("a"), device("b"), switch, device("c")];
        let mut rows = [row("a", ""), json!({"receipt":null}), row("c", "")];
        rows[0]["receipt"]["model"] = json!("Other");
        let partial = collect(&devices, &rows, false);
        assert_eq!(partial.len(), 3);
        assert_eq!(partial[0].status, "Consulta pendente");
        assert_eq!(partial[1].status, "Consulta pendente");
        let filter = Coverage {
            pending: true,
            query: "teste".into(),
            ..Default::default()
        };
        let pending = filter.filtered(collect(&devices, &rows, true));
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].status, "Conferir modelo");
        assert_eq!(pending[1].status, "Sem cópia verificada");
    }
    #[test]
    fn export_all_pages_and_compact_view() {
        let devices = (0..25)
            .map(|i| device(&format!("Demo{i}")))
            .collect::<Vec<_>>();
        let mut state = Coverage {
            page: 1,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        for w in [310., 410., 780., 1200.] {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, 760.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(state.ui(ui, &devices, &[], true, true).is_none());
                    });
                },
            );
            assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Exportar cobertura CSV" && t.pos.x+t.galley.size().x<=w)));
        }
        assert_eq!(
            report(&collect(&devices, &[], false), false)
                .lines()
                .count(),
            26
        );
    }
    #[test]
    fn age_threshold_in_utc_and_partial_scan() {
        let devices = [device("demo")];
        let mut rows = [row("demo", "")];
        rows[0]["receipt"]["createdUnix"] = json!(100);
        let mut all = collect(&devices, &rows, true);
        let item = &mut all[0];
        item.assess(100 + 7 * 86400 - 1, 7, true);
        assert!(!item.attention && item.days == Some(6));
        item.assess(100 + 7 * 86400, 7, false);
        assert_eq!(item.status, "Prazo a confirmar");
        item.assess(100 + 7 * 86400, 7, true);
        assert_eq!(item.status, "Prazo atingido");
        assert!(report(&all, true).contains(";\"7\";\"7\";"));
        all[0].assess(100 + 90 * 86400, 0, true);
        assert!(!all[0].attention);
    }
    #[test]
    fn clock_anomalies_are_pending_and_do_not_underflow() {
        let devices = [device("demo")];
        let mut rows = [row("demo", "")];
        let mut all = collect(&devices, &rows, true);
        all[0].assess(100, 0, true);
        assert_eq!(all[0].status, "Data de criação indisponível");
        drop(all);
        rows[0]["receipt"]["createdUnix"] = json!(200);
        let mut all = collect(&devices, &rows, true);
        all[0].assess(100, 30, true);
        assert!(all[0].days.is_none() && all[0].status.contains("futura"));
        let state = Coverage {
            pending: true,
            ..Default::default()
        };
        assert_eq!(state.filtered(all).len(), 1);
    }
    #[test]
    fn only_current_complete_readings_are_compared() {
        let mut d = device("a");
        d.info.insert("firmware".into(), "V2".into());
        d.info
            .insert("fw_state".into(), "Última versão conhecida".into());
        let mut rows = [row("a", "")];
        rows[0]["receipt"]["firmware"] = json!("V1");
        rows[0]["receipt"]["createdUnix"] = json!(1);
        let mut devices = [d];
        let evaluate = |ds: &[Device], rs: &[Value], full: bool| {
            collect(ds, rs, full)[0].compare_firmware(full)
        };
        assert_eq!(evaluate(&devices, &rows, true), Firmware::Historical);
        devices[0]
            .info
            .insert("fw_state".into(), "Informado nesta leitura".into());
        assert_eq!(evaluate(&devices, &rows, false), Firmware::Partial);
        assert_eq!(evaluate(&devices, &rows, true), Firmware::Different);
        let mut entries = collect(&devices, &rows, true);
        entries[0].assess(2, 0, true);
        assert!(entries[0].attention);
        let filter = Coverage {
            differences: true,
            ..Default::default()
        };
        let csv = report(&filter.filtered(entries), true);
        assert!(csv.contains("Versões diferentes") && csv.contains("V1") && csv.contains("V2"));
        rows[0]["receipt"]["firmware"] = json!(" v2 ");
        assert_eq!(evaluate(&devices, &rows, true), Firmware::Same);
        rows[0]["receipt"]["firmware"] = json!("Não informado");
        assert_eq!(evaluate(&devices, &rows, true), Firmware::Missing);
        devices[0].info.insert("conflict".into(), "true".into());
        assert_eq!(evaluate(&devices, &rows, true), Firmware::NoBackup);
    }
}
