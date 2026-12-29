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
hardware/design/          the pieces' design (SolidCraft): the original
hardware/models/          the pieces, in mm: what is drawn and moved
hardware/print/           the pieces to print, with finer curves
hardware/physics/         NEW: how it moves, MuJoCo's own format
firmware/servo_arm/       the app: it works out both angles and sends the pulses
```

```sh
# 1. The app, built outside kode-emu: either of these
cd examples/servo-arm && kode build firmware/servo_arm && cd -
cd examples/servo-arm/firmware/servo_arm && idf.py build && cd -
# 2. The Kode Dot, with the app and the arm on its table
tools/get_mujoco.sh          # once
kode-emu run examples/servo-arm --no-open
```

Then open `http://127.0.0.1:8765/ui/`. The Mac app (`tools/make_app.sh`) opens on
this project by itself, with the app in `.kode/artifacts/` already built; from it,
**Open…** or dropping it on the window opens any other project's folder, or an
app's `.bin`.

Press the Kode Dot's top button: the arm writes KODE in the air and knocks the
tower down.

## What is added to Kode's format

- **`"emulate": "sg90"`** on a part: which of kode-emu's parts it is. Kode's
  `kind` stops at `actuator`. Without it kode-emu goes by the part's name, and
  says so.
- **`hardware/physics/scene.xml`**: the joints, weights and motors, in MJCF, as
  SolidCraft exports it. An actuator is tied to a part by having its `id`: there
  is no table between them. Its meshes are the STL of `hardware/models/`; what is
  seen is the GLB beside each, with the design's colours and finer curves. Both
  come from `hardware/design/arm.sc` (docs/MAKING.md says how).

`sim.json` is not used. `canvas.json`, `scene.json` and `shape` are not read yet:
kode-emu lays the parts out by itself.

## How they stay in step

MuJoCo runs inside kode-emu (`crates/kode-physics`). It takes each servo's pulse
with the emulated time it changed at, and runs up to that time and no further, so
the result does not depend on how fast the computer emulates. The page draws what
it hears: where each body is, every 15 ms of emulated time.

## What it does not do yet

- Nothing comes back: no sensor of the Dot feels the arm.
- Plugging a servo in or out restarts the Kode Dot (it did not before).
- The servos are drawn as Kode's micro servo, but their force, speed and weight are
  an MG90S's data sheet, not measured.
- The folder has not been through `kode check` or the console.
