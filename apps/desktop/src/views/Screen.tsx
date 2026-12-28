import { type PointerEvent as RPointer, type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { type Device, call } from "../api";
import { type Contact, type Keymap, KeymapEngine } from "../lib/keymap";

/** Keys the emulator understands by W3C name that are not single characters. */
const NAMED = new Set(["Enter", "Backspace", "Delete", "Tab", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"]);

export interface Stats { fps: number; width: number; height: number }

/**
 * Draws the guest's real framebuffer. Each request waits for a frame newer than
 * the last one drawn, so a slow window drops frames instead of falling behind.
 */
export function Screen({ device, keymap, mapping, onStats, children }: { device: Device; keymap: Keymap; mapping: boolean; onStats?: (s: Stats) => void; children?: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [room, setRoom] = useState({ w: 0, h: 0 });
  const [shape, setShape] = useState({ w: device.width, h: device.height });
  const [seen, setSeen] = useState(false);
  const [asleep, setAsleep] = useState(false);
  const { id } = device;

  useEffect(() => {
    const r = new ResizeObserver(([e]) => setRoom({ w: Math.floor(e.contentRect.width), h: Math.floor(e.contentRect.height) }));
    r.observe(box.current!);
    return () => r.disconnect();
  }, []);
  const scale = Math.min(room.w / shape.w, room.h / shape.h) || 0;
  const css = { w: Math.floor(shape.w * scale), h: Math.floor(shape.h * scale) };
  // Ask only for the pixels shown; a square request fits both orientations.
  const wanted = keymap.width || Math.max(16, Math.ceil((Math.max(css.w, css.h) * devicePixelRatio) / 64) * 64);

  useEffect(() => {
    if (!css.w) return;
    let on = true;
    (async () => {
      let after = 0, frames = 0, mark = performance.now(), last = 0;
      while (on) {
        try {
          const b = await call<ArrayBuffer>("frame", { id, after, width: wanted, height: wanted });
          if (!on) return;
          if (b.byteLength >= 16) {
            const [seq, w, h] = new Uint32Array(b, 0, 4);
            after = seq;
            setAsleep(!w);
            if (!w) continue;
            const c = canvas.current!;
            if (c.width !== w || c.height !== h) {
              c.width = w; c.height = h;
              setShape((s) => (Math.abs(s.w / s.h - w / h) < 0.01 ? s : { w, h }));
            }
            c.getContext("2d")!.putImageData(new ImageData(new Uint8ClampedArray(b, 16), w, h), 0, 0);
            setSeen(true);
            frames++;
            const gap = 1000 / keymap.fps - (performance.now() - last);
            if (gap > 1) await new Promise((r) => setTimeout(r, gap));
            last = performance.now();
          }
          const t = performance.now();
          if (t - mark > 1000) { const c = canvas.current!; onStats?.({ fps: (frames * 1000) / (t - mark), width: c.width, height: c.height }); frames = 0; mark = t; }
        } catch { await new Promise((r) => setTimeout(r, 1000)); } // the device may be restoring a snapshot
      }
    })();
    return () => { on = false; };
  }, [id, wanted, css.w > 0, keymap.fps]);

  const touch = useCallback((points: Contact[]) => { call("input", { id, event: { kind: "touch", points } }).catch(() => {}); }, [id]);
  const engine = useRef<KeymapEngine | null>(null);
  const active = keymap.enabled && !mapping;
  useEffect(() => {
    if (!active) return;
    const e = new KeymapEngine(keymap, touch, () => { const c = canvas.current; return c && c.height ? c.width / c.height : 1; });
    engine.current = e;
    const pressed = new Set<number>();
    let raf = 0;
    const poll = () => {
      const p = navigator.getGamepads?.().find((g) => g?.connected);
      if (p) {
        p.buttons.forEach((b, i) => { if (b.pressed !== pressed.has(i)) { b.pressed ? pressed.add(i) : pressed.delete(i); e.key(`Pad${i}`, b.pressed); } });
        e.axis("left", p.axes[0] ?? 0, p.axes[1] ?? 0);
        e.axis("right", p.axes[2] ?? 0, p.axes[3] ?? 0);
      }
      raf = requestAnimationFrame(poll);
    };
    poll();
    const drop = () => e.release();
    addEventListener("blur", drop);
    return () => { cancelAnimationFrame(raf); removeEventListener("blur", drop); e.release(); engine.current = null; };
  }, [active, keymap, touch]);

  const mouse = useRef(false);
  const at = (e: RPointer) => { const r = canvas.current!.getBoundingClientRect(); return { x: (e.clientX - r.left) / r.width, y: (e.clientY - r.top) / r.height }; };
  const key = (e: React.KeyboardEvent, down: boolean) => {
    if (e.ctrlKey || e.metaKey) return; // NEXDROID shortcuts
    if (engine.current?.key(e.code, down)) return e.preventDefault();
    if (e.key === "Escape") { e.preventDefault(); if (down && !e.repeat) call("input", { id, event: { kind: "key_press", key: "GoBack" } }).catch(() => {}); return; }
    if (e.key.length === 1 && down) { e.preventDefault(); call("input", { id, event: { kind: "key_press", key: e.key } }).catch(() => {}); }
    else if (NAMED.has(e.key)) { e.preventDefault(); call("input", { id, event: { kind: "key", key: e.key, down } }).catch(() => {}); }
  };
  return (
    <div ref={box} className={`screen ${mapping ? "mapping" : ""}`} style={{ width: "100%", height: "100%", display: "grid", placeItems: "center" }}>
      <div style={{ position: "relative", width: css.w, height: css.h }}>
        <canvas ref={canvas} tabIndex={0} aria-label={`Screen of ${device.name}`} style={{ width: css.w, height: css.h }}
          onPointerDown={(e) => {
            if (mapping) return;
            canvas.current!.focus();
            if (e.button !== 0) { engine.current?.key(`Mouse${e.button}`, true); return; }
            e.currentTarget.setPointerCapture(e.pointerId);
            mouse.current = true;
            touch([{ id: 0, ...at(e), down: true }]);
          }}
          onPointerMove={(e) => { if (mouse.current) touch([{ id: 0, ...at(e), down: true }]); }}
          onPointerUp={(e) => { if (e.button !== 0) { engine.current?.key(`Mouse${e.button}`, false); return; } if (mouse.current) { mouse.current = false; touch([{ id: 0, ...at(e), down: false }]); } }}
          onPointerCancel={(e) => { if (mouse.current) { mouse.current = false; touch([{ id: 0, ...at(e), down: false }]); } }}
          onContextMenu={(e) => e.preventDefault()} onKeyDown={(e) => key(e, true)} onKeyUp={(e) => key(e, false)} onBlur={() => engine.current?.release()} />
        {asleep && <div className="overlay" style={{ display: "grid", placeContent: "center", justifyItems: "center", gap: 12, color: "#d7e3f7", background: "#050c1a" }}>The device's screen is off.<button className="b primary" onClick={() => call("wake", { id }).catch(() => {})}>Wake device</button></div>}
        {!seen && !asleep && <div className="overlay" style={{ display: "grid", placeItems: "center", color: "#d7e3f7" }}>Waiting for the first frame</div>}
        {children}
      </div>
    </div>
  );
}
