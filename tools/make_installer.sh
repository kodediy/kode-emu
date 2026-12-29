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
du -m "$out"
