//! Inicialização gráfica independente do motor de rede e dos dados de câmera.
use super::{egui, navigation, App, Bridge};
use eframe::{egui_wgpu, wgpu};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, MessageBoxW, MB_ICONERROR, MB_OK, SM_REMOTESESSION,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    OpenGl,
    Gpu,
    Software,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::OpenGl => "OpenGL",
            Self::Gpu => "DirectX 12 · GPU",
            Self::Software => "DirectX 12 · software (WARP)",
        }
    }
}
fn modes(remote: bool, software: bool) -> Vec<Mode> {
    use Mode::*;
    if software {
        vec![Software]
    } else if remote {
        vec![Gpu, Software, OpenGl]
    } else {
        vec![OpenGl, Gpu, Software]
    }
}
fn compatible(kind: wgpu::DeviceType, mode: Mode) -> bool {
    match mode {
        Mode::Software => kind == wgpu::DeviceType::Cpu,
        Mode::Gpu => kind != wgpu::DeviceType::Cpu,
        Mode::OpenGl => false,
    }
}
fn select(options: &mut eframe::NativeOptions, mode: Mode, simulate_missing_gpu: bool) {
    options.run_and_return = true;
    if mode == Mode::OpenGl {
        options.renderer = eframe::Renderer::Glow;
        return;
    }
    options.renderer = eframe::Renderer::Wgpu;
    let mut setup = egui_wgpu::WgpuSetupCreateNew::default();
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
        if simulate_missing_gpu && mode == Mode::Gpu {
            return Err("Teste sem GPU".into());
        }
        adapters
            .iter()
            .filter(|a| {
                let info = a.get_info();
                info.backend == wgpu::Backend::Dx12
                    && compatible(info.device_type, mode)
                    && surface.is_none_or(|s| a.is_surface_supported(s))
            })
            .min_by_key(|a| match a.get_info().device_type {
                wgpu::DeviceType::DiscreteGpu => 0,
                wgpu::DeviceType::IntegratedGpu => 1,
                _ => 2,
            })
            .cloned()
            .ok_or_else(|| format!("Nenhum adaptador compatível com {}", mode.name()))
    }));
    options.wgpu_options.wgpu_setup = egui_wgpu::WgpuSetup::CreateNew(setup);
}
fn record(message: &str) -> Option<PathBuf> {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} | {} | x{} | {}\r\n",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        env!("CARGO_PKG_VERSION"),
        usize::BITS,
        message
            .chars()
            .filter(|c| !c.is_control())
            .take(1200)
            .collect::<String>()
    );
    for root in [
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        Some(std::env::temp_dir()),
    ]
    .into_iter()
    .flatten()
    {
        let dir = root.join("DispositivosEthernet");
        if fs::create_dir_all(&dir).is_err() {
            continue;
        }
        let path = dir.join("inicializacao.log");
        if fs::metadata(&path).is_ok_and(|m| m.len() > 512 * 1024) {
            let _ = fs::rename(&path, dir.join("inicializacao-anterior.log"));
        }
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
            if f.write_all(line.as_bytes()).is_ok() {
                return Some(path);
            }
        }
    }
    None
}
fn alert(msg: &str) {
    let text: Vec<_> = msg.encode_utf16().chain([0]).collect();
    let title: Vec<_> = "Dispositivos Ethernet · Falha gráfica"
        .encode_utf16()
        .chain([0])
        .collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_ICONERROR | MB_OK,
        );
    }
}

// A prova usa a interface real com canais desconectados e sem abrir o inventário.
// Somente --teste-grafico --amostra salva a janela sintética. Nunca captura o desktop.
struct Probe {
    app: App,
    start: Instant,
    frames: u32,
    painted: Arc<AtomicBool>,
}
impl eframe::App for Probe {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.last_poll = Instant::now();
        self.app.status = "Prévia da interface · dados de demonstração".into();
        eframe::App::update(&mut self.app, ctx, frame);
        self.frames += 1;
        let sample = std::env::args_os().any(|a| a == "--amostra");
        if sample && self.frames == 2 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        if self.frames >= (if sample { 14 } else { 5 }) && self.frames % 3 == 2 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let style = ctx.style();
        let valid = ctx.input(|i| {
            i.events.iter().any(|event| {
                if let egui::Event::Screenshot { image, .. } = event {
                    if image.width() < 100
                        || image.height() < 100
                        || image[(image.width() - 8, image.height() - 8)].g() < 120
                    {
                        return false;
                    }
                    if sample {
                        if let Ok(file) = fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open("amostra-6162.jpg")
                        {
                            let rgb = image
                                .pixels
                                .iter()
                                .flat_map(|c| [c.r(), c.g(), c.b()])
                                .collect::<Vec<_>>();
                            let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(file, 95)
                                .encode(
                                    &rgb,
                                    image.width() as u32,
                                    image.height() as u32,
                                    image::ExtendedColorType::Rgb8,
                                );
                        }
                    }
                    return style.visuals.selection.bg_fill == super::SELECT
                        && style.spacing.interact_size.y == 32.
                        && image.pixels.len() > 10000
                        && image
                            .pixels
                            .iter()
                            .step_by(101)
                            .any(|c| *c != image.pixels[0]);
                }
                false
            })
        });
        if valid || self.start.elapsed() > Duration::from_secs(12) {
            self.painted.store(valid, Ordering::Relaxed);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.request_repaint_after(Duration::from_millis(70));
        }
    }
}

