#!/bin/sh
# Open the Mac app as a person does, wait for its Kode Dot, take pictures of
# the window, close it, and see that nothing is left running.
#     tools/try_app.sh "Kode Emu.app" FOLDER
set -eu
app=$1
out=$2
mkdir -p "$out"
logs=$HOME/Library/Logs/Kode\ Emu
"$app/Contents/MacOS/kode-emu-app" > "$out/said.log" 2>&1 &
pid=$!
# A picture, but not at any price: the Mac may ask first who may take one.
shot() {
  screencapture -x "$1" &
  s=$!
  sleep 4
  kill $s 2>/dev/null || true
}
n=0
until grep -q 'the Kode Dot is at' "$out/said.log"; do
  n=$((n + 1))
  if [ $n -gt 120 ] || ! kill -0 $pid; then
    cat "$out/said.log"
    shot "$out/failed.png" || true
    exit 1
  fi
  sleep 1
done
echo "the Kode Dot on after $n s"
url=$(sed -n 's/.*the Kode Dot is at \([^ ]*\).*/\1/p' "$out/said.log" | head -1)
tried=0
node "$(dirname "$0")/try_table.mjs" "$url" "$out" || tried=1
node "$(dirname "$0")/try_open.mjs" "$url" "$out/open" || tried=1
# With the board that was made for it before, if any.
if [ -d "$HOME/try/board/hardware/pcb" ]; then
  node "$(dirname "$0")/try_board.mjs" "$url" "$out" "$HOME/try/board/hardware/pcb" & b=$!
  # Its drawings are not in the table's pictures: the window's own are taken when it says so.
  for way in schematic copper solid; do
    n=0
    until [ -e "$out/$way.there" ] || [ $n -gt 180 ] || ! kill -0 $b 2>/dev/null; do n=$((n + 1)); sleep 1; done
    shot "$out/board-$way.png" || true
    rm -f "$out/$way.there"
  done
  wait $b || tried=1
fi
shot "$out/window.png" || true
kept=$(ls "$logs"/*.jsonl | tail -1)
echo "its journal: $kept, $(wc -l < "$kept") events"
grep '"is":"pictures"' "$kept" | tail -1 || { echo "the page kept no figures"; tried=1; }
# Quit as Cmd-Q does. A Mac that asks first who may do so is not waited for.
osascript -e 'with timeout of 10 seconds' -e 'tell application "Kode Emu" to quit' -e 'end timeout' &
sleep 12
kill $! 2>/dev/null || true
if kill -0 $pid 2>/dev/null; then echo "it did not quit when asked"; kill $pid; fi
n=0
while pgrep -f 'MacOS/kode-emu|esp-emu' >/dev/null; do
  n=$((n + 1))
  [ $n -le 15 ] || { echo "left running:"; pgrep -fl 'MacOS/kode-emu|esp-emu'; exit 1; }
  sleep 1
done
echo "nothing left running"

# In English until a language is chosen, whatever this Mac is in; then in Spanish, its menus too.
emu="$app/Contents/MacOS/kode-emu"
spoken() { defaults read diy.kode.emu AppleLanguages | tr -d '() \n"'; }
[ "$(spoken)" = en-US ] || { echo "the Mac speaks to it in $(spoken), not en-US"; tried=1; }
"$emu" language es > /dev/null
"$app/Contents/MacOS/kode-emu-app" > "$out/said-es.log" 2>&1 &
pid=$!
sleep 15
shot "$out/window-es.png" || true
[ "$(spoken)" = es ] || { echo "the Mac speaks to it in $(spoken), not es"; tried=1; }
menus=$(osascript -e 'with timeout of 10 seconds' -e 'tell application "System Events" to get name of menu bar items of menu bar 1 of process "kode-emu-app"' -e 'end timeout' 2>&1) || true
echo "its menus: $menus"
kill $pid
"$emu" language en-US > /dev/null
echo "in Spanish it was tried too"
exit $tried
