# link_bench

Whether the one DSI lane of the Kode Dot carries its screen at 24 bits a pixel,
and at which speed. Nothing is written in its flash. With ESP-IDF v6.1 active:

```sh
export IDF_COMPONENT_MANAGER=0
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python ../button_bench/run.py /dev/cu.usbmodemXXXX build/ram/link_bench.bin 900 | tee link.log
```

First, alone and for about two minutes, six ways of driving the lane with five
pictures each. A `LINK` line has, for each, the packets that the panel itself
counted as wrong (its 05h: ECC or CRC), the pictures a second, and what the P4
saw: underruns, pictures missed and errors of its DSI host. `cut` is ESP-IDF's
own DMA length at 24 bits, a word short. `PPA` lines are how long the P4's 2D
accelerator takes at each depth.

Then five pictures for a person, twice round, with what to look at in Spanish; the
top button goes on:

1. a glow and a dusk, the left half as 16 bits have it and the right as 24;
2. the same at 24 bits, moving;
3. a page of words that must stand still, at 24 bits and 480 Mbps;
4. the same at 500 Mbps;
5. the same at 16 bits and 480 Mbps, which kode-sdk's comments say shook.

A red line goes round the glass's edge in all but the second: all four sides
must be seen, whole. `python words.py` makes `main/words.h` again (Pillow).
