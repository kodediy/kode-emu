#!/usr/bin/env python3
"""robot.xml and track.xml, from what SolidCraft exports of ../design/line-follower.sc.

    pip install mujoco numpy solidcraft
    python make.py

Weights, inertias and joints are SolidCraft's. What is added here: one body for
all that is screwed together, simple shapes for what touches something, and
where Kode's own models go (the sites called kode:...). The track is drawn here.
"""
import math
import tempfile
from pathlib import Path

import mujoco
import numpy as np
import solidcraft

HERE = Path(__file__).resolve().parent
DESIGN = HERE.parent / "design/line-follower.sc"
MODELS = HERE.parent / "models"
PRINT = HERE.parent / "print"
PRINTED = {"Chassis": "chassis", "Cradle": "cradle", "Pivot": "pivot", "Lift arm": "lift-arm", "Fork": "fork", "Line sensor": "line-sensor", "Distance sensor": "distance-sensor"}
BOUGHT = ("Line sensor", "Distance sensor")
DARK, BLUE = ".15 .157 .169 1", ".12 .62 .86 1"


def export(to: Path) -> dict:
    """SolidCraft's MJCF in @to, the pieces beside it; its parameters, mm."""
    with solidcraft.session() as d:
        d.call("doc.open", path=str(DESIGN))
        d.call("file.export_mjcf", path=str(to / "robot.xml"))
        # The same meshes, coarser: MuJoCo takes 200 000 triangles at most.
        d.call("file.export_urdf", path=str(to / "robot.urdf"), chord=0.05)
        for body, file in PRINTED.items():
            d.call("file.export", path=str(to / f"{file}.stl"), bodies=[body], chord=0.05, flat_faces="compact", curved_faces="chord")
            # What is seen: its colours, ten times finer curves.
            d.call("file.export", path=str(to / f"{file}.glb"), bodies=[body], chord=0.005, hierarchy=False)
            # What is printed.
            if body not in BOUGHT:
                d.call("file.export", path=str(to / f"{file}.3mf"), bodies=[body], chord=0.01, flat_faces="compact", curved_faces="chord")
        got = d.call("parameters.list")
    rows = got.get("parameters", got) if isinstance(got, dict) else got
    return {r["name"]: r["value"] for r in rows if isinstance(r.get("value"), (int, float))}


def lump(m, d, bodies):
    """Mass, middle and inertia (about it, world axes) of @bodies as one."""
    mass = sum(m.body_mass[b] for b in bodies)
    com = sum(m.body_mass[b] * d.xipos[b] for b in bodies) / mass
    I = np.zeros((3, 3))
    for b in bodies:
        R, r = d.ximat[b].reshape(3, 3), d.xipos[b] - com
        I += R @ np.diag(m.body_inertia[b]) @ R.T + m.body_mass[b] * (r @ r * np.eye(3) - np.outer(r, r))
    return mass, com, I


def nums(v):
    return " ".join(f"{x:.6g}" for x in v)


def inertial(m, d, bodies, at=(0, 0, 0)):
    mass, com, I = lump(m, d, bodies)
    full = [I[0, 0], I[1, 1], I[2, 2], I[0, 1], I[0, 2], I[1, 2]]
    return f'<inertial pos="{nums(com - np.array(at))}" mass="{mass:.6g}" fullinertia="{nums(full)}"/>'


