// How much of the room each vertex of Kode's models sees, for ui/finish.js:
// one byte each, beside the model (web/models/NAME.shade). To be run again when
// a model changes; the micro servo has its own way of it, in ui/smoke.js.
//
//   node tools/models/shade.mjs NAME...
//
// take.py runs it. The pages of kode-emu are served from here, for they have three.js and the models.

import { readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { extname } from "node:path";

const { chromium } = createRequire(import.meta.url)("playwright");
const names = process.argv.slice(2);
if (!names.length) { console.error("node tools/models/shade.mjs NAME..."); process.exit(2); }

const root = new URL("../../", import.meta.url);
const PAGE = `<!DOCTYPE html><script type="importmap">{ "imports": { "three": "../vendor/three/three.module.js", "three/addons/": "../vendor/three/addons/" } }</script>`;
const TYPES = { ".js": "text/javascript", ".wasm": "application/wasm" };
const server = createServer((ask, answer) => {
  const path = new URL(ask.url, "http://here").pathname;
  try {
    const body = path === "/ui/" ? PAGE : readFileSync(new URL(path.startsWith("/ui/") ? `.${path}` : `web${path}`, root));
    answer.writeHead(200, { "Content-Type": path === "/ui/" ? "text/html" : TYPES[extname(path)] ?? "application/octet-stream" });
    answer.end(body);
  } catch { answer.writeHead(404); answer.end(); }
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));

const browser = await chromium.launch();
const page = await browser.newPage();
await page.goto(`http://127.0.0.1:${server.address().port}/ui/`);
for (const name of names) {
  const bytes = await page.evaluate(async (name) => {
    const { Vector3 } = await import("three"), { loader } = await import("./dot.js");
    const REACH = 0.012, RAYS = 48;   // what is further than 12 mm takes no light away
    const { scene } = await loader.loadAsync(`../models/${name}.glb`), meshes = [], v = new Vector3();
    scene.updateMatrixWorld(true);
    scene.traverse((o) => { if (o.isMesh) meshes.push(o); });
    const tris = [];
    for (const o of meshes) {
      if (o.material.transmission > 0) continue;   // light goes through it
      const p = o.geometry.attributes.position, ix = o.geometry.index;
      for (let i = 0; i < (ix ?? p).count; i++) { v.fromBufferAttribute(p, ix ? ix.getX(i) : i).applyMatrix4(o.matrixWorld); tris.push(v.x, v.y, v.z); }
    }
    // Boxes within boxes, four triangles in the last ones.
    const T = new Float64Array(tris), order = Uint32Array.from({ length: T.length / 9 }, (_, i) => i), nodes = [];
    const mid = (t, a) => T[t * 9 + a] + T[t * 9 + 3 + a] + T[t * 9 + 6 + a];
    const build = (from, to) => {
      const box = [Infinity, Infinity, Infinity, -Infinity, -Infinity, -Infinity], id = nodes.length, node = { box, from, to, a: 0, b: 0 };
      for (let i = from; i < to; i++) for (let k = 0; k < 9; k++) { const x = T[order[i] * 9 + k], a = k % 3; if (x < box[a]) box[a] = x; if (x > box[a + 3]) box[a + 3] = x; }
      nodes.push(node);
      if (to - from > 4) {
        const wide = [0, 1, 2].map((a) => box[a + 3] - box[a]), a = wide.indexOf(Math.max(...wide)), half = (from + to) >> 1;
        order.subarray(from, to).sort((x, y) => mid(x, a) - mid(y, a));
        node.a = build(from, half); node.b = build(half, to);
      }
      return id;
    };
    build(0, order.length);
    /** How far the first thing is from @o towards @d, up to REACH. */
    const cast = (ox, oy, oz, dx, dy, dz) => {
      let near = REACH;
      const todo = [0], ix = 1 / dx, iy = 1 / dy, iz = 1 / dz;
      while (todo.length) {
        const n = nodes[todo.pop()], b = n.box;
        const x0 = (b[0] - ox) * ix, x1 = (b[3] - ox) * ix, y0 = (b[1] - oy) * iy, y1 = (b[4] - oy) * iy, z0 = (b[2] - oz) * iz, z1 = (b[5] - oz) * iz;
        const enter = Math.max(Math.min(x0, x1), Math.min(y0, y1), Math.min(z0, z1), 0), leave = Math.min(Math.max(x0, x1), Math.max(y0, y1), Math.max(z0, z1), near);
        if (enter > leave) continue;
        if (n.a) { todo.push(n.a, n.b); continue; }
        for (let i = n.from; i < n.to; i++) {
          const t = order[i] * 9, ax = T[t], ay = T[t + 1], az = T[t + 2], e1x = T[t + 3] - ax, e1y = T[t + 4] - ay, e1z = T[t + 5] - az, e2x = T[t + 6] - ax, e2y = T[t + 7] - ay, e2z = T[t + 8] - az;
          const px = dy * e2z - dz * e2y, py = dz * e2x - dx * e2z, pz = dx * e2y - dy * e2x, det = e1x * px + e1y * py + e1z * pz;
          if (Math.abs(det) < 1e-18) continue;
          const sx = ox - ax, sy = oy - ay, sz = oz - az, u = (sx * px + sy * py + sz * pz) / det;
          if (u < 0 || u > 1) continue;
          const qx = sy * e1z - sz * e1y, qy = sz * e1x - sx * e1z, qz = sx * e1y - sy * e1x, w = (dx * qx + dy * qy + dz * qz) / det;
          if (w < 0 || u + w > 1) continue;
          const far = (e2x * qx + e2y * qy + e2z * qz) / det;
          if (far > 0 && far < near) near = far;
        }
      }
      return near;
    };
    // The same rays for all, more of them the more they face out: a sunflower's seeds.
    const seeds = Array.from({ length: RAYS }, (_, i) => { const r = Math.sqrt((i + 0.5) / RAYS), a = i * 2.39996; return [r * Math.cos(a), r * Math.sin(a), Math.sqrt(1 - r * r)]; });
    const n = new Vector3(), s = new Vector3(), t = new Vector3();
    /** How open @p is towards @n, from 0 to 1: something near takes more than something far. */
    const open = (p, n) => {
      s.set(Math.abs(n.x) > 0.7 ? 0 : 1, Math.abs(n.x) > 0.7 ? 1 : 0, 0).cross(n).normalize();
      t.crossVectors(n, s);
      const x = p.x + n.x * 3e-5, y = p.y + n.y * 3e-5, z = p.z + n.z * 3e-5;
      let sum = 0;
      for (const [a, b, c] of seeds) sum += (cast(x, y, z, a * s.x + b * t.x + c * n.x, a * s.y + b * t.y + c * n.y, a * s.z + b * t.z + c * n.z) / REACH) ** 0.5;
      return sum / RAYS;
    };
    // Each vertex takes what the triangles around it see from inside them, by their size: a flat face has
    // its vertices at its edges alone, and one down in a corner would darken it all. What something lies
    // on, as a label, is seen by nobody, and says nothing of the face around it.
    const FROM = [[1, 1, 1], [4, 1, 1], [1, 4, 1], [1, 1, 4]], COVERED = 4e-4, at0 = new Vector3();
    // A flat face of metal is one sheen: with its vertices at its edges alone, what each sees would
    // run along its triangles and draw them. So the whole face takes what it sees on average.
    const LEVEL = 0.9999, way = new Vector3();
    const faces = (o, tris, sum, size) => {
      const p = o.geometry.attributes.position, normal = o.geometry.attributes.normal, up = Array.from({ length: p.count }, (_, i) => i), first = new Map();
      const root = (i) => { while (up[i] !== i) i = up[i] = up[up[i]]; return i; };
      for (let i = 0; i < p.count; i++) {   // the same place facing the same way is one vertex, whatever its seams
        way.fromBufferAttribute(normal, i);
        const key = [p.getX(i), p.getY(i), p.getZ(i)].map((x) => Math.round(x * 1e6)) + "/" + [way.x, way.y, way.z].map((x) => Math.round(x * 50));
        if (first.has(key)) up[i] = root(first.get(key)); else first.set(key, i);
      }
      const level = tris.filter(({ level }) => level), all = new Map();
      for (const { at } of level) { up[root(at[1])] = root(at[0]); up[root(at[2])] = root(at[0]); }
      for (const { at, sees, seen, area } of level) { const f = all.get(root(at[0])) ?? all.set(root(at[0]), [0, 0]).get(root(at[0])); f[0] += sees * area; f[1] += seen * area; }
      for (const { at } of level) for (const a of at) { const f = all.get(root(a)); if (f[1]) [sum[a], size[a]] = f; }
    };
    const out = [], P = [0, 1, 2].map(() => new Vector3()), N = [0, 1, 2].map(() => new Vector3()), side = new Vector3();
    for (const o of meshes) {
      const p = o.geometry.attributes.position, normal = o.geometry.attributes.normal, ix = o.geometry.index;
      const sum = new Float64Array(p.count), size = new Float64Array(p.count), tris = [];
      for (let i = 0; i < (ix ?? p).count; i += 3) {
        const at = [0, 1, 2].map((k) => (ix ? ix.getX(i + k) : i + k));
        at.forEach((a, k) => { P[k].fromBufferAttribute(p, a).applyMatrix4(o.matrixWorld); N[k].fromBufferAttribute(normal, a).transformDirection(o.matrixWorld); });
        n.copy(N[0]).add(N[1]).add(N[2]).normalize();
        const area = side.subVectors(P[1], P[0]).cross(at0.subVectors(P[2], P[0])).length() + 1e-15;
        let sees = 0, seen = 0;
        for (const [a, b, c] of area < 1e-8 ? FROM.slice(0, 1) : FROM) {
          v.set(0, 0, 0).addScaledVector(P[0], a).addScaledVector(P[1], b).addScaledVector(P[2], c).divideScalar(a + b + c);
          if (cast(v.x + n.x * 1e-6, v.y + n.y * 1e-6, v.z + n.z * 1e-6, n.x + 1e-9, n.y + 1e-9, n.z + 1e-9) < COVERED) continue;
          sees += open(v, n); seen++;
        }
        if (!seen) continue;
        if (o.material.metalness > 0.5) tris.push({ at, sees, seen, area, level: N[0].dot(N[1]) > LEVEL && N[0].dot(N[2]) > LEVEL && N[1].dot(N[2]) > LEVEL });
        for (const a of at) { sum[a] += sees * area; size[a] += area * seen; }
      }
      faces(o, tris, sum, size);
      for (let i = 0; i < p.count; i++) out.push(Math.round(255 * (size[i] ? sum[i] / size[i] : 1)));
    }
    return out;
  }, name);
  writeFileSync(new URL(`web/models/${name}.shade`, root), Uint8Array.from(bytes));
  console.log(name, bytes.length, "vertices, on average", Math.round(bytes.reduce((a, b) => a + b, 0) / bytes.length / 2.55), "%");
}
await browser.close();
server.close();
