//! Reviewed, serial SDK address changes. Never retry writes with an unknown result.
use super::*;
mod sheet;
#[cfg(test)]
mod tests;
mod ui;
#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum State {
    #[default]
    Waiting,
    Failed,
    Ready,
    Sent,
    Unknown,
    Done,
}
#[derive(Default)]
struct Row {
    line: usize,
    mac: String,
    ip: String,
    mask: String,
    gateway: String,
    alias: String,
    serial: String,
    previous: String,
    identity: String,
    before: String,
    token: String,
    note: String,
    state: State,
    approved: bool,
}
impl Row {
    fn mark(&mut self, s: State, msg: &str) {
        self.state = s;
        self.note = msg.into();
        self.approved = false;
    }
    fn device<'a>(&self, a: &'a App) -> Result<&'a Device, &'static str> {
        if favorites::normalized_mac(&self.mac).is_none() {
            return Err("MAC inválido");
        }
        let mut candidates = a
            .devices
            .iter()
            .filter(|d| favorites::normalized_mac(&d.mac).as_ref() == Some(&self.mac));
        let d = candidates.next().ok_or("MAC ausente da busca")?;
        if candidates.next().is_some()
            || d.blocked()
            || d.source == "Cache ARP"
            || !batch::valid_url(d, &d.web)
        {
            return Err("Identidade ambígua ou sem resposta direta");
        }
        if d.detail("initialization") == "new" {
            return Err("Inicialize antes de configurar");
        }
        let sn = d.detail("serial");
        if sn.trim().is_empty()
            || (!self.serial.is_empty() && !self.serial.eq_ignore_ascii_case(sn))
            || (!self.identity.is_empty() && self.identity != sn)
        {
            return Err("Série ausente ou divergente");
        }
        if !self.previous.is_empty() && self.previous != d.ip {
            return Err("IP de origem mudou");
        }
        Ok(d)
    }
    fn validate(&self, a: &App, rows: &[Row]) -> Result<(), &'static str> {
        let d = self.device(a)?;
        if self.alias.chars().count() > 64 {
            return Err("Apelido excede 64 caracteres");
        }
        if self.gateway.is_empty() {
            return Err("Informe o gateway");
        }
        validate_static(&self.ip, &self.mask, &self.gateway, true)?;
        let link = a.connection();
        validate_static(&self.ip, &link.mask, &link.ip, true)
            .map_err(|_| "Destino fora da rede local ou IP do computador")?;
        if self.ip == d.ip {
            return Err("O SDK requer um IP diferente do atual");
        }
        if rows
            .iter()
            .filter(|r| r.mac == self.mac || r.ip == self.ip)
            .count()
            != 1
        {
            return Err("MAC ou IP repetido na planilha");
        }
        if rows.iter().any(|r| r.gateway == self.ip)
            || a.links
                .iter()
                .any(|l| l.ip == self.ip || l.routers.contains(&self.ip))
        {
            return Err("IP reservado para interface ou gateway");
        }
        if a.devices
            .iter()
            .chain(&a.activity.unconfirmed)
            .any(|x| x.ip == self.ip)
            || a.list.favorites.saved().any(|(_, ip, _)| ip == self.ip)
            || a.inventory.saved_ips().any(|ip| ip == self.ip)
        {
            return Err("Destino já consta na busca ou no inventário");
        }
        Ok(())
    }
    fn request(&self, a: &App, op: &str) -> Result<Value, &'static str> {
        let d = self.device(a)?;
        let l = a.connection();
        Ok(
            json!({"op":op,"sdkNetwork":true,"adapter":l.id,"local":l.ip,"mode":"web","url":d.web,"panel":d.web,"onvif":d.onvif,"previous":d.ip,"mac":self.mac,"serial":d.detail("serial"),"address":self.ip,"prefix":mask_prefix(&self.mask),"gateway":self.gateway,"dhcp":false,"token":self.token,"verifyOnly":true,"conflicts":a.devices.iter().filter(|x|x.blocked()).map(|x|&x.ip).collect::<Vec<_>>()}),
        )
    }
    fn reviewed(&mut self, data: Value) -> Result<(), &'static str> {
        let ports: Vec<Port> = serde_json::from_value(data).map_err(|_| "Leitura SDK inválida")?;
        let [p] = ports.as_slice() else {
            return Err("Interface não identificada");
        };
        if p.address != self.previous
            || favorites::normalized_mac(&p.mac).as_ref() != Some(&self.mac)
            || !p.token.starts_with("sdk:")
            || p.multiple
        {
            return Err("Interface divergente");
        }
        self.token = p.token.clone();
        self.before = format!(
            "{}/{} · {} · {}",
            p.address,
            p.prefix.map_or("?".into(), |v| v.to_string()),
            p.gateway.as_deref().unwrap_or("—"),
            if p.dhcp == Some(true) { "DHCP" } else { "fixo" }
        );
        self.mark(State::Ready, "Pronto para revisão");
        Ok(())
    }
    fn confirm(&mut self, a: &mut App, data: &Value) -> bool {
        let Ok(req) = self.request(a, "verify_mac") else {
            return false;
        };
        let mut actual = data["network"].clone();
        if !actual.is_object() {
            return false;
        }
        actual["observed"] = data["ip"].clone();
        if data["confirmed"] != true
            || data["networkConfirmed"] != true
            || data["ip"] != self.ip
            || data["mac"]
                .as_str()
                .and_then(favorites::normalized_mac)
                .as_ref()
                != Some(&self.mac)
            || !review::confirmed(&req, &actual)
        {
            return false;
        }
        let Some(i) = a
            .devices
            .iter()
            .position(|d| favorites::normalized_mac(&d.mac).as_ref() == Some(&self.mac))
        else {
            return false;
        };
        let d = &mut a.devices[i];
        d.ip = self.ip.clone();
        d.web = data["panel"].as_str().unwrap_or_default().into();
        d.onvif = data["onvif"].as_str().unwrap_or_default().into();
        d.outside = data["outside"] == true;
        d.info.insert("mask".into(), self.mask.clone());
        d.info.insert("gateway".into(), self.gateway.clone());
        d.source = data["source"].as_str().unwrap_or("SDK").into();
        a.inventory
            .observe(&mut a.devices, Some(i), &activity::now());
        let alias_ok = self.alias.is_empty()
            || a.inventory
                .plan_alias(&self.mac, &self.alias, &mut a.devices);
        a.list.favorites.refresh(&a.devices);
        a.activity
            .unconfirmed
            .retain(|d| favorites::normalized_mac(&d.mac).as_ref() != Some(&self.mac));
        if a.chosen == Some(i) {
            a.clear_ports();
            a.url = a.devices[i].web.clone();
            a.web = true;
        }
        self.mark(
            State::Done,
            if alias_ok {
                "Rede e MAC confirmados"
            } else {
                "Rede confirmada · confira o apelido no inventário"
            },
        );
        true
    }
}
#[derive(Default)]
pub(super) struct Plan {
    rows: Vec<Row>,
    link: Link,
    user: String,
    password: String,
    notice: String,
    pub(super) pick: bool,
    active: Option<(usize, &'static str)>,
    stop: bool,
    confirm: bool,
    filter: String,
}
impl Plan {
    pub(super) fn running(&self) -> bool {
        self.active.is_some()
    }
    fn send(&mut self, a: &mut App, i: usize, op: &'static str) -> Result<(), &'static str> {
        if self.link != a.connection() || !self.link.usable() {
            return Err("Interface mudou. Repita a busca.");
        }
        if op != "verify_mac" {
            self.rows[i].validate(a, &self.rows)?
        }
        let r = &mut self.rows[i];
        let mut req = r.request(a, op)?;
        if op == "ports" {
            r.identity = req["serial"].as_str().unwrap().into();
            r.previous = req["previous"].as_str().unwrap().into();
        } else {
            if op == "apply" && (!r.approved || r.state != State::Ready || r.token.is_empty()) {
                return Err("Revisão individual ausente");
            }
            req["user"] = json!(self.user.trim());
            req["password"] = json!(self.password);
        }
        a.bridge
            .tx
            .send(req)
            .map_err(|_| "Componente de rede indisponível")?;
        if op == "apply" {
            r.mark(State::Sent, "Aplicando rede…")
        }
        self.active = Some((i, op));
        a.busy = op.into();
        Ok(())
    }
    fn advance(&mut self, a: &mut App, review: bool) {
        while !self.stop {
            let Some(i) = self.rows.iter().position(|r| {
                if review {
                    r.state == State::Waiting
                } else {
                    r.approved && r.state == State::Ready
                }
            }) else {
                break;
            };
            let op = if review { "ports" } else { "apply" };
            match self.send(a, i, op) {
                Ok(()) => return,
                Err(e) => self.rows[i].mark(State::Failed, e),
            }
        }
        self.password.clear();
        if self.stop {
            for r in &mut self.rows {
                if r.state == State::Waiting {
                    r.mark(State::Failed, "Leitura interrompida")
                }
                r.approved = false;
            }
        }
        self.stop = false;
    }
    fn reply(&mut self, a: &mut App, reply: Reply) {
        let Some((i, op)) = self.active.take() else {
            return;
        };
        a.busy.clear();
        let r = &mut self.rows[i];
        match (op, reply.result) {
            ("ports", Ok(data)) => {
                if let Err(e) = r.reviewed(data) {
                    r.mark(State::Failed, e)
                }
            }
            ("ports", Err(e)) => r.mark(State::Failed, &e.message),
            ("apply", Err(e)) if e.before_send => {
                r.mark(
                    State::Failed,
                    "Envio recusado antes da gravação. Atualize a busca e confira os dados.",
                );
                self.stop = true
            }
            ("apply", _) => {
                r.mark(State::Unknown, "Conferindo MAC e rede…");
                if self.send(a, i, "verify_mac").is_ok() {
                    return;
                }
                self.rows[i].mark(State::Unknown, "Resultado incerto. Confira na descoberta.");
                self.stop = true;
            }
            ("verify_mac", result) => {
                if !result.is_ok_and(|v| r.confirm(a, &v)) {
                    r.mark(
                        State::Unknown,
                        "Sem confirmação completa. Repita a busca antes de qualquer alteração.",
                    );
                    self.stop = true;
                }
            }
            _ => unreachable!(),
        }
        if op != "ports" {
            let r = &self.rows[i];
            a.activity.record_classified(
                "apply",
                r.ip.clone(),
                &r.note,
                &r.mac,
                &r.identity,
                r.state != State::Done,
            );
        }
        self.advance(a, op == "ports");
    }
    fn csv(&self) -> String {
        let mut s=String::from("\u{feff}Linha;MAC;Série;IP anterior;Rede anterior;Novo IP;Máscara;Gateway;Apelido;Resultado\r\n");
        for r in &self.rows {
            let fields = [
                &r.line.to_string(),
                &r.mac,
                if r.identity.is_empty() {
                    &r.serial
                } else {
                    &r.identity
                },
                &r.previous,
                &r.before,
                &r.ip,
                &r.mask,
                &r.gateway,
                &r.alias,
                &r.note,
            ];
            s.push_str(&fields.map(|v| activity::csv_value(v)).join(";"));
            s.push_str("\r\n");
        }
        s
    }
}
impl App {
    pub(super) fn plan_reply(&mut self, reply: Reply) {
        let mut p = self.plan.take().unwrap();
        p.reply(self, reply);
        self.plan = Some(p);
    }
}
