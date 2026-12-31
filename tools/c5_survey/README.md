# c5_survey

Eighteen of the ESP32-C5's peripherals, those that esp-emu's own list leaves out or
in doubt, each through ESP-IDF's driver. One that hangs or crashes is told so and
the next goes on after a reset. Built and run as `../c5_bench`, with no parts.

With esp-emu 1.7.0 and kode-emu's `c5core.rs`, 31 December 2026:

| | |
|---|---|
| temperature sensor, LP UART and LP I2C (that they start), TWAI FD, ADC, async memcpy, random numbers, UART1, watchpoint | work |
| dedicated GPIO | works; its inputs by kode-emu |
| analog comparator, sigma-delta, glitch filter, LP core, RMT carrier, pin hold, LP IO | nothing happens |
| PARLIO | hangs at the first transmission |

The RMT's carrier is read from its registers for the infrared. Not tried: the
BitScrambler, and the events and tasks of the Event Task Matrix that esp-emu says
it does not have.
