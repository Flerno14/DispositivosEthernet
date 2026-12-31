//! Stable updates only. App::with_bridge (tests and graphics probe) never contacts GitHub.
mod catalog;
mod center;
mod http;
mod install;
mod versions;
use super::{caption, egui, primary, storage, App, Page};
use catalog::{Offer, CURRENT};
use install::{Download, Progress};
use std::{
    path::PathBuf,
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
type Result<T> = std::result::Result<T, String>;
const DAY: u64 = 86400;

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(default)]
struct Prefs {
    check: bool,
    auto: bool,
    later: u64,
    keep: u8,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            check: true,
            auto: false,
            later: 0,
            keep: 0,
        }
    }
}
enum Outcome {
    Found(String, Option<Offer>),
    Ready(Download),
    Started,
    Scanned(Result<install::backups::Listing>),
}
#[derive(Default)]
pub(super) struct Updates {
    path: Option<PathBuf>,
    prefs: Prefs,
    versions: versions::Versions,
    journal: center::Journal,
    journal_error: bool,
    pub(super) open: bool,
    prompt: bool,
    last: Option<Instant>,
    message: String,
    error: bool,
    save_error: bool,
    job: Option<Receiver<Result<Outcome>>>,
    offer: Option<Offer>,
    progress: Option<Progress>,
    ready: Option<Download>,
    deadline: Option<Instant>,
    applying: bool,
    stamp: Option<(u64, u64, u64)>,
    ack: u8,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Updates {
    pub(super) fn load() -> Self {
        let path = std::env::var_os("LOCALAPPDATA").map(|p| {
            PathBuf::from(p)
                .join("DispositivosEthernet")
                .join("atualizacoes.json")
        });
        let prefs = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|v| serde_json::from_slice::<Prefs>(&v).ok())
            .unwrap_or_default();
        let ack = if std::env::args_os().any(|a| a == "--apos-atualizar") {
            3
        } else {
            0
        };
        let mut this = Self {
            path,
            prefs,
            stamp: install::stamp(),
            ack,
            ..Default::default()
        };
        this.refresh_journal();
        this
    }
    fn save(&mut self) {
        self.save_error = self
            .path
            .as_ref()
            .is_none_or(|p| storage::update(p, |s: &mut Prefs| *s = self.prefs.clone()).is_err());
    }
    fn worker(
        &mut self,
        ctx: &egui::Context,
        f: impl FnOnce() -> Result<Outcome> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.error = false;
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }
    fn check(&mut self, ctx: &egui::Context) {
        if self.job.is_some() || self.ready.is_some() {
            return;
        }
        self.last = Some(Instant::now());
        self.offer = None;
        self.prompt = false;
        self.message = "Consultando o GitHub…".into();
        self.worker(ctx, || {
            catalog::lookup(CURRENT).map(|(version, o)| Outcome::Found(version, o))
        });
    }
    fn download(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        let Some(o) = self.offer.clone() else { return };
        let p = Progress::default();
        self.progress = Some(p.clone());
        self.message = "Baixando e verificando o executável…".into();
        self.worker(ctx, move || install::download(o, p).map(Outcome::Ready));
    }
    fn later(&mut self) {
        if self.offer.is_some() {
            self.prefs.later = now() + DAY;
            self.save();
            self.last = Some(Instant::now());
        }
        self.open = false;
        self.prompt = false;
        self.deadline = None;
        self.ready = None;
        if let Some(p) = &self.progress {
            p.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub(super) fn button(&mut self, ui: &mut egui::Ui, wide: bool) {
        let label = if self.offer.is_some() || self.journal.newer() {
            "Atualizar".into()
        } else if wide {
            format!("{CURRENT} · {} bits", usize::BITS)
        } else {
            "Versão".into()
        };
        let color = if self.offer.is_some() || self.journal.newer() {
            egui::Color32::LIGHT_GREEN
        } else {
            egui::Color32::from_gray(225)
        };
        if ui
            .add(
                egui::Button::new(egui::RichText::new(label).color(color).size(12.))
                    .fill(super::INK),
            )
            .on_hover_text("Verificar atualizações e preferências")
            .clicked()
        {
            self.versions.open = false;
            self.refresh_journal();
            self.open = true;
            self.prompt = false;
        }
    }
    fn tick(&mut self, ctx: &egui::Context, idle: bool) {
        if self.ack > 0 {
            self.ack -= 1;
            if self.ack == 0 {
                use std::io::Write;
                let _ = writeln!(std::io::stdout(), "READY {CURRENT}");
                let _ = std::io::stdout().flush();
            }
            ctx.request_repaint();
            return;
        }
        if let Some(rx) = &self.job {
            let result = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("Verificação interrompida.".into())),
            };
            if let Some(r) = result {
                self.job = None;
                let applying = self.applying;
                let checking = !applying && self.progress.is_none();
                self.applying = false;
                let canceled = self
                    .progress
                    .take()
                    .is_some_and(|p| p.cancel.load(Ordering::Relaxed));
                if canceled {
                    self.message = "Download cancelado.".into();
                    return;
                }
                match r {
                    Ok(Outcome::Scanned(result)) => self.finish_scan(result),
                    Ok(Outcome::Found(version, o)) => {
                        self.offer = o;
                        self.checked(Some(&version));
                        self.message = if self.offer.is_some() {
                            "Assinatura Ed25519 verificada.".into()
                        } else {
                            String::new()
                        };
                        self.prompt =
                            self.offer.is_some() && !self.open && now() >= self.prefs.later;
                    }
                    Ok(Outcome::Ready(d)) => {
                        self.ready = Some(d);
                        self.message = "Download verificado. O aplicativo será reiniciado.".into();
                        self.deadline = None;
                    }
                    Ok(Outcome::Started) => {
                        self.installed(true);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                    Err(e) => {
                        if applying {
                            self.installed(false);
                            if self.versions.restoring.take().is_some() {
                                self.versions.status = e.clone();
                            }
                        } else if checking {
                            self.checked(None);
                        }
                        self.error = true;
                        self.message = e;
                        self.deadline = None;
                    }
                }
            }
        }
        if idle
            && self.path.is_some()
            && !self.versions.scanned
            && (1..=10).contains(&self.prefs.keep)
            && self.job.is_none()
            && !self.open
            && self.ready.is_none()
            && !self.prompt
        {
            self.scan_versions(ctx, self.prefs.keep);
        }
        if self.path.is_some()
            && self.prefs.check
            && self.job.is_none()
            && !self.open
            && self.ready.is_none()
        {
            let wait = self.delay(now());
            if wait == 0 {
                self.check(ctx)
            } else {
                ctx.request_repaint_after(Duration::from_secs(wait.min(DAY)));
            }
        }
        if self.prompt && idle {
            self.open = true;
            self.prompt = false;
            if self.prefs.auto && self.prefs.check {
                self.download(ctx)
            }
        }
        if self.ready.is_some() {
            if !idle {
                self.deadline = None;
            } else {
                let end = *self
                    .deadline
                    .get_or_insert_with(|| Instant::now() + Duration::from_secs(10));
                if Instant::now() >= end {
                    self.start(ctx)
                }
            }
        }
    }
    fn start(&mut self, ctx: &egui::Context) {
        if let Some(d) = self.ready.take() {
            self.deadline = None;
            self.applying = true;
            self.message = "Abrindo a nova versão. Aguarde a confirmação…".into();
            let stamp = self.stamp;
            self.worker(ctx, move || {
                install::apply(d, stamp)?;
                Ok(Outcome::Started)
            });
        }
    }
    fn show(&mut self, ctx: &egui::Context, idle: bool) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if let Some(p) = &self.progress {
                p.cancel.store(true, Ordering::Relaxed);
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            self.ready = None;
        }
        self.tick(ctx, idle);
        if self.progress.is_some() || self.deadline.is_some() || self.applying {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        if !self.open {
            return;
        }
        if self.applying && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        egui::Modal::new(egui::Id::new("updates")).show(ctx,|ui|{
 ui.set_width((ctx.screen_rect().width()-64.).clamp(260.,510.));
 egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()-70.).max(180.)).show(ui,|ui|{
 if self.versions.open{self.versions_ui(ui,idle);return;}
 self.heading(ui);
 if let Some(o)=&self.offer{
 if self.progress.is_some()||self.ready.is_some()||self.applying{
 let percent=self.progress.as_ref().map_or(1.,|p|p.bytes.load(Ordering::Relaxed)as f32/o.file.size as f32);
 ui.add(egui::ProgressBar::new(percent).show_percentage());
 }
 }
 if self.error{ui.colored_label(egui::Color32::DARK_RED,&self.message);}else if !self.message.is_empty(){ui.label(&self.message);}
 if self.applying{return}
 ui.separator();
 let before=self.prefs.clone();
 ui.add_enabled(self.progress.is_none()&&self.ready.is_none(),egui::Checkbox::new(&mut self.prefs.check,"Verificar automaticamente a cada 24 horas"));
 if !self.prefs.check{self.prefs.auto=false;self.prompt=false}
 ui.add_enabled_ui(self.prefs.check&&self.progress.is_none()&&self.ready.is_none(),|ui|{ui.checkbox(&mut self.prefs.auto,"Instalar automaticamente quando estiver ocioso");});
 if self.prefs!=before{self.save();}
 if self.save_error{ui.colored_label(egui::Color32::DARK_RED,"Não foi possível salvar as preferências.");}
 if self.offer.is_some(){
 if !idle{ui.label("Encerre o monitoramento e as operações, feche o vídeo e volte à Descoberta para atualizar.");}
 else if let Some(end)=self.deadline{ui.strong(format!("Reinício em {} s",end.saturating_duration_since(Instant::now()).as_secs()+1));}
 else{caption(ui,"Salve suas edições. O aplicativo reinicia após o download e mantém uma cópia .bak da versão anterior.");}
 }
 ui.horizontal_wrapped(|ui|{
 if self.ready.is_some(){
 if primary(ui,"Reiniciar agora",idle){self.start(ctx);return}
 }else if self.offer.is_some()&&self.progress.is_none()&&primary(ui,"Atualizar agora",idle&&self.job.is_none()){self.download(ctx)}
 if self.job.is_none()&&self.ready.is_none()&&ui.button("Verificar agora").clicked(){self.check(ctx)}
 let label=if self.progress.is_some(){"Cancelar download"}else if self.offer.is_some(){"Lembrar amanhã"}else{"Fechar"};
 if ui.button(label).clicked()||ctx.input(|i|i.key_pressed(egui::Key::Escape)){self.later()}
 });
 if self.job.is_none() && self.ready.is_none() && ui.button("Versões anteriores").clicked(){
    self.versions.open=true;
    self.scan_versions(ctx,0);
 }
 self.history(ui);
 });
 });
    }
}
impl App {
    pub(super) fn update_dialog(&mut self, ctx: &egui::Context) {
        let idle = !self.monitor.block_update()
            && self.plan.is_none()
            && self.page == Page::Discovery
            && self.busy.is_empty()
            && !self.polling
            && !self.batch.locked()
            && !self.batch.pending()
            && !self.confirm
            && !self.maintenance.review
            && self.restart.is_none()
            && self.preview.is_none()
            && self.mosaic.is_none()
            && self.encoder.is_none()
            && self.health.is_none()
            && !self.picker.open
            && !self.firewall.open
            && !self.firewall.changing()
            && self.conflict_view.is_none()
            && self.details.is_none()
            && !self.discard_pending;
        self.updates.show(ctx, idle);
    }
}
