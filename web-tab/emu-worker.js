// The Kode Dot, whole, in a worker of the page: what kode-emu's bridge does
// for its page, done in the tab. esp-emu's WebAssembly build runs the P4;
// board.wasm (crates/kodedot-web: kodedot-board's Dot, the board kode-emu runs
// over its socket) answers its bus at once and speaks the page's frames; each
// part on J3 runs in a worker of its own, as Espressif's parts do.
//
// From tab.js: {page: ArrayBuffer} (the page's frames), {json: {...}} (the
// page's JSON messages, as kode-emu's /ws takes them), {start: {...}},
// {install: ArrayBuffer}. To tab.js: {page}, {json}, {sim_ms}, {installed}.
import init, { WasmEmulator } from './esp/pkg/esp_emu.js';
import { CosimPump } from './esp/cosim.js';
import { SdioBridge } from './esp/sdio-bridge.js';

// J3's positions 1-14 as the P4's GPIOs (kbsp_pins.h, sim.js kd.gpioOf).
const J3 = [8, 9, 10, 11, 12, 13, 14, 21, 19, 20, 17, 18, 15, 16];
const gpio = (pos) => J3[pos - 1];
// How often the parts are asked what they show (bridge.rs PART_POLL).
const PART_POLL_MS = 200;
// The page's frame types tab.js and this worker look at (crates/kodedot-board/src/proto.rs).
const PICTURE = 0x8e, BUTTONS = 0x81, BATTERY = 0x83;
// BOT and PAD_LEFT held together this long reset the chip, as the board's
// reset circuit does (bridge.rs RESET_COMBO, RESET_HOLD).
const RESET_COMBO = 0x02 | 0x04, RESET_HOLD_MS = 1000;
let resetCombo = null;

let cfg = null;          // {fw, app, sd: name or null, catalogue}
// The flash a boot starts from, as kode-emu's: each power-on is from the image
// as built (with the app in the mailbox), and an install writes into the flash
// as it is and resets.
let baseFlash = null;
let sdImage = null;      // the card's bytes, kept across boots as the card would be
let sdIn = false;
let j3 = [];             // what is plugged in: [{name, kind, pins: {PIN: pos}}]
let state = 'off', detail = '';
let battery = { percent: 80, usb: true };
let nfc = null, rfid = null; // what is held to the antennas, as the page last said
let mic = false;
// The USB cable, as the page last left it: plugged in again after a boot, as
// kode-emu's computer keeps it across the Kode Dot's restarts.
let usbCable = false;
let emu = null, kd = null, pump = null, parts = {}, partState = {}, ticker = null;
let booting = null;
// The C5: its image (fw/c5.bin and fw/c5.elf, kode_slave_c5 as kode-emu builds
// it), fetched once; null when the page has none. Its worker and the bridge
// live as long as the P4 does.
let c5Image;
let c5 = null, bridge = null;
// The P4's pad on the C5's EN (kode-emu's PIN_C5_RESET), and the network it
// sees (c5::SSID).
const PIN_C5_RESET = 23, C5_SSID = 'kode-emu';
const consoleKept = [];

const say = (m, t) => postMessage(m, t || []);
const json = (j) => say({ json: j });
const line = (text) => {
  consoleKept.push(text);
  if (consoleKept.length > 500) consoleKept.shift();
  json({ console: text });
};
const kind = (id) => cfg.catalogue.kinds.find((k) => k.id === id);

// ---- board.wasm ------------------------------------------------------------

let boardModule = null;
async function newBoard(outputs) {
  boardModule ??= await WebAssembly.compile(await (await fetch('./fw/board.wasm')).arrayBuffer());
  const inst = await WebAssembly.instantiate(boardModule, {});
  const k = inst.exports;
  const mask = outputs.reduce((m, p) => m | (1n << BigInt(p)), 0n);
  k.kd_new(Number(mask & 0xffffffffn), Number(mask >> 32n));
  return k;
}
const mem = () => new Uint8Array(kd.memory.buffer);
// The buffer first: making it may grow the module's memory, which detaches
// any view of it taken before.
function give(bytes) { const at = kd.kd_input(bytes.length); mem().set(bytes, at); }
const enc = new TextEncoder();

