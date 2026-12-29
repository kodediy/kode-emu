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
  const area = new Float64Array(n), unit = new Float64Array(n), place = new Int32Array(n), after = new Int32Array(n).fill(-1), first = [], last = [], at = new Map();
  const x = (i) => p.getX(i), y = (i) => p.getY(i), z = (i) => p.getZ(i);
  for (let i = 0; i < n; i += 3) {
    const bx = x(i + 1) - x(i), by = y(i + 1) - y(i), bz = z(i + 1) - z(i), cx = x(i + 2) - x(i), cy = y(i + 2) - y(i), cz = z(i + 2) - z(i);
    area[i] = by * cz - bz * cy; area[i + 1] = bz * cx - bx * cz; area[i + 2] = bx * cy - by * cx;
    const by_one = 1 / (Math.sqrt(area[i] * area[i] + area[i + 1] * area[i + 1] + area[i + 2] * area[i + 2]) || 1);
    for (let k = i; k < i + 3; k++) {
      unit[k] = area[k] * by_one;
      const key = `${Math.round(x(k) * 1e6)},${Math.round(y(k) * 1e6)},${Math.round(z(k) * 1e6)}`;   // to the micron
      let w = at.get(key);
      if (w === undefined) { at.set(key, w = first.length); first.push(k); } else after[last[w]] = k;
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
