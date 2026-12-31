// Where wires go: round what is solid, through whatever openings there are.
// No three.js here: it runs in a worker (and in node, for its tests).
// Millimetres; z is up.

/** Closer than this to something solid, a wire touches it. */
const TOUCH = 1;
/** Nearer than this to a piece, a wire of a ribbon is pushed off it. */
const WALL = 2;
/** The most cells of a grid: about a second of work. */
const CELLS = 1.2e6;

/** Between the middles of two wires of a ribbon, and how thick each is round its middle; a plug is thicker. */
export const PITCH = 1.25, R = 0.6;
const PLUG_R = 1.2;
/** The tightest a ribbon bends round, as far as there is room, and the air it leaves round a piece. */
const BEND = 11, AIR = 4;
/** How much a hanging one is pulled straight. */
const TIGHT = 0.1;
/** The tightest one wire bends where it goes on its own. */
const WIRE = { a: 5, b: 5, all: 5 };
/** How far a wire that leaves its ribbon keeps going the way it goes, for each mm there is to its pin. */
const PULLS = [0.8, 1.1, 1.5, 2, 2.6];

const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const unit = (a) => { const l = Math.hypot(a[0], a[1], a[2]) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };
const step = (x) => { x = Math.min(1, Math.max(0, x)); return x * x * (3 - 2 * x); };
const mul = (m, x, y, z) => [m[0] * x + m[4] * y + m[8] * z + m[12], m[1] * x + m[5] * y + m[9] * z + m[13], m[2] * x + m[6] * y + m[10] * z + m[14]];
const sub = (a, b) => a.map((v, i) => v - b[i]);
const len = (a) => Math.hypot(...a);
/** @a, @k of the way along @d from it. */
export const along = (a, d, k) => a.map((v, i) => v + d[i] * k);

/** What the search for a way writes on, one for all of them: each is as big as the space. */
let slate = { cost: [] };

/** Cells of space, how far each is from what is solid. Made from its fields too, as a worker sends it. */
export class Grid {
  constructor({ min, cell, n, d }) { Object.assign(this, { min, cell, n, d }); }

  static over(min, max, least = 1.5) {
    const size = sub(max, min), cell = Math.max(least, Math.cbrt(size[0] * size[1] * size[2] / CELLS));
    const n = size.map((s) => Math.ceil(s / cell) + 1);
    return new Grid({ min, cell, n, d: new Float32Array(n[0] * n[1] * n[2]).fill(1e3) });
  }

  id(x, y, z) {
    const { min, cell, n } = this, i = Math.round((x - min[0]) / cell), j = Math.round((y - min[1]) / cell), k = Math.round((z - min[2]) / cell);
    return i < 0 || j < 0 || k < 0 || i >= n[0] || j >= n[1] || k >= n[2] ? -1 : i + n[0] * (j + n[1] * k);
  }
  at(id) { const { min, cell, n } = this; return [min[0] + (id % n[0]) * cell, min[1] + (Math.floor(id / n[0]) % n[1]) * cell, min[2] + Math.floor(id / n[0] / n[1]) * cell]; }

  /** The surface of a mesh is solid: its points @pos, already where they are, and its triangles @index, if it has one. */
  add({ pos, index }) {
    const n = index ? index.length : pos.length / 3, h = this.cell * 0.6;
    for (let t = 0; t < n; t += 3) {
      const a = 3 * (index ? index[t] : t), b = 3 * (index ? index[t + 1] : t + 1), c = 3 * (index ? index[t + 2] : t + 2);
      const ax = pos[a], ay = pos[a + 1], az = pos[a + 2], bx = pos[b] - ax, by = pos[b + 1] - ay, bz = pos[b + 2] - az, cx = pos[c] - ax, cy = pos[c + 1] - ay, cz = pos[c + 2] - az;
      const s = Math.max(1, Math.ceil(Math.max(Math.hypot(bx, by, bz), Math.hypot(cx, cy, cz), Math.hypot(bx - cx, by - cy, bz - cz)) / h));
      for (let i = 0; i <= s; i++) for (let j = 0; j <= s - i; j++) {
        const u = i / s, v = j / s, id = this.id(ax + bx * u + cx * v, ay + by * u + cy * v, az + bz * u + cz * v);
        if (id >= 0) this.d[id] = 0;
      }
    }
  }

  /** The distances, once all that is solid is in: there and back over the cells. */
  measure() {
    const { d, cell, n: [a, b, c] } = this, off = new Int32Array(13), far = new Float32Array(13), near = [];
    for (let z = -1; z <= 0; z++) for (let y = -1; y <= 1; y++) for (let x = -1; x <= 1; x++) if (z < 0 || y < 0 || (y === 0 && x < 0)) { off[near.length] = x + a * (y + b * z); far[near.length] = Math.hypot(x, y, z) * cell; near.push([x, y, z]); }
    for (const s of [1, -1]) for (let k = 0; k < c; k++) for (let j = 0; j < b; j++) {
      const y = s > 0 ? j : b - 1 - j, z = s > 0 ? k : c - 1 - k, edge = !y || !z || y === b - 1 || z === c - 1;
      for (let i = 0; i < a; i++) {
        const x = s > 0 ? i : a - 1 - i, at = x + a * (y + b * z), rim = edge || !x || x === a - 1;
        let m = d[at];
        if (m === 0) continue;
        for (let q = 0; q < 13; q++) {
          if (rim) { const X = x + s * near[q][0], Y = y + s * near[q][1], Z = z + s * near[q][2]; if (X < 0 || Y < 0 || Z < 0 || X >= a || Y >= b || Z >= c) continue; }
          const v = d[at + s * off[q]] + far[q];
          if (v < m) m = v;
        }
        d[at] = m;
      }
    }
    return this;
  }

  /** The same, no further than @reach and only round what is solid: for a few cells of many. */
  about(reach) {
    const { d, cell, n: [a, b, c] } = this, r = Math.ceil(reach / cell), solid = [];
    for (let i = 0; i < d.length; i++) if (d[i] === 0) solid.push(i);
    for (const i of solid) {
      const x = i % a, y = Math.floor(i / a) % b, z = Math.floor(i / a / b);
      for (let k = Math.max(-r, -z); k <= Math.min(r, c - 1 - z); k++) for (let j = Math.max(-r, -y); j <= Math.min(r, b - 1 - y); j++) for (let h = Math.max(-r, -x); h <= Math.min(r, a - 1 - x); h++) {
        const v = Math.sqrt(h * h + j * j + k * k) * cell, q = i + h + a * (j + b * k);
        if (v < d[q]) d[q] = v;
      }
    }
    return this;
  }

