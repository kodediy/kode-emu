# motion_bench

How a real Kode Dot's motion sensor (QMI8658A) and compass (QMC5883P) read
at rest and turned by hand: their noise, their offsets, the field of the board's
own magnets, and what they feel of the vibration motor.

The Kode Dot lies still on a table, away from metal, for some 40 s. Then a green
light comes on: press the top button, and the light grows brighter. For 40 s
turn it slowly every way, so that each of its six faces looks up once.

From its RAM, with nothing written in its flash, with ESP-IDF v6.1 active:

```sh
export IDF_COMPONENT_MANAGER=0
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python ../haptic_bench/run.py /dev/cu.usbmodemXXXX build/ram/motion_bench.bin 420 | tee bench.log
python read.py bench.log
```

`read.py` needs numpy. Kode Emu runs the bench too, as any merged image.

One Kode Dot, turned by hand: a sphere of 535 mG round 565, -614 and 159 mG on
the compass's axes, and within 2 % of round. With the motor on for seconds, on a
table, the motion sensor read 102, 78 and 388 mg rms at 890 Hz, 0.28 of that at
445 Hz and nothing at 224 Hz; the compass did not change.
