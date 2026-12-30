use super::*;
use std::net::Ipv4Addr;
pub(super) type Bounds = (u32, u32);
#[derive(Default, Clone, PartialEq, serde::Serialize, Deserialize)]
pub(super) struct Row {
    pub start: String,
    pub end: String,
    #[serde(skip)]
    edited: bool,
}
impl Row {
    pub(super) fn restore(&mut self) {
        self.edited = !self.end.is_empty() && self.end != suggested_end(&self.start);
    }
}
#[derive(Default, Clone, PartialEq, Debug)]
pub(super) struct Extras {
    pub local: bool,
    pub ranges: Vec<Bounds>,
}
pub(super) fn text((a, b): Bounds) -> String {
    format!("{}-{}", Ipv4Addr::from(a), Ipv4Addr::from(b))
}
impl App {
    pub(super) fn ranges(&self) -> Result<Vec<Bounds>, String> {
        if !self.custom_range {
            return Ok(vec![]);
        }
        let mut result = Vec::new();
        let mut sum = 0;
        let rows = std::iter::once((&self.range_start, &self.range_end))
            .chain(self.more_ranges.iter().map(|r| (&r.start, &r.end)));
        for (i, (a, b)) in rows.enumerate() {
            validate_range(a, b).map_err(|e| format!("Faixa {} · {e}", i + 1))?;
            let (start, end) = workspace::bounds(a, b).unwrap();
            if let Some(j) = result.iter().position(|&(x, y)| start <= y && end >= x) {
                return Err(format!("As faixas {} e {} se sobrepõem.", j + 1, i + 1));
            }
            sum += end - start + 1;
            if sum > 1024 {
                return Err("Limite de 1.024 endereços na soma das faixas.".into());
            }
            result.push((start, end));
        }
        Ok(result)
    }
    pub(super) fn extras(&self) -> range_plan::Extras {
        if !self.custom_range {
            return Extras::default();
        }
        Extras {
            local: self.include_local,
            ranges: self
                .more_ranges
                .iter()
                .filter_map(|r| workspace::bounds(&r.start, &r.end))
                .collect(),
        }
    }
    pub(super) fn range_editor(&mut self, ui: &mut egui::Ui) -> (bool, bool) {
        ui.checkbox(&mut self.include_local, "Incluir busca local");
        let mut remove = None;
        let mut enter = false;
        let count = self.more_ranges.len() + 1;
        egui::ScrollArea::vertical()
            .id_salt("ip-intervals")
            .max_height(186.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let first = (
                    &mut self.range_start,
                    &mut self.range_end,
                    &mut self.range_end_edited,
                );
                for (i, (a, b, edited)) in std::iter::once(first)
                    .chain(
                        self.more_ranges
                            .iter_mut()
                            .map(|r| (&mut r.start, &mut r.end, &mut r.edited)),
                    )
                    .enumerate()
                {
                    ui.push_id(("ip-range", i), |ui| {
                        if count > 1 {
                            ui.horizontal(|ui| {
                                ui.strong(format!("Faixa {}", i + 1));
                                if ui.small_button("Remover").clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        ui.columns(2, |cols| {
                            let start = range_field(&mut cols[0], "IP inicial", a, "10.100.20.1");
                            if start.changed() && !*edited {
                                *b = suggested_end(a);
                            }
                            let end = range_field(&mut cols[1], "IP final", b, "10.100.20.255");
                            if end.changed() {
                                *edited = !b.is_empty() && *b != suggested_end(a);
                            }
                            if start.ctx.input(|v| v.key_pressed(egui::Key::Enter))
                                && (start.lost_focus() || end.lost_focus())
                            {
                                enter = true;
                                if start.lost_focus() && validate_range(a, b).is_err() {
                                    end.request_focus();
                                }
                            }
                            if i + 1 == count
                                && start
                                    .ctx
                                    .data_mut(|d| {
                                        d.remove_temp::<bool>(egui::Id::new("focus-added-range"))
                                    })
                                    .unwrap_or(false)
                            {
                                start.request_focus();
                                end.scroll_to_me(Some(egui::Align::BOTTOM));
                            }
                        });
                    });
                }
            });
        if let Some(i) = remove {
            if i == 0 {
                let first = self.more_ranges.remove(0);
                self.range_start = first.start;
                self.range_end = first.end;
                self.range_end_edited = first.edited;
            } else {
                self.more_ranges.remove(i - 1);
            }
        }
        if ui
            .add_enabled(count < 1024, egui::Button::new("+ Adicionar faixa"))
            .clicked()
        {
            self.more_ranges.push(Row::default());
            ui.data_mut(|d| d.insert_temp(egui::Id::new("focus-added-range"), true));
        }
        match self.ranges() {
            Ok(r) => {
                let total: u32 = r.iter().map(|(a, b)| b - a + 1).sum();
                caption(
                    ui,
                    &format!("{total} / 1.024 endereços · Enter para buscar"),
                );
                (true, enter)
            }
            Err(e) => {
                caption(ui, &e);
                (false, false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (App, std::sync::mpsc::Receiver<Value>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut a = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        a.custom_range = true;
        a.range_start = "192.0.2.1".into();
        a.range_end = "192.0.2.10".into();
        a.more_ranges.push(Row {
            start: "198.51.100.1".into(),
            end: "198.51.100.10".into(),
            edited: true,
        });
        (a, rx)
    }
    #[test]
    fn editor_handles_small_windows_and_multiple_intervals() {
        let (mut app, _) = setup();
        let ctx = egui::Context::default();
        for width in [265., 480., 790.] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 430.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert_eq!(app.range_editor(ui), (true, false));
                    });
                },
            );
        }
        assert_eq!(app.more_ranges[0].end, "198.51.100.10");
    }
    #[test]
    fn combined_is_one_cancelable_request() {
        let (mut a, rx) = setup();
        a.include_local = true;
        a.request("scan");
        let q = rx.try_recv().unwrap();
        assert_eq!(
            q["ranges"],
            json!(["192.0.2.1-192.0.2.10", "198.51.100.1-198.51.100.10"])
        );
        assert_eq!(q["includeLocal"], true);
        assert!(q.get("range").is_none() && rx.try_recv().is_err());
        a.more_ranges.clear();
        a.merge_scan(vec![], false).unwrap();
        assert!(a.scanned_extra.local && a.scanned_extra.ranges.len() == 1);
    }
    #[test]
    fn invalid_plan_never_reaches_engine() {
        let (mut a, rx) = setup();
        a.more_ranges[0].start = "192.0.2.10".into();
        a.more_ranges[0].end = "192.0.2.20".into();
        assert!(a.ranges().unwrap_err().contains("sobrepõem"));
        a.request("scan");
        assert!(rx.try_recv().is_err());
        a.more_ranges[0].start = "10.0.0.0".into();
        a.more_ranges[0].end = "10.0.3.245".into();
        assert!(a.ranges().is_ok());
        a.more_ranges[0].end = "10.0.3.246".into();
        assert!(a.ranges().is_err());
        a.custom_range = false;
        a.request("scan");
        let q = rx.try_recv().unwrap();
        assert!(q.get("range").is_none() && q.get("ranges").is_none());
    }
}
