# The kode-emu guide

Everything the [README](../README.md) leaves out: how the emulator is put together, every command, and each part of the Kode Dot it models.

## How it works

```
 ┌──────────────── esp-emu (ESP32-P4) ──────────────┐            ┌────────── kode-emu (Rust) ─────────┐
 │ your app / kodeOS        (unchanged)             │            │ the board's chips (kodedot-chips)  │
 │ kode.h → Active Objects → kdrv (unchanged)       │ cosim-tcp  │  TCA6408A, CST820, KTD2026,        │
 │ I2C, GPIO, I2S, MIPI-DSI ────────────────────────┼────────────┤  AW86233, BQ25896, CW2217, ES8311, │
 │ SDMMC slot 0 ── --sd card.img                    │            │  the AMOLED (CO5300)               │
 │ SDMMC slot 1 ── --hosted ──┐                     │            │                                    │
 │ USB-OTG ── --usb-host cosim┼─────────────────────┼ cosim-tcp ─┤ the computer on the USB-C cable    │
 │ USB-Serial/JTAG: console ──┼─────────────────────┼ stdin/out ─┤ bridge: screen/LED/state, /ws ↔   │
 └────────────────────────────┼─────────────────────┘            │  the page, the serial port         │
 ┌─ esp-emu (ESP32-C5) ───────┴─────────────────────┐            └────────────────────────────────────┘
 │ kode_slave_c5 (Kode's C5 firmware): WiFi, BLE    │
 │ --net user: esp-emu's soft AP "kode-emu" → Mac   │
 └──────────────────────────────────────────────────┘
```

The board's chips are esp-emu's virtual parts: kode-emu answers the P4's
I2C and drives its GPIOs over esp-emu's `--cosim-tcp`, in-process, as the
real chips do, whole, by their data sheets: the KTD2026 LED, the TCA6408A
with five buttons and the touch IRQ, the CST820 touch, the CO5300 screen, the
BQ25896 charger and the CW2217 gauge sharing one battery, the AW86233 haptic,
the ES8311 codec, the ST25R3916B NFC reader, and the QMI8658A IMU and the
QMC5883P magnetometer, which measure what the page's "Motion" card poses. The
codec's sound is esp-emu's I2S
too: kode-emu is the codec's end of the data pads, so what the firmware plays
reaches the Mac's speaker and the Mac's microphone reaches the firmware's
recordings, under the stock I2S driver. A chip that is not simulated does not
answer, so the drivers see it absent, as on a board without it.

The rest is esp-emu's too, since 1.1.0. The AMOLED is the panel on the P4's
MIPI-DSI link: the firmware's own `esp_lcd` DSI bus, DBI commands and DPI
panel run, and kode-emu is the CO5300 at the other end of `--cosim-tcp`: its
memory, which the video and the memory writes fill through its window, and the
DCS commands that light it, dim it, turn it about and put it to sleep.
The microSD is esp-emu's SDMMC host with a card image in slot 0 (`--sd`).
The ESP32-C5 is a second esp-emu running Kode's own C5 firmware,
[kode_slave_c5](https://github.com/kodediy/kode_slave_c5), bridged to the
P4's SDIO slot 1 (`--hosted`): the real ESP-Hosted link, with the WiFi, the
BLE and the vault on the C5, as on the board.

The USB-C port is esp-emu's since 1.3.0: the firmware's own TinyUSB runs on
the P4's USB-OTG, and kode-emu is the computer on the cable, over the
co-simulation's USB host (`--usb-host cosim`). The console is the firmware's
USB-Serial/JTAG through esp-emu's stdin and stdout, as the USB-C port's
serial port is on the board.

So there is one build, the board's: nothing is linked in for the emulator,
and what `kode-emu build` makes is what you flash on a Kode Dot. kodeOS's
own release and the apps from apps.kode.diy run as they are.

`kode-emu` never touches the project: it copies it to
`~/Library/Caches/kode-emu/<name>-<hash>/src` and builds there. It builds against the kode-sdk the
project pins. The copy leaves out the project's top-level `build/`,
`build_*/`, `managed_components/`, `.git`, `sdkconfig` and `sdkconfig.old`
(the same names deeper down, `main/build_info.c` say, are source and go
along), and keeps what the last build made there: its `sdkconfig`, its
`managed_components/` and its `dependencies.lock` (the project's own, when it
has one, goes in whenever it changes). Files kode-emu rewrites are written
only when their text changes, and the `sdkconfig` goes only when what it is
made from does - the project's `sdkconfig.defaults*`, the board's
settings, the `--sdk` - so building an unchanged project again neither
configures nor solves its dependencies again.

## Install

1. ESP-IDF **v6.1** in `~/.espressif` (the one kodeOS ships with; kode-emu
   sources `~/.espressif/tools/activate_idf_v6.1.sh`, or, without it, the newest v6.1.N's
   (`activate_idf_v6.1.1.sh`), or, without either,
   `$IDF_PATH/export.sh`; with none, a build says what it looked for).
2. Rust (stable), and kode-emu built, with a link so any terminal finds it:
   ```
   tools/get_mujoco.sh
   cargo build --release
   ln -sf "$PWD/target/release/kode-emu" ~/.local/bin/kode-emu
   ```
   The binary uses the page (`web/`) and the parts (`parts/`) of the checkout
   it was built from, so keep the checkout where it is.
3. `esp-emu` **1.7.0** - installed by kode-emu on its first run, with
   Espressif's installer, into `~/Library/Caches/kode-emu/esp-emu-1.7.0`
   (`$KODE_EMU_TOOLS` moves that folder; an `esp-emu` on PATH is left alone;
   `KODE_EMU_ESP_EMU` names another binary to run instead). The C5's
   firmware, kode_slave_c5, comes built in `radio/` (`$KODE_EMU_C5` names
   another image instead).

kode-emu is made for the Mac (Apple silicon). Its host suites also run on
Linux, where the cache is `$XDG_CACHE_HOME/kode-emu` (or
`~/.cache/kode-emu`). `$KODE_EMU_CACHE` moves it all to one folder.

Each thing is where a Mac's programs keep it, and nothing is written among
your own files:

| Where | What | If you delete it |
|---|---|---|
| `~/Library/Caches/kode-emu` | esp-emu, kodeOS, builds, pictures of tries | it is fetched or made again |
| `~/Library/Application Support/Kode Emu` | the microSD card, and what `--save-state` keeps | the card's files are lost |
| `~/Library/Logs/Kode Emu` | the last 20 runs, and what was measured in the last 20 versions, in `measures/` | nothing is missed |

The app downloads what changed in a newer one, where its build says there may be
one, into `update/` of that cache, and puts it in place as it closes. The one
before waits in `before/` until the new one has opened well.

"Uninstall Kode Emu…", in the app's menu, takes all of that away, what the Mac
keeps for its window, and Kode Emu out of the settings of the AIs connected to
it. The app and `Application Support/Kode Emu`, with the card, go to the Trash;
projects are not touched. `kode-emu uninstall` says what it would take.

On Linux: the cache above, `~/.local/share/kode-emu` for the card, and the logs
in the cache.

### Linux

Tried on Debian 12 (12.12), x86_64, with kode-sim 0.3.1 (now kode-emu) on esp-emu 1.2.0. What a fresh machine needs besides Rust:

```bash
sudo apt install build-essential rsync
```

- `build-essential`: the C linker `cargo build` uses.
- `rsync`: `kode-emu build` copies the project into its cache with it.

ESP-IDF v6.1 can stay where it is: without `~/.espressif/tools/activate_idf_v6.1.sh`,
kode-emu sources `$IDF_PATH/export.sh`, so `export IDF_PATH=/path/to/esp-idf` is enough.
On its first run kode-emu installs the `x86_64-unknown-linux-gnu` release of esp-emu; this needs no other Debian package. To build apps, ESP-IDF needs its
tools for the P4: `./install.sh esp32p4`.

Without a desktop (a server, a container), `kode-emu run --no-open` serves the page on
`--port` and opens no window; reach it through an SSH tunnel
(`ssh -L 8765:127.0.0.1:8765 host`) or a proxy in front of it.

## Use

```
kode-emu run <project>                 # build, boot, open the Kode Dot's window
kode-emu run --no-open <project>       # no window: the page stays at the address it prints
kode-emu run --sdk <kode-sdk> <example> # an example, against a local kode-sdk
kode-emu run --firmware factory-flash.bin # a flash from elsewhere; --elf is optional
kode-emu build <project>               # only build (--json: what it built, on stdout)
kode-emu install <app>                 # build an app, into app_pending and a reset: as an Arduino upload
kode-emu install --port 8766 <app>     # into the emulator whose page is on 8766, when two run
kode-emu install https://github.com/OWNER/REPO[/tree/TAG]   # cloned into the cache, fetched again each time
kode-emu run --exit-on-crash <project> # exit non-zero if the firmware crashes (scripts, CI)
kode-emu run --forward 25565 <project> # 127.0.0.1:25565 on the Mac reaches the Kode Dot's 25565
kode-emu run --no-wifi <project>       # a Kode Dot whose C5 never comes up
kode-emu run --no-phone <project>      # WiFi, and no phone on its Bluetooth
kode-emu run --no-internet <project>   # a network with no way out but DNS
kode-emu run --sd my-card.img <project> # another microSD (made if it does not exist)
kode-emu run --no-sd <project>         # the slot empty at start
```

Without `--exit-on-crash` a crash is printed and the page says why, with the line
of the app if its `.elf` is there, and offers a restart.

**The window.** `kode-emu run` opens the Kode Dot in a window of its own:
Chrome or Edge (or another Chromium) in app mode, with a profile kept in
the cache, so its sound plays and the microphone opens without a click or a
prompt. Closing the window stops the emulator. `$KODE_EMU_BROWSER` names
another browser; with none found, the page opens as a tab of the default
browser, where the first click on the device starts the sound.

The window shows only the Kode Dot. Click the glass to touch it (drag
works), click the buttons or use the keys - <kbd>A</kbd> the blue one (top),
<kbd>B</kbd> the red one (bottom), the arrows for the D-pad. **Settings** slides out the
rest: power and reset, the battery and the USB cable, the microSD, motion,
the computer on the USB cable, the phone, installing an app and the console.
"Speed" at its top is the emulated clock against your computer's: 1.00× is
a board's own pace, less is an emulator that cannot keep up.
"Computer's microphone" sends your computer's microphone to the Kode Dot's; it is on
unless you turn it off, and the page remembers that. Off, the Kode Dot hears
only its own speaker through the case and its ADC's floor, as on a quiet
desk. The console takes the device's commands (`help`, `info`, `bat_info`,
…) and the terminal running `kode-emu` is the console too.

