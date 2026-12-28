# Test report

Version 0.1.0, 28 December 2026. This page lists only tests that were executed. The code tested is commit 3089695, except the macOS packages (ed4c3c7), and the macOS device run and the software-mode run (7a74206). Nothing in them is mocked unless the table says so.

## Android compatibility

One acceptance test (`crates/nexdroid-core/tests/device.rs`) drives a real device through everything in the next table.

| Android | Computer | Acceleration | Result |
|---|---|---|---|
| 7.1 (API 25) | Linux, 4 cores | None, software mode | Passed, 12 min 11 s |
| 7.1 (API 25) | Linux, GitHub runner | KVM | Passed |
| 11 (API 30) | Linux, GitHub runner | KVM | Passed |
| 14 (API 34) | Linux, GitHub runner | KVM | Passed |
| 16 (API 36) | Linux, GitHub runner | KVM | Passed |
| 11 (API 30) | Windows, GitHub runner | WHPX | Passed |
| 7.1 (API 25) | macOS 15 on Intel, GitHub runner | Hypervisor.framework | Passed |

On the slow macOS runner, Android 11 took 6.5 minutes to boot and then reported that its own interface was not responding, so that run failed. The macOS test now uses Android 7.1.

Android 8 to 10, 12, 13, 15 and 17 are offered but have not been booted by us. No device has been run on Apple silicon, and none on a computer with a GPU.

## Acceptance criteria

| # | Criterion | How it is checked | Status |
|---|---|---|---|
| 1 | Installation succeeds | CI installs the `.deb`, the Windows installer and the macOS app (Intel and Apple silicon) on clean machines | Passed |
| 2 | The application opens | The installed application must still run after 15 seconds | Passed |
| 3 | Virtualization support is detected | Correct on machines with KVM, WHPX, Hypervisor.framework, and none | Passed |
| 4 | A device starts | Waits for Android's own boot signal and reads its version | Passed |
| 5 | The home screen loads | The streamed picture is not blank; checked by eye in the application on 7.1 and 11 | Passed |
| 6 | Mouse and keyboard work | Test app counts taps, receives typing and two fingers; also in both landscape directions | Passed |
| 7 | ADB connects | Every device test uses it | Passed |
| 8 | An APK installs | Test app; its permissions are read back | Passed |
| 9 | An installed app launches | Its text appears on screen; a missing app gives an error | Passed |
| 10 | Screenshots and logs work | PNG content; a marker written to the log arrives live | Passed |
| 11 | Data survives a restart | The app's counter after shutdown and boot | Passed |
| 12 | Snapshots restore | The counter returns to its earlier value; isolation is active afterwards | Passed |
| 13 | Several devices run independently | Two at once; uninstalling on one leaves the other's data | Passed with two |
| 14 | Resource limits are respected | Use is measured; starting without enough memory is refused | Passed |
| 15 | Permissions cannot be bypassed | An app tries to reach the computer's ADB server and is blocked | Passed |
| 16 | AI actions return real results | Built-in commands on a real device; approval tested by hand | Passed without an AI model |
| 17 | Failures are shown accurately | A real crash and a missing app are reported as failures | Passed |
| 18 | Uninstalling leaves no unauthorised processes | The device test finds no emulator process after shutdown. CI closes and uninstalls the Linux and Windows applications and finds no process or program left | Passed; not checked on macOS |

## Other tests

| Test | Result |
|---|---|
| Core library, 30 unit tests | Passed on Linux, Windows and macOS |
| AI gateway, 2 tests against a stand-in provider | Passed on all three |
| Command-line structure, 1 test | Passed on all three |
| Key-mapping engine, 5 tests | Passed on all three |
| Clippy, treating warnings as errors | Clean on all three |
| `npm audit` | No findings |
| `cargo audit` | One accepted finding, see [Security](SECURITY.md#known-dependency-findings) |

By hand in the Linux application, on Android 7.1: every page, both colour modes, the smallest window size, starting a device with the software-mode question, dismissing an Android dialog with the mouse, terminal, live log, files, app details, installing through the assistant with approval, and mapping a key and pressing it.

## Not tested

- The application window on Windows and macOS beyond starting. Only its engine was tested there.
- Real games, gamepads, webcam, microphone, sound quality.
- A live AI provider.
- More than two devices at once, a 24-hour run, very low disk space.
- Screen readers.

## Bugs these tests found, now fixed

- Touches in landscape landed in the wrong place.
- Any app could control every device through the computer's ADB server; restoring an old snapshot could undo the fix for that.
- The live log closed at once.
- *Offline* did nothing to Wi-Fi on Android 7.
- Opening an app hung when the screen was off, and failed just after booting on Android 14 and 16.
- Recording did not work on Android 7.
- Devices could not start on a Windows computer without a `.android` folder, and could not be deleted there, because the ADB server kept the device's log open.
- After restoring a snapshot, ADB could stay offline for 12 seconds or, on Windows, fail.
- A short drop of the ADB connection was reported as a failed test step without a reason.
- Opening an app right after a slow start gave up at the moment Android unlocked its storage.
- Two devices started at the same moment could choose the same port.
