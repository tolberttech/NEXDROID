//! NEXDROID AI. A planner (an AI model behind the gateway, or the built-in
//! command parser) may only request the typed tools below. Arguments are
//! validated, risky tools wait for the user, and the planner is told what
//! really happened. There is no tool that runs arbitrary commands.
use crate::{
    Nexdroid,
    automation::{Step, Workflow},
    device::{DeviceSpec, Gpu, TEMPLATES},
    engine::StartOptions,
    error::{Error, Result},
    sdk::android_version,
};
use async_trait::async_trait;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Reads state inside a device or NEXDROID itself.
    Read,
    /// Changes something inside a device that is easy to undo.
    Act,
    /// Destroys data, reads the computer's files or runs unattended.
    Confirm,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub risk: Risk,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    User { content: String },
    Assistant { content: String, #[serde(default)] tool_calls: Vec<ToolCall> },
    Tool { tool_call_id: String, name: String, ok: bool, content: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Turn {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
}

#[async_trait]
pub trait Planner: Send + Sync {
    async fn plan(&self, messages: &[Message], tools: &[Tool], context: &str) -> Result<Turn>;
}

#[derive(Debug, Clone, Serialize)]
pub struct Reply {
    pub messages: Vec<Message>,
    /// Actions waiting for the user's decision.
    pub pending: Vec<ToolCall>,
}

#[derive(Default)]
struct Conversation {
    messages: Vec<Message>,
    pending: Vec<ToolCall>,
}

#[derive(Default)]
pub struct Assistant {
    conversations: tokio::sync::Mutex<HashMap<String, Conversation>>,
}

const MAX_ROUNDS: usize = 16;

pub fn tools() -> Vec<Tool> {
    let dev = json!({"type":"string","description":"Device id or name. Omit for the selected device."});
    let pkg = json!({"type":"string","description":"Android package name, e.g. com.example.app"});
    let t = |name, risk, description, props: Value, required: &[&str]| Tool {
        name,
        description,
        risk,
        parameters: json!({"type":"object","properties":props,"required":required,"additionalProperties":false}),
    };
    use Risk::*;
    vec![
        t("list_devices", Read, "List virtual devices with their real state, and the installed Android images.", json!({}), &[]),
        t("create_device", Act, "Create a virtual device. The Android version must already be installed.",
          json!({"name":{"type":"string"},"template":{"type":"string","enum":TEMPLATES.map(|t| t.id)},"android_api":{"type":"integer","description":"API level, e.g. 35 for Android 15. Omit for the newest installed."},"ram_mb":{"type":"integer"},"cores":{"type":"integer"}}), &[]),
        t("start_device", Act, "Start a device and wait until Android has booted.",
          json!({"device":dev,"allow_software_cpu":{"type":"boolean","description":"Only if the user agreed to very slow operation without hardware virtualization"}}), &[]),
        t("stop_device", Act, "Shut a device down cleanly.", json!({"device":dev}), &[]),
        t("install_apk", Confirm, "Install an APK file from the computer.", json!({"device":dev,"path":{"type":"string"}}), &["path"]),
        t("list_apps", Read, "List apps the user installed.", json!({"device":dev}), &[]),
        t("app_details", Read, "Version, permissions and state of an installed app.", json!({"device":dev,"package":pkg}), &["package"]),
        t("launch_app", Act, "Open an installed app.", json!({"device":dev,"package":pkg}), &["package"]),
        t("stop_app", Act, "Force-stop an app.", json!({"device":dev,"package":pkg}), &["package"]),
        t("uninstall_app", Confirm, "Remove an app and its data.", json!({"device":dev,"package":pkg}), &["package"]),
        t("clear_app_data", Confirm, "Erase an app's data.", json!({"device":dev,"package":pkg}), &["package"]),
        t("read_screen", Read, "Text and controls currently on screen.", json!({"device":dev}), &[]),
        t("screenshot", Read, "Save a screenshot on the computer.", json!({"device":dev}), &[]),
        t("tap_text", Act, "Tap the control showing this text.", json!({"device":dev,"text":{"type":"string"}}), &["text"]),
        t("type_text", Act, "Type into the focused field.", json!({"device":dev,"text":{"type":"string"}}), &["text"]),
        t("press_key", Act, "Press a navigation key.", json!({"device":dev,"key":{"type":"string","enum":crate::automation::KEYS.map(|k| k.0)}}), &["key"]),
        t("read_crashes", Read, "Recent crash stack traces, optionally for one app.", json!({"device":dev,"package":pkg}), &[]),
        t("read_logs", Read, "The last log lines at warning level or above.", json!({"device":dev}), &[]),
        t("set_resolution", Act, "Change screen size and density of a running device.",
          json!({"device":dev,"width":{"type":"integer"},"height":{"type":"integer"},"density":{"type":"integer"}}), &["width","height","density"]),
        t("set_network", Act, "Simulate network conditions.", json!({"device":dev,"profile":{"type":"string","enum":crate::NETWORKS.map(|n| n.id)}}), &["profile"]),
        t("set_location", Act, "Set the simulated GPS position.", json!({"device":dev,"latitude":{"type":"number"},"longitude":{"type":"number"}}), &["latitude","longitude"]),
        t("set_battery", Act, "Set the simulated battery.", json!({"device":dev,"level":{"type":"integer"},"charging":{"type":"boolean"}}), &["level","charging"]),
        t("run_workflow", Confirm, "Run a test workflow and produce a report. Steps are objects such as {\"do\":\"launch_app\",\"package\":\"…\"}, tap_text{text}, type_text{text}, press_key{key}, wait{ms}, wait_for_text{text,seconds}, assert_text{text}, assert_no_crash{package}, assert_app_running{package}, screenshot{name}.",
          json!({"device":dev,"name":{"type":"string"},"steps":{"type":"array","items":{"type":"object"}}}), &["name","steps"]),
        t("delete_device", Confirm, "Permanently delete a device and all its data.", json!({"device":dev}), &["device"]),
    ]
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.into();
    }
    let tail: String = s.chars().skip(s.chars().count() - n).collect();
    format!("[shortened to the last {n} characters]\n{tail}")
}

async fn execute(nx: &Nexdroid, call: &ToolCall, selected: Option<&str>) -> Result<String> {
    let a = &call.arguments;
    let text = |k: &str| a.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let need = |k: &str| text(k).ok_or_else(|| Error::Invalid(format!("Missing \"{k}\"")));
    let int = |k: &str| a.get(k).and_then(Value::as_i64);
    let num = |k: &str| a.get(k).and_then(Value::as_f64).ok_or_else(|| Error::Invalid(format!("Missing \"{k}\"")));
    let small = |k: &str, v: i64| u32::try_from(v).map_err(|_| Error::Invalid(format!("\"{k}\" is out of range")));
    let device = || match text("device").or(selected) {
        Some(k) => nx.resolve(k),
        None => Err(Error::invalid("No device is selected")),
    };
    let adb = nx.adb();

    match call.name.as_str() {
        "list_devices" => {
            let devices: Vec<_> = nx
                .devices()
                .await?
                .into_iter()
                .map(|d| json!({"id":d.device.id,"name":d.device.spec.name,"android":d.android,"api":d.api,"ram_mb":d.device.spec.ram_mb,"state":d.state}))
                .collect();
            let images: Vec<_> = nx.sdk.installed_images().into_iter().map(|i| json!({"android":i.1.android,"api":i.1.api})).collect();
            return Ok(json!({"devices":devices,"installed_images":images}).to_string());
        }
        "create_device" => {
            let t = TEMPLATES.iter().find(|t| t.id == text("template").unwrap_or("phone")).ok_or_else(|| Error::invalid("Unknown template"))?;
            let imgs = nx.sdk.installed_images();
            let img = match int("android_api") {
                Some(api) => imgs.iter().find(|i| i.1.api.split('.').next() == Some(&api.to_string())).ok_or_else(|| {
                    Error::NotFound(format!("Android {} is not installed. Install its system image in Settings → Android components", android_version(&api.to_string())))
                })?,
                None => imgs.first().ok_or_else(|| Error::NotFound("No Android system image is installed. Add one in Settings → Android components".into()))?,
            };
            let d = nx.create(DeviceSpec {
                name: text("name").map_or_else(|| format!("{} (Android {})", t.name, img.1.android), String::from),
                image: img.0.clone(),
                cores: int("cores").map(|v| small("cores", v)).transpose()?.unwrap_or(t.cores),
                ram_mb: int("ram_mb").map(|v| small("ram_mb", v)).transpose()?.unwrap_or(t.ram_mb),
                storage_mb: t.storage_mb,
                width: t.width,
                height: t.height,
                density: t.density,
                gpu: Gpu::Auto,
                model: String::new(),
                audio: true,
                microphone: false,
                camera_back: crate::device::Camera::Emulated,
                camera_front: crate::device::Camera::Emulated,
                group: String::new(),
                allow_host_access: false,
            })?;
            return Ok(format!("Created \"{}\" (id {}) with Android {} and {} MB of memory. It is stopped.", d.spec.name, d.id, img.1.android, d.spec.ram_mb));
        }
        _ => {}
    }

    let d = device()?;
    let id = d.id.as_str();
    let name = &d.spec.name;
    nx.attach(id).await?;
    match call.name.as_str() {
        "start_device" => {
            if nx.is_running(id) {
                return Ok(format!("\"{name}\" is already running."));
            }
            let o = StartOptions { allow_software_cpu: a.get("allow_software_cpu") == Some(&Value::Bool(true)), ..Default::default() };
            let t = std::time::Instant::now();
            nx.start(id, &o).await?;
            nx.wait_booted(id, Duration::from_secs(1200)).await?;
            return Ok(format!("\"{name}\" booted in {} s.", t.elapsed().as_secs()));
        }
        "delete_device" => {
            nx.delete(id)?;
            return Ok(format!("Deleted \"{name}\" and its data."));
        }
        _ => {}
    }
    let s = nx.serial(id)?;
    let s = s.as_str();
    Ok(match call.name.as_str() {
        "stop_device" => format!("\"{name}\" stopped: {}.", nx.stop(id).await?),
        "install_apk" => {
            let i = nx.install_apk(id, &PathBuf::from(need("path")?), false).await?;
            format!("Installed {} {} on \"{name}\". Sensitive permissions it asks for: {}.", i.package, i.version_name, if i.sensitive.is_empty() { "none".into() } else { i.sensitive.join(", ") })
        }
        "list_apps" => {
            let v: Vec<_> = adb.packages(s).await?.into_iter().filter(|p| !p.system).map(|p| p.name).collect();
            if v.is_empty() { "No user-installed apps.".into() } else { v.join("\n") }
        }
        "app_details" => serde_json::to_string(&adb.package_details(s, need("package")?).await?)?,
        "launch_app" => format!("{} is running on \"{name}\".", adb.launch(s, need("package")?).await?),
        "stop_app" => {
            adb.force_stop(s, need("package")?).await?;
            format!("Stopped {}.", need("package")?)
        }
        "uninstall_app" => {
            adb.uninstall(s, need("package")?).await?;
            format!("Uninstalled {}.", need("package")?)
        }
        "clear_app_data" => {
            adb.clear_data(s, need("package")?).await?;
            format!("Erased the data of {}.", need("package")?)
        }
        "read_screen" => {
            let v: Vec<_> = adb
                .ui_dump(s)
                .await?
                .into_iter()
                .filter(|n| !n.text.is_empty() || !n.description.is_empty() || n.clickable)
                .take(150)
                .map(|n| json!({"text":n.text,"description":n.description,"id":n.resource_id,"clickable":n.clickable,"bounds":n.bounds}))
                .collect();
            serde_json::to_string(&v)?
        }
        "screenshot" => format!("Saved {}", nx.screenshot(id).await?.display()),
        "tap_text" | "type_text" | "press_key" => {
            let mut o = json!({"do": call.name});
            for k in ["text", "key"] {
                if let Some(v) = text(k) {
                    o[k] = v.into();
                }
            }
            return single_step(nx, id, serde_json::from_value(o)?).await;
        }
        "read_crashes" => {
            let log = adb.crashes(s).await?;
            match text("package") {
                Some(p) => {
                    crate::adb::check_package(p)?;
                    let blocks: Vec<&str> = log.split("FATAL EXCEPTION").skip(1).filter(|b| b.contains(&format!("Process: {p},"))).collect();
                    blocks.last().map_or(format!("The crash log has no entry for {p}."), |b| clip(&format!("FATAL EXCEPTION{b}"), 8000))
                }
                None if log.trim().is_empty() => "The crash log is empty.".into(),
                None => clip(&log, 8000),
            }
        }
        "read_logs" => clip(&adb.run(s, &["logcat", "-d", "-t", "200", "*:W"], 30).await?, 8000),
        "set_resolution" => {
            let g = |k: &str| int(k).ok_or_else(|| Error::Invalid(format!("Missing \"{k}\""))).and_then(|v| small(k, v));
            let (w, h, dpi) = (g("width")?, g("height")?, g("density")?);
            nx.set_display(id, Some((w, h, dpi))).await?;
            adb.shell(s, &["wm", "size"]).await?.trim().to_string()
        }
        "set_network" => {
            nx.set_network(id, need("profile")?).await?;
            format!("Network profile \"{}\" is active.", need("profile")?)
        }
        "set_location" => {
            nx.control(id).await?.set_gps(num("latitude")?, num("longitude")?, 0.0).await?;
            "Simulated location set.".into()
        }
        "set_battery" => {
            let c = nx.control(id).await?;
            c.set_battery(int("level").unwrap_or(-1) as i32, a.get("charging") == Some(&Value::Bool(true))).await?;
            let (l, ch) = c.battery().await?;
            format!("The battery now reads {l}%{}.", if ch { ", charging" } else { "" })
        }
        "run_workflow" => {
            let steps: Vec<Step> = serde_json::from_value(a.get("steps").cloned().unwrap_or_default()).map_err(|e| Error::Invalid(format!("Invalid steps: {e}")))?;
            let r = crate::automation::run(nx, &Workflow { id: String::new(), name: need("name")?.into(), steps, repeat: 1 }, id).await?;
            json!({"passed":r.passed,"report":r.dir.join("report.html"),"steps":r.steps.iter().map(|s| json!({"step":s.title,"passed":s.passed,"detail":s.detail})).collect::<Vec<_>>()}).to_string()
        }
        other => return Err(Error::Invalid(format!("Unknown tool \"{other}\""))),
    })
}

async fn single_step(nx: &Nexdroid, id: &str, step: Step) -> Result<String> {
    let r = crate::automation::run(nx, &Workflow { id: String::new(), name: "Assistant".into(), steps: vec![step], repeat: 1 }, id).await?;
    let s = &r.steps[0];
    if s.passed { Ok(s.detail.clone()) } else { Err(Error::Guest(s.detail.clone())) }
}

impl Assistant {
    pub async fn send(&self, nx: &Nexdroid, planner: &dyn Planner, convo: &str, device: Option<&str>, text: &str) -> Result<Reply> {
        let text = text.trim();
        if text.is_empty() || text.len() > 20_000 {
            return Err(Error::invalid("Messages must be 1–20,000 characters"));
        }
        let mut all = self.conversations.lock().await;
        let c = all.entry(convo.into()).or_default();
        let from = c.messages.len();
        // Every call needs a result before the model can continue.
        for p in std::mem::take(&mut c.pending) {
            c.messages.push(Message::Tool { tool_call_id: p.id, name: p.name, ok: false, content: "Not done: the user moved on without approving.".into() });
        }
        c.messages.push(Message::User { content: text.into() });
        advance(nx, planner, c, device, from).await
    }

    pub async fn decide(&self, nx: &Nexdroid, planner: &dyn Planner, convo: &str, device: Option<&str>, call: &str, approve: bool) -> Result<Reply> {
        let mut all = self.conversations.lock().await;
        let c = all.get_mut(convo).ok_or_else(|| Error::NotFound("Unknown conversation".into()))?;
        let i = c.pending.iter().position(|p| p.id == call).ok_or_else(|| Error::NotFound("That action is no longer waiting".into()))?;
        let p = c.pending.remove(i);
        let from = c.messages.len();
        if approve {
            c.messages.push(run_call(nx, &p, device).await);
        } else {
            nx.store.audit("assistant", &p.name, &p.arguments.to_string(), "denied", "")?;
            c.messages.push(Message::Tool { tool_call_id: p.id, name: p.name, ok: false, content: "Not done: the user declined this action.".into() });
        }
        if !c.pending.is_empty() {
            return Ok(Reply { messages: c.messages[from..].to_vec(), pending: c.pending.clone() });
        }
        advance(nx, planner, c, device, from).await
    }

    pub async fn reset(&self, convo: &str) {
        self.conversations.lock().await.remove(convo);
    }
}

async fn run_call(nx: &Nexdroid, p: &ToolCall, device: Option<&str>) -> Message {
    let r = nx.audited("assistant", &p.name, &p.arguments.to_string(), execute(nx, p, device).await);
    let (ok, content) = match r {
        Ok(s) => (true, s),
        Err(e) => (false, format!("Failed: {e}{}", e.hint().map(|h| format!(" ({h})")).unwrap_or_default())),
    };
    Message::Tool { tool_call_id: p.id.clone(), name: p.name.clone(), ok, content }
}

async fn advance(nx: &Nexdroid, planner: &dyn Planner, c: &mut Conversation, device: Option<&str>, from: usize) -> Result<Reply> {
    let tools = tools();
    let context = match device.map(|d| nx.device(d)).transpose()? {
        Some(d) => format!("Selected device: \"{}\" (id {})", d.spec.name, d.id),
        None => "No device is selected.".into(),
    };
    for _ in 0..MAX_ROUNDS {
        let turn = planner.plan(&c.messages, &tools, &context).await?;
        c.messages.push(Message::Assistant { content: turn.text, tool_calls: turn.tool_calls.clone() });
        if turn.tool_calls.is_empty() {
            return Ok(Reply { messages: c.messages[from..].to_vec(), pending: vec![] });
        }
        for call in turn.tool_calls {
            match tools.iter().find(|t| t.name == call.name) {
                Some(t) if t.risk == Risk::Confirm => c.pending.push(call),
                // Unknown tools fall through to a truthful error result.
                _ => c.messages.push(run_call(nx, &call, device).await),
            }
        }
        if !c.pending.is_empty() {
            return Ok(Reply { messages: c.messages[from..].to_vec(), pending: c.pending.clone() });
        }
    }
    c.messages.push(Message::Assistant { content: format!("I stopped after {MAX_ROUNDS} rounds without finishing. The results so far are above."), tool_calls: vec![] });
    Ok(Reply { messages: c.messages[from..].to_vec(), pending: vec![] })
}

// ---- planners ----

pub fn check_gateway(url: &str) -> Result<()> {
    let u = reqwest::Url::parse(url).map_err(|_| Error::invalid("The gateway address is not a valid URL"))?;
    let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match u.scheme() {
        "https" => Ok(()),
        "http" if local => Ok(()),
        _ => Err(Error::invalid("The gateway must use https (http is allowed only on this computer)")),
    }
}

/// Talks to a NEXDROID gateway, which holds the AI provider's key and maps this
/// neutral format to the provider's. The desktop never sees a provider key.
pub struct GatewayPlanner {
    url: String,
    token: String,
    http: reqwest::Client,
}

impl GatewayPlanner {
    pub fn new(url: &str, token: String) -> Result<Self> {
        check_gateway(url)?;
        let http = reqwest::Client::builder().timeout(Duration::from_secs(180)).redirect(reqwest::redirect::Policy::none()).build()?;
        Ok(GatewayPlanner { url: format!("{}/v1/plan", url.trim_end_matches('/')), token, http })
    }
}

#[async_trait]
impl Planner for GatewayPlanner {
    async fn plan(&self, messages: &[Message], tools: &[Tool], context: &str) -> Result<Turn> {
        let r = self.http.post(&self.url).bearer_auth(&self.token).json(&json!({"messages":messages,"tools":tools,"context":context})).send().await?;
        let status = r.status();
        if !status.is_success() {
            let b = r.text().await.unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&b).ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or(b);
            return Err(Error::Command { command: "AI gateway".into(), detail: format!("{status}: {}", clip(&msg, 500)) });
        }
        Ok(r.json().await?)
    }
}

