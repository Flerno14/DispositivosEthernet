//! Opt-in local presence checks. No credentials, address ranges or automatic retargeting.
use super::*;
#[cfg(test)]
mod tests;
mod ui;
const LIMIT: usize = 64;
const GROUP: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Pending,
    Online,
    Checking,
    Missing,
    Different,
    Changed,
}
impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Pending => "Aguardando",
            Self::Online => "MAC confirmado",
            Self::Checking => "1ª ausência",
            Self::Missing => "Sem resposta",
            Self::Different => "Outro MAC",
            Self::Changed => "Rever cadastro",
        }
    }
    fn alert(self) -> bool {
        matches!(self, Self::Missing | Self::Different | Self::Changed)
    }
}
#[derive(Default)]
struct Target {
    ip: String,
    mac: String,
    serial: String,
    name: String,
    state: State,
    observed: String,
    last: String,
    seen: String,
    elapsed: Option<u64>,
    misses: u32,
    checks: u32,
}
#[derive(Deserialize)]
struct Reading {
    ip: String,
    mac: String,
    ms: u64,
}

impl Target {
    fn new(d: &Device, link: &Link) -> Option<Self> {
        if !link.usable()
            || d.blocked()
            || d.outside
            || matches!(d.source.as_str(), "" | "Resposta ICMP" | "Cache ARP")
            || validate_static(&d.ip, &link.mask, &link.ip, true).is_err()
        {
            return None;
        }
        Some(Self {
            ip: d.ip.clone(),
            mac: favorites::normalized_mac(&d.mac)?,
            serial: d.detail("serial").into(),
            name: if d.detail("alias").is_empty() {
                d.model.clone()
            } else {
                d.detail("alias").into()
            },
            ..Default::default()
        })
    }
    fn changed(&self, devices: &[Device]) -> bool {
        devices.iter().any(|d| {
            if d.ip != self.ip
                && d.mac.trim().len() == 17
                && d.mac.contains('-')
                && !d.mac.trim().eq_ignore_ascii_case(&self.mac)
            {
                return false;
            }
            let mac = favorites::normalized_mac(&d.mac);
            let same = mac.as_deref() == Some(&self.mac);
            if !same && d.ip != self.ip {
                return false;
            }
            if d.blocked() {
                return true;
            }
            if matches!(d.source.as_str(), "Cache ARP" | "Resposta ICMP") {
                return false;
            }
            let sn = d.detail("serial");
            !same
                || d.ip != self.ip
                || (!sn.is_empty()
                    && !self.serial.is_empty()
                    && !sn.eq_ignore_ascii_case(&self.serial))
        })
    }
    fn transition(&mut self, state: State, log: &mut activity::Activity) {
        let old = self.state;
        self.state = state;
        if old == state {
            return;
        }
        let event = match state {
            State::Missing => "Sem resposta em duas verificações consecutivas",
            State::Different => "MAC diferente do cadastrado",
            State::Changed => "Identidade ou endereço mudou. Confira a descoberta",
            State::Online if old.alert() => "Retorno confirmado pelo MAC",
            _ => return,
        };
        log.record_classified(
            "availability",
            self.ip.clone(),
            event,
            &self.mac,
            &self.serial,
            state.alert(),
        );
    }
    fn observe(&mut self, s: Reading, now: &str, log: &mut activity::Activity) {
        self.last = now.into();
        self.checks += 1;
        let missing = s.mac.is_empty();
        if !missing || self.state != State::Different {
            self.observed = s.mac;
        }
        self.elapsed = None;
        let state = if missing {
            self.misses = self.misses.saturating_add(1);
            if self.misses >= 2 {
                self.observed.clear();
                State::Missing
            } else if self.state == State::Different {
                State::Different
            } else {
                State::Checking
            }
        } else {
            self.misses = 0;
            if self.observed == self.mac {
                self.seen = now.into();
                self.elapsed = Some(s.ms);
                State::Online
            } else {
                State::Different
            }
        };
        self.transition(state, log)
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    pub(super) open: bool,
    active: bool,
    paused: bool,
    favorites: bool,
    link: Link,
    targets: Vec<Target>,
    bridge: Option<Bridge>,
    pending: Vec<usize>,
    cursor: usize,
    rounds: u32,
    next: Option<Instant>,
    interval: u64,
    notice: String,
    filter: String,
    alerts_only: bool,
    discard: bool,
}
impl Monitor {
    pub(super) fn block_update(&self) -> bool {
        self.open || self.active
    }
    fn alerts(&self) -> usize {
        self.targets.iter().filter(|t| t.state.alert()).count()
    }
    fn start(&mut self, link: Link, targets: Vec<Target>) {
        *self = Self {
            open: true,
            active: true,
            interval: self.interval.max(30),
            link,
            targets,
            favorites: self.favorites,
            ..Default::default()
        };
    }
    fn pause(&mut self) {
        self.paused = true;
        self.discard = true;
        self.next = None;
        self.cursor = 0;
    }
    fn stop(&mut self) {
        self.pause();
        self.active = false;
        self.bridge = None;
        self.pending.clear();
        self.notice.clear();
    }
    fn receive(&mut self, reply: Reply, log: &mut activity::Activity) -> Result<(), ()> {
        let indices = std::mem::take(&mut self.pending);
        if self.discard || self.paused {
            return Ok(());
        }
        let samples = reply
            .result
            .ok()
            .and_then(|v| serde_json::from_value::<Vec<Reading>>(v).ok())
            .ok_or(())?;
        if reply.op != "availability"
            || indices.len() != samples.len()
            || indices.is_empty()
            || indices.iter().zip(&samples).any(|(&i, s)| {
                self.targets[i].ip != s.ip
                    || (!s.mac.is_empty()
                        && favorites::normalized_mac(&s.mac).as_ref() != Some(&s.mac))
            })
        {
            return Err(());
        }
        let now = activity::now();
        for (i, s) in indices.into_iter().zip(samples) {
            let t = &mut self.targets[i];
            if t.state != State::Changed {
                t.observe(s, &now, log)
            }
        }
        Ok(())
    }
    fn tick(&mut self, link: &Link, devices: &[Device], busy: bool, log: &mut activity::Activity) {
        if !self.active {
            return;
        }
        if !link.usable()
            || link.id != self.link.id
            || link.ip != self.link.ip
            || link.mask != self.link.mask
        {
            self.pause();
            self.notice =
                "Interface alterada ou desconectada. Volte à conexão original para retomar.".into();
        }
        if busy && !self.pending.is_empty() {
            self.discard = true;
            self.cursor = 0;
        }
        if !busy && !self.paused && self.next.is_none_or(|t| Instant::now() >= t) {
            for t in &mut self.targets {
                if t.state != State::Changed && t.changed(devices) {
                    t.transition(State::Changed, log)
                }
            }
        }
        if !self.pending.is_empty() {
            match self.bridge.as_ref().unwrap().rx.try_recv() {
                Ok(r) => {
                    if self.receive(r, log).is_err() {
                        self.fail();
                        return;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => {
                    self.fail();
                    return;
                }
            }
        }
        if self.paused || busy || self.next.is_some_and(|t| Instant::now() < t) {
            return;
        }
        if self.cursor >= self.targets.len() {
            self.rounds += 1;
            self.cursor = 0;
            self.next = Some(Instant::now() + Duration::from_secs(self.interval));
            return;
        }
        self.next = None;
        self.discard = false;
        while self.cursor < self.targets.len() && self.pending.len() < GROUP {
            if self.targets[self.cursor].state != State::Changed {
                self.pending.push(self.cursor)
            }
            self.cursor += 1;
        }
        if self.pending.is_empty() {
            return;
        }
        let ips = self
            .pending
            .iter()
            .map(|&i| &self.targets[i].ip)
            .collect::<Vec<_>>();
        let req = json!({"op":"availability","adapter":link.id,"local":link.ip,"monitorMask":link.mask,"monitored":ips});
        let b = self
            .bridge
            .get_or_insert_with(|| Bridge::new(Default::default()));
        if b.tx.send(req).is_err() {
            self.fail()
        }
    }
    fn fail(&mut self) {
        self.pause();
        self.bridge = None;
        self.pending.clear();
        self.notice = "Consulta interrompida. Confira a conexão e retome o monitoramento.".into();
    }
    fn csv(&self) -> String {
        let mut out=String::from("\u{feff}IP;Equipamento;MAC esperado;Série;Último estado;Último MAC observado;Última consulta;Última presença;Tempo ARP (ms);Consultas;Ausências seguidas\r\n");
        for t in &self.targets {
            let cols = [
                t.ip.as_str(),
                &t.name,
                &t.mac,
                &t.serial,
                t.state.label(),
                &t.observed,
                &t.last,
                &t.seen,
                &t.elapsed.map(|v| v.to_string()).unwrap_or_default(),
                &t.checks.to_string(),
                &t.misses.to_string(),
            ];
            out.push_str(&cols.map(activity::csv_value).join(";"));
            out.push_str("\r\n");
        }
        out
    }
}
impl App {
    fn monitor_busy(&self) -> bool {
        !self.busy.is_empty()
            || self.batch.locked()
            || self.plan.is_some()
            || self.restart.is_some()
            || self.picker.open
            || self.updates.open
            || self.firewall.changing()
    }
    pub(super) fn monitor_tick(&mut self) {
        let link = self.connection();
        let busy = self.monitor_busy();
        self.monitor
            .tick(&link, &self.devices, busy, &mut self.activity)
    }
    fn candidates(&self, favorites: bool) -> (Vec<Target>, usize) {
        let link = self.connection();
        let mut total = 0;
        let mut targets = vec![];
        for (i, d) in self.devices.iter().enumerate() {
            if !(if favorites {
                self.list.favorites.contains(d)
            } else {
                self.batch.marked_for_monitor(i)
            }) {
                continue;
            }
            total += 1;
            if let Some(t) = Target::new(d, &link) {
                if !t.changed(&self.devices)
                    && !self.links.iter().any(|l| l.ip == t.ip)
                    && self
                        .devices
                        .iter()
                        .filter(|x| {
                            x.ip == t.ip
                                || favorites::normalized_mac(&x.mac).as_ref() == Some(&t.mac)
                        })
                        .count()
                        == 1
                {
                    targets.push(t)
                }
            }
        }
        targets.sort_by_key(|t| t.ip.parse::<std::net::Ipv4Addr>().ok());
        let skipped = total - targets.len();
        (targets, skipped)
    }
}
