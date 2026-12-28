import { useEffect, useRef, useState } from "react";
import { type Message, type Reply, type Settings, type ToolCall, call, toError } from "../api";
import { DevicePicker, useApp } from "../ctx";

const EXAMPLES = ["List devices", "Create an Android 11 phone with 2 GB RAM", "Take a screenshot", "Show logs", "Why did it crash?"];
const DANGER: Record<string, string> = {
  install_apk: "Reads a file on this computer and installs it.", uninstall_app: "Removes the app and its data.", clear_app_data: "Erases the app's data.",
  run_workflow: "Runs these steps without asking again.", delete_device: "Permanently erases the device.",
};
let saved: Message[] = [];
let waiting: ToolCall[] = [];

export function Assistant() {
  const { selected } = useApp();
  const [msgs, setMsgs] = useState<Message[]>(saved);
  const [pending, setPending] = useState<ToolCall[]>(waiting);
  const [busy, setBusy] = useState(false);
  const [text, setText] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [gateway, setGateway] = useState<string | null>(null);
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => { call<Settings>("settings").then((s) => setGateway(s.gateway_url)).catch(() => {}); }, []);
  useEffect(() => { saved = msgs; waiting = pending; end.current?.scrollIntoView({ block: "end" }); }, [msgs, pending, busy]);
  const work = async (p: Promise<Reply>) => {
    setBusy(true); setErr(null);
    try { const r = await p; setMsgs((m) => [...m, ...r.messages]); setPending(r.pending); } catch (e) { const x = toError(e); setErr([x.message, x.hint].filter(Boolean).join(" ")); }
    setBusy(false);
  };
  const send = (t: string) => { if (!t.trim() || busy) return; setText(""); work(call<Reply>("assistant_send", { device: selected?.id ?? null, text: t })); };
  return (
    <div className="chat">
      <div className="msgs" aria-live="polite">
        <div className="head">
          <div><h1>Assistant</h1><p className="dim">{gateway ? `Connected to the AI gateway at ${new URL(gateway).host}. Messages, app names, screen text and logs it reads are sent there.` : "Built-in commands only. No AI model is connected, and nothing leaves this computer."}</p></div>
          <div className="row"><DevicePicker />{msgs.length > 0 && <button className="b" onClick={() => { call("assistant_reset"); setMsgs([]); setPending([]); setErr(null); }}>Clear</button>}</div>
        </div>
        {!msgs.length && <div className="row">{EXAMPLES.map((e) => <button key={e} className="b" onClick={() => send(e)}>{e}</button>)}</div>}
        {msgs.map((m, i) => m.role === "user" ? <div key={i} className="msg user">{m.content}</div>
          : m.role === "assistant" ? m.content && (gateway || msgs[i - 1]?.role !== "tool") && <div key={i} className="msg">{m.content}</div>
          : <div key={i} className={`msg tool ${m.ok ? "" : "bad"}`}><strong className="small">{m.name.replace(/_/g, " ")}: {m.ok ? "done" : "not done"}</strong><div className={m.content.length > 400 ? "scroll mono small" : "small"} style={{ maxHeight: 260 }}>{m.content}</div></div>)}
        {pending.map((p) => (
          <div key={p.id} className="note warn stack">
            <div><strong>Allow "{p.name.replace(/_/g, " ")}"?</strong>{DANGER[p.name]}</div>
            <pre className="scroll" style={{ margin: 0, maxHeight: 220, whiteSpace: "pre-wrap" }}>{JSON.stringify(p.arguments, null, 2)}</pre>
            <div className="row"><button className="b primary" disabled={busy} onClick={() => work(call<Reply>("assistant_decide", { device: selected?.id ?? null, call: p.id, approve: true }))}>Allow once</button><button className="b" disabled={busy} onClick={() => work(call<Reply>("assistant_decide", { device: selected?.id ?? null, call: p.id, approve: false }))}>Don't allow</button></div>
          </div>
        ))}
        {err && <div className="note bad" role="alert">{err}</div>}
        {busy && <span className="tag warn busy">Working</span>}
        <div ref={end} />
      </div>
      <div className="compose"><form onSubmit={(e) => { e.preventDefault(); send(text); }}><input aria-label="Message" autoFocus placeholder={gateway ? "Ask about your devices or apps" : "Type a command, for example: take a screenshot"} value={text} onChange={(e) => setText(e.target.value)} /><button className="b primary" disabled={busy || !text.trim()}>Send</button></form></div>
    </div>
  );
}