const board = {
  onmessage: null,
  postMessage(buf) {
    give(new Uint8Array(buf));
    kd.kd_frame();
    boardOut();
  },
};
// What the board has for the emulator, sent; for the page, sent on.
function boardOut() {
  let n = kd.kd_out_len();
  if (n) {
    const p = kd.kd_out_ptr();
    const out = mem().slice(p, p + n);
    kd.kd_out_clear();
    const v = new DataView(out.buffer);
    for (let i = 0; i < n;) {
      const len = v.getUint32(i, true);
      board.onmessage({ data: out.slice(i + 4, i + 4 + len) });
      i += 4 + len;
    }
  }
  n = kd.kd_page_len();
  if (n) {
    const p = kd.kd_page_ptr();
    const frames = mem().slice(p, p + n);
    kd.kd_page_clear();
    say({ page: frames.buffer }, [frames.buffer]);
  }
  n = kd.kd_json_len();
  if (n) {
    const p = kd.kd_json_ptr();
    const text = new TextDecoder().decode(mem().slice(p, p + n));
    kd.kd_json_clear();
    for (const l of text.split('\n')) {
      if (!l) continue;
      const said = JSON.parse(l);
      if (said.battery) battery = said.battery; // it charges and empties by itself
      json(said);
    }
  }
  n = kd.kd_pins_len();
  if (n) {
    const p = kd.kd_pins_ptr();
    const pins = mem().slice(p, p + n);
    kd.kd_pins_clear();
    ledPins(pins);
  }
  // Not here: this runs inside the pump's drain, which still holds the emulator.
  if (kd.kd_power_off()) setTimeout(powerOff, 0);
  if (kd.kd_power_cycle()) setTimeout(() => emu?.restart(), 0);
}

// ---- LEDs on J3: kode-emu reads their pins itself (bridge.rs Output) ---------

const outputs = {};
function ledPins(b) {
  const v = new DataView(b.buffer);
  for (let i = 0; i + 18 <= b.length; i += 18) {
    const pin = b[i], level = b[i + 1];
    const period = v.getBigUint64(i + 2, true), high = v.getBigUint64(i + 10, true);
    const o = (outputs[pin] ??= { level: false, pwm: [0n, 0n] });
    if (level !== 2) o.level = level === 1;
    if (period !== 0xffffffffffffffffn) o.pwm = [period, high];
    const [per, hi] = o.pwm;
    const bright = per > 0n ? Math.min(1, Math.max(0, Number(hi) / Number(per))) : (o.level ? 1 : 0);
    const shown = { on: String(bright > 0), brightness: bright.toFixed(2) };
    for (const p of j3) {
      if (kind(p.kind)?.module || !Object.values(p.pins).some((pos) => gpio(pos) === pin)) continue;
      if (JSON.stringify(partState[p.name]) !== JSON.stringify(shown)) {
        partState[p.name] = shown;
        json({ part_state: { [p.name]: shown } });
      }
    }
  }
}

// ---- Boot, power, reset ---------------------------------------------------------

function setState(s, d = '') {
  state = s; detail = d;
  json({ state: s, detail: d });
  if (s !== 'running' && mic) { mic = false; }
}

async function c5Files() {
  if (c5Image !== undefined) return c5Image;
  const get = async (u) => { const r = await fetch(u); return r.ok ? r.arrayBuffer() : null; };
  const [firmware, elf] = await Promise.all([get('./fw/c5.bin'), get('./fw/c5.elf')]);
  c5Image = firmware && elf ? { firmware, elf } : null;
  if (!c5Image) line('[kode-emu] no C5 image beside the page (fw/c5.bin, fw/c5.elf): the Kode Dot runs without its radio');
  return c5Image;
}