  /** What no wire can get to from above it all, as the inside of a printed piece, is solid too. */
  close() {
    const { d, n: [a, b, c] } = this, seen = new Uint8Array(d.length), todo = new Int32Array(d.length);
    let head = 0, tail = 0;
    const see = (i) => { if (!seen[i] && d[i] > 0) { seen[i] = 1; todo[tail++] = i; } };
    for (let i = a * b * (c - 1); i < d.length; i++) see(i);
    while (head < tail) {
      const i = todo[head++], x = i % a, y = Math.floor(i / a) % b, z = Math.floor(i / a / b);
      if (x) see(i - 1); if (x < a - 1) see(i + 1); if (y) see(i - a); if (y < b - 1) see(i + a); if (z) see(i - a * b); if (z < c - 1) see(i + a * b);
    }
    for (let i = 0; i < d.length; i++) if (!seen[i]) d[i] = 0;
    return this;
  }

  /** How far a point is from what is solid; far, outside. */
  far(x, y, z) { const i = this.id(x, y, z); return i < 0 ? 1e3 : this.d[i]; }
  // Of a point as an array: far(...p) makes something new to go over it, and in here that is millions of times.
  farOf(p) { return this.far(p[0], p[1], p[2]); }
  outOf(p) { return this.out(p[0], p[1], p[2]); }
  /** The way out from what is solid at a point, 1 long; 0 0 0 where there is none. */
  out(x, y, z) {
    const e = this.cell, g = [this.far(x + e, y, z) - this.far(x - e, y, z), this.far(x, y + e, z) - this.far(x, y - e, z), this.far(x, y, z + e) - this.far(x, y, z - e)], l = len(g);
    return l > 0 && l < 100 ? g.map((v) => v / l) : [0, 0, 0];
  }
  /** The free cell nearest to @p within @reach, or -1. */
  free(p, reach) {
    let best = -1, near = Infinity;
    const r = Math.ceil(reach / this.cell);
    for (let x = -r; x <= r; x++) for (let y = -r; y <= r; y++) for (let z = -r; z <= r; z++) {
      const i = this.id(p[0] + x * this.cell, p[1] + y * this.cell, p[2] + z * this.cell), l = Math.hypot(x, y, z);
      if (i >= 0 && this.d[i] > 0 && l < near) { near = l; best = i; }
    }
    return best;
  }

  /** Is any of the cells between @i and the one @x, @y and @z cells on from it, across, solid? */
  pinched(i, x, y, z) {
    const { d } = this;
    return !((!x || d[i + x]) && (!y || d[i + y]) && (!z || d[i + z]) && (!x || !y || d[i + x + y]) && (!x || !z || d[i + x + z]) && (!y || !z || d[i + y + z]));
  }

  /** The cheapest way over free cells from cell @from to cell @to; @more is what each cell costs besides. */
  way(from, to, more) {
    const { d, cell, n: [a, b, c] } = this, N = d.length, WANT = 7;
    if (slate.cost.length !== N) slate = { cost: new Float32Array(N), came: new Int32Array(N), done: new Uint8Array(N) };
    const { cost, came, done } = slate;
    cost.fill(Infinity); came.fill(-1); done.fill(0);
    const sx = [], sy = [], sz = [], by = [], long = [];   // a step to each cell beside one
    for (let z = -1; z <= 1; z++) for (let y = -1; y <= 1; y++) for (let x = -1; x <= 1; x++) if (x || y || z) { sx.push(x); sy.push(y); sz.push(z); by.push(x + a * (y + b * z)); long.push(Math.hypot(x, y, z)); }
    const tx = to % a, ty = Math.floor(to / a) % b, tz = Math.floor(to / a / b);
    // A binary heap of cells by what they would cost.
    let keys = new Float32Array(1 << 16), vals = new Int32Array(1 << 16), size = 0;
    const push = (k, v) => {
      if (size === keys.length) { const K = new Float32Array(size * 2), V = new Int32Array(size * 2); K.set(keys); V.set(vals); keys = K; vals = V; }
      let i = size++;
      while (i) { const p = (i - 1) >> 1; if (keys[p] <= k) break; keys[i] = keys[p]; vals[i] = vals[p]; i = p; }
      keys[i] = k; vals[i] = v;
    };
    const pop = () => {
      const top = vals[0], k = keys[--size], v = vals[size];
      let i = 0;
      for (;;) { let q = 2 * i + 1; if (q >= size) break; if (q + 1 < size && keys[q + 1] < keys[q]) q++; if (keys[q] >= k) break; keys[i] = keys[q]; vals[i] = vals[q]; i = q; }
      keys[i] = k; vals[i] = v;
      return top;
    };
    cost[from] = 0;
    push(0, from);
    while (size) {
      const i = pop();
      if (done[i]) continue;
      if (i === to) { const out = []; for (let q = i; q >= 0; q = came[q]) out.push(this.at(q)); return out.reverse(); }
      done[i] = 1;
      const x = i % a, y = Math.floor(i / a) % b, z = Math.floor(i / a / b);
      for (let q = 0; q < 26; q++) {
        const X = x + sx[q], Y = y + sy[q], Z = z + sz[q];
        if (X < 0 || Y < 0 || Z < 0 || X >= a || Y >= b || Z >= c) continue;
        const j = i + by[q], far = d[j];
        if (far === 0 || done[j]) continue;
        // Nor between two solid cells that touch by an edge or a corner: a sloping wall is made of those.
        if (long[q] > 1 && far < 2 * cell && this.pinched(i, sx[q], a * sy[q], a * b * sz[q])) continue;
        // Tight places only when there is no other way.
        const g = cost[i] + long[q] * (1 + more[j] + (far <= cell * 1.01 ? 25 : far < WANT ? 1.5 * (WANT - far) / WANT : 0));
        if (g < cost[j]) { cost[j] = g; came[j] = i; push(g + Math.hypot(X - tx, Y - ty, Z - tz), j); }
      }
    }
    return null;
  }
}

/** The line through @p again, in @n points as far from each other. */
export function even(p, n) {
  const at = [0];
  for (let i = 1; i < p.length; i++) at.push(at[i - 1] + len(sub(p[i], p[i - 1])));
  const all = at.at(-1), out = [];
  for (let i = 0, k = 1; i < n; i++) {
    const s = all * i / (n - 1);
    while (k < p.length - 1 && at[k] < s) k++;
    const f = at[k] > at[k - 1] ? (s - at[k - 1]) / (at[k] - at[k - 1]) : 0;
    out.push(p[k - 1].map((v, q) => v + (p[k][q] - v) * f));
  }
  return out;
}
export const long = (p) => p.reduce((s, q, i) => s + (i ? len(sub(q, p[i - 1])) : 0), 0);

/**
 * The points of @p from @lo up to @hi moved a little, so that none of its bends is tighter
 * than @round, { a, b, all }, near its two ends and between: a cable has no corners. @free says which points move; @may, where one may go.
 */
