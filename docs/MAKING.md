# Make an invention and see that it works

For whoever makes something with a Kode Dot, a person or an AI: how to put it
on kode-emu's table, run it and check it, before buying or building anything.
kode-emu runs the real app in an emulated Kode Dot, and what its servos move
follows real physics (MuJoCo). The pieces are drawn in it too, in the CAD it
carries ([how](#the-design)). It does not compile: the app comes compiled
([how](#compiling-the-app)).

## The loop

1. Make the project's folder (below), draw its pieces, and compile its app
   outside kode-emu.
2. Open it. What is miswired or missing is said: put it right and open it again.
3. Look at it: a picture shows a piece that is upside down, inside another or
   in the air better than any figure.
4. Test it: do what a person would do to it, and check what must happen.
5. When a check fails, look at what was measured, change the project, open it
   again and play the same test. Do not loosen a check to make it pass.
6. Read the log: what touched what, how near things came, what stopped and
   when, in the order it happened. It says why a check failed.
7. Say what was tested, what was not, and what is estimated.

With the Model Context Protocol (`kode-emu mcp`) those are the tools `design`,
`open`, `look`, `test` and `log`. From a terminal:

```sh
kode-emu design PROJECT TOOL '{"its": "arguments"}'   # one of the CAD's tools
kode-emu run PROJECT              # or open it in the app
kode-emu look --out shots/        # how it is, and two pictures
kode-emu test test.json           # played in its window
kode-emu log --follow              # what happens, as it happens
kode-emu review PROJECT test.json --out result/   # the same with no window
```

## The project's folder

```text
hardware/parts.json          the parts
hardware/circuit.json        the wires
hardware/assembly.json       the steps to put it together
hardware/design/<name>.sc    the design: the original, these three come from it
hardware/models/X.stl        each piece as the physics takes it, in millimetres
hardware/models/X.glb        the same piece as it is seen, with its colours
hardware/print/X.3mf         a printed piece, for the slicer (`print` in parts.json)
hardware/physics/design.xml  its weights, its joints and what each piece touches with
hardware/physics/scene.xml   the table: design.xml, and what is on it besides
firmware/<app>/              the app: an ESP-IDF project with kode-sdk
tests/*.json                 what must happen when it works
.kode/artifacts/firmware/<app>/<app>.bin   the app compiled by `kode build`
```

`firmware/<app>/build/`, where `idf.py build` leaves it, is looked at too; the
newest of the two runs. `examples/servo-arm` in kode-emu is a whole one.

Each thing has one original: change that, and take the rest from it again. The
design is the `.sc`; its models, its prints and its weights are never edited.

### What a part is called

A part has one `id` in parts.json, and it is called that everywhere: its wires,
its body in SolidCraft, its files (`lift-arm.stl`, `.glb`, `.3mf`), its actuator
and its sites.

- In English, lowercase, with hyphens: `lift-arm`. Kode's format takes letters,
  digits, `-` and `_`, and no two alike.
- It says what the part does in this project, not what it is: `lift`, not
  `servo1`. What it is goes in `name` ("Kode micro servo") and `emulate`.
- Two of a kind go by their place: `left` and `right`. Each part that is wired
  has its own line in the list, never `"qty": 2`.
- `name` is for people. For a piece you design, it is the `id` in words:
  `lift-arm` is "Lift arm".

```json
{ "title": "Barrier", "summary": "It lifts when the button is pressed.",
  "parts": [
    { "id": "dot", "name": "Kode Dot", "kind": "board", "model": "kode:dot" },
    { "id": "maker", "name": "Maker module", "kind": "module", "model": "kode:maker" },
    { "id": "lift", "name": "Kode micro servo", "kind": "actuator", "emulate": "sg90" } ] }
```

```json
{ "connections": [
    { "from": "lift.SIG", "to": "maker.GPIO12", "function": "pwm" },
    { "from": "lift.5V", "to": "maker.5V", "function": "power" },
    { "from": "lift.GND", "to": "maker.GND", "function": "ground" } ] }
```

- `emulate` says which of kode-emu's parts it is. Without it kode-emu goes by
  the part's name, and says so. A part it does not have is left out, and said.
- List the wires as well (`"kind": "cable"`), at least one for each line of the
  circuit that reaches a board. With fewer kode-emu says so; more is fine.
- Wire each part's supply too, 5V or 3V3 and GND: with one missing it does
  nothing, and kode-emu says which. A LED needs only GND; a button, GND or 3V3.
- The Maker's header has GPIO 8 to 21. Only 15 to 20 read a voltage.
- With a Robotics module (`"id": "robotics", "model": "kode:robotics"`) in place
  of the Maker, a motor's wires go from `left.1` and `left.2` to
  `robotics.AOUT1` and `AOUT2` (or `BOUT1` and `BOUT2`), a servo's to
  `robotics.GPIO11`, analog eyes to `GPIO16` to `18`, I2C to `GPIO8` (SCL) and
  `GPIO9` (SDA). `examples/line-follower` has them all.

| `emulate` | what it is | its pins | what a hand can do to it |
|---|---|---|---|
<!-- PARTS -->

## The design

Everything that is printed, holds or moves something is drawn in the project's
design, with the CAD that comes in kode-emu (SolidCraft's engine). A person can
open the same file in SolidCraft. Millimetres, z up, the table at z = 0.

`design` runs one of the CAD's tools and saves what it changes. To begin:

```json
{ "project": "/path/barrier", "tool": "skill_reference", "args": { "skill": "solidcraft-modeling" } }
{ "project": "/path/barrier", "tool": "find_commands", "args": { "query": "revolute joint", "detail": true, "limit": 3 } }
{ "project": "/path/barrier", "tool": "batch", "args": { "commands": [ { "command": "component.create", "params": { "name": "base" } } ] } }
{ "project": "/path/barrier", "tool": "screenshot", "args": {} }
```

`solidcraft-mechanisms` is its guide to joints. There is no need to open, save
or export: `open` makes `models/`, `design.xml` and, if there is none,
`scene.xml` again when the design has changed. Never write in those two folders
by hand but in `scene.xml`. A project whose `scene.xml` does not include
`design.xml` keeps the files it has.

What kode-emu goes by is names:

- **A component is a piece.** Call it as its part's `id` in `parts.json`. It
  gives its file, its body in the physics and what a test calls it. Each printed
  piece is a component of its own; those screwed together have a rigid joint.
- **The first component stays fixed to the table.** For something that moves
  about, a car or a cube to push, let it go:
  `occurrence.ground {"occurrence": "robot:1", "grounded": false}`.
- **A joint called as a servo's `id` is turned by that servo**, and one called
  as a motor's `id` by that motor. A servo's needs limits: the shortest pulse
  takes it to the lower and the longest to the upper, `[[-90, 90]]` for a whole
  turn of the horn. Pieces drawn in their place want `"flip": true` in
  `joint.create`. If it turns the wrong way, turn both `z` round.
- **Kode's things are points, not pieces.** A named joint origin with
  `"export_frame": true` says where one is, and kode-emu draws it and gives it
  its weight and its shape:

  ```json
  { "command": "joint.origin", "params": { "name": "kode:servo/lift", "occurrence": "base", "point": [0, 0, 31], "z": [1, 0, 0], "x": [0, -1, 0], "export_frame": true } }
  ```

  | name | where, and which way |
  |---|---|
  | `kode:servo/ID` | the middle of its bottom, z along the shaft, the cable towards -y. Case 12.2 by 22.8 (y from -6 to 16.8), ears to 32.5 at z 16 to 18.5, the horn's face at z = 31.7 |
  | `kode:dc-motor/ID` | the middle of the gearbox's shaft, whose outer end is at z = 9; the can towards -y |
  | `kode:tt-wheel/ID` | the wheel's outer face, the motor towards -z; radius 34.5. On the piece that turns, which may be an empty component |
  | `kode:dot` | the middle of its screen, x to its right, y up it, z out of it. Only if it rides on what you make |
  | `kode:robotics` | the same for the Robotics module |
  | `line:OUT1`…, or a sensor's `id` | where it looks from, along z |
- To see how something of Kode's fits, a component whose name begins with
  `kode:` may hold a model of it: it is left out of the table and the physics. A
  detailed one makes each change slower to take.
- **A piece touches as it is**, hollows too. If a simple shape will do,
  `body.collision` gives it one, or none.
- **Weights** come from the volume and the material: assign `PLA`
  (`material.assign`), or `body.mass` for something weighed. How a piece slides
  is `material.contact`; with none it is rubber on rubber.
- **Colours** are `appearance.assign`'s.

A `scene.xml` with a marble besides:

```xml
<mujoco model="scene">
  <include file="design.xml"/>
  <option timestep="0.0005" integrator="implicitfast" cone="elliptic"/>
  <worldbody>
    <geom name="table" type="plane" size="6 6 .01"/>
    <body name="marble" pos="-.01 0 .032">
      <freejoint/><geom type="sphere" size=".008" density="2500"/>
    </body>
  </worldbody>
</mujoco>
```

## What moves

What `design.xml` says for you, and `scene.xml` may say by hand. Both are
MuJoCo's own format, in metres, kilograms and radians, z up.

- Each servo has a `<position>` actuator **called as the part's `id`**, on a
  hinge. Its `ctrlrange` is where the shortest pulse (1000 µs) and the longest
  (2000 µs) take it. Its `forcerange` is its strength: without one it is
  infinitely strong, and a test proves nothing.
- A micro servo's figures, from an MG90S's data sheet and not measured:
  `kp="1.2" forcerange="-0.1765 0.1765"`, and on its joint
  `damping="0.01686" armature="5e-5"`. It weighs 13.4 g.
- A TT motor has a `<motor>` actuator called as the part's `id`, on the wheel's
  hinge; how hard it pushes is worked out from the module's bridge (0.4 A at
  most a motor). On its joint, estimated: `armature="1.7e-4"
  frictionloss=".0094" damping="1e-5"`.
- A sensor looks from a `<site>`, along the site's own z: `line:OUT1` to
  `line:OUT3` for the eyes of the part `line`, and one called as the part's
  `id` for a distance sensor. It does not see what it is fixed to, only what is
  beyond or moves apart. An eye sees the colour of what is in front of it, so a
  track is black tape drawn on something white, 0.3 mm thick.
- What a servo turns is a child of the servo's own body, whose mesh is the
  file its part has as `"model"`. For a Kode micro servo that is
  `examples/servo-arm/hardware/models/servo.stl` of kode-emu: its shaft
  is the z axis, its bottom is at 0 and its cable comes out towards -y. It is
  drawn then as it really is, with its wires, for which the part also has
  `"pins": { "SIG": [-2.5, -11, 4], "5V": [0, -11, 4], "GND": [2.5, -11, 4] }`.
- Give each body its real weight: a `density` of 1240 for solid PLA, less for
  a print with infill.
- Name every body that a test will talk about.
- Put a `<geom name="table" type="plane" size="6 6 .01"/>` under it all, and
  start with `<option timestep="0.0005" integrator="implicitfast"/>`.
- The Kode Dot and its Maker are put to the right of everything by kode-emu,
  and things bump into them: do not draw them.
- For a Kode Dot that rides on what you make, a `<site name="kode:dot">` on that
  body says where: the middle of its screen, x to its right, y up it, z out of
  it. `kode:robotics` puts the Robotics module on it. `kode:dc-motor/left`,
  `kode:tt-wheel/left` and `kode:servo/lift` draw Kode's own motor, wheel and
  servo (what follows the `/` is the part's `id`, and its wires come out of it).
  They are only drawn: give the body their weight and a simple shape to touch
  with.
- A motor, a wheel or a servo of Kode's is always drawn by these, never by a mesh
  or a shape of your own, even inside something: leave its mesh out, or in
  `group="3"`. The site's z is the shaft. Motor: the middle of the gearbox's
  shaft, its outer end at z = 9 mm, the can towards -y. Wheel: its outer face,
  the motor towards -z. Servo: its bottom, the shaft towards z, the cable towards -y.
- **The wires lay themselves.** Each connection of `circuit.json` between a
  part and the module is drawn, those of a part side by side, round whatever is
  in the way, moving pieces too, and loose enough for them to move. Do not draw
  them. All they need is where they leave the part: Kode's own servo and motor
  know it, and any other part says it with its `"model"`, the file its mesh is
  drawn from, and `"pins"`, where each is in that file, as the servo's above.
  A wire between two parts is not drawn yet.
- A print that closes a part in needs an opening for its wires. With none,
  kode-emu says so and draws no wire, rather than one through the wall.
  Wires that share an opening go beside or over each other: when they do not
  all fit, that is said too. In what `look` gives, `wires.crossed` is whose wires
  go through whose, and `inside`, how much of them is in a piece: both should be
  empty or 0.
- Only if you want one to go by a certain place: a `<site name="wire:lift/1">`
  there, and `/2`, `/3`… for more, for the wires of the part `lift`.
- A mesh in millimetres takes `scale="0.001 0.001 0.001"`, and collides as its
  convex hull: a fork or a box that must hold something needs simple shapes in
  its place (`group="3"`, which is not drawn, with `contype="0"
  conaffinity="0"` on the mesh).

## How the pieces look

What is drawn in the project's design has all this done. With files of your own,
beside each piece's `X.stl` put an `X.glb` taken from the same design: it is
drawn in its place, with the design's colours and smooth curves. The physics
goes on with the STL. The scene names only the STL, and with no GLB beside it
that is what is drawn, in its `rgba`. Call both as the piece's `id`.

In SolidCraft, give each body its colour (`appearance.assign`), and then for
each printed body, from the same pose:

```json
{ "command": "file.export", "params": { "path": "models/base.stl", "bodies": ["Base"], "chord": 0.05, "flat_faces": "compact", "curved_faces": "chord" } }
{ "command": "file.export", "params": { "path": "models/base.glb", "bodies": ["Base"], "chord": 0.005, "hierarchy": false } }
```

And for the slicer, with `"print": { "file": "print/base.3mf" }` in parts.json:

```json
{ "command": "file.export", "params": { "path": "print/base.3mf", "bodies": ["Base"], "chord": 0.01, "flat_faces": "compact", "curved_faces": "chord" } }
```

- Never print the physics' STL: its curves are coarse on purpose.
- `chord` is how far, in mm, a curve may be from the real one. 0.005 looks round
  from very near, and a flat face gets no more triangles than its edges ask for:
  the seven pieces of `examples/line-follower` are 54 000 between them.
- Export them all again whenever the design changes. A GLB that is over 1 mm from
  its STL is not drawn, and `look` says so in its `errors`.
- From another CAD: glTF's own axes and units, y up and metres, where the STL is
  z up.

## Compiling the app

It is an ESP-IDF project with kode-sdk, for the `esp32p4`, and needs ESP-IDF
6.1 or a later 6.1.x. No Kode Dot, account or key is needed.

1. See if it is there: `ls ~/.espressif/tools/activate_idf_v6.1*.sh`. If it is
   not, Espressif's installer puts it: on a Mac with Homebrew,
   `brew tap espressif/eim && brew install eim && eim install -i v6.1.1`
   ([their guide](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/get-started/macos-setup.html),
   with what else it needs; [Kode's](https://docs.kode.diy/build/setup.md)
   does it with windows). It downloads over 2 GB: ask the person first.
2. Start every new app from [kode-app-template](https://github.com/kodediy/kode-app-template),
   cloned into `firmware/<app>/`, with the app's name in its `CMakeLists.txt`. Keep its two files,
   `app_ao.c` and `app_main.c`, and its `appdata/`: Kode's catalog asks for them.
3. In that folder: `. ~/.espressif/tools/activate_idf_v6.1.1.sh && idf.py build`.
   The first time takes minutes. Then open the project again.

How to write it is in <https://docs.kode.diy/agents.md>.

In the app, a servo wants a pulse every 20 ms from ESP-IDF's MCPWM. kode-sdk's
`kode_pin_write_pwm()` goes in whole percents: 18 degrees or more a step.

J3's 5 V, which feed the servos, come from the USB cable. On the battery there
are none until the app calls `kode_pin_power_5v(true)`: call it before moving
anything, and go on if it says false. With the cable in it always does, as on
a real one, and as it starts it takes a second and a half. The emulated Kode
Dot has the cable in, until the person takes it out on its card.

## A test

A list of steps. By default all starts again before the first one, so the same
test gives the same. Times are the Kode Dot's own: a slow computer changes
nothing.

```json test
{ "settle_s": 2, "timeout_s": 120, "steps": [
  { "expect": { "body": "cube3", "z_mm": { "above": 30 } }, "for_s": 1, "say": "The tower stands" },
  { "picture": "before" },
  { "button": "top", "say": "Press the top button" },
  { "expect": { "body": "cube3", "z_mm": { "below": 25 } }, "timeout_s": 40, "say": "The tower comes down" },
  { "expect": { "servo": "servo-shoulder", "off_deg": { "below": 5 } }, "timeout_s": 3, "for_s": 1 },
  { "picture": "after" } ] }
```

What is done to it:

| step | what it does |
|---|---|
| `{"button": "top", "hold_ms": 150}` | a button: top, bottom, left, right, up, down |
| `{"tap": [205, 251]}` | a finger on the 410 × 502 screen |
| `{"tilt": [30, 0]}` | the Kode Dot held at a pitch and a roll, in degrees, as its motion sensor feels it |
| `{"part": "knob", "input": "set:position=80"}` | a hand on a part: see the table of parts |
| `{"hand": "cube1", "to_mm": [0, 50, 80], "for_s": 1}` | a hand takes a thing of the table there, and lets it go |
| `{"put": "post", "to_mm": [90, -172], "turn_deg": 0}` | a loose thing of the table there at once, still, and as it stood at the start; a third number is its height |
| `{"nfc": {"uid": "04a1b2c3", "text": "hello"}}` | an NFC tag on the Kode Dot; `null` takes it away |
| `{"rfid": {"em4100": "0123456789"}}` | a 125 kHz card on it; `null` takes it away |
| `{"ir": {"nec": {"addr": 4, "cmd": 8}}}` | a remote control pointed at it |
| `{"console": "text"}` | a line typed at its console |
| `{"wait": 2}` | seconds go by |

What is checked. The test ends at the first check that fails:

| step | what must be so |
|---|---|
| `{"expect": {...}, "timeout_s": 10, "for_s": 0}` | it is so before `timeout_s`, and stays so for `for_s` on end |
| `{"expect_console": "regex", "timeout_s": 10}` | the app has said it, or does before then |

- `"body"`: `x_mm`, `y_mm`, `z_mm` (its place), `moved_mm` (how far from where
  it was as the test began), `tilt_deg` (how far it leans from how it stood)
  and `touches` (the name of what it touches).
- `"servo"`: `sent_deg`, `angle_deg`, `off_deg` (between the two),
  `torque_mNm` and `overcome_ms` (how long it pulled all it could and was
  still over 5 degrees away).
- `"motor"`: `rpm`, `current_mA` and `stalled_ms` (how long it pushed all it
  could without turning).
- `"between": ["robot", "post"]`: how far one is from the other where they are
  nearest, `mm` now and `closest_mm` since the test began. Below 0 they touch,
  and 300 is that or more. Only between things that can move, by the name of
  the body that carries each whole. It goes by the shapes that collide.
- `"part"`: whatever it shows, such as a LED's `"on": true` or
  `"brightness": {"above": 0.5}`. `look` says what there is.

A measure is `{"above": a, "below": b}`, either or both. Pictures:

| step | what it keeps |
|---|---|
| `{"picture": "name"}` | the 3D table |
| `{"screenshot": "name"}` | the Kode Dot's screen |

Any step may have a `"say"`: a few words, in the person's language, that they
read in the window while it is played. `"forbid": ["regex"]` beside `steps`
fails the test if the console says it.

A good test also tries what should not happen: the barrier stays down until
the button is pressed (`"moved_mm": {"below": 1}, "for_s": 2`).

Keep it in the project's `tests/`, so that it is played again after each change.

Something may only happen while the invention moves: put it in its way, and
take it out again. `"go_on": true` plays the steps from how things are now, so
one may put a thing, read the log, and decide.

```json
{ "steps": [
  { "button": "top" },
  { "put": "post", "to_mm": [90, -172], "say": "The post, in its way" },
  { "expect_console": "in the way", "timeout_s": 10 },
  { "expect": { "between": ["robot", "post"], "closest_mm": { "above": 20 } }, "say": "It did not touch it" },
  { "put": "post", "to_mm": [0, 0], "say": "Out of its way" },
  { "expect_console": "On my way", "timeout_s": 3 } ] }
```

The answer has what `happened` meanwhile, from the log below.

When it fails:

- *a servo has had no pulse*: the pin in the app and the one in the circuit
  are not the same, or the app never got there. The console says how far.
- *`overcome_ms` in the hundreds*: the servo is not strong enough, or
  something is in its way. Less weight, a shorter lever, or move the obstacle.
- *`angle_deg` right and the thing in the wrong place*: the scene's geometry,
  or the turn goes the other way.

## The log

All that happens is kept as it happens, whatever the project: `kode-emu log`
in a terminal, the tool `log`, or `GET /api/log`. Each event is a JSON object
with its number `n`, what it `is`, the Kode Dot's `ms`, and `at`, the seconds of
the computer's clock.

| `is` | what happened |
|---|---|
| `touch`, `apart` | `a` and `b` touched, at `speed_mm_s`, `by` which of their pieces; and let go, after `for_ms` |
| `closest` | two things came this near, `mm` at `at_ms`, and went away again |
| `goes`, `stops` | a loose thing started to move, or is still, and where |
| `tips`, `upright` | it leans over 20 degrees from how it stood; and is up again |
| `hand`, `put` | a hand takes a thing or lets it go; a thing was put there |
| `buttons`, `finger`, `part` | what was done to the Kode Dot and to its parts |
| `console` | a line that it said |
| `state` | the Kode Dot runs, is off, or crashed |
| `step` | a test's step began or ended |
| `slow` | a picture of the window came late: after `for_ms`, of which its own work was `ours_ms` |
| `page_error`, `hidden` | something failed in the window; it was covered (it draws nothing then), or seen again |

Two more are figures, and are only given when they are asked for:

| `is` | what it says |
|---|---|
| `table` | ten times a second, what has changed. `bodies`: x, y, z in mm, where it faces and how far it leans in degrees. `servos`: sent and angle. `motors`: rpm. `sensors`: a distance sensor's mm (-1, nothing in reach), an eye's mV. `near`: mm between two things |
| `pictures` | each second, `per_second`, the longest one was waited for (`worst_ms`) and the most the window worked in one (`ours_ms`) |

```sh
kode-emu log                              # the last 200 events
kode-emu log --is touch,closest,stops     # only these
kode-emu log --is table --last 50         # where all was, these five seconds
kode-emu log --since 1200                 # what came after number 1200
```

An answer over HTTP or from the tool has the `last` number there is: ask from it
(`since`) to read on and miss nothing. The last 20 runs stay on this computer,
one file each: `~/Library/Logs/Kode Emu` on a Mac. With nothing running,
`kode-emu log` reads the newest. Nothing is sent anywhere.

## What it does not prove

The strength and speed of the servos come from a data sheet. Friction, the
play of a printed joint, a battery that sags and the wires' pull are not in it.
A servo moves here even when the app has not asked for the 5 V it needs on the
battery.
A motor's figures are a data sheet's too, and how a printed foot slides is a
guess: try more friction than you expect.
WiFi and Bluetooth need the C5's firmware.