pub(super) fn launch() {
    let has = |flag: &str| std::env::args_os().skip(1).any(|arg| arg == flag);
    let test = has("--teste-grafico");
    let software = has("--software");
    let simulate = test && has("--simular-sem-gpu");
    let remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
        || std::env::var("SESSIONNAME").is_ok_and(|s| s.to_ascii_uppercase().starts_with("RDP-"));
    let mut plan = modes(remote || simulate, software);
    if test && has("--directx") && !software && !simulate {
        plan = vec![Mode::Gpu];
    }
    let mut failures = Vec::new();
    record(&format!(
        "Início · RDP={remote} · teste={test} · software={software}"
    ));
    for mode in plan {
        record(&format!("Tentativa · {}", mode.name()));
        let ready = Arc::new(AtomicBool::new(false));
        let painted = Arc::new(AtomicBool::new(false));
        let initialized = ready.clone();
        let captured = painted.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut options = super::window_options();
            if test && has("--amostra") {
                options.viewport = options.viewport.with_maximized(true);
            }
            select(&mut options, mode, simulate);
            eframe::run_native(
                "Dispositivos Ethernet",
                options,
                Box::new(move |cc| {
                    let adapter = cc
                        .wgpu_render_state
                        .as_ref()
                        .map(|rs| rs.adapter.get_info().name)
                        .unwrap_or_default();
                    record(&format!("Inicializado · {} · {adapter}", mode.name()));
                    initialized.store(true, Ordering::Relaxed);
                    if test {
                        navigation::style(&cc.egui_ctx);
                        let mut app = App::with_bridge(Bridge {
                            tx: std::sync::mpsc::channel().0,
                            rx: std::sync::mpsc::channel().1,
                        });
                        app.last_poll = Instant::now();
                        app.links.push(super::Link {
                            id: "demo".into(),
                            name: "Ethernet".into(),
                            description: "Interface de demonstração".into(),
                            ip: "192.0.2.10".into(),
                            up: true,
                            wireless: false,
                            ..Default::default()
                        });
                        Ok(Box::new(Probe {
                            app,
                            start: Instant::now(),
                            frames: 0,
                            painted: captured,
                        }) as Box<dyn eframe::App>)
                    } else {
                        Ok(Box::new(App::new(cc)) as Box<dyn eframe::App>)
                    }
                }),
            )
        }));
        let started = ready.load(Ordering::Relaxed);
        let error = match result {
            Ok(Ok(())) if started && (!test || painted.load(Ordering::Relaxed)) => {
                if test {
                    record(&format!("Quadro validado · {}", mode.name()));
                    println!(
                        "{}",
                        serde_json::json!({"ok":true,"renderer":mode.name(),"rdp":remote,"bits":usize::BITS,"fallback":!failures.is_empty()})
                    );
                }
                return;
            }
            Ok(Ok(())) => "Nenhum quadro confirmado".to_string(),
            Ok(Err(e)) => format!("{e:?}"),
            Err(_) => "Falha interna do renderizador".into(),
        };
        let detail = format!("{} · {error}", mode.name());
        record(&detail);
        failures.push(detail);
        // Never restart a working session or repeat operations after an app error.
        if started {
            break;
        }
    }
    let location = record("Interface encerrada com erro")
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "Não foi possível gravar o registro.".into());
    if test {
        println!(
            "{}",
            serde_json::json!({"ok":false,"errors":failures,"rdp":remote,"bits":usize::BITS})
        );
    } else {
        let tip = if software {
            "Tente abrir sem --software."
        } else {
            "Confira o driver gráfico e os componentes DirectX desta sessão."
        };
        alert(&format!("Não foi possível executar a interface gráfica.\n\n{tip}\n\nRegistro de inicialização\n{location}"));
    }
    std::process::exit(1);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_order() {
        assert_eq!(
            modes(false, false),
            [Mode::OpenGl, Mode::Gpu, Mode::Software]
        );
        assert_eq!(
            modes(true, false),
            [Mode::Gpu, Mode::Software, Mode::OpenGl]
        );
        for remote in [false, true] {
            assert_eq!(modes(remote, true), [Mode::Software]);
        }
    }
    #[test]
    fn software_is_cpu_only() {
        for kind in [
            wgpu::DeviceType::DiscreteGpu,
            wgpu::DeviceType::IntegratedGpu,
            wgpu::DeviceType::VirtualGpu,
            wgpu::DeviceType::Cpu,
        ] {
            assert_eq!(
                compatible(kind, Mode::Software),
                kind == wgpu::DeviceType::Cpu
            );
            assert_ne!(
                compatible(kind, Mode::Software),
                compatible(kind, Mode::Gpu)
            );
        }
    }
}
