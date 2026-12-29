# A robot that follows a line, as a Kode project

Two TT motors, a servo, three eyes that look at the floor and a small laser, all
on a Robotics module and fed by the Kode Dot alone. It follows the line, lifts
the pot it finds at a stop and leaves it at the next one. Press the top button.

A stop is two marks across the line, 110 mm apart. Put the red and white post in
the robot's way: it stops about 100 mm from it, and half a second after the post
is gone it goes on. What it sees where the pot should be is the pot; anything
else, anywhere else, is in the way.

```text
hardware/parts.json, circuit.json   what it is made of, and its wires
hardware/assembly.json              how it is put together
hardware/design/                    the SolidCraft model: the original
hardware/models/                    the pieces: .stl for the physics, .glb to be seen
hardware/print/                     the pieces to print, with finer curves
hardware/physics/                   design.xml, which Kode Emu makes from the design; track.xml, from make.py; scene.xml joins them
firmware/line_follower/             the app, made from kode-app-template: kode-sdk and kode-robotics-sdk
```

The design comes first: change `design/` and open the project, and the weights,
the joints, the pieces, their files to print and the sensors' places follow.

## What it does not see

The laser looks straight ahead, 13.5 degrees to each side. In the two half turns
the line leaves its view sooner than the robot can stop, so it bumps into a post
put there. On the straights, on the bump and as a half turn begins it sees it.
Nothing lower than about 3 cm is seen either. A sensor with a wider view, such as
ST's VL53L7CX (60 degrees across), could see round the bends; not tried.

## What is not measured

- The weights of the Kode Dot (85 g) and the module (20 g), and the TT motors'
  figures, which are a data sheet's.
- The printed foot in front slides with a friction of 0.2. It carries nearly half
  of the robot, and each motor has 0.4 A at most. In a rough copy of the physics
  and the app, on an earlier and tighter track (130 mm), 0.25 made it slow in the
  bends and 0.3 stopped it there.
- The click of the fork on its rails.

`CONFIG_KODEOS_RADIO=n` is for the emulator, which has no radio here: turn it on
for a real Kode Dot.
