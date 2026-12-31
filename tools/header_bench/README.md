# Header bench

What goes on the Kode Dot's expansion header, tried with Espressif's own
drivers. On the console:

1. its touch pads, IO8 to IO15, for six seconds: the benchmarks, and each pad
   that is touched and let go, with how long a read takes;
2. an MH-Z19B with its RX on IO8 and its TX on IO9, asked by UART1 to UART4;
3. for ever, a module as usual and then turned round: a camera's frames, or
   whether an SHT31 answers (SCL on IO8, SDA on IO9) and what a knob on IO21
   gives.

It needs ESP-IDF 6.1:

```
idf.py set-target esp32p4 build merge-bin
kode-emu run --firmware build/merged-binary.bin
```

Then, on `/ws` (docs/GUIDE.md): `{"fingers": ["IO8"]}`, `{"j3": [...]}` with
the parts, `{"turned": true}`. For the header's 3.3 V, a C5 that drives its IO5
low: `KODE_EMU_C5` names a folder with its `merged-binary.bin` and `kode_c5.elf`.

In Kode Emu, on esp-emu 1.7.0, all of it works. It has not been run on a
real Kode Dot.
