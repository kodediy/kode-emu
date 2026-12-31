# button_bench

How the Kode Dot's six buttons bounce, pressed by a hand: when each contact
closes and opens, on the way in and on the way out.

The top button is on a pin of the P4, and each of its changes is timed to 1 us.
The other five are behind the expander, which is looked at every 23 us or so;
`int` counts how many times its interrupt fell, which tells of anything shorter.

From its RAM, with nothing written in its flash, with ESP-IDF v6.1 active:

```sh
export IDF_COMPONENT_MANAGER=0
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python run.py /dev/cu.usbmodemXXXX build/ram/button_bench.bin 1300 | tee bench.log
python read.py bench.log
```

The light says what to do. Blue: press each button softly, again and again,
until the light is green, and go on to the next one, in any order. It blinks
white when all six are done, and then red asks for hard presses, and violet for taps as
quick as one can. Then the Kode Dot starts again.

Kode Emu runs it too, as any merged image.