/// Recognises a fixed set of English commands without any AI model or network.
pub struct CommandPlanner;

#[async_trait]
impl Planner for CommandPlanner {
    async fn plan(&self, messages: &[Message], _: &[Tool], _: &str) -> Result<Turn> {
        let Some(at) = messages.iter().rposition(|m| matches!(m, Message::User { .. })) else { return Ok(Turn::default()) };
        let results: Vec<&str> = messages[at..].iter().filter_map(|m| if let Message::Tool { content, .. } = m { Some(content.as_str()) } else { None }).collect();
        if !results.is_empty() {
            return Ok(Turn { text: results.join("\n"), tool_calls: vec![] });
        }
        let Message::User { content } = &messages[at] else { unreachable!() };
        Ok(match parse_command(content) {
            Some((name, arguments)) => Turn { text: String::new(), tool_calls: vec![ToolCall { id: crate::device::new_id(), name: name.into(), arguments }] },
            None => Turn {
                text: "I don't recognise that command. Without an AI gateway I understand fixed commands only, for example: \"list devices\", \"create an Android 15 phone with 4 GB RAM\", \"start\", \"stop\", \"install /path/app.apk\", \"open com.example.app\", \"take a screenshot\", \"why did com.example.app crash\", \"show logs\", \"set resolution to 1080x1920 at 420\", \"network slow\", \"battery 20\". Connect a gateway in Settings for open-ended requests.".into(),
                tool_calls: vec![],
            },
        })
    }
}

