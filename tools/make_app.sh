#!/bin/sh
# The app (app/), with the kode-emu it carries inside: app/target/release/bundle/.
set -eu
cd "$(dirname "$0")/.."
tools/get_mujoco.sh
cargo build --release -p kode-emu
mkdir -p app/bin
cp target/release/kode-emu "app/bin/kode-emu-$(rustc -vV | sed -n 's/^host: //p')"
cd app
npx --yes @tauri-apps/cli@2.13.1 build "$@"
