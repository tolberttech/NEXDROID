import { invoke } from "@tauri-apps/api/core";

export interface AppError { kind: string; message: string; hint: string | null }
export function toError(e: unknown): AppError {
  if (e && typeof e === "object" && "message" in e) return { kind: "unknown", hint: null, ...(e as object) } as AppError;
  return { kind: "unknown", message: String(e), hint: null };
}
export const call = <T = void>(cmd: string, args: Record<string, unknown> = {}) => invoke<T>(cmd, args);

export type DeviceState =
  | { status: "stopped" | "starting" | "running" | "stopping" }
  | { status: "booting"; since: number }
  | { status: "failed"; reason: string };
export type Isolation = { status: "pending" | "active" | "disabled_by_user" } | { status: "unavailable"; reason: string };
export type Camera = "none" | "emulated" | "virtual_scene" | "webcam";

export interface Spec {
  name: string; image: string; cores: number; ram_mb: number; storage_mb: number;
  width: number; height: number; density: number; gpu: "auto" | "host" | "software"; model: string;
  audio: boolean; microphone: boolean; camera_back: Camera; camera_front: Camera; group: string; allow_host_access: boolean;
}
export interface Device extends Spec {
  id: string; created: string; last_started: string | null;
  android: string; api: string; abi: string; image_installed: boolean;
  state: DeviceState; isolation: Isolation; serial: string | null;
}
export const specOf = (d: Device): Spec => {
  const { name, image, cores, ram_mb, storage_mb, width, height, density, gpu, model, audio, microphone, camera_back, camera_front, group, allow_host_access } = d;
  return { name, image, cores, ram_mb, storage_mb, width, height, density, gpu, model, audio, microphone, camera_back, camera_front, group, allow_host_access };
};
export interface Template { id: string; name: string; description: string; cores: number; ram_mb: number; storage_mb: number; width: number; height: number; density: number }
export interface ImageInfo { api: string; android: string; abi: string; tag: string; min_ram_mb: number }
export interface StartOptions { allow_software_cpu?: boolean; ignore_resources?: boolean; snapshot?: string | null; wipe?: boolean }
export interface Check { id: string; label: string; status: "ok" | "warn" | "fail"; detail: string; fix: string | null }
export interface HostReport {
  os: string; arch: string; cpu: string; cores: number; ram_total_mb: number; ram_available_mb: number; native_abi: string;
  gpus: string[]; acceleration: { hypervisor: string; available: boolean; detail: string; fix: string | null }; checks: Check[];
}
export interface Component { path: string; kind: "emulator" | "platform_tools" | "system_image"; name: string; revision: string; license: string; size: number; image: ImageInfo | null; installed: boolean }
export interface Catalog { components: Component[]; licenses: { id: string; text: string; accepted: boolean }[] }
export interface Setup { emulator: boolean; platform_tools: boolean; images: number; sdk: string }
export interface Usage { cpu: number; memory_mb: number; disk_mb: number }
export interface UsageReport { cpu: number; memory_mb: number; memory_total_mb: number; disk_free_mb: number | null; devices: Record<string, Usage> }
export interface Package { name: string; path: string; system: boolean }
export interface PackageDetails {
  name: string; version_name: string; version_code: string; min_sdk: string; target_sdk: string; installed: string; updated: string;
  debuggable: boolean; running: boolean; permissions: { name: string; granted: boolean | null; runtime: boolean }[];
}
export interface ApkInfo {
  package: string; version_name: string; version_code: number; min_sdk: number; target_sdk: number; debuggable: boolean;
  permissions: string[]; sensitive: string[]; abis: string[]; size: number; sha256: string;
}
export interface FileEntry { name: string; kind: "dir" | "file" | "link" | "special"; size: number; modified: string; mode: string; link: string | null }
export interface Process { pid: number; user: string; rss_kb: number; name: string }
export interface Snapshot { id: string; created: number | null; size: number; compatible: boolean }
export interface StepResult { index: number; depth: number; iteration: number; title: string; passed: boolean; ms: number; attempts: number; detail: string; artifact: string | null }
export interface Report { id: string; workflow: string; device: string; device_name: string; android: string; started: string; ms: number; passed: boolean; steps: StepResult[]; dir: string }
export type Step = { do: string; continue_on_error?: boolean; retries?: number; then?: Step[]; else?: Step[] } & Record<string, unknown>;
export interface Workflow { id: string; name: string; steps: Step[]; repeat: number }
export interface ToolCall { id: string; name: string; arguments: Record<string, unknown> }
export type Message =
  | { role: "user"; content: string }
  | { role: "assistant"; content: string; tool_calls: ToolCall[] }
  | { role: "tool"; tool_call_id: string; name: string; ok: boolean; content: string };
export interface Reply { messages: Message[]; pending: ToolCall[] }
export interface Settings { sdk_dir: string | null; gateway_url: string | null }
export interface AuditEntry { id: number; at: string; actor: string; action: string; target: string; outcome: string; detail: string }

export type NexEvent =
  | { type: "device_state"; id: string; state: DeviceState }
  | { type: "device_note"; id: string; level: "info" | "warn"; message: string }
  | { type: "devices_changed" }
  | { type: "install"; component: string; stage: "download" | "verify" | "extract"; done: number; total: number }
  | { type: "install_done"; component: string; error: string | null }
  | { type: "log"; id: string; stream: string; lines: string[] }
  | { type: "log_closed"; id: string; stream: string }
  | { type: "run_step"; run: string; device: string; step: StepResult }
  | { type: "run_finished"; run: string; device: string; passed: boolean };

export const mb = (v: number) => (v >= 1024 ? `${(v / 1024).toFixed(v >= 10240 ? 0 : 1)} GB` : `${Math.round(v)} MB`);
export const bytes = (v: number) => (v < 1024 ? `${v} B` : v < 1048576 ? `${(v / 1024).toFixed(1)} KB` : mb(v / 1048576));