function limber(p, lo, hi, free, may, round) {
  if (!round.all) return;
  const n = p.length, end = n - 1, h = end >> 1, each = Math.hypot(p[h][0] - p[h - 1][0], p[h][1] - p[h - 1][1], p[h][2] - p[h - 1][2]), to = [0, 0, 0];
  const can = (i) => (i >= lo && i < hi && free(i) ? 1 : 0);
  const put = (i, x, y, z, k) => { const q = p[i]; to[0] = q[0] + x * k; to[1] = q[1] + y * k; to[2] = q[2] + z * k; if (may(to, q)) p[i] = [to[0], to[1], to[2]]; };
  // Beyond its ends it goes on straight.
  const at = (i) => (i < 0 ? along(p[0], sub(p[0], p[1]), -i) : i > end ? along(p[end], sub(p[end], p[end - 1]), i - end) : p[i]);
  for (const m of [4, 2, 1]) for (let i = Math.max(0, lo - m); i < Math.min(n, hi + m); i++) {
    const a = at(i - m), b = p[i], c = at(i + m), u = Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]), v = Math.hypot(c[0] - b[0], c[1] - b[1], c[2] - b[2]), s = (u + v) / 2;
    if (s < 1e-3) continue;
    const x = (a[0] * v + c[0] * u) / (u + v) - b[0], y = (a[1] * v + c[1] * u) / (u + v) - b[1], z = (a[2] * v + c[2] * u) / (u + v) - b[2], off = Math.sqrt(x * x + y * y + z * z);
    if (off < s * s / 80) continue;   // not even near
    const tight = round.all + (round.a - round.all) * (1 - step((i * each - 12) / 25)) + (round.b - round.all) * (1 - step(((end - i) * each - 24) / 25));
    const most = s * Math.sin(Math.min(1.2, s / tight) / 2);
    if (off <= most) continue;
    const wb = can(i), wa = can(i - m), wc = can(i + m), w = wb + (wa + wc) / 4;
    if (!w) continue;
    const k = (1 - most / off) * 0.6 / w;
    // Those between go along with them, or each one pushed is a corner of its own.
    for (let q = 1 - m; q < m; q++) {
      const f = k * (1 - Math.abs(q) / m) * 2 / (m + 1);
      if (wb && can(i + q)) put(i + q, x, y, z, f);
      if (wa && can(i - m + q)) put(i - m + q, x, y, z, -f / 2);
      if (wc && can(i + m + q)) put(i + m + q, x, y, z, -f / 2);
    }
  }
}

/** The two ends of @p straight out of what they go into, as @stiff says, { from, out, far } each; how many points that is goes in @hold. */
function straight(p, stiff, hold) {
  const n = p.length, gap = long(p) / (n - 1);
  stiff.forEach(({ from, out, far }, b) => {
    hold[b] = Math.max(2, Math.ceil(far / gap));
    for (let i = 0; i < hold[b]; i++) p[b ? n - 1 - i : i] = along(from, out, i * gap);
  });
  return p;
}

/** A stiff cable eased onto its way: smooth, @clear of what is solid in each of @grids; it starts and ends straight for @hold points; @wires, the grid of those already there and how clear of them. */
function ease(grids, p, clear, hold, pinned, floor, wires, round, stiff) {
  const may = (to, was) => grids.every((grid) => grid.farOf(to) >= Math.min(TOUCH, grid.farOf(was)));
  for (let r = 0; r < 280; r++) {
    const was = p.slice();   // a point that moves is a new one
    for (let i = hold[0]; i < p.length - hold[1]; i++) {
      if (pinned.has(i)) continue;
      const to = was[i].map((v, k) => v + ((was[i - 1][k] + was[i + 1][k]) / 2 - v) * 0.5);
      to[2] = Math.max(floor, to[2] - 0.02);
      // The last rounds only smooth what the pushes left.
      if (r < 260) for (const grid of grids) { const far = grid.farOf(to); if (far < clear) { const o = grid.outOf(was[i]), k = Math.min(0.6, (clear - far) * 0.35); to.forEach((_, q) => { to[q] += o[q] * k; }); } }
      if (wires && r < 260) { const far = wires[0].farOf(to); if (far < wires[1]) { const o = wires[0].outOf(was[i]), k = Math.min(0.6, (wires[1] - far) * 0.35); for (let q = 0; q < 3; q++) to[q] += o[q] * k; } }
      // Never into it, nor through it; nor through a wire.
      if (wires && wires[0].farOf(to) === 0 && wires[0].farOf(was[i]) > 0) continue;
      if (may(to, was[i])) p[i] = to;
    }
    if (r % 8 === 7 && !pinned.size) p = straight(even(p, p.length), stiff, hold);
    limber(p, hold[0], p.length - hold[1], (i) => !pinned.has(i), (to, at) => to[2] >= floor && may(to, at) && !(wires && wires[0].farOf(to) === 0 && wires[0].farOf(at) > 0), round);
  }
  return p;
}

/**
 * The wires of a ribbon: side by side along its way @p, each to its own pin at
 * the ends. @ends: { A, B: each wire's two pins; outA, outB, longA, longB };
 * @roll, how much more it is turned round its way at each point; @loose, how far
 * each wire is off its place where they part, so as not to go through another: kept
 * from one time to the next, for each time it is only worked out a little further.
 * Gives { lines, wide, along, free }: where each goes, which way the ribbon's flat
 * lies, and how far each point follows the way.
 */
