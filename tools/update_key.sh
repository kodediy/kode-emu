#!/bin/bash
# The key that updates are signed with, made once and for all, on the Mac that
# signs: the private half goes into its keychain and is never shown, the public
# one into app/updates.json. If it is lost, no app out there can be updated.
#     tools/update_key.sh
# A copy for a password manager, to the clipboard, by the person:
#     security find-generic-password -s kode-emu-updates -w | pbcopy
set -euo pipefail
cd "$(dirname "$0")/.."
name=kode-emu-updates
if security find-generic-password -s $name >/dev/null 2>&1; then
  echo "update_key: there is one already ($name, in the keychain), and it is not made again" >&2
  exit 1
fi
if [ -n "$(node -p 'require("./app/updates.json").plugins.updater.pubkey')" ]; then
  echo "update_key: app/updates.json has one, made on another Mac" >&2
  exit 1
fi
umask 077
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# With no password of its own: the keychain has one.
npx --yes @tauri-apps/cli@2.13.1 signer generate --ci -p "" -w "$tmp/key" >/dev/null
# By its standard input, as what a program is started with can be seen by others.
security -i <<< "add-generic-password -a kode-emu -s $name -w $(cat "$tmp/key")"
[ "$(security find-generic-password -s $name -w)" = "$(cat "$tmp/key")" ] || { echo "update_key: it was not kept" >&2; exit 1; }
node - "$tmp/key.pub" <<'N'
const fs = require("fs"), at = "app/updates.json";
const pub = fs.readFileSync(process.argv[2], "utf8").trim();
fs.writeFileSync(at, fs.readFileSync(at, "utf8").replace('"pubkey": ""', `"pubkey": "${pub}"`));
N
echo "the private key is in the keychain ($name); app/updates.json has the public one, to be committed"
