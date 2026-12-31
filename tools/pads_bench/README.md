# pads_bench

What the ESP32-P4 does between its peripherals and its pads, with ESP-IDF alone, for
something plugged in to J3's EXP1 (GPIO8) and EXP2 (GPIO9): a LED of Kode Emu's on each shows
it. Every half a second the console says a `STEP` and what the pad should have.

| Step | EXP1 | EXP2 |
|---|---|---|
| LEDC at a quarter; turned over; none, turned over | 0.25, 0.75, 1 | |
| a plain output low; turned over; high, turned over | 0, 1, 0 | |
| MCPWM at a quarter; turned over | 0.25, 0.75 | |
| sigma-delta at half; at a quarter | 0.50, 0.25 | |
| high by the core's dedicated GPIO | | 1 |
| on hold, then set low; after a restart; set low again | | 1, 1, 1 |
| let go | | 0 |

With ESP-IDF v6.1 active, and the image then in Kode Emu:

```sh
idf.py build merge-bin
```
