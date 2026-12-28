//! NEXDROID core. The desktop app, the CLI and the tests all go through
//! [`Nexdroid`], so they share validation, isolation and auditing.
pub mod adb;
pub mod apk;
pub mod assistant;
pub mod automation;
pub mod device;
pub mod emulator;
pub mod engine;
pub mod error;
pub mod events;
pub mod host;
pub mod paths;
pub mod sdk;
pub mod store;

use adb::Adb;
use device::{Device, DeviceSpec};
use engine::{Backend, DeviceState, EmulatorBackend, Isolation, StartOptions, Usage};
pub use error::{Error, Result};
use events::{Bus, Event};
use paths::Paths;
use sdk::Sdk;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use store::Store;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Use this Android SDK instead of NEXDROID's own (for Android Studio users).
    pub sdk_dir: Option<PathBuf>,
    /// Base URL of the NEXDROID AI gateway. Provider keys live there, not here.
    pub gateway_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceView {
    #[serde(flatten)]
    pub device: Device,
    pub android: String,
    pub api: String,
    pub abi: String,
    pub image_installed: bool,
    pub state: DeviceState,
    pub isolation: Isolation,
    pub serial: Option<String>,
}

/// Bandwidth in kbit/s (0 = unlimited) and round-trip delay in ms.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct NetworkProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub up: u32,
    pub down: u32,
    pub delay_min: u32,
    pub delay_max: u32,
}

pub const NETWORKS: [NetworkProfile; 5] = [
    NetworkProfile { id: "wifi", name: "Normal Wi-Fi", up: 0, down: 0, delay_min: 0, delay_max: 0 },
    NetworkProfile { id: "slow", name: "Slow internet", up: 128, down: 384, delay_min: 80, delay_max: 200 },
    NetworkProfile { id: "latency", name: "High latency", up: 0, down: 0, delay_min: 600, delay_max: 900 },
    NetworkProfile { id: "unstable", name: "Unstable network", up: 256, down: 512, delay_min: 20, delay_max: 2500 },
    NetworkProfile { id: "offline", name: "Offline", up: 0, down: 0, delay_min: 0, delay_max: 0 },
];

pub struct Nexdroid {
    pub paths: Paths,
    pub store: Store,
    pub bus: Bus,
    pub sdk: Sdk,
    engine: EmulatorBackend,
    usage: Mutex<sysinfo::System>,
    recordings: tokio::sync::Mutex<HashSet<String>>,
}


impl Nexdroid {
    pub fn open(paths: Paths) -> Result<Arc<Self>> {
        let store = Store::open(&paths.db())?;
        let bus = Bus::default();
        let settings: Settings = store.get("settings", "app")?.unwrap_or_default();
        let sdk = Sdk::new(settings.sdk_dir.unwrap_or_else(|| paths.default_sdk()), paths.downloads(), bus.clone());
        let engine = EmulatorBackend::new(paths.clone(), sdk.clone(), bus.clone());
        Ok(Arc::new(Nexdroid { paths, store, bus, sdk, engine, usage: Mutex::new(sysinfo::System::new()), recordings: Default::default() }))
    }

    pub fn settings(&self) -> Result<Settings> {
        Ok(self.store.get("settings", "app")?.unwrap_or_default())
    }

