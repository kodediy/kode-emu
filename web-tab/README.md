# The Kode Dot in a browser tab

kode-emu's page (`web/`, unchanged) with nothing behind it: the whole Kode Dot
runs in the tab, and a server only hands out static files.

```sh
# ESP_WWW: the www/ folder of esp-emu-<version>-wasm.tar.gz (Espressif's releases)
web-tab/assemble.sh --esp ESP_WWW --fw KODEOS-merged.bin [--app APP.bin] [--sd CARD.img] [--c5 DIR]
python3 -m http.server -d target/web-tab 8092    # then http://127.0.0.1:8092/
```

Over plain http from another machine a browser gives the page no sound, no
microphone and no webcam: those need https, or localhost.

- `emu-worker.js` runs, in a worker: esp-emu's WebAssembly build (the P4),
  `crates/kodedot-web` as `board.wasm` and each part on J3 in a worker of its
  own, as Espressif's parts run. `board.wasm` is `crates/kodedot-board`'s
  `Dot`: the same board native kode-emu runs over its socket (`chips.rs`),
  answering the bus at once.
- `tab.js` goes in front of `sim.js` and stands in for the bridge's `/ws` and
  the few `api/` calls the page makes, speaking the same frames and JSON.
- `assemble.sh` lays it out in `target/web-tab/`, to serve as static files.

Query: `fw=` the flash image, `app=` an app put in kodeOS's mailbox (as
kode-emu's `write-region`), `sd=` a FAT card image, `bare` for nothing on J3
(else the Robotics module).

Checked in the tab, against kode-emu, each with a kode-sdk example or app:
the screen, touch, buttons, LED and haptic; the battery reaching the firmware
(`power`); the reset combo (BOT + LEFT held) and the page's Reset; the IMU and
magnetometer (`imu`); an NFC tag (`nfc_read`) and a 125 kHz card
(`rfid_read`) from the page; the speaker and the microphone (`audio`: a tone
the page sends is recorded, 2000 ms at 48 kHz); the SD card in and out; the
console (kcli); an app's .bin into kodeOS's mailbox; J3's parts plugged in and
out from the page while it runs (esp-emu 1.5.0's addPart; an LED still restarts
it, its pin being the board's), with their controls and states (the J3 demo: knob, LED,
button, servo), the Camera module (the camera SDK's `viewer`, shown a JPEG as
the webcam's) and the Robotics module; the USB cable: plugged from the page,
the computer (crates/kodedot-usb, the same one kode-emu runs) enumerates kodeOS
and opens its CDC-ACM port, and the console goes through it (`ping`, `pong`).

Wired the same way but not exercised yet: power-off (kodeOS refuses it on this
build: "low power not built"), what the SD card holds surviving a restart, a
part's screen (`part_render`, no OLED app at hand), the recorded sound being
the page's, and the real webcam and microphone (Chrome asks first).

USB's mass storage and HID keyboards and mice run the same code in the tab
(kodedot-usb's tests drive it against a fake device: mounting, copying in,
reading back, typing, the pointer), but no app with them was run in the tab.

The C5 runs too: kode_slave_c5 in a worker of its own (`c5-worker.js`),
joined to the P4 by esp-emu's `sdio-bridge.js` (`--c5` to assemble.sh).
- **Wi-Fi:** it scans and joins the emulator's network `kode-emu`. With
  `?relay=ws://127.0.0.1:8787/?token=...` it reaches the internet through
  Espressif's `esp-emu-relay` on this computer (`esp-emu-relay --token ...`),
  as a native run does by itself: an app's `http_get` of example.com answered
  200 in the tab.
- **The Bluetooth phone** (`ble-phone.js`): the page's Bluetooth panel on
  esp-emu's browser central, GATT done in JavaScript. It scans, connects and
  takes the MTU; but the central answers Pairing Not Supported, and kodeOS
  asks for an encrypted link as soon as a phone connects, so the board drops
  it: nothing past the connection works until esp-emu's central pairs.
- **The infrared** (`parts/ir`, plugged into the C5's pump): what an
  app sends is read back from IO24, and any signal goes into IO23. The carrier
  that an app chooses is not seen here: it is taken as 38 kHz. The SDK's
  ir_remote example learned a key from the page and sent it back.

Not in the tab yet:
- Pairing with the Bluetooth phone (above).
- Building: ESP-IDF does not run in a tab; a server would build the .bin.

Pace on an Apple M5 Pro, kode-emu against the tab: the Robotics demo 1.00 /
1.00x; kodeOS's animated welcome 1.00 / 0.76x; the camera streaming 800x600
0.98 / 0.60x. In the tab ~94% of the wall time is esp-emu's `run_batch` and
the board takes well under 1% (`{profile: ms}` to the worker says so): the
gap is the emulator's WebAssembly build, not this glue.
