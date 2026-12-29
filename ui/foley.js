// What the table sounds like, worked out sample by sample: no recordings, so
// each knock is of what hits, as hard as it hits, and a motor sings as fast as
// it turns. It runs in the browser's audio thread (sound.js says what happens),
// and in node, to be tried: `new Foley(48000).render(left, right)`.

const TAU = 2 * Math.PI;
/** With nothing heard about them for this long, motors stand still: the Kode Dot is off, or the line is lost. */
const LOST_S = 0.25;
const MOST_RINGING = 40;

/** Noise, the same each time. */
function noise(seed) {
  let s = seed | 0 || 1;
  return () => { s ^= s << 13; s ^= s >>> 17; s ^= s << 5; return s / 2147483648; };
}

/** Lets through what is around @hz, and rings a little there. */
class Band {
  constructor(rate, hz, q) {
    const w = TAU * Math.min(hz, rate * 0.45) / rate, a = Math.sin(w) / (2 * q);
    this.b = a / (1 + a); this.c = -2 * Math.cos(w) / (1 + a); this.d = (1 - a) / (1 + a);
    this.x1 = this.x2 = this.y1 = this.y2 = 0;
  }
  run(x) {
    const y = this.b * (x - this.x2) - this.c * this.y1 - this.d * this.y2;
    this.x2 = this.x1; this.x1 = x; this.y2 = this.y1; this.y1 = y;
    return y;
  }
}

/** Left and right of something at @pan, from -1 to 1. */
const sides = (pan, gain) => { const a = (Math.max(-1, Math.min(1, pan)) + 1) * Math.PI / 4; return [Math.cos(a) * gain * Math.SQRT2, Math.sin(a) * gain * Math.SQRT2]; };

/**
 * How each kind of motor sounds: `turns`, of the little motor inside for each
 * of its shaft; `wheels`, how many times a turn of it each pair of gears
 * meets, and how loud; `hiss`, their rubbing; `box`, what the case rings at.
 */
const MOTORS = {
  // A yellow TT motor, 1:48: a brushed motor in a loose plastic gearbox.
  motor: { full: 21, turns: 48, wheels: [[1, 0.5], [3.02, 0.3], [8, 0.42], [2.18, 0.35]], hiss: 0.55, rattle: 2.18, box: [[620, 2.2, 1], [1550, 3, 0.7], [3300, 2, 0.35]], loud: 0.5 },
  // A micro servo: smaller, faster and tighter, so higher.
  servo: { full: 10, turns: 260, wheels: [[1, 0.45], [2, 0.3], [6.01, 0.4], [9.97, 0.16]], hiss: 0.4, rattle: 1, box: [[950, 2, 0.8], [2300, 3, 1], [5200, 2.5, 0.4]], loud: 0.42 },
};

class Motor {
  constructor(rate, kind, seed) {
    Object.assign(this, { rate, kind: MOTORS[kind], noise: noise(seed * 7919 + 17), speed: 0, load: 0, to: { speed: 0, load: 0, pan: 0, gain: 1 } });
    // No two motors are the same: together they beat a little.
    this.tune = 1 + 0.035 * this.noise();
    this.at = this.kind.wheels.map(() => Math.abs(this.noise()));
    this.turned = 0;
    this.wander = 0;
    this.box = this.kind.box.map(([hz, q, g]) => [new Band(rate, hz * (1 + 0.04 * this.noise()), q), g]);
    this.hiss = new Band(rate, kind === "servo" ? 4200 : 2400, 0.8);
    this.l = this.r = 0;
  }

