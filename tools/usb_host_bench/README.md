# USB host bench

A Kode Dot that is the USB host, with Espressif's own drivers: it says on its
console what is plugged into the USB-C and tries it. A keyboard's and a
mouse's reports are printed; a drive is listed, written and read back, with its
speed; a serial port is sent a line. `main/main.c` says what the board asks of
any app that wants this.

It needs ESP-IDF 5.5 and a clone of
[esp-usb](https://github.com/espressif/esp-usb):

```
ESP_USB=/path/to/esp-usb idf.py set-target esp32p4 build
kode-emu run --firmware FILE.bin
```

FILE.bin is the merged image (`idf.py merge-bin`). Then plug something in with
`{"usb_c": {"plug": "keyboard", "own_power": true}}` (docs/GUIDE.md).

In Kode Emu, on esp-emu 1.7.0: all four work, and a drive is written at some
590 KB/s and read at 630. It has not been run on a real Kode Dot.