    /// `sdk_dir` takes effect on the next start of the application.
    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        if let Some(d) = &s.sdk_dir
            && !d.is_dir()
        {
            return Err(Error::NotFound(format!("{} is not a folder", d.display())));
        }
        if let Some(u) = s.gateway_url.as_deref() {
            assistant::check_gateway(u)?;
        }
        self.store.put("settings", "app", s)
    }

    /// Records the outcome of a security-relevant operation and passes it on.
    pub fn audited<T>(&self, actor: &str, action: &str, target: &str, r: Result<T>) -> Result<T> {
        let (o, d) = match &r {
            Ok(_) => ("ok", String::new()),
            Err(e) => ("failed", e.to_string()),
        };
        if let Err(e) = self.store.audit(actor, action, target, o, &d) {
            tracing::error!("audit log: {e}");
        }
        r
    }

    pub async fn host(&self) -> host::HostReport {
        let (root, emu) = (self.paths.root.clone(), self.sdk.emulator());
        tokio::task::spawn_blocking(move || host::detect(&root, Some(&emu))).await.expect("host detection does not panic")
    }

    // ---- device definitions ----

    pub fn device(&self, id: &str) -> Result<Device> {
        self.store.get("device", id)?.ok_or_else(|| Error::NotFound(format!("No device with id {id}")))
    }

    /// Finds by id or, for people typing in a terminal, by unambiguous name.
    pub fn resolve(&self, key: &str) -> Result<Device> {
        if let Some(d) = self.store.get("device", key)? {
            return Ok(d);
        }
        let mut m: Vec<Device> = self.store.list("device")?;
        m.retain(|d| d.spec.name.eq_ignore_ascii_case(key));
        match m.len() {
            1 => Ok(m.remove(0)),
            0 => Err(Error::NotFound(format!("No device named \"{key}\""))),
            _ => Err(Error::Conflict(format!("Several devices are named \"{key}\"; use the id"))),
        }
    }

    pub async fn devices(&self) -> Result<Vec<DeviceView>> {
        let mut all: Vec<Device> = self.store.list("device")?;
        self.engine.refresh(&all).await;
        all.sort_by(|a, b| a.created.cmp(&b.created));
        all.into_iter()
            .map(|d| {
                let (api, _, abi) = d.spec.image_parts()?;
                let (api, abi) = (api.to_string(), abi.to_string());
                Ok(DeviceView {
                    android: sdk::android_version(&api),
                    api,
                    abi,
                    image_installed: self.sdk.is_installed(&d.spec.image),
                    state: self.engine.state(&d.id),
                    isolation: self.engine.isolation(&d.id),
                    serial: self.engine.serial(&d.id).ok(),
                    device: d,
                })
            })
            .collect()
    }

    pub fn create(&self, spec: DeviceSpec) -> Result<Device> {
        spec.validate()?;
        let spec = spec.with_required_ram()?;
        if !self.sdk.is_installed(&spec.image) {
            return Err(Error::NotFound(format!("Install the system image {} first", spec.image)));
        }
        let d = Device { id: device::new_id(), created: chrono::Utc::now().to_rfc3339(), last_started: None, spec };
        d.write_avd(&self.paths)?;
        self.store.put("device", &d.id, &d)?;
        self.bus.emit(Event::DevicesChanged);
        Ok(d)
    }

    pub fn update(&self, id: &str, spec: DeviceSpec) -> Result<Device> {
        spec.validate()?;
        let spec = spec.with_required_ram()?;
        let mut d = self.device(id)?;
        self.require_stopped(id)?;
        let has_data = self.paths.device_dir(id).join("userdata-qemu.img").exists();
        if has_data && (spec.image != d.spec.image || spec.storage_mb != d.spec.storage_mb) {
            return Err(Error::Conflict(
                "Android version and storage size are fixed once a device has been started. Create a new device instead".into(),
            ));
        }
        d.spec = spec;
        d.write_avd(&self.paths)?;
        self.store.put("device", id, &d)?;
        self.bus.emit(Event::DevicesChanged);
        Ok(d)
    }

    fn require_stopped(&self, id: &str) -> Result<()> {
        // Another NEXDROID process may be running it, so look at real processes.
        let dir = self.paths.device_dir(id);
        if emulator::discover(&self.paths.avd()).iter().any(|x| x.avd_dir == dir)
            || self.engine.pid(id).is_some()
        {
            return Err(Error::Conflict("Stop the device first".into()));
        }
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.device(id)?;
        if !device::valid_id(id) {
            return Err(Error::invalid("Malformed device id"));
        }
        self.require_stopped(id)?;
        let dir = self.paths.device_dir(id);
        if dir.exists() {
            // Renaming first makes this all or nothing: if a file is still in use
            // (Windows, just after a stop), the device stays complete.
            let trash = dir.with_extension("deleted");
            let begun = std::time::Instant::now();
            while let Err(e) = std::fs::rename(&dir, &trash) {
                if begun.elapsed() > Duration::from_secs(15) {
                    return Err(e.into());
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            std::fs::remove_dir_all(trash)?;
        }
        let _ = std::fs::remove_file(self.paths.device_ini(id));
        let _ = std::fs::remove_file(self.paths.avd().join(recording_name(id)));
        let _ = std::fs::remove_file(self.paths.emulator_log(id));
        self.store.delete("device", id)?;
        self.bus.emit(Event::DevicesChanged);
        Ok(())
    }

    /// Independent copy, including installed apps and data.
    pub async fn clone_device(&self, id: &str, name: &str) -> Result<Device> {
        let src = self.device(id)?;
        self.require_stopped(id)?;
        let mut d = src.clone();
        d.id = device::new_id();
        d.created = chrono::Utc::now().to_rfc3339();
        d.last_started = None;
        d.spec.name = name.into();
        d.spec.validate()?;
        let (from, to) = (self.paths.device_dir(id), self.paths.device_dir(&d.id));
        let t2 = to.clone();
        let copied = blocking(move || {
            for f in disk_files(&from)? {
                let out = t2.join(&f);
                std::fs::create_dir_all(out.parent().unwrap())?;
                sparse_copy(&mut std::fs::File::open(from.join(&f))?, &out)?;
            }
            Ok(())
        })
        .await;
        if let Err(e) = copied {
            let _ = std::fs::remove_dir_all(&to);
            return Err(e);
        }
        d.write_avd(&self.paths)?;
        self.store.put("device", &d.id, &d)?;
        self.bus.emit(Event::DevicesChanged);
        Ok(d)
    }

    /// One compressed file holding the definition and disks. Named snapshots
    /// are tied to one device instance and are not included.
    pub async fn backup(&self, id: &str) -> Result<PathBuf> {
        let d = self.device(id)?;
        self.require_stopped(id)?;
        let dir = self.paths.device_dir(id);
        let safe: String = d.spec.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let out = self.paths.backups().join(format!("{safe}-{}.nexdroid", chrono::Utc::now().format("%Y%m%d-%H%M%S")));
        let o2 = out.clone();
        blocking(move || {
            let tmp = o2.with_extension("partial");
            let gz = flate2::write::GzEncoder::new(std::io::BufWriter::new(std::fs::File::create(&tmp)?), flate2::Compression::fast());
            let mut t = tar::Builder::new(gz);
            let json = serde_json::to_vec_pretty(&d)?;
            let mut h = tar::Header::new_gnu();
            h.set_size(json.len() as u64);
            h.set_mode(0o600);
            t.append_data(&mut h, "device.json", &json[..])?;
            for f in disk_files(&dir)? {
                t.append_path_with_name(dir.join(&f), Path::new("disk").join(&f))?;
            }
            t.into_inner()?.finish()?.flush()?;
            Ok(std::fs::rename(tmp, &o2)?)
        })
        .await?;
        Ok(out)
    }

    /// Restores a backup as a new device; nothing existing is overwritten.
    pub async fn restore(&self, file: &Path) -> Result<Device> {
        let new = device::new_id();
        let to = self.paths.device_dir(&new);
        let (file, t2) = (file.to_path_buf(), to.clone());
        let unpacked = blocking(move || {
            let mut a = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(std::fs::File::open(file)?)));
            let mut dev: Option<Device> = None;
            for e in a.entries()? {
                let mut e = e?;
                let p = e.path()?.into_owned();
                if p == Path::new("device.json") {
                    let mut s = String::new();
                    (&mut e).take(1 << 20).read_to_string(&mut s)?;
                    dev = Some(serde_json::from_str(&s)?);
                } else if let Ok(rel) = p.strip_prefix("disk") {
                    // Backups can come from other people: plain files only, no escapes.
                    let plain = rel.components().all(|c| matches!(c, std::path::Component::Normal(_)));
                    if !plain || !matches!(e.header().entry_type(), tar::EntryType::Regular | tar::EntryType::GNUSparse) {
                        return Err(Error::invalid("The backup contains an unsafe entry"));
                    }
                    let out = t2.join(rel);
                    std::fs::create_dir_all(out.parent().unwrap())?;
                    sparse_copy(&mut e, &out)?;
                }
            }
            dev.ok_or_else(|| Error::invalid("This is not a NEXDROID backup"))
        })
        .await
        .and_then(|d| d.spec.validate().map(|_| d));
        let mut d = match unpacked {
            Ok(d) => d,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&to);
                return Err(e);
            }
        };
        d.id = new;
        d.created = chrono::Utc::now().to_rfc3339();
        d.last_started = None;
        d.spec.allow_host_access = false; // never inherit a lowered boundary
        d.write_avd(&self.paths)?;
        self.store.put("device", &d.id, &d)?;
        self.bus.emit(Event::DevicesChanged);
        Ok(d)
    }

    // ---- lifecycle ----

    pub async fn start(&self, id: &str, o: &StartOptions) -> Result<()> {
        let mut d = self.device(id)?;
        self.engine.refresh(std::slice::from_ref(&d)).await;
        self.engine.start(&d, o).await?;
        d.last_started = Some(chrono::Utc::now().to_rfc3339());
        self.store.put("device", id, &d)
    }

    pub async fn stop(&self, id: &str) -> Result<&'static str> {
        self.attach(id).await?;
        if self.recordings.lock().await.contains(id) {
            let _ = self.stop_recording(id).await; // keep what was recorded
        }
        self.engine.stop(id).await
    }

    pub async fn restart(&self, id: &str, o: &StartOptions) -> Result<()> {
        self.stop(id).await?;
        self.start(id, o).await
    }

    pub async fn wait_booted(&self, id: &str, limit: Duration) -> Result<()> {
        self.engine.wait_booted(id, limit).await
    }

    /// Picks up a device started by another process, if there is one.
    pub async fn attach(&self, id: &str) -> Result<Device> {
        let d = self.device(id)?;
        self.engine.refresh(std::slice::from_ref(&d)).await;
        Ok(d)
    }

    pub fn state(&self, id: &str) -> DeviceState {
        self.engine.state(id)
    }
    pub fn isolation(&self, id: &str) -> Isolation {
        self.engine.isolation(id)
    }
    pub fn is_running(&self, id: &str) -> bool {
        self.engine.state(id) == DeviceState::Running
    }
    pub fn serial(&self, id: &str) -> Result<String> {
        self.engine.serial(id)
    }
    pub fn adb(&self) -> Adb {
        Adb::new(self.sdk.adb())
    }
    pub async fn control(&self, id: &str) -> Result<Arc<emulator::Control>> {
        self.engine.control(&self.device(id)?).await
    }

    pub fn usage(&self, id: &str) -> Option<Usage> {
        let pid = sysinfo::Pid::from_u32(self.engine.pid(id)?);
        let mut s = self.usage.lock().unwrap_or_else(|p| p.into_inner());
        s.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        let p = s.process(pid)?;
        Some(Usage { cpu: p.cpu_usage(), memory_mb: p.memory() >> 20, disk_mb: disk_usage(&self.paths.device_dir(id)) >> 20 })
    }

    /// Host totals: CPU percent (0–100), used and total memory in MB.
    pub fn host_usage(&self) -> (f32, u64, u64) {
        let mut s = self.usage.lock().unwrap_or_else(|p| p.into_inner());
        s.refresh_cpu_usage();
        s.refresh_memory();
        (s.global_cpu_usage(), s.used_memory() >> 20, s.total_memory() >> 20)
    }

    // ---- applications ----

    pub async fn install_apk(&self, id: &str, apk: &Path, grant: bool) -> Result<apk::ApkInfo> {
        let serial = self.serial(id)?;
        let a2 = apk.to_path_buf();
        let info = blocking(move || apk::inspect(&a2)).await?;
        let adb = self.adb();
        let sdk = adb.prop(&serial, "ro.build.version.sdk").await?.parse().unwrap_or(0);
        let abis: Vec<String> = adb.prop(&serial, "ro.product.cpu.abilist").await?.split(',').map(String::from).collect();
        let b = info.blockers(sdk, &abis);
        if !b.is_empty() {
            return Err(Error::Guest(format!("{} cannot be installed: it {}", info.package, b.join("; it "))));
        }
        adb.install(&serial, apk, grant).await?;
        Ok(info)
    }

    /// Copies an installed app's APK files to a folder on the computer.
    pub async fn export_apk(&self, id: &str, pkg: &str, dir: &Path) -> Result<Vec<PathBuf>> {
        adb::check_package(pkg)?;
        let (serial, adb) = (self.serial(id)?, self.adb());
        let list = adb.shell(&serial, &["pm", "path", pkg]).await?;
        let mut out = Vec::new();
        for (i, p) in list.lines().filter_map(|l| l.strip_prefix("package:")).enumerate() {
            let f = dir.join(if i == 0 { format!("{pkg}.apk") } else { format!("{pkg}.split{i}.apk") });
            adb.pull(&serial, p, &f).await?;
            out.push(f);
        }
        if out.is_empty() { Err(Error::NotFound(format!("{pkg} is not installed"))) } else { Ok(out) }
    }

    // ---- media ----

    pub async fn screenshot(&self, id: &str) -> Result<PathBuf> {
        let png = self.adb().screenshot(&self.serial(id)?).await?;
        let p = self.paths.media().join(format!("{}-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S"), id));
        std::fs::write(&p, png)?;
        Ok(p)
    }

    /// Android's `screenrecord` stops by itself after three minutes.
    /// Records picture and sound with the emulator's own recorder, which works
    /// on every Android version. It stops by itself after an hour.
    pub async fn start_recording(&self, id: &str) -> Result<()> {
        let mut r = self.recordings.lock().await;
        if r.contains(id) {
            return Err(Error::Conflict("Already recording".into()));
        }
        // The recorder splits its arguments at spaces, so it gets a bare name in
        // its working directory, the folder of all devices.
        self.adb().console(&self.serial(id)?, &["screenrecord", "start", "--time-limit", "3600", "--fps", "30", &recording_name(id)]).await?;
        r.insert(id.into());
        Ok(())
    }

    pub async fn stop_recording(&self, id: &str) -> Result<PathBuf> {
        if !self.recordings.lock().await.remove(id) {
            return Err(Error::Conflict("Not recording".into()));
        }
        self.adb().console(&self.serial(id)?, &["screenrecord", "stop"]).await?;
        let from = self.paths.avd().join(recording_name(id));
        let to = self.paths.media().join(format!("{}-{}.webm", chrono::Local::now().format("%Y%m%d-%H%M%S"), id));
        // The file is finished shortly after the command returns.
        let mut size = 0;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let now = std::fs::metadata(&from).map_or(0, |m| m.len());
            if now > 0 && now == size && std::fs::rename(&from, &to).is_ok() {
                return Ok(to);
            }
            size = now;
        }
        Err(Error::Guest("The emulator did not write the recording; restart the device and try again".into()))
    }

    // ---- simulation ----

    pub async fn set_network(&self, id: &str, profile: &str) -> Result<()> {
        let n = NETWORKS.iter().find(|n| n.id == profile).ok_or_else(|| Error::Invalid(format!("Unknown network profile \"{profile}\"")))?;
        let (serial, adb) = (self.serial(id)?, self.adb());
        let radio = if n.id == "offline" { "disable" } else { "enable" };
        for net in ["wifi", "data"] {
            // Before Android 8 the shell user may not switch Wi-Fi, but the image's root shell may.
            let o = adb.shell_line(&serial, &format!("svc {net} {radio} 2>/dev/null || su 0 svc {net} {radio}"), 60).await?;
            if o.code != 0 {
                return Err(Error::Guest(format!("Android refused to {radio} {net}: {}", o.stderr.trim())));
            }
        }
        self.shape_network(id, n.up, n.down, n.delay_min, n.delay_max).await
    }

    pub async fn shape_network(&self, id: &str, up: u32, down: u32, dmin: u32, dmax: u32) -> Result<()> {
        if dmin > dmax || dmax > 60_000 {
            return Err(Error::invalid("Latency must be between 0 and 60000 ms, minimum first"));
        }
        let (serial, adb) = (self.serial(id)?, self.adb());
        adb.console(&serial, &["network", "speed", &if up == 0 && down == 0 { "full".into() } else { format!("{up}:{down}") }]).await?;
        adb.console(&serial, &["network", "delay", &format!("{dmin}:{dmax}")]).await?;
        Ok(())
    }

    pub async fn load_snapshot(&self, id: &str, name: &str) -> Result<()> {
        let d = self.device(id)?;
        self.engine.load_snapshot(&d, name).await
    }

    /// Turns the device; apps that support rotation follow.
    pub async fn rotate(&self, id: &str, quarter_turns: u32) -> Result<()> {
        let serial = self.serial(id)?;
        self.adb().shell(&serial, &["settings", "put", "system", "accelerometer_rotation", "1"]).await?;
        self.control(id).await?.set_orientation(0.0, 0.0, [0.0, 90.0, 180.0, -90.0][quarter_turns as usize % 4]).await
    }

    /// Temporarily overrides the screen size and density; `None` resets both.
    pub async fn set_display(&self, id: &str, size: Option<(u32, u32, u32)>) -> Result<()> {
        let (serial, adb) = (self.serial(id)?, self.adb());
        match size {
            Some((w, h, d)) => {
                if !(240..=3840).contains(&w) || !(240..=3840).contains(&h) || !(100..=700).contains(&d) {
                    return Err(Error::invalid("Resolution must be 240–3840 px and density 100–700 dpi"));
                }
                adb.shell(&serial, &["wm", "size", &format!("{w}x{h}")]).await?;
                adb.shell(&serial, &["wm", "density", &d.to_string()]).await?;
            }
            None => {
                adb.shell(&serial, &["wm", "size", "reset"]).await?;
                adb.shell(&serial, &["wm", "density", "reset"]).await?;
            }
        }
        Ok(())
    }

    // ---- snapshots ----

    pub async fn snapshots(&self, id: &str) -> Result<Vec<emulator::Snapshot>> {
        if self.is_running(id) {
            return self.control(id).await?.snapshots().await;
        }
        // Stopped: read what is on disk, so one can be chosen at start.
        let mut v = Vec::new();
        for e in std::fs::read_dir(self.paths.device_dir(id).join("snapshots")).into_iter().flatten().flatten() {
            if e.path().join("snapshot.pb").exists() {
                let created = e.metadata()?.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
                v.push(emulator::Snapshot { id: e.file_name().to_string_lossy().into(), created, size: disk_usage(&e.path()), compatible: true });
            }
        }
        Ok(v)
    }

    /// Streams the device log as batched events until the returned task is aborted.
    pub fn follow_log(&self, id: &str, filter: &str) -> Result<tokio::task::JoinHandle<()>> {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut child = self.adb().logcat(&self.serial(id)?, filter)?;
        let (bus, id) = (self.bus.clone(), id.to_string());
        let mut lines = BufReader::new(child.stdout.take().expect("stdout is piped")).split(b'\n');
        Ok(tokio::spawn(async move {
            // Dropping the child kills logcat, so the task must own all of it.
            let _child = child;
            let mut batch: Vec<String> = Vec::new();
            loop {
                let next = tokio::time::timeout(Duration::from_millis(120), lines.next_segment()).await;
                let done = matches!(next, Ok(Ok(None) | Err(_)));
                if let Ok(Ok(Some(l))) = &next {
                    batch.push(String::from_utf8_lossy(l).trim_end().to_string());
                }
                if !batch.is_empty() && (next.is_err() || done || batch.len() >= 200) {
                    bus.emit(Event::Log { id: id.clone(), stream: "logcat".into(), lines: std::mem::take(&mut batch) });
                }
                if done {
                    return bus.emit(Event::LogClosed { id, stream: "logcat".into() });
                }
            }
        }))
    }
}