`http://127.0.0.1:PORT/?embed=1` is the same page made to live inside
another page's `<iframe>`: the device takes the room the frame gives it and
the side panel shrinks to a row (More / Reset / Power on; the battery, the
card, the console and the rest are behind More). While someone presses,
touches or types in it, it posts `{kodeEmu: "activity"}` to its parent, at
most every 10 s, so that a page that started the emulator can stop it when
nobody has used it for a while.

## WiFi and the network

The Kode Dot's radio is its ESP32-C5, and kode-emu runs one: a second
esp-emu with Kode's C5 firmware, kode_slave_c5 at the release kode-emu pins
(it comes built, in `radio/`; without that folder it is built from source the
first time, with your ESP-IDF). The P4 reaches it over the SDIO link as on the board, through
esp-hosted, so everything above is the board's own: AO_Radio brings the link
up, kdrv_wifi scans and joins, the vault keeps the networks on the C5, BLE
advertises through NimBLE on the P4 and the C5's controller.

The C5 sees one network, esp-emu's soft AP: **`kode-emu`**, open (no
password), on both of the C5's bands: channel 1 at 2.4 GHz and channel 36 at
5 GHz. The C5's vault starts blank, as a new board's
does, so kode-emu joins it for you, typing `wifi_join ssid="kode-emu"` at the
console: a project's app that uses the network (AO_Net) as it starts, whether
or not it asks for WiFi, and it has an address some 4 s later; kodeOS, or
another app, when the radio comes up with no network. The C5
saves it in its vault like any other. An app built without the console
cannot be joined that way: join it from a kodeOS with `--save-state`, whose
C5 keeps the network for the runs after. Behind it is esp-emu's user-mode network: DHCP gives
192.168.4.2, the gateway 192.168.4.1 is the Mac, and the Kode Dot's sockets
reach the Mac and the internet. Inbound, only the ports `--forward` opens:
`--forward 25565` makes `127.0.0.1:25565` on the Mac reach the Kode Dot's
25565, `--forward 8080:80` the Kode Dot's 80; repeatable.

**With no internet on the Mac** the Kode Dot is still on `kode-emu`, with its
address, as a board whose router has lost its line: what it asks of a name or of
a server outside fails, and the Mac itself (192.168.4.1) still answers. A ping is
no proof of the internet here: esp-emu answers every one itself, in 0 or 1 ms.

`--no-phone` leaves out the phone (below), which is the one part of the radio
that needs Python; the Mac app runs so.

`--no-wifi` is the board whose C5 never comes up: no C5 runs, the P4's SDIO
link finds no card, and the radio fails as it does on the board.
`--no-internet` keeps the network but lets nothing out except DNS.
`--save-state` keeps the C5's flash too (its vault: the networks it joined),
in `~/Library/Application Support/Kode Emu/c5/flash.bin`; without it every run starts
with a C5 that has joined nothing. The C5's own console goes to
`~/Library/Logs/Kode Emu/c5.log`. `$KODE_EMU_C5` names a folder with
another C5 image (`merged-binary.bin` and `kode_c5.elf`).

