//! Acceptance test against a real Android device. Nothing is mocked.
//!
//! NEXDROID_HOME must hold an SDK with the emulator, platform tools and at
//! least one image; testapp/build.sh must have been run. Then:
//!   cargo test -p nexdroid-core --test device -- --ignored --nocapture
//! NEXDROID_E2E_API picks an Android version (default: oldest installed).
use nexdroid_core::{
    Nexdroid,
    assistant::{Assistant, CommandPlanner, Message},
    automation::{self, Workflow},
    device::{Camera, DeviceSpec, Gpu},
    emulator::{Input, TouchPoint},
    engine::{DeviceState, Isolation, StartOptions},
    events::Event,
    paths::Paths,
};
use serde_json::json;
use std::{path::Path, time::{Duration, Instant}};

const APP: &str = "dev.nexdroid.probe";
const BOOT: Duration = Duration::from_secs(900);

struct T {
    nx: std::sync::Arc<Nexdroid>,
    at: Instant,
}

impl T {
    fn ok(&mut self, what: &str) {
        println!("ok  {:>6.1}s  {what}", self.at.elapsed().as_secs_f32());
        self.at = Instant::now();
    }
    async fn see(&self, id: &str, text: &str) -> bool {
        let s = self.nx.serial(id).unwrap();
        for _ in 0..12 {
            let nodes = self.nx.adb().ui_dump(&s).await.unwrap_or_default();
            if nodes.iter().any(|n| n.text.contains(text)) {
                return true;
            }
            // An overloaded computer makes Android's own interface slow; answer as a person would.
            if nodes.iter().any(|n| n.text.contains("isn't responding"))
                && let Some(wait) = nodes.iter().find(|n| n.text == "Wait")
            {
                println!("      Android said its interface is not responding; choosing Wait");
                let (x, y) = wait.center();
                let _ = self.nx.adb().shell(&s, &["input", "tap", &x.to_string(), &y.to_string()]).await;
            }
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
        let shown: Vec<_> = self.nx.adb().ui_dump(&s).await.map(|n| n.into_iter().map(|n| n.text).filter(|t| !t.is_empty()).collect()).unwrap_or_default();
        println!("      expected \"{text}\", the screen shows {shown:?}; saved {:?}", self.nx.screenshot(id).await);
        false
    }
    async fn flow(&self, id: &str, steps: serde_json::Value) -> automation::Report {
        let w: Workflow = serde_json::from_value(json!({"name":"acceptance","steps":steps})).unwrap();
        let r = automation::run(&self.nx, &w, id).await.unwrap();
        for s in r.steps.iter().filter(|s| !s.passed) {
            println!("      {} -> {}", s.title, s.detail);
        }
        r
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real Android device"]
async fn acceptance() {
    let nx = Nexdroid::open(Paths::resolve().unwrap()).unwrap();
    let mut t = T { nx: nx.clone(), at: Instant::now() };
    let apk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testapp/build/probe.apk");
    let images = nx.sdk.installed_images();
    let (image, info) = match std::env::var("NEXDROID_E2E_API") {
        Ok(api) => images.iter().find(|i| i.1.api == api),
        Err(_) => images.last(),
    }
    .expect("an installed system image");
    let accel = nx.host().await.acceleration;
    println!("Android {} (API {}); {}", info.android, info.api, accel.detail);
    let opts = StartOptions { allow_software_cpu: true, ..Default::default() };

    let d = nx
        .create(DeviceSpec {
            name: format!("Acceptance {}", nexdroid_core::device::new_id()),
            image: image.clone(),
            cores: 2,
            ram_mb: 2048,
            storage_mb: 6144,
            width: 540,
            height: 960,
            density: 240,
            gpu: Gpu::Auto,
            model: String::new(),
            audio: false,
            microphone: false,
            camera_back: Camera::Emulated,
            camera_front: Camera::None,
            group: String::new(),
            allow_host_access: false,
        })
        .unwrap();
    let id = d.id.as_str();

    if !accel.available {
        let e = nx.start(id, &StartOptions::default()).await.unwrap_err();
        assert!(e.kind() == "host" && e.hint().is_some());
        t.ok("refuses to start without virtualization unless allowed");
    }

    nx.start(id, &opts).await.unwrap();
    assert_eq!(nx.start(id, &opts).await.unwrap_err().kind(), "conflict");
    assert_eq!(nx.delete(id).unwrap_err().kind(), "conflict", "a running device cannot be deleted");
    nx.wait_booted(id, BOOT).await.unwrap();
    let (serial, adb) = (nx.serial(id).unwrap(), nx.adb());
    assert_eq!(adb.prop(&serial, "ro.build.version.sdk").await.unwrap(), info.api.split('.').next().unwrap());
    t.ok("4  a real Android device boots, and 7  ADB connects");

    assert_eq!(nx.isolation(id), Isolation::Active);
    let c = nx.control(id).await.unwrap();
    // Android reports "booted" a little before its launcher first draws.
    let (mut seq, mut drawn) = (0, false);
    let limit = Instant::now() + Duration::from_secs(90);
    while !drawn && Instant::now() < limit {
        let Some(f) = c.next_frame(seq, 960, 960).await.unwrap() else { continue };
        if f.width == 0 {
            seq = f.seq;
            continue;
        }
        assert!(f.width >= 500 && f.rgba.len() == (f.width * f.height * 4) as usize);
        seq = f.seq;
        drawn = f.rgba.as_chunks::<4>().0.iter().any(|p| p[..3] != f.rgba[..3]);
    }
    assert!(drawn, "the picture never stopped being blank");
    t.ok("5  the guest framebuffer is streamed");

    nx.install_apk(id, &apk, false).await.unwrap();
    assert!(adb.packages(&serial).await.unwrap().iter().any(|p| p.name == APP && !p.system));
    let p = adb.package_details(&serial, APP).await.unwrap();
    assert!(p.debuggable && p.version_name == "1.0");
    assert!(p.permissions.iter().any(|p| p.name.ends_with(".CAMERA") && p.runtime && p.granted == Some(false)), "{:?}", p.permissions);
    t.ok("8  an APK installs");

    adb.launch(&serial, APP).await.unwrap();
    assert!(t.see(id, "Count: 0").await);
    assert!(adb.launch(&serial, "no.such.app").await.is_err());
    t.ok("9  an installed app launches");

    let nodes = adb.ui_dump(&serial).await.unwrap();
    let center = |text: &str| {
        let n = nodes.iter().find(|n| n.text == text || n.description == text).unwrap();
        (n.center().0 as f64 / 540.0, n.center().1 as f64 / 960.0)
    };
    let touch = async |id: i32, (x, y): (f64, f64), down: bool| {
        c.send(Input::Touch { points: vec![TouchPoint { id, x, y, down }] }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(120)).await;
    };
    touch(0, center("Add one"), true).await;
    touch(0, center("Add one"), false).await;
    assert!(t.see(id, "Count: 1").await, "touch");
    touch(0, center("User name"), true).await;
    touch(0, center("User name"), false).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    for k in ["S", "a", "m"] {
        c.send(Input::KeyPress { key: k.into() }).await.unwrap();
    }
    assert!(t.see(id, "Sam").await, "keyboard");
    // The soft keyboard, if Android showed one, covers the touch pad until it has gone.
    for _ in 0..20 {
        if !adb.shell(&serial, &["dumpsys", "input_method"]).await.unwrap().contains("mInputShown=true") {
            break;
        }
        adb.shell(&serial, &["input", "keyevent", "4"]).await.unwrap(); // Back closes only the keyboard
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let pad = center("Touch pad");
    touch(1, (pad.0 - 0.2, pad.1), true).await;
    touch(2, (pad.0 + 0.2, pad.1), true).await;
    touch(1, (pad.0 - 0.2, pad.1), false).await;
    touch(2, (pad.0 + 0.2, pad.1), false).await;
    assert!(t.see(id, "Pointers: 2").await, "two fingers at once");
    t.ok("6  mouse, keyboard and multi-touch reach the app");

    let r = t.flow(id, json!([
        {"do":"tap_text","text":"Probe host"},
        {"do":"wait_for_text","text":"Host access: blocked","seconds":30}
    ])).await;
    assert!(r.passed);
    t.ok("15 an app cannot reach this computer's ADB server");

    let r = t.flow(id, json!([
        {"do":"tap_text","text":"Log in"},
        {"do":"wait_for_text","text":"Welcome Sam"},
        {"do":"if_text","text":"Signed out","then":[{"do":"tap_text","text":"nope"}],"else":[{"do":"screenshot","name":"welcome"}]},
        {"do":"assert_app_running","package":APP},
        {"do":"assert_no_crash","package":APP}
    ])).await;
    assert!(r.passed && r.steps.iter().any(|s| s.artifact.is_some()) && r.dir.join("junit.xml").exists());
    t.ok("   a login workflow passes and writes a report");

    let png = std::fs::read(nx.screenshot(id).await.unwrap()).unwrap();
    assert!(png.starts_with(b"\x89PNG") && png.len() > 5000);
    t.ok("10 a screenshot is saved");

    let mut rx = nx.bus.subscribe();
    let log = nx.follow_log(id, "*:V").unwrap();
    adb.shell(&serial, &["log", "-t", "nexdroid", "live-marker"]).await.unwrap();
    let found = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match rx.recv().await {
                Ok(Event::Log { lines, .. }) if lines.iter().any(|l| l.contains("live-marker")) => return true,
                Ok(Event::LogClosed { .. }) => return false,
                _ => {}
            }
        }
    })
    .await;
    assert_eq!(found, Ok(true), "the log is followed live");
    log.abort();
    t.ok("   the device log is followed live");

    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("héllo it's.txt"), tmp.path().join("back.txt"));
    std::fs::write(&a, "round trip").unwrap();
    adb.push(&serial, &a, "/sdcard/héllo it's.txt").await.unwrap();
    assert!(adb.list_dir(&serial, "/sdcard").await.unwrap().iter().any(|e| e.name == "héllo it's.txt" && e.size == 10));
    adb.pull(&serial, "/sdcard/héllo it's.txt", &b).await.unwrap();
    assert_eq!(std::fs::read(&b).unwrap(), b"round trip");
    t.ok("   files copy both ways");

