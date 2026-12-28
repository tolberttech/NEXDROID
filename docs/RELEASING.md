# Releasing and maintenance

## Making a release

1. Update the version in `Cargo.toml`, `apps/desktop/package.json` and `apps/desktop/src-tauri/tauri.conf.json`.
2. Run `python3 scripts/licenses.py` and commit the refreshed notices and SBOM.
3. All CI jobs must pass, including the device job on every listed Android version.
4. Update the test report and limitations with what was really run.
5. Create a draft GitHub release `vX.Y.Z` whose target is the full commit id of a passing CI run on `main`. Run the *Release files* workflow with that tag and the run's number: it attaches the tested packages and their checksums. Check the draft, then publish it.

The AppImage is not published: it contains LGPL libraries, and their licence texts and source offer still have to be prepared.

## Needed from the owner before a public release

| Item | Why |
|---|---|
| A licence for NEXDROID's own code | The repository is public but grants no rights today |
| Windows code-signing certificate | Avoids SmartScreen warnings. Set `bundle.windows` in `tauri.conf.json` |
| Apple Developer ID and notarisation credentials | macOS blocks unsigned downloads by default |
| Updater key pair (`npx tauri signer generate`) and a hosting address | Turns on automatic updates. The private key belongs in CI secrets, never in the repository |
| Legal review | The Android SDK licence, trademarks, and the privacy text for the AI gateway |

## Versions

Semantic versions. Before 1.0, minor versions may change workflow files or the database. The workflow format has a test that fails if it changes by accident.

## Routine

| When | What |
|---|---|
| Weekly | Dependency security check: `cargo audit`, `npm audit` |
| New emulator release | Run the device job; the control protocol files in `crates/nexdroid-core/proto` come from the emulator and may need refreshing |
| New Android version | Add it to the CI matrix; measure its minimum memory for `min_ram_mb` |
| Quarterly | Update dependencies, review limitations and roadmap |

A security fix goes out as a patch release of the newest version. Older versions are not maintained.
