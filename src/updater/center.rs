use super::*;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Journal {
    checked: u64,
    when: String,
    source: String,
    latest: String,
    notes: String,
    failed: bool,
    installs: Vec<Installation>,
}
#[derive(Serialize, Deserialize)]
struct Installation {
    when: String,
    from: String,
    to: String,
    confirmed: bool,
    #[serde(default)]
    restoration: bool,
}

impl Journal {
    fn record(&mut self, to: String, confirmed: bool) {
        self.installs.insert(
            0,
            Installation {
                when: crate::activity::now(),
                from: CURRENT.to_owned(),
                to,
                confirmed,
                restoration: false,
            },
        );
        self.installs.truncate(30);
    }
    fn delay(&self, time: u64) -> u64 {
        if self.source != CURRENT || self.checked == 0 || self.checked > time {
            return 0;
        }
        let interval = if self.failed { 3600 } else { DAY };
        interval.saturating_sub(time - self.checked)
    }
    pub(super) fn newer(&self) -> bool {
        matches!((catalog::version(&self.latest),catalog::version(CURRENT)),(Ok(v),Ok(current)) if v>current)
    }
    fn result(&self) -> String {
        if self.checked == 0 {
            return "Nenhuma verificação registrada.".into();
        }
        if self.failed {
            return "Falha na última consulta.".into();
        }
        if self.source != CURRENT {
            return format!("Consulta feita na versão {}.", self.source);
        }
        if self.latest == CURRENT {
            return "Versão instalada em dia.".into();
        }
        if self.newer() {
            "Versão mais recente encontrada.".into()
        } else {
            "A versão instalada é superior à última Release estável.".into()
        }
    }
}

