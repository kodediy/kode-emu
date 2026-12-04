# parts

The virtual parts kode-emu plugs into the Kode Dot's expansion header J3:
`.wasm` modules that esp-emu runs inside itself (`--cosim-board`). kode-emu
copies them where esp-emu looks for them when a part is plugged in, and again
whenever one here changes.

| Folder | What is in it |
|---|---|
| `espressif/` | Espressif's parts, the `.wasm` modules of esp-emu 1.3.0's examples kit, unchanged, with their licence (Apache-2.0). Their sources are in [espressif/esp-emulator](https://github.com/espressif/esp-emulator) (`examples/parts`). |

`crates/kode-emu/src/parts.rs` names each part, its pins and its controls.
