#!/bin/bash
# The app that tools/make_app.sh built, signed so that any Mac opens it, and
# the disk image it is downloaded in. On the Mac that has the certificate: what
# it signs with stays in its keychain, and here only its name is said.
#     tools/sign_mac.sh APP IDENTITY NOTARY_PROFILE [THE.dmg]
#         IDENTITY: "Developer ID Application: ..." (security find-identity -v -p codesigning)
#         NOTARY_PROFILE: as kept by `xcrun notarytool store-credentials`
#     tools/sign_mac.sh APP -
#         the same order with no certificate and without asking Apple, to try it
# An update package beside the app is made again, with the app as it is now.
set -euo pipefail
[ $# -ge 2 ] || { sed -n '5,10s/^# *//p' "$0" >&2; exit 2; }
app=$(cd "$1" && pwd)
who=$2 profile=${3:-} dmg=${4:-$(dirname "$app")/Kode-Emu.dmg}
cd "$(dirname "$0")/.."
[ "$who" = - ] || [ -n "$profile" ] || { echo "sign_mac: which notary profile?" >&2; exit 2; }
cad="$app/Contents/MacOS/solidcraft-cli"
pcb="$app/Contents/MacOS/kelvin"

sign() {
  local it=$1; shift
  if [ "$who" = - ]; then codesign --force --options runtime "$@" --sign - "$it"
  else codesign --force --options runtime --timestamp "$@" --sign "$who" "$it"; fi
}
# Every program and library in it, wherever it is: Apple refuses the whole for one.
programs() {
  find "$app/Contents" -type f -print0 | while IFS= read -r -d '' f; do
    case "$(file -b "$f")" in Mach-O*) echo "$f" ;; esac
  done
}
# @1 to Apple, and its answer: what it finds wrong is only in its log.
notarize() {
  local said id
  said=$(xcrun notarytool submit "$1" --keychain-profile "$profile" --wait --output-format json) || true
  echo "$said"
  case "$said" in *'"Accepted"'*) return ;; esac
  id=$(sed -n 's/.*"id" *: *"\([^"]*\)".*/\1/p' <<< "$said" | head -1)
  [ -z "$id" ] || xcrun notarytool log "$id" --keychain-profile "$profile"
  echo "sign_mac: Apple did not accept $1" >&2
  exit 1
}

# ---- The app, from the inside out ----
xattr -cr "$app"
# SolidCraft's and Kelvin's go with their makers' own signatures, which the build
# took off: they have the runtime, Apple's time, and the one permission each needs.
install -m 755 target/cad/solidcraft-cli "$cad"
install -m 755 target/pcb/kelvin "$pcb"
programs | while IFS= read -r f; do
  case "$f" in "$cad" | "$pcb" | "$app/Contents/MacOS/kode-emu-app") continue ;; esac
  sign "$f"
done
sign "$app" --entitlements app/entitlements.plist
codesign --verify --deep --strict "$app"
programs | while IFS= read -r f; do
  how=$(codesign -dvv "$f" 2>&1)
  grep -q 'flags=.*runtime' <<< "$how" || { echo "sign_mac: no hardened runtime: $f" >&2; exit 1; }
  [ "$who" = - ] || grep -q '^Authority=Developer ID Application' <<< "$how" ||
    { echo "sign_mac: not signed for other Macs: $f" >&2; exit 1; }
  echo "signed: ${f#"$app"/} ($(sed -n 's/^TeamIdentifier=//p' <<< "$how"))"
done
if [ "$who" != - ]; then
  # With the runtime a program loads only libraries of its own team: libmujoco.
  "$app/Contents/MacOS/kode-emu" --version
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  ditto -c -k --keepParent "$app" "$tmp/app.zip"
  notarize "$tmp/app.zip"
  xcrun stapler staple "$app"
  spctl --assess --type execute -vv "$app"
fi

# ---- The update, with this app and not the one the build put in it ----
if [ -f "$app.tar.gz" ]; then
  rm -f "$app.tar.gz" "$app.tar.gz.sig"
  COPYFILE_DISABLE=1 tar -czf "$app.tar.gz" -C "$(dirname "$app")" "$(basename "$app")"
  npx --yes @tauri-apps/cli@2.13.1 signer sign "$app.tar.gz" > /dev/null
fi

# ---- The disk image ----
[ "$who" != - ] || exit 0
tools/make_installer.sh "$app" "$dmg"
codesign --force --timestamp --sign "$who" "$dmg"
notarize "$dmg"
xcrun stapler staple "$dmg"
spctl --assess --type open --context context:primary-signature -vv "$dmg"
echo "ready: $dmg"
