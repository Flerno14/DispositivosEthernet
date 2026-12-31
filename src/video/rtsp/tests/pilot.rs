use super::*;
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::sync::atomic::{AtomicBool, Ordering};
#[repr(C)]
#[derive(Default)]
struct Memory {
    size: u32,
    faults: u32,
    peak: usize,
    working: usize,
    rest: [usize; 6],
}
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> RawHandle;
    fn GetProcessTimes(
        h: RawHandle,
        created: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn K32GetProcessMemoryInfo(h: RawHandle, data: *mut Memory, size: u32) -> i32;
}
fn resources(app: &App) -> (f64, f64) {
    let mut elapsed = 0u64;
    let mut working = 0u64;
    let tiles = &app.mosaic.as_ref().unwrap().tiles;
    // Handles belong to this process or to live decoders owned by the four tiles.
    for h in std::iter::once(unsafe { GetCurrentProcess() }).chain(
        tiles
            .iter()
            .flatten()
            .map(|p| p.stream.as_ref().unwrap().child.as_raw_handle()),
    ) {
        let (mut created, mut exit, mut kernel, mut user) = (0, 0, 0, 0);
        let size = std::mem::size_of::<Memory>() as u32;
        let mut mem = Memory {
            size,
            ..Default::default()
        };
        unsafe {
            assert_ne!(
                GetProcessTimes(h, &mut created, &mut exit, &mut kernel, &mut user),
                0
            );
            assert_ne!(K32GetProcessMemoryInfo(h, &mut mem, size), 0);
        }
        elapsed += kernel + user;
        working += mem.working as u64;
    }
    (elapsed as f64 / 1e7, working as f64 / 1048576.)
}
fn draw(app: &mut App, ctx: &egui::Context) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1350., 860.),
            )),
            ..Default::default()
        },
        |ctx| app.mosaic_ui(ctx),
    );
    thread::sleep(Duration::from_millis(24));
}
#[test]
#[ignore = "Quatro câmeras sintéticas locais com FFmpeg"]
fn four_streams_and_interruption() {
    exercise(4)
}
#[test]
#[ignore = "Dezesseis câmeras sintéticas locais com FFmpeg"]
fn sixteen_streams_and_interruption() {
    exercise(16)
}
fn exercise(count: usize) {
    let ctx = egui::Context::default();
    let mut app = App::with_bridge(Bridge {
        tx: std::sync::mpsc::channel().0,
        rx: std::sync::mpsc::channel().1,
    });
    app.open_mosaic();
    app.mosaic.as_mut().unwrap().resize(count);
    let data = [false, true].map(|hevc| sample_size(hevc, "color=c=red:s=640x360:r=15"));
    let link = Link {
        ip: "127.0.0.1".into(),
        up: true,
        ..Default::default()
    };
    let mut servers = vec![];
    let stop = Arc::new(AtomicBool::new(false));
    for i in 0..count {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut p = camera();
        p.small = true;
        p.port = listener.local_addr().unwrap().port();
        let units = data[i % 2].clone();
        let signal = if i == 0 {
            stop.clone()
        } else {
            Arc::new(AtomicBool::new(false))
        };
        servers.push(thread::spawn(move || {
            serve_until(listener, i % 2 == 1, units, Some(signal))
        }));
        p.stats.begin();
        p.stream = Some(start(&p, &link, ctx.clone()).unwrap());
        p.password.clear();
        app.mosaic.as_mut().unwrap().tiles[i] = Some(p);
        draw(&mut app, &ctx);
    }
    let begin = Instant::now();
    while app
        .mosaic
        .as_ref()
        .unwrap()
        .tiles
        .iter()
        .flatten()
        .any(|p| p.texture.is_none())
    {
        assert!(begin.elapsed() < Duration::from_secs(12));
        draw(&mut app, &ctx);
    }
    let t = Instant::now();
    let (cpu, mut peak) = resources(&app);
    while t.elapsed() < Duration::from_secs(4) {
        draw(&mut app, &ctx);
        peak = peak.max(resources(&app).1);
    }
    let utilization = (resources(&app).0 - cpu) / t.elapsed().as_secs_f64() * 100.;
    let n = thread::available_parallelism().unwrap().get();
    println!("PILOT cpu_one_core={utilization:.1}% cpu_total={:.2}% cores={n} sampled_peak_mib={peak:.1}",utilization/n as f64);
    for (i, p) in app
        .mosaic
        .as_ref()
        .unwrap()
        .tiles
        .iter()
        .flatten()
        .enumerate()
    {
        println!("PILOT tile={} {}", i + 1, p.metrics());
        assert_eq!(p.codec(), if i % 2 == 1 { "H.265" } else { "H.264" });
        assert_eq!(p.texture.as_ref().unwrap().size(), [640, 360]);
        assert!(p.stats.fps() > 1.);
    }
    stop.store(true, Ordering::Relaxed);
    let drop_time = Instant::now();
    while app.mosaic.as_ref().unwrap().tiles[0]
        .as_ref()
        .unwrap()
        .stream
        .is_some()
    {
        assert!(drop_time.elapsed() < Duration::from_secs(6));
        draw(&mut app, &ctx);
    }
    println!("PILOT dropout_ms={}", drop_time.elapsed().as_millis());
    let tiles = &app.mosaic.as_ref().unwrap().tiles;
    assert!(!tiles[0].as_ref().unwrap().notice.is_empty());
    assert!(tiles[1..]
        .iter()
        .flatten()
        .all(|p| p.stream.is_some() && p.stats.fps() > 1.));
    app.clear_link();
    for server in servers {
        let _ = server.join().unwrap();
    }
    assert!(app.mosaic.is_none());
}
