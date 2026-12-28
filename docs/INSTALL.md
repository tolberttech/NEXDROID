# Installation

## Requirements

| | Minimum | Comfortable |
|---|---|---|
| Processor | 64-bit with hardware virtualization | 6 cores or more |
| Memory | 8 GB | 16 GB, more for several devices |
| Free disk | 10 GB | 40 GB on an SSD |
| Windows | 10 or 11, x64, *Windows Hypervisor Platform* turned on | |
| macOS | 11 on Apple silicon or Intel | |
| Linux | x64, `/dev/kvm` accessible, WebKitGTK 4.1 | |

Android 13 and older need about 2 GB for the device, 14 to 16 need 2.5 GB, and 17 needs 4 GB. NEXDROID raises a device's memory to the version's minimum and says so.

`nexdroid doctor`, or **Settings → This computer**, checks all of this and explains each fix.

- **Linux:** `sudo usermod -aG kvm $USER`, then sign in again.
- **Windows:** turn on *Windows Hypervisor Platform* in *Turn Windows features on or off*, and virtualization in the firmware.
- **Virtual machines:** nested virtualization must be on.

Without virtualization Android still boots if you allow **software mode**, but it takes minutes and is only useful for light testing.

## Packages

Download them from [Releases](https://github.com/tolberttech/NEXDROID/releases). `SHA256SUMS` lists their checksums.

| System | Package |
|---|---|
| Windows | `.exe` or `.msi` installer |
| macOS | `.dmg`, separate for Apple silicon and Intel |
| Debian, Ubuntu | `sudo apt install ./NEXDROID_*.deb` |
| Fedora, openSUSE | `sudo dnf install ./NEXDROID-*.rpm` |
| Other Linux | Build from source |

They are **not signed** yet. Windows SmartScreen and macOS Gatekeeper will warn; see [Releasing](RELEASING.md). The `nexdroid` CLI is a separate download, a single file; put it on your `PATH`.

## Android components

NEXDROID asks you to accept Google's Android SDK licence, downloads each component from `dl.google.com` and checks it against Google's published checksum. An interrupted download resumes.

## Where data lives

`~/.local/share/nexdroid` on Linux, `~/Library/Application Support/nexdroid` on macOS, `%LOCALAPPDATA%\nexdroid` on Windows. Set `NEXDROID_HOME` to use another folder. Uninstalling NEXDROID leaves this folder, with your devices, in place; delete it to remove everything.

## Build from source

You need Rust 1.89 or newer and Node.js 22.

```sh
# Debian/Ubuntu only
sudo apt install build-essential libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libdbus-1-dev patchelf rpm

cargo build --release -p nexdroid-cli -p nexdroid-gateway
cd apps/desktop
npm ci
npx tauri dev      # run
npx tauri build    # package, in target/release/bundle
```

Windows needs the Microsoft C++ Build Tools; macOS needs the Xcode command-line tools.
