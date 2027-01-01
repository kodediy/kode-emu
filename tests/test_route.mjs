// ui/route.js in node: where the wires go. node --test tests/test_route.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { crossings, even, hang, inside, knots, long, route, strands } from "../ui/route.js";

/** A box's six sides, or those not in @open, as a mesh. */
function box([x0, y0, z0], [x1, y1, z1], open = []) {
  const p = [0, 1, 2, 3, 4, 5, 6, 7].flatMap((i) => [i & 1 ? x1 : x0, i & 2 ? y1 : y0, i & 4 ? z1 : z0]);
  const sides = { "-x": [0, 2, 6, 4], "+x": [1, 3, 7, 5], "-y": [0, 1, 5, 4], "+y": [2, 3, 7, 6], "-z": [0, 1, 3, 2], "+z": [4, 5, 7, 6] };
  return { pos: Float32Array.from(p), index: Uint32Array.from(Object.entries(sides).filter(([s]) => !open.includes(s)).flatMap(([, [a, b, c, d]]) => [a, b, c, a, c, d])) };
}
const ribbon = (a, outA, b, outB, more) => {
  const wires = more?.wires ?? 3, row = ([x, y, z]) => Array.from({ length: wires }, (_, i) => [x, y + (i - (wires - 1) / 2) * 1.25, z]);
  return { a, outA, longA: 0, b, outB, longB: 0, wires, via: [], moves: false, ends: { A: row(a), B: row(b), outA, outB, longA: 0, longB: 0 }, ...more };
};
/** The ribbons as they are drawn, from what route gives. */
const drawn = (ribbons, { paths, rolls }) => ribbons.map((r, i) => { const p = paths[i], each = long(p) / (p.length - 1); return { ends: r.ends, each, s: strands(p, r.ends, rolls[i], [], 60) }; });
/** A wall across the way, 6 mm thick, with an opening of @w by @h in the middle, 20 mm up. */
const wall = (w, h) => [box([-3, -70, 0], [3, -w / 2, 90]), box([-3, w / 2, 0], [3, 70, 90]), box([-3, -w / 2, 0], [3, w / 2, 20]), box([-3, -w / 2, 20 + h], [3, w / 2, 90])];
/** Four ribbons from one side of it to the other, each to the other end of the row: they have to cross. */
const four = () => [-24, -8, 8, 24].map((y, i) => ribbon([-45, y, 12], [1, 0, 0], [45, -y, 12], [-1, 0, 0], { wires: 2 + i }));
const run = (ribbons, fixed, moving = []) => route({ fixed, moving, ribbons, front: null, floor: 0 });
const isIn = (p, [x0, y0, z0], [x1, y1, z1]) => p[0] > x0 && p[0] < x1 && p[1] > y0 && p[1] < y1 && p[2] > z0 && p[2] < z1;
const least = (p, to) => Math.min(...p.map((q) => Math.hypot(...q.map((v, i) => v - to[i]))));

test("a wire goes round a piece, and never through it, not even inside it", () => {
  const { paths: [p] } = run([ribbon([-40, 0, 20], [1, 0, 0], [40, 0, 20], [-1, 0, 0])], [box([-8, -30, 0], [8, 30, 60])]);
  assert.ok(!p.some((q) => isIn(q, [-8, -30, 0], [8, 30, 60])), "it is outside");
  assert.ok(long(p) > 95 && long(p) < 160, `round it, and no further: ${long(p)}`);
  assert.deepEqual([p[0], p.at(-1)].map((q) => q.map((v) => Math.round(v) + 0)), [[-40, 0, 20], [40, 0, 20]]);
});

test("out of a shell by the only side it has open", () => {
  const { paths: [p] } = run([ribbon([0, 0, 15], [0, 0, 1], [70, 0, 15], [0, 0, 1])], [box([-25, -25, 5], [25, 25, 50], ["-y"])]);
  const out = p.findIndex((q) => !isIn(q, [-25, -25, 5], [25, 25, 50]));
  assert.ok(p[out][1] < -23, `it leaves at ${p[out]}`);
});

test("with no way out there is no way, and not one through the wall", () => {
  assert.deepEqual(run([ribbon([0, 0, 25], [0, 0, 1], [70, 0, 15], [0, 0, 1])], [box([-25, -25, 5], [25, 25, 50])]).paths, [null]);
});