  add(L, R) {
    const { full, turns, wheels, hiss, rattle, loud } = this.kind, { to, rate } = this;
    if (to.speed < 0.02 && this.speed < 0.02) { this.speed = 0; return; }
    // It has a weight: it does not change speed at once.
    const k = 1 - Math.exp(-1 / (0.018 * rate)), [l, r] = sides(to.pan, to.gain);
    for (let i = 0; i < L.length; i++) {
      this.speed += (to.speed - this.speed) * k;
      this.load += (to.load - this.load) * k;
      this.l += (l - this.l) * k; this.r += (r - this.r) * k;
      this.wander += (this.noise() - this.wander) * 0.0006;
      const much = Math.min(1.3, this.speed / full), hz = this.speed / TAU * turns * this.tune * (1 + this.wander * 0.5), step = hz / rate;
      let s = 0;
      for (let w = 0; w < wheels.length; w++) {
        const by = step * wheels[w][0], p = this.at[w] = (this.at[w] + by) % 1;
        // A tooth meets the next sharply and leaves it slowly; past what can be heard it is not there.
        if (by < 0.25) s += (p < 0.12 ? p / 0.06 - 1 : 1 - (p - 0.12) / 0.44) * wheels[w][1];
      }
      this.turned = (this.turned + step * rattle * 0.25) % 1;
      s += this.hiss.run(this.noise()) * hiss * (1 + 3 * much) * (0.45 + 0.55 * Math.sin(TAU * this.turned) ** 2);
      let out = 0.12 * s;
      for (const [b, g] of this.box) out += b.run(s) * g;
      // From still it starts softly; under a load it growls.
      out *= loud * Math.pow(much, 0.75) * Math.min(1, much * 8) * (0.7 + 0.5 * this.load);
      L[i] += out * this.l; R[i] += out * this.r;
    }
  }
}

/** What a small hard thing rings at when it is hit, by its lowest: a block of plastic or of wood; how loud, and how long. */
const RINGS = [[1, 1, 1], [1.83, 0.7, 0.75], [2.71, 0.5, 0.55], [3.94, 0.33, 0.4], [5.32, 0.2, 0.3]];
const CLICK = [[1, 0.8, 1], [1.62, 1, 0.8], [2.9, 0.5, 0.6]];

/** A hit: each of @rings a sine that dies, set off by a push that is shorter the harder it is. */
class Hit {
  constructor(rate, { wait = 0, hz, rings, long, loud, push, pan = 0, gain = 1 }) {
    this.wait = Math.max(0, Math.round(wait * rate));
    this.push = Math.max(3, Math.round(push * rate));
    this.i = 0;
    this.end = Math.round(rate * long * 7) + this.push;
    [this.l, this.r] = sides(pan, gain * loud);
    this.rings = rings.filter(([f]) => hz * f < rate * 0.42).map(([f, g, t]) => {
      const w = TAU * hz * f / rate, d = Math.exp(-1 / (long * t * rate));
      return { a: 2 * d * Math.cos(w), b: d * d, in: g * Math.sin(w), y1: 0, y2: 0 };
    });
  }

  /** False: it is over. */
  add(L, R) {
    let i = 0;
    if (this.wait > 0) { i = Math.min(this.wait, L.length); this.wait -= i; }
    for (; i < L.length; i++, this.i++) {
      // The push, of the same strength however long it is.
      const x = this.i < this.push ? (1 - Math.cos(TAU * (this.i + 0.5) / this.push)) / this.push : 0;
      let s = 0;
      for (const r of this.rings) {
        const y = r.a * r.y1 - r.b * r.y2 + r.in * x;
        r.y2 = r.y1; r.y1 = y;
        s += y;
      }
      L[i] += s * this.l; R[i] += s * this.r;
    }
    return this.i < this.end;
  }
}

/** The motor in the Kode Dot that shakes it. */
class Buzz {
  constructor(rate) { Object.assign(this, { rate, left: 0, to: 0, is: 0, p: 0, l: 1, r: 1 }); }
  start({ strength, s, pan, gain }) { this.to = strength; this.left = Math.round(s * this.rate); [this.l, this.r] = sides(pan, gain); }
  add(L, R) {
    if (this.left <= 0 && this.is < 1e-4) return;
    for (let i = 0; i < L.length; i++) {
      this.is += ((this.left-- > 0 ? this.to : 0) - this.is) * 0.004;
      this.p = (this.p + 175 / this.rate) % 1;
      const s = Math.sin(TAU * this.p), out = 0.16 * this.is * (s + 0.35 * s * s * s + 0.12 * Math.sin(3 * TAU * this.p));
      L[i] += out * this.l; R[i] += out * this.r;
    }
  }
}

