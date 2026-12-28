//! Client for the Android Emulator's authenticated gRPC control channel, and
//! discovery of running emulator processes.
use crate::error::{Error, Result};
use futures_util::StreamExt;
use pb::{
    emulator_controller_client::EmulatorControllerClient, snapshot_service_client::SnapshotServiceClient};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{mpsc, watch};
use tonic::{
    metadata::AsciiMetadataValue,
    service::{Interceptor, interceptor::InterceptedService},
    transport::{Channel, Endpoint},
};

/// Generated code; the nesting mirrors the protobuf packages.
#[allow(clippy::all, non_camel_case_types, dead_code)]
mod proto {
    pub mod android {
        pub mod emulation {
            pub mod control {
                tonic::include_proto!("android.emulation.control");
            }
        }
    }
    pub mod emulator_snapshot {
        tonic::include_proto!("emulator_snapshot");
    }
}
use proto::android::emulation::control as pb;

/// What a running emulator publishes about itself, readable only by its user.
#[derive(Debug, Clone)]
pub struct Discovery {
    pub pid: u32,
    pub avd: String,
    pub avd_dir: PathBuf,
    pub console_port: u16,
    pub grpc_port: u16,
    token: String,
}

fn discovery_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        v.extend(dirs::data_local_dir().map(|d| d.join("Temp")));
    } else if cfg!(target_os = "macos") {
        v.extend(dirs::home_dir().map(|d| d.join("Library/Caches/TemporaryItems")));
    } else {
        v.extend(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from));
        v.push(PathBuf::from(format!("/run/user/{}", uid())));
    }
    v.extend(std::env::var_os("ANDROID_EMULATOR_HOME").map(PathBuf::from));
    v.extend(dirs::home_dir().map(|d| d.join(".android")));
    v.into_iter().map(|d| d.join("avd").join("running")).collect()
}

#[cfg(target_os = "linux")]
fn uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0)
}
#[cfg(not(target_os = "linux"))]
fn uid() -> u32 {
    0
}

/// Live emulators owned by this user whose AVD directory is below `avd_root`.
pub fn discover(avd_root: &Path) -> Vec<Discovery> {
    let mut found: HashMap<u32, Discovery> = HashMap::new();
    for dir in discovery_dirs() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(pid) = name.strip_prefix("pid_").and_then(|n| n.strip_suffix(".ini")).and_then(|n| n.parse().ok()) else { continue };
            let Some(d) = std::fs::read_to_string(e.path()).ok().and_then(|t| parse_discovery(pid, &t)) else { continue };
            if d.avd_dir.starts_with(avd_root) {
                found.insert(pid, d);
            }
        }
    }
    if found.is_empty() {
        return vec![];
    }
    // Files of killed emulators linger, and a pid can be reused by a stranger.
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    found
        .into_values()
        .filter(|d| {
            sys.process(sysinfo::Pid::from_u32(d.pid)).is_some_and(|p| {
                let n = p.name().to_string_lossy();
                (n.contains("qemu") || n.contains("emulator")) && p.status() != sysinfo::ProcessStatus::Zombie
            })
        })
        .collect()
}

fn parse_discovery(pid: u32, text: &str) -> Option<Discovery> {
    let kv: HashMap<_, _> = text.lines().filter_map(|l| l.split_once('=')).collect();
    Some(Discovery {
        pid,
        avd: kv.get("avd.id").or(kv.get("avd.name"))?.trim().into(),
        avd_dir: PathBuf::from(kv.get("avd.dir")?.trim()),
        console_port: kv.get("port.serial")?.trim().parse().ok()?,
        grpc_port: kv.get("grpc.port")?.trim().parse().ok()?,
        token: kv.get("grpc.token").map(|t| t.trim().to_string()).unwrap_or_default(),
    })
}

#[derive(Clone)]
struct Auth(Option<AsciiMetadataValue>);
impl Interceptor for Auth {
    fn call(&mut self, mut r: tonic::Request<()>) -> std::result::Result<tonic::Request<()>, tonic::Status> {
        if let Some(t) = &self.0 {
            r.metadata_mut().insert("authorization", t.clone());
        }
        Ok(r)
    }
}

