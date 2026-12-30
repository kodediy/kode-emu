#!/bin/sh
# What a person downloads: the app, built already (tools/make_app.sh), in a disk
# image that opens with a double click. On a Mac, with Python 3.10 or later.
#     tools/make_installer.sh [THE.app] [THE.dmg]
set -eu
cd "$(dirname "$0")/.."
app=${1:-app/target/release/bundle/macos/Kode Emu.app}
out=${2:-app/target/release/bundle/Kode-Emu.dmg}
tools=target/installer
if [ ! -x $tools/bin/dmgbuild ]; then
  # A Mac's own python3 is 3.9: the first that is new enough.
  for py in python3 python3.14 python3.13 python3.12 python3.11 python3.10 "$HOME"/.local/bin/python3.1? none; do
    "$py" -c 'import sys; sys.exit(sys.version_info < (3, 10))' 2>/dev/null && break
  done
  [ "$py" != none ] || { echo "make_installer: it needs Python 3.10 or later" >&2; exit 1; }
  "$py" -m venv --clear $tools && $tools/bin/pip install -q dmgbuild==2.0.0
fi
codesign --verify --deep --strict "$app"
rm -f "$out"
$tools/bin/dmgbuild -s app/installer/settings.py -D app="$app" "Kode Emu" "$out"
hdiutil verify -quiet "$out"
# The app as it goes in it: what is written beside its files counts too.
at=$(mktemp -d)
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$at" "$out"
whole=0
codesign --verify --deep --strict "$at/Kode Emu.app" || whole=1
hdiutil detach -quiet "$at"
rmdir "$at"
[ $whole = 0 ] || { echo "make_installer: the app in $out is not as it was signed" >&2; exit 1; }
du -m "$out"