def robot(work: Path, p: dict) -> str:
    m = mujoco.MjModel.from_xml_path(str(work / "robot.xml"))
    d = mujoco.MjData(m)
    mujoco.mj_forward(m, d)
    name = lambda b: mujoco.mj_id2name(m, mujoco.mjtObj.mjOBJ_BODY, b)
    ids = {name(b): b for b in range(m.nbody)}
    def whole(body):
        """@body and all that is fixed to it."""
        return [b for b in range(1, m.nbody) if m.body_weldid[b] == m.body_weldid[ids[body]]]
    mm = lambda *v: nums([x / 1000 for x in v])

    axle, px, pz = p["axle"], p["px"], p["pz"]
    t = math.radians(p["tilt"]) if p["tilt"] > 2 else p["tilt"]
    up, out = np.array([-math.cos(t), 0, math.sin(t)]), np.array([math.sin(t), 0, math.cos(t)])
    corner = np.array([p["cx"], 0, p["cz"]])
    # The Dot's own frame: the middle of its screen, x right, y up it, z out of it.
    dot = corner + up * 49.9 + out * 19.8
    axes = nums([0, 1, 0, *up])
    robotics = dot + 50.161 * up - 12.73 * out
    box = corner + up * (0.2 + p["dot_l"] / 2) + out * (0.3 + p["dot_t"] / 2)

    fx, fork = p["fork_x"], []
    lug = fx + 4 + p["lug_x"]
    ramp = lambda x: 26 - 6 * (x - fx - 3) / (p["lug_x"] + 8)
    # A tine, without its notch: three pieces with no hollows.
    pieces = [
        [(fx + 3, 8), (lug - 1.3, 8), (lug - 1.3, 14.2), (lug - 2.9, 16), (lug - 2.9, ramp(lug - 2.9)), (fx + 3, 26)],
        [(lug - 2.9, 8), (lug + 2.9, 8), (lug + 2.9, 14.2), (lug - 2.9, 14.2)],
        [(lug + 1.3, 8), (fx + p["tine_l"] - 2, 8), (fx + 4 + p["tine_l"], 11), (fx + 4 + p["tine_l"], 13), (lug + 7, 20), (lug + 2.9, ramp(lug + 2.9)), (lug + 2.9, 16), (lug + 1.3, 14.2)],
    ]
    # Its mouth, a funnel: each side opens towards the tip and gets lower.
    a, b, y0, open_ = fx + 4 + p["tine_l"], fx + 4 + p["tine_l"] + p["mouth_l"], p["tine_in"], p["mouth_out"]
    mouth = [(a, y0, 20), (b, y0 + open_, 16.2), (b - 3.5, y0 + open_ + 3.9, 16.8), (a, y0 + p["tine_t"], 20)]
    meshes = []
    for side in (1, -1):
        n = f"mouth{'L' if side > 0 else 'R'}"
        pts = [(x - px, side * y, z - pz) for x, y, top in mouth for z in (8, top)]
        meshes.append(f'<mesh name="{n}" vertex="{"  ".join(mm(*q) for q in pts)}"/>')
        fork.append(f'<geom class="touch" type="mesh" mesh="{n}"/>')
        for i, poly in enumerate(pieces):
            n = f"tine{'L' if side > 0 else 'R'}{i}"
            pts = [(x - px, side * y, z - pz) for x, z in poly for y in (p["tine_in"], p["tine_in"] + p["tine_t"])]
            meshes.append(f'<mesh name="{n}" vertex="{"  ".join(mm(*q) for q in pts)}"/>')
            fork.append(f'<geom class="touch" type="mesh" mesh="{n}"/>')
        drawn = "\n    ".join(f'<mesh name="{f}" file="{f}.stl" scale="0.001 0.001 0.001"/>' for f in PRINTED.values())
    draw = lambda f, c, at="0 0 0": f'<geom class="drawn" mesh="{f}" pos="{at}" rgba="{c}"/>'
    back = mm(-px, 0, -pz)
    motor = lambda s, side: f'<site name="kode:tt-motor/tt-motor-{side}" pos="{mm(0, s * p["motor_face"], axle)}" xyaxes="0 0 {-s} -1 0 0"/>'
    wheel = lambda s, side: f"""
      <body name="{side} wheel" pos="{mm(0, s * 48.2, axle)}">
        {inertial(m, d, whole(f"kode_tt_wheel_{side}"), (0, s * .0482, axle / 1000))}
        <joint name="tt-motor-{side}" class="gearbox" axis="0 1 0"/>
        <geom name="{side} tyre" class="touch" type="cylinder" size="{mm(axle, 6.2)}" quat="1 1 0 0" friction="0.9 .005 .0001"/>
        <site name="kode:tt-wheel/tt-wheel-{side}" pos="{mm(0, s * 12.5, 0)}" xyaxes="0 0 {-s} -1 0 0"/>
      </body>"""
    eyes = "\n      ".join(
        f'<site name="line-sensor:OUT{i + 1}" pos="{mm(p["eyes"], y, p["eye"])}" quat="0 1 0 0" size="0.0012"/>' for i, y in enumerate((8, 0, -8)))
    hull = lambda n, x, z, wide: f'<geom name="{n}" class="touch" type="box" pos="{mm(sum(x) / 2, 0, sum(z) / 2)}" size="{mm((x[1] - x[0]) / 2, wide / 2, (z[1] - z[0]) / 2)}"/>'
    # The distance sensor looks up a little, over the floor.
    lean = math.radians(p["lean"]) if p["lean"] > 1 else p["lean"]
    nose = p["front"]
    look = nums([math.cos((math.pi / 2 - lean) / 2), 0, math.sin((math.pi / 2 - lean) / 2), 0])
    # A tyre is 24.8 mm wide and rests on all of it; MuJoCo rests a cylinder on its
    # two ends. Half as wide, it takes the same to turn it on the spot.
    # The foot is printed: smooth PLA slides at 0.1 to 0.45 in what is published
    # (PMC12349581, dry, on steel); 0.2 is an estimate for a smooth track, not measured.
    return f"""<!-- Made by make.py from ../design/line-follower.sc: change those, not this. Metres, kg, rad.
     Weights: SolidCraft's volumes; the Kode Dot (85 g), the Robotics (20 g) and the motors (30.6 g) are estimates or data sheets.
     The gearbox is a yellow TT motor's, 1:48: what turns inside it as the wheel feels it (armature) and its rubbing (frictionloss), estimated. -->
<mujoco model="line follower">
  <compiler meshdir="../models" angle="radian" autolimits="true"/>
  <default>
    <default class="drawn"><geom type="mesh" contype="0" conaffinity="0" group="0"/></default>
    <default class="touch"><geom group="3" rgba="1 .2 .5 .4"/></default>
    <default class="gearbox"><joint armature="1.7e-4" frictionloss=".0094" damping="1e-5"/></default>
  </default>
  <asset>
    {drawn}
    {chr(10).join("    " + x for x in meshes).strip()}
  </asset>
  <worldbody>
    <body name="robot" pos="ROBOT_AT">
      <freejoint/>
      {inertial(m, d, whole("robot"))}
      {draw("chassis", DARK)}
      {draw("cradle", DARK)}
      {draw("pivot", DARK)}
      {draw("line-sensor", ".10 .12 .13 1")}
      {draw("distance-sensor", ".10 .12 .13 1")}
      {hull("body", (-p["back"], p["front"]), (p["under"], 45), p["top_w"])}
      {hull("roof", (0, 45), (45, p["top"]), p["top_w"])}
      <geom name="dot" class="touch" type="box" pos="{mm(*box)}" xyaxes="{axes}" size="{mm(p["dot_w"] / 2, p["dot_l"] / 2, p["dot_t"] / 2)}"/>
      <geom name="robotics" class="touch" type="box" pos="{mm(*(corner + up * 100 + out * 10))}" xyaxes="{axes}" size="{mm(23.5, 22.6, 6)}"/>
      <geom name="foot" class="touch" type="sphere" pos="{mm(p["foot"], 0, 5)}" size=".005" priority="1" friction=".2 .005 .0001"/>
      <!-- Kode's own models: a page draws them here. -->
      <site name="kode:dot" pos="{mm(*dot)}" xyaxes="{axes}"/>
      <site name="kode:robotics" pos="{mm(*robotics)}" xyaxes="{axes}"/>
      {motor(1, "left")}
      {motor(-1, "right")}
      <site name="kode:servo/servo" pos="{mm(px, 4, pz)}" xyaxes="0 0 -1 -1 0 0"/>
      <!-- The line sensor's eyes: each looks along its own z. -->
      {eyes}
      <site name="distance-sensor" pos="{mm(nose, 0, p["tof"])}" quat="{look}" size="0.0012"/>{wheel(1, "left")}{wheel(-1, "right")}
      <body name="lift" pos="{mm(px, 0, pz)}">
        {inertial(m, d, whole("lift"), (px / 1000, 0, pz / 1000))}
        <joint name="servo" axis="0 -1 0" range="0 .6109" damping=".01686" armature="5e-5"/>
        {draw("lift-arm", DARK, back)}
        {draw("fork", BLUE, back)}
        <geom name="fork" class="touch" type="box" pos="{mm(fx - 2.6 - px, 0, 10 - pz)}" size="{mm(6.6, p["arm_in"] + p["arm_t"], 3)}"/>
        {(chr(10) + "        ").join(fork)}
      </body>
    </body>
  </worldbody>
</mujoco>
"""