// The C5 in a worker of its own, joined to the P4 over SDIO by esp-emu's
// bridge. Resolves to the bridge's port for the P4's pump, or null when it
// does not run: kodeOS then starts without its radio, as with --no-wifi.
// The phone's events, as kode-emu's ble.rs says them on the console.
function bleSaid(e) {
  switch (e.ev) {
    case 'adv': return `BLE: the phone sees ${e.address} ${JSON.stringify(e.name)}`;
    case 'connected': return `BLE: the phone connected to ${e.address}`;
    case 'disconnected': return 'BLE: the phone disconnected';
    case 'mtu': return `BLE: MTU ${e.value}, so a notify carries up to ${e.value - 3} bytes`;
    case 'gatt': return `BLE: ${e.services.length} services`;
    case 'error': return `BLE: ${e.what}`;
    default: return null;
  }
}

async function startC5() {
  const img = await c5Files();
  if (!img) return null;
  bridge = new SdioBridge({ resetPin: PIN_C5_RESET, onError: (t) => line(`[kode-emu] ${t}`) });
  c5 = new Worker('./c5-worker.js', { type: 'module' });
  let partial = '';
  const started = new Promise((ok) => {
    c5.onmessage = (ev) => {
      const m = ev.data;
      if (m.type === 'started') ok(true);
      else if (m.type === 'line') line(`[kode-emu] ${m.text}`);
      else if (m.type === 'ir') {
        line(`[kode-emu] IR out: ${m.sent.said}`);
        json({ ir: { sent: m.sent } });
      } else if (m.type === 'ble') {
        const said = bleSaid(m.ev);
        if (said) line(`[kode-emu] ${said}`);
        json({ ble: m.ev });
      }
      else if (m.type === 'error') { line(`[kode-emu] C5: ${m.text}`); ok(false); }
      else if (m.type === 'output') {
        // Its console, as kode-emu keeps the C5's in c5.log: kept out of the
        // P4's, but its lines are there to read with a filter.
        partial += m.text;
        const lines = partial.split('\n'); partial = lines.pop();
        for (const l of lines) if (l) console.debug('[C5]', l.replace(/\r$/, ''));
      }
    };
    c5.onerror = (e) => { line(`[kode-emu] C5: ${e.message || 'its worker did not start'}`); ok(false); };
  });
  // Copies: a boot after this one needs the image again.
  const firmware = img.firmware.slice(0), elf = img.elf.slice(0);
  c5.postMessage({ type: 'boot', firmware, elf, sdio: bridge.slavePort, ssid: C5_SSID, relay: cfg.relay }, [firmware, elf, bridge.slavePort]);
  if (await started) return bridge.hostPort;
  c5.terminate(); c5 = null; bridge.close(); bridge = null;
  return null;
}

async function stop() {
  if (ticker) { clearInterval(ticker); ticker = null; }
  if (pump) { pump.stop(); pump = null; }
  for (const p of Object.values(parts)) p.worker.terminate();
  parts = {};
  if (c5) { c5.terminate(); c5 = null; }
  if (bridge) { bridge.close(); bridge = null; }
  if (emu) {
    try { if (sdIn) sdImage = emu.sd_image() ?? sdImage; } catch (_) {}
    emu.free(); emu = null;
  }
  kd = null;
}

// Off as the board goes off: the BATFET opened on battery.
async function powerOff() {
  await stop();
  setState('off');
}

