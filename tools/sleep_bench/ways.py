"""Each way to sleep and wake, in Kode Emu: python ways.py KODE_EMU MERGED_BIN"""

import asyncio
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parents[2] / "tests"))
import kd  # noqa: E402
from emu_helpers import boot  # noqa: E402

# What is said, the button that wakes it, after how long, and what it has to say.
TIMER, EXT1, GPIO = "causes=00000010", "causes=00000008 ext1=40", "causes=00000080"
LIGHT = [
    ("light timer", 0, 0, TIMER),
    ("light ext1", kd.BTN_BOT, 1, EXT1),
    ("light ext1", kd.BTN_BOT, 0.1, EXT1),
    ("light gpio low", kd.BTN_BOT, 1, GPIO),
    ("light gpio 35", kd.BTN_TOP, 1, GPIO),
]
DEEP = [
    ("deep timer", 0, 0, TIMER),
    ("deep ext1 low", kd.BTN_BOT, 1, EXT1),
    ("deep ext1 only", kd.BTN_BOT, 3, EXT1),
    ("deep gpio", kd.BTN_BOT, 1, GPIO + " ext1=0 gpio=40"),
]


async def tried(exe, merged, ways):
    with tempfile.TemporaryDirectory() as tmp:
        k = await boot(exe, Path(tmp), {"merged_bin": Path(merged)}, "--no-phone")
        right = True
        try:
            await asyncio.sleep(1.5)
            for say, button, after, expected in ways:
                woke = asyncio.Queue()
                hear = lambda line: "woke" in line and woke.put_nowait((time.time(), line))  # noqa: E731
                k.on_line.append(hear)
                await k.console_in(say)
                await asyncio.sleep(after)
                at = time.time()
                if button:
                    await k.send(kd.BUTTONS, bytes([button]))
                try:
                    when, line = await asyncio.wait_for(woke.get(), 7)
                except asyncio.TimeoutError:
                    when, line = at, "nothing"
                right &= expected in line and when >= at
                print(f"{'ok ' if expected in line else 'BAD'} {say:15} {1000 * (when - at):4.0f} ms  {line}", flush=True)
                await k.send(kd.BUTTONS, bytes([0]))
                await asyncio.sleep(0.5)
                k.on_line.remove(hear)
        finally:
            await k.stop()
        return right


async def main():
    return all(await asyncio.gather(*(tried(sys.argv[1], sys.argv[2], ways) for ways in (LIGHT, DEEP))))


sys.exit(0 if asyncio.run(main()) else 1)
