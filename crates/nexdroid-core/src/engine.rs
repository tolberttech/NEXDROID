//! Device lifecycle. `Backend` is the seam between device management and a
//! concrete virtualization technology; `EmulatorBackend` is the only one today.
use crate::{
    adb::Adb,
    device::Device,
    emulator::{self, Control, Discovery},
    error::{Error, Result},
    events::{Bus, Event},
    host,
    paths::{Paths, avd_name},
    sdk::Sdk,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::TcpListener,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeviceState {
    Stopped,
    Starting,
    Booting { since: i64 },
    Running,
    Stopping,
    Failed { reason: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StartOptions {
    /// Run without a hypervisor. Android really runs, but 10–50× slower.
    pub allow_software_cpu: bool,
    /// Start even when the host looks too small.
    pub ignore_resources: bool,
    /// Resume from this named snapshot instead of booting.
    pub snapshot: Option<String>,
    /// Erase all user data first.
    pub wipe: bool,
}

/// Whether apps inside the device are kept away from this computer's loopback.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum Isolation {
    Pending,
    Active,
    DisabledByUser,
    Unavailable(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct Usage {
    /// Percent of one core, so a 4-core device can reach 400.
    pub cpu: f32,
    pub memory_mb: u64,
    pub disk_mb: u64,
}

#[async_trait]
pub trait Backend: Send + Sync {
    fn state(&self, id: &str) -> DeviceState;
    fn isolation(&self, id: &str) -> Isolation;
    async fn start(&self, d: &Device, o: &StartOptions) -> Result<()>;
    /// Returns how the device was stopped.
    async fn stop(&self, id: &str) -> Result<&'static str>;
    async fn wait_booted(&self, id: &str, limit: Duration) -> Result<()>;
    fn serial(&self, id: &str) -> Result<String>;
    async fn control(&self, d: &Device) -> Result<Arc<Control>>;
    fn pid(&self, id: &str) -> Option<u32>;
    /// Restores a snapshot, reconnects ADB and isolates the guest again: its
    /// firewall is part of the snapshot, which may predate it.
    async fn load_snapshot(&self, d: &Device, name: &str) -> Result<()>;
}

#[derive(Default)]
struct Runtime {
    transition: Option<DeviceState>,
    discovery: Option<Discovery>,
    control: Option<Arc<Control>>,
    isolation: Option<Isolation>,
    isolating: Arc<tokio::sync::Mutex<()>>,
    booted: bool,
}

#[derive(Clone)]
pub struct EmulatorBackend {
    paths: Paths,
    sdk: Sdk,
    adb: Adb,
    bus: Bus,
    run: Arc<Mutex<HashMap<String, Runtime>>>,
    launch: Arc<tokio::sync::Mutex<()>>,
}

impl EmulatorBackend {
    pub fn new(paths: Paths, sdk: Sdk, bus: Bus) -> Self {
        let adb = Adb::new(sdk.adb());
        EmulatorBackend { paths, sdk, adb, bus, run: Default::default(), launch: Default::default() }
    }

    fn with<T>(&self, id: &str, f: impl FnOnce(&mut Runtime) -> T) -> T {
        f(self.run.lock().unwrap_or_else(|p| p.into_inner()).entry(id.into()).or_default())
    }

    fn set_state(&self, id: &str, s: DeviceState) {
        self.with(id, |r| {
            if matches!(s, DeviceState::Stopped | DeviceState::Failed { .. }) {
                *r = Runtime::default();
            }
            r.booted = s == DeviceState::Running;
            r.transition = (!matches!(s, DeviceState::Stopped | DeviceState::Running)).then(|| s.clone());
        });
        self.bus.emit(Event::DeviceState { id: id.into(), state: s });
    }

    fn note(&self, id: &str, level: &'static str, message: String) {
        self.bus.emit(Event::DeviceNote { id: id.into(), level, message });
    }

    /// Adopts emulators started by another NEXDROID process (CLI or desktop)
    /// and notices ones that exited. Processes are the source of truth.
    pub async fn refresh(&self, devices: &[Device]) {
        let live = emulator::discover(&self.paths.avd());
        for d in devices {
            let found = live.iter().find(|l| l.avd == avd_name(&d.id)).cloned();
            let (known, busy, booted) =
                self.with(&d.id, |r| (r.discovery.as_ref().map(|x| x.pid), r.transition.is_some(), r.booted));
            match (found, known) {
                (Some(f), None) if !busy => {
                    let serial = format!("emulator-{}", f.console_port);
                    let since = started_at(f.pid);
                    self.with(&d.id, |r| r.discovery = Some(f));
                    let up = tokio::time::timeout(Duration::from_secs(4), self.adb.prop(&serial, "sys.boot_completed")).await;
                    if matches!(up, Ok(Ok(v)) if v == "1") {
                        self.set_state(&d.id, DeviceState::Running);
                        let (me, d) = (self.clone(), d.clone());
                        tokio::spawn(async move { me.isolate(&d, &serial).await });
                    } else {
                        self.set_state(&d.id, DeviceState::Booting { since });
                    }
                    self.clone().watch(d.clone(), Instant::now());
                }
                (None, Some(_)) if booted => self.set_state(&d.id, DeviceState::Stopped),
                _ => {}
            }
        }
    }

    fn free_ports(&self) -> Result<(u16, u16)> {
        let free = |p| TcpListener::bind(("127.0.0.1", p)).is_ok();
        // ADB discovers emulators only on even console ports 5554–5584.
        let console = (5554..=5584)
            .step_by(2)
            .find(|p| free(*p) && free(p + 1))
            .ok_or_else(|| Error::Conflict("All 16 emulator ports are in use; stop another device first".into()))?;
        let grpc = (0..200).map(|i| 8554 + i).find(|p| free(*p)).ok_or_else(|| Error::Conflict("No free control port".into()))?;
        Ok((console, grpc))
    }

    fn admission(&self, d: &Device, o: &StartOptions, others_mb: u64) -> Result<()> {
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        let (total, avail) = (sys.total_memory() >> 20, sys.available_memory() >> 20);
        let need = d.spec.ram_mb as u64 + 700; // measured emulator overhead, see docs/PERFORMANCE.md
        if !o.ignore_resources && need > avail {
            return Err(Error::Host {
                message: format!("\"{}\" needs about {need} MB of memory but only {avail} MB is available", d.spec.name),
                hint: "Close applications, stop another device, or lower this device's memory. You can also start it anyway.".into(),
            });
        }
        if others_mb + need > total * 3 / 4 {
            self.note(&d.id, "warn", format!("Running devices will use up to {} MB of {total} MB; the computer may slow down", others_mb + need));
        }
        if std::thread::available_parallelism().is_ok_and(|n| d.spec.cores as usize > n.get()) {
            self.note(&d.id, "warn", "This device has more CPU cores than the computer".into());
        }
        Ok(())
    }

    fn log_path(&self, id: &str) -> PathBuf {
        self.paths.emulator_log(id)
    }

    /// The emulator's own words about why it stopped.
    fn failure(&self, id: &str) -> String {
        let log = std::fs::read(self.log_path(id)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let bad: Vec<_> = log
            .lines()
            .filter(|l| ["ERROR", "FATAL", "PANIC"].iter().any(|k| l.starts_with(k)))
            .map(|l| l.split_once('|').map_or(l, |x| x.1).trim())
            .collect();
        if bad.is_empty() {
            format!("The emulator exited unexpectedly. Last output: {}", log.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("none"))
        } else {
            bad[bad.len().saturating_sub(3)..].join(" ")
        }
    }

    fn alive(&self, id: &str) -> bool {
        let pid = self.with(id, |r| r.discovery.as_ref().map(|d| d.pid));
        pid.is_some_and(pid_alive)
    }

    /// Follows a launched emulator until Android has booted, then until it exits.
    fn watch(self, d: Device, started: Instant) {
        tokio::spawn(async move {
            let id = d.id.clone();
            let mut isolated = false;
            let mut retry_at = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(1000)).await;
                if !self.alive(&id) {
                    let stopping = self.with(&id, |r| matches!(r.transition, Some(DeviceState::Stopping)));
                    let booted = self.with(&id, |r| r.booted);
                    // After boot, an exit may simply be the user powering off Android.
                    let s = if stopping || booted { DeviceState::Stopped } else { DeviceState::Failed { reason: self.failure(&id) } };
                    return self.set_state(&id, s);
                }
                if self.with(&id, |r| matches!(r.transition, Some(DeviceState::Stopping))) {
                    continue;
                }
                if self.with(&id, |r| r.booted) {
                    // A slow host can be too busy at first; keep trying until the rules hold.
                    if Instant::now() >= retry_at
                        && self.with(&id, |r| matches!(r.isolation, Some(Isolation::Unavailable(_))))
                        && let Ok(serial) = self.serial(&id)
                    {
                        if self.isolate(&d, &serial).await {
                            self.note(&id, "info", "Host isolation is now active".into());
                        }
                        retry_at = Instant::now() + Duration::from_secs(20);
                    }
                    continue;
                }
                let Ok(serial) = self.serial(&id) else { continue };
                if !isolated && self.adb.prop(&serial, "ro.build.version.sdk").await.is_ok_and(|v| !v.is_empty()) {
                    // As early as possible, so apps started during boot are covered.
                    isolated = self.isolate(&d, &serial).await;
                }
                if self.adb.prop(&serial, "sys.boot_completed").await.is_ok_and(|v| v == "1") {
                    self.isolate(&d, &serial).await;
                    if self.with(&id, |r| matches!(r.transition, Some(DeviceState::Stopping))) {
                        continue;
                    }
                    self.set_state(&id, DeviceState::Running);
                    self.note(&id, "info", format!("Android was ready after {} s", started.elapsed().as_secs()));
                }
            }
        });
    }

    async fn isolate(&self, d: &Device, serial: &str) -> bool {
        let one = self.with(&d.id, |r| r.isolating.clone());
        let _alone = one.lock().await;
        let s = self.apply_isolation(d, serial).await;
        self.record_isolation(d, s)
    }

    async fn apply_isolation(&self, d: &Device, serial: &str) -> Isolation {
        if d.spec.allow_host_access {
            Isolation::DisabledByUser
        } else {
            match self.adb.shell_line(serial, FIREWALL, 90).await {
                Ok(o) if o.stdout.contains("nexdroid-isolated") => Isolation::Active,
                Ok(o) => Isolation::Unavailable(
                    if o.stderr.trim().is_empty() { "The guest firewall rules did not take effect".into() } else { o.stderr.trim().chars().take(300).collect() },
                ),
                Err(e) => Isolation::Unavailable(e.to_string()),
            }
        }
    }

    fn record_isolation(&self, d: &Device, s: Isolation) -> bool {
        if let Isolation::Unavailable(r) = &s
            && self.with(&d.id, |x| x.isolation != Some(s.clone()))
        {
            self.note(&d.id, "warn", format!("Host isolation is not active: {r}"));
        }
        let ok = !matches!(s, Isolation::Unavailable(_));
        self.with(&d.id, |r| r.isolation = Some(s));
        ok
    }
}

/// Without this, any app in a device can reach the computer's loopback through
/// 10.0.2.2, including the ADB server that controls every device. All non-root
/// traffic to the virtual gateway is refused except DNS and DHCP; loopback ADB
/// is refused too, as it would give apps shell privileges.
/// Existing rules are left alone, and new ones are swapped in atomically, so
/// there is never a moment without protection. Success is reported only after
/// reading the rules back from the kernel.
const FIREWALL: &str = r#"
active() {
  s=$(su 0 $1-save -t filter 2>/dev/null)
  case "$s" in *"-A OUTPUT -j nexdroid"*) ;; *) return 1;; esac
  case "$s" in *"-A nexdroid -d $2 -m owner ! --uid-owner 0 -j REJECT"*) return 0;; esac
  return 1
}
secure() {
  active $1 $2 && return 0
  echo "*filter
:nexdroid - [0:0]
-A nexdroid -p udp -d $3 --dport 53 -j RETURN
-A nexdroid -p tcp -d $3 --dport 53 -j RETURN
-A nexdroid -p udp --dport 67 -j RETURN
-A nexdroid -o lo -p tcp --dport 5555 -m owner ! --uid-owner 0 -j REJECT
-A nexdroid -o lo -j RETURN
-A nexdroid -d $2 -m owner ! --uid-owner 0 -j REJECT
COMMIT" | su 0 $1-restore --noflush || return 1
  su 0 $1 -w -C OUTPUT -j nexdroid 2>/dev/null || su 0 $1 -w -I OUTPUT -j nexdroid || return 1
  active $1 $2
}
# Android itself takes the xtables lock at times, and old versions cannot wait for it.
for i in 1 2 3 4 5 6; do
  if secure iptables 10.0.2.0/24 10.0.2.3 && secure ip6tables fec0::/64 fec0::3; then echo nexdroid-isolated; break; fi
  sleep 1
