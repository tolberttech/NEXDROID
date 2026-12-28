/** Turns keyboard, mouse-button and gamepad input into touchscreen contacts. */
export type Binding =
  /** A finger is down for as long as the key is. */
  | { id: string; kind: "tap"; key: string; x: number; y: number }
  /** One flick per key press. */
  | { id: string; kind: "swipe"; key: string; x: number; y: number; dx: number; dy: number; ms: number }
  /** Virtual joystick: four direction keys or a gamepad stick. */
  | { id: string; kind: "stick"; up: string; left: string; down: string; right: string; pad: "left" | "right" | null; x: number; y: number; radius: number };

export interface Keymap { enabled: boolean; bindings: Binding[]; fps: number; width: number }
export const emptyKeymap: Keymap = { enabled: false, bindings: [], fps: 60, width: 0 };

export interface Contact { id: number; x: number; y: number; down: boolean }

const clamp = (v: number) => Math.min(1, Math.max(0, v));

export const keyName = (code: string) =>
  code.replace(/^Key|^Digit/, "").replace(/^Arrow/, "").replace(/^Pad(\d+)$/, "Pad $1").replace(/^Mouse1$/, "Middle click").replace(/^Mouse2$/, "Right click") || "Unset";

/**
 * Finger 0 belongs to the mouse, 1–9 to bindings. `emit` receives only the
 * contacts that changed.
 */
export class KeymapEngine {
  private held = new Set<string>();
  private fingers = new Map<string, number>();
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private stick = { left: [0, 0], right: [0, 0] };

  /** `aspect` is width / height, so a stick moves in a circle on screen. */
  constructor(private map: Keymap, private emit: (c: Contact[]) => void, private aspect: () => number) {}

  private finger(id: string): number | null {
    const have = this.fingers.get(id);
    if (have !== undefined) return have;
    const used = new Set(this.fingers.values());
    for (let i = 1; i <= 9; i++) if (!used.has(i)) { this.fingers.set(id, i); return i; }
    return null; // Android tracks ten contacts at most
  }
  private lift(id: string, x: number, y: number) {
    const f = this.fingers.get(id);
    if (f === undefined) return;
    this.fingers.delete(id);
    this.emit([{ id: f, x, y, down: false }]);
  }

  uses(code: string) {
    return this.map.bindings.some((b) => (b.kind === "stick" ? [b.up, b.down, b.left, b.right].includes(code) : b.key === code));
  }

  /** Returns true when the key is mapped and must not reach Android as a key. */
  key(code: string, down: boolean): boolean {
    if (!this.uses(code)) return false;
    if (down === this.held.has(code)) return true; // auto-repeat
    if (down) this.held.add(code);
    else this.held.delete(code);
    for (const b of this.map.bindings) {
      if (b.kind === "stick") {
        if ([b.up, b.down, b.left, b.right].includes(code)) this.moveStick(b);
      } else if (b.key === code) {
        if (b.kind === "tap") {
          if (down) {
            const f = this.finger(b.id);
            if (f !== null) this.emit([{ id: f, x: b.x, y: b.y, down: true }]);
          } else this.lift(b.id, b.x, b.y);
        } else if (down) this.swipe(b);
      }
    }
    return true;
  }

  private swipe(b: Extract<Binding, { kind: "swipe" }>) {
    if (this.fingers.has(b.id)) return;
    const f = this.finger(b.id);
    if (f === null) return;
    const steps = Math.max(2, Math.round(b.ms / 16));
    const at = (i: number) => ({ x: clamp(b.x + (b.dx * i) / steps), y: clamp(b.y + (b.dy * i) / steps) });
    this.emit([{ id: f, ...at(0), down: true }]);
    for (let i = 1; i <= steps; i++) {
      const t = setTimeout(() => {
        this.timers.delete(t);
        if (i === steps) this.lift(b.id, at(i).x, at(i).y);
        else this.emit([{ id: f, ...at(i), down: true }]);
      }, i * 16);
      this.timers.add(t);
    }
  }

  /** Analog stick position, −1 to 1 on both axes. */
  axis(which: "left" | "right", x: number, y: number) {
    const dead = Math.hypot(x, y) < 0.15;
    const next = dead ? [0, 0] : [x, y];
    const cur = this.stick[which];
    if (Math.abs(cur[0] - next[0]) < 0.01 && Math.abs(cur[1] - next[1]) < 0.01) return;
    this.stick[which] = next;
    for (const b of this.map.bindings) if (b.kind === "stick" && b.pad === which) this.moveStick(b);
  }

  private moveStick(b: Extract<Binding, { kind: "stick" }>) {
    const h = (k: string) => (this.held.has(k) ? 1 : 0);
    const pad = b.pad ? this.stick[b.pad] : [0, 0];
    let x = h(b.right) - h(b.left) + pad[0];
    let y = h(b.down) - h(b.up) + pad[1];
    const len = Math.hypot(x, y);
    if (len === 0) return this.lift(b.id, b.x, b.y);
    if (len > 1) { x /= len; y /= len; }
    const fresh = !this.fingers.has(b.id);
    const f = this.finger(b.id);
    if (f === null) return;
    // Games anchor the stick where the finger lands, so land on its centre.
    if (fresh) this.emit([{ id: f, x: b.x, y: b.y, down: true }]);
    this.emit([{ id: f, x: clamp(b.x + x * b.radius), y: clamp(b.y + y * b.radius * this.aspect()), down: true }]);
  }

  /** Lifts everything, e.g. when the window loses focus. */
  release() {
    this.timers.forEach(clearTimeout);
    this.timers.clear();
    this.held.clear();
    this.stick = { left: [0, 0], right: [0, 0] };
    for (const [id, f] of [...this.fingers]) {
      const b = this.map.bindings.find((x) => x.id === id);
      this.fingers.delete(id);
      this.emit([{ id: f, x: b?.x ?? 0.5, y: b?.y ?? 0.5, down: false }]);
    }
  }
}
