// Where wires go: round what is solid, through whatever openings there are.
// No three.js here: it runs in a worker (and in node, for its tests).
// Millimetres; z is up.

/** Closer than this to something solid, a wire touches it. */
const TOUCH = 1;
/** The most cells of a grid: about a second of work. */
const CELLS = 1.2e6;

const mul = (m, x, y, z) => [m[0] * x + m[4] * y + m[8] * z + m[12], m[1] * x + m[5] * y + m[9] * z + m[13], m[2] * x + m[6] * y + m[10] * z + m[14]];
const sub = (a, b) => a.map((v, i) => v - b[i]);
const len = (a) => Math.hypot(...a);
/** @a, @k of the way along @d from it. */
export const along = (a, d, k) => a.map((v, i) => v + d[i] * k);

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

  /** The cheapest way over free cells from cell @from to cell @to; @more is what each cell costs besides. */
  way(from, to, more) {
    const { d, cell, n: [a, b, c] } = this, N = d.length, WANT = 7;
    const cost = new Float32Array(N).fill(Infinity), came = new Int32Array(N).fill(-1), done = new Uint8Array(N);
    const step = [];
    for (let z = -1; z <= 1; z++) for (let y = -1; y <= 1; y++) for (let x = -1; x <= 1; x++) if (x || y || z) step.push([x, y, z, x + a * (y + b * z), Math.hypot(x, y, z)]);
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
        const [ox, oy, oz, o, l] = step[q], X = x + ox, Y = y + oy, Z = z + oz;
        if (X < 0 || Y < 0 || Z < 0 || X >= a || Y >= b || Z >= c) continue;
        const j = i + o, far = d[j];
        if (far === 0 || done[j]) continue;
        // Tight places only when there is no other way.
        const g = cost[i] + l * (1 + more[j] + (far <= cell * 1.01 ? 25 : far < WANT ? 1.5 * (WANT - far) / WANT : 0));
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

/** A stiff cable eased onto its way: smooth, @clear of what is solid in each of @grids; it starts and ends straight for @hold points. */
function ease(grids, p, clear, hold, pinned, floor) {
  for (let r = 0; r < 280; r++) {
    const was = p.map((q) => [...q]);
    for (let i = hold[0]; i < p.length - hold[1]; i++) {
      if (pinned.has(i)) continue;
      const to = was[i].map((v, k) => v + ((was[i - 1][k] + was[i + 1][k]) / 2 - v) * 0.5);
      to[2] = Math.max(floor, to[2] - 0.02);
      // The last rounds only smooth what the pushes left.
      if (r < 260) for (const grid of grids) { const far = grid.far(...to); if (far < clear) { const o = grid.out(...was[i]), k = Math.min(0.6, (clear - far) * 0.35); to.forEach((_, q) => { to[q] += o[q] * k; }); } }
      // Never into it, nor through it.
      if (grids.every((grid) => grid.far(...to) >= Math.min(TOUCH, grid.far(...was[i])))) p[i] = to;
    }
  }
  return p;
}

const TAUT = 2;   // mm between the points of a way

/**
 * The way of each of @ribbons round what is solid:
 *   fixed     the meshes that stand still
 *   moving    [{ meshes, start, poses }]: those of each body that moves, in its own
 *             frame; where it is as it all starts, and other places it goes to
 *   ribbons   [{ a, outA, longA, b, outB, longB, wires, via, moves }]: from a to b,
 *             leaving each straight along its out, for its long at least; via, points to go by
 *   floor     how high the table is: a wire lies on it, and falls to it
 *   front     { m, min, max }: a box, in the frame @m takes a point to, with wires only if they must
 * Gives { paths, fixed, moving }: a line for each, or null where there is no way
 * but through something, and the grids, to follow what moves later.
 */
export function route({ fixed, moving, ribbons, front, floor }) {
  const lies = floor + 0.8;
  // Room for them all, with some around.
  const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity], round = 45;
  for (const r of ribbons) for (const p of [r.a, r.b, along(r.a, r.outA, 25), along(r.b, r.outB, 30), ...r.via]) p.forEach((v, i) => { min[i] = Math.min(min[i], v - round); max[i] = Math.max(max[i], v + round); });
  // Up to over the highest of all, where there is nothing: the sides may cut through a piece.
  for (const { pos } of fixed) for (let i = 2; i < pos.length; i += 3) if (pos[i] + 5 > max[2]) max[2] = pos[i] + 5;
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
    const solid = [];
    for (let k = 0; k < g.d.length; k++) if (g.d[k] === 0) solid.push(g.at(k));
    const put = (m, f) => { for (const p of solid) { const id = all.id(...mul(m, ...p)); if (id >= 0) f(id); } };
    put(moving[i].start, (id) => { all.d[id] = 0; });
    for (const m of moving[i].poses) put(m, (id) => { swept[id] = 1; });
    g.close().measure();
  });
  still.close().measure();
  all.close().measure();
  const room = Grid.over(min, max);
  for (let i = 0; i < swept.length; i++) if (swept[i]) room.d[i] = 0;
  room.measure();
  // What each cell costs any wire: up in the air a little, in front of the module more, under the table no way.
  const taken = new Uint8Array(all.d.length), any = new Float32Array(all.d.length), more = new Float32Array(all.d.length), { cell, n: [nx, ny, nz] } = all;
  for (let z = 0, i = 0; z < nz; z++) for (let y = 0; y < ny; y++) for (let x = 0; x < nx; x++, i++) {
    const X = min[0] + x * cell, Y = min[1] + y * cell, Z = min[2] + z * cell, high = Z - floor;
    any[i] = high < 0 ? 1e4 : 0.6 * Math.min(1, high / 40);
    if (!front) continue;
    const { m, min: lo, max: hi } = front, v = m[1] * X + m[5] * Y + m[9] * Z + m[13];
    if (v < lo[1] || v > hi[1]) continue;
    const u = m[0] * X + m[4] * Y + m[8] * Z + m[12], w = m[2] * X + m[6] * Y + m[10] * Z + m[14];
    if (u > lo[0] && u < hi[0] && w > lo[2] && w < hi[2]) any[i] += 4;
  }
  const paths = ribbons.map(() => null);
  // The wide ones first: they fit in fewer places.
  for (const r of [...ribbons].sort((p, q) => q.wires - p.wires)) {
    for (let i = 0; i < more.length; i++) more[i] = any[i] + taken[i] * 14 + (!r.moves && room.d[i] < 4 ? 30 : 0);
    // Straight out of each end, as far as there is room.
    const lead = (p, out, least, most) => { let s = least; while (s < most && all.far(...along(p, out, s + 1)) > 0) s++; return along(p, out, s); };
    const A = lead(r.a, r.outA, r.longA + 1, r.longA + 5), B = lead(r.b, r.outB, r.longB + 1, r.longB + 16);
    const stops = [A, ...r.via, B].map((p) => all.free(p, 8));
    if (stops.some((s) => s < 0)) continue;
    const legs = stops.slice(1).map((to, i) => all.way(stops[i], to, more));
    if (legs.some((l) => !l)) continue;
    const line = [r.a, A, ...legs.flat(), B, r.b], n = Math.max(24, Math.min(160, Math.round(long(line) / TAUT))), p = even(line, n), each = long(line) / (n - 1);
    const pinned = new Set(r.via.map((v) => p.reduce((best, q, i) => (len(sub(q, v)) < len(sub(p[best], v)) ? i : best), 0)));
    const hold = [Math.max(1, Math.ceil((r.longA + 2) / each)), Math.max(1, Math.ceil((r.longB + 2) / each))];
    ease(r.moves ? [all] : [all, room], p, 4.5 + Math.max(0, r.wires - 2) * 0.45, hold, pinned, lies);
    paths[ribbons.indexOf(r)] = even(p, n);
    // The next ones go beside it, not through it.
    const wide = Math.ceil(0.625 * r.wires / all.cell) + 1;
    for (const q of p.slice(4, -4)) for (let x = -wide; x <= wide; x++) for (let y = -wide; y <= wide; y++) for (let z = -wide; z <= wide; z++) { const i = all.id(q[0] + x * all.cell, q[1] + y * all.cell, q[2] + z * all.cell); if (i >= 0 && Math.hypot(x, y, z) <= wide) taken[i] = 1; }
  }
  return { paths, fixed: still, moving: bodies };
}

