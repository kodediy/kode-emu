# touch_bench

What the Kode Dot's touch controller, a CST820, tells of a finger: its data sheet
does not say how far a slide goes, how long a long press is, or how two fingers
are told.

From its RAM, with nothing written in its flash, with ESP-IDF v6.1 active:

```sh
export IDF_COMPONENT_MANAGER=0
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python ../button_bench/run.py /dev/cu.usbmodemXXXX build/ram/touch_bench.bin 2900 | tee touch.log
```

The screen says, in Spanish, what to do, how many are left and when each one is
written down, and draws where the finger goes. The top button skips a step:

1. 6 taps, from a quick one to one of about half a second
2. 8 slides to the right, the first as short as one can, each longer
3. 8 to the left, the same
4. 8 up
5. 8 down
6. 6 double taps, from quick to slow
7. 2 long presses, of about 3 s
8. 5 times two fingers: still, apart, and moving

Last, nothing for some seconds, until it sleeps, and one slide up that wakes it.
`words.py` draws the texts into `words.h`.

Then the Kode Dot starts again. Each line has the microseconds since the touch
began and the registers `01h` to `0Ch`, whenever they changed.

Kode Emu runs it too, as an app in a review with `tap` and `slide` steps.
