import { getCurrentWindow } from "@tauri-apps/api/window";
import { Camera, Circle, Expand, Keyboard, PanelRight, RotateCw, Square, Triangle, Video } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { type Snapshot, call, mb } from "../api";
import { Confirm, DevicePicker, StateTag, useApp } from "../ctx";
import { type Binding, type Keymap, emptyKeymap, keyName } from "../lib/keymap";
import { Screen, type Stats } from "./Screen";

export function Workspace() {
  const { selected: d, start, act, toast, go } = useApp();
  const [panel, setPanel] = useState<"controls" | "keys" | null>("controls");
  const [turns, setTurns] = useState(0);
  const [rec, setRec] = useState<string | null>(null);
  const [stats, setStats] = useState<Stats | null>(null);
  const [full, setFull] = useState(false);
  const [profile, setProfile] = useState("Default");
  const [map, setMap] = useState<Keymap>(emptyKeymap);
  const [sel, setSel] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => { call<Keymap | null>("keymap", { name: profile }).then((m) => setMap({ ...emptyKeymap, ...m })).catch(() => {}); setSel(null); }, [profile]);
  const saveMap = (m: Keymap) => { setMap(m); act(call("save_keymap", { name: profile, map: m })); };
  const fullscreen = useCallback(async (on: boolean) => { await getCurrentWindow().setFullscreen(on); setFull(on); }, []);
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === "F11") { e.preventDefault(); fullscreen(!full); } };
    addEventListener("keydown", k);
    return () => removeEventListener("keydown", k);
  }, [full, fullscreen]);

  if (!d) return <div className="page"><div className="card empty"><h2>No device yet</h2><button className="b primary" onClick={() => go("devices")}>Create a device</button></div></div>;
  const running = d.state.status === "running";
  const press = (key: string) => act(call("input", { id: d.id, event: { kind: "key_press", key } }));
  const shot = async () => { const p = await act(call<string>("screenshot", { id: d.id }), "Screenshot saved"); if (p) act(call("open_output", { path: p, reveal: true })); };
  const record = async () => {
    if (rec) { setRec(null); const p = await act(call<string>("stop_recording", { id: rec }), "Recording saved"); if (p) act(call("open_output", { path: p, reveal: true })); }
    else if ((await act(call("start_recording", { id: d.id }).then(() => true)))) { setRec(d.id); toast("Recording picture and sound. It stops by itself after an hour."); }
  };
  const mapping = panel === "keys";
  return (
    <div className="workspace" ref={root}>
      <div className="wbar">
        <DevicePicker /><StateTag d={d} />
        {running && stats && <span className="dim small mono">{Math.round(stats.fps)} fps, {stats.width}×{stats.height}</span>}
        <div className="grow" />
        {running && <>
          <button className="b icon" title="Back (Esc)" aria-label="Back" onClick={() => press("GoBack")}><Triangle size={15} style={{ transform: "rotate(-90deg)" }} /></button>
          <button className="b icon" title="Home" aria-label="Home" onClick={() => press("GoHome")}><Circle size={15} /></button>
          <button className="b icon" title="Recent apps" aria-label="Recent apps" onClick={() => press("AppSwitch")}><Square size={14} /></button>
          <button className="b icon" title="Rotate" aria-label="Rotate" onClick={() => { const t = (turns + 1) % 4; setTurns(t); act(call("rotate", { id: d.id, turns: t })); }}><RotateCw size={16} /></button>
          <button className="b icon" title="Screenshot" aria-label="Screenshot" onClick={shot}><Camera size={16} /></button>
          <button className={`b icon ${rec ? "on danger" : ""}`} title={rec ? "Stop recording" : "Record screen"} aria-label={rec ? "Stop recording" : "Record screen"} onClick={record}><Video size={16} /></button>
          <button className={`b icon ${mapping ? "on" : ""}`} title="Key mapping" aria-label="Key mapping" aria-pressed={mapping} onClick={() => setPanel(mapping ? null : "keys")}><Keyboard size={16} /></button>
          <button className="b icon" title="Full screen (F11)" aria-label="Full screen" onClick={() => fullscreen(!full)}><Expand size={16} /></button>
          <button className={`b icon ${panel === "controls" ? "on" : ""}`} title="Controls" aria-label="Controls" aria-pressed={panel === "controls"} onClick={() => setPanel(panel === "controls" ? null : "controls")}><PanelRight size={16} /></button>
          <button className="b" onClick={() => act(call("restart_device", { id: d.id, options: { allow_software_cpu: true } }))}>Restart</button>
        </>}
        {d.state.status !== "stopped" && d.state.status !== "failed" && <button className="b danger" disabled={d.state.status === "stopping"} onClick={() => act(call("stop_device", { id: d.id }))}>Stop</button>}
      </div>
      <div className={`wbody ${running && panel ? "" : "solo"}`}>
        <div className="stage">
          {running || d.state.status === "booting" ? (
            <Screen key={d.id} device={d} keymap={map} mapping={mapping} onStats={setStats}>
              {mapping && <Pins map={map} sel={sel} onSel={setSel} onChange={setMap} onDone={saveMap} />}
            </Screen>
          ) : (
            <div className="wait">
              {d.state.status === "failed" ? <p>{d.state.reason}</p> : d.state.status === "stopped" ? <p>"{d.name}" is switched off.</p> : <p>{d.state.status === "stopping" ? "Android is shutting down." : "Starting the virtual machine."}</p>}
              {(d.state.status === "stopped" || d.state.status === "failed") && <button className="b primary" onClick={() => start(d)}>Start device</button>}
            </div>
          )}
        </div>
        {running && panel === "controls" && <Controls key={d.id} id={d.id} />}
        {running && panel === "keys" && <KeyPanel map={map} sel={sel} onSel={setSel} onChange={saveMap} profile={profile} onProfile={setProfile} device={d.id} />}
      </div>
    </div>
  );
}

