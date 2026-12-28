#!/bin/sh
# Open the Mac app as a person does, wait for its Kode Dot, take pictures of
# the window, close it, and see that nothing is left running.
#     tools/try_app.sh "Kode Emu.app" FOLDER
set -eu
app=$1
out=$2
mkdir -p "$out"
"$app/Contents/MacOS/kode-emu-app" > "$out/said.log" 2>&1 &
pid=$!
n=0
until grep -q 'the Kode Dot is at' "$out/said.log"; do
  n=$((n + 1))
  if [ $n -gt 120 ] || ! kill -0 $pid; then
    cat "$out/said.log"
    screencapture -x "$out/failed.png" || true
    exit 1
  fi
  sleep 1
done
echo "the Kode Dot on after $n s"
url=$(sed -n 's/.*the Kode Dot is at \([^ ]*\).*/\1/p' "$out/said.log" | head -1)
for t in 5 20 35; do
  sleep 15
  screencapture -x "$out/$t.png" || true
  curl -s "${url}api/stats"
  echo
done
curl -s "${url}api/scene" | head -c 300
echo
osascript -e 'tell application "Kode Emu" to quit' || kill $pid
n=0
while pgrep -f 'kode-emu|esp-emu' >/dev/null; do
  n=$((n + 1))
  [ $n -le 15 ] || { echo "left running:"; pgrep -fl 'kode-emu|esp-emu'; exit 1; }
  sleep 1
done
echo "nothing left running"