test("nor through a wall that slopes, whichever way it is turned", () => {
  for (const tilt of [0.2, 0.6]) for (const turn of [0, 0.3, 0.8]) {
    const [c, s, C, S] = [Math.cos(turn), Math.sin(turn), Math.cos(tilt), Math.sin(tilt)];
    const put = ([x, y, z]) => { const h = z - 25, Y = y * C - h * S; return [x * c - Y * s, x * s + Y * c, y * S + h * C + 45]; };
    const back = ([x, y, z]) => { const Y = -x * s + y * c, h = z - 45; return [x * c + y * s, Y * C + h * S, -Y * S + h * C + 25]; };
    const shell = box([-25, -25, 0], [25, 25, 50], ["-y"]), pos = Float32Array.from(shell.pos);
    for (let i = 0; i < pos.length; i += 3) pos.set(put(pos.subarray(i, i + 3)), i);
    // To behind it, away from its opening.
    const { paths: [p] } = route({ fixed: [{ ...shell, pos }], moving: [], ribbons: [ribbon(put([0, 0, 25]), [0, 0, 1], put([0, 70, 25]), [0, 0, 1])], front: null, floor: -40 });
    const out = p.map(back).find((q) => !isIn(q, [-25, -25, 0], [25, 25, 50]));
    assert.ok(out[1] < -23, `turned ${turn}, sloping ${tilt}, it leaves at ${out}`);
  }
});

test("by the points a person gives", () => {
  const by = [0, 35, 30], ask = (via) => run([ribbon([-40, 0, 20], [1, 0, 0], [40, 0, 20], [-1, 0, 0], { via })], []).paths[0];
  assert.ok(least(ask([]), by) > 20);
  assert.ok(least(ask([by]), by) < 3);
});

test("one that stays keeps off where a piece turns to", () => {
  const I = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], up = (z) => [...I.slice(0, 14), z, 1];
  const arm = { meshes: [box([-6, -20, 0], [6, 20, 12])], start: up(70), poses: [70, 60, 50, 40, 30, 20, 10, 0].map(up) };
  const { paths: [p] } = run([ribbon([-50, 0, 12], [1, 0, 0], [50, 0, 12], [-1, 0, 0])], [], [arm]);
  assert.ok(!p.some((q) => isIn(q, [-6, -20, 0], [6, 20, 90])), "it goes round all of its way");
});

test("one that hangs is no longer than it is, lies on the table and keeps out of things", () => {
  const { fixed } = run([ribbon([-60, 0, 40], [1, 0, 0], [60, 0, 40], [-1, 0, 0])], [box([-10, -40, 0], [10, 40, 30])]);
  const p = even([[-60, 0, 60], [60, 0, 60]], 60), each = 130 / 59;
  // One end comes down and in, a little each time, as a servo takes it.
  for (let k = 0; k <= 120; k++) { p[0] = [-60 + k / 6, 0, 60 - k / 4]; p[1] = [p[0][0] + each, 0, p[0][2]]; hang(p, { hold: [2, 2], each, clear: 2.5, floor: 0, grids: [{ grid: fixed }] }); }
  assert.ok(long(p) < 135, `${long(p)}`);
  assert.ok(!p.some((q) => q[2] < 0 || isIn(q, [-10, -40, 0], [10, 40, 30])));
});

test("ribbons that cross and share an opening go over and beside each other, not through", () => {
  const rs = four(), to = run(rs, wall(16, 14)), all = drawn(rs, to);
  assert.deepEqual(crossings(all), {});
  for (const o of all) assert.equal(inside([{ grid: to.fixed }], o.s.lines, [3, 3]), 0);
});

test("when they do not all fit in it, that shows", () => {
  // Closed in, with that for only way out.
  const rs = four(), to = run(rs, [...wall(5, 4), box([-65, -65, 0], [0, 65, 85], ["+x"])]);
  const some = to.paths.includes(null) || Object.keys(crossings(drawn(rs, to))).length > 0 || drawn(rs, to).some((o) => inside([{ grid: to.fixed }], o.s.lines, [3, 3]) > 4);
  assert.ok(some);
});

test("wires that go through each other are counted, a place each", () => {
  const line = (f) => ({ ends: { longA: 0, longB: 0 }, each: 2, s: { lines: [Array.from({ length: 30 }, (_, i) => f(i * 2 - 29))] } });
  assert.deepEqual(crossings([]), {});   // asked before any is laid; first, while there is nothing kept
  assert.deepEqual(crossings([line((t) => [t, 0, 0]), line((t) => [0, t, 0])]), { "0 1": 1 });
  assert.deepEqual(crossings([line((t) => [t, 0, 0]), line((t) => [0, t, 1.3])]), {});
});

/** The tightest that @p bends, over 4 mm of it: its radius. */
function tightest(p) {
  const q = even(p, Math.max(6, Math.round(long(p) / 2)));
  let least = Infinity;
  for (let i = 1; i < q.length - 1; i++) {
    const u = q[i].map((v, k) => v - q[i - 1][k]), w = q[i + 1].map((v, k) => v - q[i][k]), a = Math.hypot(...u), b = Math.hypot(...w);
    least = Math.min(least, (a + b) / 2 / (Math.acos(Math.min(1, u.reduce((s, v, k) => s + v * w[k], 0) / a / b)) || 1e-9));
  }
  return least;
}

