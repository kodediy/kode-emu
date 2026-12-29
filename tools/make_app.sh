#!/bin/sh
# The app (app/), with the kode-emu and the kode-cad it carries inside: app/target/release/bundle/.
set -eu
cd "$(dirname "$0")/.."
tools/get_mujoco.sh
tools/get_cad.sh
cargo build --release -p kode-emu
mkdir -p app/bin
host=$(rustc -vV | sed -n 's/^host: //p')
cp target/release/kode-emu "app/bin/kode-emu-$host"
cp target/cad/kode-cad "app/bin/kode-cad-$host"
cd app
npx --yes @tauri-apps/cli@2.13.1 build "$@"
