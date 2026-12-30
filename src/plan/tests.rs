use super::*;
use std::{
    io::{Cursor, Write},
    sync::mpsc::{channel, Receiver},
};
const HEADER: &str = "MAC;Novo IP;Máscara;Gateway;Apelido;Série";
fn rows() -> Vec<Row> {
    sheet::parse(vec![
        (1, HEADER.split(';').map(str::to_owned).collect()),
        (
            2,
            vec![
                "02:00:00:00:00:01",
                "10.0.0.21",
                "255.255.255.0",
                "10.0.0.1",
                "Entrada",
                "S1",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        ),
        (
            3,
            vec![
                "02:00:00:00:00:02",
                "10.0.0.22",
                "255.255.255.0",
                "10.0.0.1",
                "Saída",
                "S2",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        ),
    ])
    .unwrap()
}
fn setup() -> (App, Plan, Receiver<Value>) {
    let (tx, rx) = channel();
    let mut a = App::with_bridge(Bridge {
        tx,
        rx: channel().1,
    });
    a.links.push(Link {
        id: "lan".into(),
        ip: "10.0.0.9".into(),
        mask: "255.255.255.0".into(),
        up: true,
        ..Default::default()
    });
    for n in 1..=2 {
        a.devices.push(Device {
            ip: format!("10.0.0.1{n}"),
            mac: format!("02-00-00-00-00-0{n}"),
            model: "teste".into(),
            source: "SDK Intelbras/Dahua".into(),
            web: format!("http://10.0.0.1{n}/"),
            onvif: String::new(),
            outside: false,
            info: [("serial".into(), format!("S{n}"))].into(),
        })
    }
    let p = Plan {
        link: a.connection(),
        rows: rows(),
        ..Default::default()
    };
    (a, p, rx)
}
fn reply(p: &mut Plan, a: &mut App, op: &str, data: Value) {
    p.reply(
        a,
        Reply {
            op: op.into(),
            result: Ok(data),
        },
    )
}
fn review_all() -> (App, Plan, Receiver<Value>) {
    let (mut a, mut p, rx) = setup();
    p.advance(&mut a, true);
    for n in 1..=2 {
        let req = rx.try_recv().unwrap();
        assert_eq!(req["op"], "ports");
        assert!(req.get("password").is_none());
        assert_eq!(req["serial"], format!("S{n}"));
        reply(
            &mut p,
            &mut a,
            "ports",
            json!([{"token":"sdk:test","mac":req["mac"],"label":"SDK","address":req["previous"],"prefix":24,"gateway":"10.0.0.1","dhcp":false,"multiple":false}]),
        );
    }
    assert!(rx.try_recv().is_err());
    assert!(p
        .rows
        .iter()
        .all(|r| r.state == State::Ready && !r.approved));
    p.user = "test".into();
    p.password = "fixture-only".into();
    (a, p, rx)
}
#[test]
fn sequential_approval_and_confirmation() {
    let (mut a, mut p, rx) = review_all();
    assert!(p.send(&mut a, 0, "apply").is_err());
    for r in &mut p.rows {
        r.approved = true
    }
    p.advance(&mut a, false);
    for n in 1..=2 {
        let apply = rx.try_recv().unwrap();
        assert_eq!(apply["op"], "apply");
        assert_eq!(apply["address"], format!("10.0.0.2{n}"));
        assert_eq!(apply["token"], "sdk:test");
        assert!(rx.try_recv().is_err());
        reply(&mut p, &mut a, "apply", json!({"uncertain":true}));
        let verify = rx.try_recv().unwrap();
        assert_eq!(verify["op"], "verify_mac");
        assert!(rx.try_recv().is_err());
        reply(
            &mut p,
            &mut a,
            "verify_mac",
            json!({"confirmed":true,"networkConfirmed":true,"ip":apply["address"],"panel":format!("http://10.0.0.2{n}/"),"mac":apply["mac"],"network":{"address":apply["address"],"prefix":24,"gateway":"10.0.0.1","dhcp":false}}),
        );
    }
    assert_eq!(a.devices[0].ip, "10.0.0.21");
    assert_eq!(a.inventory.alias(&p.rows[0].mac), Some("Entrada"));
    assert!(p.rows.iter().all(|r| r.state == State::Done));
    assert!(p.password.is_empty());
    assert!(!p.csv().contains("fixture-only"));
    assert!(rx.try_recv().is_err());
}
#[test]
fn ambiguous_result_never_repeats_or_continues() {
    for wrong_mac in [true, false] {
        let (mut a, mut p, rx) = review_all();
        for r in &mut p.rows {
            r.approved = true
        }
        p.advance(&mut a, false);
        let apply = rx.try_recv().unwrap();
        p.reply(
            &mut a,
            Reply {
                op: "apply".into(),
                result: Err("timeout".to_owned().into()),
            },
        );
        assert_eq!(rx.try_recv().unwrap()["op"], "verify_mac");
        let mac = if wrong_mac {
            "02-00-00-00-00-09"
        } else {
            "02-00-00-00-00-01"
        };
        reply(
            &mut p,
            &mut a,
            "verify_mac",
            json!({"confirmed":true,"networkConfirmed":true,"ip":apply["address"],"mac":mac,"network":{"address":apply["address"],"prefix":if wrong_mac{24}else{25},"gateway":"10.0.0.1","dhcp":false}}),
        );
        assert!(p.rows[0].state == State::Unknown);
        assert!(!p.rows[1].approved);
        assert_eq!(a.devices[0].ip, "10.0.0.11");
        assert!(rx.try_recv().is_err())
    }
}
#[test]
fn conflicts_and_wrong_identity() {
    for dest in [
        "10.0.0.22",
        "10.0.0.12",
        "10.0.0.9",
        "10.0.0.255",
        "10.0.0.1",
        "10.1.0.20",
        "10.0.0.11",
    ] {
        let (a, mut p, _) = setup();
        p.rows[0].ip = dest.into();
        assert!(p.rows[0].validate(&a, &p.rows).is_err(), "{dest}");
    }
    let (a, mut p, _) = setup();
    p.rows[0].serial = "different".into();
    assert!(p.rows[0].validate(&a, &p.rows).is_err());
    p.rows[0].mac = p.rows[1].mac.clone();
    assert!(p.rows[1].validate(&a, &p.rows).is_err());
}
#[test]
fn stop_and_rejection_require_new_approval() {
    let (mut a, mut p, rx) = review_all();
    for r in &mut p.rows {
        r.approved = true
    }
    p.advance(&mut a, false);
    rx.try_recv().unwrap();
    p.reply(
        &mut a,
        Reply {
            op: "apply".into(),
            result: Err(bridge::Failure::rejected("failed".into())),
        },
    );
    assert!(p.rows[0].state == State::Failed && p.rows[1].state == State::Ready);
    assert!(p.rows.iter().all(|r| !r.approved));
    assert!(rx.try_recv().is_err());
}
fn sample(ext: &str, bytes: &[u8]) -> Result<Vec<Row>, String> {
    let path = std::env::temp_dir().join(format!(
        "de-plan-{}-{}.{ext}",
        std::process::id(),
        activity::now().replace([' ', ':'], "")
    ));
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .unwrap();
    f.write_all(bytes).unwrap();
    drop(f);
    let r = sheet::read(path.to_str().unwrap());
    std::fs::remove_file(path).unwrap();
    r
}
#[test]
fn csv_variants() {
    let data = format!(
        "\u{feff}{HEADER}\r\n02:00:00:00:00:01;10.0.0.21;255.255.255.0;10.0.0.1;\"Sala; 2\";S1\r\n"
    );
    for s in [data.clone(), data.replace(';', ",")] {
        let r = sample("csv", s.as_bytes()).unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].alias.starts_with("Sala"))
    }
    for s in [
        data.replace("Apelido", "Senha"),
        data.replace("Sala", "=SUM"),
        data.replace("Série", "MAC"),
    ] {
        assert!(sample("csv", s.as_bytes()).is_err())
    }
}
#[test]
fn xlsx_shared_inline_and_formula() {
    for formula in ["", "<f>1+1</f>"] {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default();
        zip.start_file("xl/sharedStrings.xml", opt).unwrap();
        write!(zip, "<sst><si><t>MAC</t></si></sst>").unwrap();
        zip.start_file("xl/worksheets/sheet1.xml", opt).unwrap();
        write!(zip,r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>Novo IP</t></is></c><c r="C1" t="str"><v>Máscara</v></c><c r="D1" t="str"><v>Gateway</v></c></row><row r="4"><c r="A4" t="str"><v>02-00-00-00-00-01</v></c><c r="B4" t="str">{formula}<v>10.0.0.21</v></c><c r="C4" t="str"><v>255.255.255.0</v></c><c r="D4" t="str"><v>10.0.0.1</v></c></row></sheetData></worksheet>"#).unwrap();
        let r = sample("xlsx", &zip.finish().unwrap().into_inner());
        if formula.is_empty() {
            assert_eq!(r.unwrap()[0].line, 4)
        } else {
            assert!(r.is_err())
        }
    }
}
#[test]
fn modal_layout_and_no_implicit_writes() {
    let (mut a, p, rx) = review_all();
    let ctx = egui::Context::default();
    let frame = eframe::Frame::_new_kittest();
    a.plan = Some(p);
    for (x, y) in [(525., 430.), (960., 540.), (1500., 860.)] {
        for confirm in [false, true] {
            a.plan.as_mut().unwrap().rows[0].approved = true;
            a.plan.as_mut().unwrap().confirm = confirm;
            for _ in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(x, y),
                        )),
                        ..Default::default()
                    },
                    |ctx| a.plan_dialog(ctx, &frame),
                );
                assert!(!output.shapes.is_empty());
            }
        }
    }
    assert!(rx.try_recv().is_err());
}
#[test]
fn stop_always_checks_current_item() {
    let (mut a, mut p, rx) = review_all();
    for r in &mut p.rows {
        r.approved = true
    }
    p.advance(&mut a, false);
    let apply = rx.try_recv().unwrap();
    p.stop = true;
    reply(&mut p, &mut a, "apply", json!({}));
    assert_eq!(rx.try_recv().unwrap()["op"], "verify_mac");
    reply(
        &mut p,
        &mut a,
        "verify_mac",
        json!({"confirmed":true,"networkConfirmed":true,"ip":apply["address"],"panel":"http://10.0.0.21/","mac":apply["mac"],"network":{"address":apply["address"],"prefix":24,"gateway":"10.0.0.1","dhcp":false}}),
    );
    assert!(p.rows[0].state == State::Done && !p.rows[1].approved);
    assert!(rx.try_recv().is_err());
}
