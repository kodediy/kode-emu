# ir: the Kode Dot's infrared, in the tab

The Kode Dot's infrared, on its ESP32-C5, as an esp-emu virtual part: what
kode-emu's `ir.rs` does natively over the C5's `--cosim-tcp`, for the tab,
where the C5 runs in `web-tab/c5-worker.js`. It is not a J3 part:
kode-emu's catalogue does not list it, and the C5's worker plugs it in on its own.

## What it models

| What | How |
|---|---|
| The emitters | kode_slave_c5 drives them on IO24 (`TX`) with RMT, the marks on a 38 kHz carrier. The part reads IO24 as edges and turns the carrier back into marks and spaces; a space over 15 ms ends a frame |
| What an app sent | the last frame, read as NEC when it is one, as kode-sdk's `knec.c` reads it. Its state says `sent` (how many frames so far), `said` (`NEC addr=0x0102 cmd=0x7f80`, or how many marks), `nec_addr` and `nec_cmd` (decimal, empty when not NEC) and `symbols` (`mark/space` in microseconds) |
| A remote | the input `nec:ADDR,CMD` (decimal or `0x` hex) plays the NEC frame into the TSOP75338 on IO23 (`RX`) as it gives it, active low: low through each mark. IO23 is held high (no light) otherwise |

## What it does not model

- Other protocols than NEC: a frame that is not NEC is said as its marks.
- The carrier on the receiver side: the TSOP's output is already demodulated.
- Repeat codes from a held key.

## Build it

With Rust and its WebAssembly target, in this folder:

```sh
cargo test
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/kodedot_ir.wasm ir.wasm
```
