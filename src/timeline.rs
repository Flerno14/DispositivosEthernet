use super::*;

#[derive(Default)]
pub(super) struct Timeline {
    pub hours: u32,
    pub all: bool,
    pub filter: String,
    pub entries: Vec<(String, bool, String)>,
    pub source: u8,
}
impl Timeline {
    pub fn new() -> Self {
        Self {
            hours: 24,
            ..Default::default()
        }
    }
    pub fn options(&mut self, ui: &mut egui::Ui) {
        caption(
            ui,
            "Consulta de leitura · Até 200 registros da câmera. A agenda permanece inalterada.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.strong("Período");
            for (n, s) in [(1, "1 hora"), (24, "24 horas"), (168, "7 dias")] {
                ui.selectable_value(&mut self.hours, n, s);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.all, false, "Sistema e armazenamento");
            ui.selectable_value(&mut self.all, true, "Todos os tipos");
        });
    }
    pub fn load(&mut self, data: &Value, rows: &mut Vec<(&'static str, String)>) -> bool {
        if let Some(warning) = data["clockWarning"].as_str().filter(|s| !s.is_empty()) {
            rows.push(("Relógio", warning.into()));
        }
        let agenda = data["schedule"].as_str().unwrap_or("Indisponível");
        rows.push(("Reinício automático", agenda.into()));
        if let (Some(cam), Some(pc)) = (data["clock"].as_str(), data["pc"].as_str()) {
            if !cam.is_empty() {
                rows.push(("Hora da câmera", cam.into()));
                rows.push(("Hora do PC", pc.into()));
            }
        }
        if let Some(list) = data["events"].as_array() {
            for item in list.iter().take(200) {
                if let (Some(time), Some(kind), Some(at)) = (
                    item["time"].as_str(),
                    item["kind"].as_str(),
                    item["pcTime"].as_str(),
                ) {
                    let name = match kind {
                        "Reboot" => "Reinício",
                        "StartUp" => "Inicialização",
                        "Abort" => "Interrupção",
                        "SetCurrentTime" => "Ajuste da hora",
                        "Storage.HotPlug" => "Armazenamento",
                        "LogIn" => "Entrada",
                        "LogOut" => "Saída",
                        _ => kind,
                    };
                    let note = item["note"].as_str().unwrap_or("");
                    let title = if note.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{name} · {note}")
                    };
                    self.entries
                        .push((at.into(), true, format!("{title} · Hora original {time}")));
                }
            }
        }
        let n = self.entries.len();
        let complete = data["logs"] == true && data["limited"] != true;
        rows.push((
            "Logs da câmera",
            if data["logs"] != true {
                format!("Consulta incompleta ({n}). Confira permissões e suporte.")
            } else if !complete {
                format!("{n} registros · resultado parcial. Reduza o período.")
            } else if n == 0 {
                "Nenhum evento no período e filtro escolhidos".into()
            } else {
                format!("{n} registros")
            },
        ));
        complete && (agenda.starts_with("Ativado") || agenda == "Desativado")
    }
    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.strong("Linha do tempo");
        caption(ui,"Horários do PC, do mais recente ao mais antigo. A conversão usa a diferença atual entre relógios e pode variar após ajustes de hora.");
        ui.horizontal_wrapped(|ui| {
            for (n, label) in [(0, "Tudo"), (1, "Câmera"), (2, "Aplicação")] {
                ui.selectable_value(&mut self.source, n, label);
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filtrar eventos")
                    .desired_width(155.),
            );
        });
        let q = self.filter.trim().to_lowercase();
        let mut found = false;
        for (when, remote, text) in &self.entries {
            if (self.source == 1 && !*remote)
                || (self.source == 2 && *remote)
                || (!when.contains(&q) && !text.to_lowercase().contains(&q))
            {
                continue;
            }
            found = true;
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.monospace(when);
                if *remote {
                    ui.colored_label(DARK_GREEN, "Câmera");
                } else {
                    ui.colored_label(SLATE, "Aplicação");
                }
            });
            ui.label(text);
        }
        if !found {
            caption(ui, "Nenhum evento para exibir com estes filtros.");
        }
    }
}

#[test]
fn timeline_is_read_only_and_handles_partial_results() {
    let mut t = Timeline::new();
    let mut rows = vec![];
    let v = json!({"logs":true,"events":[{"time":"2026-12-22 12:01:00","pcTime":"2026-12-22 12:02:00","kind":"StartUp","note":"ExitAbnormal","User":"private"}],"schedule":"Desativado"});
    assert!(t.load(&v, &mut rows));
    assert_eq!(t.entries[0].0, "2026-12-22 12:02:00");
    assert!(t.entries[0].2.contains("12:01:00") && !t.entries[0].2.contains("private"));
    assert!(!Timeline::new().load(
        &json!({"logs":true,"events":[],"schedule":"Estado indisponível"}),
        &mut vec![]
    ));
    assert!(!Timeline::new().load(
        &json!({"logs":false,"events":[],"schedule":"Desativado"}),
        &mut vec![]
    ));
    assert!(!Timeline::new().load(
        &json!({"logs":true,"limited":true,"events":[],"schedule":"Desativado"}),
        &mut vec![]
    ));
}
