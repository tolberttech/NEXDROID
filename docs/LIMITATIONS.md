# Known limitations

## Not verified yet

- **Hardware-accelerated performance on a real desktop with a GPU.** Development ran on a server without one.
- **The Windows and macOS application windows in use.** CI installs and starts them, and runs a real device through the same engine on Windows and Intel Macs, but nobody has clicked through the interface there. **No device has been started on Apple silicon at all.**
- **A live AI provider**, gamepads, real webcam and microphone.

See the [test report](TEST_REPORT.md) for exactly what ran.

## Android

- No Google Play Store or Play services certification. Apps that need Play Integrity, DRM level 1 or a certified device may refuse to run. Images marked *Google APIs* have some Google services but no store.
- Phone images run apps for the computer's own processor type. Some newer x86 images can translate ARM apps; otherwise they will not install, and NEXDROID says so beforehand.
- No Bluetooth to real devices, NFC, cellular calls or USB passthrough.
- Split APKs (`.apks`, `.xapk`, `.aab`) cannot be installed yet.
- Android 7 cannot switch radios or install the firewall without the image's root shell. Standard images have one.

## Behaviour

- One picture stream per device. Performance depends on the computer; no frame rate is promised.
- Audio plays through the computer, but there is no per-device volume in NEXDROID.
- Snapshots belong to one device instance. They are lost on clone and backup.
- The terminal runs one command at a time. Interactive programs do not work.
- GPU use is not shown, because there is no reliable way to read it on all three systems.
- *Unstable network* varies latency and speed. It does not drop packets.
- Recordings are WebM files of at most one hour.
- Backup and restore are slow, because empty parts of the disk are read too. With one start of the restored device they took 1 to 2 minutes on Linux, 4 on Windows and 8.5 on a slow Mac.
- The ADB server keeps running after NEXDROID closes, as it does with other Android tools. `adb kill-server` ends it.
- Devices keep running when the window is closed.
- A 24-hour run, many simultaneous devices and very low disk space have not been tested.
- Windows on ARM and Linux on ARM are not packaged.

## Distribution

- Packages are unsigned and there is no automatic update; both need the owner's certificates and keys.
- Interface text is English only.
