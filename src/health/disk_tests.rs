use super::*;
use std::sync::mpsc::{channel, Receiver};
fn device() -> Device {
    serde_json::from_value(json!({"ip":"192.0.2.8","mac":"02-00-00-00-00-08","model":"Example","source":"SDK","onvif":"","web":"http://192.0.2.8","outside":false,"info":{"serial":"ABC"}})).unwrap()
}
fn app(sdk: bool) -> (App, Receiver<Value>) {
    let (tx, rx) = channel();
    let mut a = App::with_bridge(Bridge {
        tx,
        rx: channel().1,
    });
    let mut h = Check::disks(device());
    h.disks.as_mut().unwrap().sdk = sdk;
    h.user = "test".into();
    h.password = "fixture-only".into();
    let req = h.prepare(&Link {
        ip: "192.0.2.1".into(),
        id: "test".into(),
        up: true,
        ..Default::default()
    });
    assert_eq!(req["op"], "return_status");
    assert_eq!(req["checkIdentity"], true);
    assert_eq!(req["storageSdk"], sdk);
    assert!(req.get("password").is_none());
    a.health = Some(h);
    (a, rx)
}
fn network(a: &mut App, sdk: bool, identity: bool) {
    a.receive(Reply {
        op: "return_status".into(),
        result: Ok(
            json!({"ip":"192.0.2.8","online":!sdk,"sdk":sdk,"identity":identity,"port":37778}),
        ),
    })
    .unwrap();
}
fn unit(state: &str, access: &str, bytes: bool) -> Value {
    json!({"label":"SD","state":state,"access":access,"bytes":bytes,"scope":"local","total":1000,"free":10})
}
fn answer(sdk: bool, units: Vec<Value>) -> Value {
    json!({"ip":"192.0.2.8","source":if sdk{"sdk"}else{"web"},"units":units,"partial":false,"sd":true,"disks":true})
}
#[test]
fn web_default_and_sdk_port() {
    assert!(!Check::disks(device()).disks.unwrap().sdk);
    for sdk in [true, false] {
        let (mut a, rx) = app(sdk);
        network(&mut a, sdk, true);
        let q = rx.try_recv().unwrap();
        assert_eq!(q["op"], "storage_health");
        assert_eq!(q["storageSdk"], sdk);
        assert_eq!(q["restartPort"], 37778);
        assert_eq!(q["password"], "fixture-only");
        a.receive(Reply {
            op: "storage_health".into(),
            result: Ok(answer(sdk, vec![unit("active", "rw", !sdk)])),
        })
        .unwrap();
        let h = a.health.as_ref().unwrap();
        assert!(h.ok && !h.running());
        assert!(h.password.is_empty());
        assert!(rx.try_recv().is_err());
        assert!(!h.summary().contains("fixture-only"));
        let (csv, n) = h.disks.as_ref().unwrap().export(&h.device).unwrap();
        assert_eq!(n, 1);
        assert!(!csv.contains("fixture-only"));
        assert!(csv.contains("99.0%"));
        assert_eq!(csv.contains("1000.0 B"), !sdk);
    }
}
#[test]
fn wrong_identity_or_port_does_not_send_login() {
    for sdk in [true, false] {
        let (mut a, rx) = app(sdk);
        network(&mut a, sdk, false);
        assert!(rx.try_recv().is_err());
        assert!(a.health.unwrap().password.is_empty());
        let (mut a, rx) = app(sdk);
        network(&mut a, !sdk, true);
        assert!(rx.try_recv().is_err())
    }
}
#[test]
fn issues_and_empty_results_are_not_healthy() {
    let mut r = disks::Report::default();
    for (state, access) in [
        ("fault", "rw"),
        ("checking", "rw"),
        ("unknown", "rw"),
        ("active", "ro"),
        ("active", "unknown"),
    ] {
        assert!(!r.load(&answer(false, vec![unit(state, access, true)]), &mut vec![]))
    }
    assert!(!r.load(&answer(false, vec![]), &mut vec![]));
    assert!(r.export(&device()).is_none());
    assert!(!r.load(
        &answer(true, vec![unit("active", "rw", false)]),
        &mut vec![]
    ));
    let mut partial = answer(false, vec![unit("active", "rw", true)]);
    partial["partial"] = json!(true);
    assert!(!r.load(&partial, &mut vec![]));
}
#[test]
fn capacity_bounds_and_export() {
    let mut r = disks::Report::default();
    let mut u = unit("active", "rw", true);
    for (total, free) in [(0, 0), (1, 2)] {
        u["total"] = json!(total);
        u["free"] = json!(free);
        assert!(!r.load(&answer(false, vec![u.clone()]), &mut vec![]));
    }
    u["total"] = json!(8589934592u64);
    u["free"] = json!(0);
    assert!(r.load(&answer(false, vec![u]), &mut vec![]));
    let (csv, _) = r.export(&device()).unwrap();
    assert!(csv.contains("8.0 GiB") && csv.contains("100.0%"));
}
#[test]
fn multiple_partitions_and_responsive_dialog() {
    let (mut a, rx) = app(false);
    network(&mut a, false, true);
    rx.try_recv().unwrap();
    a.receive(Reply {
        op: "storage_health".into(),
        result: Ok(answer(
            false,
            vec![unit("active", "rw", true), unit("fault", "ro", true)],
        )),
    })
    .unwrap();
    let h = a.health.as_ref().unwrap();
    assert!(!h.ok);
    assert_eq!(h.disks.as_ref().unwrap().export(&h.device).unwrap().1, 2);
    let ctx = egui::Context::default();
    for (w, h) in [(360., 440.), (525., 430.), (1150., 740.)] {
        for _ in 0..3 {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
                    )),
                    ..Default::default()
                },
                |ctx| a.health_ui(ctx),
            );
            assert!(!frame.shapes.is_empty());
        }
    }
    assert!(rx.try_recv().is_err());
}
