#!/bin/bash
# What a release on GitHub carries, ready to be uploaded: the disk image, the
# update and the note that says it is there. It uploads nothing. On the Mac that
# has the certificate and the key of the updates (tools/update_key.sh).
#     tools/release_mac.sh IDENTITY NOTARY_PROFILE [FOLDER]     as in tools/sign_mac.sh
set -euo pipefail
[ $# -ge 2 ] || { sed -n '5s/^# *//p' "$0" >&2; exit 2; }
cd "$(dirname "$0")/.."
who=$1 profile=$2 out=${3:-target/release-mac}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
app="app/target/release/bundle/macos/Kode Emu.app"
[ -n "$(node -p 'require("./app/updates.json").plugins.updater.pubkey')" ] ||
  { echo "release_mac: no key for the updates yet: tools/update_key.sh" >&2; exit 1; }
TAURI_SIGNING_PRIVATE_KEY=$(security find-generic-password -s kode-emu-updates -w)
export TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
rm -rf "$out"
mkdir -p "$out"
tools/make_app.sh --bundles app --config "$PWD/app/updates.json"
tools/sign_mac.sh "$app" "$who" "$profile" "$PWD/target/Kode-Emu.dmg"
mv target/Kode-Emu.dmg "$out/"
# Without the spaces, which GitHub changes.
cp "$app.tar.gz" "$out/Kode-Emu.app.tar.gz"
cp "$app.tar.gz.sig" "$out/Kode-Emu.app.tar.gz.sig"
node tools/make_feed.mjs "$version" "$out/Kode-Emu.app.tar.gz" \
  "https://github.com/kodediy/kode-emu/releases/download/v$version/Kode-Emu.app.tar.gz" > "$out/latest.json"
rm "$out/Kode-Emu.app.tar.gz.sig"
ls -l "$out"
echo "ready, and not published: docs/RELEASING.md says how"