// A part with a module, in a worker of its own, onto the pump: at boot, or
// while the firmware runs (esp-emu 1.5.0's addPart). Resolves once it has
// attached, or said why not.
async function plugIn(p) {
  const k = kind(p.kind);
  const worker = new Worker('./esp/part-worker.js', { type: 'module' });
  const chan = new MessageChannel();
  const part = { worker, kind: k, ready: false, screen: k.controls.some((c) => c.screen), picturing: false };
  parts[p.name] = part;
  const attached = new Promise((ok) => {
    worker.onmessage = (ev) => {
      if (parts[p.name] !== part) return; // a last word from a part taken out
      const m = ev.data;
      if (m.type === 'ready') { part.ready = true; ok(); }
      else if (m.type === 'state' && m.values) {
        if (JSON.stringify(partState[p.name]) !== JSON.stringify(m.values)) {
          partState[p.name] = m.values;
          json({ part_state: { [p.name]: m.values } });
        }
      } else if (m.type === 'rendered' && m.bytes && m.bytes.length) {
        json({ part_render: { name: p.name, hex: [...m.bytes].map((b) => b.toString(16).padStart(2, '0')).join('') } });
      } else if (m.type === 'video_in') part.picturing = false;
      else if (m.type === 'error') { line(`[kode-emu] J3: ${p.name}: ${m.text}`); ok(); }
    };
  });
  pump.addPart(p.name, { port: chan.port1, worker });
  const module = await (await fetch('./fw/parts/' + k.module)).arrayBuffer();
  const pins = Object.fromEntries(Object.entries(p.pins).map(([n, pos]) => [n, gpio(pos)]));
  worker.postMessage({ type: 'start', port: chan.port2, module, config: { pins } }, [chan.port2, module]);
  return attached;
}

// Off the pump, with the firmware running: its pins let go, its worker stopped.
function takeOut(name) {
  delete parts[name];
  pump.removePart(name);
}

// J3 from @old to @now with the firmware running, as kode-emu's parts::hotplug
// does on the native control port: the parts that went or changed out first,
// then the new ones in. False when only a restart does it: an LED's pins are
// the board's own outputs, fixed when it starts.
async function hotplug(old, now) {
  const leds = (l) => JSON.stringify(l.filter((p) => !kind(p.kind)?.module).map((p) => [p.name, p.kind, p.pins]));
  if (leds(old) !== leds(now)) return false;
  const same = (a, b) => a.name === b.name && a.kind === b.kind && JSON.stringify(a.pins) === JSON.stringify(b.pins);
  const modules = (l) => l.filter((p) => kind(p.kind)?.module);
  for (const p of modules(old)) if (!now.some((q) => same(p, q))) takeOut(p.name);
  await Promise.all(modules(now).filter((p) => !old.some((q) => same(p, q))).map(plugIn));
  return true;
}

async function boot(flash = baseFlash) {
  if (booting) return booting;
  booting = (async () => {
    await stop();
    emu = new WasmEmulator('esp32p4');
    emu.load_default_rom();
    emu.set_boot_from_rom(true);
    // The Kode Dot's 32 MB of PSRAM; the browser build's default is 16.
    try { emu.set_psram_size(32 * 1024 * 1024); } catch (e) { line(`[kode-emu] PSRAM stays at its default: ${e}`); }
    if (sdIn && sdImage) {
      try { emu.sd_attach(sdImage, 'slot=0'); } catch (e) { line(`[kode-emu] the SD card was refused: ${e}`); }
    }
    emu.load_firmware(flash);

    // The LEDs' pins, which the board hands out; the parts with a module, each in a worker.
    const leds = j3.filter((p) => !kind(p.kind)?.module).flatMap((p) => Object.values(p.pins).map(gpio));
    kd = await newBoard(leds);
    // The radio first: it is the P4 that resets it and waits for it.
    const radio = await startC5();
    pump = new CosimPump(emu, radio ? { kodedot: board, sdio: radio } : { kodedot: board });
    for (const p of j3) if (kind(p.kind)?.module) plugIn(p);
    boardOut();
    const ok = await pump.pumpUntil(() => kd.kd_registered() === 1 && Object.values(parts).every((p) => p.ready), 60000);
    if (!ok) { await stop(); setState('crashed', 'the board or a part did not attach'); return; }
    // What is held to the antennas and the battery, as the page last set them.
    applyBattery();
    if (nfc) setNfc(nfc, false);
    if (rfid) setRfid(rfid, false);
    setState('running');
    // The page's clock, the parts' states and screens, at most every 50 ms.
    // Run from the pump's own loop, after each batch: in WebKit the loop's
    // MessageChannel turns go ahead of every timer, so a setInterval here
    // would never fire while the guest is busy. The interval stays for
    // when the guest idles and the loop waits on setTimeout.
    let resets = 0, tick = 0, lastTick = 0;
    const tickNow = () => {
      if (!emu || !kd) return;
      const now = performance.now();
      if (now - lastTick < 50) return;
      lastTick = now;
      // The page's clock to the USB host, whose waits run out with no event.
      kd.kd_tick(now, Date.now() / 1000);
      boardOut();
      say({ sim_ms: Number(emu.cycles()) / (emu.cycles_per_us() * 1000) });
      if (++tick % Math.round(PART_POLL_MS / 50) === 0) {
        for (const part of Object.values(parts)) {
          part.worker.postMessage({ type: 'state' });
          if (part.screen) part.worker.postMessage({ type: 'render' });
        }
      }
    };
    pump.start(
      (text) => { for (const l of text.split('\n')) if (l) line(l.replace(/\r$/, '')); },
      (e) => { stop(); setState('crashed', String(e.message || e)); },
      { onBatch() { if (kd && kd.kd_resets() !== resets) { resets = kd.kd_resets(); } tickNow(); } },
    );
    if (usbCable) usbCommand({ cmd: 'plug' });
    ticker = setInterval(tickNow, 50);
  })();
  try { await booting; } finally { booting = null; }
}

