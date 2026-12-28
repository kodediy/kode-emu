#!/bin/sh
# Lays out the Kode Dot in a browser tab: the page (web/, unchanged) with
# tab.js in front of sim.js, esp-emu's WebAssembly build, the board
# (crates/kodedot-web) and the parts as .wasm (parts/), and the firmware.
#
#   web-tab/assemble.sh --esp ESP_WWW --fw KODEOS.bin [--app APP.bin] [--sd CARD.img] [--c5 DIR] [--out DIR]
#
# ESP_WWW is the www/ folder of esp-emu's release tarball
# (esp-emu-<version>-wasm.tar.gz, github.com/espressif/esp-emulator/releases).
# --fw is a merged flash image; --app an app's own .bin, put in kodeOS's
# mailbox as kode-emu does. --c5 is a folder with the C5's merged-binary.bin and
# kode_c5.elf (kode-emu's tools folder has it as kode_c5-<version> once it
# built it); without it the Kode Dot runs without its radio. Serve OUT as
# static files (python3 -m http.server).
set -eu
here=$(cd "$(dirname "$0")" && pwd); root=$(dirname "$here")
esp= fw= app= sd= c5= out="$root/target/web-tab"
while [ $# -gt 0 ]; do
  case $1 in
    --esp) esp=$2; shift 2;; --fw) fw=$2; shift 2;; --app) app=$2; shift 2;;
    --sd) sd=$2; shift 2;; --c5) c5=$2; shift 2;; --out) out=$2; shift 2;;
    *) echo "unknown option $1" >&2; exit 2;;
  esac
done
[ -n "$esp" ] && [ -f "$esp/pkg/esp_emu_bg.wasm" ] || { echo "--esp: the www/ folder of esp-emu's wasm release" >&2; exit 2; }
[ -n "$fw" ] || { echo "--fw: a merged flash image to boot" >&2; exit 2; }

(cd "$root" && cargo build -q --profile web -p kodedot-web --target wasm32-unknown-unknown)
(cd "$root" && cargo build -q --release -p kode-emu)
rm -rf "$out"; mkdir -p "$out/esp/vendor" "$out/fw/parts"
cp -R "$root/web/." "$out/"
sed 's|<script src="sim.js"></script>|<script src="tab.js"></script>\n<script src="sim.js"></script>|' "$root/web/index.html" > "$out/index.html"
cp "$here/tab.js" "$here/emu-worker.js" "$here/c5-worker.js" "$here/ble-phone.js" "$out/"
cp -R "$esp/pkg" "$out/esp/"; cp "$esp/cosim.js" "$esp/part-worker.js" "$esp/sdio-bridge.js" "$out/esp/"; cp "$esp"/vendor/* "$out/esp/vendor/"
cp "$root/target/wasm32-unknown-unknown/web/kodedot_web.wasm" "$out/fw/board.wasm"
# The parts J3 takes, as kode-emu's catalogue names them: Espressif's and kode-emu's own.
cp "$root"/parts/*/*.wasm "$out/fw/parts/"
"$root/target/release/kode-emu" catalogue > "$out/fw/catalogue.json"
cp "$fw" "$out/fw/kodeos.bin"
[ -z "$app" ] || cp "$app" "$out/fw/app.bin"
[ -z "$sd" ] || cp "$sd" "$out/fw/sd.img"
[ -z "$c5" ] || { cp "$c5/merged-binary.bin" "$out/fw/c5.bin"; cp "$c5/kode_c5.elf" "$out/fw/c5.elf"; }
echo "web-tab: $out (open ?fw=kodeos.bin${app:+&app=app.bin}${sd:+&sd=sd.img})"
