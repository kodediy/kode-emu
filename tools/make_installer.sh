#!/bin/sh
# What a person downloads: the app, built already (tools/make_app.sh), in a disk
# image that opens with a double click. On a Mac, with Python 3.10 or later.
#     tools/make_installer.sh [THE.app] [THE.dmg]
set -eu
cd "$(dirname "$0")/.."
app=${1:-app/target/release/bundle/macos/Kode Emu.app}
out=${2:-app/target/release/bundle/Kode-Emu.dmg}
tools=target/installer
[ -x $tools/bin/dmgbuild ] || { python3 -m venv $tools && $tools/bin/pip install -q dmgbuild==2.0.0; }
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
