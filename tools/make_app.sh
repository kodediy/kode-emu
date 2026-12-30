#!/bin/sh
# The app (app/), with the kode-emu, the CAD and the program for boards it carries inside: app/target/release/bundle/.
set -eu
cd "$(dirname "$0")/.."
tools/get_mujoco.sh
tools/get_cad.sh
tools/get_pcb.sh
cargo build --release -p kode-emu
mkdir -p app/bin
host=$(rustc -vV | sed -n 's/^host: //p')
install -m 755 target/release/kode-emu "app/bin/kode-emu-$host"
install -m 755 target/cad/solidcraft-cli "app/bin/solidcraft-cli-$host"
install -m 755 target/pcb/kelvin "app/bin/kelvin-$host"
cd app
npx --yes @tauri-apps/cli@2.13.1 build "$@"
