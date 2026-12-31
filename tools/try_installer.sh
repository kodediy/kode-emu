#!/bin/bash
# The installer and the updates, tried whole on a Mac that nobody uses (a CI
# machine: it writes in /Applications and quits Kode Emu). Two versions are
# built, with a key made for this and a feed on this same Mac; nothing is
# published.
#     tools/try_installer.sh FOLDER
set -euo pipefail
trap 'echo "stopped at line $LINENO"' ERR
cd "$(dirname "$0")/.."
[ -n "${CI:-}" ] || { echo "only on a CI machine: it replaces the Kode Emu in /Applications" >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
old=1.0.0-alpha.901 new=1.0.0-alpha.902 port=8123
there="/Applications/Kode Emu.app"
logs="$HOME/Library/Logs/Kode Emu"
cache="$HOME/Library/Caches/kode-emu"
bundle="app/target/release/bundle/macos/Kode Emu.app"

ok() { echo "ok: $*"; }
bad() {
  set +e
  echo "BAD: $*"
  picture bad
  ls -la "$cache" "$cache/running" "$logs"
  tail -n 5 "$cache"/running/*.json "$logs"/*.txt "$out"/*.log
  tail -n 15 "$(ls "$logs"/*.jsonl | tail -1)" | cut -c1-300
  ps -axo pid=,etime=,command= | grep -i 'kode\|esp-emu' | grep -v grep
  curl -sS -m 5 "$(page)api/open" | cut -c1-300
  echo "what the Mac says of it:"
  log show --last 5m --style compact --predicate 'eventMessage CONTAINS "kode-emu-app" OR eventMessage CONTAINS "diy.kode.emu"' 2>/dev/null |
    grep -i 'kill\|exit\|terminat\|damaged\|invalid\|quit' | tail -25 | cut -c1-300
  ls ~/Library/Logs/DiagnosticReports | tail -5
  echo "its kode-emu by itself, from / as a double click does:"
  (cd / && sleep 25 | KODE_EMU_HOME="$there/Contents/Resources" "$there/Contents/MacOS/kode-emu" run \
    "$there/Contents/Resources/examples/servo-arm" --port 0 --no-open --until-eof 2>&1 | head -40)
  exit 1
}
# Up to $1 seconds for the rest to be true.
within() { local n=$1; shift; while ! "$@" 2>/dev/null; do n=$((n - 1)); [ $n -gt 0 ] || return 1; sleep 1; done; }
version() { /usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$there/Contents/Info.plist"; }
is() { [ "$(version)" = "$1" ]; }
said() { grep -q "$1" "$logs/update.txt"; }
running() { pgrep -f 'MacOS/kode-emu|esp-emu' >/dev/null; }
stopped() { ! running; }
page() { cat "$cache"/running/*.json | python3 -c 'import json,sys; print(json.load(sys.stdin)["url"])'; }
on() { curl -fsS "$(page)api/open" > "$out/open.json"; }
quit() {
  osascript -e 'with timeout of 20 seconds' -e 'tell application "Kode Emu" to quit' -e 'end timeout' || true
  within 60 stopped || { pgrep -fl 'MacOS/kode-emu|esp-emu'; bad "it did not quit"; }
}
picture() { screencapture -x "$out/$1.png" & local s=$!; sleep 4; kill $s 2>/dev/null || true; }
old_one() { rm -rf "$there" "$logs/update.txt"; ditto "$out/old.app" "$there"; }

# The part $1, by itself: one that fails does not leave the others untried.
failed=
stage() {
  set +e
  (set -eE; "$1")
  local how=$?
  set -e
  [ $how = 0 ] && return
  failed="$failed $1"
  pkill -f 'MacOS/kode-emu|esp-emu' || true
  within 30 stopped || pkill -9 -f 'MacOS/kode-emu|esp-emu' || true
}

# ---- The two versions ----
npx --yes @tauri-apps/cli@2.13.1 signer generate --ci -p "" -w "$out/key" >/dev/null
npx --yes @tauri-apps/cli@2.13.1 signer generate --ci -p "" -w "$out/other-key" >/dev/null
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
build() {
  cat > "$out/build.json" <<J
{"version": "$1", "plugins": {"updater": {"pubkey": "$(cat "$out/key.pub")", "endpoints": ["http://127.0.0.1:$port/latest.json"]}}}
J
  tools/make_app.sh --bundles app --config "$out/build.json"
  # As for other Macs, but with no certificate.
  tools/sign_mac.sh "$bundle" -
}
build $old
ditto "$bundle" "$out/old.app"
build $new
ditto "$bundle" "$out/new.app"
# The new one in $out/$1, as a release has it; signed with the key $2.
feed() {
  rm -rf "$out/feed"; mkdir -p "$out/feed"
  cp "$out/$1"/* "$out/feed/"
}
package() { TAURI_SIGNING_PRIVATE_KEY=$(cat "$out/$3") node tools/make_feed.mjs "$1" $new "http://127.0.0.1:$port" "$out/$2"; }
package "$out/new.app" good key
# One with another engine too, and one whose window opens and has no Kode Dot.
ditto "$out/new.app" "$out/engine.app"
codesign --force --options runtime --preserve-metadata=entitlements --sign - "$out/engine.app/Contents/MacOS/solidcraft-cli"
codesign --force --options runtime --entitlements app/entitlements.plist --sign - "$out/engine.app"
package "$out/engine.app" engine key
ditto "$out/new.app" "$out/broken.app"
echo 'int main(int n, char **a) { return n != 2 || a[1][0] != 45; }' | cc -x c -o "$out/broken.app/Contents/MacOS/kode-emu" -
codesign --force --sign - "$out/broken.app/Contents/MacOS/kode-emu"
codesign --force --options runtime --entitlements app/entitlements.plist --sign - "$out/broken.app"
package "$out/broken.app" broken key
du -m "$out/new.app" | tail -1
# The checkout out of the way: only what the app carries is used.
mv target target-away; mkdir target; mv target-away/installer target/ 2>/dev/null || true
mkdir -p "$out/feed"
(cd "$out" && exec python3 -m http.server -d "$out/feed" -b 127.0.0.1 $port) > "$out/feed.log" 2>&1 &
trap 'kill %1 2>/dev/null || true' EXIT
# ---- The disk image, and from it to Applications ----
tools/make_installer.sh "$out/old.app" "$out/Kode-Emu.dmg"
rm -rf "$there"
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;" "$out/Kode-Emu.dmg"
hdiutil attach -quiet "$out/Kode-Emu.dmg"
open "/Volumes/Kode Emu"; sleep 4; picture installer
# What it asks a person, only to be seen.
"/Volumes/Kode Emu/Kode Emu.app/Contents/MacOS/kode-emu-app" > "$out/asks.log" 2>&1 &
asks=$!
sleep 5; picture asks; kill $asks; within 20 stopped
killall UserNotificationCenter || true # its question stays on the screen without it
"/Volumes/Kode Emu/Kode Emu.app/Contents/MacOS/kode-emu-app" --to-applications > "$out/moving.log" 2>&1 || bad "from the disk image"
within 120 on || bad "it did not open from Applications"
is $old || bad "another version in Applications"
sleep 5; picture nothing-newer # and no button for one
pgrep -fl "^$there" >/dev/null || bad "what runs is not the one in Applications"
if xattr -r "$there" | grep -q quarantine; then bad "it is still marked as a download"; fi
codesign --verify --deep --strict "$there"
[ "$(ls -A /Applications | grep -c '^\.kode-emu')" = 0 ] || bad "something left beside it"
ok "from the disk image to Applications, and it opens there"
quit
hdiutil detach -quiet "/Volumes/Kode Emu"

# ---- By itself, as it closes ----
itself() {
feed good
open "$there"
within 120 on || bad "the old one did not open"
within 90 said "$new is ready" || bad "it did not find the new one"
is $old || bad "it was put in place under a page that is open"
cat "$logs/update.txt"
said "brought: program [0-9]* MB$" || bad "more than the program came"
picture ready
quit
is $new || bad "it was not put in place"
codesign --verify --deep --strict "$there"
[ ! -e "$cache/update" ] || bad "something was left behind"
open "$there"
within 120 on || bad "the new one does not open"
within 20 test ! -e "$cache/before" || bad "the one before is still kept"
sleep 30
if said "is ready"; then bad "it wants to be updated again"; fi
quit
ok "from $old to $new by itself"
}
stage itself

# ---- With the button, and the same project open again ----
button() {
old_one
# Who presses it; and sealed again, as a Mac may end a program whose seal is broken.
echo 'setInterval(() => { const b = document.getElementById("restart-update"); if (!b.hidden && !b.disabled) b.click(); }, 3000);' >> "$there/Contents/Resources/ui/main.js"
codesign --force --options runtime --entitlements app/entitlements.plist --sign - "$there"
open "$there" --args "$there/Contents/Resources/examples/dimmer"
within 150 is $new || bad "the button did nothing"
within 120 on || bad "it did not open again"
grep -q dimmer "$out/open.json" || { cat "$out/open.json"; bad "it opened something else"; }
codesign --verify --deep --strict "$there"
quit
ok "with the button, and what was open is open again"
}
stage button

# ---- An engine, and nothing else but the program ----
engine() {
old_one
feed engine
open "$there"
within 120 on || bad "it did not open"
within 150 said "$new is ready" || bad "it did not find the new one"
cat "$logs/update.txt"
said "brought: cad [0-9]* MB, program [0-9]* MB$" || bad "other parts came"
quit
is $new || bad "it was not put in place"
codesign --verify --deep --strict "$there"
mkdir -p "$out/piece"
"$there/Contents/MacOS/kode-emu" design "$out/piece" batch '{"commands": [{"command": "component.create", "params": {"name": "block"}}, {"command": "solid.box", "params": {"length": 20, "width": 10, "height": 5}}]}' > /dev/null ||
  bad "the new engine does not draw"
"$there/Contents/MacOS/kode-emu" pcb "$out/piece" do '{"code": "return kelvin.build({parts: {J1: {symbol: \"Connector_Generic:Conn_01x02\", footprint: \"Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical\", value: \"3V3\"}, R1: {symbol: \"Device:R\", footprint: \"Resistor_SMD:R_0603_1608Metric\", value: \"330\"}}, nets: {\"+3V3\": [\"J1.1\", \"R1.1\"], GND: [\"J1.2\", \"R1.2\"]}, board: {place: \"auto\", size_mm: [20, 15]}, finish: {}})"}' > /dev/null
grep -q '(segment' "$out/piece/hardware/pcb/piece.kicad_pcb" || bad "no board is made"
ok "an engine by itself"
}
stage engine

# ---- One that does not open gives its place back ----
back() {
old_one
feed broken
open "$there"
within 120 on || bad "it did not open"
within 90 said "$new is ready" || bad "it did not find the new one"
quit
is $new || bad "it was not put in place"
open "$there"
sleep 15; picture broken
osascript -e 'with timeout of 20 seconds' -e 'tell application "Kode Emu" to quit' -e 'end timeout' || true
sleep 3
open "$there"
within 60 is $old || bad "the one before is not back"
within 120 on || bad "the one before does not open"
said "the one before is back" || bad "it does not say so"
codesign --verify --deep --strict "$there"
sleep 30
is $old && ! said "is ready" || bad "it was brought again"
quit
is $old || bad "it was put in place again"
[ ! -e "$cache/before" ] || bad "something of it is left"
rm -f "$cache/did-not-open"
ok "one that does not open gives its place back"
}
stage back

# ---- What is not to be trusted ----
trusted() {
refused() {
  old_one
  feed "$1"
  open "$there"
  within 120 on || bad "it did not open"
  within 90 said "no update" || bad "$1: it said nothing"
  cat "$logs/update.txt"
  quit
  is $old || bad "$1 was put in place"
  [ ! -e "$cache/update/new" ] || bad "$1 was kept"
  ok "refused: $1"
}
cp -R "$out/good" "$out/changed"
python3 - "$out/changed/Kode-Emu-program.tar.xz" <<'P'
import sys
with open(sys.argv[1], "r+b") as f:
    f.seek(5_000_000)
    b = f.read(1)
    f.seek(5_000_000)
    f.write(bytes([b[0] ^ 1]))
P
refused changed
cp -R "$out/good" "$out/strange"
node -p 'JSON.parse(require("fs").readFileSync(process.argv[1])).signed' "$out/good/latest.json" > "$out/said"
TAURI_SIGNING_PRIVATE_KEY=$(cat "$out/other-key") npx --yes @tauri-apps/cli@2.13.1 signer sign "$out/said" >/dev/null
node -p 'const f = require("fs"), [, s] = process.argv; JSON.stringify({ signed: f.readFileSync(s, "utf8"), signature: f.readFileSync(`${s}.sig`, "utf8").trim() })' \
  "$out/said" > "$out/strange/latest.json"
refused strange
rm "$out/feed/latest.json"
old_one
open "$there"
within 120 on || bad "with no feed it does not open"
quit
ok "with no one to answer, it opens as always"
}
stage trusted

# ---- Off this Mac ----
off() {
old_one
mkdir -p ~/.cursor
printf '{\n  "mcpServers": {\n    "other": {}\n  }\n}\n' > ~/.cursor/mcp.json
cp ~/.cursor/mcp.json "$out/cursor.json"
open "$there"
within 120 on || bad "it did not open"
curl -fsS -H 'Content-Type: application/json' -d '{"ai": "cursor", "on": true}' "$(page)api/connect"; echo
grep -q kode-emu ~/.cursor/mcp.json || bad "it was not connected"
# An AI's own, which outlives the window.
(sleep 600 | "$there/Contents/MacOS/kode-emu" mcp) > /dev/null 2>&1 &
sleep 2
osascript > "$out/menu.log" 2>&1 <<'A' &
with timeout of 30 seconds
  tell application "System Events" to tell process "Kode Emu"
    set frontmost to true
    click menu item "Uninstall Kode Emu…" of menu 1 of menu bar item 2 of menu bar 1
  end tell
end timeout
A
sleep 8; picture uninstall
osascript -e 'with timeout of 20 seconds' -e 'tell application "System Events" to tell process "Kode Emu" to key code 36' -e 'end timeout' || true
if within 60 test ! -e "$there"; then
  ok "from its menu"
else
  cat "$out/menu.log"
  echo "NOT TRIED: its menu, which this Mac lets no script press; what it starts, by itself:"
  pid=$(pgrep -f "^$there/Contents/MacOS/kode-emu-app" | head -1)
  "$there/Contents/MacOS/kode-emu" uninstall
  "$there/Contents/MacOS/kode-emu" uninstall --yes --after "$pid" > "$out/uninstall.log" 2>&1 &
  osascript -e 'with timeout of 20 seconds' -e 'tell application "Kode Emu" to quit' -e 'end timeout' || true
  within 90 test ! -e "$there" || { cat "$out/uninstall.log"; bad "the app is still there"; }
fi
sleep 3
stopped || { pgrep -fl 'MacOS/kode-emu|esp-emu'; bad "left running"; }
cmp ~/.cursor/mcp.json "$out/cursor.json" && [ "$(ls -A ~/.cursor)" = mcp.json ] || bad "the AI's settings are not as they were"
left=$(find ~/Library \( -iname '*kode-emu*' -o -iname '*kode emu*' -o -iname '*diy.kode.emu*' \) -prune 2>/dev/null || true)
[ -z "$left" ] || { echo "$left"; bad "left behind"; }
ls ~/.Trash || true
ok "nothing left of it"
}
stage off

[ -z "$failed" ] || { echo "FAILED:$failed"; exit 1; }