export function strands(p, { A, B, outA, outB, longA, longB }, roll, loose, rounds = 3) {
  const n = p.length, k = A.length, T = p.map((_, i) => unit(sub(p[Math.min(n - 1, i + 1)], p[Math.max(0, i - 1)])));
  const flat = (v, t) => { const f = along(v, t, -dot(v, t)); return len(f) > 1e-3 ? unit(f) : unit(cross([t[1], t[2], t[0]], t)); };
  const at = new Float64Array(n);
  for (let i = 1; i < n; i++) at[i] = at[i - 1] + Math.hypot(p[i][0] - p[i - 1][0], p[i][1] - p[i - 1][1], p[i][2] - p[i - 1][2]);
  const all = at[n - 1];
  // The flat of it carried along, and what is left to turn spread over it all.
  const W = [flat(sub(A[k - 1], A[0]), T[0])];
  for (let i = 1; i < n; i++) W.push(flat(W[i - 1], T[i]));
  const last = flat(sub(B[k - 1], B[0]), T[n - 1]), twist = Math.atan2(dot(cross(W[n - 1], last), T[n - 1]), dot(W[n - 1], last));
  // Side by side until they are about to go in: the further apart the pins, the sooner they part, and no sooner than their bends need.
  const mid = B.reduce((m, v) => along(m, v, 1 / k), [0, 0, 0]), far = Math.max(...B.map((v) => len(sub(v, mid))));
  const fan = Math.min(Math.max(8, Math.sqrt(6 * far * WIRE.all) * 1.1), Math.max(8, (all - longA - longB) * 0.6)), free = new Float32Array(n);
  const lines = A.map(() => []), S = (i) => all - at[i];
  // To pins all over the place, each leaves the ribbon where that bends it least.
  const apiece = far > 12 && all > longA + longB + 40, off = [], pulls = [];
  // Where the pins are, seen from the way as it gets there: across it, up from it and along it.
  const seen = (pins, i, w) => { const m = pins.reduce((v, q) => along(v, q, 1 / k), [0, 0, 0]), u = cross(T[i], w); return pins.map((q) => { const d = sub(q, m); return [dot(d, w), dot(d, u), dot(d, T[i])]; }); };
  const atA = seen(A, 0, W[0]), atB = seen(B, n - 1, last);
  for (let i = 0; i < n; i++) {
    const a = twist * step((at[i] - longA - 8) / (all - longA - longB - 16)) + (roll?.[i] ?? 0), c = Math.cos(a), z = Math.sin(a), up = cross(T[i], W[i]);
    W[i] = W[i].map((v, q) => v * c + up[q] * z);
    const side = cross(T[i], W[i]), sa = at[i], sb = S(i), ka = 1 - step((sa - longA - 1) / 9), kb = apiece ? 0 : 1 - step((sb - longB - 2) / fan);
    free[i] = (1 - ka) * (1 - kb);
    for (let j = 0; j < k; j++) {
      const o = (j - (k - 1) / 2) * PITCH, u = atA[j], v = atB[j], w = o + (u[0] - o) * ka + (v[0] - o) * kb, h = u[1] * ka + v[1] * kb, f = u[2] * ka + v[2] * kb;
      const q = [0, 1, 2].map((x) => p[i][x] + W[i][x] * w + side[x] * h + T[i][x] * f);
      lines[j].push(q);
    }
  }
  if (apiece) for (let j = 0; j < k; j++) {
    const end = longB + 2, to = along(B[j], outB, end), into = outB.map((v) => -v);
    const was = loose?.leaves?.[j], pull = loose?.pulls?.[j] ?? 1.1;
    let best = Infinity, leaves = was ?? n - 2, draw = pull;
    // How much it bends if it leaves at @i and holds each end's direction for so long; a wire on its own is not for nothing.
    const cost = (i, pull) => {
      const p0 = lines[j][i], t0 = T[i], chord = len(sub(to, p0));
      let bends = chord * 0.003, a = p0, b = null;
      for (let q = 1; q <= 12; q++) {
        const c = curve(p0, t0, to, into, chord * pull, q / 12), e = sub(c, a), l = len(e) || 1e-3;
        if (b) { const v = Math.max(0, 2 - 2 * dot(b, e) / (len(b) || 1e-3) / l) / l; bends += v + 3 * Math.max(0, Math.sqrt(v / l) - 1 / BEND); }
        a = c; b = e;
      }
      // Another than the usual one only when it is much better, or neighbours go their own ways and cross.
      return bends * (pull === 1.1 ? 1 : 1.25);
    };
    // Looked for now and then: it moves little from one picture to the next.
    if (was === undefined || rounds > 3 || (loose.turn + j) % 4 === 0) {
      for (let i = n - 2; i > 0 && at[i] > longA + 12; i -= 2) {
        if (S(i) < end + 12) continue;
        if (S(i) > end + Math.min(fan * 1.6 + 6, (all - longA - end) * 0.6)) break;
        for (const k of was === undefined ? PULLS : [pull]) { const v = cost(i, k); if (v < best) { best = v; leaves = i; draw = k; } }
      }
      if (was !== undefined && best < Infinity) for (const k of PULLS) { const v = cost(leaves, k); if (v < best * 0.98) { best = v; draw = k; } }
    }
    // It does not jump from one place to another as they move.
    const place = was === undefined ? leaves : was + Math.max(-1, Math.min(1, leaves - was));
    const held = was === undefined ? draw : pull + Math.max(-0.05, Math.min(0.05, draw - pull));
    off.push(place);
    pulls.push(held);
    const i0 = Math.max(1, Math.floor(place)), f = place - i0, p0 = lines[j][i0].map((v, x) => v + (lines[j][Math.min(n - 1, i0 + 1)][x] - v) * f), t0 = unit(T[i0].map((v, x) => v + (T[Math.min(n - 1, i0 + 1)][x] - v) * f));
    const s0 = S(i0) + (S(Math.min(n - 1, i0 + 1)) - S(i0)) * f, chord = len(sub(to, p0));
    for (let i = i0 + 1; i < n; i++) lines[j][i] = S(i) <= end ? along(B[j], outB, S(i)) : curve(p0, t0, to, into, chord * held, (s0 - S(i)) / (s0 - end));
    for (let i = i0; i < n; i++) free[i] = 0;
  }
  if (loose && apiece) { loose.leaves = off; loose.pulls = pulls; loose.turn = (loose.turn ?? 0) + 1; }
  // On the inside of a bend a wire has less room than the way in the middle does: it takes a little more.
  const bare = n - 1 - at.findIndex((v) => all - v < longB + 0.5), opens = Math.max(1, at.findIndex((v) => all - v < longB + fan * 1.15));
  if (k > 1 && opens < n - 6 - bare) for (const l of lines) {
    l.splice(opens, n - bare - opens, ...even(l.slice(opens, n - bare), n - bare - opens));   // its points were bunched up there
    for (let r = 0; r < 8; r++) limber(l, opens, n - 1 - bare, () => true, () => true, WIRE);
  }
  if (loose && k > 1) part(lines, loose, rounds, n - 1 - at.findIndex((v) => all - v < longB + 2), apiece ? Math.max(1, Math.floor(Math.min(...off))) : Math.max(1, at.findIndex((v) => all - v < longB + fan * 1.15)), apiece ? 14 : 5);
  return { lines, wide: W, along: T, free };
}

/** The point @f of the way from @a, setting off along @u, to @b, getting there along @v, both as hard as @k. */
function curve(a, u, b, v, k, f) {
  const g = f * f, h = g * f, p = 2 * h - 3 * g + 1, q = (h - 2 * g + f) * k, r = 3 * g - 2 * h, s = (h - g) * k;
  return [0, 1, 2].map((x) => a[x] * p + u[x] * q + b[x] * r + v[x] * s);
}

