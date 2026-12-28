# Security

## What we defend against

An app inside a device is untrusted. So are APKs, screen text, logs, AI model output, backup files and downloads. Your user account on the computer is trusted: anything running as you can already read NEXDROID's data.

## Isolation between devices

Every device is a separate virtual machine with its own disks. No folder is shared. Files cross only when you copy them.

## Isolation from your computer

The emulator's network gives every app a route to your computer's loopback services at `10.0.2.2`. One of those is the ADB server on port 5037, which controls **every** connected device without authentication. We confirmed on a stock device that an ordinary app could list all devices this way.

NEXDROID therefore installs a firewall inside each device. Apps cannot reach `10.0.2.0/24` (or its IPv6 equivalent) except for DNS, and cannot reach the device's own ADB port. It reads the rules back before reporting isolation as active, and checks again after a snapshot is restored. The device test runs an app that tries the attack.

What it does not cover:

- **During boot.** Rules go in as soon as ADB answers. An app that starts itself earlier has a short window; it is longer in software mode.
- **Images without a root shell.** On those the rules cannot be installed. NEXDROID shows *Isolation is not active* and why.
- **An app that gains root inside Android** can remove the rules.
- **Your local network.** Apps can reach other machines, like any app on a phone.
- **Emulator vulnerabilities.** The emulator process runs as you, not in an additional sandbox.

For deliberately hostile software, use a separate computer.

*Let apps reach services on this computer* turns the firewall off for one device, for example to test against a local web server. `adb reverse` does the same job without weakening isolation.

## Approvals

| Action | Rule |
|---|---|
| Deleting devices, apps, files, snapshots | Asks first |
| Risky assistant actions | Ask each time, showing exact arguments; a model cannot approve its own request |
| Webcam and microphone | Off unless you turn them on for that device |
| Accepting licences | Only by you, recorded |

The activity record (`nexdroid audit`) is append-only for NEXDROID itself. It is not tamper-proof against your own user account.

## Data and secrets

- The data folder is readable only by you (mode 0700 on Linux and macOS).
- The AI gateway token is in the operating system's keychain. Provider keys are never in the desktop application.
- The emulator's control port accepts only this computer and needs a random token.
- Commands are passed as argument lists, never through a shell on your computer. Values sent to Android's shell are quoted, with tests for injection.
- Downloads use HTTPS and are checked against Google's manifest. Google publishes SHA-1 there, so the check catches corruption well; authenticity rests on HTTPS.
- Archives that try to write outside their folder are rejected.
- The interface loads no remote content (strict content security policy).
- NEXDROID collects no telemetry.

## Known dependency findings

CI runs `cargo audit` and `npm audit`. One advisory is accepted for now: **RUSTSEC-2026-0724** in `zbus`, on Linux only. Another program in your own desktop session could cut NEXDROID off from D-Bus. The Tauri plugins that open links and enforce a single window require the affected version. Several transitive packages are also reported as unmaintained.

## Reporting a problem

Use *Report a vulnerability* on the repository's *Security* page once the owner has turned on private reporting. Do not open a public issue.
