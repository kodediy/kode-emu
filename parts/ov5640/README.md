# ov5640: the Kode Camera module

The Kode Camera module (KDCMR001) as an esp-emu virtual part: an OmniVision
OV5640 on the Kode Dot's J3, over DVP, in its colour-bar test mode. Made from
esp-emulator's OV2640 example part (`examples/parts/ov2640`, Apache-2.0,
Espressif Systems), for what the Kode Camera SDK (`kode-camera-sdk`) and
`esp_cam_sensor`'s OV5640 driver ask of the sensor. The official Camera app
of apps.kode.diy runs on it.

## What it models

| What | How |
|---|---|
| Being found | SCL and SDA held high, PWDN held low: the module's resistors (R401, R402, R502), the fingerprint the SDK reads before it drives anything |
| SCCB | I2C at `0x3C`, 16-bit register addresses; the chip ID `0x56 0x40` in `0x300A`/`0x300B`; every other register keeps what was written |
| Reset and power-down | `0x3008` bit 7 resets every register, bit 6 stops the frames; `0x4202`'s low nibble stops them too |
| The output | the size in `0x3808` (width) and `0x380A` (height); the format in `0x4300` with the mux `0x501F`: RGB565 (`0x61` and `0x6F`, the two byte orders), YUV422 (`0x30`-`0x33`), Y8 (`0x10`), RAW8 (mux `0x03`), JPEG (`0x3821` bit 5) |
| The frames | the eight colour bars at that size and format, about 14.3 a second (the module's 24 MHz clock on the 800 x 600 table), or its scene |
| The scene | the last picture it was shown, a JPEG of any size (a webcam's) or RGB888 of 800 x 600, scaled to fill whatever size is programmed (the middle kept), the 5 MP still too; it asks for 800 x 600 |
| The focus MCU | once its firmware is written at `0x8000` and `0x3000` lets it go, `0x3029` reads idle (`0x70`); trigger (`0x03`) focuses, release (`0x08`) idles, set and get step (`0x1A`, `0x1B`) keep the lens in `0x3028`; `0x3023` reads 0, each command done |
| The scene's light | `0x56A1`, the average luma, reads a lit room |

## What it does not model

- A scene of its own: what it sends is the bars or a picture it was shown.
- Exposure, gain, white balance, mirror and flip, and the lens: they are
  stored and read back, and change nothing in the frames.
- The PLL and timing registers: the rate is fixed, or what `set:fps=` asks.
- PWDN driven by the firmware: the sensor runs whatever PWDN is.
- A JPEG made by the sensor: in JPEG mode it sends only what it was shown.

## Interactions

`set:fps=<n>` sets the frame rate, from 1 to 60 a second. Its state shows
the format, size, rate and frames sent, as the OV2640 does, and `streaming`
and `focus`. `part camera video-format` and `part camera video FILE` on the
control port show it a picture, a JPEG or 800 x 600 RGB888; its state's
`scene` says the size of the one it keeps. The page's **Webcam** sends it
the Mac's camera this way.

## Build it

With Rust and its WebAssembly target (`rustup target add
wasm32-unknown-unknown`), in this folder:

```sh
cargo test
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/ov5640.wasm .
```

`cargo` fetches esp-part, Espressif's part SDK, from esp-emulator at v1.3.0,
the esp-emu kode-emu runs.
