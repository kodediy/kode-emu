# An arm of two servos, as a Kode project

A trial of Kode's own project folder in kode-emu, with a real app: it runs in
the emulated Kode Dot and moves an arm designed in SolidCraft, with MuJoCo
working out the physics. The folder is the one of
[hardware.md](https://api.kode.diy/agents/hardware.md) and
[files.md](https://api.kode.diy/agents/files.md):

```text
blueprint.json            the project's name
hardware/parts.json       the Dot, the Maker, two servos and three printed pieces
hardware/circuit.json     the wires: the shoulder on GPIO12, the elbow on GPIO13
hardware/assembly.json    the steps
hardware/models/          the pieces, in mm: what is printed, drawn and moved
hardware/physics/         NEW: how it moves, MuJoCo's own format
firmware/servo_arm/       the app: it works out both angles and sends the pulses
```

```sh
# 1. The app, built outside kode-emu: either of these
cd examples/servo-arm && kode build firmware/servo_arm && cd -
cd examples/servo-arm/firmware/servo_arm && idf.py build && cd -
# 2. The Kode Dot, with the app and its two servos
kode-emu run examples/servo-arm
# 3. The arm (on a Mac, --view needs mjpython in place of python)
uv run --with mujoco --with websockets tools/physics.py examples/servo-arm --view
```

Press the Kode Dot's top button: the arm writes KODE in the air and knocks the
tower down.

## What is added to Kode's format

- **`"emulate": "sg90"`** on a part: which of kode-emu's parts it is. Kode's
  `kind` stops at `actuator`. Without it kode-emu goes by the part's name, and
  says so.
- **`hardware/physics/scene.xml`**: the joints, weights and motors, in MJCF, as
  SolidCraft exports it. An actuator is tied to a part by having its `id`: there
  is no table between them. Its meshes are those of `hardware/models/`.

`sim.json` is not used. `canvas.json`, `scene.json` and `shape` are not read yet:
kode-emu lays the parts out by itself.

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
- The folder has not been through `kode check` or the console.
