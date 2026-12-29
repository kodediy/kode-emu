# Line follower

A robot follows a black line, lifts the pot it finds at a stop and leaves it at the next one. It stands still while something is in its way and goes on when it is gone.

<p align="center">
  <img src="appdata/screenshots/1.png" alt="The app asks for the top button" width="24%">
</p>

## What you need

- A **Kode Dot** with kodeOS, and a **Robotics module** on it. Without the module the app asks for it.
- The robot of `examples/line-follower` in kode-emu, or one wired the same: two TT motors, a micro servo that lifts the fork, a line sensor with three analog eyes and a VL53L1X laser. Without the laser it says so, and drives without seeing what is in its way.
- A black line about 15 mm wide on something white. A stop is two marks across it, 110 mm apart.

## Using it

1. Put the robot on the line, the pot at a stop.
2. When it says "Press the top button", press it.
3. The same button stops it at any moment, and sets it going again. While the fork moves, it stops once the fork is there.
4. Hold the bottom button (BOT) to go back to kodeOS.

## What it does

- **Follows the line.** It learns the floor's white and the line's black as it goes.
- **Carries a pot.** It lifts it at a stop that has one, and leaves it at the next.
- **Waits.** It stops for what is nearer than 120 mm in front of it, and goes on half a second after it is gone.

## Not there yet

- **In a tight bend it does not see what is on the line.** The laser looks 13.5 degrees to each side, and there the line leaves its view.
- **It has only run on an emulated Kode Dot**, not on a real one.

---

## Building

- ESP-IDF **v6.1**, active in the terminal.
- kode-sdk v0.1.6 and the Robotics SDK v0.1.1, pinned in `main/idf_component.yml` and fetched on the first build.

```bash
idf.py build
```

The image is `build/line_follower.bin`. kode-emu takes it from there, or from the project's `.kode/artifacts/`.

It is made from [kode-app-template](https://github.com/kodediy/kode-app-template): `app_ao.c` holds the errand as states that never wait, and what waits (the laser, the screen) goes to its worker. It keeps the catalog's rules, but it is an example and is not in the catalog.

## Installing a build

With kodeOS on screen, send the image over the USB cable with `kcli.py`, the console tool in the KodeOS repository (`tools/kcli.py`):

```bash
python path/to/KodeOS/tools/kcli.py -p PORT install build/line_follower.bin
```

From an app that does not start, hold BOT and LEFT for about a second, which is a hardware reset.

## Tested

In kode-emu, with the tests of `examples/line-follower/tests/`: the whole errand, two in a row, something in its way on the straights, and the button in the middle of it.

## Credits and licence

The laser's settings are those of ST's Ultra Lite Driver for the VL53L1X, Copyright (c) 2018 STMicroelectronics, BSD-3-Clause.

GPL-3.0-or-later, with the additional permission for RFAL: see `LICENSE` and `NOTICE.md`.
