import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { type Device, type Process, call, mb } from "../api";
import { DevicePicker, NeedsRunning, useApp, useNexEvent } from "../ctx";

const TABS = ["Log", "Terminal", "Processes", "Crashes", "Network", "Connect"] as const;
type Tab = (typeof TABS)[number];

export function Lab() {
  const [tab, setTab] = useState<Tab>("Log");
  return (
    <div className="page">
      <div className="head"><div><h1>Developer lab</h1><p className="dim">Look inside a running device.</p></div><DevicePicker /></div>
      <div className="tabs" role="tablist">{TABS.map((t) => <button key={t} role="tab" aria-selected={tab === t} onClick={() => setTab(t)}>{t}</button>)}</div>
      <NeedsRunning>{(d) => {
        const T = { Log, Terminal, Processes, Crashes, Network, Connect }[tab];
        return <T key={d.id} d={d} />;
      }}</NeedsRunning>
    </div>
  );
}

const LEVEL = /^\S+ \S+ +\d+ +\d+ ([VDIWEF]) /;

function Log({ d }: { d: Device }) {
  const { act } = useApp();
  const [lines, setLines] = useState<string[]>([]);
  const [level, setLevel] = useState("I");
  const [q, setQ] = useState("");
  const [paused, setPaused] = useState(false);
  const [ended, setEnded] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const begin = useCallback(() => { setLines([]); setEnded(false); act(call("start_log", { id: d.id, filter: `*:${level}` })); }, [act, d.id, level]);
  useEffect(() => { begin(); return () => { call("stop_log", { id: d.id }).catch(() => {}); }; }, [begin, d.id]);
  useNexEvent((e) => {
    if (e.type === "log" && e.id === d.id && !paused) setLines((l) => [...l, ...e.lines].slice(-5000));
    if (e.type === "log_closed" && e.id === d.id) setEnded(true);
  });
  const shown = useMemo(() => { const n = q.toLowerCase(); return lines.filter((l) => l.toLowerCase().includes(n)).slice(-1500); }, [lines, q]);
  useEffect(() => { if (stick.current && box.current) box.current.scrollTop = box.current.scrollHeight; }, [shown]);
  return <div className="stack">
    <div className="row">
      <select aria-label="Lowest level" value={level} onChange={(e) => setLevel(e.target.value)}>{[["V", "Verbose"], ["D", "Debug"], ["I", "Info"], ["W", "Warnings"], ["E", "Errors"]].map(([v, l]) => <option key={v} value={v}>{l} and above</option>)}</select>
      <input type="search" aria-label="Filter log" placeholder="Filter by text" value={q} onChange={(e) => setQ(e.target.value)} />
      <button className="b" onClick={() => setPaused(!paused)}>{paused ? "Resume" : "Pause"}</button>
      <button className="b" onClick={() => setLines([])}>Clear view</button>
      <button className="b" onClick={() => act(navigator.clipboard.writeText(shown.join("\n")), "Log copied")}>Copy</button>
      {ended && <button className="b primary" onClick={begin}>Log ended. Reconnect</button>}
    </div>
    <div ref={box} className="term log" tabIndex={0} aria-label="Device log" style={{ height: "62vh" }} onScroll={(e) => { const b = e.currentTarget; stick.current = b.scrollHeight - b.scrollTop - b.clientHeight < 30; }}>
      {shown.map((l, i) => <div key={i} className={LEVEL.exec(l)?.[1]}>{l}</div>)}
    </div>
  </div>;
}

