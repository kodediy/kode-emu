# Make an invention and see that it works

For whoever makes something with a Kode Dot, a person or an AI: how to put it
on kode-emu's table, run it and check it, before buying or building anything.
kode-emu runs the real app in an emulated Kode Dot, and what its servos move
follows real physics (MuJoCo). The pieces are drawn in it too, in the CAD it
carries ([how](#the-design), and [how to make them beautiful](#the-form)), and so are circuit boards
([how](#the-circuit-board)). The app is compiled with `idf.py build`, or in
Kode's cloud where there is no ESP-IDF ([how](#compiling-the-app)).

## The loop

1. Make the project's folder (below) and draw its pieces: first [that they fit, then
   their form](#the-form).
2. Open it. What is miswired or missing is said: put it right and open it again.
   With no app compiled yet the table opens too, to see the pieces and the
   wires; the Kode Dot has only its own system and moves nothing. Then write the
   app, compile it and open the project again.
3. Look at it: a picture shows a piece that is upside down, inside another or
   in the air better than any figure, and one that still looks like a box.
4. Test it: do what a person would do to it, and check what must happen.
5. When a check fails, look at what was measured, change the project, open it
   again and play the same test. Do not loosen a check to make it pass.
6. Read the log: what touched what, how near things came, what stopped and
   when, in the order it happened. It says why a check failed.
7. Say what was tested, what was not, and what is estimated.

With the Model Context Protocol (`kode-emu mcp`) those are the tools `design`,
`pcb`, `compile`, `open`, `look`, `test` and `log`. From a terminal:

```sh
kode-emu design PROJECT TOOL '{"its": "arguments"}'   # one of the CAD's tools
kode-emu pcb PROJECT TOOL '{"its": "arguments"}'      # the same for its circuit board
kode-emu compile PROJECT          # its app, here or in Kode's cloud
kode-emu run PROJECT              # or open it in the app
kode-emu look --out shots/        # how it is, and two pictures
kode-emu test test.json           # played in its window
kode-emu log --follow              # what happens, as it happens
kode-emu review PROJECT test.json --out result/   # the same with no window
```

If the terminal does not find `kode-emu`, write its whole path: in the Mac's app
it is `"/Applications/Kode Emu.app/Contents/MacOS/kode-emu"`, with the quotes.
<!-- HERE -->

## The project's folder

```text
hardware/parts.json          the parts
hardware/circuit.json        the wires
hardware/own-parts/X.json    a part that Kode's library does not have, if there is one
hardware/assembly.json       the steps to put it together
hardware/design/<name>.sc    the design: the original, these three come from it
hardware/models/X.stl        each piece as the physics takes it, in millimetres
hardware/models/X.glb        the same piece as it is seen, with its colours
hardware/print/X.3mf         a printed piece, for the slicer (`print` in parts.json)
hardware/physics/design.xml  its weights, its joints and what each piece touches with
hardware/physics/scene.xml   the table: design.xml, and what is on it besides
hardware/pcb/<name>.kicad_*  its circuit board, if it has one: KiCad's own files
firmware/<app>/              the app: an ESP-IDF project with kode-sdk
tests/*.json                 what must happen when it works
views/*.html                 pages that talk with the app (`views` in blueprint.json)
firmware/<app>/build/        the app compiled, as `idf.py build` leaves it
```

An app compiled in Kode's cloud is in `.kode/artifacts/`: the
newest of the two runs. The example `servo-arm` is a whole project.

Each thing has one original: change that, and take the rest from it again. The
design is the `.sc`; its models, its prints and its weights are never edited.

### The parts and the wires

```json
{ "version": 1, "title": "Barrier", "summary": "It lifts when the button is pressed.",
  "parts": [
    { "id": "dot", "part": "kode:dot" },
    { "id": "maker", "part": "kode:maker" },
    { "id": "servo", "part": "kode:servo" },
    { "id": "led", "part": "kode:led", "options": { "color": "green" } },
    { "id": "resistor", "part": "kode:resistor", "options": { "ohms": 330 } },
    { "id": "barrier-arm", "print": { "file": "print/barrier-arm.3mf", "material": "PLA" } } ] }
```

```json
{ "connections": [
    { "from": "servo.SIG", "to": "maker.GPIO12" },
    { "from": "servo.5V", "to": "maker.5V" },
    { "from": "servo.GND", "to": "maker.GND" },
    { "from": "resistor.1", "to": "maker.GPIO11" },
    { "from": "led.A", "to": "resistor.2" },
    { "from": "led.K", "to": "maker.GND", "note": "The short leg" } ] }
```

- Each part has an `id`, and either `part`, one of Kode's library below or [one of
  the project's own](#a-part-the-library-does-not-have), or `print`, a piece you
  design. Nothing else says what it is: its name, its pins and its weight are the
  library's.
- `options` are what you choose when you buy it, among those of its line in the
  table. If its pins or its shape were others, it would be another part.
- `qty` is for what has no wires. Each part that is wired has its own line.
- The wires are only in `circuit.json`, and are counted from there. `note` is
  the only other thing a wire may have.
- A `print`'s `file` is said from `hardware/`: `print/barrier-arm.3mf` is
  `hardware/print/barrier-arm.3mf`. It is only for the slicer: without it the
  piece is on the table all the same.
- `version` is a whole number, 1 today. A project with none is an earlier one
  and opens as it did.

| `part` | what it is | its pins | its options |
|---|---|---|---|
<!-- LIBRARY -->

A provisional one works, but its shape and its figures will change.

- Wire each part's supply too, 5V or 3V3 and GND: with one missing it does
  nothing, and kode-emu says which. A LED needs only GND; a button, GND or 3V3.
- Only GPIO 16 to 21 read a voltage.
- Smart servos share one wire: `DATA` of all of them to the same GPIO, each with
  its own `"options": {"id": 2}`. Each has its 5V and GND too.
- With a Robotics module in place of the Maker, a motor's wires go from
  `tt-motor-left.1` and `.2` to `robotics.AOUT1` and `AOUT2` (or `BOUT1` and
  `BOUT2`), a servo's to `robotics.GPIO11`, analog eyes to `GPIO16` to `18`, I2C
  to `GPIO8` (SCL) and `GPIO9` (SDA). The example `line-follower` has them all.

### A part the library does not have

Look in the table first. If what the invention needs is not there, describe it in
the project, in `hardware/own-parts/NAME.json`, and ask for it by that name:
`{ "id": "distance-sensor", "part": "own:distance-sensor" }`. Do not put another
part of the library in its place.

```json
{ "name": "Distance sensor", "summary": "A small laser that says how far what is in front is.",
  "kind": "sensor", "acts_as": "vl53l1x",
  "pins": [
    { "name": "GND", "type": "ground", "at": [[-0.0029, -0.003, -0.0005]] },
    { "name": "SDA", "type": "i2c", "at": [[-0.0029, -0.001, -0.0005]] },
    { "name": "SCL", "type": "i2c", "at": [[-0.0029, 0.001, -0.0005]] },
    { "name": "VCC", "type": "supply", "at": [[-0.0029, 0.003, -0.0005]] } ],
  "figures": { "voltage": { "value": 3.3, "unit": "V", "origin": "datasheet", "source": "ST, VL53L1X" } } }
```

- `pins` are the ones printed on it. `at` is where its wire comes out, in
  **metres** (0.003 is 3 mm), from the middle of the box round the piece, along the
  design's axes as the piece is drawn. Without it the part works and its wires are not drawn.
- `acts_as` is what it does for the app, one of [these](#what-a-hand-can-do-to-a-part)
  but `robotics` and `ov5640`, and its signals are called as there. Say it only if
  it is that chip, or answers just as it does. **With none of them that fits, leave
  `acts_as` out**: the part is drawn and wired, the app finds nothing there, and
  `open` says so. Say it too when you tell what was tested.
- `kind` is `sensor`, `motor`, `light`, `input`, `passive` (a resistor: the signal
  goes through it), `mechanical`, `power` (a battery: it feeds others) or `accessory`.
- `options` and `figures` are as the library has them, and may be left out. Say of
  each figure where it comes from: `measured`, `datasheet` or `estimate`.
- **Its shape is in the project's design**, as any other piece: a component called as
  its `id`, all its bodies in that one component, with its real size and its weight
  (`body.mass`). If its maker gives a STEP file, bring it in with the CAD.
- The example `line-follower` has two.

#### The person's own library

A part they have finished can be kept in **My parts**, a folder of theirs, to be used
in any invention. Look there too before describing a new one:

<!-- MINE -->

- Ask for one by its name, `"part": "own:gripper"`: as the project opens it gets its
  own copy of the file, which is the one that counts from then on.
- Put its shape in the design with `component.insert_design {"path": "own:gripper",
  "name": "gripper"}`, the `name` being the part's `id`. Measure it first, with
  `"in": "own:gripper"`: it is where it was drawn in its first invention. If you turn
  it, turn the `at` of its pins in the project's copy too.
- One that is printed is listed as any printed piece, with `print`.
- Whether a part goes there is the person's to say, with a button in the library.

### How it goes together

`assembly.json` has the steps for the person who builds it, in order. kode-emu
does not read it nor miss it yet: write it for them.

```json
{ "steps": [
    { "title": "Print the arm", "body": "In PLA, lying flat, with no supports." },
    { "title": "Wire the servo", "body": "Its signal to GPIO12, and 5V and GND.",
      "warning": "Never its 5V wire on a GPIO." } ] }
```

Each step has a `title` and a `body`, and a `warning` if something can break.

### What a part is called

A part has one `id`, and it is called that everywhere: its wires, its component
and its joint in the design, its files (`lift-arm.stl`, `.glb`, `.3mf`), its
actuator and its sites.

- In English, lowercase, with hyphens, and no two alike.
- A part of the library is called as it is there: `servo`. When there are
  several, add where each is (`tt-motor-left`, `tt-motor-right`) or, if that
  does not tell them apart, what it is for (`servo-door`).
- A printed piece is called by what it is: `lift-arm`.

### The pins, in the app

Opening the project writes `firmware/<app>/main/pins.h` from the circuit, and
the app takes its pins from there, never from numbers of its own:

```c
#include "kode.h"
#include "pins.h"     /* SERVO_PIN, LED_PIN; a part of several signals: LINE_SENSOR_OUT1 */
```

- Include it in one `.c`, after the libraries, and compile the app after the
  project has been opened once.
- Through a Robotics module it has what its library takes: `TT_MOTOR_LEFT` is
  `ROBOTICS_MOTOR_A`, and `robotics_header_position(LINE_SENSOR_OUT1_POSITION)`
  gives that pin.
- If a wire changes and the app is not compiled again, kode-emu says so.

### Smart servos

They speak Feetech's protocol for its STS servos, at 1 Mbps, on any of the P4's
UARTs but UART0, the console's:

- One GPIO is both ways: `uart_set_pin(UART_NUM_1, ELBOW_PIN, ELBOW_PIN, -1, -1)`.
  The app hears first what it says itself, and then the answer.
- To move: write to register 41 the acceleration, the goal (0 to 4095, with 2048
  in the middle), the time (0) and the speed, two bytes each but the first, one. To know
  where one is: read two bytes from 56. To move several at once: a sync write (0x83).
- All come with number 1. To give a real one its own, connect it alone.
- At the Kode Dot's 5 V one held still by force takes 1.7 A, and the Kode Dot
  gives 1: put 770 in register 48, its torque limit, for about 1 A.
- Here an answer takes some milliseconds more than on the real one, or tens of
  them on a busy computer: wait for it 100 ms. Not there: what the I and D of its
  control do, and its getting hot. Which way it counts as it turns has not been
  checked on a real one.

### What a hand can do to a part

For a test: `{ "part": "button", "input": "press" }`, by the part's `id`.

| it acts as | what it is | its signals | what a hand can do to it |
|---|---|---|---|
<!-- PARTS -->

`kode:button` acts as `pushbutton`, `kode:servo` as `sg90` and `kode:smart-servo` as
`sts3215`; the others by their own name. Those that are not in the library are for a
part of the project's own.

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
or export: `open`, or `kode-emu design PROJECT` with no tool, makes `models/`, `design.xml` and, if there is none,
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
  as a motor's `id` by that motor. A smart servo's needs no limits: it turns all the way
  round. A servo's needs them, and the lower one is where its shortest pulse takes it;
  the longest is always 180 degrees further. A lid that opens 80 is `[[0, 80]]`:
  it stops there, and the app has to ask for no more than 80, or the servo pushes
  against the stop. `[[-90, 90]]` is all that a servo turns. Pieces drawn in their place want `"flip": true` in
  `joint.create`. If it turns the wrong way, turn both `z` round.
- **Kode's things are points, not pieces.** A named joint origin with
  `"export_frame": true` says where one is, and kode-emu draws it and gives it
  its weight and its shape:

  ```json
  { "command": "joint.origin", "params": { "name": "kode:servo/servo", "occurrence": "base", "point": [0, 0, 31], "z": [1, 0, 0], "x": [0, -1, 0], "export_frame": true } }
  ```

  | name | where, and which way |
  |---|---|
  | `kode:servo/ID` | the middle of its bottom, z along the shaft, the cable towards -y. Case 12.2 by 22.8 (y from -6 to 16.8), ears 32.5 long at z 17.2 to 19.7, the top of its case at 28.5, the shaft's end at z = 32.5 |
  | `kode:smart-servo/ID` | the underside, on its shaft's axis, z along the shaft, its two sockets on the underside. Case 24.7 by 45.2 (y from -10.1 to 35.1); its metal disc turns, up to z = 37.1, and its screw to 38.9; the underside has parts down to z = -2. The disc on the underside turns free: it holds, and does not push. Each disc has four holes 7 from the axis, M3; the case is held by M2 screws, at x ±10.25, y 8.3 and 32.75 from below, and y 29 from above |
  | `kode:tt-motor/ID` | the middle of the gearbox's shaft, whose outer end is at z = 9; the can towards -y |
  | `kode:tt-wheel/ID` | the wheel's outer face, the motor towards -z; radius 34.5. On the piece that turns, which may be an empty component |
  | `kode:dot` | the middle of its screen, x to its right, y up it, z out of it: 46.6 wide, y from -49.7 to 27.3, 19.5 thick behind the glass, and its buttons 2 in front. Only if it rides on what you make |
  | `kode:robotics` | the middle of its board, z out of the side with the connectors: 47 by 44.7, 10.2 in front and 1.8 behind, four 3.2 holes at x ±18.5, y -14.86 and 17.36. Plugged into the Dot, it is at (0, 50.16, -12.73) from the Dot's point, turned as it is |
  | `kode:maker` | the same for the Maker module: 60 wide, y from -30.5 to 28, four 3.2 holes at x ±25, y -23 and 23.5. Plugged in, at (0, 58.3, -12.73) |
  | `line-sensor:OUT1`…, or a sensor's `id` | where it looks from, along z |
- To see how something of Kode's fits, and measure against it, put it in the
  design where its point is: `component.insert_design {"path": "kode:servo",
  "translate": [0, 0, 31]}`, with `axis` and `angle` (`"90 deg"`: a bare number is
  radians) to turn it, in a script too.
  Insert it after a piece of your own: the first one is fixed to the table. Any component
  whose name begins with `kode:` is left out of the table and the physics. A
  detailed one makes each change slower to take.
- To measure it alone, with the design as it is, any of the CAD's tools takes
  `"in": "kode:servo"`: `{"tool": "measure", "args": {"in": "kode:servo"}}`.
- Drawn for both: `kode:servo`, `kode:smart-servo`, `kode:tt-motor`, `kode:tt-wheel`, `kode:dot`,
  `kode:robotics` and `kode:maker`, each from its point above. To measure:
  `kode:fck` and `kode:mesh`, from the Dot's point with the module plugged in, and
  `kode:charging-base`, which stands on z = -48. A housing is one solid block, its
  sockets a millimetre or two deep: only its outside is to be gone by. `measure` gives
  each of their pieces by its name: the Dot's `Screen`, `Button A` or `Infrared
  window`, not to be covered; the smart servo's `Smart servo disc`, that turns.
- **A piece touches as it is**, holes and inner corners too, to about 0.05 mm. If
  a simple shape will do, `body.collision` gives it one, or none. When what two
  pieces touch with goes further into each other than the pieces do, `open` says
  which, where and how deep.
- **Leave room between pieces**, on each side: 0.1 mm for what goes in pressed,
  0.2 for what fits close, 0.3 for what turns or slides. Make them parameters of
  the design, to be changed in one place. They are what is usual for a printer
  with filament; none has been printed here yet.
- **How a piece is held is yours to design**: a screw, a printed pin, a tab, a
  shape that grips. Measure Kode's part as said above, see that yours
  goes in, stays and can be printed, and look for pieces inside each other: the
  physics does not say how well a joint holds. `inspect.interference
  {"skip_within": "component"}` looks for them between pieces only: a servo's shaft
  in its own case takes longer than the rest and says nothing.
<!-- DESIGNS -->
- **Weights** come from the volume and the material: assign `PLA`
  (`material.assign`), or `body.mass`, in kilograms, for something weighed. How a piece slides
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

## The form

A piece that fits is half done. What is made here has to look designed the first
time a person sees it, and a box with square corners is only where a piece
begins. Every design goes through two passes:

1. **The fit.** Where each part sits, what turns, the room between pieces, the
   [cables and their plugs](#the-cables), the screws and the way in for the screwdriver. Blocks will do here. `open` it as
   soon as it stands, so that the person sees it while you go on.
2. **The form.** Draw each piece again around those same points, by the rules
   below. Change no joint, no clearance and no hole. Then [look at it](#look-before-you-show-it).

Say that it is done only after the second.

### The rules for any style

The figures are where to start, not laws: what the invention has to do comes first.

- **The mechanism gives the form.** Find the line that the force or the movement
  takes, and draw the piece along it: wide where it holds a part or a joint,
  slimmer between. Broad and heavy below, light at the tip.
- **One form leads**, about twice as big as the next. One goes with it, and the
  rest keep quiet.
- **One family.** Two kinds of shape and three outside radii at most, the same on
  every piece. Joints that do the same are drawn the same, and pieces that turn
  together share centre and radius.
- **What holds the electronics is of that family too.** No tray with a box on it:
  one body, with the Kode Dot sunk in it and its back, its buttons and its
  plug reached.
- **Only what moves looks like a joint.** A piece from one motor to the next is one
  continuous body. No discs, steps or plates with round ends where nothing turns.
- **No sharp edge in sight**: 1 mm of round at least, and more as the piece grows,
  about a fifth of its thickness. Not so much that it looks like soap.
- **A straight runs into a curve without a corner**: tangent lines and arcs, never
  a wedge stuck on a cylinder. Few right angles between pieces.
- **A seam is drawn.** Two fixed pieces overlap, with the same 0.4 mm
  chamfer all along the line where they meet.
- **Few colours**: two neutrals, and one accent only on what a person touches or what
  does the work.
- **Known at once, with one idea of its own.** A person sees what it is, and
  finds one thing that no other has. One, not five.
- **What a hand holds fits it**: a grip 30 to 50 mm thick and 100 long or more; 8 to
  16 mm thick for two fingers. Nothing that pinches when it moves.
- **Take away what does nothing.** Each wall holds, guides or covers.

### Kode's style

It is the one to use when the person names no other. Do not ask which they want: say
in a line that it can be changed.

- Clean capsules with soft edges, drawn in at the waist or towards the tip: flat
  faces, full round ends, a long slant instead of a step.
- The base is one smooth body, low and wider than what it carries.
- Colours, unless the person gives others: light gray `#DED7CD` for the form that leads,
  soft black `#191919` for what carries it or closes it, and yellow `#FFAC00` on one piece in
  sight, the one that does the work or that a hand takes. Kody blue `#028AC2` for a small
  detail, if there is one. One whole dark body hides its form, and the Kode Dot's screen in it.
- Screws in sight, in even places, sunk in a shallow dial.

If they ask for another, the rules above stay and only this changes:

| style | what makes it |
|---|---|
| functional | thin boxes with small radii, a strict grid, rows of dots, white and gray, colour on the controls only |
| Bauhaus | whole spheres, cubes and cylinders, one of each, in primary colours |
| mid-century | slanted tapering legs, curved leaves, a wood tone with mustard or teal |
| space age | spheres and mushrooms in one glossy colour, white or orange |
| modular | flat plates with a grid of holes, wheels with notches, gray with an orange accent |
| high-tech | thin metal rods, counterweights, everything in view, black |
| Memphis | stacked shapes that do not match, dots and stripes, loud colours |
| cassette | a thick beige case, grilles, a sunken panel, chunky keys |
| soft | one pebble, one pale colour, no seam in sight |
| art deco | steps, flutes, symmetry, dark with brass |
| tool | big chamfers, screws in sight, ribbed grips, one safety colour |

For a style that is not there, or "like such a thing", write its four or five signs
first: shapes, edges, joints, colours, surface. Take the idea from what
inspires you, and never copy a product, its name or its logo.

Write the style in the project's `README.md`, in one line with its colours
(`Style: Kode, #191919, #DED7CD, #FFAC00`), and read it there before drawing
another piece: an invention has one style.

### How a soft piece is drawn

An outline of lines and tangent arcs, extruded, and then its edges. In `run_script`, whose
argument is `{"source": "…", "steps": false}`:

```ts
// A belt around two circles [x, y, radius]: a capsule that tapers.
const capsule = (body: string, from: number, height: number, a: number[], b: number[]) => {
  const dx = b[0] - a[0], dy = b[1] - a[1], t = Math.atan2(dy, dx), k = Math.acos((a[2] - b[2]) / Math.sqrt(dx * dx + dy * dy));
  const on = (c: number[], angle: number) => [c[0] + c[2] * Math.cos(angle), c[1] + c[2] * Math.sin(angle)];
  sketch.create({ plane: "XY", offset: `${from} mm`, name: body + " outline" });
  sketch.line({ points: [on(a, t + k), on(b, t + k)] });
  sketch.arc.three_point({ start: on(b, t + k), end: on(b, t - k), through: on(b, t) });
  sketch.line({ points: [on(b, t - k), on(a, t - k)] });
  sketch.arc.three_point({ start: on(a, t - k), end: on(a, t + k), through: on(a, t + Math.PI) });
  sketch.finish({});
  solid.extrude({ distance: `${height} mm`, operation: "new", body_name: body, name: body });
};
capsule("lift-arm", 0, 16, [0, 0, 16], [90, 0, 10]);
// One point on an edge is enough: the edges that meet it smoothly come with it.
solid.fillet({ body: "lift-arm", radius: 4, edges: [[-16, 0, 16]], name: "top edge" });
solid.chamfer({ body: "lift-arm", distance: 0.6, edges: [[-16, 0, 0]], name: "edge on the bed" });
```

- Draw it lying down, as it is printed, and put it in its place with `solid.move`
  (`translate`, `axis`, `angle`, `origin`).
- Round the outside **before** cutting pockets and forks, the big edges first and the seams' chamfers last. When a fillet is refused,
  put its arc in the outline if you can: that always works. If not, the
  edge is broken in short pieces or two curves cross: make the outline simpler
  or round earlier, and do not leave it sharp.
- A waist is an arc between the two ends, tangent to both.
- A belt around three circles, or two capsules joined and filleted where they
  meet, gives a body for what does not fit in one.
- Hollow it from the side that is not seen, with walls that follow the outside.

### So that it prints and holds

- Lay the layers along the force: a part printed standing was 36 % weaker than lying.
- Give each piece a flat face to lie on while its form is drawn: one that is round all over
  needs supports everywhere. Write in its step which side goes down.
- Overhangs up to 45 degrees and bridges under 5 mm. The edge that lies on the bed has a
  chamfer and not a round, even in sight: here this rule wins.
- Walls of 0.9, 1.35 or 1.8 mm for a 0.45 mm line. Four walls before more infill: in one
  robot they took 67 % more load than two.
- No thin flat brackets: one bent under a servo with about 200 g. Close the section
  and round the inside corner.
- A servo's spline cannot be printed: turn the piece by its horn or disc, with its
  screws. `kode:servo` is drawn without its horn: make the pocket a size that can be changed,
  and tell the person to measure theirs before printing. Its ears' screws are at y -8.5 and 19.3. For small screws, a nut or a metal insert, not a printed thread.
- The base holds up the whole: with what moves stretched out and loaded, the weight falls inside
  its foot, or it has holes to be screwed to the table. Say which. What goes about needs three
  points on the ground with the weight well inside them, a third of the way or more from each: with two wheels, the
  Kode Dot and its module go to one side of the axle and a smooth foot holds that end.

### The cables

They are drawn with the piece, from the first pass: where each plugs in, by where it goes,
and what it does when a joint turns. `circuit.json` says which there are.

- **Look at the plug first**: where its socket is, which way it goes in, and what
  is in front. The plug has to fit whole and go straight in, pushed with tweezers if need be;
  fingers need not fit. Leave its length and then 5 mm for the cable to bend.

  | where | the plug |
  |---|---|
  | the Maker's sockets, the Robotics' I2C and sensor ones | a plug with pins, from above, 2.5 mm a wire and 14 long: its top is at z 24, 30 with the cable's bend |
  | the Maker's breadboard | the same |
  | the Robotics' servo and encoder pins | a plug with holes goes down over them: its top is at z 18, 24 with the bend |
  | the Robotics' two motor terminals | bare wires from +y, the side away from the Kode Dot, and a screwdriver from above |
  | `kode:servo` | no socket: its flat cable leaves at (0, -9, 6) towards -y, and ends in a plug 7.6 by 2.5 by 14 that has to pass by every hole on its way |
  | `kode:smart-servo` | two sockets on its underside, in at x ±5, y 11.4 to 16.5, and straight in towards +z: one comes from the servo before, one goes to the next. Each plug is 9.9 wide. How thick it is and how far it stands out is not measured here: leave 6 mm or more in front, as a parameter, and tell the person to measure theirs. To go into the Maker, its other end needs pins |
  | `kode:tt-motor` | no socket: two loose wires from the end of its can, at y -59 |
  | the Maker's places | 5V at x -26, y -5 to -13; 3V3 at x 26, the same y; GND at x ±26, y 5 to 13; along y 20, from x -16.5 to 16.5 every 2.54: GPIO 8, 9, 10, 11, 12, 13, 14, 21, 20, 19, 18, 17, 16, 15 |
  | the Kode Dot's USB-C | the middle of its lower edge, at (0, -49.7, -7.8), from -y. An opening of 13 by 7, and nothing in front for 35 |

- **Nothing that turns passes in front of a socket**: a fork's plate that covers it, at any
  angle, leaves the cable no way out. Let the plate touch the disc only in its own 9.6 mm
  radius and stand back from there, or turn the servo so that its sockets look inwards.
- **Inside, and led.** The cable goes in a channel or in the hollow of the piece, out of sight,
  never over a joint through the air. A three-wire ribbon is about 4.5 by 1.5: a channel of 6 by
  3, open on one side so that the cable is laid and not threaded, with a lip of 1 mm or a clip
  every 40. A hole that it is threaded through lets its plug pass. Round the edges it lies on.
- **At a joint it crosses near the axis**, where it moves least, and has a loop to spare. Where the servo
  fills the axis, it goes beside it, along the axis, and through a curved slot as long as the joint's
  travel. Measure the way with the joint at both ends and in the middle: the cable is as long as the
  longest. In the middle it has the most to spare and the tightest bend, so look at the radius there:
  a longer free stretch opens it. The rest folds where nothing pinches it. Hold it 15 mm before and after, so
  that the plug is never what pulls.
- **Bends**: a radius of 10 times its thickness where it moves, 15 mm for that ribbon; 3 times
  where it stays still, 5 mm.
- A joint that turns more than once round winds its cable up: limit it, or say so.
- **Its turn in the assembly**: often into its socket before the servo goes into its place, and into its channel
  before the next piece closes it. Write it as a step, with the length of each cable. Smart servos go
  from one to the next with one cable each, and not each to the board; in `circuit.json`, where a chain
  has no place, each still has its `DATA`, 5V and GND to the module.

kode-emu draws the cables between a part and the module by itself ("The wires lay themselves", in [What moves](#what-moves)),
without knowing your channels: lead them there with a `wire:` point. One from a part to another
is neither drawn nor checked: check it yourself, with a box for its plug (`inspect.interference`) and a tube along its way
(a `solid.cylinder` from each point to the next, as thick as the cable), in a copy of the `.sc` in a project apart, and say what was not checked.

### How it goes together, from the first piece

Decide it in the first pass, and write it in [`assembly.json`](#how-it-goes-together).

- The fewest pieces that do it, each in from above or from one side in a straight line,
  and each either symmetric or plainly different on one side.
- A small invention is put together in one go. Split a bigger one into blocks, each put together
  and tried apart (base, arm, gripper), then joined.
- The screwdriver decides where: a screw that it cannot reach in the whole goes in
  earlier, in its block, and those that join the blocks are reached from outside.
- Screws, nuts and inserts go in the step that uses them, with their size and how many.
- The Kode Dot and its module make one plate, 47 wide and 122 long with `kode:robotics`, 60 and 136
  with `kode:maker`, and the Dot slides some 8 mm along its y to plug in: leave it the way.
- Check each way in with `inspect.sweep_clearance` **before** you make that piece's joint, since one that is
  joined does not sweep (or in a copy of the design with no joints), and every joint over its whole travel
  with the same one and its `joint`, which also gives the distances. `joint.sweep` may stop before the end
  for lack of time, and says so in `stopped_by`.
- Kode's own parts warn that they need repair as they come in, and the module's connector is inside the Kode Dot
  by 42 mm³: neither is a fault of yours. If two pieces meet before the end, shorten the joint's limits or the piece.

### Look before you show it

Take three pictures of the whole with `screenshot`, a three-quarter view from the
front, one from behind and one from the side, with `"grid": false, "axes": false` and a
`"camera": {"eye": [300, -400, 250], "target": [0, 0, 80]}` near enough to fill the picture. `"path"` keeps
each in a file of its own. To see inside, `"hide": ["a-body"]`, or `"opacity": [{"percent": 25, "bodies": ["a-body"]}]`. Black
pieces hide their edges: give them a light colour while you look. Look at them as
someone who did not draw it, and answer each in a line:

1. Is it clear what it is, and which form leads?
2. Is any box, sharp edge, step or right angle there only because it was quick?
3. Does anything look like a joint and not turn?
4. Would the base, the moving pieces and the Kode Dot's place pass for one object?
5. Is there a piece, a hole or a colour that could go?

Put right what fails and look again, twice at the most, then check the fit again: a new form can
bring back a collision. When you show it, say in a line or two what leads the form and what was not
checked.

## The circuit board

What is wired by hand on the table can be a board of its own. It is made with the
program that comes in kode-emu for it (Kelvin, a port of KiCad's engine that
also routes), and its files are KiCad's: a person opens
`hardware/pcb/<name>.kicad_pro` in KiCad 10, and what they change there is what
the next change starts from. The person sees it at "Board" in the window: its
schematic, its copper and how it is once made, which follow its files as they
change. It is not on the 3D table, and its circuit
is not checked against `circuit.json`: see yourself that both say the same.

`pcb` runs one of its tools, `search`, `do`, `open` or `render`, on the project's
board. `do` makes the board if there is none and saves what it changes. To begin:

```json
{ "project": "/path/barrier", "tool": "search", "args": { "query": "kelvin.build" } }
{ "project": "/path/barrier", "tool": "do", "args": { "code": "return kelvin.build({parts: {R1: {symbol: 'Device:R', footprint: 'Resistor_SMD:R_0603_1608Metric', value: '330'}, …}, nets: {GND: ['J1.2', 'D1.1'], …}, board: {place: 'auto', size_mm: [45, 35], holes: 4}, finish: {pour: {net: 'GND', layers: ['F.Cu', 'B.Cu']}}})" } }
{ "project": "/path/barrier", "tool": "render", "args": { "view": "board" } }
{ "project": "/path/barrier", "tool": "do", "args": { "dsl": "ripup all; route all max=60; check" } }
```

- **Ask `search` before each thing**: it answers with how it is called and an example.
- **Look at it**, `view` being `board`, `schematic` or `3d`. No check says that a
  connector faces inwards or that a knob covers a button. Say where those go
  (`board.anchors_mm`), and leave only the rest to `place: 'auto'`.
- **A change that leaves an error more is not saved.** The answer says so in `saved`, and
  which. It is still there to be put right: with one track that
  finds no way, `ripup all; route all` often finds them all. From a terminal, or
  some minutes later, it begins with `{"recover": "load"}`.
- **Parts of your own**: KiCad's libraries are there, but for those of the biggest
  chips. Others go in `hardware/pcb/sym-lib-table` and `fp-lib-table`, as KiCad has
  them. It does not go on the network, so it finds no parts in a shop.
- **It knows no radio that is not written down.** It may run a track under an
  antenna, or make thin one that has to be of 50 ohms, and find nothing wrong.
  Write it before routing in `hardware/pcb/<name>.kicad_dru`, with the names of your
  own parts, nets and classes:

  ```text
  (version 1)
  (rule "Antenna: nothing of others under it"
    (condition "A.intersectsCourtyard('ANT*') && A.NetName != 'GND' && !A.hasNetclass('RF')")
    (constraint disallow track via))
  (rule "RF: whole width"
    (condition "A.Type == 'Track' && A.hasNetclass('RF')")
    (constraint track_width (min 0.3mm)))
  ```
- **For the factory**: `return kelvin.export.fab({house: 'jlcpcb'})` leaves the
  files in `hardware/pcb/fab/` and says what that factory would refuse. Before
  paying for one, a person who knows looks at it in KiCad: no errors is not
  the same as working.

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
- A smart servo has a `<motor>` actuator called as the part's `id`, on a hinge with
  `damping="0.012" armature="0.028" frictionloss="0.052"`: how hard it pushes is
  worked out from what the app tells it. It weighs 55 g. With a weight on it, it
  stops some degrees short, as the real one does: its register 21 (P) stiffens it.
- A TT motor has a `<motor>` actuator called as the part's `id`, on the wheel's
  hinge; how hard it pushes is worked out from the module's bridge (0.4 A at
  most a motor). On its joint, estimated: `armature="1.7e-4"
  frictionloss=".0094" damping="1e-5"`.
- A sensor looks from a `<site>`, along the site's own z: `line-sensor:OUT1`
  to `:OUT3` for the eyes of the part `line-sensor`, and one called as the part's
  `id` for a distance sensor. It does not see what it is fixed to, only what is
  beyond or moves apart. An eye sees the colour of what is in front of it, so a
  track is black tape drawn on something white, 0.3 mm thick.
- **A distance sensor sees in a cone, not along a line**: 13.5 degrees to each
  side of its axis, and up to 1.3 m. Of all in it, it says how far what sends
  most light back is. Looking level it sees the table too, from about 4 times
  its height on: at 22 mm up it says some 97 mm with nothing in front. Put it
  higher, or tilt it up 15 to 20 degrees, and see that no piece of yours that
  moves gets in its cone. With nothing in front, `look` must give its `mm` as
  `null`.
- What a servo turns is a child of the body the servo is fixed to, and a
  `<site name="kode:servo/ID">` there says where the servo is.
- Give each body its real weight: a `density` of 1240 for solid PLA, less for
  a print with infill.
- Name every body that a test will talk about.
- Put a `<geom name="table" type="plane" size="6 6 .01"/>` under it all, and
  start with `<option timestep="0.0005" integrator="implicitfast"/>`.
- The Kode Dot and its Maker are put to the right of everything by kode-emu,
  and things bump into them: do not draw them.
- For a Kode Dot that rides on what you make, a `<site name="kode:dot">` on that
  body says where: the middle of its screen, x to its right, y up it, z out of
  it. `kode:robotics` puts the Robotics module on it. `kode:tt-motor/tt-motor-left`,
  `kode:tt-wheel/tt-wheel-left` and `kode:servo/servo` draw Kode's own motor, wheel and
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
  in the way, moving pieces and the Kode Dot in a hand too, and loose enough for
  them to move. Do not draw them. All they need is where they leave the part: the
  library knows it, or the file of a part of the project's own, which is drawn from
  the piece called as its `id`.
  A wire between two parts is not drawn yet.
  A project's first opening looks for their ways, some seconds, and the table
  waits up to 6 s for them; they are kept on this computer, so that the next
  ones find them there until a piece or a wire changes. In `look`, `tightest_mm`
  is the radius of each part's tightest bend: under 4 is little room for a
  cable, often two connectors that face each other too near.
- A print that closes a part in needs an opening for its wires. With none,
  kode-emu says so and draws no wire, rather than one through the wall.
  Wires that share an opening go beside or over each other: when they do not
  all fit, only `look` says it. In what it gives, `wires.crossed` is whose wires
  go through whose, `inside`, those that go into a piece, and `not_drawn`, the
  parts with a wire left out and `why`: all three should be empty. They come with the picture of the
  table, with a window or without one.
- Only if you want one to go by a certain place: a `<site name="wire:servo/1">`
  there, and `/2`, `/3`… for more, for the wires of the part `servo`.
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
{ "command": "file.export", "params": { "path": "hardware/models/base.stl", "bodies": ["Base"], "chord": 0.05, "flat_faces": "compact", "curved_faces": "chord" } }
{ "command": "file.export", "params": { "path": "hardware/models/base.glb", "bodies": ["Base"], "chord": 0.005, "hierarchy": false } }
```

The file for the slicer, `"print": { "file": "print/base.3mf" }` in parts.json, is
made with those of a design whose scene takes `design.xml`. If you export them by
hand, so is this one:

```json
{ "command": "file.export", "params": { "path": "hardware/print/base.3mf", "bodies": ["Base"], "chord": 0.01, "flat_faces": "compact", "curved_faces": "chord" } }
```

The window shows them on a printer's bed (`{"print": true}` in `/api/show`), and the person prints them from there.
A print is always started by the person.

- Never print the physics' STL: its curves are coarse on purpose.
- `chord` is how far, in mm, a curve may be from the real one. 0.005 looks round
  from very near, and a flat face gets no more triangles than its edges ask for:
  the seven pieces of the example `line-follower` are 54 000 between them.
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
   does it with windows). It downloads over 2 GB: ask the person first. If they
   do not want it, [Kode's cloud](#with-no-esp-idf) compiles it.
2. Start every new app from [kode-app-template](https://github.com/kodediy/kode-app-template),
   cloned into `firmware/<app>/`, with the app's name in its `CMakeLists.txt`.
   It has two places for the code, and Kode Emu runs either:
   - A simple app, one loop that reads and acts, goes in `main/app_main.c`:
     delete `app_ao.c` and `app_ao.h`, and leave `SRCS "app_main.c"` in
     `main/CMakeLists.txt`. It is what Kode's page for agents shows.
   - One with several states, or that must answer while it waits for something,
     goes in `main/app_ao.c`, and both files stay. The example `line-follower`
     is made so.

   Keep the rest of the template, `appdata/` too: Kode's catalog asks for it.
   In `main/idf_component.yml`, `version: v0.1.6` or later: up to v0.1.5
   kode-sdk's calls take a pin by its place and not by its GPIO, which is what
   `pins.h` gives.
3. In that folder: `. ~/.espressif/tools/activate_idf_v6.1.1.sh && idf.py build`,
   with the version that step 1 found. The first time takes minutes. Then open
   the project again. It is the only command to compile with here: kode-emu runs
   what it leaves in `build/`.

How to write it is in <https://docs.kode.diy/agents.md>.

### With no ESP-IDF

Kode's cloud compiles it, in the person's own Kode account: the tool `compile`,
`kode-emu compile PROJECT`, or the button Compile over the code in the window.

- The person signs in once, with Sign in at the top right of the window: you
  cannot do it for them. Compiling there is by invitation for now.
- Each compilation spends some of their plan, also one that fails: read the code
  again before it. The same code is not paid for twice.
- The first of an app may take several minutes, and the next ones well under one.
- Only `firmware/<app>/` and `blueprint.json` go up, to a project of the account
  made for it. Files of secrets (`.env`) do not.
- An error comes with its file and its line. What it makes is left in
  `.kode/artifacts/`: open the project again.

In the app, a servo wants a pulse every 20 ms from ESP-IDF's MCPWM. kode-sdk's
`kode_pin_write_pwm()` goes in whole percents: 18 degrees or more a step.

kode-sdk and the Robotics SDK have no driver for the distance sensor, a
VL53L1X. The example `line-follower` has a small one: copy `distance.c` and
`distance.h` from its `firmware/line_follower/main/`, licence lines and all, and
add `distance.c` to `SRCS` and `esp_driver_i2c` to `REQUIRES`. `distance_begin()` starts it and `distance_mm()` gives
the last measure. They wait for the bus, so an app of several states calls them
from its worker, as that one does. It takes the Robotics' I2C; with a Maker,
make the bus with ESP-IDF's `i2c_new_master_bus()` on the pins of `pins.h`.

J3's 5 V, which feed the servos, come from the USB cable. On the battery there
are none until the app calls `kode_pin_power_5v(true)`: call it before moving
anything, and go on if it says false. With the cable in it always does, as on
a real one, and as it starts it takes a second and a half. The emulated Kode
Dot has the cable in, until the person takes it out on its card.

## A view

A view is a page that talks with the app: a panel for the phone, a score. It is
one HTML file, listed in the project's `blueprint.json` as Kode asks for it:

```json
"views": [ { "file": "views/panel.html", "label": "Lamp panel" } ]
```

It opens in a window over the table, and in any browser of this computer. With
nobody's account: Kode Emu has a room of its own for the project, the app joins it
with kode-cloud-sdk's `kode_net` as it would join Kode's, and Kode Emu gives the
Kode Dot the address and the key. In the page, `window.KODE_NET` is Kode's:

```html
<script>
KODE_NET.onMessage = (topic, text) => { /* what the app publishes */ };
KODE_NET.publish("set", "40");
</script>
```

- `data.seed` of the blueprint is there from the start, under `$data/`.
- The page cannot load anything from outside its own file, as in Kode.
- What fails in it is in the log, as `view_error`.
- Functions, collections, a component's actions and files run only in Kode's
  cloud: here they answer `no_api`. Nor is a view that has to be built first
  (`entry`) shown.
- The app's own HTTPS calls to Kode do not come here.

That room can be the project's own in the person's Kode account instead: they
choose it in the account's menu, Compile and cloud, and then press "Publish" under
the view. Then it opens on their phone, a real Kode Dot that is sent the app comes
in too, and functions, collections and actions work. What goes up is blueprint.json
and the files it names; a piece with `entry` has to be built first, with the `kode`
command. Publishing writes in their account and uses their plan: it is theirs to
press, and an AI leaves it to them.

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

What the app saves (its settings, a game's progress) is there the next time, as
on the Kode Dot, and so in a test played in the window. `kode-emu review` is the
one that starts with nothing saved.

What is done to it:

| step | what it does |
|---|---|
| `{"button": "top", "hold_ms": 150}` | a button: top, bottom, left, right, up, down |
| `{"tap": [205, 251], "hold_ms": 100}` | a finger on the 410 × 502 screen |
| `{"slide": [[60, 250], [350, 250]], "ms": 300}` | a finger that goes from a place to another, and `"second": [[60, 400], [350, 400]]` another one with it |
| `{"tilt": [30, 0, 90]}` | the Kode Dot held at a pitch and a roll, and with its top toward a heading, clockwise from north and 0 if it is not said: in degrees, as its motion sensor and its compass feel it |
| `{"turn": 8}` | the Kode Dot turned every way for so many seconds, as a compass asks for to be calibrated, and flat toward north again |
| `{"battery": {"percent": 10, "usb": false, "temp_c": 40}}` | the battery so, with the USB cable in or out; what is not said stays. From there it charges and empties by itself |
| `{"knock": "back", "times": 2}` | knocks on its glass, back, left, right, top or bottom, four a second: a tap, or a double one, for an app that has the motion sensor find them |
| `{"walk": 12}` | so many steps with it in the hand, two a second, while the test goes on |
| `{"shake": 1}` | shaken from side to side in the hand for so many seconds, 0.1 to 20, six times a second and up to 2 g, while the test goes on |
| `{"part": "knob", "input": "set:position=80"}` | a hand on a part: see the table of parts |
| `{"hand": "cube1", "to_mm": [0, 50, 80], "for_s": 1}` | a hand takes a thing of the table there, and lets it go |
| `{"put": "post", "to_mm": [90, -172], "turn_deg": 0}` | a loose thing of the table there at once, still, and as it stood at the start; a third number is its height |
| `{"nfc": {"uid": "04a1b2c3", "text": "hello"}}` | an NFC tag on the Kode Dot, of the `"kind"` you want, or `{"phone": true}` ([all of them](GUIDE.md#an-nfc-tag)); `null` takes it away |
| `{"rfid": {"em4100": "0123456789"}}` | a 125 kHz card on it, a blank one, a reader or any signal ([all of them](GUIDE.md#a-125-khz-card)); `null` takes it away |
| `{"usb_c": {"plug": "keyboard", "own_power": true}}` | something in the USB-C, for an app that is the USB host: `keyboard`, `mouse`, `drive` or `serial`. Without `own_power` it stays off, since the USB-C gives no 5 V; `null` takes it out |
| `{"usb_c": {"type": "hello"}}` | typed on that keyboard; `{"move": [20, 0], "buttons": 1, "wheel": 0}` moves the mouse, `{"send": "text"}` comes in by the serial port |
| `{"magnet": {"plug": "computer"}}` | the same on the magnetic connector, and in either a `computer` or a `charger`. The magnet does give 5 V, when there is a USB-C cable in or the app raises them from the battery |
| `{"fingers": ["IO8"]}` | the touch pads of the expansion header with a finger on them, IO8 to IO15; `[]`, none |
| `{"turned": true}` | the module on the expansion header plugged in the other way round, with all that is on it: each line goes to the one across (IO8 to IO16...). `false`, back |
| `{"ir": {"nec": {"addr": 4, "cmd": 8}}}` | a remote control pointed at it, from 1 m or its `"metres"` |
| `{"ir": {"signal": "raw 40000 2400 600 1200", "metres": 3}}` | any other infrared signal: the carrier in Hz and the microseconds on, off, on..., `nec 4 8`, or a Pronto code |
| `{"console": "text"}` | a line typed at its console |
| `{"wait": 2}` | seconds go by |

What is checked. The test ends at the first check that fails:

| step | what must be so |
|---|---|
| `{"expect": {...}, "timeout_s": 10, "for_s": 0}` | it is so before `timeout_s`, and stays so for `for_s` on end |
| `{"expect_console": "regex", "timeout_s": 10}` | the app has said it, or does before then; the emulator's own lines do not count |
| `{"memory": "left", "most_bytes": 0, "timeout_s": 5}` | the app has given back all but that of the memory it has asked for since a step `{"memory": "mark"}` |

- `"body"`: `x_mm`, `y_mm`, `z_mm` (its place), `moved_mm` (how far from where
  it was as the test began), `tilt_deg` (how far it leans from how it stood as
  the test began), `design_tilt_deg` (how far it leans from how the design has
  it: ask this of a lid that must close, since `tilt_deg` says 0 of one that
  was already ajar) and `touches` (the name of what it touches).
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
- `"dot": "led"`: the Kode Dot's own LED: `on`, the current of each colour now,
  `red_mA`, `green_mA` and `blue_mA`, and `most_mA`, the most that one of them
  has taken for 5 ms or more since the Kode Dot was turned on. So
  `{"expect": {"dot": "led", "most_mA": {"below": 10}}}` at the end says that
  the app never went over 10 mA, whatever library it uses.
- `"dot": "battery"`: `percent`, `usb`, `temp_c`, `mV`, `mA` (into the battery; out of
  it, below 0), `charging`, `five_volts` (whether J3 has them) and `usb_mA` (all that is
  taken from the cable, J3's 5 V too). `mA` counts a board
  that does nothing, and the motors and servos: not the screen, the sound nor the radio.
- `"dot": "haptic"`: its vibration motor: `on` (it is being driven), the voltage
  on it now, `V`, its current, `mA`, and how much it vibrates, `vibration_g`,
  all rms; `most_V` and `most_g` since the Kode Dot was turned on, and `buzzes`,
  how many times it was driven. `{"expect": {"dot": "haptic", "buzzes":
  {"above": 0}}}` says that the app has made it vibrate. The motor is
  rated for 1.8 V, 1.9 at most, and gives 1 g there.
- `"dot": "speaker"`: whether it is `on`, that is, sounds; whether its
  `amplifier` is on; `level_dB`, under
  the loudest tone there is; `mW`, the power it takes, and `most_mW`, the most it took
  in a tenth of a second since the Kode Dot was turned on. So
  `{"expect": {"dot": "speaker", "on": true}, "timeout_s": 2}` says that it beeps.
- `"dot": "microphone"`: whether it is `on`, that is, the codec listens, and
  the `level_dB` that the app reads.
- `"dot": "ir"`: what the app sent through the infrared: `sent`, how many
  signals, and of the last one `said` (`"NEC addr=0x0004 cmd=0x0008"`, or its marks),
  `carrier_kHz`, `marks` and `lasts_ms`.
- `"dot": "nfc"` and `"dot": "rfid"`: what is held to each antenna: `says`,
  its text or its number, also after the app has written it, and the `uid` of
  an NFC tag. With a phone or a reader there, it is what they have read of the
  Kode Dot: `{"expect": {"dot": "nfc", "says": "hello"}}`.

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

- *`no_crash`*: it says why, and the function and the line of the app where it
  was, when they are known; `crash` has the same in `look`, which says it too of
  a crash with no test. Go to that line before anything else. A Kode Dot whose app
  crashed stays off: open the project again once it is mended.
- *a servo has had no pulse*: the pin in the app and the one in the circuit
  are not the same, or the app never got there. The console says how far.
- *`overcome_ms` in the hundreds*: the servo is not strong enough, or
  something is in its way. Less weight, a shorter lever, or move the obstacle.
- *`angle_deg` right and the thing in the wrong place*: the scene's geometry,
  or the turn goes the other way.

### Memory that is never given back

An app that keeps a little more memory each time ends by stopping, perhaps after
hours. A test finds it in seconds: do it once, so that what is made only the first
time is there, mark, do it several times more, and nothing should be left.

```json test
{ "steps": [
  { "button": "right" }, { "wait": 1 },
  { "memory": "mark", "say": "Count the memory from here" },
  { "button": "right" }, { "wait": 1 }, { "button": "right" }, { "wait": 1 },
  { "memory": "left", "say": "It gave all of it back" } ] }
```

When something is left, it says how much and who asked for it, the nearest first:
`8 bytes in 2 blocks: valloc < strdup < save_note < app_main` is a note of
`save_note()` that nobody frees. An app that keeps something on purpose, such as a
list that grows, takes a `most_bytes`.

### What the processor's time goes in

With `"measure": true` beside `steps`, the answer of the test has `measured`, as
the steps were played: `tasks`, how much of each core each one took, in percent;
`idle`, what was left of each; and `functions`, the busiest ones, in percent of
the work done since the app started. Look at it when the app is slow or jerky, change
the first function of the list, and measure again.

Compare a measure with another of Kode Emu's, never with one of a real Kode Dot:
the parts of each are to be trusted, but that the emulated processor goes just as
fast as the real one is not proven. `kode-emu review` does not measure it.

Both need the app's `.elf`, which ESP-IDF leaves beside its `.bin` as it
compiles on this computer; Kode's cloud does not give it. The same file says the
line of a crash: without it, only why is known, and the Kode Dot starts again by itself,
as a real one does. Both start the Kode Dot again, so they do not go with `go_on`.

`POST /api/show` with `{"code": true}` takes the window to the project's `firmware/`,
and `false` back to the table, which is not drawn meanwhile. With `{"board": true}` it goes
to its circuit board, if it has one, and with `"schematic"`, `"copper"` or `"solid"` (its 3D model)
to that way to see it; `board` in `GET /api/look` says which it is and if it is there yet.
`POST /api/show` with `{"library": true}` takes the window to the library of
parts, and `false` back to the table; with a part, `{"library": "kode:servo"}`, to
its tray and with it in the hand. `GET /api/look.jpg` is then a picture of it. While it is open, the figures of
`GET /api/look` say `library` and are the library's own.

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
| `infrared` | the app sent something through the infrared: `sent` says it, and `signal` is it whole, as the `ir` step takes it |
| `state` | the Kode Dot runs, is off, or crashed, and why |
| `crash` | the app crashed, `why`, and the Kode Dot started again by itself |
| `step` | a test's step began or ended |
| `chip` | the app uses a `chip` of the Kode Dot in a way that its data sheet warns of: `text`. It is in `wrong` too, of `look` |
| `note` | what was seen to be wrong, missing or odd as the project opened. The window says only what changes what the person sees |
| `slow` | a picture of the window came late: after `for_ms`, of which its own work was `ours_ms`, with the `table`, the `board` or the `library` in front (`seen`) |
| `view_error` | something failed in the app's view |
| `page_error`, `hidden` | something failed in the window; it was covered (it draws nothing then), or seen again |

Four more are figures, and are only given when they are asked for:

| `is` | what it says |
|---|---|
| `table` | ten times a second, what has changed. `bodies`: x, y, z in mm, where it faces and how far it leans in degrees. `servos`: sent and angle. `motors`: rpm. `sensors`: a distance sensor's mm (-1, nothing in reach), an eye's mV. `near`: mm between two things |
| `led` | how the Kode Dot's LED is from `ms` on, each time it settles: `red_mA`, `green_mA` and `blue_mA` |
| `battery` | each time its percentage changes by itself: the same as `"dot": "battery"` of a test |
| `haptic` | each time the vibration motor stops being driven: `lasted_ms`, `most_V` and `most_g` |
| `sound` | how the Kode Dot's `speaker` and `microphone` are, each time one goes on or off or changes by 3 dB |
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
An app that uses the network is on the WiFi `kode-emu` by itself, and behind it
is this computer's internet. A ping always comes back, even with no internet:
to see that the app reaches a server, ask that server for something. The Mac app
has no phone to try Bluetooth with.
