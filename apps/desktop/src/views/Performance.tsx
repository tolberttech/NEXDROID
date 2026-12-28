import { useEffect, useRef, useState } from "react";
import { mb } from "../api";
import { StateTag, useApp } from "../ctx";
import { Meter, useUsage } from "./Home";

const KEEP = 60;
function Spark({ data, max, label }: { data: number[]; max: number; label: string }) {
  if (data.length < 2) return <p className="dim small">Collecting data</p>;
  const pts = data.map((v, i) => `${(100 * (i + KEEP - data.length)) / (KEEP - 1)},${39 - (Math.min(v, max) / max) * 38}`).join(" ");
  return <svg viewBox="0 0 100 40" preserveAspectRatio="none" width="100%" height="64" role="img" aria-label={label}><line x1="0" x2="100" y1="39" y2="39" stroke="var(--line)" vectorEffect="non-scaling-stroke" /><polyline points={pts} fill="none" stroke="var(--accent)" strokeWidth="2" vectorEffect="non-scaling-stroke" strokeLinejoin="round" /></svg>;
}

export function Performance() {
  const { devices } = useApp();
  const live = devices.filter((d) => d.state.status !== "stopped" && d.state.status !== "failed");
  const u = useUsage(live.map((d) => d.id));
  const hist = useRef(new Map<string, number[]>());
  const [, tick] = useState(0);
  useEffect(() => {
    if (!u) return;
    const push = (k: string, v: number) => hist.current.set(k, [...(hist.current.get(k) ?? []), v].slice(-KEEP));
    push("host", u.cpu);
    for (const [id, x] of Object.entries(u.devices)) push(id, x.cpu);
    tick((n) => n + 1);
  }, [u]);
  const promised = live.reduce((s, d) => s + d.ram_mb, 0);
  return (
    <div className="page">
      <div><h1>Performance</h1><p className="dim">Measured from the operating system every two seconds, over the last two minutes.</p></div>
      {u && promised > u.memory_total_mb * 0.75 && <div className="note warn"><strong>Running devices may use up to {mb(promised)} of this computer's {mb(u.memory_total_mb)}</strong>Stop a device if the computer slows down.</div>}
      {u && <div className="grid2">
        <section className="card stack"><h2>Computer processor</h2><div className="stat"><b>{Math.round(u.cpu)}%</b></div><Spark data={hist.current.get("host") ?? []} max={100} label="Processor use over time" /></section>
        <section className="card stack"><h2>Computer memory</h2><div className="stat"><b>{mb(u.memory_mb)}</b> <span className="dim">of {mb(u.memory_total_mb)}</span></div><Meter label="In use" value={u.memory_mb} max={u.memory_total_mb} text={`${Math.round((100 * u.memory_mb) / u.memory_total_mb)}%`} />
          <p className="small dim">GPU use is not shown: there is no reliable way to read it on every system NEXDROID supports.</p></section>
      </div>}
      <h2 style={{ margin: 0 }}>Devices</h2>
      {!live.length ? <div className="card empty"><p className="dim">Start a device to see what it uses.</p></div> : <div className="cards">{live.map((d) => { const x = u?.devices[d.id]; return (
        <section key={d.id} className="card stack"><div className="row between"><h3>{d.name}</h3><StateTag d={d} /></div>
          {x && <><Spark data={hist.current.get(d.id) ?? []} max={d.cores * 100} label={`${d.name} processor use over time`} />
            <Meter label={`Processor, ${d.cores} cores`} value={x.cpu} max={d.cores * 100} text={`${Math.round(x.cpu / d.cores)}%`} />
            <Meter label="Memory on this computer" value={x.memory_mb} max={d.ram_mb} text={`${mb(x.memory_mb)} for ${mb(d.ram_mb)}`} />
            <p className="small dim">{mb(x.disk_mb)} on disk</p></>}
        </section>); })}</div>}
    </div>
  );
}
