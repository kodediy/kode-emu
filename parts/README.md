# parts

The virtual parts kode-emu plugs into the Kode Dot's expansion header J3:
`.wasm` modules that esp-emu runs inside itself (`--cosim-board`). kode-emu
copies them where esp-emu looks for them when a part is plugged in, and again
whenever one here changes.

| Folder | What is in it |
|---|---|
| `espressif/` | Espressif's parts, the `.wasm` modules of esp-emu 1.6.0's examples kit, unchanged, with their licence (Apache-2.0). Their sources are in [espressif/esp-emulator](https://github.com/espressif/esp-emulator) (`examples/parts`). |
| `ov5640/` | Kode's Camera module (KDCAM001): an OV5640 on its DVP bus, shown the page's webcam. Rust, built to `ov5640.wasm` (its README says how). |
| `at8833/` | Kode's Robotics module (KDROB001): its dual H-bridge with a TT gear motor on each output, and an SG90 servo. Built to `at8833.wasm`. |
| `ir/` | The infrared of the ESP32-C5, for the Kode Dot in a browser tab (`web-tab/`): any signal, in and out. Built to `ir.wasm`. On your computer kode-emu does this itself, with the same circuit (`kodedot-board`'s `ir.rs`). |

`crates/kode-emu/src/parts.rs` names each part, its pins and its controls.
A part's `.wasm` is committed beside its source: rebuild it when the source
changes.
