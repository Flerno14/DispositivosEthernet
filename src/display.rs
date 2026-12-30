use super::{egui, Color32, RichText, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::PathBuf;
use windows_sys::Win32::{
    Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST},
    UI::Shell::GetScaleFactorForMonitor,
};
const STEPS: [u16; 4] = [100, 125, 150, 175];

fn preference(s: &str) -> Option<u16> {
    s.trim().parse().ok().filter(|n| STEPS.contains(n))
}
fn target(choice: Option<u16>, monitor: f32, logical: Vec2) -> f32 {
    // Window size before app zoom, in system logical units. Do not resize the OS window.
    let desired = choice.map_or(monitor.max(1.25), |v| v as f32 / 100.);
    let fit = (logical.x / 525.).min(logical.y / 430.).max(1.);
    (desired / monitor).min(fit)
}
fn monitor_scale(frame: &eframe::Frame, fallback: f32) -> f32 {
    if let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|w| w.as_raw()) {
        unsafe {
            let mon = MonitorFromWindow(h.hwnd.get() as _, MONITOR_DEFAULTTONEAREST);
            let mut pct = 0;
            if !mon.is_null()
                && GetScaleFactorForMonitor(mon, &mut pct) == 0
                && (100..=500).contains(&pct)
            {
                return pct as f32 / 100.;
            }
        }
    }
    fallback.max(1.)
}
pub(super) struct Scale {
    path: Option<PathBuf>,
    choice: Option<u16>,
    effective: u16,
    limited: bool,
    failed: bool,
}
impl Default for Scale {
    fn default() -> Self {
        Self {
            path: None,
            choice: None,
            effective: 125,
            limited: false,
            failed: false,
        }
    }
}
impl Scale {
    pub fn load() -> Self {
        let path = std::env::var_os("LOCALAPPDATA").map(|p| {
            PathBuf::from(p)
                .join("DispositivosEthernet")
                .join("escala.txt")
        });
        let choice = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| preference(&s));
        Self {
            path,
            choice,
            ..Self::default()
        }
    }
    fn choose(&mut self, choice: Option<u16>, ctx: &egui::Context) {
        self.choice = choice;
        self.failed = self.path.as_ref().is_none_or(|p| {
            let value = choice.map_or("auto".into(), |v| v.to_string());
            std::fs::create_dir_all(p.parent().unwrap())
                .and_then(|_| std::fs::write(p, value))
                .is_err()
        });
        ctx.request_repaint();
    }
    pub fn update(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let step = ctx.input_mut(|i| {
            let pressed = |i: &mut egui::InputState, k| i.consume_key(egui::Modifiers::COMMAND, k);
            if pressed(i, egui::Key::Num0) {
                Some(0)
            } else if pressed(i, egui::Key::Plus) || pressed(i, egui::Key::Equals) {
                Some(1)
            } else if pressed(i, egui::Key::Minus) {
                Some(-1)
            } else {
                None
            }
        });
        let monitor = monitor_scale(frame, ctx.native_pixels_per_point().unwrap_or(1.));
        if let Some(step) = step {
            let n = self
                .choice
                .unwrap_or((monitor.max(1.25) * 100.).round() as u16);
            let choice = match step {
                0 => None,
                1 => Some(STEPS.into_iter().find(|x| *x > n).unwrap_or(175)),
                _ => Some(STEPS.into_iter().rev().find(|x| *x < n).unwrap_or(100)),
            };
            self.choose(choice, ctx);
        }
        let old = ctx.zoom_factor();
        let zoom = target(self.choice, monitor, ctx.screen_rect().size() * old);
        self.effective = (zoom * monitor * 100.).round() as u16;
        self.limited = self.effective < self.choice.unwrap_or(125);
        if (old - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }
    }
    pub fn menu(&mut self, ui: &mut egui::Ui) {
        let title = format!(
            "Escala {}%{}",
            self.effective,
            if self.failed { " !" } else { "" }
        );
        ui.scope(|ui| {
            let w = &mut ui.visuals_mut().widgets;
            for v in [&mut w.inactive, &mut w.hovered, &mut w.open, &mut w.active] {
                v.weak_bg_fill = Color32::from_rgb(63, 65, 64);
                v.bg_stroke = egui::Stroke::new(1_f32, Color32::from_gray(115));
            }
            ui.menu_button(RichText::new(title).size(13.).color(Color32::WHITE), |ui| {
                ui.set_style(ui.ctx().style());
                ui.set_width(224.);
                ui.strong("Escala da interface");
                for v in [None, Some(100), Some(125), Some(150), Some(175)] {
                    let name = v.map_or("Automática".to_owned(), |x| format!("{x}%"));
                    if ui.selectable_label(v == self.choice, name).clicked() {
                        self.choose(v, ui.ctx());
                        ui.close_menu();
                    }
                }
                ui.separator();
                ui.label("Automática usa 125% ou a escala do Windows se for maior.");
                if self.limited {
                    ui.label("Amplie a janela para usar a escala escolhida.");
                }
                if self.failed {
                    ui.colored_label(
                        Color32::DARK_RED,
                        "Não foi possível salvar. Ajuste válido nesta sessão.",
                    );
                }
                ui.small("Ctrl + / −  ·  Ctrl 0 para automático");
            })
            .response
            .on_hover_text("Ajustar escala da interface");
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notebook_baseline_and_manual() {
        for m in [1., 1.25, 1.5, 1.75] {
            let size = Vec2::new(1920., 1000.) / m;
            assert_eq!(target(None, m, size) * m, m.max(1.25));
            for v in STEPS {
                let z = target(Some(v), m, size);
                assert!((z * m - v as f32 / 100.).abs() < 0.001);
                for _ in 0..20 {
                    assert!((target(Some(v), m, (size / z) * z) - z).abs() < 0.001);
                }
            }
        }
        assert_eq!(target(Some(175), 1., Vec2::new(525., 430.)), 1.);
        assert_eq!(preference("175"), Some(175));
        assert_eq!(preference("999"), None);
    }
    #[test]
    fn same_style_after_each_system_theme() {
        let ctx = egui::Context::default();
        super::super::navigation::style(&ctx);
        for t in [egui::Theme::Light, egui::Theme::Dark, egui::Theme::Light] {
            for m in [1., 1.25, 1.5, 1.75] {
                let mut input = egui::RawInput {
                    system_theme: Some(t),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(m);
                let _ = ctx.run(input, |ctx| {
                    let s = ctx.style();
                    assert_eq!(s.spacing.interact_size.y, 32.);
                    assert_eq!(s.visuals.selection.bg_fill, super::super::SELECT);
                    assert_eq!(s.visuals.widgets.inactive.weak_bg_fill, Color32::WHITE);
                    assert_eq!(s.spacing.button_padding, Vec2::new(9., 5.));
                    assert_eq!(s.text_styles[&egui::TextStyle::Body].size, 14.);
                    assert_eq!(ctx.pixels_per_point(), m);
                });
            }
        }
    }
}
