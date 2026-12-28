# An arm of two servos, in MuJoCo

A prototype of the whole path: a real kode-sdk app, compiled outside kode-emu,
runs in the emulated Kode Dot and moves an arm designed in SolidCraft, with
MuJoCo working out the physics.

```text
firmware/servo_arm/   the app: it works out both angles and sends the pulses
bench.json            two servos on J3: the shoulder on IO12, the elbow on IO13
physics/arm.xml       the arm, as SolidCraft exports it, with its STL files
physics/scene.xml     the table, the tower of cubes and the servos' force
physics/link.py       kode-emu's servos into MuJoCo
```

```sh
# 1. The app, with ESP-IDF v6.1 and nothing of kode-emu
cd examples/servo-arm/firmware/servo_arm && idf.py build && cd -
# 2. The Kode Dot, with the app and its two servos
kode-emu run --app examples/servo-arm/firmware/servo_arm/build/servo_arm.bin --bench examples/servo-arm/bench.json
# 3. The arm (on a Mac, --view needs mjpython in place of python)
uv run --with mujoco --with websockets examples/servo-arm/physics/link.py --view
```

Press the Kode Dot's top button: the arm writes KODE in the air and knocks the
tower down.

## How they stay in step

kode-emu says each servo's pulse on the page's WebSocket with the emulated time
it changed at, `{"servo": {"name", "at_ns", "period_ns", "high_ns"}}`, and every
5 ms how far that time has come, `{"clock": ns}`. The physics runs up to there
and no further, so the result does not depend on how fast the computer emulates.

## What it does not do yet

- The arm shows in MuJoCo's window, not in kode-emu's.
- Nothing comes back: no sensor of the Dot feels the arm.
- Plugging a servo in or out restarts the Kode Dot (it did not before).
- The servos' force, speed and weight are an MG90S's data sheet, not measured.
