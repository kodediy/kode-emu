# lp_bench

The ESP32-P4's LP core, with ESP-IDF alone: a line on the console says what its
program does, and what came of it is said back.

| Line | What it tries | What comes back |
|---|---|---|
| `count` | woken by the LP timer each 100 ms, for a second | `runs=10 result=64` |
| `maths` | its instructions, against known results | `result=0` |
| `answer` | called by the main cores, twice | `result=cafe` |
| `alarm` | the LP timer as an interrupt, in a `wfi` | `result=1` |
| `level` | it follows the buttons' line and copies it to GPIO 0 | `in 1 out 1`, `in 0 out 0` with the bottom one pressed |
| `charger` | its LP I2C asks the charger for a register | `result=48` |
| `talk` | its printf and its LP UART | two lines from it |
| `light`, `deep` | it wakes the main cores, at its third run | `woke causes=00000040 runs=3` |
| `drive` | the LP pads by the main cores alone, and their pulls | `up is 1`, `down is 0` |

With ESP-IDF v6.1 active, and the image then in Kode Emu:

```sh
idf.py build merge-bin
```
