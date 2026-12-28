import { listen } from "@tauri-apps/api/event";
import { type ReactNode, createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { type AppError, type Device, type NexEvent, type StartOptions, call, toError } from "./api";

export type View = "home" | "devices" | "workspace" | "apps" | "files" | "lab" | "automation" | "assistant" | "performance" | "settings";
interface Toast { id: number; level: "info" | "warn" | "bad"; text: string; hint?: string | null }
export interface Activity { at: Date; level: Toast["level"]; text: string }

interface Ctx {
  devices: Device[];
  loaded: boolean;
  selected: Device | null;
  select: (id: string) => void;
  view: View;
  go: (v: View, device?: string) => void;
  refresh: () => Promise<void>;
  toast: (text: string, level?: Toast["level"], hint?: string | null) => void;
  /** Runs an action, showing any failure to the user. Returns null on failure. */
  act: <T>(p: Promise<T>, done?: string) => Promise<T | null>;
  start: (d: Device, o?: StartOptions) => Promise<boolean>;
  activity: Activity[];
}
const C = createContext<Ctx>(null!);
export const useApp = () => useContext(C);

export function useNexEvent(f: (e: NexEvent) => void) {
  const ref = useRef(f);
  ref.current = f;
  useEffect(() => {
    const un = listen<NexEvent>("nexdroid", (e) => ref.current(e.payload));
    return () => { un.then((u) => u()); };
  }, []);
}

export function AppProvider({ children }: { children: ReactNode }) {
  const [devices, setDevices] = useState<Device[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [sel, setSel] = useState<string | null>(() => localStorage.getItem("device"));
  const [view, setView] = useState<View>("home");
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [activity, setActivity] = useState<Activity[]>([]);
  const [slow, setSlow] = useState<{ device: Device; options: StartOptions; error: AppError } | null>(null);
  const seq = useRef(0);

  const dismiss = (id: number) => setToasts((t) => t.filter((x) => x.id !== id));
  const toast = useCallback((text: string, level: Toast["level"] = "info", hint?: string | null) => {
    const id = ++seq.current;
    setToasts((t) => [...t.slice(-3), { id, level, text, hint }]);
    setActivity((a) => [{ at: new Date(), level, text }, ...a].slice(0, 100));
    if (level !== "bad") setTimeout(() => dismiss(id), 6000); // errors stay until read
  }, []);
  const refresh = useCallback(async () => {
    try { setDevices(await call<Device[]>("devices")); setLoaded(true); } catch (e) { toast(toError(e).message, "bad"); }
  }, [toast]);

  useEffect(() => { refresh(); const t = setInterval(refresh, 4000); return () => clearInterval(t); }, [refresh]);
  useNexEvent((e) => {
    if (e.type === "devices_changed") refresh();
    if (e.type === "device_state") {
      setDevices((d) => d.map((x) => (x.id === e.id ? { ...x, state: e.state } : x)));
      if (e.state.status === "failed") toast(e.state.reason, "bad");
      refresh();
    }
    if (e.type === "device_note") toast(`${devices.find((d) => d.id === e.id)?.name ?? "Device"}: ${e.message}`, e.level === "warn" ? "warn" : "info");
  });

  const select = useCallback((id: string) => { localStorage.setItem("device", id); setSel(id); }, []);
  const go = useCallback((v: View, d?: string) => { if (d) select(d); setView(v); }, [select]);
  const act = useCallback(async <T,>(p: Promise<T>, done?: string) => {
    try { const r = await p; if (done) toast(done); return r; } catch (e) { const x = toError(e); toast(x.message, "bad", x.hint); return null; }
  }, [toast]);
  const start = useCallback(async (d: Device, options: StartOptions = {}) => {
    try { await call("start_device", { id: d.id, options }); return true; } catch (e) {
      const x = toError(e);
      // A refusal the user may knowingly override; everything else is an error.
      if (x.kind === "host" && /virtualization|memory/.test(x.message)) setSlow({ device: d, options, error: x });
      else toast(x.message, "bad", x.hint);
      return false;
    }
  }, [toast]);

  const selected = devices.find((d) => d.id === sel) ?? devices[0] ?? null;
  const value = useMemo(() => ({ devices, loaded, selected, select, view, go, refresh, toast, act, start, activity }), [devices, loaded, selected, select, view, go, refresh, toast, act, start, activity]);
  const memory = slow ? /memory/.test(slow.error.message) : false;
  return (
    <C.Provider value={value}>
      {children}
      <div className="toasts" role="status">
        {toasts.map((t) => (
          <div key={t.id} className={`toast ${t.level}`}>
            <div>{t.text}{t.hint && <p className="dim small">{t.hint}</p>}</div>
            <button className="link" aria-label="Dismiss" onClick={() => dismiss(t.id)}>✕</button>
          </div>
        ))}
      </div>
      {slow && (
        <Modal title={memory ? "Not enough free memory" : "Hardware virtualization is off"} onClose={() => setSlow(null)}>
          <p>{slow.error.message}</p>
          <p className="dim">{slow.error.hint}</p>
          {!memory && <p>In software mode Android runs for real, but starting can take several minutes and apps respond slowly.</p>}
          <div className="row" style={{ justifyContent: "flex-end" }}>
            <button className="b" onClick={() => setSlow(null)}>Cancel</button>
            <button className="b primary" onClick={() => { const s = slow; setSlow(null); start(s.device, { ...s.options, ...(memory ? { ignore_resources: true } : { allow_software_cpu: true }) }); }}>
              {memory ? "Start anyway" : "Start in software mode"}
            </button>
          </div>
        </Modal>
      )}
    </C.Provider>
  );
}

export function Modal({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (!ref.current?.open) ref.current?.showModal(); }, []);
  return (
    <dialog ref={ref} aria-label={title} onCancel={(e) => { e.preventDefault(); onClose(); }}>
      <div className="stack"><h2 style={{ margin: 0 }}>{title}</h2>{children}</div>
    </dialog>
  );
}

export function Confirm({ title, text, action, onDone }: { title: string; text: string; action: string; onDone: (yes: boolean) => void }) {
  return (
    <Modal title={title} onClose={() => onDone(false)}>
      <p>{text}</p>
      <div className="row" style={{ justifyContent: "flex-end" }}>
        <button className="b" autoFocus onClick={() => onDone(false)}>Cancel</button>
        <button className="b danger" onClick={() => onDone(true)}>{action}</button>
      </div>
    </Modal>
  );
}

export function StateTag({ d }: { d: Device }) {
  const s = d.state;
  if (s.status === "booting") {
    const sec = Math.max(0, Math.round(Date.now() / 1000 - s.since));
    return <span className="tag warn busy">Booting {sec >= 60 ? `${Math.floor(sec / 60)} min` : `${sec} s`}</span>;
  }
  const m = { stopped: ["", "Stopped"], starting: ["warn busy", "Starting"], running: ["ok", "Running"], stopping: ["warn busy", "Stopping"], failed: ["bad", "Failed"] } as const;
  const [c, t] = m[s.status];
  return <span className={`tag ${c}`} title={s.status === "failed" ? s.reason : undefined}>{t}</span>;
}

/** Picks the device a page works on, and explains when it is not usable yet. */
export function DevicePicker() {
  const { devices, selected, select } = useApp();
  if (!devices.length) return null;
  return (
    <select aria-label="Device" value={selected?.id ?? ""} onChange={(e) => select(e.target.value)}>
      {devices.map((d) => <option key={d.id} value={d.id}>{d.name}, Android {d.android} ({d.state.status})</option>)}
    </select>
  );
}
export function NeedsRunning({ children }: { children: (d: Device) => ReactNode }) {
  const { selected, start, go } = useApp();
  if (!selected) return <div className="card empty"><h2>No device yet</h2><p className="dim">Create an Android device to use this page.</p><button className="b primary" onClick={() => go("devices")}>Go to devices</button></div>;
  if (selected.state.status !== "running") {
    const idle = selected.state.status === "stopped" || selected.state.status === "failed";
    return (
      <div className="card empty">
        <StateTag d={selected} />
        <p className="dim">{idle ? `Start "${selected.name}" to use this page.` : "This page opens when Android has finished starting."}</p>
        {idle && <button className="b primary" onClick={() => start(selected)}>Start device</button>}
      </div>
    );
  }
  return <>{children(selected)}</>;
}