fn parse_command(input: &str) -> Option<(&'static str, Value)> {
    let s = input.trim().trim_end_matches(['.', '!', '?']);
    let cap = |re: &str| Regex::new(&format!("(?i){re}")).unwrap().captures(s).map(|c| (0..c.len()).map(|i| c.get(i).map(|m| m.as_str().to_string())).collect::<Vec<_>>());
    let has = |re: &str| cap(re).is_some();
    const PKG: &str = r"([a-z][a-z0-9_]*(?:\.[a-z0-9_]+)+)";
    let pkg = || cap(PKG).and_then(|c| c[1].clone());
    let n = |c: &Option<Vec<Option<String>>>, i: usize| c.as_ref().and_then(|c| c[i].as_ref()?.parse::<i64>().ok());

    if let Some(c) = cap(r"\binstall\s+(?:the\s+)?(?:apk\s+)?[\x22']?(.+?\.apk)[\x22']?$").filter(|_| !has("uninstall")) {
        return Some(("install_apk", json!({"path":c[1]})));
    }
    if has(r"^(create|make|add)\b.*\b(device|phone|tablet)\b") {
        let api = n(&cap(r"android\s+(\d+)"), 1).map(|v| match v { 5 => 21, 6 => 23, 7 => 24, 8 => 26, 9..=11 => v + 19, 12 => 31, _ => v + 20 }).or_else(|| n(&cap(r"api\s+(\d+)"), 1));
        let mut a = json!({"template": if has("tablet") { "tablet" } else { "phone" }});
        if let Some(v) = api {
            a["android_api"] = v.into();
        }
        if let Some(v) = n(&cap(r"(\d+)\s*GB"), 1) {
            a["ram_mb"] = (v * 1024).into();
        }
        return Some(("create_device", a));
    }
    if has(r"\bcrash") {
        return Some(("read_crashes", pkg().map_or(json!({}), |p| json!({"package":p}))));
    }
    if has(r"\bscreenshot\b") {
        return Some(("screenshot", json!({})));
    }
    if has(r"\blogs?\b") {
        return Some(("read_logs", json!({})));
    }
    if let Some(c) = cap(r"(\d{3,4})\s*[x×]\s*(\d{3,4})(?:\D+(\d{3}))?") {
        let d = c[3].as_ref().and_then(|d| d.parse::<i64>().ok()).unwrap_or(420);
        return Some(("set_resolution", json!({"width":c[1].as_ref()?.parse::<i64>().ok()?,"height":c[2].as_ref()?.parse::<i64>().ok()?,"density":d})));
    }
    if has(r"\b(network|internet|wi-?fi)\b|\boffline\b") {
        let p = [("offline|disable", "offline"), ("slow", "slow"), ("latency", "latency"), ("unstable", "unstable"), ("normal|full|wi-?fi|enable", "wifi")];
        return p.iter().find(|(re, _)| has(re)).map(|(_, id)| ("set_network", json!({"profile":id})));
    }
    if let Some(l) = n(&cap(r"battery\D*(\d{1,3})"), 1) {
        return Some(("set_battery", json!({"level":l,"charging":has("charging")})));
    }
    if let Some(p) = pkg() {
        return Some(match () {
            _ if has(r"^(uninstall|remove)\b") => ("uninstall_app", json!({"package":p})),
            _ if has(r"^(clear|erase)\b") => ("clear_app_data", json!({"package":p})),
            _ if has(r"^(open|launch|start|run)\b") => ("launch_app", json!({"package":p})),
            _ if has(r"^(stop|close|kill)\b") => ("stop_app", json!({"package":p})),
            _ => ("app_details", json!({"package":p})),
        });
    }
    if has(r"\b(list|show)\b.*\bapps?\b") {
        return Some(("list_apps", json!({})));
    }
    if has(r"\b(list|show)\b.*\bdevices?\b") {
        return Some(("list_devices", json!({})));
    }
    if has(r"\b(read|what).*\bscreen\b") {
        return Some(("read_screen", json!({})));
    }
    if let Some(c) = cap(r"^(start|boot|stop|shut ?down|delete)(?:\s+(?:the\s+)?(?:device|phone|it))?(?:\s+[\x22']?(.+?)[\x22']?)?$") {
        let v = c[1].as_ref()?.to_lowercase();
        let a = c[2].as_ref().map_or(json!({}), |d| json!({"device":d}));
        return Some((if v == "delete" { "delete_device" } else if v.starts_with('s') && v != "start" { "stop_device" } else { "start_device" }, a));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn built_in_commands() {
        let p = |s: &str| parse_command(s).map(|(n, a)| (n, a));
        assert_eq!(p("Create an Android 15 virtual phone."), Some(("create_device", json!({"template":"phone","android_api":35}))));
        assert_eq!(p("Create another device with 4 GB RAM."), Some(("create_device", json!({"template":"phone","ram_mb":4096}))));
        assert_eq!(p("Install /tmp/My App.apk"), Some(("install_apk", json!({"path":"/tmp/My App.apk"}))));
        assert_eq!(p("Take a screenshot.").unwrap().0, "screenshot");
        assert_eq!(p("Find why dev.x.y crashed"), Some(("read_crashes", json!({"package":"dev.x.y"}))));
        assert_eq!(p("change the resolution to 720x1280 at 320"), Some(("set_resolution", json!({"width":720,"height":1280,"density":320}))));
        assert_eq!(p("stop Work phone"), Some(("stop_device", json!({"device":"Work phone"}))));
        assert_eq!(p("start"), Some(("start_device", json!({}))));
        assert_eq!(p("uninstall com.a.b").unwrap().0, "uninstall_app");
        assert_eq!(p("write me a poem"), None);
    }

    #[test]
    fn gateway_must_be_private() {
        assert!(check_gateway("https://ai.example.com").is_ok() && check_gateway("http://127.0.0.1:8787").is_ok());
        assert!(check_gateway("http://ai.example.com").is_err() && check_gateway("file:///etc").is_err());
    }

    /// Plays back scripted turns and records what the "model" was told.
    struct Script(Mutex<Vec<Turn>>, Mutex<Vec<Message>>);
    #[async_trait]
    impl Planner for Script {
        async fn plan(&self, m: &[Message], _: &[Tool], _: &str) -> Result<Turn> {
            *self.1.lock().unwrap() = m.to_vec();
            Ok(self.0.lock().unwrap().remove(0))
        }
    }
    fn call(id: &str, name: &str, a: Value) -> Turn {
        Turn { text: String::new(), tool_calls: vec![ToolCall { id: id.into(), name: name.into(), arguments: a }] }
    }

    #[tokio::test]
    async fn risky_actions_wait_and_failures_reach_the_model() {
        let t = tempfile::tempdir().unwrap();
        let nx = Nexdroid::open(crate::paths::Paths::at(t.path()).unwrap()).unwrap();
        let img = nx.sdk.component_dir("system-images;android-30;default;x86_64");
        std::fs::create_dir_all(&img).unwrap();
        std::fs::write(img.join("system.img"), b"").unwrap();
        let d = nx.create(crate::device::test_spec()).unwrap();
        let done = || Turn { text: "done".into(), tool_calls: vec![] };
        let s = Script(
            Mutex::new(vec![
                call("1", "delete_device", json!({"device":d.id})),
                done(),
                call("2", "delete_device", json!({"device":d.id})),
                done(),
                call("3", "rm_rf", json!({})),
                call("4", "launch_app", json!({"device":d.id,"package":"a.b"})),
                done(),
            ]),
            Default::default(),
        );
        let a = Assistant::default();
        let r = a.send(&nx, &s, "c", None, "delete it").await.unwrap();
        assert_eq!(r.pending.len(), 1);
        assert!(nx.device(&d.id).is_ok(), "nothing happens before approval");
        a.decide(&nx, &s, "c", None, "1", false).await.unwrap();
        assert!(nx.device(&d.id).is_ok(), "declined");
        assert!(a.decide(&nx, &s, "c", None, "1", true).await.is_err(), "a decision cannot be replayed");
        a.send(&nx, &s, "c", None, "really delete it").await.unwrap();
        a.decide(&nx, &s, "c", None, "2", true).await.unwrap();
        assert!(nx.device(&d.id).is_err(), "approved");
        a.send(&nx, &s, "c", None, "go on").await.unwrap();
        let told = s.1.lock().unwrap().clone();
        let results: Vec<_> = told.iter().filter_map(|m| if let Message::Tool { ok, content, .. } = m { Some((*ok, content.clone())) } else { None }).collect();
        assert!(!results[2].0 && results[2].1.contains("Failed"));
        assert!(!results[3].0 && results[3].1.contains("No device named"));
        assert_eq!(nx.store.audit_log(10).unwrap().iter().filter(|e| e.actor == "assistant").count(), 4);
    }
}
