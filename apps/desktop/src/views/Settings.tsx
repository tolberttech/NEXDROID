import { open } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useState } from "react";
import { type AuditEntry, type Catalog, type Component, type HostReport, type Settings as Cfg, type Setup, call, mb, toError } from "../api";
import { Modal, useApp, useNexEvent } from "../ctx";

const TABS = ["Android components", "This computer", "AI assistant", "Activity record", "About"] as const;

export function Settings() {
  const [tab, setTab] = useState<(typeof TABS)[number]>(TABS[0]);
  return (
    <div className="page">
      <h1>Settings</h1>
      <div className="tabs" role="tablist">{TABS.map((t) => <button key={t} role="tab" aria-selected={tab === t} onClick={() => setTab(t)}>{t}</button>)}</div>
      {tab === TABS[0] ? <Components /> : tab === TABS[1] ? <Host /> : tab === TABS[2] ? <Ai /> : tab === TABS[3] ? <Audit /> : <About />}
    </div>
  );
}

// Outlives the page, so progress is still shown after navigating away.
const jobs = new Map<string, { stage: string; pct: number }>();

function Components() {
  const { act, toast } = useApp();
  const [cat, setCat] = useState<Catalog | null>(null);
  const [setup, setSetup] = useState<Setup | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [ask, setAsk] = useState<{ license: string; items: Component[] } | null>(null);
  const [, tick] = useState(0);
  const load = useCallback(() => {
    setErr(null);
    call<Setup>("setup_status").then(setSetup);
    call<Catalog>("catalog").then(setCat).catch((e) => setErr(toError(e).message));
  }, []);
  useEffect(load, [load]);
  useNexEvent((e) => {
    if (e.type === "install") { jobs.set(e.component, { stage: e.stage, pct: e.total ? Math.round((100 * e.done) / e.total) : 0 }); tick((n) => n + 1); }
    if (e.type === "install_done") { jobs.delete(e.component); e.error ? toast(e.error, "bad") : toast("Component installed"); load(); }
  });
  const install = async (items: Component[], accepted = false) => {
    const need = items.find((i) => !cat?.licenses.find((l) => l.id === i.license)?.accepted);
    if (need && !accepted) return setAsk({ license: need.license, items });
    for (const i of items) { jobs.set(i.path, { stage: "download", pct: 0 }); tick((n) => n + 1); await call("install_component", { path: i.path }).catch(() => {}); }
  };
  const row = (c: Component) => {
    const j = jobs.get(c.path);
    return <tr key={c.path}><td>{c.name}<div className="dim small">{c.image && `needs ${mb(c.image.min_ram_mb)} memory, `}revision {c.revision}</div></td><td className="n">{mb(c.size / 1048576)}</td><td className="n">{j ? <span className="tag warn busy">{{ download: `Downloading ${j.pct}%`, verify: "Checking", extract: "Unpacking" }[j.stage]}</span> : c.installed ? <span className="row" style={{ justifyContent: "flex-end" }}><span className="tag ok">Installed</span>{c.image && <button className="b danger" onClick={() => act(call("remove_image", { path: c.path }), "Removed").then(load)}>Remove</button>}</span> : <button className="b" onClick={() => install([c])}>Install</button>}</td></tr>;
  };
  const tools = cat?.components.filter((c) => !c.image) ?? [], images = cat?.components.filter((c) => c.image) ?? [];
  const missing = tools.filter((t) => !t.installed);
  const license = cat?.licenses.find((l) => l.id === ask?.license);
  return <>
    <p className="dim">These parts are downloaded from Google and checked against Google's published checksums. NEXDROID does not include them. Images with the Play Store are not offered, because they contain Google Mobile Services.</p>
    {err && <div className="note bad row between"><div><strong>The component list could not be loaded</strong>{err}</div><button className="b" onClick={load}>Try again</button></div>}
    {!cat && !err && <p className="dim">Loading the component list from Google</p>}
    {cat && <>
      <section className="card"><div className="row between"><h2>Required tools</h2>{missing.length > 1 && <button className="b primary" onClick={() => install(missing)}>Install all</button>}</div><table><tbody>{tools.map(row)}</tbody></table></section>
      <section className="card"><h2>Android versions</h2><div className="scroll"><table><tbody>{images.map(row)}</tbody></table></div></section>
    </>}
    <section className="card stack"><h2 style={{ margin: 0 }}>Android SDK folder</h2><p className="mono">{setup?.sdk}</p><p className="dim small">Already use Android Studio? Choose its SDK folder to share downloads. The change applies the next time NEXDROID starts.</p>
      <div className="row"><button className="b" onClick={async () => { const dir = await open({ directory: true }); if (typeof dir === "string") { const s = await call<Cfg>("settings"); act(call("save_settings", { settings: { ...s, sdk_dir: dir } }), "Restart NEXDROID to use this folder"); } }}>Choose folder</button><button className="b" onClick={async () => { const s = await call<Cfg>("settings"); act(call("save_settings", { settings: { ...s, sdk_dir: null } }), "Restart NEXDROID to use its own folder"); }}>Use NEXDROID's own</button></div></section>
    {ask && license && <Modal title="Google's licence" onClose={() => setAsk(null)}>
      <p>You need to accept this agreement with Google to download these parts.</p>
      <div className="term" tabIndex={0} style={{ maxHeight: "46vh" }}>{license.text.trim()}</div>
      <div className="row" style={{ justifyContent: "flex-end" }}><button className="b" onClick={() => setAsk(null)}>Cancel</button><button className="b primary" onClick={async () => { const a = ask; if (await act(call("accept_license", { id: a.license }).then(() => true))) { setAsk(null); setCat({ ...cat!, licenses: cat!.licenses.map((l) => (l.id === a.license ? { ...l, accepted: true } : l)) }); install(a.items, true); } }}>I accept, install</button></div>
    </Modal>}
  </>;
}