/** Where the wires of a ribbon part, from point @from on and up to the last @hold, none goes through another: @lines are moved by @loose, worked out a little further. */
function part(lines, loose, rounds, hold, from, REACH) {
  const n = lines[0].length, end = Math.min(n - 1, n - hold), k = lines.length, WANT = 2 * R + 0.3;
  if (end - from < 4) return;
  while (loose.length < k) loose.push(new Float64Array(n * 3));
  const now = lines.map((l) => l.map((q) => q.slice()));
  const move = () => { for (let j = 0; j < k; j++) for (let i = 0; i < n; i++) for (let x = 0; x < 3; x++) now[j][i][x] = lines[j][i][x] + loose[j][i * 3 + x]; };
  move();
  for (let r = 0; r < rounds; r++) {
    for (let a = 0; a < k; a++) for (let b = 0; b < k; b++) if (a !== b) for (let i = from; i < end; i++) {
      const p = now[a][i];
      let best = WANT * WANT, at = -1, f = 0, dx = 0, dy = 0, dz = 0;
      for (let q = Math.max(from - 1, i - REACH); q < Math.min(end, i + REACH); q++) {
        const u = now[b][q], v = now[b][q + 1], X = v[0] - u[0], Y = v[1] - u[1], Z = v[2] - u[2], l = X * X + Y * Y + Z * Z || 1;
        const g = Math.min(1, Math.max(0, ((p[0] - u[0]) * X + (p[1] - u[1]) * Y + (p[2] - u[2]) * Z) / l)), x = p[0] - u[0] - X * g, y = p[1] - u[1] - Y * g, z = p[2] - u[2] - Z * g, m = x * x + y * y + z * z;
        if (m < best) { best = m; at = q; f = g; dx = x; dy = y; dz = z; }
      }
      // Side by side in the ribbon they are nearer than this, and that is all right.
      const l = Math.sqrt(best), want = WANT - 0.3 * Math.max(0, 1 - (i - from) / 6);
      if (at < 0 || l >= want) continue;
      if (l < 0.05) { dx = 0; dy = 0; dz = a < b ? 1 : -1; } else { dx /= l; dy /= l; dz /= l; }
      const d = (want - l) * 0.35;
      for (let x = 0; x < 3; x++) { const v = (x ? x > 1 ? dz : dy : dx) * d; loose[a][i * 3 + x] += v; loose[b][at * 3 + x] -= v * (1 - f); if (at + 1 < end) loose[b][at * 3 + 3 + x] -= v * f; }
    }
    // Over some length, not at a point; and back to its place when nothing is in the way.
    for (const o of loose) for (let t = 0; t < 2; t++) for (let x = 0; x < 3; x++) {
      let was = 0;
      for (let i = 0; i < n; i++) { const v = o[i * 3 + x]; o[i * 3 + x] = i < from || i >= end ? 0 : (v + (was + (i + 1 < n ? o[i * 3 + 3 + x] : 0)) * 0.5) * 0.4975; was = v; }
    }
    move();
  }
  now.forEach((l, j) => { lines[j] = l; });
}

/** The points near() goes over: which ribbon each is of, which wire of it, its place on the way, where it is
 *  and how thick; the one after it in its cell. Kept from one time to the next, for there are hundreds. */
let dots = { size: -1 };   // none yet, not even for none
const dotsFor = (n) => {
  if (dots.size >= n) return dots;
  const size = n * 2, i = () => new Int32Array(size), f = () => new Float64Array(size);
  return (dots = { size, a: i(), j: i(), i: i(), x: f(), y: f(), z: f(), r: f(), after: i(), last: i(), cells: new Map() });
};

/** All points of @all's wires, twice as many as they have, by where they are: calls f(one, another, dx, dy, dz, apart, touch), the two as places in dots, for those of two ribbons nearer than @more more than touching. */
function near(all, more, f) {
  const size = 2 * PLUG_R + more, key = (x, y, z) => (x + 512) * 1048576 + (y + 512) * 1024 + z + 512;
  let n = 0;
  for (const r of all) for (const l of r.s.lines) n += Math.max(0, 2 * l.length - 1);
  const { a: A, j: J, i: I, x: X, y: Y, z: Z, r: thick, after, last, cells } = dotsFor(n);
  cells.clear();
  n = 0;
  for (let a = 0; a < all.length; a++) {
    const r = all[a];
    for (let j = 0; j < r.s.lines.length; j++) {
      const l = r.s.lines[j];
      for (let h = 0; h < 2 * l.length - 1; h++, n++) {
        const i = h >> 1, p = l[i], q = l[i + 1], half = h & 1;
        A[n] = a; J[n] = j; I[n] = i;
        X[n] = half ? (p[0] + q[0]) / 2 : p[0]; Y[n] = half ? (p[1] + q[1]) / 2 : p[1]; Z[n] = half ? (p[2] + q[2]) / 2 : p[2];
        thick[n] = h / 2 * r.each <= r.ends.longA || (l.length - 1 - h / 2) * r.each <= r.ends.longB ? PLUG_R : R;
      }
    }
  }
  for (let d = 0; d < n; d++) {
    const x = Math.floor(X[d] / size), y = Math.floor(Y[d] / size), z = Math.floor(Z[d] / size);
    for (let i = -1; i <= 1; i++) for (let j = -1; j <= 1; j++) for (let k = -1; k <= 1; k++) for (let o = cells.get(key(x + i, y + j, z + k)) ?? -1; o >= 0; o = after[o]) {
      if (A[o] === A[d]) continue;
      const u = X[d] - X[o], v = Y[d] - Y[o], w = Z[d] - Z[o], touch = thick[d] + thick[o];
      if (u * u + v * v + w * w > (touch + more) * (touch + more) * 1.0001) continue;
      const l = Math.hypot(u, v, w);
      if (l < touch + more) f(o, d, u, v, w, l, touch);
    }
    // After those already in its cell.
    const at = key(x, y, z), first = cells.get(at);
    after[d] = -1;
    if (first === undefined) { cells.set(at, d); last[d] = d; } else { after[last[first]] = d; last[first] = d; }
  }
}

/**
 * Ribbons that touch pushed off each other, a little: each of @all is
 * { p, ends, each, roll, hold, s: its strands, still, walls }. One that is still only
 * pushes; walls, the grids of what is solid, if it keeps off that here.
 */
export function apart(all) {
  const by = all.map((r) => r.p.map(() => null));
  const put = (a, i, j, u, v, w) => {
    const r = all[a];
    if (r.still || i < r.hold[0] || i >= r.p.length - r.hold[1]) return;
    const m = by[a][i] ??= [0, 0, 0, 0, 0], off = (j - (r.s.lines.length - 1) / 2) * PITCH, up = cross(r.s.along[i], r.s.wide[i]);
    m[0] += u; m[1] += v; m[2] += w; m[3] += (u * up[0] + v * up[1] + w * up[2]) * off / (off * off + 2); m[4]++;
  };
  near(all, 0.5, (o, d, u, v, w, l, touch) => {
    const k = (touch + 0.5 - l) / 2 / (l || 1);
    put(dots.a[d], dots.i[d], dots.j[d], u * k, v * k, w * k); put(dots.a[o], dots.i[o], dots.j[o], -u * k, -v * k, -w * k);
  });
  // Each wire off the pieces too, not only the middle of them all.
  all.forEach((r, a) => {
    if (r.still || !r.walls) return;
    const skip = [r.ends.longA + 5, r.ends.longB + 5].map((v) => Math.ceil(v / r.each));
    r.s.lines.forEach((l, j) => {
      for (let i = skip[0]; i < l.length - skip[1]; i++) for (const g of r.walls) {
        const far = g.farOf(l[i]);
        if (far >= WALL) continue;
        const o = g.outOf(far > 0 ? l[i] : r.p[i]), k = (WALL - far) * 0.5;
        put(a, i, j, o[0] * k, o[1] * k, o[2] * k);
      }
    });
  });
  let moved = 0;
  all.forEach((r, a) => {
    const n = r.p.length, push = by[a];
    if (r.still) return;
    // A cable gives over some length, not at a point.
    const soft = push.map((_, i) => { const m = [0, 0, 0, 0]; let some = 0; for (let q = -2; q <= 2; q++) { const o = push[i + q]; if (!o) continue; some = 1; const f = [0.4, 0.75, 1, 0.75, 0.4][q + 2] / o[4]; for (let x = 0; x < 4; x++) m[x] += o[x] * f; } return some ? m : null; });
    for (let i = r.hold[0]; i < n - r.hold[1]; i++) if (soft[i]) {
      const l = Math.hypot(soft[i][0], soft[i][1], soft[i][2]), k = Math.min(1, 0.8 / (l || 1)), to = r.p[i].map((v, x) => v + soft[i][x] * k);
      if (r.may && !r.may(to, r.p[i])) continue;
      r.p[i] = to; r.roll[i] += Math.max(-0.1, Math.min(0.1, soft[i][3])); moved++;
    }
    const was = r.roll.slice();
    for (let i = 1; i < n - 1; i++) r.roll[i] = was[i] + ((was[i - 1] + was[i + 1]) / 2 - was[i]) * 0.5;
  });
  return moved;
}

