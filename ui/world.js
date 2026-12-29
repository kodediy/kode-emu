// What the servos move: the bodies of the project's MuJoCo scene, drawn where
// kode-emu's physics says they are. MuJoCo's metres, z up, are this.group's
// own frame; the group turns them into the table's millimetres, y up.

import * as THREE from "three";
import { GLASS, loader } from "./dot.js";
import { Smoke } from "./smoke.js";
import { called } from "./words.js";
import { RoundedBoxGeometry } from "./vendor/RoundedBoxGeometry.js";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";

/** The picture is this far behind the last pose heard, so there is always a next one to go to. */
const BEHIND_MS = 34;
/** Bodies' poses are seven numbers; servos' states, three. */
const POSE = 7, SERVO = 3;
/** The trail: its marks, how long it lasts, and how thick it is where the tip goes slowly. */
const TRAIL = { most: 2400, ms: 14000, r: 0.0009, step: 0.0007 };
export const SERVO_OUTSIDE = /^(CASE|LABEL|OUTPUT)/;

/** Kode's models, by what a site called kode:… names. */
const MODELS = { "tt-motor": "kode-dc-motor", "dc-motor": "kode-dc-motor", servo: "kode-servo", "tt-wheel": "tt-wheel" };

/** The plain shape of a Kode micro servo: its two corners, in metres. */
const SERVO_SHAPE = [[-0.0061, -0.01085, 0], [0.0061, 0.02165, 0.0325]];

const quat = ([w, x, y, z]) => new THREE.Quaternion(x, y, z, w);

/**
 * Flat faces flat, round ones round: at each corner, the normals of the faces
 * around it that turn less than @angle, the big ones weighing more. three's
 * toCreasedNormals counts them all the same, and the slivers of a rounded edge
 * then dent the flat wall beside it.
 */