    c.set_battery(23, false).await.unwrap();
    c.set_gps(37.422, -122.0841, 0.0).await.unwrap();
    nx.set_network(id, "slow").await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(adb.shell(&serial, &["dumpsys", "battery"]).await.unwrap().contains("level: 23"));
    nx.set_network(id, "offline").await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(adb.shell(&serial, &["ip", "route", "get", "8.8.8.8"]).await.is_err(), "offline means offline");
    nx.set_network(id, "wifi").await.unwrap();
    nx.set_display(id, Some((480, 800, 200))).await.unwrap();
    assert!(adb.shell(&serial, &["wm", "size"]).await.unwrap().contains("Override size: 480x800"));
    nx.set_display(id, None).await.unwrap();
    t.ok("   battery, location, network and resolution can be simulated");

    let u = nx.usage(id).unwrap();
    assert!(u.memory_mb > 300 && u.disk_mb > 0, "{u:?}");
    t.ok("14 resource use is measured");

    c.save_snapshot("one").await.unwrap();
    adb.launch(&serial, APP).await.unwrap();
    assert!(t.flow(id, json!([{"do":"tap_text","text":"Add one"},{"do":"wait_for_text","text":"Count: 2"}])).await.passed);
    for turn in [1, 3, 0] {
        nx.rotate(id, turn).await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await; // from one landscape to the other nothing else shows it is done
        let wide = turn != 0;
        let limit = Instant::now() + Duration::from_secs(60);
        let nodes = loop {
            let n = adb.ui_dump(&serial).await.unwrap_or_default();
            // The frame carries the orientation that touches are mapped with.
            let f = c.next_frame(0, 960, 960).await.unwrap();
            if n.iter().any(|n| n.text == "Add one" && (n.center().0 > 400) == wide) && f.is_some_and(|f| f.rotation == turn && (f.width > f.height) == wide) {
                break n;
            }
            assert!(Instant::now() < limit, "the app follows turn {turn}");
            tokio::time::sleep(Duration::from_millis(500)).await;
        };
        let at = |what: &str| nodes.iter().find(|n| n.text.starts_with(what)).unwrap();
        let before: u32 = at("Count: ").text[7..].parse().unwrap();
        let (w, h) = if wide { (960.0, 540.0) } else { (540.0, 960.0) };
        let p = (at("Add one").center().0 as f64 / w, at("Add one").center().1 as f64 / h);
        touch(0, p, true).await;
        touch(0, p, false).await;
        assert!(t.see(id, &format!("Count: {}", before + 1)).await, "touch after turn {turn}");
    }
    t.ok("   touches land correctly in landscape, both ways round");