/** Where wires go through each other: { "a b": how many times }, a and b the places in @all of the ribbons they are of. */
export function crossings(all) {
  const met = new Map(), out = {};
  near(all, -0.15, (o, d) => { const k = `${dots.a[o]} ${dots.a[d]} ${dots.j[o]} ${dots.j[d]}`; if (!met.has(k)) met.set(k, new Set()); met.get(k).add(dots.i[o]); });
  for (const [k, at] of met) {
    const pair = k.split(" ").slice(0, 2).join(" ");
    // Points one after another are one place.
    for (const i of at) if (!at.has(i - 1)) out[pair] = (out[pair] ?? 0) + 1;
  }
  return out;
}

/** In how many places @lines, the wires of one ribbon, go through each other. */
export function knots(lines) {
  let n = 0;
  lines.forEach((l, a) => lines.slice(a + 1).forEach((o) => {
    let on = false;
    for (let i = 0; i < l.length; i++) {
      let best = Infinity;
      for (let q = Math.max(0, i - 14); q < Math.min(o.length - 1, i + 14); q++) {
        const d = sub(o[q + 1], o[q]), f = Math.min(1, Math.max(0, dot(sub(l[i], o[q]), d) / (dot(d, d) || 1)));
        best = Math.min(best, len(sub(l[i], along(o[q], d, f))));
      }
      if (best < 2 * R - 0.15 && !on) n++;
      on = best < 2 * R - 0.15;
    }
  }));
  return n;
}

const TAUT = 2;   // mm between the points of a way

/**
 * The way of each of @ribbons round what is solid:
 *   fixed     the meshes that stand still
 *   moving    [{ meshes, start, poses }]: those of each body that moves, in its own
 *             frame; where it is as it all starts, and other places it goes to
 *   ribbons   [{ a, outA, longA, b, outB, longB, wires, via, moves }]: from a to b,
 *             leaving each straight along its out, for its long at least; via, points to go by;
 *             ends, as strands takes them
 *   floor     how high the table is: a wire lies on it, and falls to it
 *   front     { m, min, max }: a box, in the frame @m takes a point to, with wires only if they must
 *   known     the ways are known already: only the grids are wanted
 * Gives { paths, rolls, rounds, looses, fixed, moving }: a line for each, or null where there is no way
 * but through something, how it is turned, bent and
 * parted (as strands and hang take them), and the grids, to follow what moves later.
 */
