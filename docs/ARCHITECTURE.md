# Architecture

Update this file in the same change as the design it describes.

```text
 apps/desktop (React)      nexdroid-cli        tests
        │ typed Tauri commands   │               │
        └──────────────┬─────────┴───────────────┘
                 nexdroid-core
   devices · SDK · automation · assistant · audit
        │                │                 │
  Backend trait         ADB          GatewayPlanner ──HTTPS──► nexdroid-gateway ──► AI provider
        │                │                                     (holds the API key)
  Android Emulator ◄─────┘
  (KVM, Hypervisor.framework or WHPX)
```

## Decisions

**Engine: the official Android Emulator.** Writing a virtual machine monitor, a GPU translation layer and Android device support is years of work, and forks fall behind each Android release. The emulator already has all three on every platform we target. NEXDROID runs it without a window and controls it through its Apache-2.0 gRPC interface (picture, input, sensors, snapshots) and ADB (apps, files, logs). The cost: NEXDROID depends on Google's releases, and users download it from Google under Google's licence.

**One library, three front ends.** The core has no user interface. The CLI, the desktop application and the device test call the same functions, so what the tests exercise is what users run.

**The process list is the truth.** Devices are ordinary emulator processes. Any NEXDROID process can find one that another started, through the emulator's discovery files, so the desktop application can close without killing devices.

**AI keys live on a server.** See [AI.md](AI.md).

## Modules in `nexdroid-core`

| Module | Responsibility |
|---|---|
| `host` | Detects processor, memory, graphics and virtualization, with a fix for each failed check |
| `sdk` | Google's component catalogue, licences, verified resumable downloads, safe extraction |
| `device` | Device definition, templates, validation, emulator configuration files |
| `engine` | `Backend` trait and its emulator implementation: start, stop, adoption, isolation |
| `emulator` | gRPC client: frames, touch, keys, sensors, snapshots |
| `adb` | Typed ADB operations with quoting for the guest shell |
| `apk` | Reads an APK's manifest before installing |
| `automation` | Workflow format, runner, JSON, JUnit and HTML reports |
| `assistant` | Typed tools, risk classes, approvals, planners |
| `store`, `events`, `paths`, `error` | SQLite and audit record, event bus, folders, errors with hints |

## Starting a device

1. Validate, check memory, refuse if there is no acceleration and software mode was not allowed.
2. Take the launch lock. It is a file lock, because the CLI and desktop application would otherwise pick the same ports.
3. Write the emulator's configuration and start it with a random control token.
4. Wait for its discovery file, then for ADB. Install the guest firewall as soon as a shell answers, retrying until it holds.
5. The device is *running* when Android sets `sys.boot_completed`.

## Picture and input

The emulator streams raw frames over gRPC. The interface asks for the next frame after the one it has, and paints it on a canvas; if it is slow, frames are skipped rather than queued. Frames cross the Tauri bridge as binary with a 16-byte header (sequence, width, height, rotation). This copies each frame a few times. If measurements show it matters, the next step is the emulator's shared-memory transport.

Input goes the other way as normalised touch contacts. The key-mapping engine (`apps/desktop/src/lib/keymap.ts`) turns keys, mouse buttons and gamepads into up to nine contacts beside the mouse's own.

## Adding a platform backend

Implement `Backend`. Nothing above it knows about the emulator, except that `serial()` must be reachable through ADB.

## Storage

SQLite (WAL) holds definitions, workflows, key maps, settings and the append-only audit table. Disks are the emulator's own files under `avd/`. Clones and backups copy disks sparsely.