function Host() {
  const [h, setH] = useState<HostReport | null>(null);
  const load = () => { setH(null); call<HostReport>("host_report").then(setH); };
  useEffect(load, []);
  if (!h) return <p className="dim">Checking this computer</p>;
  return <div className="stack">
    <div className="row between"><p className="dim">{h.os}. Runs {h.native_abi} Android images.</p><button className="b" onClick={load}>Check again</button></div>
    {h.checks.map((c) => <div key={c.id} className="card row between top"><div><h3>{c.label}</h3><p>{c.detail}</p>{c.fix && <p className="dim small">{c.fix}</p>}</div><span className={`tag ${{ ok: "ok", warn: "warn", fail: "bad" }[c.status]}`}>{{ ok: "Ready", warn: "Limited", fail: "Problem" }[c.status]}</span></div>)}
  </div>;
}

function Ai() {
  const { act } = useApp();
  const [cfg, setCfg] = useState<Cfg | null>(null);
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  useEffect(() => { call<Cfg>("settings").then((c) => { setCfg(c); setUrl(c.gateway_url ?? ""); }); }, []);
  if (!cfg) return null;
  return <form className="card stack" onSubmit={async (e) => {
    e.preventDefault();
    if (token && !(await act(call("set_gateway_token", { token }).then(() => true)))) return;
    const s = { ...cfg, gateway_url: url.trim() || null };
    if (await act(call("save_settings", { settings: s }).then(() => true), s.gateway_url ? "AI gateway saved" : "Using built-in commands only")) { setCfg(s); setToken(""); }
  }}>
    <h2 style={{ margin: 0 }}>AI gateway</h2>
    <p>The assistant uses an AI model through a gateway that you or your organisation run. Your AI provider key stays on that server and is never stored here. Without a gateway, the assistant understands a fixed set of commands.</p>
    <label className="f">Gateway address<input value={url} placeholder="https://nexdroid-ai.example.com" onChange={(e) => setUrl(e.target.value)} /></label>
    <label className="f">Access token<input type="password" autoComplete="off" value={token} placeholder="Leave empty to keep the stored one" onChange={(e) => setToken(e.target.value)} /></label>
    <p className="dim small">The token goes into this computer's keychain. When a gateway is set, your messages and the app names, screen text and logs the assistant reads are sent to it and to its AI provider.</p>
    <div className="row"><button className="b primary">Save</button><button type="button" className="b danger" onClick={() => act(call("set_gateway_token", { token: "" }), "Stored token removed")}>Remove stored token</button></div>
  </form>;
}

function Audit() {
  const [a, setA] = useState<AuditEntry[]>([]);
  useEffect(() => { call<AuditEntry[]>("audit_log", { limit: 300 }).then(setA).catch(() => {}); }, []);
  return <div className="card"><p className="dim small">Security-relevant actions by you and the assistant. Entries stay on this computer and cannot be edited here.</p>{a.length ? <div className="scroll"><table><thead><tr><th>Time</th><th>By</th><th>Action</th><th>Target</th><th>Result</th></tr></thead><tbody>{a.map((e) => <tr key={e.id}><td className="small">{new Date(e.at).toLocaleString()}</td><td>{e.actor === "user" ? "You" : "Assistant"}</td><td>{e.action.replace(/_/g, " ")}</td><td className="small mono">{e.target}</td><td><span className={`tag ${e.outcome === "ok" ? "ok" : "bad"}`} title={e.detail}>{e.outcome}</span></td></tr>)}</tbody></table></div> : <p>No entries yet.</p>}</div>;
}

const About = () => <div className="card stack">
  <h2 style={{ margin: 0 }}>NEXDROID 0.1.0</h2>
  <p>NEXDROID runs Android with the Android Emulator, which you download from Google under Google's licence.</p>
  <p className="dim small">NEXDROID is not affiliated with, certified by or endorsed by Google. Android is a trademark of Google LLC. Devices do not include Google Mobile Services or the Play Store. NEXDROID's own code is under the MIT licence. Licences of the open-source parts are listed in THIRD_PARTY_NOTICES.md.</p>
</div>;
