#!/bin/sh
# SolidCraft's own program without a window, the CAD kode-emu draws with
# (crates/kode-emu/src/design.rs): from its release, checked, into target/cad/.
set -eu
version=0.79.0
cd "$(dirname "$0")/.."
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) for=macos-aarch64.zip sha=0819322b95c7ba921c8305ce9294bb16d8e6e1c9ba6ba274b1b7c38c2a49f0d1 ;;
  Darwin-x86_64) for=macos-x86_64.zip sha=fac5e4b6d4f52c2535ca58a4f14e69c8c36b6633e90a7c548e81bece63c30fea ;;
  Linux-x86_64) for=linux-x86_64.tar.gz sha=c77785a39ba873d269dad803162bb5a4a3c06e96f4977acc9e7e2971195039aa ;;
  Linux-aarch64) for=linux-aarch64.tar.gz sha=be32cfce0b9336020c9c96e33ada4498cdad658105e4c5632bd26661273ae04a ;;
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
