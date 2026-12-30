use super::*;
#[derive(Default)]
pub(super) struct Report {
    pub(super) sdk: bool,
    units: Vec<Unit>,
    when: String,
}
#[derive(Deserialize)]
struct Unit {
    label: String,
    scope: String,
    access: String,
    state: String,
    total: Option<u64>,
    free: Option<u64>,
    bytes: bool,
}
impl Unit {
    fn title(&self) -> String {
        let suffix = match self.scope.as_str() {
            "local" => " · local",
            "remote" => " · remoto",
            _ => "",
        };
        format!("{}{suffix}", self.label)
    }
    fn access(&self) -> &'static str {
        match self.access.as_str() {
            "rw" => "Leitura e escrita",
            "ro" => "Somente leitura",
            "backup" => "Backup",
            "redundant" => "Redundância",
            "snapshot" => "Fotos",
            _ => "Acesso não informado",
        }
    }
    fn status(&self) -> &'static str {
        match self.state.as_str() {
            "fault" => "Falha informada",
            "checking" => "Verificação em curso",
            "sleep" => "Em repouso",
            "active" => "Operacional",
            _ => "Estado não informado",
        }
    }
    fn ratio(&self) -> Option<f64> {
        let total = self.total?;
        let free = self.free?;
        if total == 0 || free > total {
            return None;
        }
        Some((total - free) as f64 / total as f64)
    }
    fn reliable(&self) -> bool {
        matches!(self.state.as_str(), "active" | "sleep")
            && matches!(
                self.access.as_str(),
                "rw" | "backup" | "redundant" | "snapshot"
            )
            && self.total != Some(0)
            && !matches!((self.total,self.free),(Some(t),Some(f)) if f>t)
    }
    fn capacity(&self) -> String {
        let mut s = match self.ratio() {
            Some(v) => format!("{:.1}% ocupado", v * 100.),
            None if self.total == Some(0)
                || matches!((self.total,self.free),(Some(t),Some(f)) if f>t) =>
            {
                return "Capacidade inconsistente".into()
            }
            _ => "Ocupação indisponível".into(),
        };
        if self.bytes {
            if let Some(total) = self.total {
                s.push_str(&format!(" · {} no total", size(total)))
            }
            if let Some(free) = self.free {
                s.push_str(&format!(" · {} livres", size(free)))
            }
        }
        s
    }
}
fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for suffix in ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] {
        if value < 1024. || suffix == "PiB" {
            return format!("{value:.1} {suffix}");
        }
        value /= 1024.;
    }
    unreachable!()
}
impl Report {
    pub(super) fn has_units(&self) -> bool {
        !self.units.is_empty()
    }
    fn source(&self) -> &'static str {
        if self.sdk {
            "SDK Intelbras/Dahua"
        } else {
            "Painel web"
        }
    }
    pub(super) fn options(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.sdk, false, "Painel web");
            ui.selectable_value(&mut self.sdk, true, "SDK Intelbras/Dahua");
        });
        caption(ui,"Consulta de estado, acesso e ocupação por unidade ou partição. Se o método não for compatível, tente o outro.");
    }
    pub(super) fn load(&mut self, data: &Value, rows: &mut Vec<(&'static str, String)>) -> bool {
        self.units.clear();
        self.when = activity::now();
        rows.push(("Origem", self.source().into()));
        let Ok(units) = serde_json::from_value::<Vec<Unit>>(data["units"].clone()) else {
            rows.push(("Armazenamento", "Resposta inválida.".into()));
            return false;
        };
        if data["source"] != if self.sdk { "sdk" } else { "web" }
            || units.len() > 512
            || units.iter().any(|u| {
                u.bytes == self.sdk
                    || u.label.is_empty()
                    || u.label.len() > 100
                    || u.label.chars().any(char::is_control)
            })
        {
            rows.push(("Armazenamento", "Resposta incompatível.".into()));
            return false;
        }
        self.units = units;
        if self.units.is_empty() {
            rows.push((
                "Armazenamento",
                if self.sdk && data["sd"] != true && data["disks"] != true {
                    "Consulta sem suporte confirmado. Tente o painel web."
                } else {
                    "Nenhuma unidade listada. A ausência física não foi confirmada."
                }
                .into(),
            ));
            return false;
        }
        let faults = self.units.iter().filter(|v| v.state == "fault").count();
        let review = self.units.iter().filter(|v| !v.reliable()).count();
        rows.push((
            "Resultado",
            format!(
                "{} registros · {faults} com falha · {} a conferir",
                self.units.len(),
                review - faults
            ),
        ));
        if data["partial"] == true {
            rows.push((
                "Leitura",
                "Parcial. Há dados ausentes ou inconsistentes.".into(),
            ));
        }
        for u in self.units.iter().filter(|u| !u.reliable()).take(4) {
            rows.push((
                "Atenção",
                format!("{} · {} · {}", u.title(), u.status(), u.access()),
            ))
        }
        review == 0 && data["partial"] == false
    }
    pub(super) fn show(&self, ui: &mut egui::Ui) {
        if self.units.is_empty() {
            return;
        }
        ui.separator();
        for (i, u) in self.units.iter().enumerate() {
            ui.push_id(i,|ui|{
 ui.horizontal_wrapped(|ui|{
 ui.strong(u.title());
 let color=if u.state=="fault"{Color32::DARK_RED}else if u.reliable(){DARK_GREEN}else{NEW_DEVICE};
 ui.colored_label(color,u.status());ui.label(u.access());
 });
 if let Some(r)=u.ratio(){ui.add(egui::ProgressBar::new(r as f32).fill(if r>=0.95{NEW_DEVICE}else{DARK_GREEN}).desired_height(7.));}
 caption(ui,&u.capacity());
 match u.state.as_str(){
 "fault"=>{ui.label("Confira os eventos da câmera e preserve as gravações antes de intervir.");}
 "checking"=>{ui.label("Aguarde a verificação terminar e consulte novamente.");}
 _ if u.access=="ro"=>{ui.label("Confira se esta unidade deveria receber gravações.");}
 _=>{}
 }
 ui.separator();
 });
        }
        if self.sdk {
            caption(
                ui,
                "O SDK pode listar a mesma mídia como SD e disco. Os valores não são somados.",
            );
        }
        caption(ui,"Ocupação alta pode ocorrer na gravação cíclica. O estado informado não mede a vida útil nem comprova a gravação. Para conferir o cartão, use Verificar vídeo e cartão.");
    }
    pub(super) fn export(&self, d: &Device) -> Option<(String, usize)> {
        if self.units.is_empty() {
            return None;
        }
        let mut out=String::from("\u{feff}Data no PC;IP;MAC;Modelo;Série;Origem;Unidade;Estado;Acesso;Ocupação;Total em bytes;Livre em bytes\r\n");
        for u in &self.units {
            let val = |n: Option<u64>| {
                n.filter(|_| u.bytes)
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            };
            let fields = [
                self.when.as_str(),
                &d.ip,
                &d.mac,
                &d.model,
                d.detail("serial"),
                self.source(),
                &u.title(),
                u.status(),
                u.access(),
                &u.capacity(),
                &val(u.total),
                &val(u.free),
            ];
            out.push_str(&fields.map(activity::csv_value).join(";"));
            out.push_str("\r\n")
        }
        Some((out, self.units.len()))
    }
}
