# Roadmap

The aim: **the same binary runs on the board and in the emulator** - the
official kodeOS, the apps from apps.kode.diy, an Arduino upload through the
mailbox - with nothing linked in for the emulator. That is where it stands:
there is one build, the board's.

Since esp-emu 1.1.0 a board binary runs unchanged: kodeOS v0.1.1's factory
pack boots in kode-emu with its screen, its microSD, and its C5's WiFi and
BLE. Since esp-emu 1.3.0 the USB-C port is esp-emu's too, with kode-emu as
the computer on its cable, and the console is the firmware's USB-Serial/JTAG,
so kemu, the component kode-emu linked into a build for the emulator, is
gone.

## Where each part stands (on esp-emu 1.7.0)

| Part of the Kode Dot | Today | Waits for |
|---|---|---|
| ESP32-P4, flash, PSRAM | esp-emu | - |
| I2C chips, buttons, IRQs | esp-emu's virtual parts, answered by kode-emu | - |
| MIPI-DSI panel (410×502) | esp-emu (1.1.0); kode-emu is the panel on DSI virtual channel 0 over `--cosim-tcp`: the rows that changed, and the DCS commands, into a CO5300 with its memory. esp-emu answers a read of the panel with zeros, and says so on the console; kode-emu puts the panel's answer in their place over `--gdb` (`reads.rs`), for code in the flash and not in a browser tab. Since 1.2.0 the screen survives a flash write, so an app adopted from the mailbox keeps it ([esp-emulator#64](https://github.com/espressif/esp-emulator/issues/64)) | - |
| JPEG, PPA, the H.264 encoder | esp-emu (1.1.0); no JPEG decode to YUV yet (`tools/video_bench`) | - |
| I2S (speaker, microphone) | esp-emu; kode-emu is the ES8311's audio end. Since 1.1.0 the word clock's edges reach only a consumer that watches GPIO 37 ([esp-emulator#52](https://github.com/espressif/esp-emulator/issues/52)) | - |
| microSD (SDMMC slot 0, or SPI) | esp-emu (1.1.0, `--sd`); since 1.4.0 the card goes in and out while it runs | - |
| ESP32-C5 over SDIO (WiFi, BLE) | esp-emu (1.1.0): Kode's kode_slave_c5, carried built in `radio/`, in a second esp-emu, `--hosted`; esp-emu's open soft AP "kode-emu". Its BLE controller is Bumble's virtual link (`--ble-hci`), with a phone on it in the window (`ble.rs`) | - |
| The C5's infrared | the C5's RMT, in esp-emu; kode-emu reads IO24's edges over the C5's `--cosim-tcp`, and the carrier from its registers, and plays any signal into IO23 as a TSOP75338 gives it (`kodedot-board`'s `ir.rs`) | - |
| The P4's light and deep sleep | esp-emu (1.6.0) sleeps and has the timer and a GPIO; kode-emu holds its clock to true time (`pace.rs`) and wakes it by EXT1, the LP pads and the UARTs, over `--gdb` (`sleep.rs`); tried with `tools/sleep_bench` | - |
| The P4's LP core | missing in esp-emu; kode-emu runs it (`crates/p4-lp`) and reaches the chip over `--gdb` (`lp_core.rs`); tried with `tools/lp_bench`. No LP SPI, ADC, I2S or mailbox, and no interrupt to the main cores awake | - |
| The P4's pads | esp-emu turns over a peripheral's signal; kode-emu does so with a plain output's, and the holds, the sigma-delta and the dedicated GPIO (`pads.rs`), over `--gdb`; tried with `tools/pads_bench` | - |
| The P4's other peripherals | esp-emu; tried one by one with `tools/p4_survey`. Missing: the BitScrambler, I3C, UHCI, SPI and I2C slaves, the glitch filters, the RMT's carrier, the comparator, the PARLIO | [esp-emulator#116](https://github.com/espressif/esp-emulator/issues/116), [#117](https://github.com/espressif/esp-emulator/issues/117) |
| The P4's 32 kHz crystal | esp-emu (1.6.0) | - |
| The C5's sleep, its 32 kHz crystal, the network at 5 GHz, its dedicated GPIO's inputs | missing in esp-emu; `c5core.rs` finds in the firmware's ELF where it touches them (`rv.rs`), stops it there over `--gdb` and stands in for the chip | to have them in esp-emu |
| The C5's low-power core and pins, pin hold, matrix inversion, sigma-delta, glitch filters, analog comparator, PARLIO | missing in esp-emu (`tools/c5_survey`) | esp-emu |
| esp-emu's source and terms | - | [esp-emulator#10](https://github.com/espressif/esp-emulator/issues/10) |
| IMU, magnetometer | `kodedot-chips` (QMI8658A, QMC5883P), whole by their data sheets, posed from the page (`MOTION`, `MOVE`) | - |
| USB-OTG (the USB-C port) | esp-emu (1.3.0): the firmware's own TinyUSB on the P4's full-speed USB-OTG, in every binary; kode-emu is the computer on the cable over the co-simulation's USB host (`--usb-host cosim`, `usblink.rs`): mass storage, keyboards and mice, and a CDC-ACM serial port (kodeOS's dock console), which the console's input then goes through. No isochronous (UVC). Since 1.7.0 the app can be the host too: a keyboard, a mouse, a drive or a serial port with its own supply (`usbc.rs`); esp-emu does not look at which pads the controller is on | - |
| Console | the firmware's USB-Serial/JTAG, or UART0 when that is its console (ESP-IDF's default), through esp-emu's stdin and stdout, whose receive FIFO has held its sender back since 1.4.0. With the computer plugged in, through kodeOS's USB serial port instead, at USB's pace | - |
| Clock | set from the network, as on a board; with no network it stays unset | - |
| 125 kHz RFID | kode-emu (`rfid/`): the circuit, from the carrier on GPIO47 to the voltage on GPIO54's ADC (`AnalogWave`), with any card or signal in front, a T5577 to write and a reader that reads the Kode Dot. kode-sdk plays cards with the PARLIO, which esp-emu 1.7.0 does not have: kode-emu reads what it is given and plays it (`parlio.rs`), but not in a browser tab. An app that reads with the analog comparator, which it does not have either, sees no card | - |
| Expansion header J3 | esp-emu's own `.wasm` parts (`--cosim-board`), from Espressif's examples kit for the pinned esp-emu, on the positions the page picks (`parts.rs`). Since 1.4.0 they go in and out while it runs; a LED restarts the Kode Dot. Kode's Camera and Robotics modules are parts too (`parts/`). esp-emu joins serial parts to UART0 and UART1; kode-emu carries UART2 to UART4 itself (`uarts.rs`) | - |
| NFC | kode-emu (`nfc/`): the ST25R3916B whole on SPI (its chip select a GPIO the driver drives, watched for each access's bounds), its transparent and stream modes too; eleven kinds of tag, read and written, a phone that reads the Kode Dot, and another device of NFCIP-1's active mode | - |

## Releases

- **0.3.0 - the board's own binaries.** The screen, the microSD and the C5
  leave kemu on esp-emu 1.1.0.
- **0.3.1 - esp-emu 1.2.0**, the window in English and its speed readout.
- **0.4.0 - kode-emu, esp-emu 1.3.0**: no stall at the boot, faster, and
  the USB-C port in esp-emu for every binary.
- **0.5.0 - one build**: kemu is gone; the console is the
  USB-Serial/JTAG, installs go through the mailbox, the clock comes from the
  network.

Alongside these, whenever they are ready:

- **The web.** The whole Kode Dot runs in a browser tab, with no server
  (`web-tab/`), on esp-emu's WebAssembly build: slower than on your own
  computer, with no building and no Bluetooth pairing yet.
- **Speed.** Each esp-emu runs on one core: about real time on an Apple
  M-series Mac, a third of it on a small x86 server - [esp-emulator#53](https://github.com/espressif/esp-emulator/issues/53).
  The C5 runs in its own process, on a core of its own.
  The stall while the P4 talked to the C5 is gone in esp-emu 1.3.0
  ([esp-emulator#70](https://github.com/espressif/esp-emulator/issues/70)).
- **`--cosim-wait N`** (to propose to Espressif): hold the chip in reset
  until N devices have registered, which saves the double boot at start.
