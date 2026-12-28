//! Typed ADB operations. Values are always passed as separate arguments and
//! quoted for the guest shell, never interpolated.
use crate::error::{Error, Result};
use regex::Regex;
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::process::{Child, Command};

#[derive(Clone)]
pub struct Adb {
    exe: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShellOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

const LOST: &str = "The connection to the device was interrupted";

impl ShellOutput {
    /// ADB says nothing when the connection drops during a command: it ends
    /// with 255 and no output. Before a command it names the missing device.
    fn connection_lost(&self) -> bool {
        let e = self.stderr.trim();
        self.code == 255 && self.stdout.is_empty() && e.is_empty()
            || self.code != 0 && (e.starts_with("adb: device ") || e.starts_with("error: ") && (e.ends_with("offline") || e.ends_with("closed")))
    }

    /// Why a command failed; never empty.
    pub fn failure(&self) -> String {
        match if self.stderr.trim().is_empty() { self.stdout.trim() } else { self.stderr.trim() } {
            _ if self.connection_lost() => LOST.into(),
            "" => format!("exit code {}", self.code),
            t => t.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Package {
    pub name: String,
    pub path: String,
    pub system: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PackageDetails {
    pub name: String,
    pub version_name: String,
    pub version_code: String,
    pub min_sdk: String,
    pub target_sdk: String,
    pub installed: String,
    pub updated: String,
    pub debuggable: bool,
    pub running: bool,
    pub permissions: Vec<Permission>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Permission {
    pub name: String,
    /// `None` for permissions Android has not reported a grant state for.
    pub granted: Option<bool>,
    pub runtime: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    pub modified: String,
    pub mode: String,
    pub link: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Process {
    pub pid: u32,
    pub user: String,
    pub rss_kb: u64,
    pub name: String,
}

/// Quotes one word for the guest's POSIX shell.
pub fn quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-./:=,@+".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

static PKG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z0-9_]+)*$").unwrap());

pub fn check_package(p: &str) -> Result<()> {
    if p.len() <= 255 && PKG.is_match(p) { Ok(()) } else { Err(Error::Invalid(format!("\"{p}\" is not a package name"))) }
}

pub fn check_guest_path(p: &str) -> Result<()> {
    if p.starts_with('/') && !p.contains('\0') && !p.contains('\n') {
        Ok(())
    } else {
        Err(Error::Invalid(format!("\"{p}\" is not an absolute path on the device")))
    }
}

impl Adb {
    pub fn new(exe: PathBuf) -> Self {
        Adb { exe }
    }

    pub(crate) fn command(&self, serial: &str) -> Result<Command> {
        if !self.exe.exists() {
            return Err(Error::Host {
                message: "Android platform tools (ADB) are not installed".into(),
                hint: "Install \"Android SDK Platform-Tools\" from Settings → Android components.".into(),
            });
        }
        let mut c = Command::from(crate::host::quiet(&self.exe));
        c.args(["-s", serial]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        Ok(c)
    }

    pub async fn raw(&self, serial: &str, args: &[&str], secs: u64) -> Result<std::process::Output> {
        let child = self.command(serial)?.args(args).spawn()?;
        tokio::time::timeout(Duration::from_secs(secs), child.wait_with_output())
            .await
            .map_err(|_| Error::Timeout { what: format!("adb {}", args.first().unwrap_or(&"")), seconds: secs })?
            .map_err(Into::into)
    }

    pub async fn run(&self, serial: &str, args: &[&str], secs: u64) -> Result<String> {
        let o = self.raw(serial, args, secs).await?;
        let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if o.status.success() {
            Ok(out.into_owned())
        } else {
            let detail = if err.trim().is_empty() { out } else { err };
            Err(Error::Command { command: format!("adb {}", args.first().unwrap_or(&"")), detail: detail.trim().into() })
        }
    }

    /// Runs a command whose words are each quoted for the guest shell.
    pub async fn shell(&self, serial: &str, words: &[&str]) -> Result<String> {
        let line = words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ");
        let o = self.shell_line(serial, &line, 60).await?;
        if o.code == 0 {
            Ok(o.stdout)
        } else {
            Err(Error::Command { command: words.first().copied().unwrap_or("shell").into(), detail: o.failure() })
        }
    }

    /// Runs a shell line that only reads, and asks again if the connection drops.
    /// Never for commands that change something: they may already have run.
    pub async fn query(&self, serial: &str, line: &str, secs: u64) -> Result<ShellOutput> {
        for _ in 0..3 {
            let o = self.shell_line(serial, line, secs).await?;
            if !o.connection_lost() {
                return Ok(o);
            }
            tracing::warn!("ADB connection to {serial} dropped; asking again");
            let _ = self.raw(serial, &["wait-for-device"], 20).await;
        }
        let o = self.shell_line(serial, line, secs).await?;
        if o.connection_lost() { Err(Error::NotRunning(LOST.into())) } else { Ok(o) }
    }

    /// Runs a raw shell line. Only for the user's own terminal input and for
    /// constant scripts in this crate.
    pub async fn shell_line(&self, serial: &str, line: &str, secs: u64) -> Result<ShellOutput> {
        let o = self.raw(serial, &["shell", line], secs).await?;
        Ok(ShellOutput {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
            stderr: String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n"),
        })
    }

    pub async fn prop(&self, serial: &str, name: &str) -> Result<String> {
        self.raw(serial, &["shell", "getprop", name], 10).await.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    /// Emulator console command, e.g. `network delay gprs`.
    pub async fn console(&self, serial: &str, args: &[&str]) -> Result<String> {
        let mut a = vec!["emu"];
        a.extend(args);
        let out = self.run(serial, &a, 30).await?;
        match out.lines().find(|l| l.starts_with("KO")) {
            Some(l) => Err(Error::Command { command: args.join(" "), detail: l.trim_start_matches("KO:").trim().into() }),
            None => Ok(out),
        }
    }

    // ---- applications ----

    pub async fn install(&self, serial: &str, apk: &Path, grant: bool) -> Result<()> {
        let p = apk.to_str().ok_or_else(|| Error::invalid("APK path is not valid Unicode"))?;
        let mut a = vec!["install", "-r"];
        if grant {
            a.push("-g");
        }
        a.push(p);
        let o = self.raw(serial, &a, 900).await?;
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        // Old platform versions exit 0 on failure, so the text decides.
        if o.status.success() && text.lines().any(|l| l.trim() == "Success") {
            return Ok(());
        }
        Err(Error::Guest(explain_install_failure(&text)))
    }

    pub async fn uninstall(&self, serial: &str, pkg: &str) -> Result<()> {
        check_package(pkg)?;
        let out = self.run(serial, &["uninstall", pkg], 120).await?;
        if out.contains("Success") { Ok(()) } else { Err(Error::Guest(out.trim().into())) }
    }

    pub async fn packages(&self, serial: &str) -> Result<Vec<Package>> {
        let (third, all) = tokio::try_join!(
            self.shell(serial, &["pm", "list", "packages", "-3"]),
            self.shell(serial, &["pm", "list", "packages", "-f"]),
        )?;
        let third: std::collections::HashSet<_> = third.lines().filter_map(|l| l.strip_prefix("package:")).collect();
        let mut v: Vec<_> = all
            .lines()
            .filter_map(|l| l.strip_prefix("package:")?.rsplit_once('='))
            .map(|(path, name)| Package { name: name.into(), path: path.into(), system: !third.contains(name) })
            .collect();
        v.sort_by(|a, b| (a.system, &a.name).cmp(&(b.system, &b.name)));
        Ok(v)
    }

    pub async fn package_details(&self, serial: &str, pkg: &str) -> Result<PackageDetails> {
        check_package(pkg)?;
        let dump = self.shell(serial, &["dumpsys", "package", pkg]).await?;
        let mut d = parse_package(pkg, &dump).ok_or_else(|| Error::NotFound(format!("{pkg} is not installed")))?;
        if d.permissions.iter().any(|p| p.granted.is_none()) {
            // Older Android versions omit runtime permissions nobody has granted yet.
            let dangerous = self.shell(serial, &["pm", "list", "permissions", "-g", "-d"]).await?;
            for p in d.permissions.iter_mut().filter(|p| p.granted.is_none()) {
                if dangerous.lines().any(|l| l.trim().strip_prefix("permission:") == Some(&p.name)) {
                    (p.runtime, p.granted) = (true, Some(false));
                }
            }
        }
        d.running = self.pid_of(serial, pkg).await?.is_some();
        Ok(d)
    }

    pub async fn pid_of(&self, serial: &str, pkg: &str) -> Result<Option<u32>> {
        check_package(pkg)?;
        let o = self.shell_line(serial, &format!("pidof {pkg}"), 20).await?;
        Ok(o.stdout.split_whitespace().next().and_then(|p| p.parse().ok()))
    }

    /// Starts the launcher activity and confirms that the process exists.
    /// Turns the screen on and leaves the lock screen, if there is no PIN.
    pub async fn wake(&self, serial: &str) -> Result<()> {
        self.shell_line(serial, "input keyevent 224; wm dismiss-keyguard", 60).await.map(|_| ())
    }

    pub async fn wake_if_asleep(&self, serial: &str) -> Result<()> {
        self.shell_line(serial, "dumpsys power | grep -q mWakefulness=Awake || { input keyevent 224; wm dismiss-keyguard; }", 60).await.map(|_| ())
    }

    pub async fn launch(&self, serial: &str, pkg: &str) -> Result<String> {
        check_package(pkg)?;
        if !self.query(serial, &format!("pm path {pkg}"), 60).await?.stdout.contains("package:") {
            return Err(Error::NotFound(format!("{pkg} is not installed")));
        }
        // Just after booting, Android hides apps until it has unlocked their storage.
        let begun = Instant::now();
        let mut unlocked: Option<Instant> = None;
        let activity = loop {
            let r = self
                .query(serial, &format!("cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.LAUNCHER {pkg}"), 60)
                .await?;
            if let Some(a) = r.stdout.lines().map(str::trim).rfind(|l| l.starts_with(&format!("{pkg}/"))) {
                break a.to_string();
            }
            if unlocked.is_none() && self.prop(serial, "sys.user.0.ce_available").await.is_ok_and(|v| v == "true") {
                unlocked = Some(Instant::now());
            }
            // The list of apps follows a moment after the unlock, later on a busy computer.
            match unlocked {
                Some(t) if t.elapsed() > Duration::from_secs(15) => {
                    return Err(Error::Guest(format!("{pkg} has no screen to open")));
                }
                None if begun.elapsed() > Duration::from_secs(60) => {
                    return Err(Error::Guest("The device is still locked".into()));
                }
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        };
        // With the screen off, `am start -W` waits for a first frame that never
        // comes. The screen may also time out during a slow launch.
        self.wake(serial).await?;
        let quoted = quote(&activity);
        let args = ["shell", "am", "start", "-W", "-n", &quoted];
        let mut start = std::pin::pin!(self.raw(serial, &args, 180));
        let o = loop {
            tokio::select! {
                o = &mut start => break o?,
                () = tokio::time::sleep(Duration::from_secs(5)) => self.wake(serial).await?,
            }
        };
        let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if let Some(e) = out.lines().find(|l| l.trim_start().starts_with("Error")) {
            return Err(Error::Guest(e.trim().into()));
        }
        for _ in 0..20 {
            if self.pid_of(serial, pkg).await?.is_some() {
                return Ok(activity);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(Error::Guest(format!("{pkg} was started but its process is not running; it may have crashed")))
    }

    pub async fn force_stop(&self, serial: &str, pkg: &str) -> Result<()> {
        check_package(pkg)?;
        self.shell(serial, &["am", "force-stop", pkg]).await.map(drop)
    }

    pub async fn clear_data(&self, serial: &str, pkg: &str) -> Result<()> {
        check_package(pkg)?;
        let o = self.shell(serial, &["pm", "clear", pkg]).await?;
        if o.contains("Success") { Ok(()) } else { Err(Error::Guest(o.trim().into())) }
    }

    pub async fn set_permission(&self, serial: &str, pkg: &str, perm: &str, grant: bool) -> Result<()> {
        check_package(pkg)?;
        check_package(perm)?;
        self.shell(serial, &["pm", if grant { "grant" } else { "revoke" }, pkg, perm]).await.map(drop)
    }

    // ---- files ----

    pub async fn list_dir(&self, serial: &str, path: &str) -> Result<Vec<FileEntry>> {
        check_guest_path(path)?;
        // The trailing slash follows links such as /sdcard.
        let dir = format!("{}/", path.trim_end_matches('/'));
        let o = self.shell_line(serial, &format!("ls -lA {}", quote(&dir)), 30).await?;
        let v = parse_ls(&o.stdout);
        if v.is_empty() && o.code != 0 {
            return Err(Error::Guest(o.stderr.trim().to_string()));
        }
        Ok(v)
    }

    pub async fn push(&self, serial: &str, host: &Path, guest: &str) -> Result<()> {
        check_guest_path(guest)?;
        let h = host.to_str().ok_or_else(|| Error::invalid("Path is not valid Unicode"))?;
        self.run(serial, &["push", h, guest], 3600).await.map(drop)
    }

    pub async fn pull(&self, serial: &str, guest: &str, host: &Path) -> Result<()> {
        check_guest_path(guest)?;
        let h = host.to_str().ok_or_else(|| Error::invalid("Path is not valid Unicode"))?;
        self.run(serial, &["pull", guest, h], 3600).await.map(drop)
    }

    // ---- diagnostics ----

    pub async fn screenshot(&self, serial: &str) -> Result<Vec<u8>> {
        let o = self.raw(serial, &["exec-out", "screencap", "-p"], 60).await?;
        if o.stdout.starts_with(b"\x89PNG") {
            Ok(o.stdout)
        } else {
            Err(Error::Guest("The device did not return a screenshot".into()))
        }
    }

    pub async fn processes(&self, serial: &str) -> Result<Vec<Process>> {
        // API 26+ needs -A; older `ps` lists everything and treats -A as a filter.
        let o = self.shell_line(serial, "ps -A 2>/dev/null | head -n 2000", 30).await?;
        let mut v = parse_ps(&o.stdout);
        if v.len() < 5 {
            v = parse_ps(&self.shell_line(serial, "ps", 30).await?.stdout);
        }
        v.sort_by_key(|p| std::cmp::Reverse(p.rss_kb));
        Ok(v)
    }

    pub async fn crashes(&self, serial: &str) -> Result<String> {
        self.run(serial, &["logcat", "-b", "crash", "-d", "-t", "500"], 30).await
    }

    pub fn logcat(&self, serial: &str, filter: &str) -> Result<Child> {
        let mut c = self.command(serial)?;
        c.args(["logcat", "-v", "threadtime", "-T", "300"]);
        for f in filter.split_whitespace() {
            if f.starts_with('-') || f.len() > 100 {
                return Err(Error::Invalid(format!("Unsupported log filter \"{f}\"; use TAG:LEVEL")));
            }
            c.arg(f);
        }
        Ok(c.stderr(Stdio::null()).spawn()?)
    }

    /// Visible text and bounds of every node on screen, from UI Automator.
    pub async fn ui_dump(&self, serial: &str) -> Result<Vec<UiNode>> {
        let mut last = String::new();
        // Dumping fails while the screen is animating; retry briefly.
        for _ in 0..4 {
            let o = self
                .shell_line(serial, "uiautomator dump /data/local/tmp/nexdroid-ui.xml >/dev/null && cat /data/local/tmp/nexdroid-ui.xml", 90)
                .await?;
            if o.stdout.contains("<hierarchy") {
                return parse_ui(&o.stdout);
            }
            last = format!("{}{}", o.stdout, o.stderr);
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Err(Error::Guest(format!("Could not read the screen contents: {}", last.trim())))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UiNode {
    pub text: String,
    pub description: String,
    pub resource_id: String,
    pub package: String,
    pub clickable: bool,
    /// left, top, right, bottom in current-orientation pixels.
    pub bounds: [i32; 4],
}

impl UiNode {
    pub fn center(&self) -> (i32, i32) {
        ((self.bounds[0] + self.bounds[2]) / 2, (self.bounds[1] + self.bounds[3]) / 2)
    }
    pub fn matches(&self, needle: &str) -> bool {
        let n = needle.to_lowercase();
        self.text.to_lowercase().contains(&n) || self.description.to_lowercase().contains(&n)
    }
}

fn parse_ui(xml: &str) -> Result<Vec<UiNode>> {
    static B: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]").unwrap());
    let start = xml.find("<?xml").or_else(|| xml.find("<hierarchy")).unwrap_or(0);
    let end = xml.rfind('>').map_or(xml.len(), |i| i + 1);
    let doc = roxmltree::Document::parse(&xml[start..end]).map_err(|e| Error::Guest(format!("Unreadable screen contents: {e}")))?;
    Ok(doc
        .descendants()
        .filter(|n| n.has_tag_name("node"))
        .filter_map(|n| {
            let a = |k| n.attribute(k).unwrap_or_default().to_string();
            let c = B.captures(n.attribute("bounds")?)?;
            Some(UiNode {
                text: a("text"),
                description: a("content-desc"),
                resource_id: a("resource-id"),
                package: a("package"),
                clickable: n.attribute("clickable") == Some("true"),
                bounds: std::array::from_fn(|i| c[i + 1].parse().unwrap_or(0)),
            })
        })
        .collect())
}

fn explain_install_failure(text: &str) -> String {
    let code = Regex::new(r"INSTALL_[A-Z_]+").unwrap().find(text).map(|m| m.as_str().to_string());
    let why = match code.as_deref() {
        Some("INSTALL_FAILED_NO_MATCHING_ABIS") => "this app contains native code only for another processor type",
        Some("INSTALL_FAILED_OLDER_SDK") => "this app needs a newer Android version",
        Some("INSTALL_FAILED_UPDATE_INCOMPATIBLE") => "a copy signed with a different key is installed; uninstall it first",
        Some("INSTALL_FAILED_VERSION_DOWNGRADE") => "a newer version is already installed",
        Some("INSTALL_FAILED_INSUFFICIENT_STORAGE") => "the device is out of storage",
        Some("INSTALL_PARSE_FAILED_NO_CERTIFICATES") => "the APK is not signed",
        Some("INSTALL_FAILED_MISSING_SPLIT") => "this is one part of a split app; the other parts are needed too",
        _ => return text.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("Installation failed").trim().to_string(),
    };
    format!("{why} ({})", code.unwrap())
}

fn parse_package(pkg: &str, dump: &str) -> Option<PackageDetails> {
    // Only the "Packages:" section describes the app itself; the hidden system
    // copy of an updated app follows later and must not override it.
    let from = dump.find(&format!("Package [{pkg}]"))?;
    let body = &dump[from..];
    let body = &body[..body[10..].find("\n  Package [").or_else(|| body[10..].find("\nHidden system")).map_or(body.len(), |i| i + 10)];
    let val = |k: &str| {
        body.lines()
            .find_map(|l| l.trim().strip_prefix(k).map(|v| v.split_whitespace().next().unwrap_or("").to_string()))
            .unwrap_or_default()
    };
    let line = |k: &str| body.lines().find_map(|l| l.trim().strip_prefix(k).map(|v| v.trim().to_string())).unwrap_or_default();
    let mut perms: Vec<Permission> = Vec::new();
    let mut section = "";
    for l in body.lines().map(str::trim) {
        if let Some(s) = l.strip_suffix(':').filter(|s| s.ends_with("permissions")) {
            section = match s {
                "requested permissions" => "req",
                "install permissions" => "inst",
                "runtime permissions" => "run",
                _ => "",
            };
            continue;
        }
        if section.is_empty() {
            continue;
        }
        let name = l.split(':').next().unwrap_or("");
        if !name.contains('.') || name.contains(' ') || name.contains('=') {
            section = "";
            continue;
        }
        let granted = l.contains("granted=true").then_some(true).or_else(|| l.contains("granted=false").then_some(false));
        let runtime = section == "run";
        match perms.iter_mut().find(|p| p.name == name) {
            Some(p) => {
                p.granted = granted.or(p.granted);
                p.runtime |= runtime;
            }
            None => perms.push(Permission { name: name.into(), granted, runtime }),
        }
    }
    let version_line = line("versionCode=");
    let field = |k: &str| {
        version_line.split_whitespace().find_map(|w| w.strip_prefix(k)).unwrap_or_default().to_string()
    };
    Some(PackageDetails {
        name: pkg.into(),
        version_name: line("versionName="),
        version_code: val("versionCode="),
        min_sdk: field("minSdk="),
        target_sdk: field("targetSdk="),
        installed: line("firstInstallTime="),
        updated: line("lastUpdateTime="),
        debuggable: body.lines().any(|l| l.contains("lags=[") && l.contains(" DEBUGGABLE ")),
        running: false,
        permissions: perms,
    })
}

fn parse_ls(out: &str) -> Vec<FileEntry> {
    static R: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([dlbcps-][rwxsStT-]{9})\S*\s+\d+\s+\S+\s+\S+\s+(?:(\d+)|\d+,\s*\d+)\s+(\d{4}-\d\d-\d\d \d\d:\d\d)\s(.+)$").unwrap());
    let mut v: Vec<_> = out
        .lines()
        .filter_map(|l| {
            let c = R.captures(l)?;
            let kind = match &c[1][..1] {
                "d" => "dir",
                "l" => "link",
                "-" => "file",
                _ => "special",
            };
            let (name, link) = match c[4].split_once(" -> ") {
                Some((n, t)) if kind == "link" => (n.to_string(), Some(t.to_string())),
                _ => (c[4].to_string(), None),
            };
            Some(FileEntry { name, kind, size: c.get(2).map_or(0, |m| m.as_str().parse().unwrap_or(0)), modified: c[3].into(), mode: c[1].into(), link })
        })
        .collect();
    v.sort_by_key(|e| (e.kind == "file", e.name.to_lowercase()));
    v
}

fn parse_ps(out: &str) -> Vec<Process> {
    let mut lines = out.lines();
    let Some(head) = lines.next() else { return vec![] };
    let cols: Vec<_> = head.split_whitespace().collect();
    let rss = cols.iter().position(|c| c.starts_with("RSS"));
    lines
        .filter_map(|l| {
            let w: Vec<_> = l.split_whitespace().collect();
            Some(Process {
                user: w.first()?.to_string(),
                pid: w.get(1)?.parse().ok()?,
                rss_kb: rss.and_then(|i| w.get(i)).and_then(|s| s.parse().ok()).unwrap_or(0),
                name: w.last()?.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_connection_is_not_a_failed_command() {
        let o = |code, out: &str, err: &str| ShellOutput { code, stdout: out.into(), stderr: err.into() };
        // Recorded from ADB while its connection was cut.
        assert_eq!(o(255, "", "").failure(), LOST);
        assert_eq!(o(1, "", "adb: device 'emulator-5554' not found\n").failure(), LOST);
        assert_eq!(o(1, "", "").failure(), "exit code 1");
        assert_eq!(o(1, "", "ls: /x: No such file").failure(), "ls: /x: No such file");
        assert!(!o(0, "", "").connection_lost());
    }

    #[test]
    fn guest_quoting_is_injection_safe() {
        assert_eq!(quote("/sdcard/a.txt"), "/sdcard/a.txt");
        assert_eq!(quote("a; rm -rf /"), "'a; rm -rf /'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$(id)"), "'$(id)'");
        assert_eq!(quote(""), "''");
        assert!(check_package("com.a.b").is_ok());
        for bad in ["com.a;id", "-x", "", "com a", "$(id)"] {
            assert!(check_package(bad).is_err());
        }
        assert!(check_guest_path("relative").is_err());
    }

    #[test]
    fn parses_ls_from_toybox() {
        let v = parse_ls("total 8\ndrwxrwx--x 2 root sdcard_rw 4096 2026-12-28 04:22 My Music\nlrwxrwxrwx 1 root root 21 2018-08-03 19:01 sdcard -> /storage/self/primary\n-rw-rw---- 1 root sdcard_rw 12 2026-12-28 04:22 a -> b.txt\ncrw-rw-rw- 1 root root 1, 3 2026-12-28 04:22 null\n");
        assert_eq!(v.iter().map(|e| (e.name.as_str(), e.kind)).collect::<Vec<_>>(), [("My Music", "dir"), ("null", "special"), ("sdcard", "link"), ("a -> b.txt", "file")]);
        assert_eq!(v[3].size, 12);
    }

    #[test]
    fn parses_package_dump() {
        let dump = "Activity Resolver Table:\nPackages:\n  Package [dev.x] (abc):\n    userId=10060\n    versionCode=3 minSdk=21 targetSdk=33\n    versionName=1.2 beta\n    flags=[ DEBUGGABLE HAS_CODE ]\n    firstInstallTime=2026-12-28 04:00:00\n    requested permissions:\n      android.permission.CAMERA\n      android.permission.INTERNET\n    install permissions:\n      android.permission.INTERNET: granted=true\n    User 0: ceDataInode=1 installed=true\n      runtime permissions:\n        android.permission.CAMERA: granted=false, flags=[ x ]\n  Package [dev.y] (q):\n    versionName=9\n";
        let d = parse_package("dev.x", dump).unwrap();
        assert_eq!((d.version_name.as_str(), d.version_code.as_str(), d.target_sdk.as_str()), ("1.2 beta", "3", "33"));
        assert!(d.debuggable);
        assert_eq!(d.permissions.len(), 2);
        assert_eq!((d.permissions[0].granted, d.permissions[0].runtime), (Some(false), true));
        assert_eq!(d.permissions[1].granted, Some(true));
        assert!(parse_package("dev.z", dump).is_none());
    }

    #[test]
    fn install_failures_are_explained() {
        let m = explain_install_failure("adb: failed to install x.apk: Failure [INSTALL_FAILED_NO_MATCHING_ABIS: Failed to extract]");
        assert!(m.contains("another processor type"));
        assert_eq!(explain_install_failure("weird\n"), "weird");
    }

    #[test]
    fn parses_ui_nodes() {
        let v = parse_ui("<?xml version='1.0'?><hierarchy rotation=\"0\"><node text=\"Log in\" content-desc=\"\" resource-id=\"r\" package=\"p\" clickable=\"true\" bounds=\"[10,20][30,60]\"/></hierarchy>\nUI dumped").unwrap();
        assert_eq!(v[0].center(), (20, 40));
        assert!(v[0].matches("log IN"));
    }
}
