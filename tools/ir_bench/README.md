# ir_bench

What the Kode Dot's infrared receiver gives of a real remote, in microseconds,
from near, from some metres and with a strong light on it; and what it hears
of the Kode Dot's own emitters, at several carriers and with marks of a few
cycles. Kode Emu's receiver (`crates/kodedot-board/src/ir.rs`) is compared with it.

The receiver is the C5's, so the C5 has to have `kode_slave_c5`, as every Kode Dot
has: this asks it for each signal. It takes esp-hosted 2.12.9, the version that
goes with it, from its own repository.

With ESP-IDF v6.1 active, in this folder:

```sh
mkdir components && cd components
git clone https://github.com/espressif/esp-hosted-mcu esp_hosted
(cd esp_hosted && git checkout 048c92ba && git submodule update --init)
git clone -b wifi_remote-v1.6.5 https://github.com/espressif/esp-wifi-remote ../build/esp-wifi-remote
cp -R ../build/esp-wifi-remote/components/esp_wifi_remote . && cd ..

export IDF_COMPONENT_MANAGER=0
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python run.py /dev/cu.usbmodemXXXX build/ram/ir_bench.bin | tee bench.log
python read.py bench.log
```

It runs in the Kode Dot's RAM, with nothing written in its flash. The glass says,
in Spanish, what to do, how many are left and when each one is written down. The
receiver is on the right edge. The top button skips a step:

- First it hears itself for some 15 s, best with nothing beside that edge, and
  then nothing, with the glass black and all white.
1. 3 keys of the remote from a hand's width away
2. One key held for 3 s
3. 3 keys from 4 metres
4. A strong light on that edge (the sun, or a lamp with a filament) and one
   key once it is there, and then 4 s with none; skipped, it ends here
5. 3 keys with that light

Then the Kode Dot starts again. `main/words.py` draws the texts into `main/words.h`.

Kode Emu runs it too, as any merged image (without `sdkconfig.ram`).
