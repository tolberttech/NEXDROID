import { open } from "@tauri-apps/plugin-dialog";
import { Archive, Copy, FolderInput, MonitorSmartphone, Pencil, Play, Plus, Square, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { type Camera, type Device, type HostReport, type ImageInfo, type Spec, type Template, call, mb, specOf, toError } from "../api";
import { Confirm, Modal, StateTag, useApp } from "../ctx";

const idle = (d: Device) => d.state.status === "stopped" || d.state.status === "failed";

export function Devices() {
  const { devices, loaded, start, act, go, refresh, toast } = useApp();
  const [form, setForm] = useState<Device | "new" | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [del, setDel] = useState<Device | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [group, setGroup] = useState("");
  const groups = [...new Set(devices.map((d) => d.group).filter(Boolean))].sort();
  const shown = devices.filter((d) => !group || d.group === group);
  const chosen = shown.filter((d) => picked.has(d.id));
  const work = async (what: string, p: Promise<unknown>, done: string) => { setBusy(what); await act(p, done); setBusy(null); refresh(); };
  const restore = async () => {
    const f = await open({ filters: [{ name: "NEXDROID backup", extensions: ["nexdroid"] }] });
    if (typeof f === "string") work("Restoring the backup", call("restore_device", { file: f }), "Restored as a new device");
  };
  return (
    <div className="page">
      <div className="head">
        <div><h1>Devices</h1><p className="dim">Each device has its own storage, network and Android configuration.</p></div>
        <div className="row">
          <button className="b" onClick={restore}><FolderInput size={16} />Restore backup</button>
          <button className="b primary" onClick={() => setForm("new")}><Plus size={16} />Create device</button>
        </div>
      </div>
      {busy && <div className="note"><span className="tag busy warn">Working</span> {busy}. Large disks can take a minute.</div>}
      {devices.length > 1 && (
        <div className="row">
          {groups.length > 0 && <select aria-label="Group" value={group} onChange={(e) => setGroup(e.target.value)}><option value="">All groups</option>{groups.map((g) => <option key={g}>{g}</option>)}</select>}
          <button className="b" onClick={() => setPicked(chosen.length === shown.length ? new Set() : new Set(shown.map((d) => d.id)))}>{chosen.length === shown.length ? "Select none" : "Select all"}</button>
          {chosen.length > 0 && <>
            {/* One after the other, so each start sees the memory the previous one took. */}
            <button className="b" disabled={!chosen.some(idle)} onClick={async () => { for (const d of chosen.filter(idle)) if (!(await start(d))) break; }}><Play size={15} />Start {chosen.filter(idle).length}</button>
            <button className="b" disabled={chosen.every(idle)} onClick={() => Promise.all(chosen.filter((d) => !idle(d)).map((d) => act(call("stop_device", { id: d.id }))))}><Square size={14} />Stop {chosen.filter((d) => !idle(d)).length}</button>
          </>}
        </div>
      )}
      {loaded && !devices.length && <div className="card empty"><h2>No devices yet</h2><p className="dim">Pick a template and an Android version to create one.</p><button className="b primary" onClick={() => setForm("new")}><Plus size={16} />Create device</button></div>}
      <div className="cards">
        {shown.map((d) => (
          <article key={d.id} className="card stack">
            <div className="row between">
              <label className="c"><input type="checkbox" aria-label={`Select ${d.name}`} checked={picked.has(d.id)} onChange={() => setPicked((s) => { const n = new Set(s); if (!n.delete(d.id)) n.add(d.id); return n; })} /><h3>{d.name}</h3></label>
              <StateTag d={d} />
            </div>
            <div className="dim small">
              <p>Android {d.android} (API {d.api}, {d.abi})</p>
              <p>{d.cores} cores, {mb(d.ram_mb)} memory, {mb(d.storage_mb)} storage</p>
              <p>{d.width} × {d.height}, {d.density} dpi{d.group && `, group ${d.group}`}</p>
            </div>
            {d.state.status === "failed" && <div className="note bad small">{d.state.reason}</div>}
            {!d.image_installed && <div className="note warn small">Its Android image is not installed. Add it in Settings.</div>}
            {d.state.status === "running" && d.isolation.status === "unavailable" && <div className="note warn small"><strong>Not isolated from this computer</strong>{d.isolation.reason}</div>}
            {d.state.status === "running" && d.isolation.status === "disabled_by_user" && <div className="note warn small">Apps in this device can reach services on this computer.</div>}
            <div className="row">
              {idle(d) ? <button className="b primary" disabled={!d.image_installed} onClick={async () => { if (await start(d)) go("workspace", d.id); }}><Play size={15} />Start</button>
                : <><button className="b primary" onClick={() => go("workspace", d.id)}><MonitorSmartphone size={15} />Open</button>
                  <button className="b" disabled={d.state.status === "stopping"} onClick={async () => { const r = await act(call<string>("stop_device", { id: d.id })); if (r) toast(`${d.name}: ${r}`); }}><Square size={14} />Stop</button></>}
              {idle(d) && <>
                <button className="b icon" title="Edit" aria-label="Edit" onClick={() => setForm(d)}><Pencil size={15} /></button>
                <button className="b icon" title="Clone" aria-label="Clone" disabled={!!busy} onClick={() => work(`Cloning ${d.name}`, call("clone_device", { id: d.id, name: `${d.name} copy`.slice(0, 60) }), "Device cloned")}><Copy size={15} /></button>
                <button className="b icon" title="Back up" aria-label="Back up" disabled={!!busy} onClick={() => work(`Backing up ${d.name}`, call<string>("backup_device", { id: d.id }).then((p) => call("open_output", { path: p, reveal: true })), "Backup saved")}><Archive size={15} /></button>
                <button className="b icon danger" title="Delete" aria-label="Delete" onClick={() => setDel(d)}><Trash2 size={15} /></button>
              </>}
            </div>
          </article>
        ))}
      </div>
      {form && <DeviceForm device={form === "new" ? null : form} onClose={() => setForm(null)} />}
      {del && <Confirm title={`Delete "${del.name}"?`} text="Its apps, files and snapshots are erased from this computer. Back it up first if you may need them." action="Delete device" onDone={(y) => { if (y) act(call("delete_device", { id: del.id }), `Deleted ${del.name}`).then(refresh); setDel(null); }} />}
    </div>
  );
}

const CAMERAS: [Camera, string][] = [["emulated", "Test pattern"], ["webcam", "This computer's webcam"], ["none", "None"]];

function DeviceForm({ device, onClose }: { device: Device | null; onClose: () => void }) {
  const { refresh, go } = useApp();
  const [templates, setTemplates] = useState<Template[]>([]);
  const [images, setImages] = useState<[string, ImageInfo][] | null>(null);
  const [host, setHost] = useState<HostReport | null>(null);
  const [tpl, setTpl] = useState(device ? "" : "phone");
  const [err, setErr] = useState<string | null>(null);
  const [s, setS] = useState<Spec>(device ? specOf(device) : {
    name: "", image: "", cores: 4, ram_mb: 4096, storage_mb: 8192, width: 1080, height: 2400, density: 420, gpu: "auto", model: "",
    audio: true, microphone: false, camera_back: "emulated", camera_front: "emulated", group: "", allow_host_access: false,
  });
  const set = <K extends keyof Spec>(k: K, v: Spec[K]) => setS((x) => ({ ...x, [k]: v }));
  const apply = (t: Template) => { setTpl(t.id); setS((x) => ({ ...x, cores: t.cores, ram_mb: t.ram_mb, storage_mb: t.storage_mb, width: t.width, height: t.height, density: t.density })); };
  useEffect(() => {
    call<Template[]>("templates").then(setTemplates);
    call<[string, ImageInfo][]>("images").then((i) => { setImages(i); if (!device && i[0]) set("image", i[0][0]); });
    call<HostReport>("host_report").then(setHost);
  }, []);
  const used = !!device?.last_started;
  const num = (k: "cores" | "ram_mb" | "storage_mb" | "width" | "height" | "density", label: string, step = 1, disabled = false) => (
    <label className="f">{label}<input type="number" step={step} value={s[k] || ""} disabled={disabled} onChange={(e) => { setTpl(""); set(k, Number(e.target.value)); }} /></label>
  );
  const image = images?.find(([p]) => p === s.image)?.[1];
  const ram = Math.max(s.ram_mb, image?.min_ram_mb ?? 0);
  const save = async () => {
    const t = templates.find((x) => x.id === tpl);
    const spec = { ...s, name: s.name.trim() || `${t?.name ?? "Device"}` };
    try { await (device ? call("update_device", { id: device.id, spec }) : call("create_device", { spec })); await refresh(); onClose(); } catch (e) { setErr(toError(e).message); }
  };
  if (images && !images.length) return <Modal title="Add an Android version first" onClose={onClose}><p>Devices need an Android system image. You can download one from Google in Settings.</p><div className="row"><button className="b primary" onClick={() => { onClose(); go("settings"); }}>Open Settings</button><button className="b" onClick={onClose}>Cancel</button></div></Modal>;
  return (
    <Modal title={device ? `Edit ${device.name}` : "Create device"} onClose={onClose}>
      {!device && <div className="picks">{templates.map((t) => <button key={t.id} type="button" aria-pressed={tpl === t.id} onClick={() => apply(t)}><strong>{t.name}</strong><div className="dim small">{t.description}</div></button>)}</div>}
      <div className="fields">
        <label className="f">Name<input value={s.name} maxLength={60} placeholder={templates.find((t) => t.id === tpl)?.name ?? "Device"} onChange={(e) => set("name", e.target.value)} /></label>
        <label className="f">Android version<select value={s.image} disabled={used} onChange={(e) => set("image", e.target.value)}>{images?.map(([p, i]) => <option key={p} value={p}>Android {i.android}, API {i.api}{i.tag !== "default" ? " (Google APIs)" : ""}</option>)}</select></label>
      </div>
      <div className="fields">{num("cores", "CPU cores")}{num("ram_mb", "Memory (MB)", 512)}{num("storage_mb", "Storage (MB)", 1024, used)}</div>
      <div className="fields">{num("width", "Width (px)")}{num("height", "Height (px)")}{num("density", "Density (dpi)")}</div>
      {used && <p className="dim small">Android version and storage size are fixed after the first start.</p>}
      {image && s.ram_mb < image.min_ram_mb && <p className="dim small">Android {image.android} needs at least {mb(image.min_ram_mb)} of memory, so the device will get that much.</p>}
      {host && ram + 512 > host.ram_available_mb && <div className="note warn small">This computer has {mb(host.ram_available_mb)} of memory free right now, less than this device needs.</div>}
      {host && s.cores > host.cores && <div className="note warn small">This computer has only {host.cores} logical cores.</div>}
      <details>
        <summary>Hardware and access</summary>
        <div className="stack" style={{ marginTop: 12 }}>
          <div className="fields">
            <label className="f">Graphics<select value={s.gpu} onChange={(e) => set("gpu", e.target.value as Spec["gpu"])}><option value="auto">Automatic</option><option value="host">This computer's GPU</option><option value="software">Software (slow, most compatible)</option></select></label>
            <label className="f">Back camera<select value={s.camera_back} onChange={(e) => set("camera_back", e.target.value as Camera)}>{[...CAMERAS, ["virtual_scene", "Virtual 3D room"] as const].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
            <label className="f">Front camera<select value={s.camera_front} onChange={(e) => set("camera_front", e.target.value as Camera)}>{CAMERAS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
            <label className="f">Group<input value={s.group} maxLength={60} onChange={(e) => set("group", e.target.value)} /></label>
          </div>
          <label className="c"><input type="checkbox" checked={s.audio} onChange={(e) => set("audio", e.target.checked)} />Play sound on this computer</label>
          <label className="c"><input type="checkbox" checked={s.microphone} onChange={(e) => set("microphone", e.target.checked)} />Let apps hear this computer's microphone</label>
          <label className="c"><input type="checkbox" checked={s.allow_host_access} onChange={(e) => set("allow_host_access", e.target.checked)} /><span>Let apps reach services on this computer through 10.0.2.2<span className="dim small" style={{ display: "block" }}>Useful for testing against a local server. It also lets every app in this device reach ADB, and through it your other devices. Leave off for apps you don't trust.</span></span></label>
        </div>
      </details>
      {err && <div className="note bad" role="alert">{err}</div>}
      <div className="row" style={{ justifyContent: "flex-end" }}><button className="b" onClick={onClose}>Cancel</button><button className="b primary" disabled={!s.image} onClick={save}>{device ? "Save changes" : "Create device"}</button></div>
    </Modal>
  );
}
