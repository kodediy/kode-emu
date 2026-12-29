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

## From the checkout

kode-emu is installed from its checkout (`cargo build --release`), so a
release is a tag and its notes, not a binary to download.
