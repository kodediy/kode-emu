# The Kode Dot's radio

`kode_c5-<version>/` is the firmware of the Kode Dot's ESP32-C5,
[kode_slave_c5](https://github.com/kodediy/kode_slave_c5), built from that
release with ESP-IDF v6.1. Its code and configuration are the release's; of the
components it asks for, `iperf-cmd`, `ping-cmd` and `wifi-cmd` were left out,
which its configuration does not use, and `mqtt` is 1.2.0. kode-emu runs it in a
second esp-emu, so that an app has WiFi with nothing to install.

- `merged-binary.bin`: the flash of a new board, its vault blank.
- `kode_c5.elf`: the same build's symbols, which esp-emu needs to find the WiFi
  library's entry points. Its debug information is taken out.

`tools/carry_c5.sh` puts another release here, out of its build. The
`c5_slave.bin` in a KodeOS release is not enough: it has no symbols.

Without this folder kode-emu still works: it builds the same release with your
ESP-IDF on its first run.

The firmware is under the Apache License 2.0. `licenses/` has its text and the
notices of what is linked into it.
