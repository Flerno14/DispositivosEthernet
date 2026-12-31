use super::*;
use std::{collections::BTreeMap, net::Ipv4Addr};

pub(super) fn bounds(a: &str, b: &str) -> Option<(u32, u32)> {
    validate_range(a, b).ok()?;
    Some((
        a.trim().parse::<Ipv4Addr>().ok()?.into(),
        b.trim().parse::<Ipv4Addr>().ok()?.into(),
    ))
}

// Preserve the exact interval of the last search, even when the input fields change.
fn address_cells(range: Option<(u32, u32)>, devices: &[Device]) -> BTreeMap<u32, Vec<usize>> {
    let mut cells = BTreeMap::new();
    if let Some((a, b)) = range {
        for ip in a..=b {
            cells.insert(ip, Vec::new());
        }
    }
    for (idx, d) in devices.iter().enumerate() {
        if let Ok(ip) = d.ip.parse::<Ipv4Addr>() {
            cells.entry(ip.into()).or_default().push(idx);
        }
    }
    cells
}

const THREE: f32 = 1160.;
const TWO: f32 = 830.;
impl App {
    fn show_info(&mut self, i: usize) {
        if self.devices[i].blocked() {
            self.conflict_view = Some(self.devices[i].ip.clone());
            self.status = self.devices[i].warning();
            self.error = true;
            return;
        }
        self.details = Some(i);
        self.info_ready = false;
        self.info_user.clear();
        self.info_password.clear();
        self.info_status.clear();
    }
    fn choose(&mut self, i: usize) {
        if self.chosen != Some(i) {
            self.select_device(i);
        }
    }
    pub(super) fn workspace_panels(&mut self, ctx: &egui::Context) {
        if (self.page == Page::Credentials && !self.vault.is_personal())
            || matches!(self.page, Page::History | Page::Batch | Page::Inventory)
        {
            return;
        }
        let width = ctx.screen_rect().width();
        let discovery = self.page == Page::Discovery;
        let enabled = self.busy.is_empty() && !self.confirm && self.details.is_none();
        if (discovery && width >= THREE) || (!discovery && width >= TWO && !self.devices.is_empty())
        {
            egui::SidePanel::left("tools")
                .exact_width(310.)
                .resizable(false)
                .frame(egui::Frame::new().fill(WALL).inner_margin(14))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("tools", discovery))
                        .show(ui, |ui| {
                            ui.add_enabled_ui(enabled, |ui| {
                                if discovery {
                                    self.filters_ui(ui);
                                } else {
                                    ui.heading("Dispositivos");
                                    self.search_ui(ui);
                                    self.organization_filters(ui);
                                    let rows = self.list.rows(&self.devices);
                                    self.rows_ui(ui, &rows);
                                    if ui.button("Voltar à descoberta").clicked() {
                                        self.vault.reset();
                                        self.page = Page::Discovery;
                                    }
                                }
                            });
                        });
                });
        }
        if discovery && width >= TWO && self.chosen.is_some() {
            egui::SidePanel::right("inspector")
                .exact_width(284.)
                .resizable(false)
                .frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(16))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("inspector")
                        .show(ui, |ui| {
                            ui.add_enabled_ui(enabled && self.busy.is_empty(), |ui| {
                                self.summary_ui(ui)
                            });
                        });
                });
        }
    }

    fn summary_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Dispositivo selecionado");
        ui.separator();
        let Some(i) = self.chosen else {
            caption(ui,"Selecione um equipamento na lista ou no mapa para consultar os dados da descoberta.");
            return;
        };
        let d = &self.devices[i];
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&d.ip).size(21.).strong().color(DARK_GREEN));
            self.list.favorites.button(ui, d);
        });
        if !d.model.is_empty() {
            ui.strong(&d.model);
        }
        inventory::labels_ui(ui, d);
        if let Some(key) = self.inventory.edit_key(d) {
            if ui.button("Editar no inventário").clicked() {
                self.inventory.edit_record(&key);
                self.page = Page::Inventory;
                return;
            }
        }
        let (label, color) = d.state();
        ui.colored_label(color, label);
        if d.outside {
            caption(ui, "Fora da sub-rede");
        }
        if self.list.filtered() && !self.list.rows(&self.devices).contains(&i) {
            caption(ui, "Seleção fora do filtro atual");
        }
        for (key, v) in [
            ("MAC", d.mac.as_str()),
            ("Fontes", d.detail("origins")),
            ("MAC via", d.detail("mac_origins")),
            ("Porta", d.detail("port")),
            ("Máscara", d.detail("mask")),
            ("Gateway", d.detail("gateway")),
        ] {
            if !v.trim().is_empty() {
                ui.horizontal_top(|ui| {
                    ui.add_sized(
                        [65., 18.],
                        egui::Label::new(RichText::new(key).size(13.).color(SLATE))
                            .halign(egui::Align::Min),
                    );
                    ui.add(egui::Label::new(v).wrap());
                });
            }
        }
        ui.separator();
        if let Some(action) = self.network_check_ui(ui, d, "discovery") { self.apply_check_action(action); return; }
        if !d.detail("inventory_issue").is_empty() {
            ui.colored_label(Color32::DARK_RED, d.warning());
            if self.reviewable().is_some() {
                ui.collapsing("Conferir identidade · somente leitura", |ui| {
                    caption(
                        ui,
                        "Use uma conta do painel web. A consulta não substitui o cadastro.",
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.review_login.0).hint_text("Usuário"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.review_login.1)
                            .hint_text("Senha")
                            .password(true),
                    );
                    if primary(
                        ui,
                        "Conferir série",
                        self.busy.is_empty()
                            && !self.review_login.0.trim().is_empty()
                            && !self.review_login.1.is_empty(),
                    ) {
                        self.request("reconcile");
                    }
                });
            }
            return;
        }
        if d.conflict() {
            ui.colored_label(Color32::DARK_RED, "Possível conflito de IP");
            caption(
                ui,
                "Há MACs diferentes para este endereço. Confira as conexões e repita a busca.",
            );
            if ui.button("Ver conflito").clicked() {
                self.show_info(i);
            }
            return;
        }
        let video = d.has_video() && d.detail("initialization") != "new" && !d.web.is_empty();
        if full_action(ui, "Configurar rede", true) {
            self.enter_configuration();
        }
        if video
            && ui
                .add_sized(
                    [ui.available_width(), 32.],
                    egui::Button::new("Visualizar vídeo"),
                )
                .clicked()
        {
            self.open_preview(i);
        }
        ui.columns(2, |cols| {
            if cols[0]
                .button("Ficha")
                .on_hover_text("Consultar com usuário e senha")
                .clicked()
            {
                self.show_info(i);
            }
            if cols[1].button("Manutenção").clicked() {
                self.navigate(Page::Maintenance);
            }
        });
        caption(ui, "A ficha completa exige usuário e senha.");
    }
    pub(super) fn editor_header(&mut self, ui: &mut egui::Ui) {
        if ui.ctx().screen_rect().width() < TWO
            && self.chosen.is_some()
            && ui.ctx().screen_rect().height() < 550.
        {
            let i = self.chosen.unwrap();
            let d = &self.devices[i];
            let id = ui.make_persistent_id("compact-picker");
            let mut picking = ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
            let open = ui
                .horizontal(|ui| {
                    ui.toggle_value(&mut picking, "Trocar")
                        .on_hover_text("Trocar dispositivo");
                    ui.strong(RichText::new(&d.ip).color(DARK_GREEN));
                    ui.monospace(&d.mac);
                    let open = eye_button(ui, d);
                    ui.add(egui::Label::new(&d.model).truncate())
                        .on_hover_text(&d.model);
                    open
                })
                .inner;
            if open {
                self.show_info(i);
            }
            if picking {
                self.search_ui(ui);
                let rows = self.list.rows(&self.devices);
                egui::ScrollArea::vertical()
                    .max_height(165.)
                    .show(ui, |ui| self.rows_ui(ui, &rows));
                if self.chosen != Some(i) {
                    picking = false;
                }
            }
            ui.data_mut(|data| data.insert_temp(id, picking));
            return;
        }
        if ui.ctx().screen_rect().width() < TWO && !self.devices.is_empty() {
            egui::CollapsingHeader::new("Trocar dispositivo")
                .id_salt("switch-camera")
                .show(ui, |ui| {
                    self.search_ui(ui);
                    let rows = self.list.rows(&self.devices);
                    egui::ScrollArea::vertical()
                        .max_height(195.)
                        .show(ui, |ui| self.rows_ui(ui, &rows));
                });
        }
        if let Some(i) = self.chosen {
            let d = &self.devices[i];
            let open = ui
                .horizontal_wrapped(|ui| {
                    ui.heading(RichText::new(&d.ip).color(DARK_GREEN));
                    ui.strong(&d.model);
                    ui.monospace(&d.mac);
                    eye_button(ui, d)
                })
                .inner;
            if open {
                self.show_info(i);
            }
        } else if self.page == Page::Configuration {
            heading(ui, "Configuração manual");
        }
    }
    pub(super) fn search_ui(&mut self, ui: &mut egui::Ui) {
        let empty = self.list.query.is_empty();
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            let reserve = if width >= 355. { 100. } else { 0. } + if empty { 0. } else { 75. };
            let field = egui::TextEdit::singleline(&mut self.list.query)
                .hint_text(if width >= 355. {
                    "IP, MAC, modelo ou apelido"
                } else {
                    "Buscar dispositivo"
                })
                .margin(egui::Margin::symmetric(9, 7))
                .desired_width((width - reserve - 22.).max(85.));
            ui.add(field);
            if !empty && ui.button("Limpar").clicked() {
                self.list.query.clear();
            }
            self.list.favorites.filter(ui);
        });
    }
    fn rows_ui(&mut self, ui: &mut egui::Ui, rows: &[usize]) {
        if rows.is_empty() {
            caption(ui, "Nenhum resultado para este filtro.");
            if self.list.filtered() && ui.button("Limpar filtros").clicked() {
                self.list.query.clear();
                self.list.client.clear();
                self.list.group.clear();
                self.list.favorites.only = false;
                self.list.reset_status();
            }
        }
        let dense = self.page == Page::Discovery && self.dense_list;
        if dense {
            ui.spacing_mut().item_spacing.y = 2.;
        }
        let mut grouped = std::collections::HashSet::new();
        for &i in rows {
            let d = &self.devices[i];
            let candidates = d.detail("arp_candidates");
            if !candidates.is_empty() && d.source == "Cache ARP" && d.blocked() {
                if !grouped.insert(d.mac.clone()) {
                    continue;
                }
                card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if self.list.favorites.contains(d) {
                            self.list.favorites.button(ui, d);
                        }
                        ui.monospace(&d.mac);
                        ui.colored_label(Color32::DARK_RED, "IP não confirmado");
                        ui.label(format!("Cache ARP · {candidates}"));
                    });
                    caption(ui,"Sem resposta da câmera. Atualize a busca para confirmar o IP e o estado de inicialização.");
                });
                continue;
            }
            let selected = self.chosen == Some(i);
            let mut choose = false;
            let mut info = false;
            let mut play = false;
            let mut actions_left = 0.;
            egui::Frame::new()
                .fill(if selected { SELECT } else { Color32::WHITE })
                .stroke((1., if selected { GREEN } else { BORDER }))
                .corner_radius(if dense { 3 } else { 7 })
                .inner_margin(egui::Margin::symmetric(9, if dense { 3 } else { 9 }))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        self.list.favorites.button(ui, d);
                        let gap = ui.spacing().item_spacing.x;
                        let actions = EYE_WIDTH
                            + gap
                            + if d.has_video() {
                                video::PLAY_WIDTH + gap
                            } else {
                                0.
                            };
                        let w = (ui.available_width() - actions).max(78.);

                        ui.allocate_ui_with_layout(
                            egui::vec2(w, 38.),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(w);
                                ui.spacing_mut().interact_size.y = 19.;
                                ui.spacing_mut().item_spacing.y = if dense { 0. } else { 3. };
                                let model = if d.detail("alias").is_empty() {
                                    &d.model
                                } else {
                                    d.detail("alias")
                                };
                                let address =
                                    RichText::new(&d.ip).strong().size(16.).color(DARK_GREEN);
                                if w >= 260. {
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [134., 20.],
                                            egui::Label::new(address).halign(egui::Align::Min),
                                        );
                                        ui.add(
                                            egui::Label::new(RichText::new(model).strong())
                                                .truncate(),
                                        )
                                        .on_hover_text(
                                            format!("{}  {}", d.detail("alias"), d.model),
                                        );
                                    });
                                } else {
                                    ui.label(address);
                                    if !model.is_empty() {
                                        ui.add(egui::Label::new(model).truncate())
                                            .on_hover_text(model);
                                    }
                                }
                                if !d.detail("inventory_issue").is_empty() {
                                    ui.colored_label(Color32::DARK_RED, "Conferir identidade");
                                } else if d.conflict() {
                                    ui.colored_label(Color32::DARK_RED, "Possível conflito de IP");
                                }
                                let (label, color) = d.state();
                                if w >= 260. {
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [134., 18.],
                                            egui::Label::new(
                                                RichText::new(if d.mac.is_empty() {
                                                    "MAC pendente"
                                                } else {
                                                    &d.mac
                                                })
                                                .monospace()
                                                .size(12.)
                                                .color(SLATE),
                                            )
                                            .halign(egui::Align::Min)
                                            .truncate(),
                                        )
                                        .on_hover_text(&d.mac);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(label).color(color).size(13.),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(label);
                                        if w > 475. {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(d.detail("origins"))
                                                        .color(SLATE)
                                                        .size(13.),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(d.detail("origins"));
                                        }
                                    });
                                } else {
                                    if !d.mac.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&d.mac).size(12.).monospace(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&d.mac);
                                    }
                                    ui.colored_label(color, label);
                                }
                                if d.outside || !d.detail("change").is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        if d.outside {
                                            caption(ui, "Fora da sub-rede");
                                        }
                                        if !d.detail("change").is_empty() {
                                            ui.colored_label(DARK_GREEN, d.detail("change"));
                                        }
                                    });
                                }
                            },
                        );
                        actions_left = ui.cursor().left();
                        play = video::play_button(ui, d);
                        info = eye_button(ui, d);
                    });
                    let area = ui.min_rect();
                    let area = egui::Rect::from_min_max(
                        area.min + egui::vec2(38., 0.),
                        egui::pos2(actions_left, area.bottom()),
                    );
                    choose = ui
                        .interact(area, ui.id().with(("row", i)), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked();
                });
            if play {
                self.open_preview(i);
            } else if info {
                self.show_info(i);
            } else if choose {
                self.choose(i);
            }
        }
    }
    fn scope_changed(&self) -> bool {
        self.scanned
            && (self.custom_range != self.scanned_range.is_some()
                || self.current_range() != self.scanned_range
                || self.extras() != self.scanned_extra
                || self.ranges().is_err())
    }
    fn last_scope(&self) -> String {
        let range = match self.scanned_range {
            Some((a, b)) => format!(
                "{}{} – {}{}",
                if self.scanned_extra.local {
                    "Local + "
                } else {
                    ""
                },
                Ipv4Addr::from(a),
                Ipv4Addr::from(b),
                if self.scanned_extra.ranges.is_empty() {
                    String::new()
                } else {
                    format!(" + {} faixa(s)", self.scanned_extra.ranges.len())
                }
            ),
            None => "Rede local".into(),
        };
        let link = if self.activity.scan_link.is_empty() {
            self.connection().label()
        } else {
            self.activity.scan_link.clone()
        };
        let when = self
            .activity
            .refreshed
            .split_whitespace()
            .last()
            .unwrap_or("");
        let title = if self.activity.partial_scan {
            "Busca parcial"
        } else {
            "Última busca"
        };
        format!("{title} {when} · {range} · {link}")
    }
    pub(super) fn discover_ui(&mut self, ui: &mut egui::Ui) {
        let width = ui.ctx().screen_rect().width();
        let ready = self.scanned || !self.devices.is_empty();
        if width < THREE {
            if ready && self.connection().usable() {
                egui::CollapsingHeader::new("Editar busca")
                    .id_salt("discovery-options")
                    .show(ui, |ui| self.filters_ui(ui));
            } else {
                self.filters_ui(ui);
            }
        }
        let short = ui.ctx().screen_rect().height() < 550.;
        if short {
            ui.spacing_mut().item_spacing.y = 4.;
        }
        if ready {
            if self.scanned {
                ui.add(
                    egui::Label::new(RichText::new(self.last_scope()).color(SLATE).size(13.))
                        .wrap(),
                )
                .on_hover_text(&self.activity.refreshed);
                if self.busy != "scan" && self.scope_changed() {
                    ui.colored_label(
                        NEW_DEVICE,
                        "Busca alterada. Pesquise novamente para atualizar a lista.",
                    );
                }
            }
            let pending = self.list.status == device_list::StatusFilter::Pending;
            let rows = if pending {
                Vec::new()
            } else {
                self.list.rows(&self.devices)
            };
            ui.horizontal_wrapped(|ui| {
                ui.heading("Equipamentos");
                if width < THREE {
                    self.firewall_button(ui);
                }
                if !pending {
                    ui.label(
                        RichText::new(format!(
                            "{} de {} registros",
                            rows.len(),
                            self.devices.len()
                        ))
                        .color(DARK_GREEN)
                        .strong(),
                    )
                    .on_hover_text(format!("Última busca · {}", self.activity.refreshed));
                }
                let compact = ui.available_width() < 353.;
                if !self.map_view && !pending {
                    ui.toggle_value(
                        &mut self.dense_list,
                        if compact {
                            "Compacta"
                        } else {
                            "Lista compacta"
                        },
                    )
                    .on_hover_text("Alternar o espaçamento das linhas");
                }
                if self.devices.iter().any(Device::has_video) && ui.button("Mosaico").clicked()
                {
                    self.open_mosaic();
                }
                if !pending
                    && ui
                        .add_enabled(
                            !rows.is_empty(),
                            egui::Button::new(if compact { "CSV" } else { "Exportar CSV" }),
                        )
                        .on_hover_text("Exportar os resultados filtrados na ordem atual")
                        .clicked()
                {
                    self.export_rows(&rows);
                }
            });
        }
        self.saved_devices(ui);
        if !ready {
            card(ui, |ui| {
                caption(
                    ui,
                    if self.busy == "scan" {
                        "Buscando equipamentos…"
                    } else if self.connection().wifi_notice().is_some() {
                        "A busca ficará disponível assim que o Wi-Fi estiver pronto."
                    } else {
                        "Escolha a interface e clique em Buscar dispositivos."
                    },
                )
            });
            return;
        }
        self.search_ui(ui);
        self.organization_filters(ui);
        use device_list::StatusFilter::*;
        let narrow_filters = ui.available_width() < 490.;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            ui.selectable_value(&mut self.map_view, false, "Lista");
            ui.selectable_value(&mut self.map_view, true, "Mapa de IPs");
            ui.separator();
            let options = [
                (All, "Todos os estados"),
                (Changed, "Mudanças"),
                (Conflict, "Conflitos"),
                (Cache, "Cache ARP"),
                (Pending, "Sem confirmação"),
            ];
            let current = options
                .iter()
                .find(|(s, _)| *s == self.list.status)
                .unwrap()
                .1;
            egui::ComboBox::from_id_salt("state-filter")
                .selected_text(current)
                .width(158.)
                .show_ui(ui, |ui| {
                    for (state, label) in options {
                        ui.selectable_value(&mut self.list.status, state, label);
                    }
                });
            if !self.map_view && self.list.status != Pending {
                let name = match self.list.sort {
                    SortBy::Ip => "IP",
                    SortBy::Model => "Modelo",
                    SortBy::Mac => "MAC",
                };
                let direction = if self.list.descending {
                    "decrescente"
                } else {
                    "crescente"
                };
                if narrow_filters {
                    ui.end_row();
                }
                egui::ComboBox::from_id_salt("order")
                    .width(180.)
                    .selected_text(format!("{name} · {direction}"))
                    .show_ui(ui, |ui| {
                        for (key, label) in [
                            (SortBy::Ip, "IP"),
                            (SortBy::Model, "Modelo"),
                            (SortBy::Mac, "MAC"),
                        ] {
                            for (descending, order) in [(false, "crescente"), (true, "decrescente")]
                            {
                                if ui
                                    .selectable_label(
                                        self.list.sort == key && self.list.descending == descending,
                                        format!("{label} · {order}"),
                                    )
                                    .clicked()
                                {
                                    self.list.sort = key;
                                    self.list.descending = descending;
                                }
                            }
                        }
                    });
            }
        });
        if self.list.status == Pending {
            let count = self.list.pending_rows(&self.activity.unconfirmed);
            caption(ui,&format!("{} registros da busca anterior sem confirmação na atualização parcial. Ações indisponíveis.",count.len()));
            for i in count {
                let d = &self.activity.unconfirmed[i];
                ui.label(format!(
                    "{}   {}   {}   {}",
                    d.ip,
                    d.model,
                    d.mac,
                    d.detail("origins")
                ));
            }
            return;
        }
        let rows = self.list.rows(&self.devices);
        self.inventory_bar(ui, &rows);
        let before = self.chosen;
        let anchor = ui.cursor().min;
        if width < TWO {
            if let Some(i) = self.chosen {
                egui::CollapsingHeader::new(format!(
                    "Ações do dispositivo  ·  {}",
                    self.devices[i].ip
                ))
                .id_salt("selected-actions")
                .show(ui, |ui| self.summary_ui(ui));
            }
        }
        if self.map_view {
            card(ui, |ui| self.map_ui(ui, &rows));
        } else if self.devices.is_empty() {
            caption(
                ui,
                "Nenhum equipamento encontrado. Você pode informar o IP em Configuração.",
            );
        } else {
            let height = ui.clip_rect().bottom() - ui.cursor().top();
            if height >= 150. {
                egui::ScrollArea::vertical()
                    .id_salt("discovery-list")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.rows_ui(ui, &rows));
            } else {
                self.rows_ui(ui, &rows);
            }
        }
        if width < TWO && before != self.chosen {
            ui.scroll_to_rect(
                egui::Rect::from_min_size(anchor, Vec2::splat(1.)),
                Some(egui::Align::TOP),
            );
        }
    }

    fn map_ui(&mut self, ui: &mut egui::Ui, rows: &[usize]) {
        let cached = rows
            .iter()
            .filter(|&&i| self.devices[i].source == "Cache ARP")
            .count();
        ui.horizontal_wrapped(|ui| {
            let mut key = |color: Color32, text: String| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(12., 12.), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3, color);
                ui.label(text);
                ui.add_space(6.);
            };
            key(
                DARK_GREEN,
                format!("Com resposta ({})", rows.len() - cached),
            );
            key(SLATE, format!("Cache ARP ({cached})"));

            if rows
                .iter()
                .any(|&i| self.devices[i].detail("initialization") == "new")
            {
                key(NEW_DEVICE, "Não inicializado".into());
            }
            if rows.iter().any(|&i| self.devices[i].blocked()) {
                key(Color32::DARK_RED, "Possível conflito".into());
            }
            if self.scanned_range.is_some() && !self.list.filtered() {
                key(SELECT, "Sem resultado".into());
            }
            if rows
                .iter()
                .any(|&i| !self.devices[i].detail("change").is_empty())
            {
                ui.label("• Mudança desde a última busca completa");
            }
        });
        if self.scanned_range.is_some() && !self.list.filtered() {
            caption(ui, "Um endereço sem resposta pode estar em uso.");
        }
        ui.separator();
        let mut visible = vec![false; self.devices.len()];
        for &i in rows {
            visible[i] = true;
        }
        let mut cells = address_cells(self.scanned_range, &self.devices);
        for &(a, b) in &self.scanned_extra.ranges {
            for ip in a..=b {
                cells.entry(ip).or_default();
            }
        }
        let mut group = None;
        let mut items = Vec::new();
        for (ip, indices) in cells {
            let ids: Vec<_> = indices.into_iter().filter(|&idx| visible[idx]).collect();
            if ids.is_empty() && self.list.filtered() {
                continue;
            }
            if group != Some(ip >> 8) {
                self.draw_cells(ui, &items);
                items.clear();
                group = Some(ip >> 8);
                let [a, b, c, _] = Ipv4Addr::from(ip).octets();
                ui.strong(format!("{a}.{b}.{c}.x"));
            }
            items.push((ip, ids));
        }
        self.draw_cells(ui, &items);
        if rows.is_empty() {
            caption(ui, "Nenhum dispositivo correspondente.");
        }
    }
    fn draw_cells(&mut self, ui: &mut egui::Ui, items: &[(u32, Vec<usize>)]) {
        let local = self.scanned_range.is_none();
        let n = if local {
            ((ui.available_width() + 5.) / 148.).floor().clamp(1., 8.) as usize
        } else {
            ((ui.available_width() + 5.) / 52.).floor().clamp(1., 16.) as usize
        };
        let w = ((ui.available_width() + 5.) / n as f32 - 5.).floor();
        for chunk in items.chunks(n) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.;
                for (ip, ids) in chunk {
                    let selected = ids.iter().any(|&idx| Some(idx) == self.chosen);
                    let live = ids
                        .iter()
                        .any(|&idx| self.devices[idx].source != "Cache ARP");
                    let conflict = ids.iter().any(|&idx| self.devices[idx].blocked());
                    let (fill, fg) = if conflict {
                        (Color32::DARK_RED, Color32::WHITE)
                    } else if ids
                        .iter()
                        .any(|&i| self.devices[i].detail("initialization") == "new")
                    {
                        (NEW_DEVICE, Color32::WHITE)
                    } else if live {
                        (DARK_GREEN, Color32::WHITE)
                    } else if ids.is_empty() {
                        (SELECT, SLATE)
                    } else {
                        (SLATE, Color32::WHITE)
                    };
                    let (r, resp) = ui.allocate_exact_size(
                        egui::vec2(w, if local { 50. } else { 36. }),
                        if ids.is_empty() {
                            egui::Sense::hover()
                        } else {
                            egui::Sense::click()
                        },
                    );
                    ui.painter().rect_filled(r, 5, fill);
                    if ids
                        .iter()
                        .any(|&i| !self.devices[i].detail("change").is_empty())
                    {
                        ui.painter()
                            .circle_filled(r.left_top() + egui::vec2(6., 6.), 2.5, fg);
                    }
                    if selected || (!ids.is_empty() && resp.hovered()) {
                        ui.painter().rect_stroke(
                            r.expand(1.),
                            5,
                            (2., GREEN),
                            egui::StrokeKind::Outside,
                        );
                    }
                    let label = format!(
                        "{}{}",
                        if local {
                            Ipv4Addr::from(*ip).to_string()
                        } else {
                            (ip & 255).to_string()
                        },
                        if ids.len() > 1 {
                            "+"
                        } else if conflict {
                            "!"
                        } else {
                            ""
                        }
                    );
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::monospace(14.),
                        fg,
                    );
                    let clicked = resp.clicked();
                    resp.on_hover_ui(|ui| {
                        ui.strong(Ipv4Addr::from(*ip).to_string());
                        for &idx in ids {
                            let d = &self.devices[idx];
                            ui.label(format!("{}  {}  {}", d.model, d.mac, d.source));
                            ui.label(d.state().0);
                            if !d.detail("change").is_empty() {
                                ui.label(d.detail("change"));
                            }
                        }
                        if ids.len() > 1 {
                            ui.label("Clique para alternar entre dispositivos.");
                        }
                    });
                    if clicked && !ids.is_empty() {
                        let next = ids
                            .iter()
                            .position(|&idx| Some(idx) == self.chosen)
                            .map_or(0, |j| (j + 1) % ids.len());
                        self.choose(ids[next]);
                    }
                }
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wifi_notice_tracks_connectivity() {
        let mut link = Link::default();
        assert!(link.wifi_notice().is_none());
        link.wireless = true;
        assert!(link.wifi_notice().unwrap().contains("Conecte-se"));
        assert!(!link.usable());
        link.up = true;
        assert!(link.wifi_notice().unwrap().contains("IPv4"));
        assert!(!link.usable());
        link.ip = "10.0.0.20".into();
        assert!(link.usable() && link.wifi_notice().is_none());
        link.up = false;
        assert!(!link.usable() && link.wifi_notice().is_some());
    }
    #[test]
    fn range_map() {
        let cells = address_cells(bounds("10.0.0.254", "10.0.1.1"), &[]);
        assert_eq!(cells.len(), 4);
        assert_eq!(
            address_cells(bounds("10.0.0.0", "10.0.3.255"), &[]).len(),
            1024
        );
        assert!(bounds("10.0.0.0", "10.0.4.0").is_none());
        assert!(bounds("10.0.0.2", "10.0.0.1").is_none());
    }
    #[test]
    fn last_scope_is_not_the_draft() {
        let mut a = App::with_bridge(Bridge {
            tx: std::sync::mpsc::channel().0,
            rx: std::sync::mpsc::channel().1,
        });
        a.scanned = true;
        a.activity.scan_link = "Ethernet".into();
        a.activity.refreshed = "2026-12-18 09:02:01".into();
        assert!(!a.scope_changed());
        a.custom_range = true;
        assert!(a.scope_changed());
        a.range_start = "192.0.2.1".into();
        a.range_end = "192.0.2.32".into();
        a.scanned_range = a.current_range();
        assert!(!a.scope_changed());
        let original = a.last_scope();
        assert!(original.contains("192.0.2.32") && original.contains("09:02:01"));
        a.range_end = "192.0.2.99".into();
        assert!(a.scope_changed());
        assert_eq!(original, a.last_scope());
        a.custom_range = false;
        assert!(a.scope_changed());
        assert_eq!(original, a.last_scope());
    }
    #[test]
    fn conflict_visible_after_filter_and_details_blocked() {
        let (tx, jobs) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        for n in [1, 2] {
            app.devices.push(Device {
                ip: "10.0.0.10".into(),
                mac: format!("02-00-00-00-00-0{n}"),
                source: "SDK".into(),
                model: format!("Camera {n}"),
                web: "http://10.0.0.10".into(),
                onvif: "http://10.0.0.10/onvif".into(),
                outside: false,
                info: [("conflict".into(), "true".into())].into(),
            });
        }
        let cells = address_cells(None, &app.devices);
        assert_eq!(cells.values().next().unwrap(), &vec![0, 1]);
        app.list.query = "Camera 2".into();
        assert_eq!(app.list.rows(&app.devices), [1]);
        app.show_info(1);
        assert!(app.details.is_none() && app.error);
        assert_eq!(app.conflict_view.as_deref(), Some("10.0.0.10"));
        assert!(jobs.try_recv().is_err());
        app.conflict_view = None;
        app.select_device(1);
        app.request("panel");
        assert!(jobs.try_recv().is_err() && app.error);
        app.chosen = None;
        app.url = "http://10.0.0.21".into();
        app.request("panel");
        assert!(jobs.try_recv().unwrap()["conflicts"]
            .as_array()
            .unwrap()
            .contains(&json!("10.0.0.10")));
    }
    #[test]
    fn pending_survives_scan_and_switch() {
        let (tx, jobs) = std::sync::mpsc::channel();
        let mut app = App::with_bridge(Bridge {
            tx,
            rx: std::sync::mpsc::channel().1,
        });
        app.links.push(Link {
            id: "nic".into(),
            ip: "10.0.0.2".into(),
            up: true,
            ..Default::default()
        });
        let mac = "02-00-00-00-00-01";
        app.verification = Some(
            json!({"op":"verify_mac","adapter":"nic","local":"10.0.0.1","url":"http://10.0.0.3","address":"10.0.0.4","prefix":24,"dhcp":false,"mac":mac,"mode":"onvif","gateway":"10.0.0.1"}),
        );
        app.request("scan");
        assert_eq!(jobs.try_recv().unwrap()["op"], "scan");
        app.receive(Reply{op:"scan".into(),result:Ok(json!({"devices":[{"ip":"10.0.0.7","mac":"02-00-00-00-00-07","source":"SDK","model":"B","info":{},"web":"http://10.0.0.7","onvif":"http://10.0.0.7/onvif","outside":false}],"warnings":[]}))}).unwrap();
        app.select_device(0);
        app.password = "different camera".into();
        app.links[0].id = "wifi".into();
        app.request("verify_mac");
        assert!(jobs.try_recv().is_err());
        app.links[0].id = "nic".into();
        app.request("apply");
        assert!(jobs.try_recv().is_err());
        app.retry_password = "original".into();
        app.request("verify_mac");
        let req = jobs.try_recv().unwrap();
        assert_eq!(req["local"], "10.0.0.2");
        assert_eq!(req["password"], "original");
        assert_eq!(req["mac"], mac);
        let reply = |mac: &str| Reply {
            op: "verify_mac".into(),
            result: Ok(
                json!({"confirmed":true,"networkConfirmed":true,"network":{"address":"10.0.0.4","prefix":24,"gateway":"10.0.0.1","dhcp":false},"ip":"10.0.0.4","mac":mac}),
            ),
        };
        assert!(app.receive(reply("02-00-00-00-00-07")).is_err());
        assert!(app.verification.is_some());
        app.receive(Reply {
            op: "verify_mac".into(),
            result: Ok(
                json!({"confirmed":true,"networkConfirmed":false,"ip":"10.0.0.4","mac":mac}),
            ),
        })
        .unwrap();
        assert!(app.verification.is_some() && app.error);
        app.receive(reply(mac)).unwrap();
        assert!(app.verification.is_none());
        assert_eq!(app.devices[app.chosen.unwrap()].ip, "10.0.0.7");
        assert_eq!(app.devices.last().unwrap().detail("mask"), "255.255.255.0");
        assert_eq!(app.devices.last().unwrap().detail("gateway"), "10.0.0.1");
        assert_eq!(app.devices.len(), 2);
    }
    #[test]
    fn layouts_without_network() {
        let mut app = App::with_bridge(Bridge {
            tx: std::sync::mpsc::channel().0,
            rx: std::sync::mpsc::channel().1,
        });
        app.devices = (1..=4)
            .map(|n| Device {
                ip: format!("10.0.0.{n}"),
                model: "VIP 3260".into(),
                mac: format!("02:00:00:00:00:0{n}"),
                web: format!("http://10.0.0.{n}/"),
                onvif: format!("http://10.0.0.{n}/onvif"),
                source: "SDK".into(),
                info: Default::default(),
                outside: false,
            })
            .collect();
        assert_eq!(app.devices[0].state().0, "Estado desconhecido");
        app.devices[0]
            .info
            .insert("initialization".into(), "new".into());
        assert_eq!(app.devices[0].state().0, "Não inicializado");
        app.devices[1]
            .info
            .insert("initialization".into(), "ready".into());
        assert_eq!(app.devices[1].state().0, "Inicializado");
        app.scanned = true;
        app.custom_range = true;
        app.scanned_range = bounds("10.0.0.1", "10.0.0.255");
        app.choose(0);
        app.password = "test".into();
        app.choose(1);
        assert!(app.password.is_empty());
        assert_eq!(app.chosen, Some(1));
        assert!(app.page == Page::Discovery);
        let ctx = egui::Context::default();
        navigation::style(&ctx);
        app.confirm = true;
        app.navigate(Page::Maintenance);
        assert!(app.page == Page::Discovery);
        app.confirm = false;
        app.show_info(1);
        for size in [egui::vec2(525., 430.), egui::vec2(1920., 1080.)] {
            let mut rect = egui::Rect::NOTHING;
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        rect = app.device_modal(ctx).unwrap();
                    },
                );
            }
            assert!(
                rect.width() <= 410. && rect.height() < size.y && rect.width() > 350.,
                "{rect:?}"
            );
        }
        app.details = None;
        app.inventory
            .observe(&mut app.devices, None, "2026-12-16 12:00");
        for w in [525., 830., 1080., 1150., 1160., 1920.] {
            for (page, map) in [
                (Page::Discovery, false),
                (Page::Discovery, true),
                (Page::Configuration, false),
                (Page::Maintenance, false),
                (Page::Credentials, false),
                (Page::History, false),
                (Page::Inventory, false),
                (Page::Batch, false),
            ] {
                if w == 1920. {
                    app.scanned_range = None;
                }
                app.page = page;
                app.map_view = map;
                let result = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, 650.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        app.navigation(ctx);
                        app.workspace_panels(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            if !matches!(
                                page,
                                Page::Discovery | Page::History | Page::Batch | Page::Inventory
                            ) {
                                app.editor_header(ui);
                            }
                            match page {
                                Page::Discovery => app.discover_ui(ui),
                                Page::Configuration => app.config_ui(ui),
                                Page::Maintenance => app.maintenance_ui(ui),
                                Page::Credentials => app.credentials_ui(ui),
                                Page::History => app.history_ui(ui),
                                Page::Inventory => app.inventory_ui(ui),
                                Page::Batch => app.batch_ui(ui),
                            }
                        });
                    },
                );
                assert!(!result.shapes.is_empty());
            }
        }
    }
}

#[test]
fn aligned_device_actions() {
    let mut a = App::with_bridge(Bridge {
        tx: std::sync::mpsc::channel().0,
        rx: std::sync::mpsc::channel().1,
    });
    for kind in ["IPC", "TS"] {
        a.devices.push(Device {
            ip: "192.0.2.1".into(),
            model: kind.into(),
            mac: String::new(),
            web: "http://192.0.2.1/".into(),
            onvif: String::new(),
            source: "SDK".into(),
            info: [
                ("kind".into(), kind.into()),
                ("videoInputs".into(), "1".into()),
            ]
            .into(),
            outside: false,
        });
    }
    for (width, gap) in [(360., 8.), (720., 10.), (1440., 8.)] {
        for dense in [true, false] {
            a.dense_list = dense;
            let ctx = egui::Context::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 700.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        a.rows_ui(ui, &[0, 1]);
                    });
                },
            );
            let eyes = out
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    egui::Shape::Circle(c) if c.radius == 2.4 && c.fill == DARK_GREEN => {
                        Some(c.center.x)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(eyes.len(), 2);
            assert!(
                (eyes[0] - eyes[1]).abs() < 1. && eyes[0] + 19. <= width,
                "{eyes:?}"
            );
        }
    }
}
