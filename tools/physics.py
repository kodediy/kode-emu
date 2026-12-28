"""A Kode project's mechanics in MuJoCo, moved by what its app does in kode-emu.

    uv run --with mujoco --with websockets tools/physics.py PROJECT --view

It reads PROJECT/hardware/physics/scene.xml, and drives each actuator called as
a part of hardware/parts.json with that part's servo. It listens to a running
`kode-emu run PROJECT` (its page's WebSocket), which says each servo's pulse with
the emulated time it changed at, and how far that time has come: the physics
runs up to there and no further, so both share one clock however fast the
computer emulates.
"""
import argparse
import asyncio
import json
import struct
import sys
from pathlib import Path

import mujoco
import numpy as np
import websockets

# A servo's pulse: from one end of its actuator's ctrlrange to the other.
MIN_NS, MAX_NS = 1_000_000, 2_000_000
BUTTONS = 0x81
TOP = 1


class Physics:
    """The scene, in step with the emulated time."""

    def __init__(self, project: Path):
        hardware = project / "hardware"
        self.model = mujoco.MjModel.from_xml_path(str(hardware / "physics/scene.xml"))
        self.data = mujoco.MjData(self.model)
        parts = [p["id"] for p in json.loads((hardware / "parts.json").read_text())["parts"]]
        actuators = {self.model.actuator(i).name for i in range(self.model.nu)}
        # kode-emu's name for the part (no dashes) -> the actuator it drives.
        self.servos = {p.replace("-", "_"): p for p in parts if p in actuators}
        if not self.servos:
            sys.exit(f"no actuator of {hardware / 'physics/scene.xml'} is called as a part of parts.json")
        self.started = False    # has every servo a pulse to go by?
        self.pulses = {}
        self.sim_ns = 0         # the emulated time the physics has reached
        self.on_step = None

    def angle(self, name: str, high_ns: float) -> float:
        """Where a pulse this long sends the servo, in its actuator's range."""
        low, high = self.model.actuator(self.servos[name]).ctrlrange
        return float(np.interp(high_ns, (MIN_NS, MAX_NS), (low, high)))

    def message(self, j: dict):
        """One of kode-emu's JSON messages."""
        # Pulses that were there before this joined: kode-emu only says changes.
        for name, state in j.get("part_state", {}).items():
            if name in self.servos and name not in self.pulses and float(state.get("pulse_us", 0)) > 0:
                self._pulse(name, float(state["pulse_us"]) * 1000)
        if s := j.get("servo"):
            if s["name"] in self.servos and s["high_ns"] > 0:
                self._run(s["at_ns"])
                self._pulse(s["name"], s["high_ns"])
        if "clock" in j:
            self._run(j["clock"])

    def _pulse(self, name: str, high_ns: float):
        self.pulses[name] = high_ns
        self.data.actuator(self.servos[name]).ctrl = self.angle(name, high_ns)
        if not self.started and len(self.pulses) == len(self.servos):
            # Where it was before anyone looked is not known: where it is sent.
            self.started = True
            for n, a in self.servos.items():
                joint = self.model.actuator(a).trnid[0]
                self.data.qpos[self.model.jnt_qposadr[joint]] = self.angle(n, self.pulses[n])
            mujoco.mj_forward(self.model, self.data)

    def _run(self, to_ns: int):
        # The first time heard, or a reset, which starts it again from 0.
        if not self.started or self.sim_ns == 0 or to_ns < self.sim_ns - 1_000_000_000:
            self.sim_ns = to_ns
            return
        step_ns = round(self.model.opt.timestep * 1e9)
        while self.sim_ns + step_ns <= to_ns:
            mujoco.mj_step(self.model, self.data)
            self.sim_ns += step_ns
            if self.on_step:
                self.on_step(self)

    def loose(self) -> dict:
        """Where each body that nothing holds has ended, in mm."""
        free = [i for i in range(self.model.njnt) if self.model.jnt_type[i] == mujoco.mjtJoint.mjJNT_FREE]
        bodies = [self.data.body(self.model.jnt_bodyid[i]) for i in free]
        return {b.name: np.round(b.xpos * 1000, 1).tolist() for b in bodies}


async def follow(url: str, physics: Physics, *, press=False, seconds=None, log=None, viewer=None):
    async with websockets.connect(url, max_size=None) as ws:
        end = None
        async for m in ws:
            if log:
                raw = m if isinstance(m, bytes) else m.encode()
                log.write(struct.pack("<BI", isinstance(m, bytes), len(raw)) + raw)
            if isinstance(m, bytes):
                continue
            physics.message(json.loads(m))
            if physics.started and physics.sim_ns and end is None:
                end = physics.sim_ns + (seconds or 0) * 1e9
                if press:
                    await ws.send(b"KD" + struct.pack("<BIB", BUTTONS, 1, TOP))
                    await asyncio.sleep(0.5)
                    await ws.send(b"KD" + struct.pack("<BIB", BUTTONS, 1, 0))
            if viewer:
                if not viewer.is_running():
                    return
                viewer.sync()
            if seconds and end is not None and physics.sim_ns > end:
                return


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("project", type=Path, help="a Kode project's folder")
    p.add_argument("--url", default="ws://127.0.0.1:8765/ws")
    p.add_argument("--view", action="store_true", help="MuJoCo's window (on a Mac, run it with mjpython)")
    p.add_argument("--press", action="store_true", help="press the Kode Dot's top button on joining")
    p.add_argument("--seconds", type=float, help="stop after this much emulated time")
    p.add_argument("--log", type=argparse.FileType("wb"), help="keep every message, to play them again")
    a = p.parse_args()
    physics = Physics(a.project)
    viewer = None
    if a.view:
        import mujoco.viewer
        viewer = mujoco.viewer.launch_passive(physics.model, physics.data)
    asyncio.run(follow(a.url, physics, press=a.press, seconds=a.seconds, log=a.log, viewer=viewer))
    print("servos:", {n: f"{ns / 1000:.0f} us" for n, ns in physics.pulses.items()})
    print("loose bodies (mm):", physics.loose())


if __name__ == "__main__":
    main()
