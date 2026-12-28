# Performance

Measured by `crates/nexdroid-core/tests/benchmark.rs`, never estimated. CI repeats it on every push and writes the table to each device job's summary.

## Results, 28 December 2026

GitHub-hosted Ubuntu runner: 4 virtual cores of an AMD EPYC server processor, 16 GB memory, KVM, **no GPU** (graphics are rendered by the CPU). The device has 2 cores, 2 GB memory and a 1080×1920 screen.

| Measurement | Android 11 | Android 14 |
|---|---|---|
| First boot | 24.1 s | 22.3 s |
| Second boot | 22.0 s | 17.2 s |
| Clean shutdown | 9.4 s | 5.0 s |
| Install a small APK | 0.1 s | 0.1 s |
| Open an app | 1.6 s | 1.0 s |
| Touch to picture, median | 104 ms | 112 ms |
| Touch to picture, 95th percentile | 116 ms | 120 ms |
| Frames received while dragging | 10 per second | 12 per second |
| Memory used on the computer | 2.7 GB | 2.6 GB |
| Disk used after setup | 364 MB | 488 MB |
| Save a snapshot | 2.1 s | 2.0 s |
| Restore a snapshot, isolation checked | 2.5 s | 2.5 s |

## Reading them

- **The frame rate is not good enough for games.** This machine draws every pixel on the CPU, and the figure includes sending full-resolution frames to NEXDROID. We do not know yet what a computer with a GPU reaches, so NEXDROID makes no frame-rate claim.
- Boot, install and snapshot times are comfortable for development and testing.
- A 2 GB device costs about 2.7 GB on the computer. When NEXDROID checks whether a device fits, it adds 700 MB to the device's own memory.

## Without virtualization

In software mode on 4 Xeon cores at 2.1 GHz, Android 7.1 booted in 81 to 110 s and Android 11 in 348 s with another device running beside it. Android 11 then reported that its own interface was not responding. Use software mode only when nothing else is possible.

## Measure your computer

```sh
cargo test --release -p nexdroid-core --test benchmark -- --ignored --nocapture
```

`NEXDROID_E2E_API=34` picks an installed Android version.
