# audio_listen

The Kode Dot's sound three ways, to choose by ear: as it is, with the codec's own
equalizer (first order, the DAC's) and with one by software (six filters). Both
are fitted to the speaker in its case as measured with `audio_bench`, and each
piece is as loud the three ways, by ITU-R BS.1770 on what the speaker gives.

The pieces are a voice (Piper's `es_ES-davefx-medium`, from recordings under
CC0), some music and an interface's sounds, both made by `sounds.py`:

```sh
python sounds.py vits-piper-es_ES-davefx-medium FOLDER
```

It says how even each one is and how much loudness it costs: what an equalizer
raises is taken from how loud all of it can be.

From its RAM, with nothing written in its flash, with ESP-IDF v6.1 active and
esp_hosted 2.12.9 in a folder:

```sh
export IDF_COMPONENT_MANAGER=0 HOSTED=path/to/esp_hosted
idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
python run.py /dev/cu.usbmodemXXXX build/ram/audio_listen.bin FOLDER/sounds.pcm
```

The top button changes the equalizer; on the pad, the right changes the piece, and
up and down the volume. The screen says, in Spanish, which one plays.

For Kode Emu, `SOUNDS=FOLDER/sounds.pcm` puts the sounds in the image, which has to
be one for the flash with 6 MB for the app.