R, X = 190, 200          # the ends' radius and where they start: tighter, and the motors at 0.4 A hardly turn it with the pot up
NEAR = 110               # from a stop's first mark to the second
WIDE, HIGH = 15, 0.3     # insulating tape, a little thick so that it is seen


def bump(x):
    return -R + 20 * (1 - math.cos(2 * math.pi * (x + 50) / (X + 50))) / 2


def track() -> str:
    """The line, once round to the left: a straight, a bump, a half turn, a straight and a half turn."""
    line = [(-X, -R), (-50, -R)]
    line += [(x, bump(x)) for x in (-50 + (X + 50) * i / 32 for i in range(1, 33))]
    line += [(X + R * math.sin(a), -R * math.cos(a)) for a in (math.pi * i / 40 for i in range(1, 41))]
    line += [(-X - R * math.sin(a), R * math.cos(a)) for a in (math.pi * i / 40 for i in range(0, 41))]
    out, half = [], HIGH / 2000
    put = lambda x, y, l, w, a: out.append(f'<geom class="tape" pos="{x / 1000:.5f} {y / 1000:.5f} {half:.5f}" size="{l / 2000:.5f} {w / 2000:.5f} {half:.5f}" euler="0 0 {a:.5f}"/>')
    for (x0, y0), (x1, y1) in zip(line, line[1:]):
        long = math.hypot(x1 - x0, y1 - y0)
        # As much longer as closes the corner on its outside.
        put((x0 + x1) / 2, (y0 + y1) / 2, long + 1.6, WIDE, math.atan2(y1 - y0, x1 - x0))
    # The stops, two marks each across the line: where it picks up, and where it puts down.
    for x, y, ahead in ((-20, R, -1), (-80, -R, 1)):
        put(x - ahead * NEAR, y, WIDE, 70, 0)
        put(x, y, WIDE, 70, 0)
    return f"""<!-- Made by make.py: a white sheet and black tape {WIDE} mm wide. -->
<mujoco>
  <default><default class="tape"><geom type="box" contype="0" conaffinity="0" group="1" rgba=".035 .035 .04 1"/></default></default>
  <worldbody>
    <geom name="sheet" type="box" contype="0" conaffinity="0" group="1" rgba=".95 .95 .94 1" pos="0 0 .00005" size="{(X + R + 32) / 1000} {(R + 45) / 1000} .00005"/>
    {(chr(10) + "    ").join(out)}
  </worldbody>
</mujoco>
"""


if __name__ == "__main__":
    # SolidCraft writes only under the folder it runs in.
    with tempfile.TemporaryDirectory(dir=HERE) as tmp:
        work = Path(tmp)
        p = export(work)
        MODELS.mkdir(exist_ok=True)
        PRINT.mkdir(exist_ok=True)
        for body, f in PRINTED.items():
            if body not in BOUGHT:
                (PRINT / f"{f}.3mf").write_bytes((work / f"{f}.3mf").read_bytes())
            for kind in ("stl", "glb"):
                (MODELS / f"{f}.{kind}").write_bytes((work / f"{f}.{kind}").read_bytes())
        # On the bump's straight, just past a stop, facing +x.
        (HERE / "robot.xml").write_text(robot(work, p).replace("ROBOT_AT", f"-0.112 {-R / 1000} 0"))
    (HERE / "track.xml").write_text(track())
