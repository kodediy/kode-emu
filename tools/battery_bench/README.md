# battery_bench

The battery of a real Kode Dot: what the board takes from it at rest, and its
discharge curve. With the USB cable in all the time (the charger's `EN_HIZ`
takes the board off it, and the data goes on), and with nothing written in the
flash: it runs from RAM, and kodeOS starts again at the end.

With ESP-IDF v6.1 active, and `pyserial` and `esptool` in its Python:

```sh
export IDF_COMPONENT_MANAGER=0
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
caffeinate -i python run.py /dev/cu.usbmodemXXXX build/ram/battery_bench.bin discharge.csv
```

It charges the cell full, and then takes 50 mAh at a time from it (25 near the
end), with five minutes of rest at no current after each. What spends it is the
P4 at work, the C5 on and the LED, white and bright all the time: cover it.
It stops at 3.3 V, where kodeOS turns off (the cell stands 3.0 V), and charges
it again at 512 mA. It takes a night. `run.py discharge.csv` says the curve:
the voltage at rest for each percentage, and the battery's resistance.

If the computer sleeps or the program there stops, the readings are in the Kode
Dot too: `python run.py PORT - discharge.csv` goes on where it was. If the Kode
Dot's program hangs, the charger's own watchdog puts the cable back in 160 s.

`BENCH_IDLE=20 idf.py -B build/idle ...` builds, instead, what the board takes
at rest with the screen off: 3 minutes. `idle.py PORT` measures it on kodeOS.

In Kode Emu, `BENCH_FAST=1` goes the same road in minutes, from a battery at 1 %.