function applyBattery() {
  if (!kd) return;
  const f = new Uint8Array([0x4b, 0x44, 0x83, 2, 0, 0, 0, battery.percent, battery.usb ? 1 : 0]);
  give(f); kd.kd_page_in(f.length); boardOut();
}

// ---- The computer on the USB cable (crates/kodedot-usb, stepped in board.wasm) ----

function usbCommand(c) {
  if (c?.cmd === 'plug') usbCable = true;
  if (c?.cmd === 'unplug') usbCable = false;
  if (!kd) return;
  const b = enc.encode(JSON.stringify(c));
  give(b);
  kd.kd_usb(b.length);
  boardOut();
}

// ---- What is held to the antennas ---------------------------------------------

function setNfc(n, echo = true) {
  nfc = n;
  if (kd) {
    if (!n) kd.kd_nfc_clear();
    else {
      const uid = enc.encode(n.uid ?? ''), text = enc.encode(n.text ?? '');
      const both = new Uint8Array(uid.length + text.length); both.set(uid); both.set(text, uid.length);
      give(both);
      if (!kd.kd_nfc(uid.length, text.length)) { line("[kode-emu] NFC: a tag's UID is 4 or 7 bytes, in hex"); nfc = null; return; }
    }
  }
  if (echo) json({ nfc: n ?? null });
}

function setRfid(hex, echo = true) {
  rfid = hex;
  if (kd) {
    if (!hex) kd.kd_rfid_clear();
    else {
      const b = enc.encode(hex); give(b);
      if (!kd.kd_rfid(b.length)) { line(`[kode-emu] RFID: "${hex}" is not an EM4100 ID (10 hex digits)`); rfid = null; return; }
    }
  }
  const id = hex ? hex.replace(/[ :-]/g, '').toUpperCase() : null;
  if (echo) json({ rfid: { em4100: id } });
}

// ---- kodeOS's mailbox ----------------------------------------------------------

// The flash with an app in app_pending, as kode-emu's write-region puts it
// there; kodeOS adopts it when it boots.
function withApp(flash, app) {
  const dv = new DataView(flash.buffer, flash.byteOffset);
  for (let i = 0x8000; i < 0x8c00; i += 32) {
    if (flash[i] !== 0xaa || flash[i + 1] !== 0x50) break;
    const name = new TextDecoder().decode(flash.subarray(i + 12, i + 28)).replace(/\0.*$/s, '');
    if (name !== 'app_pending') continue;
    const at = dv.getUint32(i + 4, true), size = dv.getUint32(i + 8, true);
    if (app.length > size - 0x1000) throw new Error(`the app is ${app.length} bytes and app_pending holds ${size - 0x1000}`);
    const out = new Uint8Array(Math.max(flash.length, at + size)).fill(0xff);
    out.set(flash); out.set(app, at);
    line(`[kode-emu] ${app.length} bytes into the mailbox (app_pending, 0x${at.toString(16)}); resetting`);
    return out;
  }
  throw new Error('the partition table has no app_pending partition, the mailbox kodeOS adopts apps from');
}