function Pins({ map, sel, onSel, onChange, onDone }: { map: Keymap; sel: string | null; onSel: (id: string) => void; onChange: (m: Keymap) => void; onDone: (m: Keymap) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const latest = useRef(map);
  latest.current = map;
  const drag = (b: Binding) => (e: React.PointerEvent) => {
    e.preventDefault();
    onSel(b.id);
    const move = (p: PointerEvent) => {
      const r = box.current!.getBoundingClientRect();
      const c = (v: number) => Math.min(1, Math.max(0, v));
      latest.current = { ...latest.current, bindings: latest.current.bindings.map((x) => (x.id === b.id ? { ...x, x: c((p.clientX - r.left) / r.width), y: c((p.clientY - r.top) / r.height) } : x)) };
      onChange(latest.current);
    };
    const up = () => { removeEventListener("pointermove", move); removeEventListener("pointerup", up); onDone(latest.current); };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
  };
  return (
    <div className="overlay" ref={box}>
      {map.bindings.map((b) => (
        <button key={b.id} className={`pin ${b.kind} ${sel === b.id ? "sel" : ""}`} onPointerDown={drag(b)} onFocus={() => onSel(b.id)}
          style={{ left: `${b.x * 100}%`, top: `${b.y * 100}%`, ...(b.kind === "stick" ? { width: `${b.radius * 200}%`, height: "auto", aspectRatio: "1" } : {}) }}>
          {b.kind === "stick" ? `${keyName(b.up)}${keyName(b.left)}${keyName(b.down)}${keyName(b.right)}` : keyName(b.key)}
        </button>
      ))}
    </div>
  );
}

function KeyField({ label, value, onChange }: { label: string; value: string; onChange: (v: string) => void }) {
  const [wait, setWait] = useState(false);
  useEffect(() => {
    if (!wait) return;
    const done = (v: string) => { onChange(v); setWait(false); };
    const k = (e: KeyboardEvent) => { e.preventDefault(); e.stopPropagation(); e.code === "Escape" ? setWait(false) : done(e.code); };
    const m = (e: MouseEvent) => { if (e.button) { e.preventDefault(); done(`Mouse${e.button}`); } };
    const t = setInterval(() => { const i = navigator.getGamepads?.().find((g) => g)?.buttons.findIndex((b) => b.pressed) ?? -1; if (i >= 0) done(`Pad${i}`); }, 50);
    addEventListener("keydown", k, true);
    addEventListener("mousedown", m, true);
    return () => { removeEventListener("keydown", k, true); removeEventListener("mousedown", m, true); clearInterval(t); };
  }, [wait]);
  return <div className="row between"><span className="small">{label}</span><button className={`b ${wait ? "on" : ""}`} onClick={() => setWait(true)}>{wait ? "Press a key or button" : keyName(value)}</button></div>;
}

function KeyPanel({ map, sel, onSel, onChange, profile, onProfile, device }: { map: Keymap; sel: string | null; onSel: (s: string | null) => void; onChange: (m: Keymap) => void; profile: string; onProfile: (p: string) => void; device: string }) {
  const [apps, setApps] = useState<string[]>([]);
  useEffect(() => { call<{ name: string; system: boolean }[]>("packages", { id: device }).then((p) => setApps(p.filter((x) => !x.system).map((x) => x.name))).catch(() => {}); }, [device]);
  const b = map.bindings.find((x) => x.id === sel);
  const add = (n: Record<string, unknown>) => { const id = crypto.randomUUID(); onChange({ ...map, enabled: true, bindings: [...map.bindings, { id, x: 0.5, y: 0.5, ...n } as Binding] }); onSel(id); };
  const edit = (p: Partial<Binding>) => onChange({ ...map, bindings: map.bindings.map((x) => (x.id === sel ? ({ ...x, ...p } as Binding) : x)) });
  return (
    <aside className="panel">
      <section>
        <h3>Key mapping</h3>
        <label className="f">Profile<select value={profile} onChange={(e) => onProfile(e.target.value)}>{["Default", ...apps].map((a) => <option key={a}>{a}</option>)}</select></label>
        <label className="c"><input type="checkbox" checked={map.enabled} onChange={(e) => onChange({ ...map, enabled: e.target.checked })} />Use this mapping when the editor is closed</label>
      </section>
      <section>
        <h3>Add a control</h3>
        <div className="row">
          <button className="b" onClick={() => add({ kind: "tap", key: "Space" })}>Tap</button>
          <button className="b" onClick={() => add({ kind: "swipe", key: "KeyE", dx: 0, dy: -0.2, ms: 150 })}>Swipe</button>
          <button className="b" onClick={() => add({ kind: "stick", up: "KeyW", left: "KeyA", down: "KeyS", right: "KeyD", pad: "left", radius: 0.12, x: 0.25, y: 0.75 })}>Joystick</button>
        </div>
        <p className="dim small">Drag a control onto the game's button. Keys pressed together touch the screen together.</p>
      </section>
      {b && (
        <section>
          <h3>Selected control</h3>
          {b.kind === "stick" ? <>
            <KeyField label="Up" value={b.up} onChange={(up) => edit({ up })} /><KeyField label="Left" value={b.left} onChange={(left) => edit({ left })} />
            <KeyField label="Down" value={b.down} onChange={(down) => edit({ down })} /><KeyField label="Right" value={b.right} onChange={(right) => edit({ right })} />
            <label className="f">Controller stick<select value={b.pad ?? ""} onChange={(e) => edit({ pad: (e.target.value || null) as "left" | "right" | null })}><option value="left">Left</option><option value="right">Right</option><option value="">None</option></select></label>
            <label className="f">Size<input type="range" min={0.04} max={0.3} step={0.01} value={b.radius} onChange={(e) => edit({ radius: Number(e.target.value) })} /></label>
          </> : <KeyField label="Key" value={b.key} onChange={(key) => edit({ key })} />}
          {b.kind === "swipe" && <>
            <label className="f">Direction<select value={Math.abs(b.dx) > Math.abs(b.dy) ? (b.dx > 0 ? "right" : "left") : b.dy > 0 ? "down" : "up"} onChange={(e) => edit({ up: { dx: 0, dy: -0.2 }, down: { dx: 0, dy: 0.2 }, left: { dx: -0.3, dy: 0 }, right: { dx: 0.3, dy: 0 } }[e.target.value as "up"])}>{["up", "down", "left", "right"].map((x) => <option key={x}>{x}</option>)}</select></label>
            <label className="f">Duration: {b.ms} ms<input type="range" min={50} max={800} step={10} value={b.ms} onChange={(e) => edit({ ms: Number(e.target.value) })} /></label>
          </>}
          <button className="b danger" onClick={() => { onChange({ ...map, bindings: map.bindings.filter((x) => x.id !== sel) }); onSel(null); }}>Remove control</button>
        </section>
      )}
      <section>
        <h3>Display</h3>
        <label className="f">Frame rate limit<select value={map.fps} onChange={(e) => onChange({ ...map, fps: Number(e.target.value) })}>{[30, 60, 90, 120].map((f) => <option key={f} value={f}>{f} fps</option>)}</select></label>
        <label className="f">Picture resolution<select value={map.width} onChange={(e) => onChange({ ...map, width: Number(e.target.value) })}><option value={0}>Match window</option><option value={640}>640 (fastest)</option><option value={1280}>1280</option><option value={1920}>1920</option><option value={4096}>Device resolution</option></select></label>
      </section>
    </aside>
  );
}

function Controls({ id }: { id: string }) {
  const { act, selected: d } = useApp();
  const [nets, setNets] = useState<{ id: string; name: string }[]>([]);
  const [net, setNet] = useState("wifi");
  const [custom, setCustom] = useState({ up: 1000, down: 5000, min: 50, max: 100 });
  const [bat, setBat] = useState({ level: 100, charging: true });
  const [gps, setGps] = useState({ lat: "", lon: "" });
  const [tilt, setTilt] = useState({ x: 0, y: 0, z: 0 });
  const [light, setLight] = useState(100);
  const [snaps, setSnaps] = useState<Snapshot[]>([]);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState("");
  const [ask, setAsk] = useState<{ op: "load" | "delete"; name: string } | null>(null);
  const load = useCallback(() => call<Snapshot[]>("snapshots", { id }).then(setSnaps).catch(() => {}), [id]);
  useEffect(() => { call<typeof nets>("networks").then(setNets); load(); }, [load]);
  const battery = (b: typeof bat) => { setBat(b); act(call("set_battery", { id, ...b })); };
  const orient = (t: typeof tilt) => { setTilt(t); act(call("set_orientation", { id, ...t })); };
  const snap = async (what: string, cmd: string, n: string, done: string) => { setBusy(what); await act(call(cmd, { id, name: n }), done); setBusy(""); load(); };
  return (
    <aside className="panel">
      <section>
        <h3>Snapshots</h3>
        {busy && <p className="tag warn busy">{busy}</p>}
        {snaps.map((s) => (
          <div key={s.id} className="row between">
            <span className="small">{s.id}<span className="dim"> {mb(s.size / 1048576)}</span></span>
            <span className="row"><button className="b" disabled={!!busy || !s.compatible} onClick={() => setAsk({ op: "load", name: s.id })}>Restore</button><button className="b danger" disabled={!!busy} onClick={() => setAsk({ op: "delete", name: s.id })}>Delete</button></span>
          </div>
        ))}
        <form className="row" onSubmit={(e) => { e.preventDefault(); if (name) { snap("Saving", "save_snapshot", name, `Saved snapshot ${name}`); setName(""); } }}>
          <input aria-label="Snapshot name" placeholder="before-update" pattern="[A-Za-z0-9_][A-Za-z0-9_.\-]*" maxLength={40} value={name} onChange={(e) => setName(e.target.value)} style={{ flex: 1 }} />
          <button className="b" disabled={!!busy || !name}>Save</button>
        </form>
      </section>
      <section>
        <h3>Network <span className="dim small">emulated</span></h3>
        <select aria-label="Network profile" value={net} onChange={(e) => { setNet(e.target.value); if (e.target.value !== "custom") act(call("set_network", { id, profile: e.target.value })); }}>
          {nets.map((n) => <option key={n.id} value={n.id}>{n.name}</option>)}<option value="custom">Custom</option>
        </select>
        {net === "custom" && <>
          <div className="fields">
            {(["up", "down", "min", "max"] as const).map((k) => <label key={k} className="f">{{ up: "Up (kbit/s)", down: "Down (kbit/s)", min: "Delay min (ms)", max: "Delay max (ms)" }[k]}<input type="number" min={0} value={custom[k]} onChange={(e) => setCustom({ ...custom, [k]: Number(e.target.value) })} /></label>)}
          </div>
          <button className="b" onClick={() => act(call("shape_network", { id, up: custom.up, down: custom.down, delayMin: custom.min, delayMax: custom.max }), "Network limits applied")}>Apply</button>
        </>}
      </section>
      <section>
        <h3>Battery <span className="dim small">simulated</span></h3>
        <label className="f">{bat.level}%<input type="range" min={0} max={100} value={bat.level} onChange={(e) => setBat({ ...bat, level: Number(e.target.value) })} onPointerUp={() => battery(bat)} onKeyUp={() => battery(bat)} /></label>
        <label className="c"><input type="checkbox" checked={bat.charging} onChange={(e) => battery({ ...bat, charging: e.target.checked })} />Charging</label>
      </section>
      <section>
        <h3>Location <span className="dim small">simulated</span></h3>
        <div className="fields"><label className="f">Latitude<input inputMode="decimal" placeholder="37.4220" value={gps.lat} onChange={(e) => setGps({ ...gps, lat: e.target.value })} /></label><label className="f">Longitude<input inputMode="decimal" placeholder="-122.0841" value={gps.lon} onChange={(e) => setGps({ ...gps, lon: e.target.value })} /></label></div>
        <button className="b" disabled={!gps.lat.trim() || !gps.lon.trim() || !(Math.abs(Number(gps.lat)) <= 90 && Math.abs(Number(gps.lon)) <= 180)} onClick={() => act(call("set_gps", { id, latitude: Number(gps.lat || NaN), longitude: Number(gps.lon || NaN), altitude: 0 }), "Location set")}>Set location</button>
      </section>
      <section>
        <h3>Motion and light <span className="dim small">simulated</span></h3>
        {(["x", "y", "z"] as const).map((a) => <label key={a} className="f">Tilt {a.toUpperCase()}: {tilt[a]}°<input type="range" min={-180} max={180} value={tilt[a]} onChange={(e) => orient({ ...tilt, [a]: Number(e.target.value) })} /></label>)}
        <label className="f">Ambient light: {light} lux<input type="range" min={0} max={40000} step={100} value={light} onChange={(e) => { const v = Number(e.target.value); setLight(v); call("set_sensor", { id, sensor: "light", value: v }).catch(() => {}); }} /></label>
      </section>
      <section>
        <h3>About this device</h3>
        <p className="small dim">CPU and memory: {d?.isolation ? "virtual machine" : ""}. Graphics: {d?.gpu === "software" ? "software rendering" : "this computer's GPU when available"}. Cameras: {d?.camera_back === "webcam" || d?.camera_front === "webcam" ? "real webcam" : "simulated"}. Microphone: {d?.microphone ? "real microphone" : "silent"}.</p>
        <p className="small dim">ADB serial <code>{d?.serial}</code></p>
        <p className="small">{d?.isolation.status === "active" ? "Apps cannot reach services on this computer." : d?.isolation.status === "disabled_by_user" ? "Apps can reach services on this computer (you allowed it)." : d?.isolation.status === "unavailable" ? `Isolation is not active: ${d.isolation.reason}` : "Applying isolation."}</p>
      </section>
      {ask && <Confirm title={ask.op === "load" ? `Restore "${ask.name}"?` : `Delete "${ask.name}"?`} text={ask.op === "load" ? "Everything changed on the device since this snapshot is lost." : "The snapshot cannot be recovered."} action={ask.op === "load" ? "Restore" : "Delete"}
        onDone={(y) => { if (y) ask.op === "load" ? snap("Restoring", "load_snapshot", ask.name, "Snapshot restored") : snap("Deleting", "delete_snapshot", ask.name, "Snapshot deleted"); setAsk(null); }} />}
    </aside>
  );
}
