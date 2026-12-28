import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { type Contact, KeymapEngine, type Keymap, emptyKeymap } from "./keymap";

const map: Keymap = {
  ...emptyKeymap,
  bindings: [
    { id: "a", kind: "tap", key: "KeyJ", x: 0.8, y: 0.8 },
    { id: "s", kind: "swipe", key: "KeyK", x: 0.5, y: 0.5, dx: 0, dy: -0.2, ms: 64 },
    { id: "m", kind: "stick", up: "KeyW", left: "KeyA", down: "KeyS", right: "KeyD", pad: "left", x: 0.2, y: 0.8, radius: 0.1 },
  ],
};
let out: Contact[];
let k: KeymapEngine;
beforeEach(() => { vi.useFakeTimers(); out = []; k = new KeymapEngine(map, (c) => out.push(...c), () => 0.5); });
afterEach(() => { vi.useRealTimers(); });

test("simultaneous keys use separate fingers and auto-repeat is ignored", () => {
  expect(k.key("KeyJ", true)).toBe(true);
  k.key("KeyJ", true);
  k.key("KeyW", true);
  expect(out.filter((c) => c.id === 1)).toHaveLength(1);
  expect(new Set(out.map((c) => c.id))).toEqual(new Set([1, 2]));
  expect(k.key("KeyQ", true)).toBe(false);
});

test("diagonal stick stays on the circle and lifts when released", () => {
  k.key("KeyW", true); k.key("KeyD", true);
  const p = out.at(-1)!;
  expect(Math.hypot(p.x - 0.2, (p.y - 0.8) / 0.5)).toBeCloseTo(0.1);
  k.key("KeyW", false); k.key("KeyD", false);
  expect(out.at(-1)).toMatchObject({ down: false });
});

test("swipe ends by itself at its target", () => {
  k.key("KeyK", true);
  vi.advanceTimersByTime(200);
  expect(out.at(-1)).toMatchObject({ x: 0.5, down: false });
  expect(out.at(-1)!.y).toBeCloseTo(0.3);
});

test("gamepad stick has a dead zone", () => {
  k.axis("left", 0.05, 0.05);
  expect(out).toHaveLength(0);
  k.axis("left", 1, 0);
  expect(out.at(-1)!.x).toBeCloseTo(0.3);
  k.axis("left", 0, 0);
  expect(out.at(-1)!.down).toBe(false);
});

test("release leaves no finger down", () => {
  k.key("KeyJ", true); k.key("KeyW", true); k.key("KeyK", true);
  k.release();
  vi.runAllTimers();
  const last = new Map(out.map((c) => [c.id, c.down]));
  expect([...last.values()].every((d) => !d)).toBe(true);
});
