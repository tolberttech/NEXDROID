//! Thin adapters from the window to `nexdroid-core`. Policy belongs in the core.
use crate::App;
use nexdroid_core::{
    Error, NETWORKS, NetworkProfile, Result, Settings,
    adb::{self, FileEntry, Package, PackageDetails, Process, ShellOutput, quote},
    apk::{self, ApkInfo},
    assistant::{CommandPlanner, GatewayPlanner, Planner, Reply},
    automation::{self, Report, Workflow},
    device::{Device, DeviceSpec, TEMPLATES, Template},
    emulator::{Input, Snapshot},
    engine::{StartOptions, Usage},
    host::HostReport,
    sdk::{Catalog, ImageInfo},
    store::AuditEntry,
};
use serde::Serialize;
use serde_json::Value;
use std::{collections::HashMap, path::PathBuf};
use tauri::{State, ipc::Response};
use tauri_plugin_opener::OpenerExt;

type S<'a> = State<'a, App>;

// ---- host and components ----

#[tauri::command]
async fn host_report(s: S<'_>) -> Result<HostReport> {
    Ok(s.nx.host().await)
}
#[tauri::command]
fn templates() -> Vec<Template> {
    TEMPLATES.to_vec()
}
#[tauri::command]
fn networks() -> Vec<NetworkProfile> {
    NETWORKS.to_vec()
}
#[tauri::command]
fn images(s: S<'_>) -> Vec<(String, ImageInfo)> {
    s.nx.sdk.installed_images()
}
#[derive(Serialize)]
struct Setup {
    emulator: bool,
    platform_tools: bool,
    images: usize,
    sdk: PathBuf,
}
#[tauri::command]
fn setup_status(s: S<'_>) -> Setup {
    let k = &s.nx.sdk;
    Setup { emulator: k.is_installed("emulator"), platform_tools: k.is_installed("platform-tools"), images: k.installed_images().len(), sdk: k.root.clone() }
}
#[tauri::command]
async fn catalog(s: S<'_>) -> Result<Catalog> {
    s.nx.sdk.catalog().await
}
#[tauri::command]
async fn accept_license(s: S<'_>, id: String) -> Result<()> {
    s.nx.audited("user", "accept_license", &id, s.nx.sdk.accept_license(&id).await)
}
#[tauri::command]
async fn install_component(s: S<'_>, path: String) -> Result<()> {
    s.nx.audited("user", "install_component", &path, s.nx.sdk.install(&path).await)
}
#[tauri::command]
fn remove_image(s: S<'_>, path: String) -> Result<()> {
    s.nx.audited("user", "remove_image", &path, s.nx.sdk.uninstall(&path))
}

// ---- devices ----

