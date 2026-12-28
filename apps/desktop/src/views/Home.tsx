import { Play, Plus } from "lucide-react";
import { useEffect, useState } from "react";
import { type HostReport, type Setup, type UsageReport, call, mb } from "../api";
import { StateTag, useApp } from "../ctx";

export function useUsage(ids: string[], every = 2000) {
  const [u, setU] = useState<UsageReport | null>(null);
  const key = ids.join();
  useEffect(() => {
    let on = true;
    const f = () => call<UsageReport>("usage", { ids: key ? key.split(",") : [] }).then((r) => on && setU(r)).catch(() => {});
    f();
    const t = setInterval(f, every);
    return () => { on = false; clearInterval(t); };
  }, [key, every]);
  return u;
}

export function Meter({ label, value, max, text }: { label: string; value: number; max: number; text: string }) {
  const p = max > 0 ? Math.min(100, (value / max) * 100) : 0;
  return (
    <div>
      <div className="row between small"><span className="dim">{label}</span><span>{text}</span></div>
      <div className={`meter ${p > 90 ? "hot" : ""}`} role="meter" aria-label={label} aria-valuenow={Math.round(p)} aria-valuemin={0} aria-valuemax={100}><i style={{ width: `${p}%` }} /></div>
    </div>
  );
}

export function Home() {
  const { devices, loaded, go, start, activity } = useApp();
  const running = devices.filter((d) => d.state.status === "running");
  const usage = useUsage(running.map((d) => d.id));
  const [host, setHost] = useState<HostReport | null>(null);
  const [setup, setSetup] = useState<Setup | null>(null);
  useEffect(() => { call<HostReport>("host_report").then(setHost).catch(() => {}); call<Setup>("setup_status").then(setSetup).catch(() => {}); }, []);
  const recent = [...devices].sort((a, b) => (b.last_started ?? "").localeCompare(a.last_started ?? "")).slice(0, 6);
  const ready = setup?.emulator && setup.platform_tools && setup.images > 0;
  const problems = host?.checks.filter((c) => c.status === "fail") ?? [];
  return (
    <div className="page">
      <div className="head">
        <div>
          <h1>{running.length ? `${running.length} device${running.length > 1 ? "s" : ""} running` : "Your Android devices"}</h1>
          <p className="dim">Android, without boundaries.</p>
        </div>
        <button className="b primary" onClick={() => go("devices")} disabled={!ready}><Plus size={16} />Create device</button>
      </div>
      {setup && !ready && (
        <div className="note row between">
          <div><strong>Finish setting up</strong>NEXDROID needs the Android Emulator, platform tools and at least one Android version. They come directly from Google.</div>
          <button className="b primary" onClick={() => go("settings")}>Set up Android</button>
        </div>
      )}
      {problems.map((c) => <div key={c.id} className="note bad"><strong>{c.label}: {c.detail}</strong>{c.fix}</div>)}
      <section>
        <h2>Recently used</h2>
        {loaded && !devices.length ? (
          <div className="card empty"><p className="dim">Devices you create appear here.</p></div>
        ) : (
          <div className="cards">
            {recent.map((d) => (
              <div key={d.id} className="card stack">
                <div className="row between"><h3>{d.name}</h3><StateTag d={d} /></div>
                <p className="dim small">Android {d.android}, {d.cores} cores, {mb(d.ram_mb)}</p>
                {usage?.devices[d.id] && <p className="small">CPU {Math.round(usage.devices[d.id].cpu)}%, memory {mb(usage.devices[d.id].memory_mb)}</p>}
                <div className="row">
                  {d.state.status === "stopped" || d.state.status === "failed"
                    ? <button className="b" onClick={async () => { if (await start(d)) go("workspace", d.id); }}><Play size={15} />Start</button>
                    : <button className="b" onClick={() => go("workspace", d.id)}>Open screen</button>}
                  {d.state.status === "running" && <button className="b" onClick={() => go("apps", d.id)}>Apps</button>}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
      <div className="grid2">
        <section className="card stack">
          <h2>This computer</h2>
          {usage && <>
            <Meter label="Processor" value={usage.cpu} max={100} text={`${Math.round(usage.cpu)}%`} />
            <Meter label="Memory" value={usage.memory_mb} max={usage.memory_total_mb} text={`${mb(usage.memory_mb)} of ${mb(usage.memory_total_mb)}`} />
          </>}
          <p className="small"><span className="dim">Free storage </span>{usage?.disk_free_mb != null ? mb(usage.disk_free_mb) : "unknown"}</p>
          <p className="small"><span className="dim">Graphics </span>{host ? host.gpus.join(", ") || "no GPU detected" : "checking"}</p>
          <p className="small"><span className="dim">Virtualization </span>{host ? host.acceleration.detail : "checking"}</p>
        </section>
        <section className="card">
          <h2>Recent activity</h2>
          {activity.length ? activity.slice(0, 8).map((a, i) => <p key={i} className="small"><span className="dim">{a.at.toLocaleTimeString()} </span>{a.text}</p>) : <p className="dim">Nothing yet in this session.</p>}
        </section>
      </div>
    </div>
  );
}
