"""The panel as the Mac sees it: FB_RECT frames composed into one picture."""

import struct

import kd

W, H = 410, 502


class Screen:
    def __init__(self) -> None:
        self.pixels = bytearray(W * H * 3)
        self.rects = 0

    def apply(self, payload: bytes) -> None:
        x, y, w, h = struct.unpack_from("<HHHH", payload)
        body = memoryview(payload)[8:]
        for row in range(h):
            dst = ((y + row) * W + x) * 3
            self.pixels[dst:dst + w * 3] = body[row * w * 3:(row + 1) * w * 3]
        self.rects += 1

    def lit_fraction(self) -> float:
        px = self.pixels
        return sum(any(px[i:i + 3]) for i in range(0, len(px), 3)) / (W * H)

    def take(self, frames) -> None:
        for t, p in frames:
            if t == kd.FB_RECT:
                self.apply(p)