fn recording_name(id: &str) -> String {
    format!("{}-recording.webm", paths::avd_name(id))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| Error::Invalid(format!("Internal task failed: {e}")))?
}

/// Files that make up a device's persistent state. Locks, logs, generated
/// configuration and instance-bound snapshots are left out.
fn disk_files(dir: &Path) -> Result<Vec<PathBuf>> {
    fn walk(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        for e in std::fs::read_dir(root.join(rel))? {
            let e = e?;
            let (name, t) = (e.file_name().to_string_lossy().into_owned(), e.file_type()?);
            let skip = ["snapshots", "config.ini", "hardware-qemu.ini", "read-snapshot.txt", "emu-launch-params.txt", "tmpAdbCmds"];
            if skip.contains(&name.as_str()) || name.ends_with(".lock") || name.ends_with(".log") {
                continue;
            }
            let p = rel.join(&name);
            if t.is_dir() {
                walk(root, &p, out)?;
            } else if t.is_file() {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut v = Vec::new();
    walk(dir, Path::new(""), &mut v)?;
    Ok(v)
}

/// Virtual disks are mostly empty; skipping zero blocks keeps copies small.
fn sparse_copy(from: &mut dyn Read, to: &Path) -> Result<()> {
    let mut f = std::fs::File::create(to)?;
    let mut buf = vec![0u8; 1 << 16];
    let mut len = 0u64;
    loop {
        let mut n = 0;
        while n < buf.len() {
            match from.read(&mut buf[n..])? {
                0 => break,
                k => n += k,
            }
        }
        if n == 0 {
            break;
        }
        if buf[..n].iter().all(|b| *b == 0) {
            f.seek(SeekFrom::Current(n as i64))?;
        } else {
            f.write_all(&buf[..n])?;
        }
        len += n as u64;
    }
    Ok(f.set_len(len)?)
}

/// Bytes actually allocated, not the virtual size.
fn disk_usage(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => disk_usage(&e.path()),
            #[cfg(unix)]
            Ok(m) => std::os::unix::fs::MetadataExt::blocks(&m) * 512,
            #[cfg(not(unix))]
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Arc<Nexdroid>) {
        let t = tempfile::tempdir().unwrap();
        let nx = Nexdroid::open(Paths::at(t.path()).unwrap()).unwrap();
        let img = nx.sdk.component_dir("system-images;android-30;default;x86_64");
        std::fs::create_dir_all(&img).unwrap();
        std::fs::write(img.join("system.img"), b"").unwrap();
        (t, nx)
    }

    #[tokio::test]
    async fn clone_and_backup_copy_disks_and_stay_independent() {
        let (_t, nx) = fixture();
        let a = nx.create(device::test_spec()).unwrap();
        let disk = nx.paths.device_dir(&a.id).join("userdata-qemu.img");
        let mut data = vec![0u8; 3 << 20];
        data[2 << 20] = 7;
        std::fs::write(&disk, &data).unwrap();
        std::fs::write(nx.paths.device_dir(&a.id).join("x.lock"), b"1").unwrap();

        let b = nx.clone_device(&a.id, "Copy").await.unwrap();
        let bdir = nx.paths.device_dir(&b.id);
        assert_eq!(std::fs::read(bdir.join("userdata-qemu.img")).unwrap(), data);
        assert!(!bdir.join("x.lock").exists());
        assert!(std::fs::read_to_string(nx.paths.device_ini(&b.id)).unwrap().contains(&b.id));

        let mut spec = a.spec.clone();
        spec.allow_host_access = true;
        nx.update(&a.id, spec).unwrap();
        let file = nx.backup(&a.id).await.unwrap();
        nx.delete(&a.id).unwrap();
        assert!(!disk.exists() && bdir.exists());
        let c = nx.restore(&file).await.unwrap();
        assert_eq!(std::fs::read(nx.paths.device_dir(&c.id).join("userdata-qemu.img")).unwrap(), data);
        assert!(!c.spec.allow_host_access, "a backup must not lower isolation");
    }

    #[tokio::test]
    async fn restore_rejects_escaping_entries() {
        let (t, nx) = fixture();
        let f = t.path().join("evil.nexdroid");
        let mut b = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(&f).unwrap(), flate2::Compression::fast()));
        let mut h = tar::Header::new_gnu();
        let name = b"disk/../../evil";
        h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
        h.set_size(1);
        h.set_mode(0o644);
        h.set_cksum();
        b.append(&h, &b"x"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
        assert!(nx.restore(&f).await.is_err());
        assert!(nx.devices().await.unwrap().is_empty());
        assert!(!nx.paths.avd().join("evil").exists());
    }

    #[tokio::test]
    async fn storage_and_image_are_fixed_after_first_start() {
        let (_t, nx) = fixture();
        let a = nx.create(device::test_spec()).unwrap();
        let mut s = a.spec.clone();
        s.storage_mb = 9000;
        nx.update(&a.id, s.clone()).unwrap();
        std::fs::write(nx.paths.device_dir(&a.id).join("userdata-qemu.img"), b"x").unwrap();
        s.storage_mb = 4096;
        assert_eq!(nx.update(&a.id, s).unwrap_err().kind(), "conflict");
        assert_eq!(nx.serial(&a.id).unwrap_err().kind(), "not_running");
    }
}