// ---- The microSD ------------------------------------------------------------------

// The card out of the slot or into it while the Kode Dot runs, as one pulls
// it on the board (esp-emu 1.4.0's sd_eject). What the firmware wrote stays
// with the card. If the emulator refuses, the Kode Dot restarts with the slot
// as it now is.
function setCard(on) {
  sdIn = on;
  json({ sd: sdIn });
  if (!emu || state !== 'running') return;
  try {
    if (on) emu.sd_attach(sdImage, 'slot=0');
    else { sdImage = emu.sd_image() ?? sdImage; emu.sd_eject(); }
  } catch (e) {
    line(`[kode-emu] the card ${on ? 'goes in' : 'comes out'}: the Kode Dot restarts with it (${e})`);
    boot();
  }
}

// ---- The page's messages -------------------------------------------------------

async function fromJson(j) {
  if ('j3' in j && Array.isArray(j.j3)) {
    const bad = j.j3.find((p) => !kind(p.kind));
    if (bad) { line(`[kode-emu] J3: no part of kind ${bad.kind}`); return; }
    const old = j3;
    j3 = j.j3;
    // The states of the parts still there stay; the others' go.
    partState = Object.fromEntries(Object.entries(partState).filter(([n]) => j3.some((p) => p.name === n)));
    json({ j3 });
    if (state === 'running') {
      let why = 'an LED is wired to the board itself';
      try { if (await hotplug(old, j3)) return; } catch (e) { why = String(e); }
      line(`[kode-emu] J3 changed: the Kode Dot restarts with it (${why})`);
      await boot();
    }
  }
  if (j.part && parts[j.part.name]) parts[j.part.name].worker.postMessage({ type: 'input', kind: String(j.part.input) });
  if ('nfc' in j) setNfc(j.nfc);
  if (j.rfid && 'em4100' in j.rfid) setRfid(j.rfid.em4100);
  if ('sd' in j) {
    const want = !!j.sd && !!sdImage;
    if (want !== sdIn) setCard(want);
  }
  if ('mic' in j) {
    mic = !!j.mic && state === 'running';
    if (kd) { kd.kd_mic(mic ? 1 : 0); boardOut(); }
  }
  if ('console_in' in j && emu) {
    // Through the device's USB serial port when one is open, as kode-emu does.
    const bytes = enc.encode(String(j.console_in) + '\n');
    give(bytes);
    const viaUsb = kd.kd_usb_console(bytes.length);
    boardOut();
    if (!viaUsb) {
      try { emu.uart_input(bytes); } catch (e) { line(`[kode-emu] console: ${e}`); }
    }
  }
  if (j.usb) usbCommand(j.usb);
  if (j.ble) {
    if (c5) c5.postMessage({ type: 'ble', cmd: j.ble });
    else line('[kode-emu] BLE: there is no Bluetooth phone: the C5 is not running');
  }
  if (j.ir?.nec) {
    const { addr, cmd } = j.ir.nec;
    const hex4 = (v) => '0x' + Number(v).toString(16).padStart(4, '0');
    if (!c5) line('[kode-emu] IR in: the infrared is on the C5, which is not running');
    else if (Number.isInteger(addr) && Number.isInteger(cmd) && addr >= 0 && addr < 65536 && cmd >= 0 && cmd < 65536) {
      c5.postMessage({ type: 'ir', addr, cmd });
      line(`[kode-emu] IR in: NEC addr=${hex4(addr)} cmd=${hex4(cmd)}`);
    }
  }
  if (j.power === 'on' && state !== 'running') await boot();
  if (j.power === 'reset' && emu) { emu.restart(); }
}