function creased(indexed, angle) {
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

/** Is @o under @top? */
const under = (o, top) => { for (; o; o = o.parent) if (o === top) return true; return false; };

/** What is inside something gets little of the room's light: three.js would have it shine as if it lay on the table. */
function dim(model, room, cases = []) {
  const done = new Map();
  const dimmed = (from) => {
    if (!done.has(from)) {
      // clone() leaves these two behind, and the smoked case is made of them.
      // The room is given to each: of the scene's own, three.js does not heed how much.
      const { onBeforeCompile, customProgramCacheKey } = from;
      done.set(from, Object.assign(from.clone(), { envMap: room, envMapIntensity: 0.14, onBeforeCompile, customProgramCacheKey }));
    }
    return done.get(from);
  };
  model.traverse((o) => { if (o.isMesh) o.material = dimmed(o.material); });
  for (const c of cases) Object.assign(c, { clear: dimmed(c.clear), plain: dimmed(c.plain) });
}

/** A small see-through part, in the simple way: light bent through it would
 *  have the whole table drawn a second time. Milky, as a motor's clamp, or
 *  clear, as a camera's lens: of that, only its shine is seen. */
export function drawnOnce(model) {
  model.traverse((o) => {
    if (!(o.isMesh && o.material.transmission > 0)) return;
    if (o.material.roughness < 0.1) o.material = GLASS;
    else o.material = Object.assign(o.material.clone(), { transmission: 0, transparent: true, opacity: 0.75 });
  });
}

/**
 * The GLB beside the file of @mesh (y up, metres), as one shape in the frame
 * MuJoCo keeps that mesh in, and its materials. Null when it is not where
 * @shape, the physics' own, is: exported in another pose, or before a change.
 */
async function look(i, mesh, shape) {
  const { scene } = await loader.loadAsync(`../api/scene/look/${i}`), parts = [], materials = [];
  scene.rotation.x = Math.PI / 2;
  scene.updateMatrixWorld(true);
  const into = new THREE.Matrix4().compose(new THREE.Vector3(...mesh.pos), quat(mesh.quat), new THREE.Vector3(1, 1, 1)).invert();
  scene.traverse((o) => {
    if (!o.isMesh) return;
    const g = new THREE.BufferGeometry(), n = o.geometry.attributes.position.count;
    // Whatever way the file keeps its numbers, and all with the same ones: only so are they one.
    for (const [name, size] of [["position", 3], ["normal", 3], ["uv", 2]]) {
      const from = o.geometry.attributes[name], to = new THREE.BufferAttribute(new Float32Array(n * size), size);
      for (let k = 0; from && k < n; k++) for (let c = 0; c < size; c++) to.setComponent(k, c, from.getComponent(k, c));
      g.setAttribute(name, to);
    }
    g.setIndex(o.geometry.index ?? [...Array(n).keys()]);
    if (!o.geometry.attributes.normal) g.computeVertexNormals();
    parts.push(g.applyMatrix4(into.clone().multiply(o.matrixWorld)));
    materials.push(o.material);
  });
  const all = parts.length ? mergeGeometries(parts, true) : null;
  if (!all) return null;
  for (const g of [all, shape]) g.computeBoundingBox();
  const [a, b] = [all.boundingBox, shape.boundingBox];
  if (a.min.distanceTo(b.min) > 0.001 || a.max.distanceTo(b.max) > 0.001) return null;
  return { shape: all, material: materials.length > 1 ? materials : materials[0] };
}

/** Groups 3 and up are what only the physics sees. */
const unseen = (g) => g.group >= 3;

/** What geom @g is drawn with. */
function shapeOf(g, meshes) {
  const [x, y, z] = g.size;
  let shape = null;
  if (g.kind === "mesh") shape = meshes[g.mesh];
  else if (g.kind === "box") { const r = Math.min(x, y, z) * 0.12; shape = new RoundedBoxGeometry(2 * x, 2 * y, 2 * z, 3, r); }
  else if (g.kind === "sphere") shape = new THREE.SphereGeometry(x, 32, 20);
  else if (g.kind === "ellipsoid") shape = new THREE.SphereGeometry(1, 32, 20).scale(x, y, z);
  else if (g.kind === "cylinder") shape = new THREE.CylinderGeometry(x, x, 2 * y, 40).rotateX(Math.PI / 2);
  else if (g.kind === "capsule") shape = new THREE.CapsuleGeometry(x, 2 * y, 10, 28).rotateX(Math.PI / 2);
  return shape;
}

export class World {
  constructor(stage, { scene, project }, library = []) {
    this.library = library;   // Kode's parts, as GET /api/library gives them
    this.about = scene;
    this.stage = stage;
    this.smoke = new Smoke(stage);
    this.project = project;
    this.group = new THREE.Group();
    this.group.rotation.x = -Math.PI / 2;
    this.group.scale.setScalar(1000);
    stage.scene.add(this.group);
    this.bodies = scene.bodies.map((b) => {
      const g = new THREE.Group();
      g.matrixAutoUpdate = true;
      this.group.add(g);
      return Object.assign(g, { name: b.name ?? "" });
    });
    this.heard = [];      // the poses not drawn yet, and the one before
    this.servos = [];     // [sent, is, torque] of each
    this.pieces = new Map();
    this.shapes = null;   // what only the physics sees, once somebody asks for it
    this.laid = [];       // what lies fixed on the table and is no piece, as a track
    this.drawn = [];      // each mesh of the project's: { mesh, from: its number, body }
    this.seats = [];      // Kode's own models, by the site they are on: { name, body, model, pins }
    this.trailOn = true;
    stage.moving.push((dt) => this.move(dt));
  }

  /** The mesh of each number in @which, by its number. */
  async meshes(which) {
    const all = [];
    await Promise.all([...which].map(async (i) => {
      const b = await (await fetch(`../api/scene/mesh/${i}`)).arrayBuffer();
      const [nv, nf] = new Uint32Array(b, 0, 2), g = new THREE.BufferGeometry();
      g.setAttribute("position", new THREE.BufferAttribute(new Float32Array(b, 8, nv * 3), 3));
      g.setIndex(new THREE.BufferAttribute(new Uint32Array(b, 8 + nv * 12, nf * 3), 1));
      all[i] = creased(g, 0.7);
    }));
    return all;
  }

  async load() {
    // What only the physics sees may be thousands of them: see().
    const meshes = await this.meshes(new Set(this.about.geoms.filter((g) => g.kind === "mesh" && !unseen(g)).map((g) => g.mesh)));
    // What is seen: the design's own colours and finer curves, where the project brings them.
    this.looks = await Promise.all(this.about.meshes.map(async (m, i) => {
      if (!m.look || !meshes[i]) return null;
      const file = m.file.split("/").pop().replace(/\.[^.]*$/, ".glb"), l = await look(i, m, meshes[i]).catch((e) => (console.error(`${file}: ${e.message ?? e}`), undefined));
      if (l === null) console.error(`${file} is not the shape of the mesh beside it, or not in its place: that mesh is drawn. Export both again from the design.`);
      return l;
    }));
    this.about.geoms.forEach((g, i) => unseen(g) || this.draw(g, i, meshes));
    await Promise.all([this.kodeServos(), this.kodeModels()]);
    const tip = this.about.sites.find((s) => /^tip/i.test(s.name ?? ""));
    if (tip) this.trail(tip);
    this.bodies.forEach((o, i) => { const { pos, quat: q } = this.about.bodies[i].starts; o.position.set(...pos); o.quaternion.copy(quat(q)); });
    this.group.updateMatrixWorld(true);
    for (const s of this.seats) if (this.closedIn(s)) dim(s.model, this.stage.scene.environment, this.smoke.models.find((m) => m.model === s.model)?.cases);
  }

  /** Show what the physics touches with, or hide it. */
  async see(on) {
    this.seen = on;
    this.shapes ??= (async () => {
      const all = this.about.geoms.filter(unseen), meshes = await this.meshes(new Set(all.filter((g) => g.kind === "mesh").map((g) => g.mesh)));
      const material = new THREE.MeshBasicMaterial({ color: "#FF3D81", wireframe: true, transparent: true, opacity: 0.5 });
      return all.flatMap((g) => {
        const shape = shapeOf(g, meshes);
        if (!shape) return [];
        const m = new THREE.Mesh(shape, material);
        m.raycast = () => {};
        this.put(m, g);
        return [m];
      });
    })();
    (await this.shapes).forEach((m) => { m.visible = this.seen; });
  }

  put(m, g) {
    m.position.set(...g.pos);
    m.quaternion.copy(quat(g.quat));
    this.bodies[g.body].add(m);
  }

  /** Is the model of seat @s inside something printed? Most ways out of its middle meet a wall. */
  closedIn({ model, body }) {
    const walls = [...this.pieces.values()].flatMap((p) => p.meshes).filter((o) => o.visible && !under(o, model) && under(o, this.bodies[body]));
    const from = new THREE.Box3().setFromObject(model).getCenter(new THREE.Vector3()), ray = new THREE.Raycaster();
    const ways = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
    return ways.filter((w) => { ray.set(from, new THREE.Vector3(...w)); return ray.intersectObjects(walls, false).length; }).length >= 4;
  }

  /** The part of parts.json a mesh is printed or drawn from. */
  partOf(mesh) {
    // By its name, whatever each is kept as: chassis.stl moves, chassis.3mf is printed.
    const stem = (f) => f.split("/").pop().replace(/\.[^.]*$/, ""), file = stem(this.about.meshes[mesh]?.file ?? "");
    return (p) => file !== "" && [p.model, p.print?.file, p.part && p.id, p.part?.replace("kode:", "")].some((f) => f && stem(f) === file);
  }

  /** Does anything move body @i: is it loose, or held by a servo? */
  moves(i) {
    for (; i > 0; i = this.about.bodies[i].parent) if (this.about.bodies[i].loose || this.about.servos.some((s) => s.moves === i)) return true;
    return false;
  }

  /** What everything joined to body @i weighs, itself too, in kg. The table (0) joins nothing. */
  massOfAll(i) {
    const { bodies } = this.about, root = (j) => { while (bodies[j].parent > 0) j = bodies[j].parent; return j; };
    return i > 0 ? bodies.reduce((sum, b, j) => sum + (j > 0 && root(j) === root(i) ? b.mass : 0), 0) : 0;
  }

  draw(g, i, meshes) {
    let shape = shapeOf(g, meshes);
    if (!shape) return;   // the table is the window's
    const seen = g.kind !== "mesh" ? null : this.looks[g.mesh];
    if (seen) shape = seen.shape;
    const [r, gr, b, a] = g.rgba;
    const m = new THREE.Mesh(shape, seen?.material ?? new THREE.MeshPhysicalMaterial({ color: new THREE.Color().setRGB(r, gr, b, THREE.SRGBColorSpace), roughness: 0.46, clearcoat: 0.25, clearcoatRoughness: 0.5, transparent: a < 1, opacity: a }));
    this.put(m, g);
    m.castShadow = m.receiveShadow = true;
    if (g.mesh !== null) this.drawn.push({ mesh: m, from: g.mesh, body: g.body });

    // Whose piece it is: a servo's, by the hinge on it; a printed part's; or the body's own.
    const servo = this.about.servos.findIndex((s) => this.about.bodies[s.moves].parent === g.body && g.mesh !== null);
    const is = g.mesh === null ? () => false : this.partOf(g.mesh), parts = this.project?.parts ?? [];
    const part = servo >= 0 ? parts.find((p) => p.j3 === this.about.servos[servo].part && is(p)) : parts.find((p) => is(p) && !p.emulate);
    m.userData.piece = null;   // what is fixed to nothing is the table's: in the way of a hand, and no piece
    if (g.body === 0 && !part) { this.laid.push(m); return; }
    const piece = this.piece(g.body);
    if (part) piece.part = part;
    if (part && servo >= 0) Object.assign(piece, { servo, mesh: m, from: g.mesh });
    piece.title = called(piece.part) ?? this.about.bodies[g.body].name ?? "";
    piece.meshes.push(m);
    m.userData.piece = piece.id;
  }

  /** What is drawn of body @i, as one thing to take or click. */
  piece(i) {
    const id = `body:${i}`, { loose, mass, name } = this.about.bodies[i];
    if (!this.pieces.has(id)) this.pieces.set(id, { id, body: i, meshes: [], movable: this.moves(i), loose, mass, title: name ?? "" });
    return this.pieces.get(id);
  }

  /** The site called kode:@name, or kode:@name/anything. */
  site(name) { return this.about.sites.find((s) => s.name?.split("/")[0] === `kode:${name}`); }

  /**
   * Kode's own models where the project's sites say, in the frame of its CAD:
   * z out of the front, y up it. The Kode Dot and its module are the Dot's.
   */
  async kodeModels() {
    await Promise.all(this.about.sites.map(async (s) => {
      const file = MODELS[/^kode:([^/]+)/.exec(s.name ?? "")?.[1]];
      if (!file) return;
      const seat = new THREE.Group(), piece = this.piece(s.body);
      const [{ scene: m }, { pins }] = await Promise.all([loader.loadAsync(`../models/${file}.glb`), fetch(`../models/${file}.pins.json`).then((r) => r.json())]);
      seat.position.set(...s.pos);
      seat.quaternion.copy(quat(s.quat));
      m.rotation.x = Math.PI / 2;   // the file is y up
      seat.add(m);
      this.bodies[s.body].add(seat);
      this.seats.push({ name: s.name, body: s.body, model: m, pins });
      m.traverse((o) => {
        if (!o.isMesh) return;
        // A clear case lets the light in: only its outside takes shadows and casts one.
        o.castShadow = o.receiveShadow = file !== MODELS.servo || SERVO_OUTSIDE.test(o.name);
        o.userData.piece = piece.id;
        piece.meshes.push(o);
      });
      if (file === MODELS.servo) this.smoke.add(m);
      else drawnOnce(m);
    }));
  }

  /** Where site @s is on the table, for what is not one of the bodies. */
  place(s, group) {
    const at = new THREE.Vector3(...s.pos), b = this.bodies[s.body];
    group.position.copy(b.localToWorld(at));
    b.getWorldQuaternion(group.quaternion).multiply(quat(s.quat)).multiply(new THREE.Quaternion(Math.SQRT1_2, 0, 0, Math.SQRT1_2));
    group.updateMatrixWorld(true);
  }

  /** Is piece @p drawn from the plain shape of a Kode micro servo, whatever its project calls it? To half a millimetre. */
  isServo(p) {
    const { pos, quat: q } = this.about.meshes[p.from], turn = quat(q), at = p.mesh.geometry.attributes.position, v = new THREE.Vector3(), box = new THREE.Box3();
    for (let i = 0; i < at.count; i++) box.expandByPoint(v.fromBufferAttribute(at, i).applyQuaternion(turn).add(new THREE.Vector3(...pos)));
    return [box.min, box.max].every((c, i) => c.distanceTo(new THREE.Vector3(...SERVO_SHAPE[i])) < 0.0005);
  }

  /**
   * A Kode micro servo drawn as it is, from Kode's own model, in place of the
   * plain shape its project moves: the shaft of both on one axis, the bottom
   * of both at zero. The model is y up with its cable towards +z; the shape,
   * z up with its cable towards -y. Its output turns with what it moves.
   */
  async kodeServos() {
    const ours = [...this.pieces.values()].filter((p) => p.servo !== undefined && (p.part.part === "kode:servo" || /kode.*servo/i.test(p.part.name) || this.isServo(p)));
    if (!ours.length) return;
    const [model, { pins }] = await Promise.all([loader.loadAsync("../models/kode-servo.glb"), fetch("../models/kode-servo.pins.json").then((r) => r.json())]);
    for (const p of ours) {
      const mesh = this.about.meshes[p.from], seat = new THREE.Group(), m = model.scene.clone(true);
      m.rotation.x = Math.PI / 2;
      seat.quaternion.copy(quat(mesh.quat).invert());
      seat.position.set(...mesh.pos).negate().applyQuaternion(seat.quaternion);
      seat.add(m);
      p.mesh.add(seat);
      m.traverse((o) => {
        if (!o.isMesh) return;
        // Its case lets the light in: only its outside takes shadows, and the
        // plain shape casts the one of it all.
        o.receiveShadow = SERVO_OUTSIDE.test(o.name);
        o.userData.piece = p.id;
        p.meshes.push(o);
      });
      this.smoke.add(m);
      p.output = m.getObjectByName("OUTPUT");
      // The plain shape is what a hand takes, and is not drawn.
      p.mesh.material = new THREE.MeshBasicMaterial({ colorWrite: false, depthWrite: false });
      p.mesh.updateWorldMatrix(true, true);
      const [x, y, z] = pins.CABLE[0], half = 0.0011;
      p.wires = Object.fromEntries([["GND", -half], ["5V", 0], ["SIG", half]].map(([pin, at]) => [pin,
        { at: new THREE.Vector3(x + at, -z, y).sub(new THREE.Vector3(...mesh.pos)).applyQuaternion(seat.quaternion), out: new THREE.Vector3(0, -1, 0).applyQuaternion(seat.quaternion) }]));
    }
  }

  /** Light where the tip has been, as in a long exposure: more where it goes slowly. */
  trail(site) {
    const m = new THREE.InstancedMesh(new THREE.CylinderGeometry(1, 1, 1, 7).rotateX(Math.PI / 2), new THREE.MeshBasicMaterial({ color: "#FFC23D", toneMapped: false }), TRAIL.most);
    Object.assign(m, { count: 0, frustumCulled: false, raycast: () => {} });
    this.group.add(m);
    this.marks = { m, body: site.body, at: new THREE.Vector3(...site.pos), list: [], last: null };
  }

  /** Every pose heard leaves its mark, drawn or not. */
  mark({ ms, v }) {
    const k = this.marks;
    if (!k || !this.trailOn) return;
    const n = k.body * POSE, at = k.at.clone().applyQuaternion(quat(v.slice(n + 3, n + 7))).add(new THREE.Vector3(v[n], v[n + 1], v[n + 2]));
    if (!k.last) { k.last = { at, ms }; return; }
    const long = at.distanceTo(k.last.at);
    if (long < TRAIL.step) { if (ms - k.last.ms > 60) k.last = { at, ms }; return; }
    const speed = long / Math.max(1, ms - k.last.ms) * 1000;   // m/s
    k.list.push({ a: k.last.at, b: at, ms, r: TRAIL.r * Math.min(1, (0.085 / speed) ** 3) });
    if (k.list.length > TRAIL.most) k.list.shift();
    k.last = { at, ms };
  }

  drawTrail(ms) {
    const k = this.marks;
    if (!k) return;
    while (k.list.length && ms - k.list[0].ms > TRAIL.ms) k.list.shift();
    const o = new THREE.Object3D();
    let i = 0;
    for (const { a, b, ms: at, r } of k.list) {
      if (at > ms) break;
      const left = 1 - (ms - at) / TRAIL.ms;
      o.position.lerpVectors(a, b, 0.5);
      o.lookAt(b);
      const thick = r * Math.min(1, left * 3);
      o.scale.set(thick, thick, a.distanceTo(b) + thick);
      o.updateMatrix();
      k.m.setMatrixAt(i++, o.matrix);
    }
    k.m.count = i;
    k.m.instanceMatrix.needsUpdate = true;
  }

  clearTrail() { if (this.marks) { this.marks.list = []; this.marks.last = null; } }

  /** Where everything is at the emulated time @ms. */
  hear({ ms, v }) {
    const last = this.heard.at(-1);
    if (last && ms <= last.ms) { this.heard = []; this.at = null; this.clearTrail(); }   // a reset: from here on
    this.heard.push({ ms, v, came: performance.now() });
    this.mark({ ms, v });
    if (this.heard.length > 60) this.heard.splice(0, this.heard.length - 60);
  }

  move(dt) {
    const h = this.heard;
    if (!h.length) return;
    // The clock of the picture goes at the emulator's own pace, a little behind.
    const last = h.at(-1), first = h[0];
    const pace = h.length > 4 ? (last.ms - first.ms) / Math.max(1, last.came - first.came) : 1;
    const want = last.ms - BEHIND_MS + Math.min(performance.now() - last.came, BEHIND_MS) * pace;
    this.at ??= want;
    this.at += dt * 1000 * pace;
    this.at += (want - this.at) * Math.min(1, dt * 5);
    if (Math.abs(want - this.at) > 250) this.at = want;
    this.at = Math.min(this.at, last.ms);
    let i = h.findIndex((p) => p.ms >= this.at);
    if (i < 0) i = h.length - 1;
    const b = h[i], a = h[i - 1] ?? b, k = b.ms > a.ms ? Math.max(0, (this.at - a.ms) / (b.ms - a.ms)) : 1;
    const q = new THREE.Quaternion();
    this.bodies.forEach((o, n) => {
      const at = n * POSE, [A, B] = [a.v, b.v];
      o.position.set(A[at] + (B[at] - A[at]) * k, A[at + 1] + (B[at + 1] - A[at + 1]) * k, A[at + 2] + (B[at + 2] - A[at + 2]) * k);
      o.quaternion.set(A[at + 4], A[at + 5], A[at + 6], A[at + 3]).slerp(q.set(B[at + 4], B[at + 5], B[at + 6], B[at + 3]), k);
    });
    const from = this.bodies.length * POSE;
    this.servos = this.about.servos.map((_, n) => [...b.v.slice(from + n * SERVO, from + (n + 1) * SERVO)]);
    for (const p of this.pieces.values()) if (p.output) p.output.rotation.y = this.servos[p.servo][1];
    this.group.updateMatrixWorld(true);
    this.drawTrail(this.at);
  }

  /** All that is drawn, on the table; to the last point, if @exact. */
  box(exact = false) {
    const b = new THREE.Box3();
    this.group.updateMatrixWorld(true);
    for (const m of [...this.laid, ...[...this.pieces.values()].flatMap((p) => p.meshes)]) b.expandByObject(m, exact);
    return b;
  }

  /** The same, as the scene starts. */
  start() {
    const is = this.bodies.map((o) => [o.position.clone(), o.quaternion.clone()]);
    this.bodies.forEach((o, i) => { const { pos, quat: q } = this.about.bodies[i].starts; o.position.set(...pos); o.quaternion.copy(quat(q)); });
    const b = this.box(true);
    this.bodies.forEach((o, i) => { o.position.copy(is[i][0]); o.quaternion.copy(is[i][1]); });
    this.group.updateMatrixWorld(true);
    return b;
  }
}
