# haptic_bench

How many volts the Kode Dot's haptic driver gives its motor, with no
oscilloscope. The driver cannot give more than its supply, which it measures.
Where the vibration stops growing with the gain, a sample's peak is the supply,
and the rest of the scale follows. Narrow pulses get there with little power,
within what the motor takes. The accelerometer listens.

It plays about two minutes of short buzzes. The Kode Dot lies still on a table.

From its RAM, with nothing written in its flash, with ESP-IDF v6.1 active:

```sh
export IDF_COMPONENT_MANAGER=0
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python run.py /dev/cu.usbmodemXXXX build/ram/haptic_bench.bin | tee bench.log
python read.py bench.log
```

Kode Emu runs it too, as any merged image, but its
accelerometer does not feel the motor: there, `kode-emu log --is haptic` has
the volts.
