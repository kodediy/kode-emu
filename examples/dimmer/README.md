# A light with a knob, as a Kode project

A project with parts to touch and nothing that moves: the knob dims the light,
the button turns it off and on. Open its folder in Kode Emu, and touch the knob
and the button in **Parts**. Or in a terminal:

```sh
kode-emu run examples/dimmer --no-open    # then http://127.0.0.1:8765/ui/
```

The app is in `.kode/artifacts/`, already built: kode-emu does not build a Kode
project. After changing it, `kode build firmware/dimmer` or, in its folder,
`idf.py build`; then open the project again.