function fromPage(buf) {
  const b = new Uint8Array(buf);
  for (let i = 0; i + 7 <= b.length;) {
    if (b[i] !== 0x4b || b[i + 1] !== 0x44) { i++; continue; }
    const len = new DataView(b.buffer, b.byteOffset + i + 3, 4).getUint32(0, true);
    const f = b.subarray(i, i + 7 + len);
    if (f[2] === BATTERY && len === 2) { battery = { percent: Math.min(100, f[7]), usb: f[8] !== 0 }; json({ battery }); }
    if (f[2] === BUTTONS && len === 1) watchResetCombo(f[7]);
    if (f[2] === PICTURE) picture(f.subarray(7));
    else if (kd) { give(f); kd.kd_page_in(f.length); boardOut(); }
    i += 7 + len;
  }
}

function watchResetCombo(mask) {
  const held = (mask & RESET_COMBO) === RESET_COMBO;
  if (held && !resetCombo) resetCombo = setTimeout(() => { resetCombo = null; if (emu && state === 'running') emu.restart(); }, RESET_HOLD_MS);
  else if (!held && resetCombo) { clearTimeout(resetCombo); resetCombo = null; }
}

// A PICTURE: the webcam's JPEG for a camera part (bridge.rs show_picture).
function picture(p) {
  const n = p[0];
  const name = new TextDecoder().decode(p.subarray(1, 1 + n));
  const part = parts[name];
  if (!part || part.kind.id !== 'ov5640' || part.picturing) return;
  part.picturing = true;
  const jpeg = p.slice(1 + n);
  part.worker.postMessage({ type: 'video_in', buf: jpeg.buffer }, [jpeg.buffer]);
}

onmessage = async (ev) => {
  const m = ev.data;
  try {
    if (m.start) {
      await init();
      cfg = m.start;
      j3 = cfg.j3;
      baseFlash = new Uint8Array(await (await fetch('./fw/' + cfg.fw)).arrayBuffer());
      if (cfg.app) baseFlash = withApp(baseFlash, new Uint8Array(await (await fetch('./fw/' + cfg.app)).arrayBuffer()));
      if (cfg.sd) { sdImage = new Uint8Array(await (await fetch('./fw/' + cfg.sd)).arrayBuffer()); sdIn = true; }
      json({ battery }); json({ sd: sdIn }); json({ j3_catalogue: cfg.catalogue }); json({ j3 });
      await boot();
    } else if (m.profile && emu) {
      // Where a few seconds of wall time go: the emulator, the board, the rest.
      const proto = Object.getPrototypeOf(emu), rb = proto.run_batch, bp = board.postMessage;
      let tRun = 0, tBoard = 0, nBoard = 0;
      emu.run_batch = function (n) { const a = performance.now(); const r = rb.call(this, n); tRun += performance.now() - a; return r; };
      board.postMessage = function (b) { const a = performance.now(); bp.call(this, b); tBoard += performance.now() - a; nBoard++; };
      const t0 = performance.now(), c0 = Number(emu.cycles());
      await new Promise((ok) => setTimeout(ok, m.profile));
      const wall = performance.now() - t0, mhz = (Number(emu.cycles()) - c0) / (wall * 1000);
      delete emu.run_batch; board.postMessage = bp;
      json({ profile: { wall: Math.round(wall), run_batch: Math.round(tRun), board: Math.round(tBoard), board_msgs: nBoard, mhz: Math.round(mhz) } });
    } else if (m.page) fromPage(m.page);
    else if (m.json) await fromJson(m.json);
    else if (m.install) {
      // An app's .bin into the mailbox, and the chip reset into it.
      let ok = true, error = '';
      try {
        if (!emu || state !== 'running') throw new Error('the Kode Dot is off');
        await boot(withApp(emu.flash_state(), new Uint8Array(m.install)));
      } catch (e) { ok = false; error = String(e.message || e); }
      say({ installed: { ok, error } });
    }
  } catch (e) {
    line(`[kode-emu] ${e.stack || e}`);
  }
};
