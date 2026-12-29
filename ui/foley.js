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
 * How each kind of motor sounds: `note`, in Hz, is what it sings at `full`
 * speed (rad/s of its shaft), where a small gearbox does, as its teeth meet;
 * `hiss`, its brushes and what rubs, at `air` Hz; `box`, what its case rings
 * at, broadly, so that no note sticks out; `round`, how much louder and softer
 * it goes as a wheel a little off its middle turns, which gives it a rhythm.
 *
 * It is made to be liked more than measured. What an ear takes for a petrol
 * engine is a row of pulses some 20 to 150 times a second, so there is nothing
 * so low, and its note goes down less than its speed.
 */
const MOTORS = {
  // A yellow TT motor: a brushed motor in a loose plastic gearbox.
  motor: { full: 21, note: 860, hiss: 1.3, air: 2600, box: [[520, 0.7, 1], [1150, 0.9, 0.75], [2300, 0.8, 0.3]], round: 0.16, loud: 0.17 },
  // A micro servo: smaller and tighter, so higher and cleaner.
  servo: { full: 10, note: 1250, hiss: 0.9, air: 3400, box: [[760, 0.8, 0.9], [1500, 0.9, 0.8], [3000, 0.9, 0.25]], round: 0.08, loud: 0.14 },
};
/** Where its note starts from, of the one at full speed, and how it rises from there. */
const FROM = 0.38;
const rises = (much) => FROM + (1 - FROM) * Math.pow(much, 0.8);
/** The harmonics of its note, and how loud: few, as plastic is soft. */
const HARMONICS = [[1, 1], [2, 0.26], [3, 0.1]];
/** Two of them at once are a chord, however alike they turn: in unison they would beat, and growl. */
const CHORD = [1, 1.5, 1.25, 1.75];
/** What changes slowly is worked out once in so many samples. */
const EVERY = 32;
const SINE = Float32Array.from({ length: 2049 }, (_, i) => Math.sin(TAU * i / 2048));
const sine = (p) => { const x = (p % 1) * 2048, i = x | 0; return SINE[i] + (SINE[i + 1] - SINE[i]) * (x - i); };

class Motor {
  constructor(rate, kind, nth) {
    Object.assign(this, { rate, kind: MOTORS[kind], noise: noise(nth * 7919 + 17), speed: 0, load: 0, level: 0, to: { speed: 0, load: 0, pan: 0, gain: 1 } });
    this.tune = CHORD[(nth - 1) % CHORD.length];
    // The higher of the two, softer.
    this.soft = Math.pow(this.tune, -0.8);
    this.at = this.shaft = this.wheel = 0;
    this.wander = this.l = this.r = 0;
    this.box = this.kind.box.map(([hz, q, g]) => [new Band(rate, hz, q), g]);
    this.hiss = new Band(rate, this.kind.air, 0.6);
  }

  add(L, R) {
    const { full, note, hiss, round, loud } = this.kind, { to, rate, box } = this;
    if (to.speed < 0.02 && this.level < 1e-5) { this.speed = this.level = this.l = this.r = 0; return; }
    const over = (s) => 1 - Math.exp(-EVERY / (s * rate)), k = over(0.03), [l, r] = sides(to.pan, to.gain);
    // It comes in quickly and goes out softly, and its note goes down with it.
    const want = Math.pow(Math.min(1.2, to.speed / full), 0.85) * Math.min(1, to.speed / full * 12), fade = over(want > this.level ? 0.02 : 0.06);
    for (let from = 0; from < L.length; from += EVERY) {
      this.speed += (to.speed - this.speed) * k;
      this.level += (want - this.level) * fade;
      this.load += (to.load - this.load) * k;
      this.wander += (this.noise() - this.wander) * 0.004;   // its speed is never quite the same
      this.shaft = (this.shaft + this.speed / TAU * EVERY / rate) % 1;
      this.wheel = (this.wheel + this.speed / TAU * 2.6 * EVERY / rate) % 1;
      const much = Math.min(1.2, this.speed / full), goes = 0.6 * sine(this.shaft) + 0.4 * sine(this.wheel);
      const step = note * this.tune * rises(much) * (1 + 0.004 * goes + 0.12 * this.wander) / rate;
      const out = loud * this.soft * this.level * (1 + round * goes) * (0.85 + 0.3 * this.load), rub = hiss * (0.35 + much), bright = 0.7 + this.load;
      const end = Math.min(EVERY, L.length - from), dl = (out * l - this.l) / end, dr = (out * r - this.r) / end;
      for (let i = from; i < from + end; i++) {
        this.at = (this.at + step) % 1;
        let s = this.hiss.run(this.noise()) * rub, y = 0;
        for (const [h, g] of HARMONICS) s += sine(this.at * h) * (h > 1 ? g * bright : g);
        for (const [f, g] of box) y += f.run(s) * g;
        this.l += dl; this.r += dr;
        L[i] += y * this.l; R[i] += y * this.r;
      }
    }
  }
}

