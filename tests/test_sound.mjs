// ui/sound.js and ui/foley.js in node: what is heard of what moves. node --test tests/test_sound.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { Foley } from "../ui/foley.js";
import { Ear } from "../ui/sound.js";

const RATE = 48000, here = { pan: 0, gain: 1 };
/** @s seconds of @what, all of it told at the start. */
function heard(what, s = 0.4) {
  const f = new Foley(RATE), L = new Float32Array(RATE * s), R = new Float32Array(RATE * s);
  f.hear(what);
  for (let i = 0; i < L.length; i += 128) f.render(L.subarray(i, i + 128), R.subarray(i, i + 128));
  return { f, L, R };
}
const loud = (a) => Math.sqrt(a.reduce((sum, v) => sum + v * v, 0) / a.length);
/** How much of @a is over @hz, from 0 to 1. */
function above(a, hz) {
  const k = 1 - Math.exp(-2 * Math.PI * hz / RATE);
  let low = 0, up = 0, all = 0;
  for (const v of a) { low += (v - low) * k; up += (v - low) ** 2; all += v * v; }
  return up / all;
}
/** How much @a's loudness comes and goes 20 to 150 times a second, against how loud it is. */
function pulses(a) {
  const few = [];
  let now = 0;
  a.forEach((v, i) => { now += (Math.abs(v) - now) * (1 - Math.exp(-2 * Math.PI * 400 / RATE)); if (i % 32 === 0) few.push(now); });
  const mean = few.reduce((x, y) => x + y) / few.length;
  let sum = 0;
  for (let hz = 20; hz <= 150; hz += 5) {
    let c = 0, s = 0;
    few.forEach((v, i) => { const w = (v - mean) * (1 - Math.cos(2 * Math.PI * i / few.length)), x = 2 * Math.PI * hz * i * 32 / RATE; c += w * Math.cos(x); s += w * Math.sin(x); });
    sum += (c * c + s * s) / few.length ** 2;
  }
  return Math.sqrt(sum) / mean;
}
const motor = (speed, more) => ({ motors: [{ id: "m", kind: "motor", speed, load: 0.3, ...here, ...more }] });
const knock = (more) => ({ knocks: [{ wait: 0, speed: 0.6, kg: 0.01, mat: false, ...here, ...more }] });

test("with nothing going on there is silence", () => {
  assert.equal(loud(heard({}).L), 0);
  assert.equal(loud(heard(motor(0)).L), 0);
});

test("a motor is louder and higher the faster it turns, and stops with nothing more heard of it", () => {
  const [slow, fast] = [4, 18].map((v) => heard(motor(v), 0.24).L);
  assert.ok(loud(fast) > 1.5 * loud(slow));
  assert.ok(above(fast, 1000) > above(slow, 1000));
  assert.ok(loud(heard(motor(18), 1).L.slice(-RATE * 0.2)) < 1e-4);
});

test("two motors do not growl like an engine, which is pulses some 20 to 150 times a second", () => {
  for (const kind of ["motor", "servo"]) for (const speed of [2, 4, 7.5, 10]) {
    // As a robot's two wheels turn: nearly alike.
    const { L } = heard({ motors: [1, 1.03].map((by, i) => ({ id: i, kind, speed: speed * by, load: 0.3, ...here })) }, 0.24);
    assert.ok(pulses(L.slice(RATE * 0.04)) < 0.12, `${kind} at ${speed}`);
  }
});

test("harder is louder and brighter, and bigger is lower", () => {
  const [soft, hard, big] = [knock({ speed: 0.1 }), knock({ speed: 1.2 }), knock({ kg: 0.4 })].map((k) => heard(k).L);
  assert.ok(loud(hard) > 2 * loud(soft));
  assert.ok(above(hard, 4000) > above(soft, 4000));
  assert.ok(above(big, 1500) < above(heard(knock()).L, 1500));
});

test("it comes from where it is seen, when it is seen, and dies away", () => {
  const { L, R, f } = heard(knock({ pan: 0.7, wait: 0.1 }), 1);
  assert.ok(loud(R) > 1.5 * loud(L));
  assert.equal(loud(R.slice(0, RATE * 0.099)), 0);
  assert.ok(loud(R.slice(-RATE * 0.2)) < 1e-4);
  assert.equal(f.hits.length, 0);
});

test("a tower coming down does not break up, and off is off", () => {
  const all = { knocks: Array.from({ length: 48 }, (_, i) => knock({ speed: 2, kg: 0.3, wait: i / 1000 }).knocks[0]) };
  const { L } = heard(all);
  assert.ok(L.every((v) => Math.abs(v) <= 1));
  assert.ok(loud(heard({ ...motor(18), on: false }).L.slice(-RATE * 0.1)) < 1e-4);
});

// A servo, a motor and two loose cubes; the second geom is the table.
const about = {
  bodies: [{ parent: 0, mass: 0 }, { parent: 0, mass: 0.1 }, { parent: 1, mass: 0.02 }, { parent: 0, mass: 0.008 }],
  geoms: [{ body: 0, kind: "plane" }, { body: 2, kind: "box" }, { body: 3, kind: "box" }],
  servos: [{ part: "servo", moves: 2 }], motors: [{ part: "tt-motor", moves: 2 }],
};
const poses = (ms, angle, turns, knocks = []) => ({ ms, v: Float32Array.from([...Array(4 * 7).fill(0), angle, angle, 0.06, turns, 0.2, ...knocks]) });

test("an ear works out how fast each turns, and not from a jump", () => {
  const ear = new Ear(about, () => here), of = (p) => ear.hear(p).motors.map((m) => m.speed);
  assert.deepEqual(of(poses(0, 0, 5)), []);
  const [servo, tt] = of(poses(15, 0.06, -5));
  assert.ok(Math.abs(servo - 4) < 0.01 && tt === 5);
  assert.deepEqual(of(poses(30, 1.5, 0)), [0, 0]);   // put there
  assert.deepEqual(of(poses(5, 0, 0)), []);          // started again
});

test("what sounds is the lighter of two, with all that is joined to it", () => {
  const ear = new Ear(about, ([x]) => ({ pan: x, gain: 1 }));
  ear.hear(poses(0, 0, 0));
  const { knocks } = ear.hear(poses(15, 0, 0, [4, 1, 2, 0.5, 0.25, 0, 0, 14, 1, 0, 0.3, 0, 0, 0]));
  assert.deepEqual(knocks.map((k) => [+k.kg.toFixed(3), k.mat, k.speed.toFixed(1), k.pan]), [[0.008, false, "0.5", 0.25], [0.12, true, "0.3", 0]]);
  assert.ok(Math.abs(knocks[0].wait - 0.03) < 1e-6);
});
