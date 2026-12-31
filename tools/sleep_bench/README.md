# sleep_bench

Every way the ESP32-P4 sleeps and wakes, with ESP-IDF alone: a line on the
console says how (`light ext1`, `deep gpio`...; they are in `main.c`), and what woke
it comes back, as the firmware reads it: `woke deep causes=00000008 ext1=40 ...`.
`causes` has a bit for each `esp_sleep_source_t`, and `ext1` and `gpio` one for each pad.
What is not woken within five seconds wakes by its timer, but for `deep ext1 only`.

With ESP-IDF v6.1 active, and then in Kode Emu, pressing the buttons:

```sh
idf.py build merge-bin
python ways.py ../../target/release/kode-emu build/merged-binary.bin
```
