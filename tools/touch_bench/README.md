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

The glass stays dark and the light says what to do, green for a moment after
each touch it has written down. The top button goes on to the next one:

| light | on the glass |
|---|---|
| blue | 6 taps, from a quick one to one of about half a second |
| red | 8 slides to the right, the first as short as one can, each longer |
| yellow | 8 to the left, the same |
| violet | 8 up |
| cyan | 8 down |
| white | 6 double taps, from quick to slow |
| blue, blinking | 2 long presses, of about 3 s |
| red, blinking | 5 times two fingers: still, apart, and moving |
| off | nothing, for some seconds: it goes to sleep |
| violet | one slide up, that wakes it |

Then the Kode Dot starts again. Each line has the microseconds since the touch
began and the registers `01h` to `0Ch`, whenever they changed.

Kode Emu runs it too, as an app in a review with `tap` and `slide` steps.
