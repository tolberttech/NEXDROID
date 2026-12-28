import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { PackagePlus, Play } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { type ApkInfo, type Device, type Package, type PackageDetails, bytes, call } from "../api";
import { Confirm, DevicePicker, Modal, NeedsRunning, useApp } from "../ctx";

const short = (p: string) => p.replace(/^android\.permission\./, "");

export function useDrop(on: (paths: string[]) => void) {
  const [over, setOver] = useState(false);
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop") { setOver(false); on(e.payload.paths); } else setOver(e.payload.type !== "leave");
    });
    return () => { un.then((u) => u()); };
  }, [on]);
  return over;
}

export const Apps = () => (
  <div className="page">
    <div className="head"><div><h1>Apps</h1><p className="dim">Install, inspect and remove Android apps.</p></div><DevicePicker /></div>
    <NeedsRunning>{(d) => <AppList key={d.id} d={d} />}</NeedsRunning>
  </div>
);

function AppList({ d }: { d: Device }) {
  const { act, go } = useApp();
  const [all, setAll] = useState<Package[] | null>(null);
  const [system, setSystem] = useState(false);
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<string | null>(null);
  const [apk, setApk] = useState<{ path: string; info: ApkInfo } | null>(null);
  const load = useCallback(() => act(call<Package[]>("packages", { id: d.id })).then((p) => p && setAll(p)), [act, d.id]);
  useEffect(() => { load(); }, [load]);
  const inspect = useCallback(async (path: string) => { const info = await act(call<ApkInfo>("inspect_apk", { path })); if (info) setApk({ path, info }); }, [act]);
  const over = useDrop(useCallback((p: string[]) => { const f = p.find((x) => /\.apk$/i.test(x)); if (f) inspect(f); }, [inspect]));
  const pick = async () => { const f = await open({ filters: [{ name: "Android app", extensions: ["apk"] }] }); if (typeof f === "string") inspect(f); };
  const shown = all?.filter((p) => (system || !p.system) && p.name.toLowerCase().includes(q.toLowerCase()));
  return <>
    <div className="row">
      <button className="b primary" onClick={pick}><PackagePlus size={16} />Install APK</button>
      <input type="search" aria-label="Search apps" placeholder="Search package names" value={q} onChange={(e) => setQ(e.target.value)} />
      <label className="c"><input type="checkbox" checked={system} onChange={(e) => setSystem(e.target.checked)} />Show system apps</label>
      <span className="dim small">You can also drop an APK file onto this window.</span>
    </div>
    {over && <div className="note"><strong>Drop to inspect and install</strong></div>}
    <div className="grid2">
      <div className="card">
        {!shown ? <p className="dim">Loading apps</p> : !shown.length ? <p className="dim">{q ? "No package matches." : "No apps installed yet."}</p> : (
          <div className="scroll"><table><tbody>{shown.map((p) => (
            <tr key={p.name} className={sel === p.name ? "sel" : ""}>
              <td><button className="link" onClick={() => setSel(p.name)}>{p.name}</button>{p.system && <span className="dim small"> system</span>}</td>
              <td className="n"><button className="b" onClick={async () => { if (await act(call("launch_app", { id: d.id, package: p.name }).then(() => true))) go("workspace"); }}><Play size={14} />Open</button></td>
            </tr>))}</tbody></table></div>
        )}
      </div>
      {sel && <Details key={sel} d={d} name={sel} onGone={() => { setSel(null); load(); }} />}
    </div>
    {apk && <Install d={d} {...apk} onClose={(done) => { setApk(null); if (done) { load(); setSel(apk.info.package); } }} />}
  </>;
}