/// One frame of the guest's real framebuffer, RGBA.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    /// Quarter turns, 0–3, as `Rotation.SkinRotation`.
    pub rotation: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct TouchPoint {
    pub id: i32,
    /// Position in the displayed (rotated) frame, 0.0–1.0.
    pub x: f64,
    pub y: f64,
    pub down: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Input {
    Touch { points: Vec<TouchPoint> },
    /// W3C key name, as in `KeyboardEvent.key`.
    Key { key: String, down: bool },
    KeyPress { key: String },
    Text { text: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub id: String,
    pub created: Option<i64>,
    pub size: u64,
    pub compatible: bool,
}

pub struct Control {
    ctl: EmulatorControllerClient<InterceptedService<Channel, Auth>>,
    snap: SnapshotServiceClient<InterceptedService<Channel, Auth>>,
    input: mpsc::Sender<pb::InputEvent>,
    frames: watch::Sender<Arc<Frame>>,
    feed: std::sync::Mutex<Option<(u32, u32, tokio::task::JoinHandle<()>)>>,
    natural: (u32, u32),
}

impl Drop for Control {
    fn drop(&mut self) {
        if let Some((_, _, t)) = self.feed.lock().unwrap_or_else(|p| p.into_inner()).take() {
            t.abort();
        }
    }
}

/// Displayed frame coordinates → the panel's natural pixels, which is what the
/// emulator's touch input expects regardless of rotation.
pub fn to_natural(x: f64, y: f64, rotation: u32, (w, h): (u32, u32)) -> (i32, i32) {
    let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    let (u, v) = match rotation {
        1 => (y, 1.0 - x),
        2 => (1.0 - x, 1.0 - y),
        3 => (1.0 - y, x),
        _ => (x, y),
    };
    ((u * (w - 1) as f64).round() as i32, (v * (h - 1) as f64).round() as i32)
}

impl Control {
    pub async fn connect(d: &Discovery, natural: (u32, u32)) -> Result<Self> {
        let ch = Endpoint::from_shared(format!("http://127.0.0.1:{}", d.grpc_port))?
            .connect_timeout(std::time::Duration::from_secs(5))
            .connect()
            .await?;
        let token = (!d.token.is_empty())
            .then(|| AsciiMetadataValue::try_from(format!("Bearer {}", d.token)))
            .transpose()
            .map_err(|_| Error::Rpc("Malformed emulator token".into()))?;
        let auth = Auth(token);
        let ctl = EmulatorControllerClient::with_interceptor(ch.clone(), auth.clone()).max_decoding_message_size(128 << 20);
        let snap = SnapshotServiceClient::with_interceptor(ch, auth).max_decoding_message_size(16 << 20);
        // One ordered stream: separate calls could reorder down/move/up.
        let (input, rx) = mpsc::channel(512);
        let mut c = ctl.clone();
        tokio::spawn(async move {
            let s = futures_util::stream::unfold(rx, |mut rx: mpsc::Receiver<_>| async { rx.recv().await.map(|e| (e, rx)) });
            if let Err(e) = c.stream_input_event(s).await {
                tracing::debug!("input stream ended: {e}");
            }
        });
        Ok(Control { ctl, snap, input, frames: watch::Sender::new(Arc::default()), feed: Default::default(), natural })
    }

    pub async fn booted(&self) -> Result<bool> {
        Ok(self.ctl.clone().get_status(()).await?.into_inner().booted)
    }

    pub async fn send(&self, i: Input) -> Result<()> {
        use pb::{input_event::Type, keyboard_event::KeyEventType};
        let key = |key: String, t: KeyEventType| Type::KeyEvent(pb::KeyboardEvent { event_type: t as i32, key, ..Default::default() });
        let ev = match i {
            Input::Touch { points } => {
                let rotation = self.frames.borrow().rotation;
                Type::TouchEvent(pb::TouchEvent {
                    touches: points
                        .into_iter()
                        .take(10)
                        .map(|p| {
                            let (x, y) = to_natural(p.x, p.y, rotation, self.natural);
                            pb::Touch {
                                x,
                                y,
                                identifier: p.id.clamp(0, 9),
                                pressure: if p.down { 512 } else { 0 },
                                touch_major: 8,
                                touch_minor: 8,
                                ..Default::default()
                            }
                        })
                        .collect(),
                    display: 0,
                })
            }
            Input::Key { key: k, down } => key(k, if down { KeyEventType::Keydown } else { KeyEventType::Keyup }),
            Input::KeyPress { key: k } => key(k, KeyEventType::Keypress),
            Input::Text { text } => Type::KeyEvent(pb::KeyboardEvent { text, ..Default::default() }),
        };
        self.input.send(pb::InputEvent { r#type: Some(ev) }).await.map_err(|_| Error::Rpc("The input channel is closed".into()))
    }

    /// Next frame newer than `after`, scaled to fit `w`×`h`. Returns `None` when
    /// nothing changed for a while, so callers can poll without busy-waiting.
    /// A slow viewer skips frames instead of queueing them.
    pub async fn next_frame(&self, after: u64, w: u32, h: u32) -> Result<Option<Arc<Frame>>> {
        self.ensure_feed(w.clamp(16, 4096), h.clamp(16, 4096));
        let mut rx = self.frames.subscribe();
        let wait = rx.wait_for(|f| f.seq != after && f.seq > 0);
        match tokio::time::timeout(std::time::Duration::from_millis(1000), wait).await {
            Ok(Ok(f)) => Ok(Some(f.clone())),
            Ok(Err(_)) => Err(Error::Rpc("The display feed closed".into())),
            Err(_) => Ok(None),
        }
    }

    fn ensure_feed(&self, w: u32, h: u32) {
        let mut feed = self.feed.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((fw, fh, t)) = &*feed {
            if (*fw, *fh) == (w, h) && !t.is_finished() {
                return;
            }
            t.abort();
        }
        let (mut c, tx) = (self.ctl.clone(), self.frames.clone());
        let task = tokio::spawn(async move {
            let f = pb::ImageFormat { format: pb::image_format::ImgFormat::Rgba8888 as i32, width: w, height: h, ..Default::default() };
            let mut s = match c.stream_screenshot(f).await {
                Ok(s) => s.into_inner(),
                Err(e) => return tracing::warn!("display feed: {e}"),
            };
            while let Some(Ok(img)) = s.next().await {
                let Some(fmt) = img.format else { continue };
                // 0×0 means the display is off; it is passed on so that no stale picture stays up.
                if img.image.len() != (fmt.width * fmt.height * 4) as usize {
                    continue;
                }
                tx.send_modify(|cur| {
                    *cur = Arc::new(Frame {
                        seq: cur.seq + 1,
                        width: fmt.width,
                        height: fmt.height,
                        rotation: fmt.rotation.map_or(0, |r| r.rotation as u32),
                        rgba: img.image,
                    })
                });
            }
        });
        *feed = Some((w, h, task));
    }

    // ---- simulated hardware ----

    pub async fn set_gps(&self, latitude: f64, longitude: f64, altitude: f64) -> Result<()> {
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) || !altitude.is_finite() {
            return Err(Error::invalid("Latitude must be −90–90 and longitude −180–180"));
        }
        let s = pb::GpsState { latitude, longitude, altitude, satellites: 8, passive_update: true, ..Default::default() };
        self.ctl.clone().set_gps(s).await?;
        Ok(())
    }

    pub async fn set_battery(&self, level: i32, charging: bool) -> Result<()> {
        use pb::battery_state::*;
        if !(0..=100).contains(&level) {
            return Err(Error::invalid("Battery level must be 0–100"));
        }
        let status = match (charging, level) {
            (true, 100) => BatteryStatus::Full,
            (true, _) => BatteryStatus::Charging,
            _ => BatteryStatus::Discharging,
        };
        let s = pb::BatteryState {
            has_battery: true,
            is_present: true,
            charger: if charging { BatteryCharger::Ac } else { BatteryCharger::None } as i32,
            charge_level: level,
            health: BatteryHealth::Good as i32,
            status: status as i32,
        };
        self.ctl.clone().set_battery(s).await?;
        Ok(())
    }

    pub async fn battery(&self) -> Result<(i32, bool)> {
        let b = self.ctl.clone().get_battery(()).await?.into_inner();
        Ok((b.charge_level, b.charger != 0))
    }

    async fn physical(&self, target: pb::physical_model_value::PhysicalType, data: Vec<f32>) -> Result<()> {
        if data.iter().any(|v| !v.is_finite()) {
            return Err(Error::invalid("Sensor values must be numbers"));
        }
        let v = pb::PhysicalModelValue { target: target as i32, value: Some(pb::ParameterValue { data }), ..Default::default() };
        self.ctl.clone().set_physical_model(v).await?;
        Ok(())
    }

    /// Device orientation in degrees; accelerometer and gyroscope follow it.
    pub async fn set_orientation(&self, x: f32, y: f32, z: f32) -> Result<()> {
        self.physical(pb::physical_model_value::PhysicalType::Rotation, vec![x, y, z]).await
    }

    pub async fn set_environment(&self, sensor: &str, value: f32) -> Result<()> {
        use pb::physical_model_value::PhysicalType as P;
        let p = match sensor {
            "light" => P::Light,
            "proximity" => P::Proximity,
            "temperature" => P::Temperature,
            "pressure" => P::Pressure,
            "humidity" => P::Humidity,
            _ => return Err(Error::Invalid(format!("Unknown sensor \"{sensor}\""))),
        };
        self.physical(p, vec![value]).await
    }

    // ---- snapshots ----

    pub async fn snapshots(&self) -> Result<Vec<Snapshot>> {
        let f = pb::SnapshotFilter { status_filter: pb::snapshot_filter::LoadStatus::All as i32 };
        let l = self.snap.clone().list_snapshots(f).await?.into_inner();
        Ok(l
            .snapshots
            .into_iter()
            .map(|s| Snapshot {
                compatible: s.status != pb::snapshot_details::LoadStatus::Incompatible as i32,
                created: s.details.and_then(|d| d.creation_time),
                id: s.snapshot_id,
                size: s.size,
            })
            .collect())
    }

    async fn snap_result(r: std::result::Result<tonic::Response<pb::SnapshotPackage>, tonic::Status>) -> Result<()> {
        let p = r?.into_inner();
        if p.success { Ok(()) } else { Err(Error::Rpc(String::from_utf8_lossy(&p.err).trim().to_string())) }
    }
    pub async fn save_snapshot(&self, name: &str) -> Result<()> {
        Self::snap_result(self.snap.clone().save_snapshot(package(name)?).await).await
    }
    pub(crate) async fn load_snapshot(&self, name: &str) -> Result<()> {
        Self::snap_result(self.snap.clone().load_snapshot(package(name)?).await).await
    }
    pub async fn delete_snapshot(&self, name: &str) -> Result<()> {
        Self::snap_result(self.snap.clone().delete_snapshot(package(name)?).await).await
    }
}

pub fn check_snapshot_name(n: &str) -> Result<()> {
    let ok = (1..=40).contains(&n.len()) && !n.starts_with(['-', '.']) && n.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    if ok { Ok(()) } else { Err(Error::invalid("Snapshot names use 1–40 letters, digits, dots, dashes or underscores")) }
}

fn package(name: &str) -> Result<pb::SnapshotPackage> {
    check_snapshot_name(name)?;
    Ok(pb::SnapshotPackage { snapshot_id: name.into(), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_discovery_file() {
        let d = parse_discovery(7, "port.serial=5554\nport.adb=5555\navd.name=x\navd.id=nexdroid_a\navd.dir=/r/avd/a.avd\ngrpc.port=8554\ngrpc.token=ab==\n").unwrap();
        assert_eq!((d.avd.as_str(), d.console_port, d.grpc_port, d.token.as_str()), ("nexdroid_a", 5554, 8554, "ab=="));
        assert!(parse_discovery(7, "junk").is_none());
    }

    #[test]
    fn touches_map_to_natural_corners() {
        let n = (101, 201);
        assert_eq!(to_natural(0.0, 0.0, 0, n), (0, 0));
        assert_eq!(to_natural(1.0, 1.0, 0, n), (100, 200));
        assert_eq!(to_natural(1.0, 1.0, 2, n), (0, 0));
        // 90° and 270° are inverses of each other.
        assert_eq!(to_natural(0.0, 0.0, 1, n), (0, 200));
        assert_eq!(to_natural(0.0, 0.0, 3, n), (100, 0));
        assert_eq!(to_natural(9.0, -4.0, 0, n), (100, 0));
    }

    #[test]
    fn snapshot_names_cannot_be_paths() {
        assert!(check_snapshot_name("before-test_1.2").is_ok());
        for n in ["", "../x", "-rf", "a/b", "a b"] {
            assert!(check_snapshot_name(n).is_err());
        }
    }
}
