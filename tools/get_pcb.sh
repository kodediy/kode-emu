#!/bin/sh
# Kelvin's own program without a window, which kode-emu makes circuit boards with
# (crates/kode-emu/src/pcb.rs), and KiCad's libraries that come in it: from its
# release, checked, into target/pcb/. The libraries stay packed, 9 MB and not
# 280: kode-emu unpacks them with the first board. The chips of its families of
# FPGAs and big processors are left out, a third of it all.
set -eu
version=0.3.2
cd "$(dirname "$0")/.."
here=$PWD
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) for=macos-arm64.dmg sha=3c39498e0046d55676069478a1e3b310fb865d5876e1d99b842a2735e65dad0b ;;
  Linux-x86_64) for=linux-x86_64.tar.xz sha=205d4cccc589cb0167dbabed458438bf3f675da297120ff09a5ab23069507949 ;;
  *) echo "get_pcb: no Kelvin $version for $(uname -sm)" >&2; exit 1 ;;
esac
[ "$(cat target/pcb/version 2>/dev/null)" = "$version" ] && exit 0
tmp=$(mktemp -d)
trap 'hdiutil detach -quiet "$tmp/disk" 2>/dev/null || :; rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/$for" "https://github.com/hridaya423/kelvin/releases/download/v$version/Kelvin-$for"
echo "$sha  $tmp/$for" > "$tmp/sum"
if command -v sha256sum >/dev/null; then sha256sum -c "$tmp/sum"; else shasum -a 256 -c "$tmp/sum"; fi >/dev/null
case "$for" in
  *.dmg)
    mkdir "$tmp/disk"
    hdiutil attach -quiet -readonly -nobrowse -mountpoint "$tmp/disk" "$tmp/$for"
    program=$(ls "$tmp"/disk/*.app/Contents/MacOS/kelvin)
    whole="$tmp/disk"
    data=$(dirname "$(dirname "$program")")/SharedSupport ;;
  *)
    tar -xJf "$tmp/$for" -C "$tmp"
    program="$tmp/Kelvin/app-$version/bin/kelvin"
    whole="$tmp/Kelvin"
    data="$tmp/Kelvin/app-$version/share/kicad" ;;
esac
rm -rf target/pcb
mkdir -p target/pcb/licenses "$tmp/libraries"
install -m 755 "$program" target/pcb/kelvin
cp -R "$data/symbols" "$data/footprints" "$tmp/libraries/"
chmod -R u+w "$tmp/libraries"
cd "$tmp/libraries/symbols"
for f in FPGA_* CPLD_* CPU_* DSP_* MCU_ST_* MCU_NXP_* MCU_Renesas_* MCU_Microchip_PIC* MCU_Microchip_SAM*; do rm -f "$f"; done
cd "$tmp/libraries"
# The list of each kind, with only those there are.
for f in sym-lib-table fp-lib-table; do
  while IFS= read -r line; do
    lib=$(printf %s "$line" | sed -n 's/.*(name "\([^"]*\)").*/\1/p')
    if [ -z "$lib" ] || [ -e "symbols/$lib.kicad_sym" ] || [ -e "footprints/$lib.pretty" ]; then printf '%s\n' "$line"; fi
  done < "$data/template/$f" > "$f"
done
cd "$here"
COPYFILE_DISABLE=1 tar -cJf target/pcb/libraries.tar.xz -C "$tmp/libraries" .
found=$(find "$whole" -name Kelvin-LICENSE.txt 2>/dev/null | head -1)
[ -n "$found" ] || { echo "get_pcb: Kelvin came without its licences" >&2; exit 1; }
cp "$(dirname "$found")"/* target/pcb/licenses/
echo "$version" > target/pcb/version
echo "Kelvin $version in target/pcb"
