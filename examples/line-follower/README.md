# A robot that follows a line, as a Kode project

Two TT motors, a servo, three eyes that look at the floor and a small laser, all
on a Robotics module and fed by the Kode Dot alone. It follows the line, lifts
the pot it finds at a mark and leaves it at the next one. Press the top button.

```text
hardware/parts.json, circuit.json   what it is made of, and its wires
hardware/design/                    the SolidCraft model, and build.py, which makes it from zero
hardware/models/                    the printed pieces
hardware/physics/                   make.py turns the design into robot.xml and track.xml; scene.xml joins them
firmware/line_follower/             the app: kode-sdk and kode-robotics-sdk
```

The design comes first: change `design/`, run `physics/make.py`, and the weights,
the joints, the pieces and the sensors' places follow.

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
