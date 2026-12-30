use super::*;
use std::sync::mpsc::{channel, Receiver, Sender};
const MAC: &str = "02-00-00-00-00-01";
fn link() -> Link {
    Link {
        ip: "10.0.0.9".into(),
        id: "test".into(),
        mask: "255.255.255.0".into(),
        up: true,
        ..Default::default()
    }
}
fn device() -> Device {
    Device {
        ip: "10.0.0.11".into(),
        mac: MAC.into(),
        web: "http://10.0.0.11/".into(),
        onvif: String::new(),
        source: "SDK Intelbras/Dahua".into(),
        outside: false,
        model: "Teste".into(),
        info: [("serial".into(), "S1".into())].into(),
    }
}
fn target() -> Target {
    Target::new(&device(), &link()).unwrap()
}
fn reading(mac: &str) -> Reading {
    Reading {
        ip: device().ip,
        mac: mac.into(),
        ms: 4,
    }
}
fn setup() -> (Monitor, Receiver<Value>, Sender<Reply>) {
    let (tx, jobs) = channel();
    let (done, rx) = channel();
    let mut m = Monitor::default();
    m.start(link(), vec![target()]);
    m.bridge = Some(Bridge { tx, rx });
    (m, jobs, done)
}
fn response(ip: &str) -> Reply {
    Reply {
        op: "availability".into(),
        result: Ok(json!([{"ip":ip,"mac":MAC,"ms":5}])),
    }
}
#[test]
fn alerts_only_on_transition() {
    let mut t = target();
    let mut log = activity::Activity::default();
    for (mac, expected) in [
        (MAC, State::Online),
        ("", State::Checking),
        (MAC, State::Online),
        ("", State::Checking),
        ("", State::Missing),
        ("", State::Missing),
        (MAC, State::Online),
        (MAC, State::Online),
    ] {
        t.observe(reading(mac), "agora", &mut log);
        assert_eq!(t.state, expected);
    }
    let mut events = vec![];
    log.add_local_events(&device(), "", "9999", &mut events);
    assert_eq!(events.len(), 2);
    assert!(events.iter().any(|e| e.2.contains("Retorno")));
    assert_eq!(t.checks, 8);
    assert_eq!(t.misses, 0);
    assert_eq!(t.elapsed, Some(4));
}
#[test]
fn wrong_mac_is_immediate_and_never_adopted() {
    let mut t = target();
    let mut log = activity::Activity::default();
    t.observe(reading("02-00-00-00-00-02"), "antes", &mut log);
    assert_eq!(t.state, State::Different);
    assert_eq!(t.mac, MAC);
    assert!(t.seen.is_empty());
    t.observe(reading(""), "agora", &mut log);
    assert_eq!(t.state, State::Different);
    t.observe(reading(MAC), "depois", &mut log);
    assert_eq!(t.seen, "depois");
    assert_eq!(t.state, State::Online);
}
#[test]
fn excludes_unidentified_remote_and_local_machine() {
    for ip in ["10.0.0.9", "10.0.0.255", "10.0.1.11", "127.0.0.1"] {
        let mut d = device();
        d.ip = ip.into();
        assert!(Target::new(&d, &link()).is_none());
    }
    let mut d = device();
    d.source = "Cache ARP".into();
    assert!(Target::new(&d, &link()).is_none());
    let mut d = device();
    d.mac.clear();
    assert!(Target::new(&d, &link()).is_none());
    let mut d = device();
    d.info.insert("conflict".into(), "true".into());
    assert!(Target::new(&d, &link()).is_none());
}
#[test]
fn identity_changes_suspend_instead_of_following() {
    let (mut m, jobs, _done) = setup();
    let mut d = device();
    d.ip = "10.0.0.52".into();
    m.tick(&link(), &[d], false, &mut Default::default());
    assert_eq!(m.targets[0].state, State::Changed);
    assert!(jobs.try_recv().is_err());
    let mut d = device();
    d.info.insert("serial".into(), "S2".into());
    assert!(target().changed(&[d]));
    assert!(!target().changed(&[]));
}
#[test]
fn paused_and_stale_results_are_not_failures() {
    let (mut m, jobs, done) = setup();
    let mut log = Default::default();
    m.tick(&link(), &[], true, &mut log);
    assert!(jobs.try_recv().is_err());
    m.tick(&link(), &[], false, &mut log);
    let req = jobs.try_recv().unwrap();
    assert_eq!(req["monitored"], json!(["10.0.0.11"]));
    assert!(req.get("password").is_none());
    assert_eq!(req["adapter"], "test");
    let mut l = link();
    l.id = "changed".into();
    done.send(response(&device().ip)).unwrap();
    m.tick(&l, &[], false, &mut log);
    assert!(m.paused);
    assert_eq!(m.targets[0].checks, 0);
    assert_eq!(m.alerts(), 0);
    m.stop();
    assert!(!m.active && m.bridge.is_none());
}
#[test]
fn invalid_result_pauses_without_updating() {
    let (mut m, jobs, done) = setup();
    let mut log = Default::default();
    m.tick(&link(), &[], false, &mut log);
    jobs.try_recv().unwrap();
    done.send(response("10.0.0.33")).unwrap();
    m.tick(&link(), &[], false, &mut log);
    assert!(m.paused);
    assert_eq!(m.targets[0].checks, 0);
}
#[test]
fn groups_and_interval() {
    let (mut m, jobs, done) = setup();
    let mut log = Default::default();
    m.targets = (11..=19)
        .map(|i| Target {
            ip: format!("10.0.0.{i}"),
            ..target()
        })
        .collect();
    for size in [8, 1] {
        m.tick(&link(), &[], false, &mut log);
        let req = jobs.try_recv().unwrap();
        let ips = req["monitored"].as_array().unwrap();
        assert_eq!(ips.len(), size);
        let payload = ips
            .iter()
            .map(|ip| json!({"ip":ip,"mac":MAC,"ms":2}))
            .collect::<Vec<_>>();
        done.send(Reply {
            op: "availability".into(),
            result: Ok(json!(payload)),
        })
        .unwrap();
    }
    m.tick(&link(), &[], false, &mut log);
    assert_eq!(m.rounds, 1);
    assert!(m.next.unwrap() > Instant::now());
    assert!(jobs.try_recv().is_err());
    assert!(m.targets.iter().all(|t| t.state == State::Online));
}
#[test]
fn csv_and_panel_are_read_only() {
    let mut app = App::with_bridge(Bridge {
        tx: channel().0,
        rx: channel().1,
    });
    app.links.push(link());
    let (m, jobs, _) = setup();
    app.monitor = m;
    app.monitor.targets[0].name = "=teste".into();
    assert!(app.monitor.csv().contains("'=teste"));
    let ctx = egui::Context::default();
    for (x, y) in [(525., 430.), (900., 560.), (1500., 860.)] {
        for _ in 0..3 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(x, y),
                    )),
                    ..Default::default()
                },
                |ctx| app.monitor_dialog(ctx),
            );
            assert!(!out.shapes.is_empty());
        }
    }
    assert!(jobs.try_recv().is_err());
}
