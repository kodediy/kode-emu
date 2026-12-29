#!/bin/sh
# SolidCraft's own program without a window, the CAD kode-emu draws with
# (crates/kode-emu/src/design.rs): from its release, checked, into target/cad/.
set -eu
version=0.77.0
cd "$(dirname "$0")/.."
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) for=macos-aarch64.zip sha=87e3f880736133bce0c5951803655e687809c9f5b19e792cc1914f8267aaa985 ;;
  Darwin-x86_64) for=macos-x86_64.zip sha=5e9e741b0b2bdb554afa381b080e99010bd91a870a3895d72c0f3cb32027ef74 ;;
  Linux-x86_64) for=linux-x86_64.tar.gz sha=a08192e8cc7cf81939b4c66b193b2ed805a3ddeda1e28fc08987d38a5ba4c0f8 ;;
  Linux-aarch64) for=linux-aarch64.tar.gz sha=2615b4b06363af311618c40050815ed916b112a49dd12879ef1d633b803209da ;;
  *) echo "get_cad: no SolidCraft $version pinned for $(uname -sm)" >&2; exit 1 ;;
esac
[ "$(cat target/cad/version 2>/dev/null)" = "$version" ] && exit 0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/$for" "https://github.com/tangency-labs/solidcraft/releases/download/v$version/solidcraft-cli-$version-$for"
echo "$sha  $tmp/$for" > "$tmp/sum"
if command -v sha256sum >/dev/null; then sha256sum -c "$tmp/sum"; else shasum -a 256 -c "$tmp/sum"; fi >/dev/null
case "$for" in *.zip) unzip -q "$tmp/$for" -d "$tmp" ;; *) tar -xzf "$tmp/$for" -C "$tmp" ;; esac
from="$tmp/solidcraft-cli-$version-${for%%.*}"
rm -rf target/cad
mkdir -p target/cad/licenses
mv "$from/solidcraft-cli" target/cad/
for f in LICENSE-APACHE LICENSE-MIT NOTICE THIRD-PARTY-LICENSES.txt; do mv "$from/$f" target/cad/licenses/; done
echo "$version" > target/cad/version
echo "SolidCraft $version in target/cad"
