import { open, save } from "@tauri-apps/plugin-dialog";
import { File, Folder, FolderPlus, Upload } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { type Device, type FileEntry, bytes, call } from "../api";
import { Confirm, DevicePicker, NeedsRunning, useApp } from "../ctx";
import { useDrop } from "./Apps";

const PLACES = [["Shared storage", "/sdcard"], ["Downloads", "/sdcard/Download"], ["Pictures", "/sdcard/Pictures"], ["Documents", "/sdcard/Documents"], ["Temporary", "/data/local/tmp"]];
const join = (a: string, b: string) => `${a.replace(/\/$/, "")}/${b}`;
const base = (p: string) => p.split(/[\\/]/).pop()!;

export const Files = () => (
  <div className="page">
    <div className="head"><div><h1>Files</h1><p className="dim">Copy files between this computer and a device. Nothing is shared until you choose it.</p></div><DevicePicker /></div>
    <NeedsRunning>{(d) => <Browser key={d.id} d={d} />}</NeedsRunning>
  </div>
);

function Browser({ d }: { d: Device }) {
  const { act, toast } = useApp();
  const [path, setPath] = useState("/sdcard");
  const [list, setList] = useState<FileEntry[] | null>(null);
  const [busy, setBusy] = useState("");
  const [del, setDel] = useState<FileEntry | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const load = useCallback(async () => { setList(null); setList(await act(call<FileEntry[]>("list_dir", { id: d.id, path })) ?? []); }, [act, d.id, path]);
  useEffect(() => { load(); }, [load]);
  const push = useCallback(async (files: string[]) => {
    let n = 0;
    for (const f of files) { setBusy(`Copying ${base(f)}`); if ((await act(call("push_file", { id: d.id, host: f, guest: join(path, base(f)) }).then(() => true)))) n++; }
    setBusy("");
    if (n) toast(`Copied ${n} file${n > 1 ? "s" : ""} to ${path}`);
    load();
  }, [act, d.id, path, load, toast]);
  const over = useDrop(push);
  const pull = async (e: FileEntry) => {
    const from = join(path, e.name);
    const to = e.kind === "file" ? await save({ defaultPath: e.name }) : await open({ directory: true });
    if (typeof to !== "string") return;
    setBusy(`Copying ${e.name}`);
    await act(call("pull_file", { id: d.id, guest: from, host: to }), `Copied ${e.name} to this computer`);
    setBusy("");
  };
  const parts = path.split("/").filter(Boolean);
  return <>
    <div className="row">{PLACES.map(([n, p]) => <button key={p} className={`b ${path === p ? "on" : ""}`} onClick={() => setPath(p)}>{n}</button>)}</div>
    <div className="card stack">
      <div className="row between">
        <nav className="row mono" aria-label="Folder"><button className="link" onClick={() => setPath("/")}>/</button>{parts.map((p, i) => <span key={i}><button className="link" onClick={() => setPath("/" + parts.slice(0, i + 1).join("/"))}>{p}</button>{i < parts.length - 1 && " /"}</span>)}</nav>
        <div className="row">
          <button className="b" onClick={() => setFolder("")}><FolderPlus size={16} />New folder</button>
          <button className="b primary" disabled={!!busy} onClick={async () => { const f = await open({ multiple: true }); if (f) push(Array.isArray(f) ? f : [f]); }}><Upload size={16} />Copy to device</button>
        </div>
      </div>
      {folder !== null && <form className="row" onSubmit={async (e) => { e.preventDefault(); if (folder && !folder.includes("/")) { await act(call("make_dir", { id: d.id, path: join(path, folder) })); setFolder(null); load(); } }}><input autoFocus aria-label="Folder name" value={folder} onChange={(e) => setFolder(e.target.value)} /><button className="b primary">Create</button><button type="button" className="b" onClick={() => setFolder(null)}>Cancel</button></form>}
      {busy && <p className="tag warn busy">{busy}</p>}
      {over && <div className="note"><strong>Drop to copy into {path}</strong></div>}
      {!list ? <p className="dim">Reading folder</p> : !list.length ? <p className="dim">This folder is empty.</p> : (
        <div className="scroll"><table><thead><tr><th>Name</th><th className="n">Size</th><th>Changed</th><th>Mode</th><th /></tr></thead><tbody>{list.map((e) => (
          <tr key={e.name}>
            <td><span className="row" style={{ flexWrap: "nowrap" }}>{e.kind === "file" ? <File size={15} /> : <Folder size={15} />}{e.kind === "file" || e.kind === "special" ? e.name : <button className="link" onClick={() => setPath(join(path, e.name))}>{e.name}</button>}{e.link && <span className="dim small">to {e.link}</span>}</span></td>
            <td className="n">{e.kind === "file" ? bytes(e.size) : ""}</td><td className="small dim">{e.modified}</td><td className="mono dim">{e.mode}</td>
            <td className="n"><button className="b" disabled={!!busy || e.kind === "special"} onClick={() => pull(e)}>Save to computer</button> <button className="b danger" onClick={() => setDel(e)}>Delete</button></td>
          </tr>))}</tbody></table></div>
      )}
    </div>
    {del && <Confirm title={`Delete ${del.name}?`} text={del.kind === "dir" ? "The folder and everything in it are erased from the device." : "The file is erased from the device."} action="Delete" onDone={async (y) => { const e = del; setDel(null); if (y) { await act(call("delete_path", { id: d.id, path: join(path, e.name) })); load(); } }} />}
  </>;
}
