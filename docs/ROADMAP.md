# Roadmap

| Phase | Scope | State |
|---|---|---|
| 1. Core runtime | Create, boot, stream, touch, APK | Working |
| 2. Devices | Templates, clone, groups, backup, snapshots | Working |
| 3. Developer lab | Log, shell, crashes, files, capture, CLI | Working |
| 4. Gaming | Key mapping, gamepad, profiles | Built; needs testing with real games and a GPU |
| 5. Assistant | Typed actions, approvals, gateway | Built; needs a live provider test |
| 6. Automation | Builder, runner, reports, CI use | Working |
| 7. Platforms | Windows and macOS on real computers, signing, updates | Next |

## Open work, in order

1. Use the application by hand on real Windows and macOS computers; measure with a GPU.
2. Signing and automatic updates, once the owner supplies certificates.
3. Close the boot-time gap in guest isolation.
4. Skip empty disk areas in backups on every system, to make them quick.
5. Split APK installation.
6. Measure with a GPU whether moving pictures through shared memory is worth it; without one it is not the bottleneck.
7. Tests with real games and gamepads.
8. Long-run test: 24 hours, eight devices, low disk.
9. Performance page: frame-time history per app.
10. Assistant: compare app versions and generate workflows from a description.
11. Translations and a screen-reader review.
