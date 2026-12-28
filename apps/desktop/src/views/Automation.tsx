import { open } from "@tauri-apps/plugin-dialog";
import { ArrowDown, ArrowUp, Play, Plus, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { type Report, type Step, type StepResult, type Workflow, call } from "../api";
import { DevicePicker, StateTag, useApp, useNexEvent } from "../ctx";

type Field = [name: string, label: string, type: "text" | "number" | "apk" | "key"];
const STEPS: Record<string, { label: string; fields: Field[]; init?: Record<string, unknown> }> = {
  start_device: { label: "Start device", fields: [] },
  install_apk: { label: "Install APK", fields: [["path", "APK file", "apk"]], init: { path: "" } },
  launch_app: { label: "Open app", fields: [["package", "Package", "text"]], init: { package: "" } },
  stop_app: { label: "Force stop app", fields: [["package", "Package", "text"]], init: { package: "" } },
  clear_app: { label: "Clear app data", fields: [["package", "Package", "text"]], init: { package: "" } },
  tap_text: { label: "Tap text", fields: [["text", "Visible text", "text"]], init: { text: "" } },
  tap: { label: "Tap position", fields: [["x", "X", "number"], ["y", "Y", "number"]], init: { x: 100, y: 100 } },
  swipe: { label: "Swipe", fields: [["x1", "From X", "number"], ["y1", "From Y", "number"], ["x2", "To X", "number"], ["y2", "To Y", "number"], ["ms", "ms", "number"]], init: { x1: 300, y1: 1200, x2: 300, y2: 400, ms: 300 } },
  type_text: { label: "Type text", fields: [["text", "Text", "text"]], init: { text: "" } },
  press_key: { label: "Press key", fields: [["key", "Key", "key"]], init: { key: "back" } },
  wait: { label: "Wait", fields: [["ms", "Milliseconds", "number"]], init: { ms: 1000 } },
  wait_for_text: { label: "Wait for text", fields: [["text", "Text", "text"], ["seconds", "Seconds at most", "number"]], init: { text: "", seconds: 30 } },
  assert_text: { label: "Expect text", fields: [["text", "Text", "text"]], init: { text: "" } },
  assert_no_text: { label: "Expect text absent", fields: [["text", "Text", "text"]], init: { text: "" } },
  assert_app_running: { label: "Expect app running", fields: [["package", "Package", "text"]], init: { package: "" } },
  assert_no_crash: { label: "Expect no crash", fields: [["package", "Package", "text"]], init: { package: "" } },
  screenshot: { label: "Take screenshot", fields: [["name", "Name", "text"]], init: { name: "screen" } },
  instrument: { label: "Run app's own tests", fields: [["component", "Test component", "text"]], init: { component: "com.example.test/androidx.test.runner.AndroidJUnitRunner" } },
  if_text: { label: "If text is visible", fields: [["text", "Text", "text"]], init: { text: "", then: [], else: [] } },
  stop_device: { label: "Stop device", fields: [] },
};
const KEYS = ["home", "back", "recents", "enter", "tab", "delete", "up", "down", "left", "right", "escape", "wake"];
const make = (kind: string): Step => ({ do: kind, ...structuredClone(STEPS[kind].init ?? {}) });

export function Automation() {
  const { act, selected, toast } = useApp();
  const [flows, setFlows] = useState<Workflow[]>([]);
  const [reports, setReports] = useState<Report[]>([]);
  const [wf, setWf] = useState<Workflow | null>(null);
  const [live, setLive] = useState<StepResult[] | null>(null);
  const [view, setView] = useState<Report | null>(null);
  const load = useCallback(() => { call<Workflow[]>("workflows").then(setFlows).catch(() => {}); call<Report[]>("reports").then(setReports).catch(() => {}); }, []);
  useEffect(load, [load]);
  useNexEvent((e) => { if (e.type === "run_step") setLive((l) => (l ? [...l, e.step] : l)); });
  const save = async () => { const s = wf && (await act(call<Workflow>("save_workflow", { workflow: wf }), "Workflow saved")); if (s) { setWf(s); load(); } };
  const run = async () => {
    if (!wf || !selected) return;
    setView(null); setLive([]);
    const r = await act(call<Report>("run_workflow", { workflow: wf, id: selected.id }));
    setLive(null);
    if (r) { setView(r); toast(`${r.workflow} ${r.passed ? "passed" : "failed"}`, r.passed ? "info" : "warn"); }
    load();
  };
  return (
    <div className="page">
      <div className="head">
        <div><h1>Automation</h1><p className="dim">Build repeatable tests. Every result comes from the device itself.</p></div>
        <div className="row"><DevicePicker />{selected && <StateTag d={selected} />}<button className="b primary" onClick={() => { setWf({ id: "", name: "New workflow", steps: [make("start_device")], repeat: 1 }); setView(null); }}><Plus size={16} />New workflow</button></div>
      </div>
      {wf && (
        <div className="card stack">
          <div className="row between">
            <div className="row"><input aria-label="Workflow name" value={wf.name} onChange={(e) => setWf({ ...wf, name: e.target.value })} style={{ fontWeight: 600 }} /><label className="row small">Repeat<input type="number" min={1} max={100} value={wf.repeat} style={{ width: 70 }} onChange={(e) => setWf({ ...wf, repeat: Number(e.target.value) })} />times</label></div>
            <div className="row"><button className="b" onClick={() => setWf(null)}>Close</button><button className="b" onClick={save}>Save</button><button className="b primary" disabled={!selected || !!live} onClick={run}><Play size={15} />{live ? "Running" : `Run on ${selected?.name ?? "device"}`}</button></div>
          </div>
          <Steps steps={wf.steps} onChange={(steps) => setWf({ ...wf, steps })} />
        </div>
      )}
      {live && <div className="card stack"><h2>Running now</h2><Results steps={live} /><p className="tag warn busy">Working on step {live.length + 1}</p></div>}
      {view && <div className="card stack"><div className="row between"><h2 style={{ margin: 0 }}>{view.workflow} on {view.device_name}, Android {view.android}</h2><span className={`tag ${view.passed ? "ok" : "bad"}`}>{view.passed ? "Passed" : "Failed"}</span></div><Results steps={view.steps} /><div className="row"><button className="b" onClick={() => act(call("open_output", { path: `${view.dir}/report.html`, reveal: false }))}>Open report</button><button className="b" onClick={() => act(call("open_output", { path: `${view.dir}/junit.xml`, reveal: true }))}>Show files</button></div></div>}
      <div className="grid2">
        <section className="card"><h2>Saved workflows</h2>{flows.length ? <table><tbody>{flows.map((f) => <tr key={f.id}><td><button className="link" onClick={() => { setWf(f); setView(null); }}>{f.name}</button><div className="dim small">{f.steps.length} steps</div></td><td className="n"><button className="b icon danger" aria-label={`Delete ${f.name}`} onClick={() => act(call("delete_workflow", { id: f.id })).then(load)}><Trash2 size={15} /></button></td></tr>)}</tbody></table> : <p className="dim">Workflows you save appear here.</p>}</section>
        <section className="card"><h2>Run history</h2>{reports.length ? <div className="scroll"><table><tbody>{reports.map((r) => <tr key={r.id}><td><button className="link" onClick={() => setView(r)}>{r.workflow}</button><div className="dim small">{r.device_name}, {new Date(r.started).toLocaleString()}</div></td><td className="n"><span className={`tag ${r.passed ? "ok" : "bad"}`}>{r.passed ? "Passed" : "Failed"}</span></td></tr>)}</tbody></table></div> : <p className="dim">No runs yet.</p>}</section>
      </div>
    </div>
  );
}

function Results({ steps }: { steps: StepResult[] }) {
  return <table><tbody>{steps.map((s) => <tr key={s.index}><td style={{ paddingLeft: 10 + s.depth * 20 }}><span className={`tag ${s.passed ? "ok" : "bad"}`}>{s.passed ? "Passed" : "Failed"}</span></td><td>{s.title}<div className="dim small">{s.detail}</div>{s.artifact && <Shot path={s.artifact} />}</td><td className="n dim">{(s.ms / 1000).toFixed(1)} s</td></tr>)}</tbody></table>;
}
function Shot({ path }: { path: string }) {
  const [u, setU] = useState("");
  useEffect(() => { let url = ""; call<ArrayBuffer>("media_file", { path }).then((b) => { url = URL.createObjectURL(new Blob([b], { type: "image/png" })); setU(url); }).catch(() => {}); return () => URL.revokeObjectURL(url); }, [path]);
  return u ? <img src={u} alt="Screenshot from this step" style={{ maxHeight: 220, marginTop: 6, borderRadius: 6 }} /> : null;
}

function Steps({ steps, onChange, depth = 0 }: { steps: Step[]; onChange: (s: Step[]) => void; depth?: number }) {
  const set = (i: number, p: Partial<Step>) => onChange(steps.map((s, j) => (j === i ? { ...s, ...p } : s)));
  const move = (i: number, by: number) => { const n = [...steps]; [n[i], n[i + by]] = [n[i + by], n[i]]; onChange(n); };
  return <div>
    {steps.map((s, i) => (
      <div key={i}>
        <div className="step">
          <span className="dim">{i + 1}</span>
          <select aria-label="Action" value={s.do} onChange={(e) => onChange(steps.map((x, j) => (j === i ? make(e.target.value) : x)))}>{Object.entries(STEPS).filter(([k]) => depth < 3 || k !== "if_text").map(([k, v]) => <option key={k} value={k}>{v.label}</option>)}</select>
          <div className="row">
            {STEPS[s.do].fields.map(([k, label, type]) => type === "key" ? <select key={k} aria-label={label} value={String(s[k])} onChange={(e) => set(i, { [k]: e.target.value })}>{KEYS.map((x) => <option key={x}>{x}</option>)}</select>
              : type === "apk" ? <button key={k} className="b" onClick={async () => { const f = await open({ filters: [{ name: "Android app", extensions: ["apk"] }] }); if (typeof f === "string") set(i, { [k]: f }); }}>{String(s[k]).split(/[\\/]/).pop() || "Choose APK"}</button>
              : <input key={k} aria-label={label} title={label} placeholder={label} type={type} style={{ width: type === "number" ? 90 : 210 }} value={String(s[k] ?? "")} onChange={(e) => set(i, { [k]: type === "number" ? Number(e.target.value) : e.target.value })} />)}
            <label className="row small dim" title="Extra attempts if this step fails">Retries<input type="number" min={0} max={10} style={{ width: 56 }} value={s.retries ?? 0} onChange={(e) => set(i, { retries: Number(e.target.value) })} /></label>
            <label className="row small dim"><input type="checkbox" checked={!!s.continue_on_error} onChange={(e) => set(i, { continue_on_error: e.target.checked })} />Go on if it fails</label>
          </div>
          <div className="row" style={{ flexWrap: "nowrap" }}>
            <button className="b icon" aria-label="Move up" disabled={!i} onClick={() => move(i, -1)}><ArrowUp size={14} /></button>
            <button className="b icon" aria-label="Move down" disabled={i === steps.length - 1} onClick={() => move(i, 1)}><ArrowDown size={14} /></button>
            <button className="b icon danger" aria-label="Remove step" onClick={() => onChange(steps.filter((_, j) => j !== i))}><Trash2 size={14} /></button>
          </div>
        </div>
        {s.do === "if_text" && (["then", "else"] as const).map((k) => <div key={k} className="nest"><p className="small dim">{k === "then" ? "When it is visible" : "Otherwise"}</p><Steps depth={depth + 1} steps={s[k] ?? []} onChange={(n) => set(i, { [k]: n })} /></div>)}
      </div>
    ))}
    <button className="b" style={{ marginTop: 10 }} onClick={() => onChange([...steps, make("tap_text")])}><Plus size={15} />Add step</button>
  </div>;
}
