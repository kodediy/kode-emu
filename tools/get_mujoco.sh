#!/bin/sh
# MuJoCo, the physics, for crates/kode-physics: its library and its headers,
# from Google DeepMind's own wheel, checked, into target/mujoco/.
set -eu
version=4.2.0
cd "$(dirname "$0")/.."
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64)
    url=74/27/5e09058d58ac6f796b75d8d145f6f5d5630155ba645421674f38f1df9d3a/mujoco_core-4.2.0-cp312-cp312-macosx_11_0_arm64.whl
    sha=cf0caa39b96aba0fc6b4a0264aecc93153b74f870c915fdafcdc8b81e0b3f914 ;;
  Linux-x86_64)
    url=e8/43/fb3ad13aff92a8915534c9e364eb9847a89a172ea64e8ac243aa03932f09/mujoco_core-4.2.0-cp312-cp312-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl
    sha=01a061366563c2222101f8a8cb72d8b6d121fcf050119eec2358b695f8cd1841 ;;
  Linux-aarch64)
    url=e9/fd/445c5720311e9841bf49bfb099250f0e9f23cfbc408356eebf34f56d84bf/mujoco_core-4.2.0-cp312-cp312-manylinux_2_27_aarch64.manylinux_2_28_aarch64.whl
    sha=563778aa4bf08a3aa6cb544371dc3e8b7c14d1fd2df338fd30198b1ff3308fa6 ;;
  *) echo "get_mujoco: no MuJoCo $version pinned for $(uname -sm)" >&2; exit 1 ;;
esac
[ "$(cat target/mujoco/version 2>/dev/null)" = "$version" ] && exit 0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/w.zip" "https://files.pythonhosted.org/packages/$url"
echo "$sha  $tmp/w.zip" > "$tmp/sum"
if command -v sha256sum >/dev/null; then sha256sum -c "$tmp/sum"; else shasum -a 256 -c "$tmp/sum"; fi >/dev/null
unzip -q "$tmp/w.zip" 'mujoco/libmujoco*' 'mujoco/include/*' '*/licenses/*' -d "$tmp/w"
rm -rf target/mujoco
mkdir -p target/mujoco/lib
mv "$tmp"/w/mujoco/libmujoco* target/mujoco/lib/
mv "$tmp/w/mujoco/include" target/mujoco/include
mv "$tmp"/w/*/licenses target/mujoco/licenses
# The name the linker looks for, beside the versioned one the program loads.
case "$(uname -s)" in
  Darwin)
    # Its own name says it is in a framework: here it is a file on the rpath.
    install_name_tool -id "@rpath/libmujoco.$version.dylib" "target/mujoco/lib/libmujoco.$version.dylib"
    codesign --force --sign - "target/mujoco/lib/libmujoco.$version.dylib"
    ln -s "libmujoco.$version.dylib" target/mujoco/lib/libmujoco.dylib ;;
  *) ln -s "libmujoco.so.$version" target/mujoco/lib/libmujoco.so ;;
esac
echo "$version" > target/mujoco/version
echo "MuJoCo $version in target/mujoco"
