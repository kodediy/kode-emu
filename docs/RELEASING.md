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
   CI runs again on the tag. With the Mac app in it, as "The installer and the
   updates" says, in a draft first.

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

It leaves the disk image beside the app, both signed, notarized and stapled. The build by itself signs ad hoc and
without the hardened runtime, with which a Mac would refuse libmujoco: it wants
the program and its libraries to be of one team.

The downloads and the updates are the files of this repository's releases. The
app looks for a newer one only if it is built with `app/updates.json`, which says
where and with which key it must be signed: test builds are not, and look nowhere.

1. Once and for all, `tools/update_key.sh` makes the key. **The private one stays
   in the keychain of the Mac that signs, and in no repository nor log.** If it is
   lost, no app out there can be updated again, only downloaded again: a copy goes
   in a password manager. The public one is committed in `app/updates.json`.
2. `tools/release_mac.sh "Developer ID Application: ..." NOTARY_PROFILE` builds,
   signs and leaves in `target/release-mac/` the files of the release:
   `Kode-Emu.dmg`, `latest.json` and the parts of the app, `Kode-Emu-*.tar.xz`.
   It publishes nothing.
3. They go up in a draft, which nobody sees, and are published all at once:
   ```
   gh release create vX.Y.Z --draft --title "kode-emu X.Y.Z" --notes-file NOTES target/release-mac/*
   gh release edit vX.Y.Z --draft=false
   ```

Every release from then on must carry all of them: an app asks the latest one,
and with no `latest.json` in it, finds nothing. A pre-release is never the latest:
who has the app does not get it by itself.

A person always finds the newest at
`https://github.com/kodediy/kode-emu/releases/latest/download/Kode-Emu.dmg`.

### Only what changed

An update brings only the parts of the app with something new, by
`latest.json`, which has every file's print and is signed with the key:

| Part | What | When it comes |
|---|---|---|
| `cad` | SolidCraft | its version changes |
| `pcb` | Kelvin and KiCad's libraries | its version changes |
| `table` | models, library, parts, the C5's firmware, examples | any of them changes |
| `program` | all the rest, with MuJoCo | always |

`kode-emu update` makes the new app out of the files of the one there is and of
those parts, and it has to be, file by file, the one that was signed: Apple's
seal and ticket stay good, and nobody has an engine that this version was not
tried with. Before it takes the place of the other, each program in it has to
start on that Mac. The app before is kept until the new one has turned a Kode
Dot on; if it cannot, the next opening puts the old one back, and that version
is not brought again (`did-not-open`, in the cache). How the last update went is
in `~/Library/Logs/Kode Emu/update.txt`.

An engine's new version is a change to `tools/get_cad.sh` or `tools/get_pcb.sh`,
tried with the examples before, and goes out as a release like any other. So
that its part stays the same between releases, build them all on the same Mac
and leave `target/pcb` there: KiCad's libraries are packed as it is fetched.

`tools/try_installer.sh`, which `installer.yml` runs on a Mac, tries all of it
between two test versions: from the disk image to Applications, an update as the
app closes and one with the button, that only the parts with something new come,
that one that does not open gives its place back, and that a changed package or
one signed with another key is refused.

## From the checkout

On its own, without the Mac app, kode-emu is installed from its checkout
(`cargo build --release`).
