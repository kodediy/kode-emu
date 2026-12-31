// The line to kode-emu: its WebSocket, what it says as events, and what the
// window asks of it. Frames are 'K' 'D', a type, a u32 length and the payload
// (crates/kodedot-board/src/proto.rs); JSON carries the rest.

const T = { SCREEN: 0x10, PANEL: 0x11, LED: 0x20, HAPTIC: 0x21, SOUND: 0x30, MIC_ON: 0x31, MIC_OFF: 0x32, POSES: 0x50, TOUCH: 0x80, BUTTONS: 0x81, HEARS: 0x82, BATTERY: 0x83, MOTION: 0x8D, MOVE: 0x8F };
const BUTTON = { top: 1, bottom: 2, left: 4, right: 8, up: 16, down: 32 };
export const SCREEN = { w: 410, h: 502 };
/** What a "poses" is, in order: seven numbers a body, three a servo, two a motor, and seven for each knock (kode-physics' poses() and knocks()). */
export const POSE = 7, SERVO = 3, MOTOR = 2, KNOCK = 7;
/** A press or a touch lasts at least this long, as a finger's does: the firmware samples and debounces. */
const LEAST_MS = 80;

export class Link extends EventTarget {
  constructor(url) {
    super();
    this.url = url;
    this.buttons = 0;
    this.pressed = {};
  }

  say(what, detail) { this.dispatchEvent(new CustomEvent(what, { detail })); }
  on(what, f) { this.addEventListener(what, (e) => f(e.detail)); return this; }

  /** Once whoever listens does: what a page has to know comes as it joins. */
  connect() {
    const ws = this.ws = new WebSocket(this.url);
    ws.binaryType = "arraybuffer";
    ws.onmessage = (m) => (typeof m.data === "string" ? this.json(JSON.parse(m.data)) : this.frames(m.data));
    ws.onclose = () => { this.say("state", { state: "lost" }); setTimeout(() => this.connect(), 1000); };
  }

  json(j) {
    if ("state" in j) this.say("state", { state: j.state, detail: j.detail });
    for (const k of ["console", "battery", "sd", "j3", "j3_catalogue", "part_state", "part_render", "look", "show", "language", "try", "ais", "nfc", "rfid", "ir", "crash"]) if (k in j) this.say(k, j[k]);
  }

  frames(buf) {
    const v = new DataView(buf);
    for (let i = 0; i + 7 <= buf.byteLength;) {
      const type = v.getUint8(i + 2), len = v.getUint32(i + 3, true), at = i + 7;
      if (at + len > buf.byteLength) return;
      i = at + len;
      if (type === T.SCREEN) this.say("screen", { x: v.getUint16(at, true), y: v.getUint16(at + 2, true), w: v.getUint16(at + 4, true), h: v.getUint16(at + 6, true), px: new Uint8Array(buf, at + 8, len - 8) });
      else if (type === T.PANEL) this.say("panel", { on: v.getUint8(at) !== 0, brightness: v.getUint8(at + 1) });
      else if (type === T.LED) this.say("led", [0, 2, 4].map((i) => v.getUint16(at + i, true)));   // red, green, blue: microamperes
      else if (type === T.HAPTIC) this.say("haptic", { strength: v.getUint8(at), ms: v.getUint16(at + 1, true) });
      else if (type === T.SOUND) this.say("sound", { rate: v.getUint32(at, true), ch: v.getUint8(at + 4), s: new Int16Array(buf.slice(at + 5, at + len)) });
      else if (type === T.MIC_ON) this.say("mic", { on: true, rate: v.getUint32(at, true) });
      else if (type === T.MIC_OFF) this.say("mic", { on: false });
      else if (type === T.POSES) this.say("poses", { ms: v.getFloat64(at, true), v: new Float32Array(buf.slice(at + 8, at + len)) });
    }
  }

  send(what) { if (this.ws.readyState === WebSocket.OPEN) this.ws.send(what); }
  ask(j) { this.send(JSON.stringify(j)); }
  frame(type, payload) {
    const out = new Uint8Array(7 + payload.length);
    out.set([0x4b, 0x44, type]);
    new DataView(out.buffer).setUint32(3, payload.length, true);
    out.set(payload, 7);
    this.send(out);
  }

  /** A finger on the glass at (@x, @y), its pixels, or off it. */
  touch(down, x, y) {
    clearTimeout(this.lift);
    if (down && !this.finger) this.finger = performance.now();
    if (!down) {
      const left = LEAST_MS - (performance.now() - this.finger);
      if (left > 0) { this.lift = setTimeout(() => this.touch(false, x, y), left); return; }
      this.finger = 0;
    }
    const p = new Uint8Array(5), v = new DataView(p.buffer);
    p[0] = down ? 1 : 0;
    v.setUint16(1, Math.round(Math.min(SCREEN.w - 1, Math.max(0, x))), true);
    v.setUint16(3, Math.round(Math.min(SCREEN.h - 1, Math.max(0, y))), true);
    this.frame(T.TOUCH, p);
  }

  button(name, down) {
    const held = this.pressed[name] ??= { at: 0, later: 0 };
    clearTimeout(held.later);
    if (down) held.at = performance.now();
    else {
      const left = LEAST_MS - (performance.now() - held.at);
      if (left > 0) { held.later = setTimeout(() => this.button(name, false), left); return; }
    }
    const next = down ? this.buttons | BUTTON[name] : this.buttons & ~BUTTON[name];
    if (next === this.buttons) return;
    this.buttons = next;
    this.say("button", { name, down });
    this.frame(T.BUTTONS, new Uint8Array([next]));
  }

  /** What the computer's microphone hears, at the rate it was asked for. */
  hears(pcm) { this.frame(T.HEARS, pcm); }
  battery(percent, usb) { this.frame(T.BATTERY, new Uint8Array([percent, usb ? 1 : 0])); }

  /** A knock on its glass; two in a row are a double one. */
  knock() { this.frame(T.MOVE, new Uint8Array([0, 0, 1])); }

  /**
   * What the board's motion chips measure, tilted @pitch and @roll degrees and
   * shaken @shake (0 to 1): milli-g, milli-degrees a second, milligauss in the
   * board's axes (x right, y up the screen, z out of it), and 25.0 degrees.
   */
  motion(pitch, roll, shake = 0) {
    const p = pitch * Math.PI / 180, r = roll * Math.PI / 180;
    const turned = ([, n, u]) => {   // the world's north and up, in the board's axes
      const y = Math.cos(p) * n + Math.sin(p) * u, z = -Math.sin(p) * n + Math.cos(p) * u;
      return [-Math.sin(r) * z, y, Math.cos(r) * z];
    };
    const s = performance.now() / 1000 * 2 * Math.PI * 6;
    const acc = turned([0, 0, 1000]).map((a, i) => a + 2000 * shake * Math.sin(s + i * 2.1));
    const gyro = [0, 1, 2].map((i) => 400000 * shake * Math.cos(s * 1.3 + i * 1.7));
    const out = new DataView(new ArrayBuffer(40));
    [...acc, ...gyro, ...turned([0, 250, -380]), 250].forEach((x, i) => out.setInt32(4 * i, Math.round(x), true));
    this.frame(T.MOTION, new Uint8Array(out.buffer));
  }
}
