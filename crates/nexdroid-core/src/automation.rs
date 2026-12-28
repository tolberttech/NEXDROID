//! Repeatable workflows executed against a real device. Every step result holds
//! what Android actually reported.
use crate::{
    Nexdroid,
    adb::UiNode,
    error::{Error, Result},
    events::Event,
};
use serde::{Deserialize, Serialize};
use std::{future::Future, path::PathBuf, pin::Pin, time::{Duration, Instant}};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workflow {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub steps: Vec<Step>,
    #[serde(default = "one")]
    pub repeat: u32,
}
fn one() -> u32 {
    1
}
fn thirty() -> u64 {
    30
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    #[serde(flatten)]
    pub action: StepAction,
    /// Keep going when this step fails; the run is still reported as failed.
    #[serde(default)]
    pub continue_on_error: bool,
    /// Extra attempts after a failure.
    #[serde(default)]
    pub retries: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum StepAction {
    StartDevice {
        #[serde(default)]
        allow_software_cpu: bool,
        #[serde(default)]
        snapshot: Option<String>,
    },
    StopDevice,
    InstallApk { path: PathBuf },
    LaunchApp { package: String },
    StopApp { package: String },
    ClearApp { package: String },
    Tap { x: i32, y: i32 },
    TapText { text: String },
    Swipe { x1: i32, y1: i32, x2: i32, y2: i32, ms: u32 },
    TypeText { text: String },
    PressKey { key: String },
    Wait { ms: u64 },
    WaitForText {
        text: String,
        #[serde(default = "thirty")]
        seconds: u64,
    },
    AssertText { text: String },
    AssertNoText { text: String },
    AssertAppRunning { package: String },
    AssertNoCrash { package: String },
    Screenshot { name: String },
    /// Runs the APK's own Espresso/JUnit tests with `am instrument`.
    Instrument { component: String },
    IfText {
        text: String,
        #[serde(default)]
        then: Vec<Step>,
        #[serde(default, rename = "else")]
        otherwise: Vec<Step>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepResult {
    pub index: usize,
    pub depth: usize,
    pub iteration: u32,
    pub title: String,
    pub passed: bool,
    pub ms: u64,
    pub attempts: u32,
    pub detail: String,
    pub artifact: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub id: String,
    pub workflow: String,
    pub device: String,
    pub device_name: String,
    pub android: String,
    pub started: String,
    pub ms: u64,
    pub passed: bool,
    pub steps: Vec<StepResult>,
    pub dir: PathBuf,
}

pub const KEYS: [(&str, u32); 12] = [
    ("home", 3), ("back", 4), ("recents", 187), ("enter", 66), ("tab", 61), ("delete", 67),
    ("up", 19), ("down", 20), ("left", 21), ("right", 22), ("escape", 111), ("wake", 224),
];

struct Run<'a> {
    nx: &'a Nexdroid,
    device: &'a str,
    report: Report,
    iteration: u32,
    started_at: chrono::DateTime<chrono::Utc>,
}

type StepFuture<'b> = Pin<Box<dyn Future<Output = bool> + Send + 'b>>;

fn title(a: &StepAction) -> String {
    use StepAction::*;
    match a {
        StartDevice { .. } => "Start device".into(),
        StopDevice => "Stop device".into(),
        InstallApk { path } => format!("Install {}", path.file_name().unwrap_or_default().to_string_lossy()),
        LaunchApp { package } => format!("Launch {package}"),
        StopApp { package } => format!("Stop {package}"),
        ClearApp { package } => format!("Clear data of {package}"),
        Tap { x, y } => format!("Tap {x}, {y}"),
        TapText { text } => format!("Tap \"{text}\""),
        Swipe { x1, y1, x2, y2, .. } => format!("Swipe {x1},{y1} → {x2},{y2}"),
        TypeText { .. } => "Type text".into(), // may be a password
        PressKey { key } => format!("Press {key}"),
        Wait { ms } => format!("Wait {ms} ms"),
        WaitForText { text, .. } => format!("Wait for \"{text}\""),
        AssertText { text } => format!("Expect \"{text}\""),
        AssertNoText { text } => format!("Expect no \"{text}\""),
        AssertAppRunning { package } => format!("Expect {package} running"),
        AssertNoCrash { package } => format!("Expect no crash in {package}"),
        Screenshot { name } => format!("Screenshot {name}"),
        Instrument { component } => format!("Run tests {component}"),
        IfText { text, .. } => format!("If \"{text}\" is visible"),
    }
}

fn find<'a>(nodes: &'a [UiNode], text: &str) -> Option<&'a UiNode> {
    // Prefer an exact match so "OK" does not hit "Bookmarks".
    nodes
        .iter()
        .find(|n| n.text.eq_ignore_ascii_case(text) || n.description.eq_ignore_ascii_case(text))
        .or_else(|| nodes.iter().find(|n| n.matches(text)))
}