/** A small room: a few late, soft copies of it all, so that nothing sounds inside the head. */
class Room {
  constructor(rate) {
    this.lines = [0.0113, 0.0167, 0.0229, 0.0297].map((s) => ({ b: new Float32Array(Math.round(s * rate)), i: 0, low: 0 }));
  }
  add(L, R) {
    const [a, b, c, d] = this.lines, take = (l) => { l.low += (l.b[l.i] - l.low) * 0.42; return l.low; }, put = (l, v) => { l.b[l.i] = Math.abs(v) < 1e-9 ? 0 : v; l.i = (l.i + 1) % l.b.length; };
    for (let i = 0; i < L.length; i++) {
      const w = take(a), x = take(b), y = take(c), z = take(d), k = 0.5 * 0.72, dry = L[i], wet = R[i];
      put(a, dry + k * (w + x + y + z)); put(b, wet + k * (w - x + y - z));
      put(c, dry + k * (w + x - y - z)); put(d, wet + k * (w - x - y + z));
      L[i] = dry + 0.16 * (w + y); R[i] = wet + 0.16 * (x + z);
    }
  }
}

export class Foley {
  constructor(rate) {
    Object.assign(this, { rate, motors: new Map(), hits: [], buzz: new Buzz(rate), room: new Room(rate), heard: 0, on: 1, is: 1 });
  }

  /** What sound.js says: `{motors, knocks, click, buzz, on}`, any of them. */
  hear(m) {
    if (m.motors) {
      this.heard = 0;
      for (const { id, kind, ...to } of m.motors) {
        if (!this.motors.has(id)) this.motors.set(id, new Motor(this.rate, kind, this.motors.size + 1));
        this.motors.get(id).to = to;
      }
    }
    for (const k of m.knocks ?? []) this.knock(k);
    if (m.click) this.click(m.click);
    if (m.buzz) this.buzz.start(m.buzz);
    if ("on" in m) this.on = m.on ? 1 : 0;
  }

  /** Something of @kg hit at @speed m/s, on the mat or on something as hard; @tone, its own, around 1. */
  knock({ wait, speed, kg, mat, tone = 1, pan, gain }) {
    const hard = Math.min(1, speed / 1.2), size = Math.cbrt(Math.max(0.001, kg) / 0.01), loud = 0.5 * Math.pow(hard, 0.8) * Math.min(1.5, Math.pow(size, 0.6));
    const push = (0.0011 - 0.0008 * Math.sqrt(hard)) * Math.min(2, Math.max(0.6, Math.sqrt(size)));
    // The smaller, the higher; on the mat, which gives, it rings less and thuds.
    const hz = Math.min(4200, Math.max(320, 1500 / size * tone));
    this.hit({ wait, hz, rings: RINGS, long: (mat ? 0.011 : 0.02) * Math.min(1.8, Math.sqrt(size)), loud: loud * (mat ? 0.55 : 0.8), push: push * (mat ? 1.7 : 1), pan, gain });
    if (mat) this.hit({ wait, hz: Math.min(260, Math.max(85, 190 / Math.sqrt(size))), rings: [[1, 1, 1], [1.7, 0.4, 0.6]], long: 0.022, loud: loud * 0.9, push: 0.003, pan, gain });
  }

  /** A button of the Kode Dot, down or up. */
  click({ down, tone = 1, pan, gain }) {
    this.hit({ hz: (down ? 2300 : 2900) * tone, rings: CLICK, long: 0.0035, loud: down ? 0.2 : 0.11, push: 0.00016, pan, gain });
    if (down) this.hit({ hz: 420 * tone, rings: [[1, 1, 1]], long: 0.007, loud: 0.13, push: 0.0009, pan, gain });
  }

  hit(h) {
    if (this.hits.length >= MOST_RINGING) this.hits.shift();
    this.hits.push(new Hit(this.rate, h));
  }

  /** The next samples, over what @L and @R had. */
  render(L, R) {
    L.fill(0); R.fill(0);
    this.heard += L.length / this.rate;
    if (this.heard > LOST_S) for (const m of this.motors.values()) m.to = { ...m.to, speed: 0 };
    for (const m of this.motors.values()) m.add(L, R);
    this.hits = this.hits.filter((h) => h.add(L, R));
    this.buzz.add(L, R);
    this.room.add(L, R);
    for (let i = 0; i < L.length; i++) {
      this.is += (this.on - this.is) * 0.002;
      // However much happens at once, it never breaks up.
      L[i] = Math.tanh(L[i] * this.is); R[i] = Math.tanh(R[i] * this.is);
    }
  }
}

if (globalThis.registerProcessor) {
  registerProcessor("kode-foley", class extends AudioWorkletProcessor {
    constructor() {
      super();
      this.foley = new Foley(sampleRate);
      this.port.onmessage = (m) => this.foley.hear(m.data);
    }
    process(_, [[L, R]]) { this.foley.render(L, R ?? L); return true; }
  });
}
