//! Measures a real device. Same setup as the acceptance test:
//!   cargo test --release -p nexdroid-core --test benchmark -- --ignored --nocapture
//! Prints one Markdown table; docs/PERFORMANCE.md holds published results.
use nexdroid_core::{
    Nexdroid,
    device::{Camera, DeviceSpec, Gpu},
    emulator::{Input, TouchPoint},
    engine::StartOptions,
    paths::Paths,
};
use std::{path::Path, time::{Duration, Instant}};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real Android device"]
async fn benchmark() {
    let nx = Nexdroid::open(Paths::resolve().unwrap()).unwrap();
    let images = nx.sdk.installed_images();
    let (image, info) = match std::env::var("NEXDROID_E2E_API") {
        Ok(api) => images.iter().find(|i| i.1.api == api),
        Err(_) => images.last(),
    }
    .expect("an installed system image");
    let host = nx.host().await;
    let mut out: Vec<(&str, String)> = vec![("Android", format!("{} (API {})", info.android, info.api)), ("Acceleration", host.acceleration.detail.clone())];
    let d = nx
        .create(DeviceSpec {
            name: format!("Benchmark {}", nexdroid_core::device::new_id()),
            image: image.clone(),
            cores: 2,
            ram_mb: 2048,
            storage_mb: 6144,
            width: 1080,
            height: 1920,
            density: 420,
            gpu: Gpu::Auto,
            model: String::new(),
            audio: false,
            microphone: false,
            camera_back: Camera::None,
            camera_front: Camera::None,
            group: String::new(),
            allow_host_access: false,
        })
        .unwrap();
    let id = d.id.as_str();
    let opts = StartOptions { allow_software_cpu: true, ..Default::default() };
    let boot = async || {
        let t = Instant::now();
        nx.start(id, &opts).await.unwrap();
        nx.wait_booted(id, Duration::from_secs(900)).await.unwrap();
        t.elapsed()
    };
    let secs = |d: Duration| format!("{:.1} s", d.as_secs_f64());
    out.push(("First boot", secs(boot().await)));
    let t = Instant::now();
    nx.stop(id).await.unwrap();
    out.push(("Clean shutdown", secs(t.elapsed())));
    out.push(("Second boot", secs(boot().await)));
    let (serial, adb) = (nx.serial(id).unwrap(), nx.adb());
    tokio::time::sleep(Duration::from_secs(20)).await; // let Android finish its start-up work

    let apk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testapp/build/probe.apk");
    let t = Instant::now();
    nx.install_apk(id, &apk, false).await.unwrap();
    out.push(("Install a small APK", secs(t.elapsed())));
    let t = Instant::now();
    adb.launch(&serial, "dev.nexdroid.probe").await.unwrap();
    out.push(("Open an app", secs(t.elapsed())));
    tokio::time::sleep(Duration::from_secs(2)).await;

    // From sending a touch to receiving the first picture in which the button
    // looks pressed. Only the button counts: a cursor may blink elsewhere.
    let c = nx.control(id).await.unwrap();
    let nodes = adb.ui_dump(&serial).await.unwrap();
    let at = nodes.iter().find(|n| n.text == "Add one").unwrap().center();
    let (x, y) = (at.0 as f64 / 1080.0, at.1 as f64 / 1920.0);
    let button = |f: &nexdroid_core::emulator::Frame| {
        let i = ((y * f64::from(f.height)) as usize * f.width as usize + ((x - 0.2) * f64::from(f.width)) as usize) * 4;
        f.rgba.get(i..i + 3).map(<[u8]>::to_vec)
    };
    let mut ms = Vec::new();
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(900)).await; // the button's animation ends
        let first = c.next_frame(0, 1920, 1920).await.unwrap().expect("a frame");
        let (mut seq, idle) = (first.seq, button(&first));
        let t = Instant::now();
        c.send(Input::Touch { points: vec![TouchPoint { id: 0, x, y, down: true }] }).await.unwrap();
        while t.elapsed() < Duration::from_secs(1) {
            if let Some(f) = c.next_frame(seq, 1920, 1920).await.unwrap() {
                seq = f.seq;
                if button(&f) != idle {
                    ms.push(t.elapsed().as_secs_f64() * 1000.0);
                    break;
                }
            }
        }
        c.send(Input::Touch { points: vec![TouchPoint { id: 0, x, y, down: false }] }).await.unwrap();
    }
    ms.sort_by(f64::total_cmp);
    if ms.is_empty() {
        out.push(("Touch to picture", "no change within 1 s".into()));
    } else {
        out.push(("Touch to picture, median", format!("{:.0} ms of {} touches", ms[ms.len() / 2], ms.len())));
        out.push(("Touch to picture, 95th percentile", format!("{:.0} ms", ms[(ms.len() * 95 / 100).min(ms.len() - 1)])));
    }

    // Constant movement: the launcher's app list or notification shade being dragged.
    // The smaller picture shows how much of the cost is moving pixels.
    for (what, edge) in [("Frames received while dragging, 1080×1920", 1920), ("Frames received while dragging, 540×960", 960)] {
        let (mut frames, mut seq) = (0, 0);
        let t = Instant::now();
        let mut step = 0;
        while t.elapsed() < Duration::from_secs(10) {
            let phase = f64::from(step % 60) / 60.0;
            let y = 0.01 + 0.7 * (1.0 - (2.0 * phase - 1.0).abs());
            c.send(Input::Touch { points: vec![TouchPoint { id: 0, x: 0.5, y, down: true }] }).await.unwrap();
            step += 1;
            let next = tokio::time::timeout(Duration::from_millis(16), c.next_frame(seq, edge, edge)).await;
            if let Ok(Ok(Some(f))) = next {
                frames += 1;
                seq = f.seq;
            }
        }
        out.push((what, format!("{:.0} per second", f64::from(frames) / t.elapsed().as_secs_f64())));
    }
    c.send(Input::Touch { points: vec![TouchPoint { id: 0, x: 0.5, y: 0.01, down: false }] }).await.unwrap();

    nx.usage(id).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let u = nx.usage(id).unwrap();
    out.push(("Memory used on the computer (2 GB device)", format!("{} MB", u.memory_mb)));
    out.push(("Disk used", format!("{} MB", u.disk_mb)));
    let t = Instant::now();
    c.save_snapshot("bench").await.unwrap();
    out.push(("Save a snapshot", secs(t.elapsed())));
    let t = Instant::now();
    nx.load_snapshot(id, "bench").await.unwrap();
    out.push(("Restore a snapshot, isolation verified", secs(t.elapsed())));

    nx.stop(id).await.unwrap();
    nx.delete(id).unwrap();
    println!("\n| Measurement | Result |\n|---|---|");
    for (k, v) in out {
        println!("| {k} | {v} |");
    }
}
