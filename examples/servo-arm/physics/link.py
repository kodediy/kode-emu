"""The arm of SolidCraft in MuJoCo, moved by the pulses an app sends its servos in kode-emu.

    uv run --with mujoco --with websockets physics/link.py --view

It listens to a running `kode-emu run` (its page's WebSocket). kode-emu says each
servo's pulse with the emulated time it changed at, and how far that time has
come: the physics runs up to there and no further, so both share one clock
however fast the computer emulates.
"""
import argparse
import asyncio
import json
import struct
from pathlib import Path

import mujoco
import numpy as np
import websockets

HERE = Path(__file__).resolve().parent
# J3's part -> the actuator it drives.
SERVOS = {"shoulder": "ServoShoulder", "elbow": "ServoElbow"}
# An SG90's pulse: 1500 us is the middle of its travel, 500 us more or less an end.
MID_NS, SPAN_NS = 1_500_000, 500_000
BUTTONS = 0x81
TOP = 1


def angle(high_ns: float) -> float:
    """Where a pulse this long sends the servo, in radians from the middle of its travel."""
    return float(np.clip((high_ns - MID_NS) / SPAN_NS, -1, 1)) * np.pi / 2


class Arm:
    """The scene, in step with the emulated time."""

    def __init__(self):
        self.model = mujoco.MjModel.from_xml_path(str(HERE / "scene.xml"))
        self.data = mujoco.MjData(self.model)
        self.started = False    # has every servo a pulse to go by?
        self.pulses = {}
        self.sim_ns = 0         # the emulated time the physics has reached
        self.on_step = None

    def message(self, j: dict):
        """One of kode-emu's JSON messages."""
        # Pulses that were there before this joined: kode-emu only says changes.
        for name, state in j.get("part_state", {}).items():
            if name in SERVOS and name not in self.pulses and float(state.get("pulse_us", 0)) > 0:
                self._pulse(name, float(state["pulse_us"]) * 1000)
        if s := j.get("servo"):
            if s["name"] in SERVOS and s["high_ns"] > 0:
                self._run(s["at_ns"])
                self._pulse(s["name"], s["high_ns"])
        if "clock" in j:
            self._run(j["clock"])

    def _pulse(self, name: str, high_ns: float):
        self.pulses[name] = high_ns
        self.data.actuator(SERVOS[name]).ctrl = angle(high_ns)
        if not self.started and len(self.pulses) == len(SERVOS):
            # Where the arm was before anyone looked is not known: where it is sent.
            self.started = True
            for n, a in SERVOS.items():
                joint = self.model.actuator(a).trnid[0]
                self.data.qpos[self.model.jnt_qposadr[joint]] = angle(self.pulses[n])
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


async def follow(url: str, arm: Arm, *, press=False, seconds=None, log=None, viewer=None):
    async with websockets.connect(url, max_size=None) as ws:
        end = None
        async for m in ws:
            if log:
                raw = m if isinstance(m, bytes) else m.encode()
                log.write(struct.pack("<BI", isinstance(m, bytes), len(raw)) + raw)
            if isinstance(m, bytes):
                continue
            arm.message(json.loads(m))
            if arm.started and arm.sim_ns and end is None:
                end = arm.sim_ns + (seconds or 0) * 1e9
                if press:
                    await ws.send(b"KD" + struct.pack("<BIB", BUTTONS, 1, TOP))
                    await asyncio.sleep(0.5)
                    await ws.send(b"KD" + struct.pack("<BIB", BUTTONS, 1, 0))
            if viewer:
                if not viewer.is_running():
                    return
                viewer.sync()
            if seconds and end is not None and arm.sim_ns > end:
                return


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--url", default="ws://127.0.0.1:8765/ws")
    p.add_argument("--view", action="store_true", help="MuJoCo's window (on a Mac, run it with mjpython)")
    p.add_argument("--press", action="store_true", help="press the Kode Dot's top button on joining")
    p.add_argument("--seconds", type=float, help="stop after this much emulated time")
    p.add_argument("--log", type=argparse.FileType("wb"), help="keep every message, to play them again")
    a = p.parse_args()
    arm = Arm()
    viewer = None
    if a.view:
        import mujoco.viewer
        viewer = mujoco.viewer.launch_passive(arm.model, arm.data)
    asyncio.run(follow(a.url, arm, press=a.press, seconds=a.seconds, log=a.log, viewer=viewer))
    print("servos:", {n: f"{ns / 1000:.0f} us" for n, ns in arm.pulses.items()})
    print("cubes (mm):", [np.round(arm.data.body(f"cube{i}").xpos * 1000, 1).tolist() for i in (1, 2, 3)])


if __name__ == "__main__":
    main()