impl Workflow {
    pub fn validate(&self) -> Result<()> {
        fn walk(steps: &[Step], depth: usize) -> Result<usize> {
            if depth > 5 {
                return Err(Error::invalid("Conditions may be nested at most 5 deep"));
            }
            let mut n = steps.len();
            for s in steps {
                match &s.action {
                    StepAction::PressKey { key } if !KEYS.iter().any(|k| k.0 == key) => {
                        return Err(Error::Invalid(format!("Unknown key \"{key}\"")));
                    }
                    StepAction::Wait { ms } if *ms > 600_000 => return Err(Error::invalid("A wait may last at most 10 minutes")),
                    StepAction::IfText { then, otherwise, .. } => n += walk(then, depth + 1)? + walk(otherwise, depth + 1)?,
                    _ => {}
                }
                if s.retries > 10 {
                    return Err(Error::invalid("A step may be retried at most 10 times"));
                }
            }
            Ok(n)
        }
        if self.name.trim().is_empty() || self.steps.is_empty() {
            return Err(Error::invalid("A workflow needs a name and at least one step"));
        }
        if !(1..=100).contains(&self.repeat) || walk(&self.steps, 0)? > 500 {
            return Err(Error::invalid("A workflow may have at most 500 steps and 100 repetitions"));
        }
        Ok(())
    }
}

pub async fn run(nx: &Nexdroid, wf: &Workflow, device: &str) -> Result<Report> {
    wf.validate()?;
    let d = nx.device(device)?;
    let id = crate::device::new_id();
    let dir = nx.paths.reports().join(&id);
    std::fs::create_dir_all(&dir)?;
    let started = Instant::now();
    let now = chrono::Utc::now();
    let mut r = Run {
        nx,
        device,
        iteration: 1,
        started_at: now,
        report: Report {
            id,
            workflow: wf.name.clone(),
            device: device.into(),
            device_name: d.spec.name.clone(),
            android: crate::sdk::android_version(d.spec.image_parts()?.0),
            started: now.to_rfc3339(),
            ms: 0,
            passed: true,
            steps: vec![],
            dir,
        },
    };
    for i in 1..=wf.repeat {
        r.iteration = i;
        if !r.steps(&wf.steps, 0).await {
            break;
        }
    }
    let mut rep = r.report;
    rep.ms = started.elapsed().as_millis() as u64;
    rep.passed = rep.steps.iter().all(|s| s.passed);
    std::fs::write(rep.dir.join("report.json"), serde_json::to_vec_pretty(&rep)?)?;
    std::fs::write(rep.dir.join("junit.xml"), junit(&rep))?;
    std::fs::write(rep.dir.join("report.html"), html(&rep))?;
    nx.store.put("report", &rep.id, &rep)?;
    nx.bus.emit(Event::RunFinished { run: rep.id.clone(), device: device.into(), passed: rep.passed });
    Ok(rep)
}

