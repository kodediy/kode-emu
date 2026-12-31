# sd_bench

The Kode Dot's microSD by every road its pins allow: SDMMC with four data lines
and with one, and SPI, each at several clocks. Each is mounted, written, read
back, compared and timed: long writes, a line kept at a time, new small files.

It works in a folder of its own, `/kodebnch`, and removes it. It never writes
outside the file system, and never formats a card on its own: a run prints who
the card is (`it is 41-SD8GB-2016-03-7496`), and only a build with that text in
`BENCH_FORMAT` formats it, only that card, and only if nothing mounts there.

In Kode Emu, with ESP-IDF v6.1 active:

```sh
export IDF_COMPONENT_MANAGER=0 BENCH_MB=1
idf.py -B build/emu -D SDKCONFIG=build/emu.sdk build
(cd build/emu && python -m esptool --chip esp32p4 merge-bin --pad-to-size 32MB -o ../emu.bin @flash_args)
kode-emu run --firmware build/emu.bin --no-wifi
```

On a Kode Dot, from its RAM, with nothing written in its flash:

```sh
export IDF_COMPONENT_MANAGER=0 BENCH_MB=8 BENCH_LONG_MB=128
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python run.py /dev/cu.usbmodemXXXX build/ram/sd_bench.bin
```

A card that takes no write on four lines, as some counterfeit ones do, is
measured on one line and over SPI.

`BENCH_SPI=1` builds another run instead: the card's answers over SPI bit by
bit, before and after high speed, at each clock and sampling point. Only reads.
`BENCH_FIX=1` builds with a copy of ESP-IDF's `esp_driver_sdspi` that reads the
card at `SPI_SAMPLING_POINT_PHASE_1`: with it SPI goes above 20 MHz.