/** What a small block of plastic or wood rings at when it is hit, by its lowest, and how loud. */
const RINGS = [[1, 1], [2.27, 0.42], [3.61, 0.2], [5.18, 0.09]];
/** How many times each of them swings before it dies: the higher, the sooner, which is what sounds as wood and not as metal. */
const SWINGS = 11;

/** A hit: each of @rings (its pitch by @hz, how loud, how long by @long) a sine that dies, set off by a push that is shorter the harder it is. */
class Hit {
  constructor(rate, { wait = 0, hz, rings, long, loud, push, pan = 0, gain = 1 }) {
    this.wait = Math.max(0, Math.round(wait * rate));
    this.push = Math.max(3, Math.round(push * rate));
    this.i = 0;
    this.end = Math.round(rate * long * 7) + this.push;
    [this.l, this.r] = sides(pan, gain * loud);
    this.rings = rings.filter(([f]) => hz * f < rate * 0.42).map(([f, g, t = 1 / f]) => {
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
      this.is += ((this.left-- > 0 ? this.to : 0) - this.is) * 0.002;
      this.p = (this.p + 175 / this.rate) % 1;
      const s = Math.sin(TAU * this.p), out = 0.14 * this.is * (s + 0.2 * Math.sin(2 * TAU * this.p) + 0.05 * Math.sin(3 * TAU * this.p));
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
      L[i] = dry + 0.11 * (w + y); R[i] = wet + 0.11 * (x + z);
    }
  }
}

export class Foley {
  constructor(rate) {
    Object.assign(this, { rate, motors: new Map(), hits: [], buzz: new Buzz(rate), room: new Room(rate), noise: noise(4711), heard: 0, on: 1, is: 1 });
  }

  /** What sound.js says: `{motors, knocks, click, buzz, on}`, any of them. */
  hear(m) {
    if (m.motors) {
      this.heard = 0;
      for (const { id, kind, ...to } of m.motors) {
        if (!this.motors.has(id)) this.motors.set(id, new Motor(this.rate, kind, [...this.motors.values()].filter((o) => o.kind === MOTORS[kind]).length + 1));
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
    const hard = Math.min(1, speed / 1.2), size = Math.cbrt(Math.max(0.001, kg) / 0.01), loud = 0.62 * Math.pow(hard, 0.75) * Math.min(1.4, Math.pow(size, 0.5));
    const push = (0.0014 - 0.0009 * Math.sqrt(hard)) * Math.min(2, Math.max(0.7, Math.sqrt(size)));
    // Never twice the same: each hit is on another spot of it.
    const other = (by) => 1 + by * this.noise(), rings = RINGS.map(([f, g], i) => [f, g * other(i ? 0.5 : 0.1)]);
    // The smaller, the higher; on the mat, which gives, it rings less and thuds.
    const hz = Math.min(2600, Math.max(260, 980 / size * tone * other(0.02))), long = SWINGS / hz * (mat ? 0.7 : 1);
    this.hit({ wait, hz, rings, long, loud: loud * (mat ? 0.6 : 0.8), push: push * (mat ? 1.6 : 1), pan, gain });
    if (mat) this.hit({ wait, hz: Math.min(230, Math.max(90, 170 / Math.sqrt(size))) * other(0.03), rings: [[1, 1], [1.6, 0.35]], long: 0.03, loud: loud * 0.8, push: 0.004, pan, gain });
  }

  /** A button of the Kode Dot, down or up: a small dry click over a round, low body, and the way back lighter and higher. */
  click({ down, tone = 1, pan, gain }) {
    const t = tone * (1 + 0.015 * this.noise());
    this.hit({ hz: (down ? 1500 : 2050) * t, rings: [[1, 1, 1], [2.3, 0.3, 0.6]], long: 0.0032, loud: down ? 0.2 : 0.12, push: 0.0004, pan, gain });
    this.hit({ hz: (down ? 290 : 430) * t, rings: [[1, 1, 1], [2.1, 0.25, 0.5]], long: down ? 0.013 : 0.007, loud: down ? 0.34 : 0.13, push: 0.0014, pan, gain });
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