function Install({ d, path, info, onClose }: { d: Device; path: string; info: ApkInfo; onClose: (done: boolean) => void }) {
  const { act } = useApp();
  const [grant, setGrant] = useState(false);
  const [busy, setBusy] = useState(false);
  return (
    <Modal title={`Install ${info.package}?`} onClose={() => !busy && onClose(false)}>
      <p className="dim small">Version {info.version_name} ({info.version_code}), {bytes(info.size)}, needs API {info.min_sdk} or newer{info.debuggable && ", debuggable build"}</p>
      {info.sensitive.length > 0 && <div className="note warn"><strong>Asks for sensitive access</strong>{info.sensitive.map(short).join(", ")}</div>}
      <p className="small dim">{info.abis.length ? `Native code for ${info.abis.join(", ")}` : "No native code; runs on any processor"}</p>
      <p className="mono small" style={{ overflowWrap: "anywhere" }}>SHA-256 {info.sha256}</p>
      <p className="small">NEXDROID does not scan for malware. Compare the checksum with the publisher's if you are unsure about the source.</p>
      <label className="c"><input type="checkbox" checked={grant} onChange={(e) => setGrant(e.target.checked)} />Grant all permissions now, without asking in the app</label>
      <div className="row" style={{ justifyContent: "flex-end" }}>
        <button className="b" disabled={busy} onClick={() => onClose(false)}>Cancel</button>
        <button className="b primary" disabled={busy} onClick={async () => { setBusy(true); const r = await act(call<ApkInfo>("install_apk", { id: d.id, path, grant }), `Installed ${info.package}`); setBusy(false); if (r) onClose(true); }}>{busy ? "Installing" : `Install on ${d.name}`}</button>
      </div>
    </Modal>
  );
}

function Details({ d, name, onGone }: { d: Device; name: string; onGone: () => void }) {
  const { act, go } = useApp();
  const [p, setP] = useState<PackageDetails | null>(null);
  const [ask, setAsk] = useState<"clear" | "uninstall" | null>(null);
  const load = useCallback(() => act(call<PackageDetails>("package_details", { id: d.id, package: name })).then(setP), [act, d.id, name]);
  useEffect(() => { load(); }, [load]);
  if (!p) return <div className="card dim">Loading details</div>;
  const args = { id: d.id, package: name };
  return (
    <div className="card stack">
      <div className="row between"><h2 style={{ margin: 0, overflowWrap: "anywhere" }}>{name}</h2>{p.running && <span className="tag ok">Running</span>}</div>
      <p className="small dim">Version {p.version_name} ({p.version_code}). Targets API {p.target_sdk}, needs API {p.min_sdk}. Installed {p.installed}.</p>
      <div className="row">
        <button className="b" onClick={async () => { if (await act(call("launch_app", args).then(() => true))) go("workspace"); }}>Open</button>
        <button className="b" disabled={!p.running} onClick={() => act(call("stop_app", args)).then(load)}>Force stop</button>
        <button className="b" onClick={async () => { const dir = await open({ directory: true }); if (typeof dir === "string") act(call("export_apk", { ...args, dir }), "APK exported"); }}>Export APK</button>
        <button className="b danger" onClick={() => setAsk("clear")}>Clear data</button>
        <button className="b danger" onClick={() => setAsk("uninstall")}>Uninstall</button>
      </div>
      <h3>Permissions</h3>
      {p.permissions.length ? <div className="scroll" style={{ maxHeight: 320 }}><table><tbody>{p.permissions.map((x) => (
        <tr key={x.name}><td className="small">{short(x.name)}</td><td className="n">{x.runtime
          ? <label className="c" style={{ justifyContent: "flex-end" }}><input type="checkbox" checked={!!x.granted} onChange={(e) => act(call("set_permission", { ...args, permission: x.name, grant: e.target.checked })).then(load)} />Allowed</label>
          : <span className="dim small">{x.granted ? "Granted at install" : x.granted === false ? "Denied" : "Not granted"}</span>}</td></tr>))}</tbody></table></div> : <p className="dim small">This app requests no permissions.</p>}
      {ask && <Confirm title={ask === "clear" ? `Clear data of ${name}?` : `Uninstall ${name}?`} text={ask === "clear" ? "Its accounts, settings and files on this device are erased." : "The app and its data are removed from this device."} action={ask === "clear" ? "Clear data" : "Uninstall"}
        onDone={async (y) => { const a = ask; setAsk(null); if (y && (await act(call(a === "clear" ? "clear_app" : "uninstall_app", args).then(() => true), a === "clear" ? "Data cleared" : "Uninstalled"))) a === "clear" ? load() : onGone(); }} />}
    </div>
  );
}
