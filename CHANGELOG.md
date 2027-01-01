# Changelog

What changes from one kode-emu release to the next. The versions follow
[SemVer](https://semver.org): until 1.0 a minor release (0.2, 0.3…) may
change how kode-emu is used, and says so here.

## [Unreleased]

### Added

- **What an AI draws has a form, and its cables a way.** The guide says how to make a piece
  look designed and not like a box (the fit first and then the form, Kode's own style unless
  another is asked for, and three pictures to look at before showing it), and how to draw each
  cable's plug, its channel and its slack at a joint with the piece.
- **Print**, in the bar of a project with printed parts: they are seen on a printer's bed
  made into lines by a slicer of our own, and go to a Bambu Lab through Bambu Connect, or to
  a file for a Voron. It is being tested: nothing has been printed with it yet. Bambu
  Connect is started first if it is closed.
- **A project brings parts of its own**, that Kode's library does not have, in
  `hardware/own-parts/`; the line follower's two sensors are its own now.
- **My parts**: a part that came out well is saved from the library, in "This
  invention", and any other project can use it. They are in a folder of yours, that
  you choose in the settings.
- **What is put in front of the Kode Dot is on the table**: NFC tags, a 125 kHz card
  and an infrared remote are in the library, in a tray of their own, "Objects", and with Kode's own
  models of them. The Kode Dot goes on top of what it reads, or has it at its back when it
  is part of something. The remote's keys are pressed on it, and it is heard only
  from the side of the infrared window. The Kode Dot's own card keeps only what is
  its own: "Shake it" and "Knock on it" are gone from it; a test still knocks on it.
  What would be inside a robot, at the Kode Dot's back, is drawn beside it.
- **A test shakes the Kode Dot**: `{"shake": 1}`, so many seconds.
- **The ESP32-P4's pads are whole.** A pad on hold stays as it was, a restart included;
  a plain output turned over in the GPIO matrix, the sigma-delta and the cores' dedicated GPIO reach
  what is plugged in. And an app that uses a peripheral that nobody emulates yet (the
  BitScrambler, the I3C controller, the UARTs' DMA) is told so on the console.
- **The ESP32-P4's LP core runs.** esp-emu has none, so Kode Emu does it: its program
  runs with the main cores awake or asleep, wakes them, reads and moves the LP pads and
  talks to the board's chips by its own I2C. What it prints is on the console.
- **The ESP32-P4 sleeps and wakes as the board's.** Five seconds asleep last five
  seconds, and it wakes by its pads (EXT1, a GPIO, an LP pad) and serial ports, no
  longer by its timer alone, light or deep. So kodeOS that was switched off comes back
  with the bottom button, and with the cable out it sleeps light.
- **The ESP32-C5 sleeps**, light and deep, and wakes by its timer, its pins, a
  UART, the radio or the P4; it has its 32 kHz crystal; and `kode-emu` is a
  network at 5 GHz too. esp-emu has none of it: kode-emu puts it beside any
  firmware the C5 runs ([what is not there](docs/GUIDE.md#what-kode-emu-adds-to-the-c5)).
- **The C5's pins reach the board**: it and the P4 wake each other, and it
  knows if there is a card in the slot.
- **A smart servo** (`kode:smart-servo`, Feetech STS3215-C001). Several share one GPIO,
  each with its number; they answer the app over the serial bus with where they are,
  their speed and their current, and push, sag and stall as their data sheet says.
- **Why an app crashed**, in the window and to an AI, and no longer only that it
  did: it used memory that is not there, a check of its own failed, it ran out of
  stack... With the app compiled on this computer, the line too, and a press on it
  opens the code there. `look`, a test and a review say the same (`crash`).
- **A test finds memory that is never given back**: `{"memory": "mark"}`, what the
  app does, and `{"memory": "left"}`. It names the function that asked for it.
- **A test measures the processor**: `"measure": true` says how much of each core each
  task takes, and the busiest functions.
- **The expansion header, whole.** Serial parts on any of the P4's five UARTs; its touch
  pads (`{"fingers": ["IO8"]}`); the Camera, Robotics and Maker modules plugged in
  the other way round (`{"turned": true}`); and its 3.3 V, that the ESP32-C5 turns off,
  and what lives off them with them.
- **The magnetic connector**: it charges, gives 5 V, and has a dock's computer, a
  keyboard, a drive... (`{"magnet": {"plug": "computer"}}`), or parts on its two pads
  (`GPIO26`, `GPIO27`). What is in the USB-C now reaches an app that is the USB host only
  once it has moved it there, as on the board.
- **An app can be the USB host.** A keyboard, a mouse, a USB drive or a serial
  port goes into the Kode Dot's USB-C, from a test (`{"usb_c": {"plug":
  "keyboard", "own_power": true}}`) or `/ws`. As on the board, the USB-C gives
  no 5 V: what has no supply of its own stays off.
- **The open app goes into your own Kode Dot**, over Wi-Fi: "My Kode Dot", at the
  top right, says which Kodes your Kode account has and which are online, and
  sends it to the one you choose. An app that Kode's cloud did not compile is
  kept first in your account as a private draft, as the Kode downloads it from there.
- **In American English or in Spanish**, as the person chooses in the 3D window's
  Advanced, and in English until then whatever the computer is in. The Mac app's
  menus and questions follow. Another language is one file in
  `ui/languages/` ([how](docs/TRANSLATING.md)).
- **The Kode Dot, its Robotics and Maker modules and the two sensors in the
  CAD**: an AI measures them and puts them in a design, as it does the servo.
- **WiFi with nothing to install**: the firmware of the Kode Dot's ESP32-C5
  comes built with kode-emu (`radio/`), and no longer needs ESP-IDF. The Mac app
  has WiFi too. `--no-phone` runs without the Bluetooth phone, which needs Python.
- **The project's code in the window**: "Code" in the bar shows its folder's tree
  and the file that is pressed. It is only seen, not changed.
- **The 3D bench, the Code tab and the Apps tab.** The window shows the Kode
  Dot on a bench in 3D, with what is plugged into J3 and its wires (2D is one
  click away); a project's files can be edited and run from the Code tab, and
  the apps of apps.kode.diy installed from the Apps tab.
- **Kode's Camera and Robotics modules on J3** (`parts/ov5640`,
  `parts/at8833`): the camera is shown your webcam, and the wheels and the
  servo of the Robotics module turn on the bench, on Kode's own DC motors and
  micro servo.
- **The Kode Dot in a browser tab** (`web-tab/`, `crates/kodedot-web`): the
  same page with nothing behind it, on esp-emu's WebAssembly build, with the
  C5 (Wi-Fi, the infrared) beside it. `web-tab/assemble.sh` lays it out as
  static files.
- **An installer for the Mac app**, a disk image that opens with a double click.
  Opened from there, the app offers to go to Applications.
- **SolidCraft 0.79.0 and Kelvin 0.3.4.** The same pieces and the same boards;
  the pieces' files for the physics have up to half the triangles, and Kode's
  own parts, saved with the new one, are half as big.
- **The Mac app can update itself**: a newer one is downloaded by itself and put
  in place as the app closes, or with "Restart and update". Only the parts that
  changed come, some 10 MB and not 200 when no engine did; only what Kode's key signed is
  taken; and one that does not open gives its place back to the one before.
- **"Uninstall Kode Emu…"** in the Mac app's menu, and `kode-emu uninstall`:
  nothing of it is left on the Mac but the person's projects.
- **An AI makes something and checks that it works** (`kode-emu mcp`): any
  program that speaks the Model Context Protocol opens a project, looks at the
  3D table and plays a test on it, step by step in the window. `kode-emu
  guide`, `look` and `test` do the same from a terminal.
- **The pieces are drawn in kode-emu** (`design` for an AI, `kode-emu design`
  from a terminal): it carries SolidCraft's engine, with no window and nothing
  to install. A project's `hardware/design/<name>.sc` is the original. What is
  seen, what each piece touches with, its weight and its joints are taken from
  it as the project opens, when it has changed.
- **The project's circuit board is seen in the window**: "Board", in the bar while
  the project has one. It is seen as it is once made, as
  in Kode's pictures: its copper in relief under the paint, gold on what is bare
  and tin where parts are soldered, and what each chip is written on it; it turns over or goes
  without its parts; as its copper, by layers, where a track that is pressed
  lights all that it joins; and as its schematic, where a part that is pressed says
  what it is. It says how many errors its checks find, and follows
  its files as an AI or KiCad changes them.
- **Circuit boards are made in kode-emu** (`pcb` for an AI, `kode-emu pcb` from
  a terminal): it carries Kelvin, which draws the schematic, places the parts,
  routes the tracks, checks them and makes the factory's files, with nothing to
  install and without going on the network. The board is KiCad's own files, in
  `hardware/pcb/`.
- **Connect your AI agent**, a button in the window: it finds the AIs on this computer
  (Claude, Claude Code, ChatGPT and Codex, Google Antigravity, Cursor, VS Code)
  and puts kode-emu in the settings of the one you press, with a copy of them
  as they were beside them. The window says which AI is connected and what it
  is doing.
- **Tests of what moves**: a scenario's steps move things by hand and expect
  where a thing ends up, what a servo does and how hard it works.
  `kode-emu review` takes a Kode project's folder, and needs no `--kodeos`.
- **The project's wires on the 3D table**, laid by themselves from its
  `circuit.json`: a part's go side by side, round the pieces and each other, and
  follow what moves. When there is no way or no room for them, the window says so.
  They bend like a cable, open out little by little and end in the black housings
  of real jumper wires, with their window and their pin. The table shows with its
  wires in place, and the ways found are kept for the next time.
- **A log of what happens** (`kode-emu log`, the tool `log`, `GET /api/log`):
  what touches what and how fast, how near things came, what starts and stops,
  where all is ten times a second, the console, a test's steps, and the pictures
  that came late. One file a run, kept on this computer.
- **What happens on the 3D table is heard**: each motor and servo as fast as it
  turns, what hits what as hard as it does, the Kode Dot's buttons and its
  vibration. All of it is worked out as it goes (`ui/foley.js`), with no
  recordings. The Sound button turns it off, with the Kode Dot's speaker, and
  it stays as it was left.
- A test's step `put` places a loose thing of the table, and `expect` takes
  `between`, how near two things are and came.
- **docs/ARCHITECTURE.md**: how the pieces fit, on your computer and in a tab.

- **An app's views and data in Kode, for whoever wants it** (the account's menu,
  Compile and cloud): the view opens on the person's phone and with their real
  Kode Dot. Nothing goes up until "Publish" is pressed, under the view; then the
  Kode Dot here and the window share that room. They stay on this computer
  until the person says otherwise.
- "Upload to Kode" on each project of "My projects" is made, and off for now.
- "My plan and usage" has a window here, for when Kode's cloud lets Kode Emu read
  it. Until then it opens the web, as before.

### Changed

- **Less memory, for the same.** The Bluetooth phone runs only while it is used; the
  firmwares are read where they are, with no copies of them; the Kode Dot's flash is
  given to esp-emu without the part that is erased, which it would hold twice; and what
  opening a project leaves behind goes back to the system.
- **"My projects" is wider than tall**: its title stays put, those on this computer
  and those only in the account are apart, and all of a project is what is pressed.
  What scrolls in the window has a thin bar of its own. It opens at its size, with what
  was known the last time, and nothing jumps when the account answers.
- **The microSD is a 32 GB card**, the size people buy, laid out as one comes
  from its shop, and it still takes only the room of what is in it. Whoever had the 1 GB one
  finds its files in the new one, and the old one kept beside it as `card-1gb.img`.
  Making a card needs neither mtools nor `diskutil`.
- **The microSD answers over SPI too**, besides SDMMC with four lines or one, for
  the apps that bring a driver of their own. All three find the same files.
- **The Kode Dot's LED is its driver's data sheet**, and not only what kode-sdk
  uses of it: any library, or code that writes its registers, gets the
  currents, the flashes and the fades that the KTD2026 makes by itself. A test
  can ask for the current of each colour (`{"expect": {"dot": "led", "most_mA":
  {"below": 10}}}`), a review's verdict has it, and so have `look` and
  `kode-emu log --is led`. The LED also stays as it is when the Kode Dot
  restarts, since its driver has no reset line.
- **The battery charges and empties, and its two chips are their data sheets**: the
  charger (BQ25896) and the gauge (CW2217) do what theirs say for any library or
  code of one's own, and not only what kode-sdk uses. The cell goes up and down with
  the emulated time, too much from J3's 5 V turns them off, and an app that
  goes over the battery's limits is told. A test can set it
  (`{"battery": {"percent": 10, "usb": false}}`) and ask for it
  (`{"expect": {"dot": "battery", "charging": true}}`). The gauge's own percentage now says
  nothing until a profile is loaded, as on the Kode Dot: work it out of the
  voltage, as kodeOS does.
- **The Kode Dot's vibration is its driver's data sheet too**, with the motor
  behind it: the AW86233 plays samples, the waves of its memory and its own
  wave that follows the motor, and brakes it, for any library. The motor takes
  its time to start and to stop, and hardly moves away from 235 Hz. Its
  voltage, current and vibration are in `look`, in a review's verdict and for
  tests (`{"expect": {"dot": "haptic", "most_V": {"below": 1.9}}}`), and each
  buzz is in `kode-emu log --is haptic`.
- **So are the motion sensor and the compass**: the QMI8658A and the QMC5883P
  have every register and mode of theirs, and the motion sensor finds
  taps, steps, motion and stillness by itself, wakes the app through the expander,
  and keeps its samples in its FIFO. Their data comes when the real one's
  does: the gyroscope has none for 150 ms after it is turned on. A test can
  knock on the Kode Dot and walk with it (`{"knock": "back", "times": 2}`, `{"walk": 12}`). They read as a real Kode Dot's: they have
  their noise, they sit on the board as its do, the motion sensor feels the
  vibration motor, and the compass measures the board's own magnets, so an app
  must be calibrated here too. A test can turn the Kode Dot every way (`{"turn": 15}`)
  and point it somewhere (`{"tilt": [30, 0, 90]}`), turning as a hand would.
- **The screen, the touch and the buttons are their data sheets too** (CO5300,
  CST820 and TCA6408A). The screen has its own memory and window, so writing
  into it without video works, and one set up wrong looks as wrong as on the
  Kode Dot; its 16.7 million colours reach the window, the screenshots and the web; an app can read its registers and its memory; it dims from
  a brightness to another if it is asked to; it is dark until the expander's P7 gives it its supply, and GPIO7
  resets it, and the touch. The touch tells gestures, sleeps and answers after
  its reset as the real one. What an app asks that the real chip would not do is
  said in `look` and in a review. Back and Left held for a second restart the
  Kode Dot, whatever it runs.
  The bottom button rings when it is let go after a hold, as a real one
  measured with `tools/button_bench`. The touch does what one was
  seen to do with `tools/touch_bench`, two fingers included, and a test can
  slide them (`slide`) or hold one (`tap` with `hold_ms`).
- **The Kode Dot's sound is its codec's data sheet, its speaker and its
  microphone.** Any library, or code that writes the ES8311's registers, gets
  what they do: which slot plays, the gains and volumes with their ramps, the
  level controls, the filters, and what the microphone's data comes with. The
  speaker sounds as small as it is: a bass is not heard, and an A (440 Hz) is
  faint. With the amplifier off, which an app asks the C5 for, nothing is
  heard. Tests, a review's verdict and `look` have the level and the power of
  the speaker and the level of the microphone, `kode-emu log --is sound` too;
  and `wrong` says it when an app uses something of the codec that is not emulated.
  The codec, the amplifier and the microphone also have what the Kode Dot leaves
  unwired: a digital microphone, the second address, the codec as the I2S's master.
  The codec's equalizers work, an app that does not send the master clock or sends
  another format sounds as on the board, and the amplifier's start (172 ms), the
  speaker in its case and what the microphone hears of it are those of a real Kode Dot.
- **The infrared is its circuit**, and not a list of protocols: any signal goes in and
  out. What an app sends is seen with its carrier, and what is in front of the
  Kode Dot (a NEC key, one learned from a real remote, a Pronto code or something
  made up) goes through a receiver that works as the TSOP75338's data sheet
  says. The Kode Dot hears its own light too, so kodeOS's own test of it passes. In a test,
  `{"ir": {"signal": "...", "metres": 3}}` and `{"expect": {"dot": "ir", ...}}`.
- **The NFC reader is the whole ST25R3916B**, and not only what kode-sdk uses
  of it. It reads and writes eleven kinds of tag (NTAG213, 215 and 216,
  Ultralight, Mifare Classic, Type 4, FeliCa, ISO 15693 and Topaz), several at
  once, a phone can read the card that the Kode Dot is being, and another
  device can exchange data with it (`{"nfc": {"peer": {"text": "hello"}}}`).
  Its raw modes work too, for an app that makes the signal itself, and what it
  measures follows how the app drives the antenna. A NTAG can show its number
  and its counter in its text.
- **The 125 kHz RFID is its circuit**, so it is not a list of cards: any signal
  can be in front, such as an EM4100, a HID card, a pet's microchip or a
  recording. The app can write a blank card, and a reader can read the Kode
  Dot, as kode-sdk plays a card or any other way. A test can ask what a tag or
  a card says (`{"expect": {"dot": "rfid",
  "says": "0102030405"}}`).
- **The bar at the bottom has only the places**: the table, the board, the code and the
  library. The rest is where it belongs: the project's name, at the top left
  beside Kode's logo, opens another one or a recent one; your Kode Dot and the account are at the
  top right, with the AI agents, the sound and the language in the account's menu; and the table's
  own, which look at the Kode Dot or at everything, start again and open
  Advanced, are in a column at its side. Where a new button goes is in
  [docs/WINDOW.md](docs/WINDOW.md).
- **The table slides aside for Advanced**: it was seen stretched for a moment as it
  opened and closed.
- **The Mac app remembers whether it sounds**: it forgot it each time it was
  closed.
- **Runs on esp-emu 1.7.0.** With 1.6.0 the link to the C5 could hang when an
  app started right after it was installed, and the app had no WiFi.
- **An app that uses the network is on WiFi some 4 s after it starts**, also when
  it was opened before; it took 12.
- **The parts look as in Kode's pictures.** The table has the same light as
  them, clear glass only shines, and holes and what is between pins are dark.
- **The microSD card and what `--save-state` keeps are no longer in the
  caches**, which the system may empty: on a Mac they are in
  `~/Library/Application Support/Kode Emu`, and moved there the first time. The
  C5's console is with the logs.
- **"Back" does not leave the table** in the Mac app: it went to the page that
  waits for the Kode Dot, and stayed there.
- **A table on which nothing moves is drawn once a second**, and not sixty
  times: less battery and less memory. `GET /api/look` says how many pictures
  had something new, `drawn_per_second`.
- **The window takes much less memory**: the project's table and the library are
  drawn by the same graphics, and a picture that the graphics card has is not
  kept twice. The
  wires find their way in two thirds of the time, and with a tenth of the
  memory.

- **Wires no longer go through a hollow piece whose walls slope**, nor through
  one that stands apart from what carries the Kode Dot.
- **A Robotics that no scene places is drawn as what it is**, not as the Maker,
  and `look` says why a wire is not drawn.
- **A test's `expect_console` only hears the Kode Dot**, not the emulator's own
  lines, and `look` calls each part by its `id`.
- **What stands on something that turns stays where it is**, if its friction is
  enough: it crept outwards.
- **A scenario's `wait` and `timeout_s` are the Kode Dot's time**, not the
  computer's: the same test gives the same on a slow one.
- **A page over plain http from another machine says it has no sound**
  instead of failing on every key press: a browser gives it no worklets.

### Fixed

- **The battery empties as a real Kode Dot's does.** Its voltage against its charge is the
  one measured on a real one. kodeOS's percentage is worked out with another curve, so it
  is not quite the slider's: with 10 % left it says about 21, as on a real one.
- **An app's view no longer opens over the project that is being left.** It opens
  once its own project is on the table.
- **A Kode Dot no longer fails to start, once in a long while, as a project is opened.**
  Another program could take one of esp-emu's ports before esp-emu opened it. It is
  started again with others.
- **Moving or tilting the Kode Dot no longer puts its board through the wires.** They
  went round where it had been when they were laid. Now they go round it wherever it
  is, give more length if it is taken away, and are laid again where it is left if
  they do not lie well there.
- **The Kode Dot keeps its Wi-Fi and Bluetooth however many times it is restarted.**
  Restarted while the radio was sending it something, it could be left without them
  until Kode Emu was opened again.
- **A Kode Dot no longer crashes now and then as it starts** ("Cache error"): Kode Emu
  read the app's code while the app had its flash out of reach.
- **The console of a plain ESP-IDF app is read once.** Espressif's own examples, with
  ESP-IDF's default console, printed every letter twice.
- **The compass measures right after its self-test**: the first reading was still the
  self-test's.
- **Kode Emu goes a little faster**: it no longer stops the ESP32-P4 all the time to look
  for touch pads and pins of J3 that nobody uses.
- **An app that is mostly idle reads the screen's registers too**: its code was never
  found, and it got zeros.
- **The links to the web open in the app**, in the person's own browser: "My plan
  and usage", a project of the account, a part's data sheet. Nothing happened, as
  the app's window only goes to its own table.
- **A picture of the 3D table is right with its window covered**: it came out
  empty, as the system does not draw a covered window, and the Kode Dot's screen
  was left out of its place in one that loaded so.
- **`kode_pin_power_5v(true)` works on the battery**: the charger never said
  that it was making 5 V.
- **No WiFi for two minutes in about one boot in 200** (#47): kodeOS's own
  round of the networks it knows could start on top of kode-emu's join and
  drop it. kode-emu now joins again once that round is over.
- **Chrome's "unsupported command-line flag" bar over the window** is gone:
  the flag that gives the page the microphone and the webcam without asking
  brought it.
- **Stripes on the Kode Dot seen from close up on the bench**: the sun's
  shadow fell on the very faces it lit.
- **The desk seen through the Kode Dot** (round its buttons, through J3 and
  the USB-C port): the models of the Kode Dot, the F*CK and the Mesh are
  solid inside.
- **The edge of the Kode Dot's screen in pieces, and shreds in its microSD
  slot**: the glass of the model is whole, and the slot is closed in black.
- **A ragged black edge round the Kode Dot's buttons**: the walls of their
  holes in the model go all the way down.

## [0.5.0] - 2026-12-16

One build: the image a Kode Dot runs is the one the emulator runs. kemu,
the component kode-emu linked into a build for the emulator, is gone.

### Added

- **A J3 pin goes by its IO number**, as the case prints it and kode-sdk
  names it since its pins were renamed (`"IO21"` in a bench.json, the same
  as `"GPIO21"` or `"EXP8"`). The J3 demo uses them: with the newest
  kode-sdk, its positions 4 to 8 were refused.
- **`kode-emu install` takes a GitHub link.** `kode-emu install
  https://github.com/OWNER/REPO` (or `.../tree/BRANCH-OR-TAG`) clones the app
  into the cache, builds it and installs it in the running kodeOS; a second
  install fetches it again. Proposed by Rein033 ([#18](https://github.com/kodediy/kode-emu/issues/18)).
- **A kodediy component of another SDK keeps its own source.** With `--sdk`,
  only the `kodediy/` dependencies that come from kode-sdk are pointed at
  the local checkout; another SDK's stay where their manifest puts them.
- **The virtual parts in the repository.** `parts/espressif/` holds every
  `.wasm` kode-emu plugs into J3, from esp-emu's examples kit. Nothing
  is fetched for them any more.
- **The board and the USB computer as crates of their own.**
  `crates/kodedot-board` is the Kode Dot on esp-emu's bus (its chips, the
  panel, the NFC and 125 kHz readers, the codec, the page's frames) with no
  socket and no thread, and `crates/kodedot-usb` the computer on the USB
  cable, a machine stepped on a clock its carrier gives. kode-emu carries
  both, as before.

- **A project's app runs on the official kodeOS.** `kode-emu run <project>`
  boots the newest release of kodediy/KodeOS, its factory pack fetched once
  and checked against the release's `SHA256SUMS.txt`, and installs the app
  into it as on the board: kodeOS opens it, and a reset goes back to its
  launcher, the app in it. Run installs it again the same way.
- **A LED on J3, kode-emu's own part.** Espressif has no LED: kode-emu reads
  its pin, the level or the PWM's duty, and the page shows how bright it is.
- **The expansion header J3, with Espressif's own parts.** The window's
  **Expansion header (J3)** plugs esp-emu's virtual parts into J3's
  positions: a push button, a potentiometer, an NTC thermistor, an SHT31,
  an SSD1306 screen (drawn on the card), a TMP123, an MH-Z19B, a KY-040, an
  SG90 and a DHT22 sensor and a WS2812 strip. Each part's state shows on the
  card and its controls reach it. They are the `.wasm` modules of
  Espressif's examples kit for the esp-emu kode-emu runs, in `parts/`;
  esp-emu places them as it starts, so plugging one in or out restarts the
  Kode Dot. kode-sdk's `expansion_io` reads a button and a knob there.
- Taking the card out (or plugging a part in) right after another change
  could leave the Kode Dot off: the restart now waits for the old emulator.
- **A phone for the Bluetooth.** The C5's BLE controller is now Google
  Bumble's virtual one (esp-emu's `--ble-hci`), with a phone on the same
  link that the window's new **Phone (Bluetooth)** drives: it scans,
  connects, reads the GATT database, reads, writes and subscribes, and pairs
  with the code the Kode Dot shows on its screen, typed on the page. Paired,
  kodeOS's BLE console answers it. Bumble is installed from PyPI the first
  time, into kode-emu's tools folder; without it the C5 advertises and
  nothing connects, as before.
- The page's rows marked hidden are hidden (a row's flex display used to win).
- **An NFC tag held to the reader.** kode-emu is the Kode Dot's ST25R3916B
  on SPI, as far as ST's RFAL goes to read a tag, and the tag is an
  ISO 14443-3A Type 2 one (NTAG-like) with a 4- or 7-byte UID and, if
  wanted, an NDEF text. kode-sdk's `nfc_read` reads its UID and its text.
  The window has an **NFC tag** card to hold one. Other tag types, writing
  and card emulation are not modelled.
- The cosim crate is an SPI device (`Claim::Spi`, answered with
  `spi_reply`), with a chip select the firmware drives as a plain GPIO.
- **A 125 kHz card held to the antenna.** kode-emu hears the front end's
  carrier (its PWM on GPIO47) and, with a card held to it, plays an EM4100
  tag's envelope into GPIO54's ADC, in Manchester at RF/64, which kode-sdk's
  decoder reads: kode-sdk's `rfid_read` reads the ID. The window has a
  **125 kHz card** to hold one, by its ID. Writing and emulating are not
  modelled.
- The cosim crate claims a pin's PWM (`Claim::Gpio`'s `pwm`, read back as
  `PwmState`) and an ADC pad (`Claim::Analog`), and sets its voltage
  (`analog_drive`) or plays a wave into it (`analog_wave`).
- **The infrared, on the C5.** kode-emu reads the C5's emitters (IO24) over
  its `--cosim-tcp` and decodes what an app sends as NEC, on the console
  (`[kode-emu] IR out: ...`) and in the window's new **Infrared** card. The
  card also plays a remote's NEC frame into the C5's receiver (IO23), which
  an app that listens hears: kode-sdk's `ir_remote` learns a key and sends
  it back.
- The cosim crate reads a pin's edges in runs (`GpioEdges`, a
  `Claim::Gpio`'s `edge` pins) and plays a waveform into a pin
  (`pulse_drive`).
- **The console goes through kodeOS's USB serial port** when the computer is
  plugged in on the page. kode-emu's computer opens kodeOS's dock console (a
  CDC-ACM port) as a terminal does, and the console's input - the terminal's,
  the page's, the serial port's for kcli.py - goes through it, with USB's
  flow control: nothing lost, and some three times as fast as the
  USB-Serial/JTAG (a 40 KB `file_put` in 0.9 s). Without that port (the
  cable out, or an app that is a keyboard or a disk) it is the
  USB-Serial/JTAG, as before.

### Changed

- **esp-emu 1.6.0.** Espressif's parts in `parts/espressif/` come from its
  examples kit. Nothing changes in how kode-emu is used.

- **esp-emu 1.4.0** (was 1.3.0). A part goes into J3 and out of it while
  the Kode Dot runs, and so does the microSD, as on the board: the Kode Dot
  no longer restarts for them ([esp-emulator#89](https://github.com/espressif/esp-emulator/issues/89),
  [#87](https://github.com/espressif/esp-emulator/issues/87)). Only a LED on
  J3, which kode-emu reads off its pin itself, still restarts it. Console
  input goes to esp-emu whole: it waits for the USB-Serial/JTAG's FIFO as a
  computer's USB does ([#86](https://github.com/espressif/esp-emulator/issues/86)),
  so kode-emu no longer cuts it into 64-byte pieces and paces them.

- **The C5 runs kode_slave_c5 v0.1.4** (was v0.1.2), the oldest kodeOS
  works with now. Its image carries its release, so kodeOS's `info` says
  `c5="0.1.4" c5_fit=yes` instead of `-`. It needs ESP-IDF v6.1 itself
  ([kode_slave_c5#4](https://github.com/kodediy/kode_slave_c5/issues/4)).
  It is built once, the first time, beside the old one.
- **`kode-emu build` builds as for the board, always.** Nothing is linked
  in for the emulator, so what it makes is what you flash on a Kode Dot.
  `--board` is accepted and does nothing, so older scripts run.
- **The console is the firmware's USB-Serial/JTAG**, through esp-emu's stdin
  and stdout, as the USB-C port's serial port is on the board. esp-emu drops
  what does not fit in its 64-byte receive FIFO (esp-emulator#86), so
  kode-emu hands the console's input on 64 bytes at a time, 2 ms of
  the Kode Dot's own time apart (some 14 KB a second).
- **kode-emu joins its network for a blank C5 only between transfers.** Its
  `wifi_join` waits for a `file_put` under way on the console to end, instead
  of landing in its raw bytes.
- **`kode-emu install` goes through the mailbox**, as an Arduino upload does:
  the app into app_pending, a reset, and kodeOS adopts it as it boots. The
  page's install and `kode-emu review` do the same. `--mailbox` is accepted
  and does nothing.
- **The clock is set from the network**, as on a board. With no network
  (`--no-internet`, a review's) it stays unset and kodeOS asks for the time.
- `kode-emu review` takes an app built for the board, since every app is.
- **`kode-emu review` leaves the app with a reset**, as a person does on the
  board, instead of holding the bottom button: the check is `home_by_reset`,
  and the scenario's `home_hold` is `home_reset`.

### Removed

- kemu (`firmware/`): its console over UART1, its RTC time, its frames
  (HELLO, FB_PACKED, CONSOLE_IN, TIME) and its C tests. esp-emu no longer
  bridges UART1 for kode-emu, so an app has both expansion UARTs.

### Fixed

- **The Bluetooth phone says the MTU it got.** It asks for 517, as a phone
  does; the console now says what the Kode Dot gave, or that it stayed at 23,
  where a notify longer than 20 bytes is dropped ([#39](https://github.com/kodediy/kode-emu/issues/39)).

- **ESP-IDF v6.1.1 and later is found.** Espressif's installer names each
  release's script by its full version (`activate_idf_v6.1.1.sh`); kode-emu
  looked only for `activate_idf_v6.1.sh`, so a build said there was no ESP-IDF.
  v6.1 itself still comes first when both are there: the C5's firmware needs
  it ([kode_slave_c5#4](https://github.com/kodediy/kode_slave_c5/issues/4)).
- **A build made with another ESP-IDF is made again.** idf.py refuses to go
  on with a build its python did not configure; kode-emu now starts it from
  nothing instead of failing, as after moving from v6.1.1 to v6.1.
- **The simulator's network is joined after kodeOS's own search.** With
  WiFi up from the start, kodeOS looks for a network it knows as the C5 says
  its vault is empty, and refused the join as busy; kode-emu now waits for
  that search to end. With WiFi off it still joins at once.
- **A build runs with Espressif's installer 0.10.** Its environment gives
  `idf.py` as an alias, which kode-emu's shell does not expand; kode-emu now
  runs ESP-IDF's `tools/idf.py` itself then.

## [0.4.0] - 2026-11-28

kode-sim is now **kode-emu**: it runs the Kode Dot's own firmware,
instruction by instruction, so it is an emulator. It moves to esp-emu 1.3.0,
which ends the boot's stall and puts the USB-C port in esp-emu: a binary
built for the board has USB now, and kemu holds only the console and the
clock.

### Added

- **The USB-C port is esp-emu's, in every binary.** esp-emu 1.3.0 models the
  P4's USB-OTG and has a USB host over co-simulation (esp-emulator#51).
  - The firmware's own TinyUSB now runs on it unchanged, so a binary built for
    the board or an app from the store has USB too. SD Reader is mounted as a
    disk; BadUSB enumerates as a keyboard.
  - kode-emu stays the computer on the cable. Its host (disks, keyboards,
    mice) now runs its transfers through esp-emu (`--usb-host cosim`,
    `usblink.rs`) instead of kemu's device controller, which is gone with
    its C test.
  - kodeOS's own dock console, a CDC-ACM device that kemu used to refuse, is
    enumerated.
  - kemu holds only the console and the clock now.
- **Keyboards and mice are read from their HID report descriptors** (#21,
  by Subzero710): Report IDs, composite devices, keyboard and mouse on one
  interface, the pointer's moves, buttons and wheel. A device that sends an
  odd field keeps the rest of its report.

### Changed

- **The new name is everywhere.** The command is `kode-emu`, the repository
  kodediy/kode-emu (GitHub sends the old address on), the cache
  `~/Library/Caches/kode-emu` (`~/.cache/kode-emu` on Linux), the
  environment `KODE_EMU_*` (`KODE_EMU_CACHE`, `KODE_EMU_ESP_EMU`...), and
  the network the Kode Dot joins `kode-emu`. Coming from kode-sim:
  - the first run moves the old cache over: esp-emu, the C5's firmware and
    the card are not fetched or made again. A project is built once more,
    from scratch, since its build folder was configured where the cache was;
  - `cargo build --release` makes `target/release/kode-emu`: link it as
    the README says, and remove `~/.local/bin/kode-sim`.

- **esp-emu 1.3.0** (was 1.2.0). kodeOS boots with no stall while its P4
  talks to the C5 (esp-emulator#70, 0.3.1's known issue): no second of the
  boot under 0.93× real time on an Apple M5 Pro, where 1.2.0 had nine under
  0.3×. Its faster interpreter runs kodeOS's face, Kody playing, at 1.00×
  with about two thirds of a core, where 1.2.0 needed all of it.

### Fixed

- **The tests' fake esp-emu opens its control and chips sockets before it
  announces UART1, and kode-emu reserves its three ports together** (#19,
  by Subzero710): a flaky start-up on Linux.
- **The radio test app mounts its card.** Since kode-sdk's #313 an app's
  microSD is mounted when it is first used, not when the C5's link comes
  up: the test app mounts it, and the test checks that the card mounts with
  the link up, the two on one SDMMC controller.

### Known issue

- **Console input that arrives while kodeOS brings its C5 link up is
  damaged** (#22): an install or a `file_put` in the first seconds after
  the boot fails with "CRC mismatch". kemu delivers every byte intact: the
  bytes go wrong in kode-sdk's console, at its switch from line mode to raw
  mode while other parts log a lot, so a board may do the same. It is not
  new in esp-emu 1.3.0, but `kode-emu review` installs sooner on it and
  meets it: its emulator test is marked as a known failure until #22 is
  fixed.

## [0.3.1] - 2026-11-22

The window is in English and says how fast the Kode Dot runs, and kode-sim
moves to esp-emu 1.2.0, which ends 0.3.0's known issue.

### Added

- **Settings says how fast the Kode Dot runs.** "Speed: 0.92× real time" is
  the emulated clock against your computer's, read every two seconds: 1.00
  is a board's own pace, less is an emulator that cannot keep up. The same
  reading is in `api/stats`, as `sim_ms`.

### Changed

- **The window is in English.** Every label, tooltip, state and message of
  the page was in Spanish. "Ajustes" is "Settings", "Micrófono del Mac" is
  "Computer's microphone", "SD insertada" is "SD card in", "Movimiento" is
  "Motion", "Ordenador (USB)" is "Computer (USB)"; the guide and the README
  use the new names, and the README's pictures show them.

- **esp-emu 1.2.0** (was 1.1.0), installed by kode-sim on its first run as
  before. The emulator suite passes on it unchanged.
- **The simulator's network names its subnet,** `192.168.4.0/24`, the one
  it has always had: esp-emu 1.2.0 says its default will move to
  `10.0.2.0/24`.

### Fixed

- **An app adopted from the mailbox keeps the screen.** esp-emu 1.2.0 no
  longer fails the DSI frame buffer's DMA during a flash write
  (esp-emulator#64), so `kode-sim install --mailbox` and the page's mailbox
  upload work with the screen on. 0.3.0's known issue is gone.
- **A kode-sdk that moved on no longer leaves an old configuration behind.**
  kode-sdk 0.1.5 keeps the board's Kconfig in kbsp's `sdkconfig.board`. A
  sdkconfig made before a project's kode-sdk changed was kept, with the old
  values, and kodeOS 0.1.5 stopped at a static assertion in `kdrv_ble.c`
  ("every bond's subscriptions must fit NimBLE's store"). The configuration
  is made again when that file changes, in the kode-sdk the build was
  pointed at or the project's own, or when the project pins another kode-sdk.

### Known issue

- **kodeOS stands still for a few seconds as it boots.** While the P4 talks
  to the C5 (its bring-up, BLE, joining the WiFi), the P4's emulated clock
  nearly stops with both esp-emu idle: about five seconds on an Apple
  M-series Mac. `--no-wifi` has none of it. Reported to Espressif as
  esp-emulator#70.

## [0.3.0] - 2026-11-16

kode-sim moves to esp-emu 1.1.0, which models the Kode Dot's screen, its
microSD and its ESP32-C5. The three leave kemu, and a binary built for the
board runs unchanged: kodeOS's own release boots with its screen, its card,
and its C5's WiFi and BLE.

### Changed

- **The screen is esp-emu's MIPI-DSI.** The firmware's own `esp_lcd` DSI
  bus, DBI channel and DPI panel run; kode-sim is the panel on the link
  (`--cosim-tcp`, virtual channel 0), takes the rows of each frame that
  changed, and lights, dims and sleeps it from the DCS commands. kemu's
  panel (`kemu_panel.c`) is gone.
- **The microSD is esp-emu's SDMMC** (`--sd`, slot 0). The firmware's own
  SDMMC host driver mounts the card image. esp-emu takes no card in or out
  while it runs, so the page's "SD insertada" restarts the Kode Dot with the
  slot changed. kemu's card (`kemu_sd.c`, `models/sdcard.c`) is gone.
- **The ESP32-C5 is real.** kode-sim builds Kode's C5 firmware,
  [kode_slave_c5](https://github.com/kodediy/kode_slave_c5) v0.1.2, once,
  and runs it in a second esp-emu bridged to the P4's SDIO link
  (`--hosted`). The radio is back in a build for the simulator: AO_Radio,
  esp-hosted, the vault, scans, joins and BLE all run as on the board. The
  Kode Dot sees one network, `kode-sim`, open, with the Mac's connection
  behind it; `--forward` and `--no-internet` act on it. `--no-wifi` runs no
  C5. kemu's radio and Ethernet (`kemu_radio.c`, `kemu_net.c`) are gone, and
  so is the RADIO frame.
- **The I2S word clock is left on its pad.** esp-emu 1.1.0 sends its edges
  only to a consumer that watches GPIO 37, so `kemu_i2s.c` is gone.
- **A board image's console works.** Without kemu, what the terminal, the
  page and the serial port type goes to esp-emu's stdin, the firmware's
  USB-Serial/JTAG; esp-emu follows only that console (`--console usb-jtag`),
  not the CDC console a board image also opens on its USB-OTG port.

- **The simulator joins its network for you, once.** The C5's vault starts
  blank, as a new board's does: when the radio says its C5 knows no
  network, kode-sim types `wifi_join ssid="kode-sim"` at the console, so an
  app that asks for WiFi gets an address as before (one built without the
  console does not, unless its C5 kept the network: `--save-state`).
- **Breaking: an app built for the simulator with the radio off has no
  radio.** kemu used to answer `radio_state_request()`, `wifi_start_request()`
  and the rest in an app built with `CONFIG_KODEOS_RADIO=n`; those calls now
  need the radio on, as on the board (kode-sdk's `examples/network` says how).
- **The page's "SD insertada" restarts the Kode Dot**, as esp-emu changes no
  slot while it runs: without `--save-state`, apps installed since it booted
  go with it.

### Known issue

- **An app adopted from the mailbox loses the screen.** After kodeOS
  adopts an app from app_pending (`kode-sim install --mailbox`, the page's
  mailbox upload), esp-emu 1.1.0's DMA refuses the DSI frame buffer in PSRAM
  ("DW_GDMA ch0: DsiTx block of 411640 bytes at 0x48...  is not in memory",
  then "MIPI-DSI: frame underrun"), and kodeOS restarts its glass in a loop.
  A plain reset and an install through the console are not affected. It is
  to be reported to Espressif.

### Added

- `kode-sim run --firmware` boots a KodeOS release: its factory pack,
  merged into one image (the guide's "Board images").
- `$KODE_SIM_C5`: another C5 image to run (`merged-binary.bin` and
  `kode_c5.elf`). `--save-state` keeps the C5's flash, and so the networks
  it joined.

### Fixed

- **A configuration change solves the dependencies again.** A component's
  rules may ask a Kconfig option (kode-sdk's kdrv pulls `esp_cam_sensor` only
  with `CONFIG_KODE_TEST_DOT`): when the sdkconfig is made again, the build
  now drops the solved `dependencies.lock` and configures CMake again, rather
  than failing on a header the old solution never fetched.

- **The USB host takes nothing from a Kode Dot that restarted until its new
  boot raises its pull-up.** A sector of a read under way when the firmware
  restarted could reach the computer after the restart, and the new boot's
  enumeration took it for its own data: "a bad command status wrapper". It
  showed on a slower machine (GitHub's Linux runner).

## [0.2.0] - 2026-11-13

kode-sim is open source (GPL-3.0-or-later), and a window of its own. On
esp-emu 1.0.0, Espressif's first stable release, the sound leaves kemu: the
firmware's own I2S driver runs on esp-emu's I2S, and kode-sim is the
ES8311's end of the data pads.

### Added

- **A window of its own.** `kode-sim run` opens the Kode Dot in Chrome or
  Edge in app mode, with a profile in the cache: no tabs or address bar, the
  sound and the microphone without a click or a prompt, and closing the
  window stops the simulator. `$KODE_SIM_BROWSER` names another browser;
  without one, the page opens as a tab, as before.
- **The window shows only the Kode Dot.** "Ajustes" slides out the
  controls and the console. The sound starts as the page connects, where
  the browser allows it, and the Mac's microphone is on unless it was
  turned off, which the page remembers.
- **Open source:** the GPL-3.0 licence, `NOTICE.md`, issue forms (a bug, a
  feature, and "I want to work on this", so that work on a simulator happens
  once, here), a pull request template, and Dependabot. The README says
  what works, what waits for Espressif and what is planned; the details are
  in `docs/GUIDE.md`.
- `kode-sim --version`.

- The USB-OTG port. A TinyUSB app (SD Reader, BadUSB...) runs unchanged over a
  device controller kemu models (`dcd_*`), with a simulated computer on the
  cable that enumerates it, mounts a mass-storage device's FAT volume (list,
  copy in, read back, eject, pull the cable) and types a keyboard's reports as
  text, on a Spanish or a US layout. On the page: "Ordenador (USB)".
- The IMU (QMI8658A) and the magnetometer (QMC5883P) as chips, posed from the
  page: pitch, roll, heading, a magnet and a shake, sent as a `MOTION` frame
  (0x8D). A compass, a level and a metal detector run on them.
- `?embed=1`: the page inside another page (an iframe) - the device takes the
  room the frame gives it, the side panel is one row (Más / Reset / Encender,
  with the rest behind Más), and the page tells its parent it is in use
  (`postMessage({kodeSim: "activity"})`, at most every 10 s) so a host can
  stop a simulator nobody touches.

### Fixed

- **A kode-sdk updated in place no longer breaks the next build.** The copy
  kode-sim builds in kept the dependencies.lock solved against the old
  kode-sdk, which could point at a component that is gone (kode-sdk 0.1.1
  dropped `rfal`): every build then failed in CMake. The lock is solved
  again whenever the kode-sdk's components change.
- **The tests run against the newest kode-sdk and the official KodeOS**
  (kodediy/KodeOS, its default branch), brought up to date at every
  session; they were left on a first clone of kode-sdk and on kode-dot-os,
  which stopped in October.
- **`kode-sim install` speaks KodeOS's console:** `install src="terminal"
  dst=app run=on` with the image's project name, so an older copy of the
  app gives its place first (kode-dot-os's `app_install` is gone).
- **`review` and the tests know a boot by kode-sdk's or esp-emu's line**
  too: KodeOS keeps ESP-IDF's "Project name:" quiet.
- **KodeOS's factory test (`CONFIG_KODE_TEST_DOT`) is off in the
  simulator,** as the radio it needs is.

### Changed

- **The I2S's word clock stays off its pad in the simulator.** esp-emu 1.0.0
  drives WS on GPIO 37 and sends kode-sim every edge over `--cosim-tcp`,
  some 96,000 messages a second of emulated time while anything plays,
  which kode-sim only dropped. kemu (`kemu_i2s.c`) configures the channels
  as asked but with WS unrouted; the sound and the microphone are unchanged
  and the GPIO 37 messages are gone (esp-emulator#52).
- **esp-emu 1.0.0** (was 1.0.0-rc2), installed by kode-sim on its first run
  as before. The emulator suite passes on it unchanged.
- **The sound is esp-emu's I2S.** `kemu_audio` is gone: kdrv_es8311's I2S
  channels and esp_codec_dev's data interface run as on the board. kode-sim
  claims the codec's data pads (DSDIN 38, ASDOUT 33) over `--cosim-tcp`: the
  speaker reaches the page mono at the DAC's volume, as before, and silence
  is no longer sent; the microphone is fed 5 ms ahead of emulated time with
  the Mac's microphone, the speaker through the case (-20 dB, 11 ms late)
  and the ADC's floor. kodeOS's audio self-test passes on it.
- **The Mac's microphone is a switch on the page,** "Micrófono del Mac",
  for every page at once. The firmware opens its receiver with every sound,
  so it can no longer say when it records; off, the Kode Dot hears its own
  speaker and its floor, which is what kodeOS's audio self-test needs. A
  reset leaves the switch as it was; the board going off turns it off.

## [0.1.0] - 2026-11-07

The first release: the base to build on. A Kode Dot on the Mac, in Rust, on
Espressif's esp-emu 1.0.0-rc2 and its virtual parts. What esp-emu cannot do
yet - the display, sound, the microSD and the C5 - kemu does inside the
firmware; [docs/ROADMAP.md](docs/ROADMAP.md) says what each next release
waits for.

### The simulator

- `kode-sim run`: builds kodeOS or a kode-sdk app for the simulator, boots
  it in esp-emu and opens the Kode Dot in the browser. On the page: the
  410×502 glass with touch, the six buttons, the RGB LED, the haptic, the
  speaker and the microphone through the Mac, the battery slider and the USB
  switch, the microSD slot, the console, and Reset and power.
- The board's chips are answered in-process over esp-emu's `--cosim-tcp`,
  as the kode-sdk drivers expect them: TCA6408A (five buttons, the touch
  and IMU IRQs, the panel's power), CST820, KTD2026, AW86233, BQ25896 and
  CW2217 (one battery), ES8311. TOP is GPIO35.
- The console is the terminal, the page and a serial port, so kode-dot-os's
  `kcli.py` works on it as on the board.
- A network for apps that ask for WiFi (the radio's signals over the P4's
  emulated Ethernet), `--forward` for inbound ports, `--no-wifi`,
  `--no-internet`.
- The microSD is a card image on the Mac, kept across runs (`--sd`,
  `--no-sd`, "SD insertada" on the page).
- The P4's RTC is set from the Mac's at every boot.
- `--exit-on-crash` for scripts and CI, `--save-state` to keep the flash,
  `--port` (0 lets the Mac pick).

### Apps

- `kode-sim build` (`--json`, `--board`, `--sdk`): builds in a copy in the
  cache and never touches the project.
- `kode-sim install`: into the running kodeOS over its console, as kcli.py
  does, or `--mailbox` into app_pending and a reset, as an Arduino upload
  does.
- `kode-sim review`: an app put through a scenario in a Kode Dot of its own,
  headless, with a verdict, the console log and screenshots (for
  apps.kode.diy).

### Fixed before the release, from a full review

- **Boots:** a boot after a reset that cut a frame short is always seen.
  The decoder starts again on a reset, and on a whole HELLO inside a cut
  frame.
- **Shutdown:** stopping kode-sim leaves no esp-emu running, also while a
  page is still booting one, or while a review runs (SIGTERM, SIGINT,
  SIGHUP). `review` then exits 128 + the signal and removes its temporary
  files.
- **Installs:**
  - only one runs at a time, even after the page that asked for it leaves;
  - a mailbox upload resets the chip only after its write was taken;
  - `--mailbox` spares kodeOS's intent sector (at most 0x5FF000 bytes);
  - an app too big for the factory slot is refused at build time, with
    both sizes.
- **The card and the saved flash:** a card image, and a project's
  `--save-state` flash, are in one simulator at a time. A write the image
  refuses is reported on the console.
- **The SD protocol:** every read carries a tag, so a late answer to a read
  kemu gave up on is never taken as the next read's data.
- **The console's serial port:** writes whole lines or drops them and
  counts them (`api/stats`).
- **A closed terminal:** no longer panics kode-sim.
- **The page:**
  - a stuck page is bounded in memory and reconnects to the whole picture;
  - a page that joins late gets the microphone's state and the cleared
    screen;
  - a reconnect never throws;
  - a tap and then a hold is one press, on a button and on the glass;
  - a microphone that arrives after a MIC_STOP is stopped, and one audio
    unlock at a time, so the microphone always finds its worklet;
  - the console draws once per animation frame.
- **Uploads:** the page's upload checks its Origin before reading the body.
- **kemu, in the firmware:**
  - TOP stays a button with WiFi up: the emulated EMAC's TXD0/TXD1 moved
    from GPIO34/35 to 41/42;
  - a frame from the Mac is handed on as soon as its last byte is in, not
    20 ms later: installing a 1.5 MB app takes 2.5 s instead of 15.6 s;
  - a flip compares only the rows kdrv_display hands over (502 → 193 rows
    on average, about half the cycles per frame);
  - the panel says vsync at every refresh, so the way home from an app
    keeps the glass lit;
  - the speaker crosses the wire mono, half the bytes.
- **Builds:**
  - an unchanged project builds again without configuring again or solving
    its dependencies again;
  - two builds of one project take turns instead of building over each
    other;
  - nested `build/` folders are source;
  - a missing ESP-IDF says what was looked for and how to install it.
- **`review`:**
  - Python's patterns work (lookarounds, backreferences, a stray `{`);
  - holds and taps are timed on the emulated clock, across a chip reset
    too;
  - times out of range and screenshot names outside the out folder are
    refused with exit 2, not a panic.
- **Tests:**
  - a test whose page closed fails instead of passing vacuously;
  - a simulator that never comes up is stopped;
  - the tests use the esp-emu the binary pins.

### Known limitations

- The display, sound, the microSD and the C5 are kemu's, not esp-emu's, so
  a binary built for the board boots with working chips but no screen.
  `kode-sim build` links kemu in.
- WiFi is the P4's Ethernet behind the radio's first four requests. Scans,
  joins, the vault, BLE and IR are not there.
- The IMU, magnetometer, NFC, 125 kHz RFID and USB-OTG are absent.
- kemu's link to the Mac is UART1, which esp-emu bridges, so an app's
  second expansion UART fails in the simulator only.
- Made for the Mac (Apple silicon); the host suites also run on Linux.

[0.1.0]: https://github.com/kodediy/kode-sim/releases/tag/v0.1.0