impl Run<'_> {
    /// Returns false when the run must stop.
    fn steps<'b>(&'b mut self, steps: &'b [Step], depth: usize) -> StepFuture<'b> {
        Box::pin(async move {
            for s in steps {
                let t = Instant::now();
                let mut attempts = 0;
                let res = loop {
                    attempts += 1;
                    match self.exec(&s.action).await {
                        Err(_) if attempts <= s.retries => tokio::time::sleep(Duration::from_secs(1)).await,
                        r => break r,
                    }
                };
                let passed = res.is_ok();
                let (detail, artifact, branch) = match res {
                    Ok(o) => (o.detail, o.artifact, o.branch),
                    Err(e) => (e.to_string(), None, None),
                };
                let sr = StepResult {
                    index: self.report.steps.len() + 1,
                    depth,
                    iteration: self.iteration,
                    title: title(&s.action),
                    passed,
                    ms: t.elapsed().as_millis() as u64,
                    attempts,
                    detail,
                    artifact,
                };
                self.nx.bus.emit(Event::RunStep { run: self.report.id.clone(), device: self.device.into(), step: sr.clone() });
                self.report.steps.push(sr);
                if !passed && !s.continue_on_error {
                    return false;
                }
                if let (Some(b), StepAction::IfText { then, otherwise, .. }) = (branch, &s.action)
                    && !self.steps(if b { then } else { otherwise }, depth + 1).await
                {
                    return false;
                }
            }
            true
        })
    }

    async fn exec(&self, a: &StepAction) -> Result<Outcome> {
        use StepAction::*;
        let (nx, id) = (self.nx, self.device);
        let adb = nx.adb();
        let ok = |s: &str| Ok(Outcome { detail: s.into(), ..Default::default() });
        if let StartDevice { allow_software_cpu, snapshot } = a {
            if nx.is_running(id) {
                return ok("Already running");
            }
            let o = crate::engine::StartOptions { allow_software_cpu: *allow_software_cpu, snapshot: snapshot.clone(), ..Default::default() };
            nx.start(id, &o).await?;
            nx.wait_booted(id, Duration::from_secs(1200)).await?;
            return ok("Android finished booting");
        }
        let serial = nx.serial(id)?;
        let s = serial.as_str();
        let num = |v: &i32| v.to_string();
        if matches!(a, Tap { .. } | TapText { .. } | Swipe { .. } | TypeText { .. } | PressKey { .. } | WaitForText { .. } | AssertText { .. } | AssertNoText { .. } | IfText { .. } | Screenshot { .. }) {
            adb.wake_if_asleep(s).await?;
        }
        match a {
            StartDevice { .. } => unreachable!("handled above"),
            StopDevice => ok(nx.stop(id).await?),
            InstallApk { path } => {
                let i = nx.install_apk(id, path, false).await?;
                ok(&format!("Installed {} {}", i.package, i.version_name))
            }
            LaunchApp { package } => ok(&format!("Started {}", adb.launch(s, package).await?)),
            StopApp { package } => {
                adb.force_stop(s, package).await?;
                ok("Stopped")
            }
            ClearApp { package } => {
                adb.clear_data(s, package).await?;
                ok("Data cleared")
            }
            Tap { x, y } => {
                adb.shell(s, &["input", "tap", &num(x), &num(y)]).await?;
                ok("Tapped")
            }
            TapText { text } => {
                let nodes = adb.ui_dump(s).await?;
                let n = find(&nodes, text).ok_or_else(|| not_visible(text, &nodes))?;
                let (x, y) = n.center();
                adb.shell(s, &["input", "tap", &num(&x), &num(&y)]).await?;
                ok(&format!("Tapped at {x}, {y}"))
            }
            Swipe { x1, y1, x2, y2, ms } => {
                adb.shell(s, &["input", "swipe", &num(x1), &num(y1), &num(x2), &num(y2), &ms.to_string()]).await?;
                ok("Swiped")
            }
            TypeText { text } => {
                if !text.chars().all(|c| (' '..='~').contains(&c)) {
                    return Err(Error::invalid("Android's input tool accepts only plain ASCII text"));
                }
                // `input text` uses %s for a space.
                adb.shell(s, &["input", "text", &text.replace(' ', "%s")]).await?;
                ok(&format!("Typed {} characters", text.len()))
            }
            PressKey { key } => {
                let code = KEYS.iter().find(|k| k.0 == key).ok_or_else(|| Error::Invalid(format!("Unknown key \"{key}\"")))?.1;
                adb.shell(s, &["input", "keyevent", &code.to_string()]).await?;
                ok("Pressed")
            }
            Wait { ms } => {
                tokio::time::sleep(Duration::from_millis(*ms)).await;
                ok("Waited")
            }
            WaitForText { text, seconds } => {
                let t = Instant::now();
                loop {
                    let nodes = adb.ui_dump(s).await;
                    if nodes.as_ref().is_ok_and(|n| find(n, text).is_some()) {
                        return ok(&format!("Visible after {:.1} s", t.elapsed().as_secs_f32()));
                    }
                    if t.elapsed() > Duration::from_secs(*seconds) {
                        return Err(not_visible(text, &nodes.unwrap_or_default()));
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
            AssertText { text } => {
                let nodes = adb.ui_dump(s).await?;
                find(&nodes, text).ok_or_else(|| not_visible(text, &nodes))?;
                ok("Visible")
            }
            AssertNoText { text } => match find(&adb.ui_dump(s).await?, text) {
                Some(_) => Err(Error::Guest(format!("\"{text}\" is on screen"))),
                None => ok("Not on screen"),
            },
            AssertAppRunning { package } => match adb.pid_of(s, package).await? {
                Some(p) => ok(&format!("Running as process {p}")),
                None => Err(Error::Guest(format!("{package} is not running"))),
            },
            AssertNoCrash { package } => {
                crate::adb::check_package(package)?;
                // Compare on the guest's clock; it can differ from the host's.
                let up: i64 = (chrono::Utc::now() - self.started_at).num_seconds();
                let guest: i64 = adb.query(s, "date +%s", 60).await?.stdout.trim().parse().map_err(|_| Error::Guest("Could not read the device's clock".into()))?;
                let since = format!("{}.000", guest - up - 1);
                let log = adb.query(s, "logcat -b crash -d -v epoch", 60).await?;
                if log.code != 0 {
                    return Err(Error::Guest(format!("Could not read the crash log: {}", log.failure())));
                }
                match crash_since(&log.stdout, package, since.parse().unwrap_or(0.0)) {
                    Some(l) => Err(Error::Guest(format!("{package} crashed: {l}"))),
                    None => ok("No crash since the run started"),
                }
            }
            Screenshot { name } => {
                let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(60).collect();
                let p = self.report.dir.join(format!("{:03}-{safe}.png", self.report.steps.len() + 1));
                std::fs::write(&p, adb.screenshot(s).await?)?;
                Ok(Outcome { detail: "Captured".into(), artifact: Some(p), branch: None })
            }
            Instrument { component } => {
                let out = adb.raw(s, &["shell", "am", "instrument", "-w", &crate::adb::quote(component)], 1800).await?;
                let t = String::from_utf8_lossy(&out.stdout);
                if let Some(l) = t.lines().find(|l| l.starts_with("OK (")) {
                    ok(l)
                } else {
                    Err(Error::Guest(t.trim().chars().take(2000).collect()))
                }
            }
            IfText { text, .. } => {
                let seen = find(&adb.ui_dump(s).await?, text).is_some();
                Ok(Outcome { detail: if seen { "Visible" } else { "Not visible" }.into(), artifact: None, branch: Some(seen) })
            }
        }
    }
}

#[derive(Default)]
struct Outcome {
    detail: String,
    artifact: Option<PathBuf>,
    branch: Option<bool>,
}

fn not_visible(text: &str, nodes: &[UiNode]) -> Error {
    let seen: Vec<_> = nodes.iter().map(|n| n.text.trim()).filter(|t| !t.is_empty()).take(12).collect();
    Error::Guest(format!("\"{text}\" is not on screen. Visible text: {}", if seen.is_empty() { "none".into() } else { seen.join(" | ") }))
}

/// First exception line for `package` in an epoch-format crash log.
pub(crate) fn crash_since(log: &str, package: &str, since: f64) -> Option<String> {
    let mut lines = log.lines().map(|l| {
        let t: f64 = l.split_whitespace().next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
        (t, l.split_once("AndroidRuntime:").map_or(l, |x| x.1).trim())
    });
    lines.find(|(t, m)| *t >= since && m.strip_prefix("Process: ").is_some_and(|p| p.split(',').next() == Some(package)))?;
    Some(lines.next().map(|l| l.1.to_string()).unwrap_or_default())
}

fn esc(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn junit(r: &Report) -> String {
    let fails = r.steps.iter().filter(|s| !s.passed).count();
    let cases: String = r
        .steps
        .iter()
        .map(|s| {
            let body = if s.passed { String::new() } else { format!("<failure message=\"{}\"/>", esc(&s.detail)) };
            format!("  <testcase classname=\"{}\" name=\"{:03} {}\" time=\"{:.3}\">{body}</testcase>\n", esc(&r.workflow), s.index, esc(&s.title), s.ms as f64 / 1000.0)
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"{}\" tests=\"{}\" failures=\"{fails}\" time=\"{:.3}\" timestamp=\"{}\">\n{cases}</testsuite>\n",
        esc(&r.workflow),
        r.steps.len(),
        r.ms as f64 / 1000.0,
        r.started
    )
}

fn html(r: &Report) -> String {
    let rows: String = r
        .steps
        .iter()
        .map(|s| {
            let img = s
                .artifact
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| format!("<br><img src=\"{}\" alt=\"{}\">", esc(&n.to_string_lossy()), esc(&s.title)))
                .unwrap_or_default();
            format!(
                "<tr class=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{} ms</td><td>{}{img}</td></tr>",
                if s.passed { "p" } else { "f" }, s.index, if s.passed { "Passed" } else { "Failed" }, esc(&s.title), s.ms, esc(&s.detail)
            )
        })
        .collect();
    format!(
        "<!doctype html><meta charset=utf-8><title>{0}</title><style>body{{font:15px system-ui;max-width:60rem;margin:2rem auto;padding:0 1rem;color:#0b1b33}}table{{width:100%;border-collapse:collapse}}td,th{{text-align:left;padding:.5rem;border-bottom:1px solid #d7deea;vertical-align:top}}.f td:nth-child(2){{color:#b3261e;font-weight:600}}.p td:nth-child(2){{color:#0a7a4b}}img{{max-width:240px;margin-top:.5rem;border:1px solid #d7deea}}</style><h1>{0}: {1}</h1><p>{2}, Android {3}. Started {4}, took {5:.1} s.</p><table><tr><th>#<th>Result<th>Step<th>Time<th>Detail</tr>{rows}</table>",
        esc(&r.workflow), if r.passed { "passed" } else { "failed" }, esc(&r.device_name), esc(&r.android), r.started, r.ms as f64 / 1000.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_json_format_is_stable() {
        let w: Workflow = serde_json::from_str(
            r#"{"name":"w","steps":[{"do":"start_device"},{"do":"tap_text","text":"OK","retries":2},
                {"do":"if_text","text":"A","then":[{"do":"press_key","key":"back"}],"else":[{"do":"wait","ms":5}]}]}"#,
        )
        .unwrap();
        w.validate().unwrap();
        assert_eq!((w.repeat, w.steps[1].retries), (1, 2));
        let mut bad = w.clone();
        bad.steps[0].action = StepAction::PressKey { key: "nope".into() };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn crash_detection_respects_package_and_time() {
        let log = "100.5 1 1 E AndroidRuntime: Process: dev.x, PID: 5\n100.5 1 1 E AndroidRuntime: java.lang.IllegalStateException: boom\n";
        assert_eq!(crash_since(log, "dev.x", 50.0).unwrap(), "java.lang.IllegalStateException: boom");
        assert!(crash_since(log, "dev.x", 200.0).is_none());
        assert!(crash_since(log, "dev", 50.0).is_none());
    }

    #[test]
    fn reports_escape_guest_text() {
        let r = Report {
            id: "a".into(), workflow: "<b>".into(), device: "d".into(), device_name: "n".into(), android: "11".into(),
            started: "t".into(), ms: 1, passed: false, dir: ".".into(),
            steps: vec![StepResult { index: 1, depth: 0, iteration: 1, title: "t".into(), passed: false, ms: 1, attempts: 1, detail: "<script>\"\u{1b}".into(), artifact: None }],
        };
        assert!(roxmltree::Document::parse(&junit(&r)).is_ok());
        assert!(!html(&r).contains("<script>"));
    }
}
