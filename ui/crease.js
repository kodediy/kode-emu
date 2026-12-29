import * as THREE from "three";

/**
 * Flat faces flat, round ones round: at each corner, the normals of the faces
 * around it that turn less than @angle, the big ones weighing more. three's
 * toCreasedNormals counts them all the same, and the slivers of a rounded edge
 * then dent the flat wall beside it.
 */
export function creased(indexed, angle) {
  const g = indexed.toNonIndexed(), p = g.attributes.position, n = p.count, least = Math.cos(angle);
  const faces = [], at = new Map(), keys = [];
  const [a, b, c] = [0, 1, 2].map(() => new THREE.Vector3());
  for (let i = 0; i < n; i += 3) {
    a.fromBufferAttribute(p, i); b.fromBufferAttribute(p, i + 1); c.fromBufferAttribute(p, i + 2);
    const area = b.clone().sub(a).cross(c.clone().sub(a)), f = { area, unit: area.clone().normalize() };
    faces.push(f);
    for (const v of [a, b, c]) {
      const k = `${Math.round(v.x * 1e6)},${Math.round(v.y * 1e6)},${Math.round(v.z * 1e6)}`;   // to the micron
      keys.push(k);
      if (at.has(k)) at.get(k).push(f); else at.set(k, [f]);
    }
  }
  const out = new Float32Array(n * 3), sum = new THREE.Vector3();
  for (let i = 0; i < n; i++) {
    const own = faces[(i / 3) | 0].unit;
    sum.set(0, 0, 0);
    for (const f of at.get(keys[i])) if (f.unit.dot(own) > least) sum.add(f.area);
    sum.normalize().toArray(out, i * 3);
  }
  g.setAttribute("normal", new THREE.BufferAttribute(out, 3));
  return g;
}
