// What is heard, through the computer's speaker: the Kode Dot's own, and what
// happens on the table, which foley.js makes from what Ear hears.

import { KNOCK, MOTOR, POSE, SERVO } from "./link.js";

/** What is seen is this far behind what is heard about it (world.js), and so is its sound. */
const BEHIND_S = 0.034;
/** Faster than this, in rad/s, no servo turns: it was put there. */
const JUMP = 25;
/** Opened by kode-emu for its pictures alone: nobody is there to hear it. */
const UNSEEN = globalThis.location && new URLSearchParams(location.search).has("unseen");

/** Makes, of where everything is, what foley.js needs: how fast each motor turns, and what hit what. */
export class Ear {
  /** @about, the scene, as GET /api/scene gives it; @where gives, for a place on it in metres, how far to a side it is seen (-1 to 1) and how near (1, as usual). */
  constructor(about, where) {
    Object.assign(this, { about, where, last: null });
    const root = (i) => { while (about.bodies[i].parent > 0) i = about.bodies[i].parent; return i; };
    // What hits is all that is joined to it.
    this.kg = about.bodies.map((_, i) => about.bodies.reduce((sum, b, j) => sum + (i > 0 && j > 0 && root(j) === root(i) ? b.mass : 0), 0));
  }

  hear({ ms, v }) {
    const { bodies, geoms, servos, motors } = this.about, last = this.last, s = (ms - last?.ms) / 1000;
    const from = bodies.length * POSE, then = from + servos.length * SERVO, knocks = then + motors.length * MOTOR;
    const at = (body) => this.where([...v.slice(body * POSE, body * POSE + 3)]);
    this.last = { ms, v };
    const out = { motors: [], knocks: [] };
    if (!(s > 0 && s < 0.2)) return out;   // the first, or another start
    servos.forEach(({ part, moves }, i) => {
      const k = from + i * SERVO + 1, speed = Math.abs(v[k] - last.v[k]) / s;
      out.motors.push({ id: part, kind: "servo", speed: speed < 0.06 || speed > JUMP ? 0 : speed, load: Math.min(1, Math.abs(v[k + 1]) / 0.12), ...at(moves) });
    });
    motors.forEach(({ part, moves }, i) => {
      const k = then + i * MOTOR, speed = Math.abs(v[k]);
      out.motors.push({ id: part, kind: "motor", speed: speed < 0.1 ? 0 : speed, load: Math.min(1, Math.abs(v[k + 1]) / 0.4), ...at(moves) });
    });
    for (let k = knocks; k + KNOCK <= v.length; k += KNOCK) {
      const [ago, a, b, speed, ...place] = v.slice(k, k + KNOCK), hit = [geoms[a], geoms[b]];
      // The lighter one is what sounds, each at its own pitch; only the table itself is soft.
      const [it] = hit.map((g) => g.body).filter((i) => i > 0).sort((i, j) => this.kg[i] - this.kg[j]);
      if (it === undefined) continue;
      out.knocks.push({ wait: Math.max(0, BEHIND_S - ago / 1000), speed, kg: this.kg[it], mat: hit.some((g) => g.kind === "plane"), tone: 1 + 0.16 * Math.sin(it * 2.4), ...this.where(place) });
    }
    return out;
  }
}

export class Sound {
  constructor(link) {
    this.link = link;
    this.is = true;
    if (UNSEEN) return;
    link.on("sound", ({ rate, ch, s }) => { if (this.on) this.speaker?.port.postMessage({ rate, ch, s }, [s.buffer]); });
    // Most browsers let a page make no sound before the person has touched it.
    const start = () => this.start().catch((e) => console.warn(`no sound: ${e.message ?? e}`));
    for (const e of ["pointerdown", "keydown"]) addEventListener(e, start, { once: true, capture: true });
  }

  /** The table's sounds too: @world's, and the Kode Dot's @dot, as they are seen on @stage. */
  follow(stage, dot, world) {
    if (UNSEEN) return;
    const seen = (p) => {   // a place on the page's table, in its millimetres
      const { x } = stage.onPage(p), far = stage.camera.position.distanceTo(p);
      return { pan: Math.max(-1, Math.min(1, (x / stage.host.clientWidth * 2 - 1) * 0.7)), gain: Math.min(1.3, Math.max(0.45, 700 / far)) };
    };
    const ear = world && new Ear(world.about, ([x, y, z]) => seen(dot.group.position.clone().set(x, y, z).applyMatrix4(world.group.matrixWorld)));
    if (ear) this.link.on("poses", (p) => {
      const what = ear.hear(p);
      if (what.motors.length || what.knocks.length) this.tell(what);
    });
    const here = () => seen(dot.group.position);
    this.link.on("button", ({ name, down }) => this.tell({ click: { down, tone: name === "top" || name === "bottom" ? 1 : 0.82, ...here() } }));
    this.link.on("haptic", ({ strength, ms }) => this.tell({ buzz: { strength: strength / 255, s: strength ? Math.max(ms, 30) / 1000 : 0, ...here() } }));
  }

  tell(what) { this.table?.port.postMessage(what); }

  get on() { return this.is; }
  set on(on) {
    this.is = on;
    this.tell({ on });
  }
  /** As the person chooses: kode-emu keeps it for the next time. */
  choose(on) {
    this.on = on;
    fetch("../api/sound", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ on }) }).catch(() => { /* it is so this time */ });
  }

  async start() {
    this.ac ??= new AudioContext({ sampleRate: 48000 });
    await Promise.all(["../audio-worklet.js", "foley.js"].map((f) => this.ac.audioWorklet.addModule(f)));
    const node = (name) => { const n = new AudioWorkletNode(this.ac, name, { numberOfInputs: 0, outputChannelCount: [2] }); n.connect(this.ac.destination); return n; };
    [this.speaker, this.table] = [node("kode-speaker"), node("kode-foley")];
    this.tell({ on: this.is });
    await this.ac.resume();
  }
}
