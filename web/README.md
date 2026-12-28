# The page

The Kode Dot in the browser, talking to the bridge over `/ws` (or, in a
browser tab with no server, to `web-tab/tab.js`, which stands in for it).

| File | What it is |
|---|---|
| `index.html`, `sim.js` | the page and its protocol: the glass, the buttons, the LED, the haptic, the speaker, the microphone, the console and the cards of Settings |
| `audio-worklet.js` | the speaker and the microphone |
| `bench.js` | the 3D bench (three.js): the Kode Dot, what is plugged into J3 and its wires |
| `code.js` | the Code tab: a project's files, edited and run (CodeMirror) |
| `apps.js` | the Apps tab: the apps of apps.kode.diy, installed in the running kodeOS |
| `kode-dot.png`, `kode-dot.json` | the 2D view: kode-sdk's own render of the device and its geometry (`components/kui/sim/device/`, kode-sdk a5e1e25, GPL-3.0), copied unchanged: the glass sits at (96, 100), 410x502, one picture pixel per panel pixel |
| `models/` | the 3D models (glTF, Draco) and where each one's pins are (`.pins.json`), exported from Kode's CAD. The Kode Dot, the F*CK and the Mesh are their outer skin only, with a black solid inside; the rest go whole |
| `brand/` | Kode's fonts (DM Sans and Outfit, SIL Open Font License, their texts beside them), colours and logos |
| `vendor/` | three.js and CodeMirror, unchanged, each with its licence (MIT) |