export function route({ fixed, moving, ribbons, front, floor, known }) {
  const lies = floor + 0.8;
  // Room for them all, with some around.
  const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity], round = 45;
  for (const r of ribbons) for (const p of [r.a, r.b, along(r.a, r.outA, 25), along(r.b, r.outB, 30), ...r.via]) p.forEach((v, i) => { min[i] = Math.min(min[i], v - round); max[i] = Math.max(max[i], v + round); });
  // Up to over the highest of all, where there is nothing: the sides may cut through a piece.
  for (const { pos } of fixed) for (let i = 2; i < pos.length; i += 3) if (pos[i] + 5 > max[2]) max[2] = pos[i] + 5;
  // What stays where it is until a hand takes it: it is not in the grid of what is fixed, but it is in the way.
  const stood = moving.map(({ meshes, start, stands }) => (stands ? meshes.map(({ pos, index }) => ({ index, pos: carried(pos, start) })) : []));
  for (const { pos } of stood.flat()) for (let i = 2; i < pos.length; i += 3) if (pos[i] + 5 > max[2]) max[2] = pos[i] + 5;
  const still = Grid.over(min, max);
  for (const m of fixed) still.add(m);
  const bodies = moving.map(({ meshes }) => {
    const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
    for (const { pos } of meshes) for (let i = 0; i < pos.length; i++) { lo[i % 3] = Math.min(lo[i % 3], pos[i] - 10); hi[i % 3] = Math.max(hi[i % 3], pos[i] + 10); }
    if (!meshes.length) return null;
    const g = Grid.over(lo, hi);
    for (const m of meshes) g.add(m);
    return g;
  });
  // What moves is there too as it starts, and where it goes to is no place for a wire that stays.
  const all = new Grid({ ...still, d: still.d.slice() }), swept = new Uint8Array(all.d.length);
  bodies.forEach((g, i) => {
    if (!g) return;
    if (moving[i].stands) { for (const m of stood[i]) all.add(m); g.close().measure(); return; }
    const solid = [];   // x, y, z of one after another
    for (let k = 0; k < g.d.length; k++) if (g.d[k] === 0) solid.push(...g.at(k));
    const put = (m, f) => {
      for (let k = 0; k < solid.length; k += 3) {
        const x = solid[k], y = solid[k + 1], z = solid[k + 2];
        const id = all.id(m[0] * x + m[4] * y + m[8] * z + m[12], m[1] * x + m[5] * y + m[9] * z + m[13], m[2] * x + m[6] * y + m[10] * z + m[14]);
        if (id >= 0) f(id);
      }
    };
    put(moving[i].start, (id) => { all.d[id] = 0; });
    for (const m of moving[i].poses) put(m, (id) => { swept[id] = 1; });
    g.close().measure();
  });
  still.close().measure();
  if (known) return { fixed: still, moving: bodies };
  all.close().measure();
  const room = Grid.over(min, max);
  for (let i = 0; i < swept.length; i++) if (swept[i]) room.d[i] = 0;
  room.measure();
  // What each cell costs any wire: up in the air a little, in front of the module more, under the table no way.
  const any = new Float32Array(all.d.length), more = new Float32Array(all.d.length), { cell, n: [nx, ny, nz] } = all;
  for (let z = 0, i = 0; z < nz; z++) for (let y = 0; y < ny; y++) for (let x = 0; x < nx; x++, i++) {
    const X = min[0] + x * cell, Y = min[1] + y * cell, Z = min[2] + z * cell, high = Z - floor;
    any[i] = high < 0 ? 1e4 : 0.6 * Math.min(1, high / 40);
    if (!front) continue;
    const { m, min: lo, max: hi } = front, v = m[1] * X + m[5] * Y + m[9] * Z + m[13];
    if (v < lo[1] || v > hi[1]) continue;
    const u = m[0] * X + m[4] * Y + m[8] * Z + m[12], w = m[2] * X + m[6] * Y + m[10] * Z + m[14];
    if (u > lo[0] && u < hi[0] && w > lo[2] && w < hi[2]) any[i] += 4;
  }
  const wires = new Grid({ ...still, d: new Float32Array(all.d.length) });   // how far those already there are
  // Where something is right in front of an end, it has to turn sooner: a piece, or the end of another.
  const stubs = ribbons.flatMap((r) => [[r.ends.A, r.outA, r.longA], [r.ends.B, r.outB, r.longB]].flatMap(([pins, out, far]) => pins.flatMap((p) => [0, 0.5, 1].map((f) => ({ r, out, p: along(p, out, (far + 4) * f) })))));
  const ahead = (r, p, out, least) => { let s = 4; const free = (q) => all.farOf(q) > 0 && !stubs.some((o) => o.r !== r && len(sub(o.p, q)) < (dot(o.out, out) < 0.5 ? 6 : 2)); while (s < 22 && free(along(p, out, least + s))) s++; return Math.max(2.5, Math.min(BEND, s * 0.5)); };
  const turns = new Map(ribbons.map((r) => [r, { a: ahead(r, r.a, r.outA, r.longA), b: ahead(r, r.b, r.outB, r.longB) }]));
  const bends = new Map(ribbons.map((r) => [r, BEND]));   // how tight each may bend
  /** The way of @r, given where the wires of @before already are. */
  const lay = (r, before) => {
    const wide = r.wires * PITCH / 2, beside = wide + 1.5;
    wires.d.fill(1e3);
    for (const o of before) for (const l of o.s.lines) for (let i = 1; i < l.length; i++) for (const f of [0, 0.5]) { const id = wires.id(...along(l[i], sub(l[i - 1], l[i]), f)); if (id >= 0) wires.d[id] = 0; }
    // The plugs and pins of those still to come are not to be gone through either.
    for (const o of ribbons) if (o !== r && !before.some((q) => q.r === o)) for (const [pins, out, far] of [[o.ends.A, o.outA, o.longA + 6], [o.ends.B, o.outB, o.longB + 6]]) for (const p of pins) for (let q = 0; q <= far; q++) { const id = wires.id(...along(p, out, q)); if (id >= 0) wires.d[id] = 0; }
    wires.about(8);
    for (let i = 0; i < more.length; i++) more[i] = any[i] + (wires.d[i] === 0 ? 60 : wires.d[i] < beside ? 8 * (beside - wires.d[i]) / beside : 0) + (!r.moves && room.d[i] < 4 ? 30 : 0);
    // Straight out of each end, as far as there is room.
    const lead = (p, out, least, most) => { let s = least; while (s < most && all.far(...along(p, out, s + 1)) > 0 && wires.far(...along(p, out, s + 1 + beside)) > 0) s++; return along(p, out, s); };
    const A = lead(r.a, r.outA, r.longA + 1, r.longA + 8), B = lead(r.b, r.outB, r.longB + 1, r.longB + 16);
    // The wire inside a bend bends more than the middle one does, above all where they go apart to a row of pins.
    const { a, b } = turns.get(r), most = bends.get(r), row = Math.min(6, len(sub(r.ends.B.at(-1), r.ends.B[0])) / 2);
    const round = most < BEND ? { a: Math.min(a, most), b: b < BEND ? Math.min(b, most) : b + row / 2, all: most } : { a, b: b < BEND ? b : b + row / 2, all: most + wide / 2 };
    const stops = [A, ...r.via, B].map((p) => all.free(p, 8));
    if (stops.some((s) => s < 0)) return null;
    const legs = stops.slice(1).map((to, i) => all.way(stops[i], to, more));
    if (legs.some((l) => !l)) return null;
    const line = [r.a, A, ...legs.flat(), B, r.b], n = Math.max(24, Math.min(200, Math.round(Math.max(long(line), r.reach ?? 0) / TAUT))), each = long(line) / (n - 1);
    let p = even(line, n);
    const pinned = new Set(r.via.map((v) => p.reduce((best, q, i) => (len(sub(q, v)) < len(sub(p[best], v)) ? i : best), 0)));
    const stiff = [{ from: r.a, out: r.outA, far: r.longA + (a > 4 ? 2 : 1) }, { from: r.b, out: r.outB, far: r.longB + (b > 4 ? 2 : 1) }], hold = [0, 0], grids = r.moves ? [all] : [all, room];
    p = straight(p, stiff, hold);
    p = ease(grids, p, 5 + Math.max(0, r.wires - 2) * 0.45, hold, pinned, lies, before.length ? [wires, 2 + wide * 0.5] : null, round, stiff);
    p = straight(even(p, n), stiff, hold);
    const o = { r, p, round, ends: r.ends, each: long(p) / (n - 1), hold, stiff, pinned, roll: new Float32Array(n), loose: [], grids, walls: [all] };
    o.may = (to, was) => to[2] >= lies && grids.every((g) => g.farOf(to) >= Math.min(TOUCH, g.farOf(was)));
    o.s = strands(p, o.ends, o.roll, o.loose);
    return o;
  };
  // The wide ones first: they fit in fewer places. When some go through each other, those again, the other
  // way round and free to bend more, with the rest where they are.
  let again = [...ribbons].sort((p, q) => q.wires - p.wires), laid = [], best = null;
  for (let t = 0; t < 6 && again.length; t++) {
    laid = laid.filter((o) => !again.includes(o.r));
    for (const r of again) { const o = lay(r, laid); if (o) laid.push(o); }
    settle(laid, lies);
    const met = crossings(laid), hits = laid.map((o) => inside([{ grid: all }], o.s.lines, [o.ends.longA + 9, o.ends.longB + 16].map((v) => Math.ceil(v / o.each))));
    const n = Object.values(met).reduce((q, v) => q + v, 0) * 3 + hits.reduce((q, v) => q + v, 0);
    if (!best || n < best.n) best = { n, laid: laid.map((o) => ({ ...o, p: o.p.slice(), roll: o.roll.slice(), loose: Object.assign(o.loose.map((l) => l.slice()), { leaves: o.loose.leaves, pulls: o.loose.pulls }) })) };
    const bad = new Set(Object.keys(met).flatMap((k) => k.split(" ").map((i) => laid[i].r)));
    hits.forEach((v, i) => { if (v) bad.add(laid[i].r); });
    for (const r of bad) bends.set(r, bends.get(r) > 5 ? 5 : 3);
    again = laid.map((o) => o.r).filter((r) => bad.has(r)).reverse();
  }
  const of = (r) => best.laid.find((o) => o.r === r), paths = ribbons.map((r) => of(r)?.p ?? null), rolls = ribbons.map((r) => of(r)?.roll ?? null);
  return { paths, rolls, rounds: ribbons.map((r) => of(r)?.round), looses: ribbons.map((r) => of(r)?.loose ?? []), fixed: still, moving: bodies };
}

/** The points @pos, x, y and z of one after another, put through @m. */
function carried(pos, m) {
  const out = new Float32Array(pos.length);
  for (let i = 0; i < pos.length; i += 3) out.set(mul(m, pos[i], pos[i + 1], pos[i + 2]), i);
  return out;
}