done
"#;

pub(crate) fn pid_alive(pid: u32) -> bool {
    let p = sysinfo::Pid::from_u32(pid);
    let mut s = sysinfo::System::new();
    s.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[p]), true);
    s.process(p).is_some_and(|p| p.status() != sysinfo::ProcessStatus::Zombie)
}

#[async_trait]
impl Backend for EmulatorBackend {
    fn state(&self, id: &str) -> DeviceState {
        self.with(id, |r| match (&r.transition, &r.discovery) {
            (Some(s), _) => s.clone(),
            (None, Some(_)) => DeviceState::Running,
            _ => DeviceState::Stopped,
        })
    }

    fn isolation(&self, id: &str) -> Isolation {
        self.with(id, |r| r.isolation.clone().unwrap_or(Isolation::Pending))
    }

    async fn start(&self, d: &Device, o: &StartOptions) -> Result<()> {
        // Ports are only taken once the emulator listens, so launches must not
        // overlap: neither here nor in another NEXDROID process (CLI, desktop).
        let _launch = self.launch.lock().await;
        let file = std::fs::File::create(self.paths.root.join("launch.lock"))?;
        let _across_processes = tokio::task::spawn_blocking(move || file.lock().map(|_| file))
            .await
            .map_err(|e| Error::invalid(e.to_string()))??;
        if !matches!(self.state(&d.id), DeviceState::Stopped | DeviceState::Failed { .. }) {
            return Err(Error::Conflict(format!("\"{}\" is already running", d.spec.name)));
        }
        d.spec.validate()?;
        let exe = self.sdk.emulator();
        if !exe.exists() || !self.sdk.adb().exists() {
            return Err(Error::Host {
                message: "The Android Emulator and platform tools are not installed".into(),
                hint: "Install them from Settings → Android components.".into(),
            });
        }
        if !self.sdk.is_installed(&d.spec.image) {
            return Err(Error::NotFound(format!("System image {} is not installed", d.spec.image)));
        }
        let (_, _, abi) = d.spec.image_parts()?;
        if abi != host::native_abi() {
            return Err(Error::Host {
                message: format!("This image is for {abi}; this computer runs {} images", host::native_abi()),
                hint: "Edit the device and choose a matching system image.".into(),
            });
        }
        if let Some(s) = &o.snapshot {
            emulator::check_snapshot_name(s)?;
        }
        let e2 = exe.clone();
        let accel = tokio::task::spawn_blocking(move || host::acceleration(Some(&e2))).await.map_err(|e| Error::invalid(e.to_string()))?;
        if !accel.available && !o.allow_software_cpu {
            return Err(Error::Host {
                message: format!("Hardware virtualization is unavailable: {}", accel.detail),
                hint: format!("{} You can also start with slow software emulation.", accel.fix.unwrap_or_default()),
            });
        }
        let others: u64 = emulator::discover(&self.paths.avd()).iter().map(|x| process_memory_mb(x.pid)).sum();
        self.admission(d, o, others)?;
        d.write_avd(&self.paths)?;
        let (console, grpc) = self.free_ports()?;

        // The emulator does not start on Windows without this folder, which only
        // other Android tools create. ADB keeps its key there too.
        if let Some(home) = dirs::home_dir() {
            std::fs::create_dir_all(home.join(".android"))?;
        }

        // The ADB server outlives devices. Started by the emulator, it would inherit
        // the emulator's open files, and Windows could then not delete the device.
        let mut adb = tokio::process::Command::from(host::quiet(self.sdk.adb()));
        adb.arg("start-server").current_dir(&self.paths.root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        match tokio::time::timeout(Duration::from_secs(20), adb.status()).await {
            Ok(Ok(s)) if s.success() => {}
            other => tracing::warn!("adb start-server: {other:?}"), // the emulator tries again itself
        }

        let log = std::fs::File::create(self.log_path(&d.id))?;
        let mut c = host::quiet(&exe);
        c.arg(format!("@{}", avd_name(&d.id)))
            // The guest's own framebuffer is shown in NEXDROID's window.
            .args(["-no-window", "-no-metrics", "-no-boot-anim"])
            .args(["-ports", &format!("{console},{}", console + 1)])
            .args(["-grpc", &grpc.to_string(), "-grpc-use-token"])
            .args(["-gpu", d.spec.gpu_arg()])
            .args(["-memory", &d.spec.ram_mb.to_string(), "-cores", &d.spec.cores.to_string()])
            // Not the device's own folder, which a leftover helper would keep in use.
            .current_dir(self.paths.avd())
            .env("ANDROID_SDK_ROOT", &self.sdk.root)
            .env("ANDROID_HOME", &self.sdk.root)
            .env("ANDROID_AVD_HOME", self.paths.avd())
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        match &o.snapshot {
            Some(s) => c.args(["-snapshot", s, "-force-snapshot-load", "-no-snapshot-save"]),
            None => c.arg("-no-snapshot"),
        };
        if !d.spec.audio && !d.spec.microphone {
            c.arg("-no-audio");
        }
        if o.wipe {
            c.arg("-wipe-data");
        }
        if !accel.available {
            c.args(["-accel", "off"]).env("ANDROID_I_WANT_MY_TCG", "yes");
            self.note(&d.id, "warn", "Running without hardware virtualization; expect Android to be very slow".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0); // Ctrl+C in a terminal must not kill devices
        }
        self.set_state(&d.id, DeviceState::Starting);
        let mut child = match c.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.set_state(&d.id, DeviceState::Failed { reason: e.to_string() });
                return Err(e.into());
            }
        };
        let started = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if let Some(f) = emulator::discover(&self.paths.avd()).into_iter().find(|x| x.avd == avd_name(&d.id)) {
                self.with(&d.id, |r| r.discovery = Some(f));
                break;
            }
            let exited = child.try_wait()?.is_some_and(|s| !s.success());
            if exited || started.elapsed() > Duration::from_secs(90) {
                let _ = child.kill();
                let _ = child.wait();
                with_launched(&avd_name(&d.id), |p| _ = p.kill()); // on Windows the launcher has a child of its own
                let reason = self.failure(&d.id);
                self.set_state(&d.id, DeviceState::Failed { reason: reason.clone() });
                return Err(Error::Command { command: "Android Emulator".into(), detail: reason });
            }
        }
        std::thread::spawn(move || child.wait()); // reap
        self.set_state(&d.id, DeviceState::Booting { since: chrono::Utc::now().timestamp() });
        self.clone().watch(d.clone(), started);
        Ok(())
    }

    async fn stop(&self, id: &str) -> Result<&'static str> {
        let Some(pid) = self.with(id, |r| r.discovery.as_ref().map(|d| d.pid)) else {
            return Err(Error::NotRunning("The device is not running".into()));
        };
        let serial = self.serial(id)?;
        let booted = self.with(id, |r| r.booted);
        self.set_state(id, DeviceState::Stopping);
        let gone = |secs: u64| async move {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(secs) {
                // On Windows a launcher outlives the emulator and holds the device's folder.
                if !pid_alive(pid) && !with_launched(&avd_name(id), |_| ()) {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            false
        };
        // 1. Android's own shutdown, which stops apps and unmounts storage.
        if booted {
            let _ = self.adb.raw(&serial, &["shell", "sync; reboot -p"], 30).await;
            if gone(60).await {
                self.set_state(id, DeviceState::Stopped);
                return Ok("Android shut down cleanly");
            }
        }
        // 2. Ask the emulator to exit.
        let _ = self.adb.console(&serial, &["kill"]).await;
        if gone(30).await {
            self.set_state(id, DeviceState::Stopped);
            return Ok("Virtual power was cut");
        }
        // 3. Last resort. The pid was checked to be our emulator at discovery.
        let mut s = sysinfo::System::new();
        let p = sysinfo::Pid::from_u32(pid);
        s.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[p]), true);
        if let Some(p) = s.process(p) {
            p.kill();
        }
        if gone(10).await {
            self.set_state(id, DeviceState::Stopped);
            return Ok("The emulator did not respond and was terminated");
        }
        self.set_state(id, DeviceState::Failed { reason: "The emulator process could not be stopped".into() });
        Err(Error::Timeout { what: "the emulator to exit".into(), seconds: 100 })
    }

    async fn load_snapshot(&self, d: &Device, name: &str) -> Result<()> {
        let serial = self.serial(&d.id)?;
        let control = self.control(d).await?;
        let one = self.with(&d.id, |r| r.isolating.clone());
        let _alone = one.lock().await;
        control.load_snapshot(name).await?;
        self.with(&d.id, |r| r.isolation = Some(Isolation::Pending));
        let t = Instant::now();
        let (mut kick_at, mut pause) = (t, Duration::from_millis(2500));
        let mut again = false;
        loop {
            if Instant::now() >= kick_at {
                if t.elapsed() > Duration::from_secs(30) && !again {
                    again = true;
                    tracing::warn!("ADB did not return after the snapshot; restoring it once more");
                    control.load_snapshot(name).await?;
                }
                // The guest's side of the ADB connection is from the past, so a new one
                // is needed. Its greeting is lost if the guest has not noticed yet; the
                // device then stays "offline" until the next attempt (1 in 5 restores).
                let _ = self.adb.raw(&serial, &["reconnect"], 10).await;
                tokio::time::sleep(Duration::from_millis(1000)).await;
                kick_at = Instant::now() + pause;
                pause = (pause * 3 / 2).min(Duration::from_secs(10)); // slow guests need longer to answer
            }
            let s = self.apply_isolation(d, &serial).await;
            if !matches!(s, Isolation::Unavailable(_)) || t.elapsed() > Duration::from_secs(60) {
                self.record_isolation(d, s);
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        if self.adb.prop(&serial, "ro.build.version.sdk").await.is_ok_and(|v| !v.is_empty()) {
            Ok(())
        } else {
            let state = match self.adb.raw(&serial, &["get-state"], 10).await {
                Ok(o) => format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().to_string(),
                Err(e) => e.to_string(),
            };
            Err(Error::Timeout { what: format!("ADB to reconnect (its state: {state})"), seconds: t.elapsed().as_secs() })
        }
    }

    async fn wait_booted(&self, id: &str, limit: Duration) -> Result<()> {
        let t = Instant::now();
        while t.elapsed() < limit {
            match self.state(id) {
                DeviceState::Running => return Ok(()),
                DeviceState::Failed { reason } => return Err(Error::Command { command: "Android Emulator".into(), detail: reason }),
                DeviceState::Stopped => return Err(Error::NotRunning("The device stopped before Android finished booting".into())),
                _ => tokio::time::sleep(Duration::from_millis(300)).await,
            }
        }
        Err(Error::Timeout { what: "Android to boot".into(), seconds: limit.as_secs() })
    }

    fn serial(&self, id: &str) -> Result<String> {
        self.with(id, |r| r.discovery.as_ref().map(|d| format!("emulator-{}", d.console_port)))
            .ok_or_else(|| Error::NotRunning("The device is not running".into()))
    }

    async fn control(&self, d: &Device) -> Result<Arc<Control>> {
        let (disc, have) = self.with(&d.id, |r| (r.discovery.clone(), r.control.clone()));
        if let Some(c) = have {
            return Ok(c);
        }
        let disc = disc.ok_or_else(|| Error::NotRunning("The device is not running".into()))?;
        let c = Arc::new(Control::connect(&disc, (d.spec.width, d.spec.height)).await?);
        // Two callers may race; both must end up with the same connection.
        Ok(self.with(&d.id, |r| r.control.get_or_insert(c).clone()))
    }

    fn pid(&self, id: &str) -> Option<u32> {
        self.with(id, |r| r.discovery.as_ref().map(|d| d.pid))
    }
}

fn started_at(pid: u32) -> i64 {
    let p = sysinfo::Pid::from_u32(pid);
    let mut s = sysinfo::System::new();
    s.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[p]), true);
    s.process(p).map_or_else(|| chrono::Utc::now().timestamp(), |p| p.start_time() as i64)
}

/// Visits every process started for this device; tells whether there was one.
fn with_launched(avd: &str, act: impl Fn(&sysinfo::Process)) -> bool {
    let mut s = sysinfo::System::new();
    s.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always),
    );
    let arg = format!("@{avd}");
    let mut any = false;
    for p in s.processes().values().filter(|p| p.cmd().iter().any(|a| a.to_string_lossy() == arg)) {
        // An exited process that its parent has not collected yet holds nothing.
        if p.status() != sysinfo::ProcessStatus::Zombie {
            act(p);
            any = true;
        }
    }
    any
}

fn process_memory_mb(pid: u32) -> u64 {
    let p = sysinfo::Pid::from_u32(pid);
    let mut s = sysinfo::System::new();
    s.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[p]), true);
    s.process(p).map_or(0, |p| p.memory() >> 20)
}
