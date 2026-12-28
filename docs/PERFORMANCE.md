# Performance

Measured by `crates/nexdroid-core/tests/benchmark.rs`, never estimated. CI repeats it on every push and writes the table to each device job's summary.

## Results, 28 December 2026

All five columns come from one CI run (commit ed4c3c7) on GitHub-hosted machines: 4 virtual cores, 16 GB memory, **no GPU**, so the processor draws all graphics. Linux uses KVM and Windows uses WHPX. The device has 2 cores, 2 GB memory and a 1080×1920 screen.

| Measurement | Linux, Android 7.1 | Linux, 11 | Linux, 14 | Linux, 16 | Windows, 11 |
|---|---|---|---|---|---|
| First boot | 11.8 s | 24.8 s | 20.2 s | 29.6 s | 58.2 s |
| Second boot | 10.6 s | 21.7 s | 16.0 s | 18.1 s | 44.1 s |
| Clean shutdown | 1.2 s | 8.7 s | 4.1 s | 4.1 s | 8.8 s |
| Install a small APK | 0.1 s | 0.1 s | 0.1 s | 0.2 s | 0.2 s |
| Open an app | 1.2 s | 1.7 s | 1.0 s | 1.7 s | 2.2 s |
| Touch to picture, median of 30 | 52 ms | 82 ms | 66 ms | 69 ms | 65 ms |
| Touch to picture, 95th percentile | 88 ms | 104 ms | 87 ms | 83 ms | 72 ms |
| Frames per second while dragging, 1080×1920 | 21 | 7 | 13 | 9 | 17 |
| Frames per second while dragging, 540×960 | 26 | 8 | 16 | 11 | 21 |
| Memory used on the computer | 1.4 GB | 2.7 GB | 2.6 GB | 2.8 GB | 2.8 GB |
| Disk used | 706 MB | 362 MB | 487 MB | 598 MB | 8.5 GB |
| Save a snapshot | 0.6 s | 2.6 s | 1.3 s | 2.5 s | 7.0 s |
| Restore a snapshot, isolation checked | 2.0 s | 2.8 s | 2.4 s | 2.7 s | 3.0 s |

## Reading them

- **These frame rates are not good enough for games.** A picture with a quarter of the pixels is only slightly faster, so most of the time goes into Android drawing on the processor, not into sending pictures to NEXDROID. We have not measured a computer with a GPU, so NEXDROID makes no frame-rate claim.
- Shared machines vary. Android 11 on Linux gave 7 to 12 frames per second in different runs of the same day, and a later Windows run took 108 s for the first boot. Treat small differences between columns as noise.
- Touch to picture runs from sending a touch to receiving the first picture in which the test app reacted. It leaves out drawing NEXDROID's own window and the monitor's delay.
- When NEXDROID checks whether a device fits in memory, it adds 700 MB to the device's own memory. Android 11 to 16 used 0.6 to 0.8 GB extra here.
- On Windows, disk use counts the full size of files, including parts that may be empty.

## macOS

Android 7.1 on a GitHub-hosted Intel Mac, itself a virtual machine (commit 7a74206): first boot 77 s, second boot 60 s, opening an app 4.5 s, 6 frames per second at 1080×1920. A real Mac should differ a lot, but we have not measured one. Touch latency is left out because that commit still measured it in a misleading way.

## Without virtualization

In software mode on 4 Xeon cores at 2.1 GHz, Android 7.1 booted in 81 to 110 s and Android 11 in 348 s with another device running beside it. Android 11 then reported that its own interface was not responding. Use software mode only when nothing else is possible.

## Measure your computer

```sh
cargo test --release -p nexdroid-core --test benchmark -- --ignored --nocapture
```

`NEXDROID_E2E_API=34` picks an installed Android version.
