# Licences of kode-emu

This file says which licence applies to each part of this repository. Read it before you distribute kode-emu, or a firmware that you built with it.

| Part | Owner | Licence |
|---|---|---|
| everything that this file does not name below | Kode | GPL-3.0-or-later |
| `web/kode-dot.png`, the 3D models in `web/models/`, the logos in `web/brand/logos/` and the screenshots in `.github/img/` | Kode | the pictures and shapes of Kode's products, its logos and Kody: see the trademarks below |
| `web/vendor/three/`, `ui/vendor/RoundedBoxGeometry.js` | three.js authors | MIT (`web/vendor/three/LICENSE`) |
| `web/vendor/mqtt/` | the MQTT.js contributors | MIT (`web/vendor/mqtt/LICENSE`) |
| `web/vendor/codemirror/` | Marijn Haverbeke and others | MIT (`web/vendor/codemirror/LICENSE`) |
| `radio/kode_c5-*/`, the firmware of the Kode Dot's ESP32-C5, built | Kode and Espressif Systems | Apache-2.0; its text and the notices of what is linked into it are in `radio/licenses/` |
| `web/brand/web/dm-sans.woff2`, `web/brand/web/outfit.woff2` | the DM Sans and the Outfit project authors | SIL Open Font License 1.1 (`web/brand/OFL-dm-sans.txt`, `web/brand/OFL-outfit.txt`) |

The steps with which a Bambu Lab P1S gets ready and finishes, in `crates/kode-slicer/src/p1s-start.gcode` and `p1s-end.gcode`, follow [CaosMaker96's start and end for the P1S](https://github.com/CaosMaker96/Bambulab-P1S-Ultimate-Start-and-End-gCode); those of an A1 and an A1 mini, in `a1-start.gcode` and `a1-end.gcode`, follow the A1 of [Kiri:Moto](https://github.com/GridSpace/grid-apps); and what goes inside its files, in `crates/kode-slicer/src/pack.rs`, was learnt from [bambox](https://github.com/estampo/bambox) and [Kiri:Moto](https://github.com/GridSpace/grid-apps). The three are under the MIT licence:

- Copyright (c) 2025 CaosMaker96
- Copyright (c) 2026 estampo contributors
- Copyright 2014-2018 Stewart Allen

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions: The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## The code of Kode

Copyright (C) 2026 Kode.

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

The file `LICENSE` holds the full text of the GNU General Public License, version 3.

### Trademarks, under GNU GPL version 3 section 7(e)

This licence gives no right to use the names Kode, Kode Dot, kodeOS and Kody, or the character Kody, as trademarks. `TRADEMARKS.md` in the repository [`kodediy/.github`](https://github.com/kodediy/.github/blob/main/TRADEMARKS.md) says how you can use them.

## What kode-emu downloads

These are not in this repository, and each has its own licence:

- **esp-emu**, Espressif's emulator. kode-emu installs the pinned version on its first run with Espressif's installer, in its own cache. Its terms are Espressif's ([espressif/esp-emulator](https://github.com/espressif/esp-emulator)).
- **The C5's firmware**, [kode_slave_c5](https://github.com/kodediy/kode_slave_c5): the pinned release comes built in `radio/`. Without that folder, kode-emu fetches it from GitHub on its first run and builds it with your ESP-IDF, in its own cache. It is Espressif's esp-hosted slave with Kode's changes, under Apache-2.0 (its `NOTICE.md`).
- **Google Bumble**, the Bluetooth stack the phone runs on: kode-emu installs the pinned version from PyPI the first time a Kode Dot with its C5 runs, into a venv in its own tools folder. It is under Apache-2.0 ([google/bumble](https://github.com/google/bumble)). The phone's two controller acknowledgements in `crates/kode-emu/src/ble_phone.py` follow esp-emulator's `tools/bumble_test.py` (Apache-2.0, Espressif Systems).
- **Espressif's virtual parts**, in `parts/espressif/`: the `.wasm` modules of the examples kit of esp-emu 1.6.0 (`esp-emu-1.6.0-examples.tar.gz`), copied unchanged. Their sources are in [espressif/esp-emulator](https://github.com/espressif/esp-emulator) (`examples/parts`), under Apache-2.0; its licence is beside them (`parts/espressif/LICENSE`).
- **MuJoCo**, the physics: `tools/get_mujoco.sh` fetches the pinned library from PyPI (`mujoco_core`), and the Mac app carries it with its licences. It is under Apache-2.0 ([google-deepmind/mujoco](https://github.com/google-deepmind/mujoco)).
- **SolidCraft**, the design engine: `tools/get_cad.sh` fetches the pinned `solidcraft-cli` from its releases, unchanged. The Mac app carries it with its licences and those of what it is made of. It is under MIT or Apache-2.0 ([tangency-labs/solidcraft](https://github.com/tangency-labs/solidcraft)). SolidCraft is its owner's name, used here only to say what this is made with; kode-emu is not theirs, nor endorsed by them.
- **Kelvin**, what circuit boards are made with: `tools/get_pcb.sh` fetches the pinned program from its releases, unchanged. The Mac app carries it with its licence and its notices. It is under GPL-3.0-or-later, and its source is [hridaya423/kelvin](https://github.com/hridaya423/kelvin), at the tag of the version that `tools/get_pcb.sh` names. It is a port of [KiCad](https://www.kicad.org) and is not theirs; kode-emu is not of either, nor endorsed by them.
- **KiCad's libraries** of symbols and footprints, which come with Kelvin: kode-emu carries them without those of the biggest chips. They are under CC-BY-SA 4.0 with KiCad's exception, by which a board made with them is yours ([their licence](https://www.kicad.org/libraries/license/)).
- **The Rust crates** in `Cargo.lock`, downloaded by `cargo build`. Each one says its licence on crates.io.
- **The firmware** that kode-emu builds and runs: [kode-sdk](https://github.com/kodediy/kode-sdk), [kodeOS](https://github.com/kodediy/KodeOS) and the apps. Their `NOTICE.md` files say which licence applies to each part.
