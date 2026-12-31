# How kode-emu is built

The Kode Dot runs in two places with the same code: on your computer
(`kode-emu run`) and in a browser tab (`web-tab/`). This page says what each
layer is, and who carries the messages between them in each place.

## The layers

```
 ┌────────────────────────────────────────────────────────────────────┐
 │ The page (web/): sim.js (the protocol, the screen, the buttons,     │
 │                  the cards), bench.js (the 3D bench), code.js,      │
 │                  apps.js                                            │
 └──────────────▲─────────────────────────────────────────────────────┘
                │ the page's protocol: frames 'K' 'D' type len payload
                │ (FB_RECT, PANEL, LED, PCM, TOUCH, BUTTONS…) and JSON
 ┌──────────────┴─────────────────────────────────────────────────────┐
 │ The bridge: on your computer, bridge.rs (a WebSocket, /ws)          │
 │             in a tab, tab.js and emu-worker.js                      │
 └──────────────▲─────────────────────────────────────────────────────┘
                │ the same functions: crates/kodedot-board (page, proto)
 ┌──────────────┴─────────────────────────────────────────────────────┐
 │ The board: kodedot-board's Dot (the I2C chips of kodedot-chips, the │
 │ DSI panel, NFC on SPI, 125 kHz RFID, the I2S codec, the USB port)   │
 │ The computer on the USB cable: kodedot-usb, stepped                 │
 │ What is on J3: .wasm parts (Espressif's, and Kode's modules)        │
 └──────────────▲─────────────────────────────────────────────────────┘
                │ esp-emu's co-simulation bus (protobuf): I2C, SPI,
                │ GPIO, PWM, I2S, DSI, USB host, analog
 ┌──────────────┴─────────────────────────────────────────────────────┐
 │ esp-emu (Espressif): the ESP32-P4, one instruction at a time,       │
 │ running the real firmware (kodeOS and the app), unchanged           │
 └────────────────────────────────────────────────────────────────────┘
```

The rule: **what is "the Kode Dot" lives in crates with no sockets and no
threads** (`kodedot-chips`, `kodedot-board`, `kodedot-usb`, `cosim`). The same
code then runs on your computer and in a tab, and a fix is a fix for both.
Only who carries the messages changes.

## On your computer

- `kode-emu run <project>` builds the app with ESP-IDF, boots the official
  kodeOS (downloaded and verified) and installs the app in its mailbox
  (`app_pending`), as on the board.
- It starts **two native esp-emu**: the P4 and the C5 (Wi-Fi, Bluetooth, the
  infrared; Kode's `kode_slave_c5`), joined by Espressif's ESP-Hosted bridge.
- `chips.rs` carries the `Dot` over the co-simulation socket (`--cosim-tcp`)
  on a thread; `bridge.rs` joins it to the page over a WebSocket and serves
  `web/`.
- The USB computer (`kodedot-usb`) runs on a thread of its own, on the
  system's clock.
- esp-emu loads the `.wasm` parts itself (`--cosim-board`).
- What esp-emu lacks of the P4 is done over its debugger port (`--gdb`), which takes
  one client: `registers.rs` holds it, and lends it to `uarts.rs` (parts on
  UART2 to UART4), `touch_pads.rs` (the touch sensor, whose registers it answers from
  a handler of its own in the chip), `freed_i2c.rs` (pins an app has taken its I2C
  off) and `usbc.rs` (which connector the USB-OTG is on).

## In a browser tab

Everything is in the tab; the server only hands out static files.

- `web-tab/tab.js` goes in front of `sim.js` and **stands in for the
  WebSocket** with an object that talks to a worker. `sim.js` and `bench.js`
  are the same files.
- `web-tab/emu-worker.js` does in the tab what `bridge.rs` does:
  - it runs **Espressif's WebAssembly esp-emu** (`WasmEmulator`, its
    `CosimPump`);
  - it loads `board.wasm` (`crates/kodedot-web`: the same `Dot` and the same
    `kodedot-usb`, built for WebAssembly) as a peer of the bus that answers
    at once;
  - each part of J3 runs in a worker of its own (Espressif's
    `part-worker.js`);
  - parts in and out, the camera (the webcam's JPEG), NFC, RFID, the SD,
    the microphone, the console, installing a `.bin` (written into the live
    flash).
- `web-tab/c5-worker.js` runs the C5 in a worker of its own, joined to the P4
  by esp-emu's `sdio-bridge.js`.
- `web-tab/assemble.sh` lays out the static folder: the page, Espressif's
  WebAssembly, `board.wasm`, the parts, the catalogue (`kode-emu catalogue`)
  and the firmware.
- The USB computer is stepped on the page's clock (`kd_tick`).

## Whose is what

| Piece | Whose |
|---|---|
| The chips' emulation (the CPU, the P4's and the C5's peripherals, DSI, SDMMC, USB-OTG) | Espressif: esp-emu, a closed binary, native and WebAssembly |
| The generic parts (a button, SHT31, an OLED…) | Espressif: the `.wasm` of its examples |
| The Kode Dot: its chips, the panel, NFC, RFID, the codec, the USB host | Kode, here |
| Kode's modules (Robotics, Camera), the page, the 3D bench and its models | Kode, here |

## Pace (Apple M5 Pro)

| | On the computer | In a tab (Chrome) |
|---|---|---|
| The Robotics demo | 1.00x | 1.00x |
| kodeOS, its animated welcome | 1.00x (73 % of one core) | 0.76x |
| The Camera module streaming 800x600 | 0.98x | 0.60x |

In a tab 94 % of the time is Espressif's `run_batch`; the board and the glue
take under 1 %. Safari on the same Mac ran the welcome at 0.50x, and on an
iPhone at 0.20x. The numbers and what would help are in
[esp-emulator#53](https://github.com/espressif/esp-emulator/issues/53).

## Open questions

- The bridge exists twice: in Rust on the computer (`bridge.rs`) and in
  JavaScript in a tab (`emu-worker.js`). They share the board and the
  protocol, but plugging parts, the SD and installing apps are written twice.
- Building does not run in a tab: an app for the tab comes as a `.bin`.
- Pairing with the Bluetooth phone in a tab waits for esp-emu's browser
  central, which answers Pairing Not Supported.
