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

With `HAPTIC_FEEL=1` when it is built, it plays each built-in vibration for a
hand instead, as kode-sdk has it at the motor's rated volts (blue light) and
made of hits that stop (green). A button of the cross begins, pauses and goes on; the
top one ends it. Give `run.py` 1900 seconds.

With `HAPTIC_HITS=1` when it is built, it plays single hits instead, with no
brake, with the chip's own and with one drawn in the wave, to see how short they
get; `read_hits.py` reads those. `HAPTIC_SIX=1` plays kode-sdk's six built-in vibrations
whole, with the brake and without, read the same way. `HAPTIC_LEVELS=1` plays single pushes with
none, a third, two thirds and all of that brake; `HAPTIC_LEVELS_FEEL=1` does it for a hand: the top
button plays the next one, a button of the cross the same again, and holding the top one ends it.
`HAPTIC_FINER=1` does the same with each built-in vibration as kode-sdk has it (blue light) and drawn finer (green).
`HAPTIC_CURVES=1` plays those two of each for the accelerometer, and single pushes that are soft,
brake by half, grow or fade, read with `read_hits.py`.

Kode Emu runs it too, as any merged image, but its
accelerometer does not feel the motor: there, `kode-emu log --is haptic` has
the volts.