    nx.start_recording(id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let video = std::fs::read(nx.stop_recording(id).await.unwrap()).unwrap();
    assert!(video.len() > 5000 && video.starts_with(b"\x1a\x45\xdf\xa3"), "a WebM file, got {} bytes", video.len());
    t.ok("   the screen is recorded");

    // Several times: reconnecting depends on timing, and one restore may be lucky.
    for _ in 0..5 {
        let begun = Instant::now();
        nx.load_snapshot(id, "one").await.unwrap();
        println!("      restored in {:.1} s", begun.elapsed().as_secs_f32());
        assert_eq!(nx.isolation(id), Isolation::Active);
    }
    assert!(t.see(id, "Count: 1").await, "state from before the snapshot returns");
    assert!(nx.snapshots(id).await.unwrap().iter().any(|s| s.id == "one"));
    c.delete_snapshot("one").await.unwrap();
    t.ok("12 a snapshot is restored");

    let serial = nx.serial(id).unwrap();
    let (answer, _) = tokio::join!(adb.query(&serial, "sleep 3; echo still-here", 60), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        adb.raw(&serial, &["reconnect"], 10).await.unwrap();
    });
    assert!(answer.unwrap().stdout.contains("still-here"));
    t.ok("   a dropped ADB connection is survived");

    let r = t.flow(id, json!([{"do":"tap_text","text":"Crash"},{"do":"wait","ms":2500},{"do":"assert_no_crash","package":APP}])).await;
    assert!(!r.passed && r.steps[2].detail.contains("Deliberate probe crash"), "{:?}", r.steps);
    let ai = Assistant::default();
    let reply = ai.send(&nx, &CommandPlanner, "t", Some(id), &format!("Why did {APP} crash?")).await.unwrap();
    assert!(reply.messages.iter().any(|m| matches!(m, Message::Tool { ok: true, content, .. } if content.contains("Deliberate probe crash"))));
    let reply = ai.send(&nx, &CommandPlanner, "t", Some(id), "open no.such.app").await.unwrap();
    assert!(reply.messages.iter().any(|m| matches!(m, Message::Tool { ok: false, .. })));
    t.ok("16 the assistant reports real crashes, and 17 real failures");

