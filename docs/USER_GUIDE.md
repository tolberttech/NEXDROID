# User guide

Ctrl+1 to Ctrl+0 (Cmd on macOS) open the ten pages in order. Ctrl+B collapses the sidebar.

## Devices

**Create device** starts from a template (standard, large, tablet, low-memory, performance, developer). Every value can be changed. *Hardware and access* holds graphics, cameras, audio, group and host access.

- Storage size and Android version are fixed after the first start, because Android formats its disk then. Other settings can change while the device is stopped.
- **Clone** copies a stopped device, including apps and data. The two are independent afterwards.
- **Backup** writes one compressed file; **Restore backup** creates a new device from it. Named snapshots are not included.
- Select several devices to start or stop them together. NEXDROID warns when they need more memory than the computer has, and starts are queued so they do not collide.

## Screen

Click, drag and type as on the device. Escape is Back. F11 is full screen. The toolbar has Back, Home, Recents, rotate, screenshot, recording and key mapping.

The side panel controls snapshots, network, battery, location, motion and light. Labels say what each one is:

| Label | Meaning |
|---|---|
| emulated | Really shapes the device's traffic. There is no packet-loss setting. |
| simulated | Android receives values you choose |
| real | Your webcam or microphone, only if you turned it on for that device |

**Key mapping** (games): open the editor, add a *tap*, *swipe* or *stick*, drag it into place on the screen, and press the key, mouse button or gamepad button for it. Several bindings can be held at once, up to Android's ten touches. Profiles are saved per app name. Frame-rate limit and picture width are part of the profile; the number shown on the toolbar is measured. Some online games forbid emulators or key mapping, so check their rules.

## Apps

Install with the button or by dropping an APK on the window. NEXDROID reads the APK first and shows its package, permissions, and anything that would stop it, such as needing a newer Android version or another processor type. Select an app to open, stop, export, clear or uninstall it, or change its permissions. Split APKs (`.apks`, `.xapk`) are not supported yet.

## Files

Browse shared storage and copy files in both directions. Nothing on your computer is visible to Android unless you copy it.

## Developer lab

Live log with level and text filters, a terminal, processes, crash reports, open connections, and connection details. Devices appear in the normal ADB server, so `adb devices`, Android Studio and Gradle's `connectedAndroidTest` see them without setup.

## Automation

Build a workflow from steps: start, install, launch, tap by position or by text, swipe, type, wait for text, check text, check that an app runs or has not crashed, take a screenshot, run the APK's own instrumentation tests, and branch on visible text. A step can retry or be allowed to fail, and a workflow can repeat.

Each run writes `report.json`, `junit.xml` and an HTML page with screenshots. The same workflow file runs in CI and exits with 1 if it fails:

```sh
nexdroid test login.json --device "My phone"
```

```json
{ "name": "Login", "steps": [
  { "do": "install_apk", "path": "app.apk" },
  { "do": "launch_app", "package": "com.example.app" },
  { "do": "tap_text", "text": "Log in", "retries": 2 },
  { "do": "wait_for_text", "text": "Welcome", "seconds": 20 },
  { "do": "assert_no_crash", "package": "com.example.app" }
] }
```

## Assistant

See [Assistant and AI gateway](AI.md).

## Settings

Android components, checks of this computer, the AI gateway, and the activity record: an append-only list of security-relevant actions such as licence acceptance, deletions and approvals.

## Command line

`nexdroid --help` lists every command. A device can be given by name or id. `--json` gives machine-readable output. Useful in scripts: `start --no-wait`, `screenshot -o file.png`, `logcat DEVICE MyApp:D '*:S'`, `snapshot save DEVICE name`, `network DEVICE offline`, `audit`.

## When something fails

| Message | Do this |
|---|---|
| Hardware virtualization is not available | Follow the fix shown by `nexdroid doctor` |
| Needs about N MB of memory but only M MB is available | Stop another device, lower its memory, or start it anyway |
| The emulator exited unexpectedly | Read the reason shown; the full log is in the `logs` folder of NEXDROID's data folder |
| "System UI isn't responding" inside Android | The computer is too slow or overloaded; choose *Wait* and use a smaller, older device |
| Isolation is not active | See [Security](SECURITY.md#isolation-from-your-computer) |
