use super::*;

const PAGES: [(Page, &str); 7] = [
    (Page::Discovery, "Descoberta"),
    (Page::Inventory, "Inventário"),
    (Page::Batch, "Central"),
    (Page::Configuration, "Configuração"),
    (Page::Maintenance, "Manutenção"),
    (Page::Credentials, "Credenciais"),
    (Page::History, "Histórico"),
];

pub(super) fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    let mut s = egui::Style::default();
    s.visuals = egui::Visuals::light();
    let v = &mut s.visuals;
    v.override_text_color = Some(INK);
    v.panel_fill = WALL;
    v.window_fill = Color32::WHITE;
    v.extreme_bg_color = Color32::WHITE;
    v.selection.bg_fill = SELECT;
    v.selection.stroke = egui::Stroke::new(1.5_f32, DARK_GREEN);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1_f32, BORDER);
    for (widget, fill, stroke) in [
        (&mut v.widgets.inactive, Color32::WHITE, BORDER),
        (
            &mut v.widgets.hovered,
            Color32::from_rgb(242, 250, 245),
            DARK_GREEN,
        ),
        (&mut v.widgets.active, SELECT, DARK_GREEN),
        (&mut v.widgets.open, SELECT, DARK_GREEN),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = egui::Stroke::new(1_f32, stroke);
        widget.corner_radius = egui::CornerRadius::same(5);
        widget.expansion = 0.;
    }
    s.spacing.item_spacing = Vec2::new(8., 8.);
    s.spacing.button_padding = Vec2::new(9., 5.);
    s.spacing.interact_size.y = 32.;
    s.spacing.text_edit_width = 220.;
    s.text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
    s.text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(14.));
    s.text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(19.));
    let s = std::sync::Arc::new(s);
    ctx.set_style_of(egui::Theme::Dark, s.clone());
    ctx.set_style_of(egui::Theme::Light, s);
}

impl App {
    pub(super) fn navigate(&mut self, page: Page) {
        if self.page == page || !self.busy.is_empty() || self.confirm || self.batch.locked() {
            return;
        }
        self.activity.clear = false;
        self.review_login = Default::default();
        self.vault.reset();
        self.maintenance = Default::default();
        if page == Page::Configuration {
            self.enter_configuration();
        } else {
            self.page = page;
        }
    }
    pub(super) fn navigation(&mut self, ctx: &egui::Context) {
        let wide = ctx.screen_rect().width() >= 1100.;
        let compact = ctx.screen_rect().width() < 640.;
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(INK)
                    .inner_margin(egui::Margin::symmetric(16, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(30.), egui::Sense::hover());
                    ui.painter().rect_filled(r, 6, GREEN);
                    let port = r.shrink(6.);
                    ui.painter().rect_stroke(
                        port,
                        1,
                        (1.7, Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                    for n in 0..4 {
                        let x = port.left() + 4.5 + n as f32 * 3.;
                        ui.painter().line_segment(
                            [
                                egui::pos2(x, port.top() + 1.),
                                egui::pos2(x, port.top() + 6.),
                            ],
                            (1.4, Color32::WHITE),
                        );
                    }
                    ui.label(
                        RichText::new(if compact {
                            "Dispositivos"
                        } else {
                            "Dispositivos Ethernet"
                        })
                        .color(Color32::WHITE)
                        .size(18.)
                        .strong(),
                    );
                    let mut next = self.page;
                    ui.add_enabled_ui(
                        self.busy.is_empty() && !self.confirm && !self.batch.locked(),
                        |ui| {
                            if wide {
                                ui.add_space(10.);
                                ui.spacing_mut().item_spacing.x = 20.;
                                for (page, label) in PAGES {
                                    let active = page == self.page;
                                    let color = if active {
                                        Color32::WHITE
                                    } else {
                                        Color32::from_gray(223)
                                    };
                                    let button =
                                        egui::Button::new(RichText::new(label).color(color))
                                            .frame(false);
                                    let resp = ui.add(button);
                                    let r = resp.rect;
                                    if active || resp.hovered() || resp.has_focus() {
                                        let y = r.bottom() + 7.;
                                        ui.painter().hline(
                                            r.x_range(),
                                            y,
                                            (3., if active { GREEN } else { Color32::WHITE }),
                                        );
                                    }
                                    if resp.clicked() {
                                        next = page;
                                    }
                                }
                            } else {
                                ui.add_space(6.);
                                let label = PAGES.iter().find(|(p, _)| *p == next).unwrap().1;
                                egui::ComboBox::from_id_salt("navigation")
                                    .width(if compact { 145. } else { 185. })
                                    .truncate()
                                    .selected_text(format!("Menu  ·  {label}"))
                                    .show_ui(ui, |ui| {
                                        for (page, label) in PAGES {
                                            ui.selectable_value(&mut next, page, label);
                                        }
                                    });
                            }
                        },
                    );
                    self.navigate(next);
                    let show_version = ui.available_width() > 255.;
                    {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.display.menu(ui);
                            if show_version {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  ·  {} bits",
                                        env!("CARGO_PKG_VERSION"),
                                        usize::BITS
                                    ))
                                    .size(12.)
                                    .color(Color32::from_gray(215)),
                                );
                            }
                        });
                    }
                });
            });
    }
}