#[tauri::command]
async fn devices(s: S<'_>) -> Result<Vec<nexdroid_core::DeviceView>> {
    s.nx.devices().await
}
#[tauri::command]
fn create_device(s: S<'_>, spec: DeviceSpec) -> Result<Device> {
    s.nx.create(spec)
}
#[tauri::command]
fn update_device(s: S<'_>, id: String, spec: DeviceSpec) -> Result<Device> {
    s.nx.update(&id, spec)
}
#[tauri::command]
fn delete_device(s: S<'_>, id: String) -> Result<()> {
    s.nx.audited("user", "delete_device", &id, s.nx.delete(&id))
}
#[tauri::command]
async fn clone_device(s: S<'_>, id: String, name: String) -> Result<Device> {
    s.nx.clone_device(&id, &name).await
}
#[tauri::command]
async fn backup_device(s: S<'_>, id: String) -> Result<PathBuf> {
    s.nx.backup(&id).await
}
#[tauri::command]
async fn restore_device(s: S<'_>, file: PathBuf) -> Result<Device> {
    s.nx.audited("user", "restore_backup", &file.display().to_string(), s.nx.restore(&file).await)
}
#[tauri::command]
async fn start_device(s: S<'_>, id: String, options: StartOptions) -> Result<()> {
    let r = s.nx.start(&id, &options).await;
    if options.wipe { s.nx.audited("user", "wipe_device", &id, r) } else { r }
}
#[tauri::command]
async fn stop_device(s: S<'_>, id: String) -> Result<&'static str> {
    s.nx.stop(&id).await
}
#[tauri::command]
async fn restart_device(s: S<'_>, id: String, options: StartOptions) -> Result<()> {
    s.nx.restart(&id, &options).await
}

// ---- display and input ----

/// Header (seq, width, height, rotation as little-endian u32) then RGBA pixels.
/// Empty when the screen has not changed.
#[tauri::command]
async fn frame(s: S<'_>, id: String, after: u32, width: u32, height: u32) -> Result<Response> {
    let c = s.nx.control(&id).await?;
    Ok(Response::new(match c.next_frame(after as u64, width, height).await? {
        None => vec![],
        Some(f) => {
            let mut b = Vec::with_capacity(16 + f.rgba.len());
            for v in [f.seq as u32, f.width, f.height, f.rotation] {
                b.extend(v.to_le_bytes());
            }
            b.extend_from_slice(&f.rgba);
            b
        }
    }))
}
#[tauri::command]
async fn input(s: S<'_>, id: String, event: Input) -> Result<()> {
    s.nx.control(&id).await?.send(event).await
}

// ---- applications ----

#[tauri::command]
async fn inspect_apk(path: PathBuf) -> Result<ApkInfo> {
    tauri::async_runtime::spawn_blocking(move || apk::inspect(&path)).await.map_err(|e| Error::Invalid(e.to_string()))?
}
#[tauri::command]
async fn install_apk(s: S<'_>, id: String, path: PathBuf, grant: bool) -> Result<ApkInfo> {
    s.nx.audited("user", "install_apk", &path.display().to_string(), s.nx.install_apk(&id, &path, grant).await)
}
#[tauri::command]
async fn packages(s: S<'_>, id: String) -> Result<Vec<Package>> {
    s.nx.adb().packages(&s.nx.serial(&id)?).await
}
#[tauri::command]
async fn package_details(s: S<'_>, id: String, package: String) -> Result<PackageDetails> {
    s.nx.adb().package_details(&s.nx.serial(&id)?, &package).await
}
#[tauri::command]
async fn launch_app(s: S<'_>, id: String, package: String) -> Result<String> {
    s.nx.adb().launch(&s.nx.serial(&id)?, &package).await
}
#[tauri::command]
async fn stop_app(s: S<'_>, id: String, package: String) -> Result<()> {
    s.nx.adb().force_stop(&s.nx.serial(&id)?, &package).await
}
#[tauri::command]
async fn uninstall_app(s: S<'_>, id: String, package: String) -> Result<()> {
    let r = s.nx.adb().uninstall(&s.nx.serial(&id)?, &package).await;
    s.nx.audited("user", "uninstall_app", &package, r)
}
#[tauri::command]
async fn clear_app(s: S<'_>, id: String, package: String) -> Result<()> {
    let r = s.nx.adb().clear_data(&s.nx.serial(&id)?, &package).await;
    s.nx.audited("user", "clear_app_data", &package, r)
}
#[tauri::command]
async fn set_permission(s: S<'_>, id: String, package: String, permission: String, grant: bool) -> Result<()> {
    let r = s.nx.adb().set_permission(&s.nx.serial(&id)?, &package, &permission, grant).await;
    s.nx.audited("user", if grant { "grant_permission" } else { "revoke_permission" }, &format!("{package} {permission}"), r)
}
#[tauri::command]
async fn export_apk(s: S<'_>, id: String, package: String, dir: PathBuf) -> Result<Vec<PathBuf>> {
    s.nx.export_apk(&id, &package, &dir).await
}

// ---- files ----

#[tauri::command]
async fn list_dir(s: S<'_>, id: String, path: String) -> Result<Vec<FileEntry>> {
    s.nx.adb().list_dir(&s.nx.serial(&id)?, &path).await
}
#[tauri::command]
async fn push_file(s: S<'_>, id: String, host: PathBuf, guest: String) -> Result<()> {
    let r = s.nx.adb().push(&s.nx.serial(&id)?, &host, &guest).await;
    s.nx.audited("user", "copy_to_device", &format!("{} -> {guest}", host.display()), r)
}
#[tauri::command]
async fn pull_file(s: S<'_>, id: String, guest: String, host: PathBuf) -> Result<()> {
    let r = s.nx.adb().pull(&s.nx.serial(&id)?, &guest, &host).await;
    s.nx.audited("user", "copy_from_device", &format!("{guest} -> {}", host.display()), r)
}
#[tauri::command]
async fn delete_path(s: S<'_>, id: String, path: String) -> Result<()> {
    adb::check_guest_path(&path)?;
    if path.trim_matches('/').is_empty() {
        return Err(Error::Invalid("The root folder cannot be deleted".into()));
    }
    let r = s.nx.adb().shell(&s.nx.serial(&id)?, &["rm", "-r", &path]).await.map(drop);
    s.nx.audited("user", "delete_on_device", &path, r)
}
#[tauri::command]
async fn make_dir(s: S<'_>, id: String, path: String) -> Result<()> {
    adb::check_guest_path(&path)?;
    s.nx.adb().shell(&s.nx.serial(&id)?, &["mkdir", &path]).await.map(drop)
}

// ---- developer tools ----

#[tauri::command]
async fn screenshot(s: S<'_>, id: String) -> Result<PathBuf> {
    s.nx.screenshot(&id).await
}
#[tauri::command]
async fn start_recording(s: S<'_>, id: String) -> Result<()> {
    s.nx.start_recording(&id).await
}
#[tauri::command]
async fn stop_recording(s: S<'_>, id: String) -> Result<PathBuf> {
    s.nx.stop_recording(&id).await
}
/// The user's own terminal input, optionally from a working directory.
#[tauri::command]
async fn shell(s: S<'_>, id: String, line: String, cwd: String) -> Result<ShellOutput> {
    adb::check_guest_path(&cwd)?;
    s.nx.adb().shell_line(&s.nx.serial(&id)?, &format!("cd {} && {line}", quote(&cwd)), 120).await
}
#[tauri::command]
async fn start_log(s: S<'_>, id: String, filter: String) -> Result<()> {
    let t = s.nx.follow_log(&id, &filter)?;
    if let Some(old) = s.logs.lock().await.insert(id, t) {
        old.abort();
    }
    Ok(())
}
#[tauri::command]
async fn stop_log(s: S<'_>, id: String) -> Result<()> {
    if let Some(t) = s.logs.lock().await.remove(&id) {
        t.abort();
    }
    Ok(())
}
#[tauri::command]
async fn processes(s: S<'_>, id: String) -> Result<Vec<Process>> {
    s.nx.adb().processes(&s.nx.serial(&id)?).await
}
#[tauri::command]
async fn crashes(s: S<'_>, id: String) -> Result<String> {
    s.nx.adb().crashes(&s.nx.serial(&id)?).await
}
#[tauri::command]
async fn connections(s: S<'_>, id: String) -> Result<String> {
    // Root shows the owning process; Google-signed images do not offer it.
    let o = s.nx.adb().shell_line(&s.nx.serial(&id)?, "su 0 netstat -tunp 2>/dev/null || netstat -tun", 30).await?;
    Ok(o.stdout)
}

// ---- simulation ----

#[tauri::command]
async fn set_network(s: S<'_>, id: String, profile: String) -> Result<()> {
    s.nx.set_network(&id, &profile).await
}
#[tauri::command]
async fn shape_network(s: S<'_>, id: String, up: u32, down: u32, delay_min: u32, delay_max: u32) -> Result<()> {
    s.nx.shape_network(&id, up, down, delay_min, delay_max).await
}
#[tauri::command]
async fn set_gps(s: S<'_>, id: String, latitude: f64, longitude: f64, altitude: f64) -> Result<()> {
    s.nx.control(&id).await?.set_gps(latitude, longitude, altitude).await
}
#[tauri::command]
async fn set_battery(s: S<'_>, id: String, level: i32, charging: bool) -> Result<()> {
    s.nx.control(&id).await?.set_battery(level, charging).await
}
#[tauri::command]
async fn rotate(s: S<'_>, id: String, turns: u32) -> Result<()> {
    s.nx.rotate(&id, turns).await
}
#[tauri::command]
async fn set_orientation(s: S<'_>, id: String, x: f32, y: f32, z: f32) -> Result<()> {
    s.nx.control(&id).await?.set_orientation(x, y, z).await
}
#[tauri::command]
async fn set_sensor(s: S<'_>, id: String, sensor: String, value: f32) -> Result<()> {
    s.nx.control(&id).await?.set_environment(&sensor, value).await
}
#[tauri::command]
async fn set_display(s: S<'_>, id: String, size: Option<(u32, u32, u32)>) -> Result<()> {
    s.nx.set_display(&id, size).await
}

// ---- snapshots ----

#[tauri::command]
async fn snapshots(s: S<'_>, id: String) -> Result<Vec<Snapshot>> {
    s.nx.snapshots(&id).await
}
#[tauri::command]
async fn save_snapshot(s: S<'_>, id: String, name: String) -> Result<()> {
    s.nx.control(&id).await?.save_snapshot(&name).await
}
#[tauri::command]
async fn wake(s: S<'_>, id: String) -> Result<()> {
    s.nx.adb().wake(&s.nx.serial(&id)?).await
}
#[tauri::command]
async fn load_snapshot(s: S<'_>, id: String, name: String) -> Result<()> {
    let r = s.nx.load_snapshot(&id, &name).await;
    s.nx.audited("user", "restore_snapshot", &format!("{id} {name}"), r)
}
#[tauri::command]
async fn delete_snapshot(s: S<'_>, id: String, name: String) -> Result<()> {
    let r = s.nx.control(&id).await?.delete_snapshot(&name).await;
    s.nx.audited("user", "delete_snapshot", &format!("{id} {name}"), r)
}

// ---- automation ----

#[tauri::command]
fn workflows(s: S<'_>) -> Result<Vec<Workflow>> {
    s.nx.store.list("workflow")
}
#[tauri::command]
fn save_workflow(s: S<'_>, mut workflow: Workflow) -> Result<Workflow> {
    workflow.validate()?;
    if workflow.id.is_empty() {
        workflow.id = nexdroid_core::device::new_id();
    }
    s.nx.store.put("workflow", &workflow.id, &workflow)?;
    Ok(workflow)
}
#[tauri::command]
fn delete_workflow(s: S<'_>, id: String) -> Result<bool> {
    s.nx.store.delete("workflow", &id)
}
#[tauri::command]
async fn run_workflow(s: S<'_>, workflow: Workflow, id: String) -> Result<Report> {
    automation::run(&s.nx, &workflow, &id).await
}
#[tauri::command]
fn reports(s: S<'_>) -> Result<Vec<Report>> {
    s.nx.store.list("report")
}

// ---- key mapping profiles, one per app ----

#[tauri::command]
fn keymap(s: S<'_>, name: String) -> Result<Option<Value>> {
    s.nx.store.get("keymap", &name)
}
#[tauri::command]
fn save_keymap(s: S<'_>, name: String, map: Value) -> Result<()> {
    s.nx.store.put("keymap", &name, &map)
}

// ---- assistant ----

const KEYCHAIN: (&str, &str) = ("dev.nexdroid.desktop", "ai-gateway-token");

fn keychain_error(e: keyring::Error) -> Error {
    Error::Host {
        message: format!("The system keychain is not available: {e}"),
        hint: "On Linux, install and unlock a Secret Service such as GNOME Keyring or KWallet.".into(),
    }
}
fn token() -> Result<Option<String>> {
    match keyring::Entry::new(KEYCHAIN.0, KEYCHAIN.1).and_then(|e| e.get_password()) {
        Ok(t) => Ok(Some(t)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(keychain_error(e)),
    }
}
/// Stores the gateway access token in the OS keychain; it is never sent back
/// to the window.
#[tauri::command]
async fn set_gateway_token(token: String) -> Result<()> {
    let e = keyring::Entry::new(KEYCHAIN.0, KEYCHAIN.1).map_err(keychain_error)?;
    if token.is_empty() {
        return match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error(e)),
        };
    }
    e.set_password(&token).map_err(keychain_error)
}
fn planner(s: &App) -> Result<Box<dyn Planner>> {
    match s.nx.settings()?.gateway_url {
        None => Ok(Box::new(CommandPlanner)),
        Some(url) => {
            let t = token()?.ok_or_else(|| Error::Host { message: "No AI gateway token is stored".into(), hint: "Add it in Settings → AI assistant.".into() })?;
            Ok(Box::new(GatewayPlanner::new(&url, t)?))
        }
    }
}
#[tauri::command]
async fn assistant_send(s: S<'_>, device: Option<String>, text: String) -> Result<Reply> {
    s.assistant.send(&s.nx, &*planner(&s)?, "main", device.as_deref(), &text).await
}
#[tauri::command]
async fn assistant_decide(s: S<'_>, device: Option<String>, call: String, approve: bool) -> Result<Reply> {
    s.assistant.decide(&s.nx, &*planner(&s)?, "main", device.as_deref(), &call, approve).await
}
#[tauri::command]
async fn assistant_reset(s: S<'_>) -> Result<()> {
    s.assistant.reset("main").await;
    Ok(())
}