    println!("      {}", nx.stop(id).await.unwrap());
    assert_eq!(nx.state(id), DeviceState::Stopped);
    let mut sys = sysinfo::System::new_all();
    sys.refresh_all();
    let left = sys.processes().values().filter(|p| p.cmd().iter().any(|a| a.to_string_lossy().contains(id))).count();
    assert_eq!(left, 0, "nothing of the device keeps running");
    t.ok("18 the device shuts down and leaves no process behind");

    if sys.available_memory() >> 20 < 16384 {
        let greedy = nx.create(DeviceSpec { name: "Too large".into(), ram_mb: 16384, ..d.spec.clone() }).unwrap();
        let e = nx.start(&greedy.id, &opts).await.unwrap_err();
        assert!(e.to_string().contains("memory"), "{e}");
        nx.delete(&greedy.id).unwrap();
        t.ok("14 a device that does not fit in memory is refused");
    }

    let file = nx.backup(id).await.unwrap();
    let back = nx.restore(&file).await.unwrap();
    std::fs::remove_file(file).unwrap();
    nx.start(&back.id, &opts).await.unwrap();
    nx.wait_booted(&back.id, BOOT).await.unwrap();
    adb.launch(&nx.serial(&back.id).unwrap(), APP).await.unwrap();
    assert!(t.see(&back.id, "Count: 1").await);
    nx.stop(&back.id).await.unwrap();
    nx.delete(&back.id).unwrap();
    t.ok("   a backup is restored as a working device");

    let copy = nx.clone_device(id, "Acceptance clone").await.unwrap();
    t.ok("   the device is cloned");
    // Started together: independent ports, processes and data.
    let (x, y) = tokio::join!(nx.start(id, &opts), nx.start(&copy.id, &opts));
    x.unwrap();
    y.unwrap();
    let (x, y) = tokio::join!(nx.wait_booted(id, BOOT), nx.wait_booted(&copy.id, BOOT));
    x.unwrap();
    y.unwrap();
    let s2 = nx.serial(&copy.id).unwrap();
    assert_ne!(nx.serial(id).unwrap(), s2);
    t.ok("13 two devices run at the same time");
    adb.launch(&nx.serial(id).unwrap(), APP).await.unwrap();
    assert!(t.see(id, "Count: 1").await);
    t.ok("11 app data survived the restart");
    adb.launch(&s2, APP).await.unwrap();
    assert!(t.see(&copy.id, "Add one").await); // also answers Android's "isn't responding" dialog
    assert!(t.flow(&copy.id, json!([{"do":"tap_text","text":"Add one"}])).await.passed);
    assert!(t.see(&copy.id, "Count: 2").await);
    adb.uninstall(&s2, APP).await.unwrap();
    assert!(t.see(id, "Count: 1").await, "the original is unaffected by its clone");
    assert!(adb.package_details(&nx.serial(id).unwrap(), APP).await.is_ok());
    t.ok("13 their data is independent");

    let (x, y) = tokio::join!(nx.stop(id), nx.stop(&copy.id));
    x.unwrap();
    y.unwrap();
    nx.delete(id).unwrap();
    nx.delete(&copy.id).unwrap();
    assert!(!nx.paths.device_dir(id).exists());
    t.ok("   devices are deleted");
}