function Terminal({ d }: { d: Device }) {
  const { act } = useApp();
  const [out, setOut] = useState<{ cmd: string; cwd: string; text: string; err: string; code: number | null }[]>([]);
  const [cmd, setCmd] = useState("");
  const [cwd, setCwd] = useState("/sdcard");
  const [at, setAt] = useState(-1);
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => { end.current?.scrollIntoView({ block: "nearest" }); }, [out]);
  const run = async () => {
    const line = cmd.trim();
    if (!line) return;
    setCmd(""); setAt(-1);
    if (line === "clear") return setOut([]);
    // Each command is its own shell, so a changed folder is carried over.
    const mark = "__nexdroid_cwd__";
    setOut((o) => [...o, { cmd: line, cwd, text: "", err: "", code: null }]);
    const r = await act(call<{ code: number; stdout: string; stderr: string }>("shell", { id: d.id, cwd, line: `${line}\n__c=$?; echo; echo ${mark}$(pwd); exit $__c` }));
    const i = r?.stdout.lastIndexOf(mark) ?? -1;
    if (r && i >= 0) setCwd(r.stdout.slice(i + mark.length).trim() || cwd);
    setOut((o) => [...o.slice(0, -1), { cmd: line, cwd, text: i >= 0 ? r!.stdout.slice(0, i).replace(/\n$/, "") : (r?.stdout ?? ""), err: r?.stderr ?? "No answer", code: r?.code ?? -1 }]);
  };
  const past = out.map((o) => o.cmd);
  return <div className="term" style={{ height: "66vh" }}>
    <p style={{ opacity: 0.7 }}>Commands run as the Android shell user. Interactive programs are not supported.</p>
    {out.map((o, i) => <div key={i}><div><span style={{ color: "#22d3ee" }}>{o.cwd} $</span> {o.cmd}</div>{o.text && <div>{o.text}</div>}{o.err && <div className="e">{o.err}</div>}{o.code === null ? <div>…</div> : o.code !== 0 && <div className="e">exit code {o.code}</div>}</div>)}
    <form ref={end as never} className="row" style={{ flexWrap: "nowrap" }} onSubmit={(e) => { e.preventDefault(); run(); }}>
      <span style={{ color: "#22d3ee", whiteSpace: "nowrap" }}>{cwd} $</span>
      <input aria-label="Command" autoFocus autoComplete="off" autoCapitalize="off" spellCheck={false} value={cmd} onChange={(e) => setCmd(e.target.value)} style={{ flex: 1, background: "none", border: 0, color: "inherit", fontFamily: "inherit", fontSize: "inherit", padding: 0 }}
        onKeyDown={(e) => { const s = e.key === "ArrowUp" ? 1 : e.key === "ArrowDown" ? -1 : 0; if (!s || !past.length) return; e.preventDefault(); const n = Math.min(past.length - 1, Math.max(-1, at + s)); setAt(n); setCmd(n < 0 ? "" : past[past.length - 1 - n]); }} />
    </form>
  </div>;
}

function Processes({ d }: { d: Device }) {
  const [p, setP] = useState<Process[]>([]);
  const [q, setQ] = useState("");
  useEffect(() => { const f = () => call<Process[]>("processes", { id: d.id }).then(setP).catch(() => {}); f(); const t = setInterval(f, 5000); return () => clearInterval(t); }, [d.id]);
  return <div className="card stack">
    <input type="search" aria-label="Filter processes" placeholder="Filter processes" value={q} onChange={(e) => setQ(e.target.value)} />
    <div className="scroll"><table><thead><tr><th className="n">PID</th><th>Name</th><th>User</th><th className="n">Memory</th></tr></thead><tbody>{p.filter((x) => x.name.includes(q)).map((x) => <tr key={x.pid}><td className="n mono">{x.pid}</td><td>{x.name}</td><td className="dim">{x.user}</td><td className="n">{mb(x.rss_kb / 1024)}</td></tr>)}</tbody></table></div>
  </div>;
}

function Text({ d, cmd, empty, label }: { d: Device; cmd: string; empty: string; label: string }) {
  const { act } = useApp();
  const [t, setT] = useState<string | null>(null);
  const load = useCallback(() => act(call<string>(cmd, { id: d.id })).then((x) => setT(x ?? "")), [act, cmd, d.id]);
  useEffect(() => { load(); }, [load]);
  return <div className="stack"><div className="row"><button className="b" onClick={load}>Refresh</button></div>{t === null ? <p className="dim">Loading</p> : t.trim() ? <div className="term log" tabIndex={0} aria-label={label} style={{ maxHeight: "62vh" }}>{t}</div> : <div className="card dim">{empty}</div>}</div>;
}
const Crashes = ({ d }: { d: Device }) => <Text d={d} cmd="crashes" label="Crash log" empty="No crashes recorded since the device started." />;
const Network = ({ d }: { d: Device }) => <Text d={d} cmd="connections" label="Network connections" empty="No open connections." />;

function Connect({ d }: { d: Device }) {
  return <div className="card stack">
    <h2>Use your own tools</h2>
    <p>This device is on the standard ADB server as <code>{d.serial}</code>. Android Studio, VS Code and Gradle find it without any setup when they use the same computer.</p>
    <pre className="term">{`adb -s ${d.serial} install app.apk
ANDROID_SERIAL=${d.serial} ./gradlew connectedAndroidTest
nexdroid test workflow.json --device "${d.name}"`}</pre>
    <p className="dim small">In Android Studio, pick the device from the target menu. To share one SDK between both programs, set its folder in Settings.</p>
  </div>;
}
