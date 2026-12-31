# ir: the Kode Dot's infrared, in the tab

The Kode Dot's infrared, on its ESP32-C5, as an esp-emu virtual part, for the
tab, where the C5 runs in `web-tab/c5-worker.js`. How the circuit works is
`crates/kodedot-board/src/ir.rs`, the same that kode-emu has on a computer (see
"The infrared" in `docs/GUIDE.md`); this is only its wiring to IO24 (`TX`) and
IO23 (`RX`). It is not a J3 part: kode-emu's catalogue does not list it, and
the C5's worker plugs it in on its own.

- **What an app sent** is in its state: `sent` (how many so far), `said`, `nec_addr`
  and `nec_cmd` (decimal, empty when it is not NEC), `carrier_hz`, and
  `symbols` (`mark/space` in microseconds).
- **What is in front** comes as the input `play:METRES:SIGNALS`, such as `play:1:nec 0x00FF
  0x45` or `play:3:raw 40000 2400 600 1200`. `came` counts them, and `came_said` is
  what came of the last one.

What the tab does not have: the carrier that an app chooses. esp-emu gives
IO24 without it, and there is no debugger here to read it out of the C5's
registers, so all that an app sends is at 38 kHz.

## Build it

With Rust and its WebAssembly target, in this folder:

```sh
cargo test
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/kodedot_ir.wasm ir.wasm
```