/** Ribbons laid one by one, eased together until none is in another. */
function settle(all, floor) {
  for (let t = 0; t < 160; t++) {
    for (const o of all) {
      if (t % 5 === 4 && !o.pinned.size) { o.p = straight(even(o.p, o.p.length), o.stiff, o.hold); o.each = long(o.p) / (o.p.length - 1); }
      const { p, hold, pinned, grids } = o, was = p.map((q) => q), n = p.length;
      // It keeps the bends it has, and loses the corners: not pulled taut, it stays loose.
      const bend = (i) => (i < 1 || i > n - 2 ? [0, 0, 0] : was[i].map((v, k) => (was[i - 1][k] + was[i + 1][k]) / 2 - v));
      if (t < 150) for (let i = hold[0]; i < p.length - hold[1]; i++) {
        if (pinned.has(i)) continue;
        const [a, b, c] = [bend(i - 1), bend(i), bend(i + 1)], to = was[i].map((v, k) => v + (b[k] - (a[k] + c[k]) / 2) * 0.22 + b[k] * 0.08);
        for (const g of grids) { const far = g.farOf(to), clear = t < 80 ? AIR : 2.5; if (far < clear) { const u = g.outOf(was[i]); for (let k = 0; k < 3; k++) to[k] += u[k] * (clear - far) * 0.3; } }
        to[2] = Math.max(floor, to[2]);
        if (o.may(to, was[i])) p[i] = to;
      }
      for (let q = 0; q < (t < 130 ? 3 : 1); q++) limber(p, hold[0], n - hold[1], (i) => !pinned.has(i), o.may, o.round);
      o.s = strands(p, o.ends, o.roll, o.loose);
    }
    if (!apart(all) && t > 20) break;
  }
  // And the last of it only to round what the pushes left, its points as far from each other all along.
  for (let t = 0; t < 40; t++) {
    for (const o of all) {
      if (!o.pinned.size) { o.p = straight(even(o.p, o.p.length), o.stiff, o.hold); o.each = long(o.p) / (o.p.length - 1); }
      for (let q = 0; q < 2; q++) limber(o.p, o.hold[0], o.p.length - o.hold[1], (i) => !o.pinned.has(i), o.may, o.round);
      o.s = strands(o.p, o.ends, o.roll, o.loose);
    }
    apart(all);
  }
  for (const o of all) o.s = strands(o.p, o.ends, o.roll, o.loose, 40);
}

/**
 * A cable that hangs between two ends that move, a little further on: @p, its
 * points, are moved. The first and the last @hold are where the ends put them;
 * between them it bends little, falls as far as @floor, is no longer than
 * @each a piece, and stays @clear of @grids: [{ grid, to, from }], each with
 * the matrices from the cable's frame to its own and back, or none.
 */
export function hang(p, { hold, each, clear = AIR, grids, floor, round = { a: BEND, b: BEND, all: BEND }, rounds = 8 }) {
  const n = p.length, end = n - hold[1], bend = [0, 0, 0], any = () => true;
  for (let r = 0; r < rounds; r++) {
    // Stiff: it loses its corners and keeps its curves.
    const was = p.slice(), off = (i, k) => (i < 1 || i > n - 2 ? 0 : (was[i - 1][k] + was[i + 1][k]) / 2 - was[i][k]);
    for (let i = hold[0]; i < end; i++) {
      // And its points stay as far from each other, all of them.
      const a = was[i - 1], c = was[i + 1], q = was[i], u = c[0] - a[0], v = c[1] - a[1], w = c[2] - a[2], x = (a[0] + c[0]) / 2 - q[0], y = (a[1] + c[1]) / 2 - q[1], z = (a[2] + c[2]) / 2 - q[2];
      const on = 0.25 * (x * u + y * v + z * w) / (u * u + v * v + w * w || 1);
      bend[0] = q[0] + (x - (off(i - 1, 0) + off(i + 1, 0)) / 2) * 0.22 + x * TIGHT + u * on;
      bend[1] = q[1] + (y - (off(i - 1, 1) + off(i + 1, 1)) / 2) * 0.22 + y * TIGHT + v * on;
      bend[2] = q[2] + (z - (off(i - 1, 2) + off(i + 1, 2)) / 2) * 0.22 + z * TIGHT + w * on;
      bend[2] = Math.max(floor + 0.8, bend[2] - 0.006);
      p[i] = [bend[0], bend[1], bend[2]];
    }
    for (let q = 0; q < (r < rounds - 1 ? 1 : 4); q++) limber(p, hold[0], end, any, any, round);
    for (const s of [1, -1]) for (let j = 1; j < n; j++) {
      const i = s > 0 ? j : n - j, a = p[i - 1], b = p[i], l = Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2]), wa = i - 1 >= hold[0] && i - 1 < end ? 1 : 0, wb = i >= hold[0] && i < end ? 1 : 0;
      if (l <= each || !(wa + wb)) continue;
      for (let k = 0; k < 3; k++) { const v = (b[k] - a[k]) * (l - each) / l / (wa + wb); a[k] += v * wa; b[k] -= v * wb; }
    }
    for (const { grid, to, from } of grids) for (let i = hold[0]; i < end; i++) {
      const q = p[i];
      let x = q[0], y = q[1], z = q[2];
      if (to) { const X = x, Y = y, Z = z; x = to[0] * X + to[4] * Y + to[8] * Z + to[12]; y = to[1] * X + to[5] * Y + to[9] * Z + to[13]; z = to[2] * X + to[6] * Y + to[10] * Z + to[14]; }
      const far = grid.far(x, y, z);
      if (far >= clear) continue;
      // Near is only not liked; touching is not allowed.
      const o = grid.out(x, y, z), k = far < 2.5 ? Math.min(1, (2.5 - far) * 0.6 + 0.12) : (clear - far) * 0.08;
      for (let c = 0; c < 3; c++) q[c] += k * (from ? from[c] * o[0] + from[c + 4] * o[1] + from[c + 8] * o[2] : o[c]);
    }
    for (let i = hold[0]; i < end; i++) if (p[i][2] < floor + 0.8) p[i][2] = floor + 0.8;
  }
  return p;
}

/** What @lines, the wires as they are drawn, run into: how many of their points are inside something, between the bare ends. */
export function inside(grids, lines, skip) {
  let hits = 0;
  for (const l of lines) for (let i = skip[0]; i < l.length - skip[1]; i++) if (grids.some(({ grid, to }) => grid.farOf(to ? mul(to, l[i][0], l[i][1], l[i][2]) : l[i]) < Math.min(0.5, grid.cell / 2))) hits++;
  return hits;
}

if (typeof WorkerGlobalScope !== "undefined" && self instanceof WorkerGlobalScope) {
  self.onmessage = ({ data }) => {
    const { fixed, moving, ...ways } = route(data);
    self.postMessage({ ...ways, fixed: { ...fixed }, moving: moving.map((g) => g && { ...g }) }, [fixed.d.buffer, ...moving.filter(Boolean).map((g) => g.d.buffer)]);
  };
}
