# Releasing kode-emu

1. **Host suites green:** `tools/host_tests.sh` locally, and the `ci`
   workflow on the pull request (Linux) and on main (Linux and the Mac).
2. **The emulator suite green, in full, on the Mac:**
   ```
   .venv/bin/pytest -m emu tests        # ~10 min on an M-series Mac
   ```
   It builds kode-sdk's examples and kodeOS with ESP-IDF v6.1 and boots
   them in the pinned esp-emu through `kode-emu`: the chips, the screen,
   sound, the card, the network, `install` and `review`.
3. **By hand, once:**
   - `kode-emu run` on KodeOS (kodediy/KodeOS), from a clean cache. Touch, the buttons,
     the LED, sound and the console on the page.
   - `kode-emu install` an app into it, then go home with a reset.
4. **The version:** `version` in each `crates/*/Cargo.toml` and in
   `app/Cargo.toml`, the same in all, and a new
   section at the top of `CHANGELOG.md` with the date.
5. **Merge to main, tag, release:**
   ```
   git tag -a vX.Y.Z -m "kode-emu X.Y.Z"
   git push origin vX.Y.Z
   gh release create vX.Y.Z --title "kode-emu X.Y.Z" --notes-file <that CHANGELOG section>
   ```
   CI runs again on the tag.

## Test builds

The app that is tried before a release goes by the version to come:
`1.0.0-alpha.1`, `alpha.2`... while only Kode tries it, `beta.N` once others
do, then `1.0.0`. Each one handed over takes the next number. No tag and no
release for them: `app.yml` leaves the app in its log, encrypted for
`app/build-cert.pem`, as this repository's logs are public.

## The installer and the updates

`tools/make_installer.sh` puts the app that `tools/make_app.sh` built in a
disk image, which is what a person downloads. The app is for Apple silicon only,
as esp-emu and MuJoCo are.

So that any Mac opens it, it is signed and Apple is asked to look at it, on the
Mac that has the certificate (its keys never leave its keychain):

```
tools/make_app.sh --bundles app
tools/sign_mac.sh "app/target/release/bundle/macos/Kode Emu.app" "Developer ID Application: ..." NOTARY_PROFILE
```

It leaves the disk image beside the app, both signed, notarized and stapled, and
makes the update package again if there is one: run it with the key of the
updates in `TAURI_SIGNING_PRIVATE_KEY` then. The build by itself signs ad hoc and
without the hardened runtime, with which a Mac would refuse libmujoco: it wants
the program and its libraries to be of one team.

The app looks for a newer one only if its build says where and with which key it
must be signed. Those are settings of the build, given to it in a file:

```json
{
  "bundle": { "createUpdaterArtifacts": true },
  "plugins": { "updater": { "pubkey": "THE PUBLIC KEY", "endpoints": ["https://WHERE/latest.json"] } }
}
```

1. Once and for all: `npx @tauri-apps/cli signer generate -w FILE` makes the key.
   **The private one never comes into this repository, nor into a log.** If it is
   lost, no app out there can be updated again, only downloaded again.
2. `TAURI_SIGNING_PRIVATE_KEY="$(cat FILE)" tools/make_app.sh --bundles app --config THAT.json`
   leaves `Kode Emu.app.tar.gz` and its `.sig` beside the app.
3. `node tools/make_feed.mjs VERSION PACKAGE URL > latest.json`, and up go the
   package first and `latest.json` last.

`tools/try_installer.sh`, which `installer.yml` runs on a Mac, tries all of it
between two test versions: from the disk image to Applications, an update as the
app closes and one with the button, and that a changed package or one signed
with another key is refused.

## From the checkout

kode-emu is installed from its checkout (`cargo build --release`), so a
release is a tag and its notes, not a binary to download.
