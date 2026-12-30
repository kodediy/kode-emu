import * as THREE from "three";

/**
 * Flat faces flat, round ones round: at each corner, the normals of the faces
 * around it that turn less than @angle, the big ones weighing more. three's
 * toCreasedNormals counts them all the same, and the slivers of a rounded edge
 * then dent the flat wall beside it.
 */
export function creased(indexed, angle) {
  const g = indexed.toNonIndexed(), p = g.attributes.position, n = p.count, least = Math.cos(angle);
  // Of each face its area, as long as it is big, and the same 1 long; of each corner, the place it is at, with the
  // corners there one after another. In plain numbers: a small thing for each is thousands of them to be cleaned up.
  const area = new Float64Array(n), unit = new Float64Array(n), place = new Int32Array(n), after = new Int32Array(n).fill(-1), first = new Int32Array(n), last = new Int32Array(n);
  // Where each place is found: by its microns, in the first room free from the one they point to.
  const rooms = 2 << Math.ceil(Math.log2(n || 1)), at = new Int32Array(rooms).fill(-1), micron = new Int32Array(n * 3);
  let places = 0;
  const x = (i) => p.getX(i), y = (i) => p.getY(i), z = (i) => p.getZ(i);
  for (let i = 0; i < n; i += 3) {
    const bx = x(i + 1) - x(i), by = y(i + 1) - y(i), bz = z(i + 1) - z(i), cx = x(i + 2) - x(i), cy = y(i + 2) - y(i), cz = z(i + 2) - z(i);
    area[i] = by * cz - bz * cy; area[i + 1] = bz * cx - bx * cz; area[i + 2] = bx * cy - by * cx;
    const by_one = 1 / (Math.sqrt(area[i] * area[i] + area[i + 1] * area[i + 1] + area[i + 2] * area[i + 2]) || 1);
    for (let k = i; k < i + 3; k++) {
      unit[k] = area[k] * by_one;
      const X = Math.round(x(k) * 1e6), Y = Math.round(y(k) * 1e6), Z = Math.round(z(k) * 1e6);
      let room = (Math.imul(Math.imul(X, 73856093) ^ Math.imul(Y, 19349663) ^ Math.imul(Z, 83492791), 0x9e3779b1) >>> 7) & (rooms - 1), w;
      while ((w = at[room]) >= 0 && (micron[w * 3] !== X || micron[w * 3 + 1] !== Y || micron[w * 3 + 2] !== Z)) room = (room + 1) & (rooms - 1);
      if (w < 0) { at[room] = w = places++; micron[w * 3] = X; micron[w * 3 + 1] = Y; micron[w * 3 + 2] = Z; first[w] = k; } else after[last[w]] = k;
      last[w] = k; place[k] = w;
    }
  }
  const out = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) {
    const own = i - i % 3;
    let u = 0, v = 0, w = 0;
    for (let k = first[place[i]]; k >= 0; k = after[k]) {
      const f = k - k % 3;
      if (unit[f] * unit[own] + unit[f + 1] * unit[own + 1] + unit[f + 2] * unit[own + 2] > least) { u += area[f]; v += area[f + 1]; w += area[f + 2]; }
    }
    const one = 1 / (Math.sqrt(u * u + v * v + w * w) || 1);
    out[i * 3] = u * one; out[i * 3 + 1] = v * one; out[i * 3 + 2] = w * one;
  }
  g.setAttribute("normal", new THREE.BufferAttribute(out, 3));
  return g;
}