/**
 * A cable that hangs between two ends that move, a little further on: @p, its
 * points, are moved. The first and the last @hold are where the ends put them;
 * between them it bends little, falls as far as @floor, is no longer than
 * @each a piece, and stays @clear of @grids: [{ grid, to, from }], each with
 * the matrices from the cable's frame to its own and back, or none.
 */
export function hang(p, { hold, each, clear, grids, floor, rounds = 8 }) {
  const n = p.length, end = n - hold[1];
  for (let r = 0; r < rounds; r++) {
    for (let i = hold[0]; i < end; i++) {
      const q = p[i], a = p[i - 1], b = p[i + 1];
      for (let k = 0; k < 3; k++) q[k] += ((a[k] + b[k]) / 2 - q[k]) * 0.4;
      q[2] = Math.max(floor + 0.8, q[2] - 0.006);
    }
    for (const s of [1, -1]) for (let j = 1; j < n; j++) {
      const i = s > 0 ? j : n - j, a = p[i - 1], b = p[i], l = Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2]), wa = i - 1 >= hold[0] && i - 1 < end ? 1 : 0, wb = i >= hold[0] && i < end ? 1 : 0;
      if (l <= each || !(wa + wb)) continue;
      for (let k = 0; k < 3; k++) { const v = (b[k] - a[k]) * (l - each) / l / (wa + wb); a[k] += v * wa; b[k] -= v * wb; }
    }
    for (const { grid, to, from } of grids) for (let i = hold[0]; i < end; i++) {
      const q = p[i];
      let [x, y, z] = q;
      if (to) { const X = x, Y = y, Z = z; x = to[0] * X + to[4] * Y + to[8] * Z + to[12]; y = to[1] * X + to[5] * Y + to[9] * Z + to[13]; z = to[2] * X + to[6] * Y + to[10] * Z + to[14]; }
      const far = grid.far(x, y, z);
      if (far >= clear) continue;
      const [u, v, w] = grid.out(x, y, z), k = Math.min(1, (clear - far) * 0.6);
      for (let c = 0; c < 3; c++) q[c] += k * (from ? from[c] * u + from[c + 4] * v + from[c + 8] * w : [u, v, w][c]);
    }
  }
  return p;
}

/** What @lines, the wires as they are drawn, run into: how many of their points are inside something, between the bare ends. */
export function inside(grids, lines, skip) {
  let hits = 0;
  for (const l of lines) for (let i = skip[0]; i < l.length - skip[1]; i++) if (grids.some(({ grid, to }) => grid.far(...(to ? mul(to, ...l[i]) : l[i])) < Math.min(0.5, grid.cell / 2))) hits++;
  return hits;
}

if (typeof WorkerGlobalScope !== "undefined" && self instanceof WorkerGlobalScope) {
  self.onmessage = ({ data }) => {
    const { paths, fixed, moving } = route(data);
    self.postMessage({ paths, fixed: { ...fixed }, moving: moving.map((g) => g && { ...g }) }, [fixed.d.buffer, ...moving.filter(Boolean).map((g) => g.d.buffer)]);
  };
}