impl Updates {
    fn journal_path(&self) -> Option<PathBuf> {
        self.path
            .as_ref()
            .map(|p| p.with_file_name(format!("historico-atualizacoes-{}.json", catalog::ARCH)))
    }
    pub(super) fn refresh_journal(&mut self) {
        let Some(path) = self.journal_path() else {
            return;
        };
        match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(value) => {
                    self.journal = value;
                    self.journal_error = false;
                }
                Err(_) => self.journal_error = true,
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => self.journal_error = true,
        }
    }
    fn log_update(&mut self, edit: impl FnOnce(&mut Journal)) {
        let Some(path) = self.journal_path() else {
            return;
        };
        match storage::update(&path, edit) {
            Ok(value) => {
                self.journal = value;
                self.journal_error = false;
            }
            Err(_) => self.journal_error = true,
        }
    }
    pub(super) fn checked(&mut self, latest: Option<&str>) {
        let notes = self.offer.as_ref().map(|o| o.notes.clone());
        self.log_update(|j| {
            j.checked = now();
            j.when = crate::activity::now();
            j.source = CURRENT.into();
            j.failed = latest.is_none();
            if let Some(version) = latest {
                if version != j.latest {
                    j.notes.clear();
                }
                j.latest = version.into();
                if let Some(notes) = notes {
                    j.notes = notes;
                }
            }
        });
    }
    pub(super) fn installed(&mut self, confirmed: bool) {
        if let Some(v) = self.versions.restoring.clone() {
            self.log_update(|j| {
                j.record(v, confirmed);
                j.installs[0].restoration = true;
            });
        } else if let Some(o) = &self.offer {
            let version = o.version.clone();
            self.log_update(|j| j.record(version, confirmed));
        }
    }
    pub(super) fn delay(&self, time: u64) -> u64 {
        let delay = if self.journal_error {
            self.last
                .map_or(0, |t| 3600u64.saturating_sub(t.elapsed().as_secs()))
        } else {
            self.journal.delay(time)
        };
        delay.max(self.prefs.later.saturating_sub(time))
    }
    pub(super) fn heading(&self, ui: &mut egui::Ui) {
        ui.heading("Central de atualizações");
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Instalada · {CURRENT}"));
            caption(ui, &format!("Windows {} bits", usize::BITS));
        });
        let j = &self.journal;
        if j.checked != 0 {
            caption(ui, &format!("Última verificação · {} · hora local", j.when));
        }
        if j.failed {
            ui.colored_label(egui::Color32::DARK_RED, j.result());
        } else {
            ui.label(j.result());
        }
        if !j.latest.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Última estável consultada · {}", j.latest));
                if let Some(url) = catalog::release_url(&j.latest) {
                    ui.hyperlink_to("Ver no GitHub", url);
                }
            });
        } else if let Some(url) = catalog::release_url(CURRENT) {
            ui.hyperlink_to("Ver versão instalada no GitHub", url);
        }
        if self.offer.is_none() && self.job.is_none() && j.newer() {
            caption(
                ui,
                "Use Verificar agora para reconfirmar a versão antes de instalar.",
            );
        }
        if self.journal_error {
            ui.colored_label(
                egui::Color32::DARK_RED,
                "Não foi possível ler ou salvar o histórico local.",
            );
        }
        if let Some(o) = &self.offer {
            ui.separator();
            ui.strong(format!(
                "Atualização disponível · {} · {:.1} MB",
                o.version,
                o.file.size as f64 / 1e6
            ));
            ui.label(&o.notes);
        } else if !j.notes.is_empty() {
            ui.collapsing(format!("Notas da versão {}", j.latest), |ui| {
                ui.label(&j.notes);
            });
        }
    }
    pub(super) fn history(&self, ui: &mut egui::Ui) {
        ui.separator();
        ui.collapsing(format!("Histórico de instalações ({})",self.journal.installs.len()),|ui|{
            caption(ui,"Até 30 tentativas nesta arquitetura, registradas pela Central a partir da 6.34.0.");
            if self.journal.installs.is_empty(){ui.label("Nenhuma instalação registrada.");}
            for item in &self.journal.installs{
                ui.separator();
                ui.horizontal_wrapped(|ui|{
                    if item.restoration {ui.label("Restauração");}
                    ui.strong(format!("{} → {}",item.from,item.to));
                    if item.confirmed{ui.colored_label(crate::DARK_GREEN,"Confirmada");}
                    else{ui.colored_label(egui::Color32::DARK_RED,"Falha na instalação");}
                    caption(ui,&item.when);
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Journal {
        Journal {
            source: CURRENT.into(),
            latest: CURRENT.into(),
            when: "2026-01-01 12:00:00".into(),
            checked: 10_000,
            ..Default::default()
        }
    }

    #[test]
    fn interval_survives_restart_and_handles_clock_changes() {
        let bytes = serde_json::to_vec(&example()).unwrap();
        let mut j: Journal = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(j.delay(10_001), DAY - 1);
        assert_eq!(j.delay(10_000 + DAY), 0);
        assert_eq!(j.delay(1), 0);
        j.failed = true;
        assert_eq!(j.delay(10_001), 3599);
        j.source = "6.33.0".into();
        assert_eq!(j.delay(10_001), 0);
    }

    #[test]
    fn legacy_preferences_and_reminder() {
        let u = Updates {
            prefs: serde_json::from_str(r#"{"check":true,"auto":false,"later":200000}"#).unwrap(),
            journal: example(),
            ..Default::default()
        };
        assert_eq!(u.delay(10_001), 189_999);
        assert_eq!(u.delay(200_000), 0);
        assert!(u.prefs.check && !u.prefs.auto);
    }

    #[test]
    fn bounded_history_and_version_links() {
        let mut j = example();
        for n in 1..=35 {
            j.record(format!("7.0.{n}"), n % 2 == 0);
        }
        assert_eq!(j.installs.len(), 30);
        assert_eq!(j.installs[29].to, "7.0.6");
        assert!(!j.installs[0].confirmed && j.installs[1].confirmed);
        assert!(catalog::release_url("1.2.3/other").is_none());
        assert!(catalog::release_url(CURRENT)
            .unwrap()
            .ends_with(&format!("/R-{CURRENT}")));
    }

    #[test]
    fn saved_status_never_authorizes_a_download() {
        let mut u = Updates::default();
        u.journal.latest = "99.0.0".into();
        assert!(u.journal.newer());
        u.download(&egui::Context::default());
        assert!(u.offer.is_none() && u.progress.is_none() && u.job.is_none());
    }

    #[test]
    fn journal_round_trip_and_failed_lookup_keep_last_known_release() {
        let root = std::env::temp_dir().join(format!("de-center-{}-{}", std::process::id(), now()));
        let path = root.join("prefs.json");
        let mut u = Updates {
            path: Some(path.clone()),
            ..Default::default()
        };
        u.checked(Some(CURRENT));
        u.log_update(|j| j.record("7.0.0".into(), true));
        u.checked(None);
        let mut second = Updates {
            path: Some(path),
            ..Default::default()
        };
        second.refresh_journal();
        assert_eq!(second.journal.latest, CURRENT);
        assert!(second.journal.failed);
        assert!(second.journal.installs[0].confirmed);
        let file = second.journal_path().unwrap();
        assert!(file.to_string_lossy().contains(catalog::ARCH));
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_file(file.with_extension("lock")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn center_is_readable_without_network() {
        let ctx = egui::Context::default();
        let u = Updates {
            journal: example(),
            ..Default::default()
        };
        for w in [320., 410., 780., 1200.] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w, 650.),
                )),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    u.heading(ui);
                    u.history(ui);
                });
            });
            for label in [
                "Central de atualizações",
                "Ver no GitHub",
                "Histórico de instalações (0)",
            ] {
                assert!(
                    out.shapes
                        .iter()
                        .any(|s| matches!(&s.shape,egui::Shape::Text(t)
                    if t.galley.text()==label && t.pos.x+t.galley.size().x<=w)),
                    "{label} at {w}"
                );
            }
        }
    }
}
