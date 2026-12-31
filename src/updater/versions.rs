use super::*;
use install::backups::{self, CopyInfo, Listing};

#[derive(Default)]
pub(super) struct Versions {
    pub open: bool,
    pub scanned: bool,
    pub scanning: bool,
    pub listing: Listing,
    pub selected: Option<CopyInfo>,
    pub restoring: Option<String>,
    pub status: String,
}
impl Updates {
    pub(super) fn scan_versions(&mut self, ctx: &egui::Context, keep: u8) {
        if self.job.is_some() || self.ready.is_some() {
            return;
        }
        self.versions.scanning = true;
        self.versions.scanned = true;
        self.versions.selected = None;
        self.versions.status = "Conferindo as cópias locais…".into();
        self.worker(ctx, move || Ok(Outcome::Scanned(backups::list(keep))));
    }
    pub(super) fn finish_scan(&mut self, result: Result<Listing>) {
        self.versions.scanning = false;
        match result {
            Ok(list) => {
                self.versions.status = if list.removed > 0 || list.errors > 0 {
                    format!(
                        "Cópias removidas · {}   Falhas na limpeza · {}",
                        list.removed, list.errors
                    )
                } else {
                    String::new()
                };
                self.versions.listing = list;
            }
            Err(err) => {
                self.versions.listing = Listing::default();
                self.versions.status = err;
            }
        }
    }
    fn restore_version(&mut self, ctx: &egui::Context, item: CopyInfo) {
        if self.job.is_some() || self.ready.is_some() || item.verification.is_err() {
            return;
        }
        let prior = self.prefs.clone();
        self.prefs.auto = false;
        self.prefs.later = now() + DAY;
        self.save();
        if self.save_error {
            self.prefs = prior;
            self.versions.status =
                "Não foi possível salvar a pausa das atualizações. Restauração cancelada.".into();
            return;
        }
        self.prompt = false;
        self.offer = None;
        self.applying = true;
        self.versions.restoring = Some(item.version.clone());
        self.versions.selected = None;
        self.versions.status = "Verificando a cópia e aguardando a nova janela…".into();
        let stamp = self.stamp;
        self.worker(ctx, move || {
            backups::restore(item, stamp)?;
            Ok(Outcome::Started)
        });
    }
    pub(super) fn versions_ui(&mut self, ui: &mut egui::Ui, idle: bool) {
        ui.heading("Versões anteriores");
        caption(ui, &format!("Instalada · {CURRENT} · {} bits", usize::BITS));
        if !self.versions.status.is_empty() {
            ui.label(&self.versions.status);
        }
        if self.applying {
            return;
        }
        if let Some(item) = self.versions.selected.clone() {
            ui.separator();
            ui.strong(format!("Restaurar a versão {}?", item.version));
            if !item.notes.is_empty() {
                caption(ui, &item.notes);
            }
            ui.label("Salve seu trabalho. O aplicativo será reiniciado e a versão atual ficará em uma cópia de segurança. Os dados locais não serão restaurados.");
            ui.label("A instalação automática será desligada e a consulta automática será adiada por 24 horas.");
            if !idle {
                ui.label("Encerre as operações e volte à Descoberta para restaurar.");
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.versions.selected = None;
                }
                if primary(ui, "Confirmar restauração", idle && self.job.is_none()) {
                    self.restore_version(ui.ctx(), item);
                }
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Voltar à Central").clicked()
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.versions.open = false;
            }
            if ui
                .add_enabled(self.job.is_none(), egui::Button::new("Localizar backups"))
                .clicked()
            {
                self.scan_versions(ui.ctx(), 0);
            }
        });
        ui.separator();
        let before = self.prefs.clone();
        let mut enabled = (1..=10).contains(&self.prefs.keep);
        if ui
            .checkbox(&mut enabled, "Limpeza automática ao abrir")
            .changed()
        {
            self.prefs.keep = if enabled { 3 } else { 0 };
        }
        if enabled {
            ui.horizontal_wrapped(|ui| {
                ui.label("Manter as mais recentes");
                ui.add(egui::DragValue::new(&mut self.prefs.keep).range(1..=10));
            });
            caption(ui,"Na próxima abertura, as cópias verificadas além desse limite serão excluídas definitivamente. As demais serão preservadas.");
        }
        if before != self.prefs {
            self.save();
            if self.save_error {
                self.prefs = before;
            }
        }
        if self.save_error {
            ui.colored_label(
                egui::Color32::DARK_RED,
                "Não foi possível salvar as preferências.",
            );
        }
        if self.versions.scanning {
            return;
        }
        ui.separator();
        let items = &self.versions.listing.items;
        let size = items.iter().map(|item| item.size as f64).sum::<f64>();
        ui.strong(format!("{} cópias · {:.1} MB", items.len(), size / 1e6));
        caption(ui,"Pasta do aplicativo · Mais recentes primeiro. Somente versões anteriores verificadas podem ser restauradas.");
        if !idle {
            caption(
                ui,
                "Encerre as operações e volte à Descoberta para restaurar.",
            );
        }
        let plan = self.versions.listing.cleanup_indices(self.prefs.keep);
        let verified = items
            .iter()
            .filter(|item| item.verification.is_ok())
            .count();
        if !items.is_empty() {
            caption(
                ui,
                &format!(
                    "Restauráveis · {verified}    Indisponíveis · {}",
                    items.len() - verified
                ),
            );
            if enabled {
                let bytes = plan.iter().map(|&i| items[i].size as f64).sum::<f64>();
                ui.label(format!(
                    "Previsão para a próxima abertura · {} cópias · {:.1} MB",
                    plan.len(),
                    bytes / 1e6
                ));
                caption(ui,"Estimativa da última consulta. Os arquivos serão verificados novamente antes da limpeza.");
            }
        }
        for (index, item) in items.iter().enumerate() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&item.version);
                ui.label(format!("{:.1} MB", item.size as f64 / 1e6));
                if item.verification.is_ok() {
                    ui.colored_label(crate::DARK_GREEN, "Verificada");
                    if ui
                        .add_enabled(idle && self.job.is_none(), egui::Button::new("Restaurar"))
                        .clicked()
                    {
                        self.versions.selected = Some(item.clone());
                    }
                } else {
                    if let Err(reason) = &item.verification {
                        ui.colored_label(egui::Color32::DARK_RED, reason);
                    }
                }
            });
            if plan.binary_search(&index).is_ok() {
                ui.colored_label(egui::Color32::from_rgb(150, 76, 0), "Prevista para limpeza");
            }
            if !item.notes.is_empty() {
                egui::CollapsingHeader::new("Notas da versão")
                    .id_salt(&item.path)
                    .show(ui, |ui| {
                        ui.label(&item.notes);
                    });
            }
            if let Some(name) = item.path.file_name() {
                ui.add(egui::Label::new(name.to_string_lossy().as_ref()).wrap());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retention_defaults_off_and_confirmation_fits() {
        let old: Prefs = serde_json::from_str(r#"{"check":true,"auto":false,"later":0}"#).unwrap();
        assert_eq!(old.keep, 0);
        let mut u = Updates::default();
        u.versions.selected = Some(CopyInfo {
            path: "test.bak".into(),
            size: 500,
            version: "6.34.0".into(),
            time: 1,
            verification: Ok(()),
            notes: "Notas da versão".into(),
        });
        let ctx = egui::Context::default();
        for width in [320., 410., 780., 1200.] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 750.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| u.versions_ui(ui, true));
                },
            );
            assert!(out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t)
                if t.galley.text()=="Confirmar restauração" && t.pos.x+t.galley.size().x<=width)));
        }
        assert!(u.job.is_none());
    }
}