The C5 has no Kode cloud identity: it was never provisioned ("no identity
in the C5").

### What kode-emu adds to the C5

esp-emu 1.7.0 leaves these out, and kode-emu does them for whatever firmware the
C5 runs, unchanged (`c5core.rs`), in the app and in the console's `kode-emu`; not
in the browser's tab:

- **Its sleep**, light and deep, and the light one that ESP-IDF does by itself
  with the Wi-Fi connected. The time goes on while the core stands still. It
  wakes by its timer, a pin, EXT1, a UART, and in light sleep the Wi-Fi, the
  Bluetooth and the P4 when it calls over the SDIO link. After a deep sleep the
  low-power memory and the clock are as they were, and the chip says what woke it.
- **Its 32 kHz crystal**, for a firmware that asks for it. Kode's own runs on the
  internal clock.
- **The 5 GHz network**, above.
- **The pins the core looks at by itself** (ESP-IDF's dedicated GPIO).

Its pins that have something of the Kode Dot at the other end: IO3 is the P4's
GPIO2, so the C5 wakes a sleeping P4, and IO2 its GPIO3, so the P4 wakes the C5; IO4 is the amplifier's; IO6 is the card
slot's switch, low with a card in (measured on a board);
IO23 and IO24 are the infrared.

Not the same as on the board:

- What the C5 draws from the battery is not worked out, asleep or awake.
- Asleep, its radio is not switched off: a packet that comes wakes it at once, and
  none is lost. A key that wakes it by the console is not lost either.
- Anything but its timer wakes it up to 20 ms late: it is looked at that often.
- The network is 802.11a/g: no 802.11n, ac or ax rates.
- A scan of 5 GHz alone, the first one after leaving the network at 2.4 GHz, may
  not find it; the next one does, and connecting works.
- The low-power core and its pins (`rtc_gpio_*`), a pin on hold, a pin turned round
  by the GPIO matrix, the sigma-delta output, the glitch filters, the analog
  comparator and PARLIO: esp-emu does not have them and kode-emu does not either.
  `tools/c5_survey` tries each one.

## The phone (Bluetooth)

The Kode Dot's Bluetooth controller is its C5's, and esp-emu hands the C5's
HCI to an outside controller (`--ble-hci`). kode-emu's is Google Bumble's
virtual controller, in a Python process of its own, with a second controller
and a host on the same virtual link that are a phone. The window's **Phone
(Bluetooth)** is that phone: **Scan** lists what advertises, **Connect**
reads its GATT database (and its name, from GAP: Bumble's link carries no
scan responses), and each characteristic has **Read**, **Write** and
**Notify**.

The Kode Dot's own services are a paired phone's, as on the board. To pair,
open kodeOS's time to pair (Settings, or `ble_pair` at the console), connect
the phone and **Pair**: the Kode Dot shows six digits on its screen, and the
phone asks for them. Typed in, it pairs (LE Secure Connections, MITM, a
bond), and kodeOS's BLE console, for one, answers it. The phone keeps its
bond for as long as kode-emu runs. If the Kode Dot forgets it (`ble_unpair`), the
phone does too the next time it connects, as a phone does: kodeOS drops
that link after 30 s, and the next connection pairs anew.

That process runs only while it is needed, to save its memory: it starts when
the C5 or the window's phone uses Bluetooth, and goes after 20 seconds with
nobody using the phone. When it is wanted again it is told what the C5 had set
up (its advertising, for one), so the Kode Dot does not notice. Once the phone
has connected it stays, bond and all, until kode-emu ends.

Bumble is installed the first time a Kode Dot with its C5 runs, from PyPI,
into a venv in kode-emu's tools folder (`bumble/`), with the Python ESP-IDF
brings; its log is `bumble/phone.log`. Without it the C5 keeps esp-emu's own
controller: it advertises, and nothing connects.

## The infrared

The Kode Dot's infrared is its C5's: IO24 lights two emitters (SFH 4045N)
through a transistor, and IO23 reads a TSOP75338. kode-emu emulates that
circuit and no protocol: light that is on and off in time, over the C5's own
`--cosim-tcp`. Any signal goes in and out, of a remote that anyone knows, copied
from a real one or made up.

- **What an app sends** (`ir_send addr=4 cmd=8` at kodeOS's console, or an
  app's `kode_ir_send`) is said on the console, with its carrier when it is not 38 kHz,
  and on the card of the window's **Remote**: `[kode-emu] IR out: NEC
  addr=0x0004 cmd=0x0008`, or how many marks, in how long. NEC is only the one
  that gets a name.
- **A remote pointed at the Kode Dot**: "Remote", in the library, goes
  on the table, and its keys are pressed there. It is heard from the side of the
  Kode Dot's infrared window, its right one, up to 50 degrees to each side; with
  its card open the mat shows where. A test's `ir` step is always in front of
  the window. The card sends any NEC key too, or **any signal**, written in one
  of these ways:
  - what the Kode Dot learned from a real remote, as it saves it: `nec 0x00FF 0x45`,
    or `raw 40000 2400 600 1200 600`, the carrier in Hz and then the
    microseconds on, off, on...
  - a learned Pronto code: `0000 006D 0022 0002 ...`
  - only the microseconds, with a 38 kHz carrier.
- **The receiver is the TSOP75338's data sheet**, which hears what is near
  38 kHz and not the carrier itself. So a 40 kHz remote is heard from near, as
  it is by a real one, and one at 56 kHz only from very near. It misses
  bursts of under 6 cycles, gives each mark a little longer or shorter than it
  was sent, goes deaf to a light that does not stop, and hears less from further
  away: a test says how far with `"metres"`.
- **The Kode Dot hears itself**, as its emitters are beside its receiver:
  kodeOS's own `test component=ir` passes.

The console's `ir_rx` only reports what the receiver hears while it is
armed, and it does not arm it itself: an app's listen does.

What is a guess: how strongly the Kode Dot's light comes back to its own receiver, and
how strong a remote is (as one that a TSOP75338 hears from 24 m, the distance its data sheet
gives). The receiver's curves are not copied point by point: a filter of the width that the data sheet gives
makes them. Sunlight and lamps are not emulated. esp-emu does not blink IO24 at the carrier, so
kode-emu reads the carrier out of the C5's registers as each signal starts:
an app that makes its own with something other than the RMT is seen without one.

The clock is set as on a board: from the network, once kodeOS is on one.
With no network (`--no-internet`, a review's), the clock stays unset and
kodeOS asks for the time, as a new board would.

## A 125 kHz card

The Kode Dot has no RFID chip: a pin drives the carrier, another one the
antenna's load, and the ADC hears what the front end makes of the field. So
kode-emu emulates the circuit, not a list of cards. The carrier that the app
puts on GPIO47 excites the antenna, at any frequency; whatever is in front
loads it; and the voltage that comes out of the envelope detector, the filter
and the amplifier goes to GPIO54. An app decodes it with kode-sdk, another
library or its own code.

What can be in front, as the page, a test's step or an AI says it:

| `"rfid"` | what it is |
|---|---|
| `{"em4100": "0102030405"}` | an EM4100 card, by its 10 hex digits |
| `{"hid": {"site": 118, "card": 1603}}` | a HID card of 26 bits; or its 44 bits in hex |
| `{"fdx_b": "724098100123456"}` | a pet's microchip (ISO 11784/5), by its 15 digits |
| `{"blank": true}` | a T5577, to write on; or a list of its first blocks in hex |
| `{"load_us": [256, 512, 256]}` | any signal, recorded or made up: how many µs it loads the field, then how many it does not, and so on, over and over |
| `{"reader_khz": 125}` | a reader, which gives the field and reads what the Kode Dot's antenna says |
| `null` | nothing |

The T5577 is the whole chip: its two pages, its password and its locks, the
gaps in the field that write it, and what its configuration makes it send
(direct, Manchester, biphase, FSK or PSK, at any rate). When the app writes
it, the console says what it says from then on, and so does the page.

Limits:

- The antenna is as Kode measured it (129.6 kHz, Q 3.8), with a card held to
  it: how far a card is read from is not emulated. How little a pet's chip
  loads it is assumed.
- The Kode Dot plays a card by loading its antenna with GPIO45, from any
  peripheral that esp-emu has, such as the RMT. esp-emu 1.7.0 has no PARLIO,
  with which kode-sdk's `kdrv_rfid` plays cards, so kode-emu plays that one
  itself: on GPIO45, over and over, as kode-sdk does, and heard by a reader
  within a tenth of a second. An app that plays something once with it and waits
  for its end waits forever, and in a browser tab, which has only esp-emu's own,
  any that uses it does.
- esp-emu 1.7.0 has no analog comparator either. An app that reads GPIO54 with
  it, and not with the ADC, as Kode's RFID app does, never sees a card there.
- With a reader in front, the emulation runs about five times slower: its
  field is a square wave on GPIO46 for as long as it is there.
- GPIO46 does not follow the Kode Dot's own carrier, only a reader's.
- Of the T5577, the sequence terminator and the analog settings are missing.

kode-sdk's `rfid_read` example reads a card with TOP.

## An NFC tag

The Kode Dot's NFC reader is an ST25R3916B on SPI, and kode-emu is the chip:
its registers in both spaces, its commands, the FIFO, the interrupts and their
line, the timers, the field, the regulators and its raw modes, those its
data sheet documents, with all its pins. So it answers whatever drives
it: kode-sdk, ST's RFAL, another library or an app that writes its registers.
It is a reader of ISO 14443 A and B, FeliCa, ISO 15693 and Topaz, and a card
to a phone.

| `"nfc"` | what it is |
|---|---|
| `{"uid": "04A1B2C3D4E5F6", "text": "hello"}` | an NTAG213 that says a text, or a link |
| `{"kind": "classic1k", "uid": "04A1B2C3"}` | another kind: `ntag213`, `ntag215`, `ntag216`, `ultralight`, `classic1k`, `classic4k`, `type4a`, `type4b`, `felica`, `iso15693` or `topaz` |
| `[{"uid": …}, {"uid": …}]` | up to 8 at once |
| `{"phone": true}` | a phone, which reads the card that the Kode Dot is being |
| `{"peer": {"text": "hello", "starts": true, "kbps": 424}}` | another device, to exchange data with (NFCIP-1, active mode): it says its text, and hears the Kode Dot's. It calls, or waits to be called; at 106, 212 or 424 kbps |
| `null` | nothing |

A UID has 4 or 7 bytes; 10 too in a Type 4A, 8 in FeliCa and ISO 15693, and 4
in Type 4B and Topaz. Tags are written as the real ones are, with their
passwords, locks and keys (a new Classic has the factory's). When the app
writes one, the console and the page say what it says from then on. When the
phone reads the Kode Dot, they say what it read.

Limits:

- Every tag is well placed: how far it is read from is not emulated. The
  driver's, the regulators' and the antenna's settings change what the chip
  measures, but a tag near it is always heard.
- How strongly the antenna loads the chip, the shape of its tuning curve and
  how much a tag changes them are assumed. So are the polarities and the pace
  that the data sheet leaves out of the transparent and stream modes.
- ST's data sheet names a few of the test registers and not what the others
  do: those keep what is written, and do nothing.
- In the transparent mode, what a tag answers gets to MISO some tens to some
  hundreds of µs late, and now and then two of its 848 kHz cycles come as one.
- The other device speaks NFC-DEP with one frame of text to a side, in the
  active mode only.

kode-sdk's `nfc_read` reads the UID with TOP and the text with BOT.

## What is put in front of it, on the table

The library's **Objects** tray has what the Kode Dot reads and hears: NFC tags, a
125 kHz card and a remote.
"Put it on the table" takes one there; what it says is written in its card. Both
antennas are behind the upper half of the Kode Dot's back, so **the Kode Dot goes
on top**: drag it by its case onto the thing, or press "Put the Kode Dot on it".
With a module in it, or as part of a robot, it stays where it is, and the thing is
the one that goes to its back. Where a robot has its own body there, it is
drawn beside the Kode Dot, and goes with it all the same.

What an AI or a test holds to the Kode Dot (`nfc`, `rfid`) is seen there too, for
as long as it is held: also what the library does not have, a pet's microchip, a
phone or a 125 kHz reader. `kode-emu look` says what is on the table (`objects`). A
tag that is taken away and comes back has all that the app wrote on it: whoever
asks for that adds `"again": true` to its UID.

The Kode Dot's own card has what is its own: how it is tilted, its battery, USB
and microSD, and **It can hear you**, which gives it the computer's microphone;
it is off until you turn it on.

## A project

A project is a kode-sdk app and what is wired to it:

```
my-project/
  bench.json          what is on J3 and where its pins go
  firmware/<app>/     the app: a kode-sdk ESP-IDF project (CMakeLists.txt, main/)
```

`kode-emu run my-project` builds the app, boots the official kodeOS and
installs the app into it, as on a board: kodeOS adopts it and opens it, and
J3 starts with the bench. The kodeOS is the newest release of
kodediy/KodeOS, its factory pack fetched once, checked against the release's
`SHA256SUMS.txt` and laid into a 32 MB flash where its `flash.sh` writes it,
kept in kode-emu's tools folder (`kodeos/<tag>/flash.bin`). Offline, or
while a new release's pack cannot be fetched yet, the newest one kept boots.
A reset goes back to kodeOS, its launcher with the app in it. Every start of
the emulator (a power-on, a part plugged into J3, the card) is from that
factory kodeOS with the app installed in it, and with what that app saved
the last time. kodeOS installs it the first
time (some seconds of its own), and what it leaves is kept in kode-emu's
cache (`installed/`, the last eight), so the same app on the same kodeOS is
there at once the next time; delete the folder to have it all done again.
With `--save-state` the project has a kodeOS of its own instead, `kodeos-flash.bin` beside the
app's build, which keeps what was done on it until kodeOS's release changes.

`bench.json` is one list. Each part names its kind and the J3 position of
each of its pins. Positions go by the IO number the case prints and kode-sdk
names them by (`"IO14"`, or `"GPIO14"`), or as on the connector (`"EXP6"`).

```json
{ "parts": [
    { "name": "button", "kind": "pushbutton",    "pins": { "A": "IO14" } },
    { "name": "knob",   "kind": "potentiometer", "pins": { "W": "IO21" } },
    { "name": "led",    "kind": "led",           "pins": { "A": "IO11" } },
    { "name": "servo",  "kind": "sg90",          "pins": { "SIG": "IO12" } } ] }
```

The kinds are Espressif's parts (below) and kode-emu's own `led`. Espressif
has no LED, so kode-emu reads the LED's pin itself: its level, or the duty of
the PWM on it, is how bright it shines. `examples/j3-demo` is that bench with
an app that shows the knob on the screen, dims the LED with it, turns the
servo and counts the button's presses.

## The expansion header (J3)

J3 is fourteen positions, EXP1 to EXP14, each a P4 GPIO (EXP1 is GPIO8 …
EXP7 GPIO14, then EXP8 GPIO21, EXP9 GPIO19, EXP10 GPIO20, EXP11 GPIO17,
EXP12 GPIO18, EXP13 GPIO15, EXP14 GPIO16, as kode-sdk's `kbsp_pins.h` has
them). An app puts its I2C, SPI, UART, PWM or plain I/O on whichever it
likes; EXP8 to EXP12 and EXP14 also reach the ADC.

What goes on them are virtual parts: the `.wasm` modules esp-emu runs
inside itself (its `--cosim-board`), the same ones its browser build runs.
Espressif's live in the repository, in `parts/espressif/`, as the examples
kit of the esp-emu kode-emu runs has them; Kode's modules, beside them.
kode-emu copies them where esp-emu looks for them when a part is plugged in,
again whenever one in `parts/` changes. The window's **Expansion header
(J3)** card plugs one in: pick the part, a position for each of its pins,
and **Plug in**. Those it has:

| Part | Pins | From the window |
|---|---|---|
| Push button | A | Press (held) |
| Potentiometer | W (analog) | its position |
| NTC thermistor | OUT (analog) | the temperature |
| SHT31 temperature and humidity (I2C, 0x44) | SCL, SDA | both |
| SSD1306 OLED 128×64 (I2C, 0x3C) | SCL, SDA | what it shows, drawn on the card |
| TMP123 thermometer (SPI) | CS, SCK, SO | the temperature |
| MH-Z19B CO₂ (UART) | TX, RX | more or less CO₂ |
| KY-040 rotary encoder | CLK, DT, SW | a step either way, the press |
| SG90 servo | SIG | what it is driven to |
| Smart servo, Feetech STS3215-C001 (`sts3215`) | DATA | where it is |
| DHT22 temperature and humidity | DATA | both |
| WS2812 LED strip | DIN | its LEDs' colours |
| Camera module (OV5640) | SIOC, SIOD, VSYNC, PWDN, HREF, PCLK, D0 to D7 | your webcam, as what it sees |
| Robotics module (two TT motors and a servo) | SCL, SDA, NFAULT, AIN1, AIN2, BIN1, BIN2, NSLEEP, SERVO | its wheels and its servo turn on the bench |

The last two are Kode's modules, kode-emu's own parts: their sources are in
`parts/ov5640/` and `parts/at8833/`, each with what it models and what it
does not.

Two I2C parts may share a bus: the same SCL and SDA positions. An analog pin
goes only where the ADC reaches. Each part's state shows under it as it
changes, and its controls reach it as `part NAME input ...` on esp-emu's
control port. A part goes in and out while the Kode Dot runs, as one would
plug a sensor into a board that is on (esp-emu's `part NAME add` and
`remove`); only a LED, which kode-emu reads off its pin itself, restarts it.

- **Serial parts** are heard and answer on any of the P4's five UARTs. esp-emu
  joins its parts to UART0 and UART1; kode-emu does the other three itself
  (`uarts.rs`), a few milliseconds late: a reading of nine bytes takes some 20.
  Smart servos on one wire go best on UART1, where the Kode Dot keeps its speed;
  on the other three it slows down while they are talked to. An app that empties
  its receiver to be rid of its own echo may find the echo there all the same:
  look for the answer among what comes.
- **Touch pads.** IO8 to IO15 are the P4's touch channels 6 to 13, for an app
  that uses its touch sensor (`touch_pads.rs`): `{"fingers": ["IO8", "IO12"]}`
  on `/ws`, or as a step of a test, are the pads with a finger on them, and `[]`
  none. How much a pad and a finger read is a guess (15 pF, and 8 more), as it
  depends on what is wired there. Its water proofing and proximity modes are not
  there.
- **Turned round.** The Camera, Robotics and Maker modules fit both ways. `{"turned":
  true}` turns what is on J3 round, and `false` back, on `/ws` or as a step; a
  part's own `"turned": true` in a list does it from the start. 5 V, 3.3 V and ground
  are in the same places; each line goes to the one across, IO8 to IO16, IO9 to
  IO15, IO10 to IO18, IO11 to IO17, IO12 to IO20, IO13 to IO19 and IO14 to IO21. An
  analog part that so ends on a pin with no ADC gives nothing there, and the console
  says it. An I2C part answers on the pins of its own side only; an app that goes
  back within a tenth of a second to pins it has already used may still find it on
  the others. Mesh and F*CK do not fit turned round.
- **Its 3.3 V** are on until the ESP32-C5 drives its IO5 low (kode-sdk's
  `kode_pin_power_3v3`), and what lives off them goes: sensors do not answer, a
  knob or an NTC gives 0 V, a screen goes dark, the camera stops. With them back
  each starts again as if just plugged in. Servos, the Robotics' motors, a LED strip and
  the CO₂ sensor live off 5 V. Not there: a module's pull-ups to 3.3 V still hold their
  lines up, and the supply goes at once, with no slope. With `--no-wifi` there is no C5, and they
  stay on.

In a browser tab (`web-tab/`) there are no UART2 to UART4, touch pads,
turning round nor 3.3 V off.

kode-sdk's `expansion_io` takes EXP6 for a contact and EXP8 for a knob: a
push button and a potentiometer there are what it reads.

## The microSD

The slot holds a card: a card image on the Mac, by default
`~/Library/Application Support/Kode Emu/sd/card.img` (32 GB, made on the first run
as a card of that size comes from its shop - MBR, one FAT32 volume of 32 KB
clusters, called KODEDOT; sparse, so it takes only what is written in it).
`--sd my-card.img` uses another, making it if it is not there; `--no-sd` starts
with the slot empty. Until 1.0.0-alpha.49 the card was one of 1 GB: it is changed
for a large one with the same files, and kept beside it as `card-1gb.img`.
A card image is in one emulator at a time: a second `kode-emu run` on the
same image stops and says so (give it `--sd OTHER.img`).

The card is esp-emu's, and the firmware's own driver mounts it by whichever way
it takes. kode-sdk's goes 4-bit at 40 MHz, as on the board - khal_sdmmc, FATFS,
kdrv_sd, AO_Storage. An app with a driver of its own finds the same files on:

| | Pins | Tried at |
|---|---|---|
| SDMMC slot 0, 4 data lines | CLK 43, CMD 44, D0 to D3 39 to 42 | 400 kHz, 10, 20, 40 and 50 MHz |
| SDMMC slot 0, 1 data line | CLK 43, CMD 44, D0 39 | 400 kHz, 20 and 40 MHz |
| SPI | SCLK 43, MOSI 44, MISO 39, CS 42 | 400 kHz, 10, 20, 26.7 and 40 MHz |

What takes time is the bus, by its clock and its lines: 18.6 MB/s at 4 bits and
40 MHz, 4.8 with one line, 3.4 over SPI. The card itself takes none, so a real
one is slower, above all writing, and stops now and then. It is no UHS-I card:
asked for 100 or 200 MHz it stays at 20 MHz. And it answers without its supply:
on the board an app of its own has to drive GPIO22 low first.
`tools/sd_bench` tries and times all of it, here and on a Kode Dot.

Two cards timed on a Kode Dot, in MB/s, write / read, to plan an app with:

| | 8 GB, class 10, from 2016 | 32 GB, a poor one |
|---|---|---|
| 4 lines, 40 MHz | 3.3 / 11 to 13 | takes no write |
| 1 line, 40 MHz | 2.2 / 4.4 | 3.8 / 4.5 |
| SPI, 20 MHz | 0.9 / 1.6 | 1.4 / 1.8 |

Keeping one line of 512 bytes took the first card 8 ms, and the longest pause in
128 MB was 89 ms: an app that cannot wait that long needs a buffer. The card
itself is what takes that time: about 8 ms for each 32 KB written, on 4 lines or
on one, at 10 MHz or at 40. Three things
the board does and the emulator does not show: SPI above 20 MHz mounted neither
card there (in high speed a card answers half a clock sooner, and ESP-IDF v6.1's
`sdspi` still reads at the old point, so all of it comes one bit off; read with
`SPI_SAMPLING_POINT_PHASE_1` it is right up to 40 MHz, 1.1 / 2.5 MB/s), some poor
cards take no write on 4 lines (kode-sdk moves those to one line by itself), and
a card whose supply is not driven may not answer.

The page's **SD
card in** takes the card out and puts it back while the Kode Dot runs
(esp-emu's `sd eject` and `sd insert`), as one would pull it from the slot.

To look at the card from the Mac, with the emulator stopped:
`diskutil image attach --readOnly ~/Library/Application\ Support/Kode\ Emu/sd/card.img`
(and `diskutil eject` it afterwards). Not while it runs: two writers on one
FAT break it. Files kodeOS writes before its clock is set are dated 1980.

## Board images

Every binary is a board binary: `kode-emu build`'s, a KodeOS release, an
app from apps.kode.diy. `kode-emu run --firmware
MERGED.bin` boots one (`--elf` is optional). A KodeOS factory pack is six
files at their offsets; merge them into one image first, as `flash.sh` would
write them:

```bash
python -m esptool --chip esp32p4 merge-bin --pad-to-size 32MB -o kodeos.bin \
  0x2000 bootloader.bin 0x8000 partition-table.bin 0x1B000 ota_data_initial.bin \
  0x20000 kodeos.bin 0xC40000 apps.bin 0x1800000 storage.bin
kode-emu run --firmware kodeos.bin
```

Its console is its USB-Serial/JTAG through esp-emu's stdin and stdout. Since
esp-emu 1.4.0 what does not fit in its 64-byte receive FIFO waits, as on a USB
cable, so kode-emu hands the console's input on whole. Installs go through the mailbox, which does
not use the console.

With the computer plugged in on the page ("Computer (USB)"), kodeOS's dock
console is a serial port on it, as on a computer at the charging base, and
the console's input goes through that port instead: the terminal's, the
page's and the serial port's for kcli.py. USB has flow control, so nothing
is lost and it is some three times as fast (a 40 KB `file_put` in under a
second). The output still comes from the USB-Serial/JTAG. An app that uses
the USB for something else (a keyboard, a disk) has no serial port there,
and the console goes back to the USB-Serial/JTAG.

## Installing apps

With kodeOS running in one terminal, from another:

```
kode-emu run ~/Documents/git/KodeOS                              # terminal 1
kode-emu install --sdk ~/Documents/git/kode-sdk ~/Documents/git/kode-sdk/examples/display_lvgl   # terminal 2
```

`install` builds the app, finds the running emulator (`kode-emu run` leaves
a note in the cache while it runs) and puts the app in kodeOS's mailbox, as
an Arduino upload does on the board: the emulator reads the partition table
at 0x8000 of the flash esp-emu is running, writes the app into app_pending
through esp-emu's control port (`write-region`) and resets the chip; kodeOS
adopts the app as it boots ("adopted from the mailbox") and runs it. With no
emulator running it says so before building. `install` also takes an app
image already built (a `.bin`) instead of a project. An image may take all
of app_pending but its last 4 KB, kodeOS's intent flag (kode-sdk's
`KBSP_MAILBOX_IMAGE_MAX`, 0x5FF000).

`kode-emu run <app>` boots an app on its own, from the factory slot; an app
bigger than that slot is refused at build time - run kodeOS and `install` it
instead, as on the board.

### With kcli.py

The emulator's console is also a serial port, standing where the board's
USB-Serial/JTAG would; `kode-emu run` prints it:

```
kode-emu: its console is the serial port /dev/ttys003  (kcli.py -p /dev/ttys003 ...)
```

So KodeOS's `tools/kcli.py` works on it as on the board, payloads
included - `app-install`, `file-put`, `cmd`, `screenshot`. `kode-emu build`
says which image to install:

```
kode-emu build --sdk <kode-sdk> <app>          # prints .../out/<app>.bin
kcli.py -p /dev/ttys003 app-install .../out/<app>.bin
```

With no SD card in the emulator, kcli installs into the apps region and
kodeOS reboots into the app. kcli needs pyserial (any ESP-IDF Python has
it).

Going home from an app is a reset, as on the board: the page's **Reset**,
or BOT + PAD_LEFT held about a second (B and ← together on the keyboard),
the board's reset circuit. A reset boots kodeOS, the app still installed.

Power works as on the board: unplug USB on the page, then `sleep`, and the
Kode Dot switches itself off (the BQ25896's BATFET opens); the bottom button
(its QON) or the page's button switches it on again - a cold boot.

Asleep, the ESP32-P4 lets the true time go by and wakes as the board does: by its timer,
its pads (EXT1, a GPIO, an LP pad) and its serial ports, in light and in deep sleep, and
the firmware is told which one it was. A press is noticed some hundredths of a second late. With the
cable out there is no computer on the USB-Serial/JTAG: kodeOS sleeps light then,
and an app that uses its driver is not heard on the console, as with no cable on the
board. Still not there: waking by touch, by the USB or by the LP UART. A
serial port wakes it with any byte, where the chip counts edges and loses that first byte.

The P4's LP core runs beside it, and does so with the main cores asleep: its program and
theirs share its memory, its timer, its pads (`rtc_gpio_*` moves them too) and its I2C,
which reaches the board's chips. What it prints, and what it sends by its serial port, is a
line of the console that starts with `LP core:`. It and the main cores take turns, so an
answer between them can take some tens of milliseconds, where the real one takes
microseconds. Still not there, and said on the console when a program uses it: its SPI, its
ADC, its I2S with the voice detector, and the mailbox. Nor can it interrupt the main cores
while they are awake, or receive by its serial port.

What the ESP32-P4 has between its peripherals and its pads is there for what is plugged in
to it: a signal turned over in the GPIO matrix, a pad on hold (`gpio_hold_en`, through a
restart too), the sigma-delta, as a PWM of the same average, and the dedicated GPIO, whose
instructions are on the pads each at its time. An app that reads its own pad back sees it
without the first three, and the dedicated GPIO makes no interrupts. Not there yet: the
glitch filters, which let every pulse through; the BitScrambler, the I3C controller and the
UARTs' DMA, which the console says when an app uses them; the SPI and the I2C as slaves; the
RMT's carrier; the analog comparator and the PARLIO. An MCPWM capture of the chip's own PWM
misses edges, and one of a pulse is right.

## Making something with an AI: kode-emu mcp

An AI can put an invention on the table, look at it, play a test with it and
put right what fails, with you watching each step in the window. It speaks the
[Model Context Protocol](https://modelcontextprotocol.io) over stdio, so any
program that takes a local MCP server will do.

**Connect your AI**, at the top right of the table until the first one is
connected and then **AI** in your account's menu, lists the ones connected, with
when each was last used, and the others found on your computer. It puts kode-emu
in the settings of the one you press, and only then. The rest of its settings
stays, and a copy of them as they were is left beside them, ending in
`.before-kode-emu`. Settings it does not understand (a JSON with comments) it
leaves alone, and says so. The window says what the AI that is here is doing.

Any other AI connects itself: **Copy message** gives the text to paste to it. By
hand, it needs this command, with the whole path of your kode-emu (in the Mac
app it is `/Applications/Kode Emu.app/Contents/MacOS/kode-emu`):

```json
{ "mcpServers": { "kode-emu": { "command": "/path/to/kode-emu", "args": ["mcp"] } } }
```

Some programs have a command of their own for it, such as
`claude mcp add kode-emu -- /path/to/kode-emu mcp` and
`codex mcp add kode-emu -- /path/to/kode-emu mcp`. An AI on a web page cannot
reach your computer this way.

Its tools are `guide`, `open`, `look`, `test`, `wait` and `close`. It opens
the project in the kode-emu you have open; with none, in the Mac app's window,
or in one with no window. Whatever has no MCP, or a person, has the same from
a terminal: `kode-emu guide`, `kode-emu look --out shots/` and
`kode-emu test test.json` with the kode-emu that is running, and
`kode-emu review` with none. [MAKING.md](MAKING.md) is the guide that it reads:
the project's folder, the parts and the steps of a test.

An AI's pictures of the table with no window need Chrome, Edge, Chromium or
Brave.

## Reviewing apps: kode-emu review

For apps.kode.diy: an app put through a scenario in a Kode Dot of its own,
headless, with a verdict. It boots kodeOS from a fresh flash, installs the
app as a person would, plays the scenario and resets to check kodeOS comes
back, as a person leaves an app.

```
kode-emu review <app> [scenario.json] --out review/ [--kodeos <kodeOS>]
```

`--kodeos` (or `$KODE_EMU_KODEOS`) is kodeOS built - a folder with
`merged-binary.bin` and `kodeos.elf` - or a KodeOS checkout to build; without
it, the official one is used. A crash is told with the app's line of code when
the app's `.elf` is where it was built.
The app is what `kode-emu build` prints (`.../out/<app>.bin`), an app from the
store, or its project. With a Kode project's folder it is the app already
built in it, with what the project wires to J3 and what its servos move, and
no WiFi unless the scenario says `"wifi": true`. The scenario, every key
optional:

```json
{
  "timeout_s": 300, "settle_s": 5, "network": "none", "wifi": true, "sd": true,
  "home_reset": true, "forbid": ["E \\(\\d+\\) mytag"],
  "steps": [
    {"expect_console": "LVGL running", "timeout_s": 30},
    {"button": "top", "hold_ms": 150},
    {"tap": [205, 250]},
    {"console": "some command"},
    {"wait": 2},
    {"screenshot": "after_top"}
  ]
}
```

Those are not all the steps: things can be moved by hand, and results
expected of the parts and of the 3D table. [MAKING.md](MAKING.md) has them all.

Buttons are `top`, `bottom`, `left`, `right`, `up`, `down` (the pad); taps
are on the 410×502 screen. Out come `verdict.json` - `ok`, and each check
with its detail: `kodeos_boots`, `installs`, `app_starts`, each
`expect_console`, `home_by_reset`, `no_crash` (a panic, a watchdog, an abort,
a failed assert), each `forbid` - `console.log` and the screenshots
(`kodeos.png`, `app.png`, the scenario's, `home.png`, `failed.png`). The exit
code is 0 when it passed, 1 when a check failed, 2 when it could not run (not
an app image, a scenario it does not understand, an out folder
it cannot write). A SIGTERM, SIGINT or SIGHUP stops the emulator, takes the
review's temporary files (its flash and card) away and exits 128 + the
signal, with no verdict.

With a Kode project's folder, its first test installs the app and the others,
then and later, start with it as kodeOS left it: what is tried is the app, and
`installs` says so, with no `kodeos_boots` nor `kodeos.png`. Another app or
another kodeOS is installed anew. A `.bin`, as the store's, always goes through
it all, and so does a test with `"wifi": true` or that counts memory.

Every time is a number from 0 to 86400 seconds (a day); `hold_ms` is from 0
to 60000. A screenshot's name is a plain file name (up to 100 characters,
no `/`, `\` or `..`): it becomes `<name>.png` in the out folder. Button holds,
taps, waits and what is expected are timed on the firmware's clock - the emulated time the chips
hear from esp-emu - so a slow Mac does not make them shorter for the app.

`forbid` and `expect_console` patterns are searched for in each console
line, as Python's `re.search` does, with
[fancy-regex](https://docs.rs/fancy-regex): lookarounds (`(?<=temp=)\d+`),
backreferences (`(\w+) \1`, `(?P<w>\w+)-(?P=w)`), and a `{` that starts no
`{m}`, `{m,}`, `{,n}` or `{m,n}` is a `{` (`{"ok":true}` finds that JSON).
Where it is not Python's: inside a class, `[[`, `&&` and `~~` are Rust's
nested classes and set operations (write `\[`, `\&`, `\~`); `\Z` is also
before a final newline; `{2,1}` is accepted and finds nothing.

## Motion: the IMU and the magnetometer

The page's "Motion (IMU and compass)" card poses the board with three
sliders (pitch, roll, heading clockwise from north), a magnet at a distance
from its back, and a shake of 1.2 s. The page works out what the chips would
measure in the board's own axes (1 g on z flat and face up; the Earth's field
at Madrid, 25 uT north and 38 uT down) and sends it as one `MOTION` frame
(0x8D: accelerometer in mg, gyroscope in mdps, magnetometer in mG, three each,
and the temperature in tenths of a degree). A knock, a walk and a test's shake,
which are too quick or too long for poses, go as a `MOVE` frame (0x8F). A board that reboots
is told the pose again.

The QMI8658A and the QMC5883P (`kodedot-chips`) are their data sheets, whoever
writes their registers: an app gets the same with kode-sdk, another library or
its own code. Their data comes at the rate chosen and once the sensor has
turned on (the gyroscope takes 150 ms), and stays between one sample and the
next. The motion sensor has its filters, its FIFO, the SyncSample lock, the
self-tests, every CTRL9 command, and its engines: any, no and significant
motion, tap and double tap, steps, and wake on motion. Its INT1 is on P5 of
the expander, which calls the P4 on GPIO6; its INT2, its second address (SA0) and
its SPI are in the model too, on no net of the board. The
magnetometer has its four modes, rates and ranges, and its self-test.

What a data sheet warns of is told once, with the chip's name, as the LED's
is: a rate marked N/A, an engine turned on with no settings, a self-test with
the sensors on, or the steps and wake on motion, which the newer revision of its
data sheet no longer has. Where one does not say, the choice made is at the head of
`qmi8658a.rs` and `qmc5883p.rs`.

They read as a real Kode Dot's did (`tools/motion_bench`). Both have their
noise, the same on every run, so leave room in a threshold. Each sits on the
board as it does on the real one, so a library that gives the chip's own axes
gives them turned: the motion sensor's x and y are against the board's, and the
compass's x looks to the glass's bottom and its y to its right. The motion
sensor feels the vibration motor. And the compass measures, with the Earth's field,
that of the board's own magnets, which is almost twice as strong: an app that
does not take it away points anywhere. Turning the Kode Dot every way finds it,
and in a test `{"turn": 15}` does; it is that of one Kode Dot, and yours has another.

```json
{"steps": [{"knock": "back", "times": 2}, {"expect_console": "double tap"}, {"walk": 12}]}
```

kode-app-compass (after the sweep of its calibration), kode-app-level and
kode-app-metal_detector run on it. `tests/test_page.mjs` checks the page's
maths against the compass's own formula.

## The USB cable

The cable reaches the P4's full-speed USB-OTG, modelled by esp-emu since
1.3.0, on whichever of its two connectors it is (below). The firmware's own TinyUSB runs on it, unchanged, in every binary: a
`kode-emu build`, kodeOS's release, an app from the store (SD
Reader, BadUSB, Air Mouse, Webcam). kode-emu is the computer on the other
end of the cable (`crates/kode-emu/src/usbhost.rs`): it claims the port on
esp-emu's co-simulation (`--usb-host cosim`, so esp-emu's own host stays
off it) and runs its transfers there (`usblink.rs`).

On the page, **Computer (USB)** plugs the cable (which also powers the
board) and pulls it out, with or without ejecting first. The computer
enumerates what answers: its descriptors, `SET_ADDRESS`,
`SET_CONFIGURATION`. Then:

- a **mass-storage** device (bulk-only transport, SCSI) is mounted as a
  computer does: capacity, write protect, the FAT volume (MBR or not) over
  `READ(10)`/`WRITE(10)`. The page lists its files, copies a file in
  (up to 700 KB, or 1 MB of random bytes to measure the speed), reads one
  back with its CRC, and ejects (`START STOP UNIT`). It shows the MB/s and
  what the computer is doing, command by command;
- a **keyboard** or a **mouse** has its reports decoded from its HID
  report descriptor: the text a computer would type, on a Spanish or a US
  layout, and the pointer's moves, buttons and wheel;
- a **CDC-ACM** serial port (kodeOS's own dock console) is opened as a
  terminal opens one - its line coding, then DTR and RTS up - and the
  console's input goes through it from then on (see the console, above).

A restart of the Kode Dot finds the cable where it was and is enumerated
again. Limits: transfers cross whole, with no bus timing (speeds are the
emulator's, not the bus's); no isochronous endpoints yet (so the Webcam's
video is not shown); and pulling the cable out is the computer's side only,
since esp-emu does not model VBUS on the port: the firmware sees the host
stop talking, not the cable go.

## Its two USB connectors

The P4 has two USB controllers for the Kode Dot's two connectors, the USB-C
(GPIO24 and GPIO25) and the four pads of the magnetic one (5 V, GPIO26, GPIO27 and
ground). As it starts, the USB-C has the USB-Serial/JTAG, the console, and the
magnetic connector the USB-OTG, that a dock's computer finds kodeOS's console on. An
app may swap them. The page's cable, above, reaches the USB-OTG wherever it is. To say
which connector, `{"usb_c": ...}` and `{"magnet": ...}`, on `/ws` or as a step
of a test (`usbc.rs`):

- `{"plug": "computer"}`: 5 V, and a computer that finds the USB-OTG while it is
  on that connector;
- `{"plug": "charger"}`: 5 V alone;
- something for an app that is the USB host (esp-emu 1.7.0, `kodedot-usb`'s `gadget.rs`):
  - `{"plug": "keyboard", "own_power": true}`, then `{"type": "hello"}`;
  - `{"plug": "mouse", "own_power": true}`, then `{"move": [20, -5],
    "buttons": 1, "wheel": 0}`;
  - `{"plug": "drive", "own_power": true, "files": {"hello.txt": "hi"}}`: 1 GB,
    FAT32, kept from one time to the next in `usb/drive.img`, beside the
    microSD card;
  - `{"plug": "serial", "own_power": true, "echo": false}`, a CDC-ACM port, then
    `{"send": "text"}`;
- `null` takes it out.

As on the board:

- the app has to have its USB host on that connector's pins: `tools/usb_host_bench`
  shows how it is moved to the USB-C, which takes the USB-Serial/JTAG off it. The
  console says so of what is on the other one;
- the USB-C gives no 5 V. What has no supply of its own (`own_power`, false
  unless you say so) stays off there, and the console says so;
- the magnetic connector's 5 V are J3's: it gives them while there is a cable in the
  USB-C or the app raises them from the battery, and what is on it needs no supply of its
  own then;
- 5 V that come in by it charge the battery as the USB-C's do. But with the USB-C's
  in, the charger makes none from the battery; with the dock's, if it was already making them it
  goes on, and does not charge until the app stops it;
- it is full speed, 12 Mbit/s, on the P4's peripheral 1. The host library
  takes peripheral 0 unless told, which has no pins on the Kode Dot, and
  finds nothing;
- each connector takes one thing at a time: what goes into the USB-C takes the
  computer's cable out, and the cable takes it out;
- its two pads are plain pins too: a part goes on them as `GPIO26` and `GPIO27`, or `D-`
  and `D+`.

Not there: hubs, webcams and USB audio (isochronous); what an app sees when a
cable is pulled, as esp-emu has no VBUS on its port; the console going away
when the app moves it off the USB-C, or for nobody being there: Kode Emu always shows it; and two at
once on the pads, a part and a USB device. It has not been tried against a real
Kode Dot. With another debugger on esp-emu, or in a browser tab, Kode Emu cannot see
which connector the app has its USB-OTG on, and takes it to be the right one.

## What is simulated, and what is not

| Part | State |
|---|---|
| ESP32-P4, PSRAM 32 MB, flash 32 MB | esp-emu |
| Panel 410×502 (CO5300, MIPI-DSI) | ✓ esp-emu's DSI host, the firmware's own `esp_lcd`; every command of its data sheet that changes what is seen, its memory, its supply and its reset (below) |
| Touch (CST820 via the expander's P6) | ✓ all of its registers: coordinates, gestures, interrupts, sleep (below) |
| Six buttons (GPIO35 + TCA6408A) | ✓ the expander whole, by its data sheet; Back and Left held for a second restart the Kode Dot, as its circuit does |
| RGB LED (KTD2026) | ✓ all of its registers, by its data sheet: currents, flashes, fades, sleep (below) |
| Haptic (AW86233) | ✓ RTP, auto sine, its memory, CONT, brake and measurements, by its data sheet, and the motor behind it (below); shake on the page |
| Speaker / microphone (ES8311) | ✓ all of the codec's registers that touch the sound, by its data sheet, on esp-emu's I2S (below); your computer's microphone with "Computer's microphone" |
| Charger (BQ25896), gauge (CW2217) and battery | ✓ all of their registers, by their data sheets, on a cell that charges and empties with the emulated time (below); slider and USB switch |
| Storage (FAT on flash) | ✓ within one run |
| microSD | ✓ esp-emu's SDMMC, a card image on the Mac kept across runs; "SD card in" on the page takes it out and in while it runs |
| ESP32-C5: WiFi, scans and joins, the vault | ✓ Kode's C5 firmware in a second esp-emu, over ESP-Hosted; one open network, `kode-emu`, at 2.4 and 5 GHz, joined for you the first time; `--forward` for inbound ports |
| ESP32-C5: BLE | ✓ a phone in the window (below) |
| The C5's infrared | ✓ as its circuit: any signal in and out, with its carrier, through the receiver of its data sheet (above) |
| The C5's sleep and its 32 kHz crystal | ✓ light and deep sleep and what wakes them, by kode-emu (above); not in the browser's tab, nor what it draws |
| JPEG, PPA and the H.264 encoder | ✓ esp-emu's, tried with `tools/video_bench`; a JPEG does not decode to YUV |
| The P4's light and deep sleep | ✓ in true time, woken by the timer, the pads (EXT1, GPIO, LP), the serial ports, the LP core and the C5 (above) |
| The P4's LP core | ✓ its instructions, timer, pads, I2C, prints, and waking the main cores (above); ✗ its SPI, ADC, I2S and mailbox |
| The P4's pads | ✓ hold, signals turned over, sigma-delta, dedicated GPIO, for what is plugged in (above); ✗ glitch filters |
| The rest of the P4 | ✓ esp-emu's: LEDC, MCPWM, PCNT, TWAI, ADC, timers, temperature sensor, DMA; ✗ BitScrambler, I3C, UART by DMA, SPI and I2C slaves, comparator, PARLIO |
| IMU (QMI8658A), magnetometer (QMC5883P) | ✓ the page poses the board (pitch, roll, heading), shakes it, knocks on it and brings a magnet near; the chips are their data sheets, events included (below) |
| 125 kHz RFID | ✓ the front end as a circuit: any card or signal is read, a blank one is written, a reader reads the Kode Dot (below) |
| NFC | ✓ the ST25R3916B whole, eleven kinds of tag read and written, a phone that reads the Kode Dot, another device to exchange data with (below) |
| Console (USB-Serial/JTAG) | ✓ the terminal, the page and a serial port for kcli.py |
| Wall clock (the P4's RTC) | ✓ set from the network, as on a board |
| USB-OTG (dock port) | ✓ a device on a cable to a simulated computer: an app's TinyUSB runs as is, the page's "Computer (USB)" mounts its disk or reads its keyboard (below) |
| Expansion header J3 | ✓ Espressif's virtual parts and Kode's modules on the positions the page picks, either way round; the touch pads; its 3.3 V, that the C5 turns off (above) |
| Magnetic connector | ✓ charges, gives 5 V, and its two pads are USB, a dock's or a host's, or plain pins (above) |

With `kode-emu run`, what the project's app saves is kept, as on the board:
its settings and files (the flash's `nvs` and `storage`), looked at every two
seconds and as it stops, in `saved/` of kode-emu's data (on a Mac,
`~/Library/Application Support/Kode Emu`). It goes by the name of the app's
project, so a new build finds what the one before saved. "Reset app data…", under the project's name in the window, or
`POST /api/saved/forget`, takes it back to its first day. `review` always
starts with nothing saved, and so do an app that is not the project's and
a firmware of its own.

The rest of the flash does not persist between runs or power cycles: each
start is from the freshly built image, so an app installed by hand lasts until
the next power-off. `--save-state` keeps it: `run <project> --save-state`
boots a `flash.bin` kept beside the build in the cache, made from the build
when there is none or the build changed, and esp-emu writes it back (a
project's is `kodeos-flash.bin`, made from the official kodeOS);
`run --firmware X --save-state` writes back into X.

## The LED's current

The KTD2026 is modelled whole, by its data sheet (Kinetic, revision 04h), so it
does the same for kode-sdk, for another library and for an app that writes its
registers. Each colour takes 0.125 mA for each step, 24 mA at most.

The LED it drives is an A-SP1943R6GHB1W-C01-2T. The limits known here are those of
the A-SP1943BR6GHB1C, of the same series with a clear lens: 25 mA for each
colour, all the time. By them no app can give it too much, since its driver
stops at 24 mA; what an app does to the battery is another matter.

What is not in the data sheets, and so is not modelled or is a guess:

- The hue that a person sees. Equal currents are drawn white, as they look on the
  Kode Dot; the currents are exact, the picture is not a measure.
- Green and blue fading with a low battery, and anything about the temperature.
- With its enable control at 00 or 10 (register 0) the chip may go dark with the
  bus's traffic. Here it stays lit, and `wrong` says so: write `0x18`, always on.
- How long a "one shot" flash lasts. It is said too when an app uses it.

## The battery and its charge

The charger (BQ25896, revision C of its data sheet) and the gauge (CW2217,
V1.0) are modelled whole, so they do the same for kode-sdk, for another library
and for an app that writes their registers: the charge in its phases, the
cable's limit shared with the board, the watchdog that puts it all back after 40 s,
the timers, the thermistor, the 5 V made for J3 with their limit, the measures,
the switch that turns the board off, by itself too over 9 A, and the bottom button,
held 1 s to switch it on again and 16 s to restart it.

Their pins are modelled too, those that the Kode Dot leaves unconnected or ties to ground
included, for a board that wires them in another way: on the charger, PSEL, CE, OTG, ILIM,
TS, QON, INT, STAT, PG and REGN; on the gauge, INT_N, the thermistor and the shunt. An app
sees them as the Kode Dot has them; another board sets them in `kodedot-chips`, with
`wire_charger` and `wire_gauge`.

The slider says where the battery starts from. From there it charges and empties
by itself, in the emulated time. The cell is its data sheet's: 1000 mAh down to 3.0 V,
130 mΩ as measured on a real one (its data sheet allows up to 170), and a protection of its own that takes no more at 4.28 V (until it is back at
4.08) and gives no more at 2.5 V (until it is charged to 3.0). `wrong` says so when an
app charges it over 4.2 V, at over 1 A, or outside 10 to 45 °C, or takes from it over 2 A,
over the 3 A that it stands in peaks, or outside −10 to 55 °C. The current,
the voltage and the rest are in `look`, in a review's verdict and in
`kode-emu log --is battery`, and a test can set the battery and ask for them
([MAKING.md](MAKING.md#a-test)).

What is not in it, or is a guess:

- **The voltage against the charge.** The data sheet has no curve, so it is the one measured on
  a real Kode Dot with `tools/battery_bench`: one battery, full to 3.3 V at some 175 mA. It gave
  1029 mAh; here it is the data sheet's 1000. kodeOS works out its percentage with a curve of its
  own, kode-sdk's, so it is not quite the slider's, as on a real one: with 10 % left kodeOS says about 21.
- **What the board takes.** 100 mA, about what a real one took with kodeOS and WiFi
  joined, doing nothing (with no kodeOS, 61), plus what the motors and servos on the table
  take from J3's 5 V. The screen, the sound, the LED, the radio at work and other parts on
  J3 are not counted: how long a battery lasts here is not a measure of an app.
- The cable gives 5 V whatever is taken from it, be it a computer or a wall charger. The
  limits are the Kode Dot's own: R58 leaves about 600 mA to the charger, for the board and
  the battery, and J3's 5 V come straight from the cable, apart from those. `usb_mA` in
  `look` is all of it. The charger takes whatever is plugged in for an adapter, a computer
  too, as on the Kode Dot (its PSEL pin is always low): an app cannot tell which it is.
- The gauge has no profile of the cell on the Kode Dot, nor here, so its percentage says
  nothing (`0xFEB3`), and kodeOS works it out of the voltage. An app that loads one is
  given the cell's own percentage, and told.
- The gauge's thermistor pin is in the air on the Kode Dot: it reads −40 °C. The
  charger's is wired, and a test can set the temperature.
- The charger's own heat, so it neither charges slower at 120 °C nor stops at 160 °C: how
  hot it gets depends on the board and its case, and would have to be measured on one.
- A cell that ages (80 % is left after 300 cycles) or is weaker in the cold.
- Nothing on the table takes the 9 A that make the charger cut the battery off: J3's 5 V
  have their own limit long before. `wrong` speaks from 2 A on. The battery's own
  protection, which cuts somewhere from 5 to 10 A, is not apart from that one.
- With the Kode Dot off, the chips forget their registers and the battery stays as it was.

## The vibration

The AW86233 is modelled whole, by its data sheet (Awinic, AW8623X V1.4), for
kode-sdk, another library or an app that writes its registers. Behind it is
the motor, an LD0832BC, by its maker's (Leader) specification: 21 ohm, 1.8 V rms rated and 1.9 at most,
and 1 g rms there on a 100 g jig, the least that a good one gives.

A full scale sample at a gain of 128 is the whole supply, some 4 V of peak, so
**it can give the motor more than its 1.9 V**. `most_V` says how much an app
gives it. It is not in `wrong`, since a short push over the rating is how these
motors are often started; how long one stands it is not in its specification.

How fast the motor starts and stops, its pitch (240 Hz), how little a soft push
moves it and the chip's brake are measured on a real Kode Dot with its accelerometer
(`tools/haptic_bench`). Sixteen vibrations, soft, strong, growing, fading and braked,
come out within some 5 % of the real one's peak on average, and 8 % the lightest. The
real one starts a little slower and bounces a little after a brake. So a vibration can
be drawn here and then felt once on the real one.

What is not in the data sheets, and so is a guess or is not modelled:

- How much the Kode Dot itself shakes in a hand: the g are those of the jig.
- How hard the chip brakes the motor at other gains than those kode-sdk sets.
- The tail that a long vibration leaves, which on the real one dies slower.
- What the motor gives back is not taken off its current, which is the most it can be.
- Its trigger, PWM and interrupt pins work in the model, but the Kode Dot wires none, so no app reaches them.
  How it goes by level, and what PWM puts out, are read from the data sheet's figures.

`wrong` says so when an app plays with the chip in standby, writes more
samples than fit or when it is not playing, uses its memory without opening it,
asks for a wave that is not there, or holds the motor with a steady voltage.

## The screen, its touch and the buttons

The CO5300, the CST820 and the TCA6408A are modelled whole, so kode-sdk, another
library and an app that writes to them itself all see what a Kode Dot gives. What an
app without kode-sdk has to do, here as there:

- Give the screen its supply: P7 of the expander (0x20) driven high. Without it
  the glass is dark.
- Let go of GPIO7, the reset of the screen and of its touch. The touch answers
  26 ms after, and has its registers at 100.
- Put the window on the glass: columns 22 to 431, rows 0 to 501 (`2Ah`, `2Bh`).
  The panel's memory is wider than the glass, and video goes through the window
  too: left as it comes up, the picture is folded.
- Wake it (`11h`), give it a brightness (`51h`; it comes up at 0) and turn it on
  (`29h`). What it shows before anything is drawn is noise.

A restart of the P4 resets neither the expander nor, by itself, the screen: the picture
stays until something pulls GPIO7 low.

The buttons are as measured on a Kode Dot: their contacts do not bounce, but the
bottom one's line rings when it is let go after a third of a second or more, up and down some
fifteen times in up to 7 ms. An app that reads the expander itself has to wait for
it to stay still; kode-sdk does. Each release rings as the next of eight recorded ones,
so a test is the same in every run. The left one was not
measured. The expander's INT tells of the ringing up to 1 ms late, and of fewer changes than a real one.

The touch is as measured too (`tools/touch_bench`), for its data sheet gives no
registers. It reports each 15 ms, slower with a wider pulse of its INT. A slide is told
once, 31 pixels from where it began. A click is told by the report after the finger goes, and
after 330 ms if double clicks are on. A long press is told as a click. With two fingers there is
no gesture, and the second is at `09h` to `0Ch`. The one measured also stopped answering
twice in four minutes and lost its settings, for no reason found; this one never does.

The pins that the Kode Dot leaves unconnected are in the models too, for another board: the
expander's RESET and ADDR, the screen's tearing effect line and its QSPI interface.

What an app asks of them that the real ones do not do, or that is not modelled,
is said once in `wrong` and in a review. The notes at the top of each chip's file
have every choice made where a data sheet does not say. Not modelled, or a guess:

- What the panel answers to a read: the emulator gives zeros, so kode-emu puts the
  panel's own answer in the P4 as the app takes it, over the emulator's GDB. Code
  that reads it from RAM, and the web tab, get zeros and are told.
- The screen's link when it is asked for too much: a real one shakes or breaks, and
  here it is seen well. The app is told if its video does not fit in the lane, or
  if the lane goes faster than the panel's data sheet and a Kode Dot bear (500 Mbps
  with pixels of 24 bits, 360 with 18 and 16).
- The maker's own registers (pages of `FEh` other than 0), its current limit and
  its sunlight mode, which change how the picture looks: no figures are published.
- Dimming (`53h`, on as the panel comes up): the brightness glides to its new value
  in half a second. How long the real one takes is not published.

## The sound

The codec, an ES8311, is modelled whole, by its data sheet (Everest, revision 10)
and its user guide, so it does the same for kode-sdk, for another library and for
an app that writes its registers: power, clocks, formats, gains, volumes and their
ramps, ALC and DRC, automute, high-pass filters, and what goes in each slot that
the P4 reads, and its two equalizers. After it come the board's output filter
(390 Hz) and the speaker with its curve: it resonates near 1.3 kHz, under it the
sound falls away, and the Kode Dot's case takes what is over 12 kHz. The power is
what the speaker takes: some 0.5 W at full scale, where the board's resistors hold
the amplifier, so no app gets a louder tone out of it.
The amplifier, an NS4150B, is off until the C5 turns it on, as it starts, and it takes
172 ms to wake up: what is played meanwhile is lost. An app that asks the C5 to turn it off
is not heard from then on; without the C5 (`--no-wifi`) it is always on. It is fed by
the battery's side of the charger, and cuts what does not fit in those volts. Before
the codec is the microphone, a ZTS6211E, with its curve, its noise and the loudest that
it hears, and it hears the Kode Dot's own speaker.

The wires between the P4 and the codec count too. What the P4's registers say of the
master clock, of LRCK and of where each bit goes is read as the I2S starts or as the
codec is set up: with no master clock on GPIO 36 there is silence, and with a format
that is not the codec's the sound comes out a bit off, or as noise.

The amplifier's start, the speaker in its case, how much of it the microphone hears and
the equalizers were measured on a real Kode Dot, with `tools/audio_bench`.

The chips also have what this board leaves unwired, for another that uses it: the
codec's second address (its CE pin), a digital microphone on MIC1P, headphones, and the
codec as the master of the I2S; and the amplifier's other gains, loads and
supplies. On the Kode Dot an app can have the codec as the master, if it sets the
P4 as the slave.

`wrong` says when an app uses something of the codec that is not emulated.

What is not in the data sheets, and so is not modelled or is a guess:

- How loud a sound has to be at your computer to be as loud at the Kode Dot's
  microphone.
- One Kode Dot was measured, lying on a table. How another one is, or one held in a
  hand, and the narrow holes and peaks of a few dB that it had, are not modelled.
- The clocks that the data sheet does not allow, or the codec as master at another
  rate than the P4's: how that sounds. `wrong` says so.
- The P4 and the codec both giving the clocks, and PDM on those wires: `wrong` says so.
- What changes on the wires with the I2S running and no register of the codec written
  is seen at the next start. In a browser's tab the wires are not read, and the two ends
  are taken to agree.
- The codec's DAC_OFFSET, the times of its power-up sequence, its bias settings and
  what its low-power modes cost in noise: the data sheet names them and gives no figures.
- The amplifier turning off by heat or by too much current: no figures either.
- The microphone's and the P4's own samples, where an app reads them together to
  cancel the echo, come some 11 ms late with respect to what was sent.

## Adding a chip


A chip is a file in `crates/kodedot-chips/src/`: a `Chip` with its
address and `reset`/`read`/`write`, pure logic with no I/O, tested on the
Mac (`crates/kodedot-chips/tests/models.rs`). Model its data sheet and not only
what kode-sdk's driver does with it, since an app may bring another library or its
own code: `ktd2026.rs` and `es8311.rs` are the examples. Where the data sheet does not say, write down
what you chose, and tell with `Event::Odd` when an app gets there. Add it to the `Board`; if the page has to see or
drive it, give it an `Event` and a frame type in `crates/kodedot-board/src/proto.rs`.

## Tests

```
python3 -m venv .venv && .venv/bin/pip install -r tests/requirements.txt   # once
tools/host_tests.sh                    # Rust, and the binary against a fake esp-emu (fast)
.venv/bin/pytest -m emu tests          # boots examples and kodeOS in esp-emu through kode-emu (minutes)
```

The emu suite clones kode-sdk and KodeOS (kodediy/KodeOS, its default
branch) into `.cache/` over HTTPS and brings both to their newest at every
run; `KODE_SDK` and `KODEOS` point at checkouts to test as they are.
