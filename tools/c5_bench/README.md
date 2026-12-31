# c5_bench

What an ESP32-C5 does by itself and esp-emu leaves out, tried one by one and told
on its console. With ESP-IDF v6.1 active, each part is a build of its own:

```sh
part=sleep   # sleep, crystal, network or power
extra=$([ $part = sleep ] || echo ";sdkconfig.$part")
idf.py -B build/$part -D SDKCONFIG=build/$part.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults$extra" \
       -D IDF_TARGET=esp32c5 build merge-bin
cd ../.. && ESP_EMU=esp-emu C5_APP=$PWD/tools/c5_bench/build/$part C5_SECS=25 \
       cargo test -p kode-emu c5core::bench -- --ignored --nocapture
```

- `sleep`: light sleep by the timer, IO3, EXT1 on IO2 and a key on the console, then
  deep sleep by the timer, IO1 and EXT1. The test moves the pins once a second.
- `crystal`: the same, with the slow clock from the 32 kHz crystal.
- `network`: scans and joins `kode-emu` at 2.4 GHz, at 5 GHz and at both.
- `power`: connected, with ESP-IDF's own light sleep between one tick and another.

`../c5_pins` is the C5's wires, built for both chips: the C5 raises IO3 and
tells the card's switch, and the P4 sleeps until its GPIO2 rises; then the P4 raises
GPIO3 and the C5 sleeps until its IO2 does. Build it with
`-D IDF_TARGET=esp32c5` and with `esp32p4`, and run it with `$KODE_EMU_C5` at the
first: `KODE_EMU_C5=.../esp32c5 kode-emu run --firmware .../esp32p4/merged-binary.bin`.
