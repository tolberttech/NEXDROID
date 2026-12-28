# Roadmap

| Phase | Scope | State |
|---|---|---|
| 1. Core runtime | Create, boot, stream, touch, APK | Working on Linux |
| 2. Devices | Templates, clone, groups, backup, snapshots | Working |
| 3. Developer lab | Log, shell, crashes, files, capture, CLI | Working |
| 4. Gaming | Key mapping, gamepad, profiles | Built; needs testing with real games and a GPU |
| 5. Assistant | Typed actions, approvals, gateway | Built; needs a live provider test |
| 6. Automation | Builder, runner, reports, CI use | Working |
| 7. Platforms | Windows and macOS on real computers, signing, updates | Next |

## Open work, in order

1. Boot and use a device on real Windows and macOS computers; measure with a GPU.
2. Signing and automatic updates, once the owner supplies certificates.
3. Close the boot-time gap in guest isolation.
4. Split APK installation.
5. Measure frame latency; move to shared-memory frames if it matters.
6. Tests with real games and gamepads.
7. Long-run test: 24 hours, eight devices, low disk.
8. Performance page: frame-time history per app.
9. Assistant: compare app versions and generate workflows from a description.
10. Translations and a screen-reader review.
