// The black plug at the end of a jumper wire, a way or several side by side:
// 2.54 mm a way and 14 long, as Harwin's M20 drawing has them. In each way a
// window with the tongue that holds the contact, the contact seen behind it,
// and the hole its wire goes in by. The window and the tongue are not on that
// drawing: they are as wide and long as they look on the ones in a drawer.
// Millimetres; y goes from the pin to the wire, z out of the windows' side.

import * as THREE from "three";

const V = (...a) => new THREE.Vector3(...a);
const EDGE = 0.12;             // hardly rounded
const DEEP = 0.55;             // the window, down to the contact
const WINDOW = { half: 0.62, from: -2.1, to: 1.7 }, TONGUE = { half: 0.46, tip: -0.75 };
const HOLE = { half: 0.88, deep: 3 };

/** A plug of @ways, one every @pitch, @wide by @deep and @long; with @pin, its pins stick out as far as that. In two groups: the plastic and the metal. */
export function plug(ways, { pitch = 2.54, wide = 2.46 + pitch * (ways - 1), deep = 2.46, long = 14, windows = true, pin = 0 } = {}) {
  const black = [], metal = [], X = wide / 2, Y = long / 2, Z = deep / 2, at = Array.from({ length: ways }, (_, i) => (i - (ways - 1) / 2) * pitch);
  // A flat piece, its corners in a row, that looks along @out.
  const flat = (to, out, ...p) => {
    const n = V().subVectors(p[1], p[0]).cross(V().subVectors(p[2], p[0])), q = n.dot(out) < 0 ? p.reverse() : p;
    for (let i = 2; i < q.length; i++) to.push(q[0], q[i - 1], q[i]);
  };
  // The three ways round of a corner, an edge or a side: which of its sizes each goes with.
  const half = [X, Y, Z], put = (axis, a, b, c) => { const v = [0, 0, 0]; v[axis] = a; v[(axis + 1) % 3] = b; v[(axis + 2) % 3] = c; return V(...v); };
  for (let k = 0; k < 3; k++) {
    const [a, b, c] = [half[k], half[(k + 1) % 3], half[(k + 2) % 3]];
    for (const s of [1, -1]) {
      const holes = k === 1 && s > 0 ? at.map((x) => [x, HOLE.half, -HOLE.half, HOLE.half]) : k === 2 && s > 0 && windows ? at.map((x) => [x, WINDOW.half, WINDOW.from, WINDOW.to]) : [];
      if (!holes.length) flat(black, put(k, s, 0, 0), put(k, s * a, b - EDGE, c - EDGE), put(k, s * a, EDGE - b, c - EDGE), put(k, s * a, EDGE - b, EDGE - c), put(k, s * a, b - EDGE, EDGE - c));
      else {
        // Round the holes, one beside the other along x: between them, and over and under all.
        const v = k === 1 ? Z : Y, on = (x, w) => (k === 1 ? V(x, Y, w) : V(x, w, Z)), [, h, lo, hi] = holes[0], out = put(k, 1, 0, 0);
        const rect = (x0, x1, w0, w1) => flat(black, out, on(x0, w0), on(x1, w0), on(x1, w1), on(x0, w1));
        rect(EDGE - X, X - EDGE, EDGE - v, lo); rect(EDGE - X, X - EDGE, hi, v - EDGE);
        [EDGE - X, ...at.map((x) => x + h)].forEach((x, i) => rect(x, i < ways ? at[i] - h : X - EDGE, lo, hi));
        const down = k === 1 ? HOLE.deep : DEEP, floor = (p) => p.clone().addScaledVector(out, -down);
        for (const x of at) {
          const c4 = [on(x - h, lo), on(x + h, lo), on(x + h, hi), on(x - h, hi)], middle = on(x, (lo + hi) / 2);
          c4.forEach((p, i) => { const q = c4[(i + 1) % 4]; flat(black, middle.clone().sub(p.clone().add(q).multiplyScalar(0.5)), p, q, floor(q), floor(p)); });
          flat(k === 1 ? black : metal, out, ...c4.map(floor));
          if (k !== 2) continue;
          // The tongue comes from the wire's side, and goes in towards its tip.
          const t = TONGUE, up = Z - 0.04, tip = Z - 0.3, l = [V(x - t.half, hi, up), V(x + t.half, hi, up), V(x + t.half, t.tip, tip), V(x - t.half, t.tip, tip)], low = l.map((p) => V(p.x, p.y, Z - DEEP + 0.02));
          flat(black, out, ...l);
          for (const [i, j, to] of [[1, 2, V(1, 0, 0)], [2, 3, V(0, -1, 0)], [3, 0, V(-1, 0, 0)]]) flat(black, to, l[i], l[j], low[j], low[i]);
        }
      }
      // Its edges, between a side of @k and one of the next.
      for (const t of [1, -1]) flat(black, put(k, s, t, 0), put(k, s * a, t * (b - EDGE), c - EDGE), put(k, s * a, t * (b - EDGE), EDGE - c), put(k, s * (a - EDGE), t * b, EDGE - c), put(k, s * (a - EDGE), t * b, c - EDGE));
    }
  }
  for (const x of [1, -1]) for (const y of [1, -1]) for (const z of [1, -1]) flat(black, V(x, y, z), V(x * X, y * (Y - EDGE), z * (Z - EDGE)), V(x * (X - EDGE), y * Y, z * (Z - EDGE)), V(x * (X - EDGE), y * (Y - EDGE), z * Z));
  if (pin) for (const x of at) {
    const h = 0.32, sq = [[-h, -h], [h, -h], [h, h], [-h, h]];
    sq.forEach(([u, w], i) => { const [p, q] = sq[(i + 1) % 4]; flat(metal, V(u + p, 0, w + q), V(x + u, -Y, w), V(x + p, -Y, q), V(x + p, -Y - pin, q), V(x + u, -Y - pin, w)); });
    flat(metal, V(0, -1, 0), ...sq.map(([u, w]) => V(x + u, -Y - pin, w)));
  }
  const g = new THREE.BufferGeometry().setFromPoints([...black, ...metal]);
  g.computeVertexNormals();   // no point is shared: each piece stays flat
  g.addGroup(0, black.length, 0);
  g.addGroup(black.length, metal.length, 1);
  return g;
}