// ---- application ----

#[derive(Serialize)]
struct UsageReport {
    cpu: f32,
    memory_mb: u64,
    memory_total_mb: u64,
    disk_free_mb: Option<u64>,
    devices: HashMap<String, Usage>,
}
#[tauri::command]
async fn usage(s: S<'_>, ids: Vec<String>) -> Result<UsageReport> {
    let (cpu, memory_mb, memory_total_mb) = s.nx.host_usage();
    let devices = ids.into_iter().filter_map(|i| s.nx.usage(&i).map(|u| (i, u))).collect();
    Ok(UsageReport { cpu, memory_mb, memory_total_mb, disk_free_mb: nexdroid_core::host::disk_free_mb(&s.nx.paths.root), devices })
}
#[tauri::command]
fn audit_log(s: S<'_>, limit: u32) -> Result<Vec<AuditEntry>> {
    s.nx.store.audit_log(limit.min(1000))
}
#[tauri::command]
fn settings(s: S<'_>) -> Result<Settings> {
    s.nx.settings()
}
#[tauri::command]
fn save_settings(s: S<'_>, settings: Settings) -> Result<()> {
    s.nx.save_settings(&settings)
}
/// Opens a file NEXDROID itself produced; nothing outside its folder.
#[tauri::command]
fn open_output(app: tauri::AppHandle, s: S<'_>, path: PathBuf, reveal: bool) -> Result<()> {
    let p = std::fs::canonicalize(&path)?;
    let mine = [s.nx.paths.media(), s.nx.paths.reports(), s.nx.paths.backups()];
    if !mine.iter().any(|d| std::fs::canonicalize(d).is_ok_and(|d| p.starts_with(d))) {
        return Err(Error::Invalid("Only files created by NEXDROID can be opened from here".into()));
    }
    let r = if reveal { app.opener().reveal_item_in_dir(&p) } else { app.opener().open_path(p.to_string_lossy(), None::<&str>) };
    r.map_err(|e| Error::Command { command: "Open".into(), detail: e.to_string() })
}
/// A saved screenshot, for display in the window.
#[tauri::command]
fn media_file(s: S<'_>, path: PathBuf) -> Result<Response> {
    let p = std::fs::canonicalize(&path)?;
    let mine = [s.nx.paths.media(), s.nx.paths.reports()];
    let ok = p.extension().is_some_and(|e| e == "png") && mine.iter().any(|d| std::fs::canonicalize(d).is_ok_and(|d| p.starts_with(d)));
    if ok { Ok(Response::new(std::fs::read(p)?)) } else { Err(Error::Invalid("Not a NEXDROID image".into())) }
}

pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        host_report, templates, networks, images, setup_status, catalog, accept_license, install_component, remove_image,
        devices, create_device, update_device, delete_device, clone_device, backup_device, restore_device,
        start_device, stop_device, restart_device, frame, input, wake,
        inspect_apk, install_apk, packages, package_details, launch_app, stop_app, uninstall_app, clear_app, set_permission, export_apk,
        list_dir, push_file, pull_file, delete_path, make_dir,
        screenshot, start_recording, stop_recording, shell, start_log, stop_log, processes, crashes, connections,
        set_network, shape_network, set_gps, set_battery, rotate, set_orientation, set_sensor, set_display,
        snapshots, save_snapshot, load_snapshot, delete_snapshot,
        workflows, save_workflow, delete_workflow, run_workflow, reports, keymap, save_keymap,
        set_gateway_token, assistant_send, assistant_decide, assistant_reset,
        usage, audit_log, settings, save_settings, open_output, media_file
    ]
}
