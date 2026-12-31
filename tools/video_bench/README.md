# video_bench

The ESP32-P4's picture hardware with ESP-IDF alone: the PPA turns, mirrors, scales,
converts, blends, keys and fills; the JPEG codec encodes and decodes in each of its
formats; the H.264 encoder takes each of its own, and its driver's software decoder
reads it back. Each result is compared with the processor's own, a line for each.

With ESP-IDF v6.1 active and Espressif's H.264 component beside:

```sh
git clone https://github.com/espressif/esp-h264-component
ESP_H264=$PWD/esp-h264-component/esp_h264 idf.py build merge-bin
```

`kode-emu run build/merged-binary.bin` says it on the console. Of the 30, three do not
pass with esp-emu 1.7.0: a JPEG decoded to YUV422 and to YUV420 fails, and to YUV444 it
comes as Y, U, V where ESP-IDF's manual has V, U, Y. Not run on a board: only the
manual's word is behind what is expected.
