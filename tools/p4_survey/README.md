# p4_survey

Twenty-three tries of the ESP32-P4's peripherals, those that esp-emu's own list leaves
out or in doubt, each through ESP-IDF's driver. One that hangs or crashes is told so and the
next goes on after a reset. The sister of `c5_survey`, for revision 3 of the chip.

With esp-emu 1.7.0 and Kode Emu, 31 December 2026:

| | |
|---|---|
| temperature sensor, TWAI, ADC, ADC by DMA, UART1, LEDC fade, async memcpy, random numbers, watchpoint, MCPWM capture of a pulse | work |
| dedicated GPIO | works, by kode-emu |
| sigma-delta, plain output turned over in the GPIO matrix, pin hold | the pad as read by the app itself does not move; what is plugged in sees them, by kode-emu (`../pads_bench`) |
| glitch filters, RMT carrier | nothing happens |
| MCPWM capture of the chip's own 1 kHz PWM | about four edges in ten |
| BitScrambler, UART by DMA | the driver's wait runs out |
| SPI slave | the master is not heard |
| I2C slave | nobody answers the address |
| I3C | hangs as it looks for devices |

The comparator (esp-emulator#117) and the PARLIO (esp-emulator#116) are not tried again. Nor
are the touch pads, the camera, the screen, USB, Ethernet and the cryptography, which
have their own places.
