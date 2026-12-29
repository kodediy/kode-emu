#!/bin/sh
# kode-cad, the design engine kode-emu carries (crates/kode-emu/src/design.rs):
# SolidCraft's, pinned, with the small program in cad/ instead of its own, which
# leaves out what is not used here. Into target/cad/, with its licences.
# The first time it takes long (650 crates) and 8 GB of memory.
set -eu
version=0.77.0
commit=9f5429a56d39794717010ffa9141cbd9dfb0bf26
cd "$(dirname "$0")/.."
here=$(pwd)
made="$version $(cat cad/Cargo.toml cad/build.rs cad/src/main.rs tools/get_cad.sh | cksum)"
[ "$(cat target/cad/version 2>/dev/null)" = "$made" ] && exit 0
src=target/cad/src
if [ "$(git -C "$src" rev-parse HEAD 2>/dev/null)" != "$commit" ]; then
  rm -rf "$src"
  git clone --quiet --depth 1 --branch "v$version" https://github.com/tangency-labs/solidcraft "$src"
  [ "$(git -C "$src" rev-parse HEAD)" = "$commit" ] || { echo "get_cad: v$version is not the commit pinned here" >&2; exit 1; }
fi
git -C "$src" checkout --quiet -- .
rm -rf "$src/apps/kode-cad"
cp -R cad "$src/apps/kode-cad"
# Plugins bring a whole WebAssembly compiler, and kode-emu has none.
sed 's/^\(solidcraft-engine = { workspace = true\), features = \["plugins"\] }/\1 }/' "$src/crates/mcp/Cargo.toml" > "$src/mcp.toml"
mv "$src/mcp.toml" "$src/crates/mcp/Cargo.toml"
(cd "$src" && CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_STRIP=symbols \
  cargo build --release -p kode-cad --target-dir "$here/target/cad/build")
cp target/cad/build/release/kode-cad target/cad/kode-cad
mkdir -p target/cad/licenses
for f in LICENSE-APACHE LICENSE-MIT NOTICE THIRD-PARTY-LICENSES.txt; do cp "$src/$f" target/cad/licenses/; done
echo "$made" > target/cad/version
echo "kode-cad $version in target/cad"