test("a wire has no corners, not even round a piece", () => {
  const { paths: [p] } = run([ribbon([-50, 0, 20], [1, 0, 0], [50, 0, 20], [-1, 0, 0])], [box([-8, -30, 0], [8, 30, 60])]);
  assert.ok(tightest(p) > 8, `${tightest(p)}`);
});

test("to pins far from each other, or a row of them, each wire bends little and none goes through another", () => {
  const up = { longA: 0, longB: 14 };
  const to = { far: [[60, -14, 10], [66, 12, 10], [90, 4, 10]], row: [0, 1, 2, 4].map((i) => [60, -5 + i * 2.54, 10]) };
  for (const [name, B] of Object.entries(to)) {
    const mid = B.reduce((m, q) => m.map((v, k) => v + q[k] / B.length), [0, 0, 0]);
    const r = ribbon([-50, 0, 12], [1, 0, 0], mid, [0, 0, 1], { ...up, wires: B.length });
    r.ends = { ...r.ends, B, ...up };
    const [{ s }] = drawn([r], run([r], []));
    assert.equal(knots(s.lines), 0, name);
    for (const l of s.lines) assert.ok(tightest(l) > 4, `${name}: ${tightest(l)}`);
    s.lines.forEach((l, i) => assert.ok(least(l, B[i]) < 0.1, `${name}: each to its own pin`));
  }
});

test("it leaves straight out of what it comes from, and is a ribbon until it is about to go in", () => {
  // The other end is behind it, and a wall beside it: nothing of that bends it before it is out.
  const B = [0, 1, 2, 4].map((i) => [-40, 30 + i * 2.54, 10]), mid = [-40, 34.445, 10];
  const r = ribbon([20, 0, 12], [1, 0, 0], mid, [0, 0, 1], { longB: 14, wires: 4 });
  r.ends = { ...r.ends, B, longB: 14 };
  const to = run([r], [box([-10, 6, 0], [19, 12, 40])]), [{ s }] = drawn([r], to);
  for (const [i, l] of s.lines.entries()) {
    const d = l[1].map((v, k) => v - l[0][k]);
    assert.ok(d[0] / Math.hypot(...d) > 0.99, `wire ${i} sets off along ${d}`);
  }
  const p = to.paths[0], all = long(p), each = all / (p.length - 1);
  for (let i = Math.ceil(12 / each); i < p.length - Math.ceil(35 / each); i++) for (let j = 1; j < 4; j++) {
    const gap = Math.min(...s.lines[j].map((q) => Math.hypot(...q.map((v, k) => v - s.lines[j - 1][i][k]))));
    assert.ok(gap < 1.35, `${gap} mm apart, ${Math.round(all - i * each)} mm from the pins`);
  }
});

test("a board taken by hand takes its wire along, which never ends up through it", () => {
  // A board of 80 by 60, 10 mm up, its wire plugged in on the far side of it; turned about x, 45 degrees either way.
  const board = box([-40, -30, -1], [40, 30, 1]), at = (a) => { const [c, s] = [Math.cos(a), Math.sin(a)]; return [1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 40, 1]; };
  const back = (a) => { const [c, s] = [Math.cos(a), Math.sin(a)]; return [1, 0, 0, 0, 0, c, -s, 0, 0, s, c, 0, 0, -s * 40, -c * 40, 1]; };
  const put = (a, [x, y, z]) => { const [c, s] = [Math.cos(a), Math.sin(a)]; return [x, y * c - z * s, y * s + z * c]; };
  const r = ribbon([0, -90, 20], [0, 1, 0], [0, 22, 45], [0, 0, 1], { longB: 14 });
  const { paths: [p], rounds: [round], fixed, moving: [grid] } = run([r], [], [{ meshes: [board], start: at(0), poses: [at(0)], stands: true }]);
  assert.ok(grid, "its grid comes back apart from what is fixed");
  assert.equal(inside([{ grid: fixed }], [[[0, 0, 40]]], [0, 0]), 0, "and it is not in that one");
  for (const way of [1, -1]) {
    let path = p.map((q) => [...q]);
    const n = path.length, each = long(p) / (n - 1), hold = [2, Math.ceil(17 / each)];
    for (let i = 1; i <= 60; i++) {
      const a = way * Math.min(1, i / 20) * Math.PI / 4, grids = [{ grid: fixed }, { grid, from: at(a), to: back(a) }];
      const [x, y, z] = put(a, [0, 22, 5]), out = put(a, [0, 0, 1]);
      for (let k = 0; k < hold[1]; k++) path[n - 1 - k] = [x + out[0] * k * each, y + out[1] * k * each, z + 40 + out[2] * k * each];
      path = even(path, n);
      hang(path, { hold, each: Math.max(each, 1.6), floor: 0, grids, round, rounds: 8 });
      assert.equal(inside(grids, [path], [2, hold[1]]), 0, `at ${Math.round(a * 180 / Math.PI)} degrees`);
    }
  }
});
