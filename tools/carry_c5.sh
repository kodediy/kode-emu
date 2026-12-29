#!/bin/sh
# The C5's firmware that kode-emu carries (radio/), out of a finished build of
# kode_slave_c5 at the release crates/kode-emu/src/c5.rs pins:
#
#   . $IDF_PATH/export.sh && tools/carry_c5.sh kode_slave_c5/build
#
# (`idf.py set-target esp32c5 build merge-bin`, with ESP-IDF v6.1.) The ELF goes
# without its debug information, which esp-emu does not read.
set -eu
build=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
version=$(sed -n 's/^pub const C5_VERSION: &str = "\(.*\)";/\1/p' crates/kode-emu/src/c5.rs)
out="radio/kode_c5-$version"
rm -rf radio/kode_c5-*
mkdir -p "$out"
riscv32-esp-elf-objcopy --strip-debug "$build/kode_c5.elf" "$out/kode_c5.elf"
cp "$build/merged-binary.bin" "$out/merged-binary.bin"
chmod 644 "$out"/*
ls -l "$out"
