# NEXDROID

Android, without boundaries. NEXDROID is a desktop application and command-line tool for Windows, macOS and Linux that creates, runs, controls and tests real Android virtual devices.

It boots genuine Android (AOSP images from Google) with the official Android Emulator as its engine, and adds device management, an integrated screen with key mapping, app and file management, developer tools, visual test automation and an assistant that performs real actions with your approval.

![Android 7.1 running in NEXDROID](docs/images/screen.png)

> NEXDROID is not made, endorsed or certified by Google. Android is a trademark of Google LLC. NEXDROID contains no Google software: it downloads Android components from Google after you accept Google's licence. Images with the Play Store are not offered.

**Status: 0.1, early.** What has been verified, on what, and what has not is in [the test report](docs/TEST_REPORT.md). Read [known limitations](docs/LIMITATIONS.md) before relying on it.

## Start

1. [Install](docs/INSTALL.md) a package or build from source.
2. Open **Settings → Android components**, accept the licence, and install Platform-Tools, the Emulator and one Android version.
3. Choose **Create device**, then **Start**.

The same from a terminal:

```sh
nexdroid doctor                       # can this computer run Android?
nexdroid sdk licenses                 # read, then:
nexdroid sdk accept android-sdk-license
nexdroid sdk install platform-tools emulator "system-images;android-34;default;x86_64"
nexdroid create "My phone"
nexdroid start "My phone"
nexdroid install "My phone" app.apk
```

On Apple silicon use images ending in `arm64-v8a`; `nexdroid sdk list` shows only images your computer can run.

## Documentation

| | |
|---|---|
| [Installation](docs/INSTALL.md) | Requirements, packages, building from source |
| [User guide](docs/USER_GUIDE.md) | Every page of the application, and the CLI |
| [Assistant and AI gateway](docs/AI.md) | Built-in commands, connecting an AI model |
| [Architecture](docs/ARCHITECTURE.md) | How it is built and why |
| [Security](docs/SECURITY.md) | Isolation, permissions, threat model |
| [Test report](docs/TEST_REPORT.md) and [performance](docs/PERFORMANCE.md) | Measured results only |
| [Limitations](docs/LIMITATIONS.md) and [roadmap](docs/ROADMAP.md) | What does not work, and what is next |
| [Releasing](docs/RELEASING.md) | Versions, signing, updates, maintenance |
| [Third-party notices](THIRD_PARTY_NOTICES.md) | Components and licences; SBOM in `docs/sbom.cdx.json` |

## Repository

| Path | Contents |
|---|---|
| `crates/nexdroid-core` | The library that does everything; no user interface |
| `crates/nexdroid-cli` | `nexdroid` command |
| `crates/nexdroid-gateway` | AI gateway server that holds the provider key |
| `apps/desktop` | Tauri and React application |
| `testapp` | Small Android app used by the device tests |

## Licence

NEXDROID's own code is under the [MIT licence](LICENSE). The parts it includes have their own licences, listed in [third-party notices](THIRD_PARTY_NOTICES.md). Android components are downloaded from Google under Google's licence.
