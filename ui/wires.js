// The project's wires, laid by themselves. circuit.json says what goes with
// what; the models, or a part's "pins", where each wire starts and ends; and
// route.js finds the way round everything else. A person may say where one
// goes by, with sites called wire:<part>/1, /2…; nothing asks them to.
// The wires of a part go side by side, and apart only where they connect.

import * as THREE from "three";
import { apart, crossings, even, Grid, hang, inside, knots, long, PITCH, R, strands } from "./route.js";
import { RoundedBoxGeometry } from "./vendor/RoundedBoxGeometry.js";

const V = (...a) => new THREE.Vector3(...a), M = () => new THREE.Matrix4();
const MM = M().makeScale(1000, 1000, 1000);

/** How a wire goes into each of the Robotics' connectors; their pins are in the library. */
const PLUGS = { servo: { plug: "row" }, "motor A": { out: [0, 0, -1] }, "motor B": { out: [0, 0, -1] } };
/** A plug on a header's pin, or in a socket. */
const PLUG = 14;
/** The sides of a wire as it is drawn. */
const SIDES = 12;
/** The pieces it is drawn in between two points of its way. */
const FINE = 3;
const ROUND = Array.from({ length: SIDES }, (_, i) => [Math.cos(i / SIDES * 2 * Math.PI), Math.sin(i / SIDES * 2 * Math.PI)]);
const COLOURS = { power: "#D8262C", ground: "#2A2523", servo: "#FF9A1F", brown: "#5A3A22", more: ["#F4C430", "#3FA65A", "#2F7DD1", "#EDEBE4", "#8E5BB5", "#FF9A1F"] };
const POWER = /^(5V|3V3|3\.3V|VCC|VDD|VIN|V\+|\+)$/i, GROUND = /^(GND|VSS|-)$/i;

/** A board's pin as the models call it: IO12 and 12 are GPIO12. */
const pinName = (n) => (/^(GPIO|IO)?\d+$/i.test(n) ? `GPIO${n.match(/\d+/)[0]}` : /^3\.3V$/i.test(n) ? "3V3" : n.toUpperCase());

export class Wires {
  /** @said takes what a person should know: [text, part…]. Call once all is loaded and in its place. */
  constructor(world, dot, said) {
    Object.assign(this, { world, dot, said, ribbons: [], notDrawn: [], shown: true });
    const ride = world.site("dot");
    // What the wires are drawn in: what the Dot rides on, or the table.
    this.on = ride ? ride.body : 0;
    this.frame = ride ? world.bodies[ride.body] : world.group;
    this.material = new THREE.MeshStandardMaterial({ vertexColors: true, roughness: 0.48 });
    this.black = new THREE.MeshStandardMaterial({ color: "#1b1b1d", roughness: 0.55 });
    this.boxes = {};   // the plugs, one shape for all those as big
    this.group = new THREE.Group();
    this.group.scale.setScalar(0.001);
    this.frame.add(this.group);
    if (!dot.maker) return;
    this.read();
    if (this.ribbons.length) this.lay();
  }

  /** What the library says of @part, such as kode:servo. */
  library(part) { return this.world.library.find((p) => p.part === part); }

  show(on) { this.shown = this.group.visible = on; }

  /** From @o's own frame to the wires', in mm. */
  into(o) { return MM.clone().multiply(M().copy(this.frame.matrixWorld).invert()).multiply(o.matrixWorld); }
  /** Where body @i starts, in mm. */
  start(i) { const { pos, quat: [w, x, y, z] } = this.world.about.bodies[i].starts; return M().compose(V(...pos).multiplyScalar(1000), new THREE.Quaternion(x, y, z, w), V(1, 1, 1)); }

  /** The joints between body @i and what the wires are drawn in, the outer first; null when it is loose, or not on it. */
  joints(i) {
    const { bodies } = this.world.about, chain = [];
    for (; i !== this.on; i = bodies[i].parent) {
      if (i === 0 || bodies[i].loose) return null;
      if (bodies[i].joint) chain.unshift(i);
    }
    return chain;
  }

  /** The body, standing on its own, that body @i is of. */
  root(i) { const { bodies } = this.world.about; while (i && !bodies[i].loose) i = bodies[i].parent; return i; }

  // ---- What goes with what ----

  read() {
    const { project, about } = this.world, parts = project?.parts ?? [], by = new Map(), used = {};
    const board = (id) => { const p = parts.find((q) => q.id === id); return /^kode:(dot|maker|robotics)$/.test(p?.model ?? "") || /^(board|module)$/.test(p?.kind ?? ""); };
    for (const { from, to, function: does } of project?.connections ?? []) {
      let [a, b] = [from, to].map((e) => [e.slice(0, e.indexOf(".")), e.slice(e.indexOf(".") + 1)]);
      if (board(a[0])) [a, b] = [b, a];
      if (board(a[0]) || !board(b[0])) continue;   // a wire between two parts, or two boards, is not drawn yet
      if (!by.has(a[0])) by.set(a[0], []);
      by.get(a[0]).push({ pin: a[1], to: pinName(b[1]), does });
    }
    for (const [id, wires] of by) {
      const start = this.leaves(parts.find((p) => p.id === id)), end = this.arrives(wires, used);
      const has = start && Object.keys(start.pins);
      for (const w of wires) w.a = start?.pins[has.find((n) => n.toLowerCase() === w.pin.toLowerCase())];
      const all = wires.filter((w) => w.a && w.b);
      if (all.length < wires.length) this.notDrawn.push({ part: id, why: this.why(id, start, wires.filter((w) => !w.a || !w.b)) });
      if (!all.length) continue;
      // In the order they come out of the part.
      const far = all.flatMap((p) => all.map((q) => [p.a.distanceTo(q.a), q.a.clone().sub(p.a)])).sort((p, q) => q[0] - p[0])[0][1];
      all.sort((p, q) => p.a.dot(far) - q.a.dot(far));
      let more = 0;
      for (const w of all) {
        const servo = start.kind === "servo";
        w.colour = new THREE.Color(w.does === "power" || POWER.test(w.pin) ? COLOURS.power : w.does === "ground" || GROUND.test(w.pin) ? (servo ? COLOURS.brown : COLOURS.ground)
          : start.kind === "motor" ? [COLOURS.power, COLOURS.ground][more++ % 2] : servo ? COLOURS.servo : COLOURS.more[more++ % COLOURS.more.length]);
      }
      const via = about.sites.filter((s) => s.name?.split("/")[0] === `wire:${id}`).sort((p, q) => p.name.localeCompare(q.name, "en", { numeric: true }));
      this.ribbons.push({ id, wires: all, start, end, via, chain: this.joints(start.body) });
    }
  }

  /** Why @wires of part @id, which leaves from @start, have no two ends to go between. */
  why(id, start, wires) {
    const part = this.world.project.parts.find((p) => p.id === id), { model } = part ?? {};
    if (!part) return "it is not in parts.json";
    if (!start) return /^kode:(servo|tt-motor|dc-motor)$/.test(model ?? "") ? `it has no place on the table: the scene has no site ${model}/${id}` : "nothing on the table is it, or its pins are not known";
    const no = (end) => wires.filter((w) => !w[end]).map((w) => (end === "a" ? w.pin : w.to)).join(", "), of = no("a"), at = no("b");
    return [of && `it has no pin ${of}`, at && `the ${this.dot.module} module has no pin ${at}`].filter(Boolean).join("; ");
  }

  /** Where @part's wires leave it, in the frame of one of the things drawn: { on, body, out, long, pins }. */
  leaves(part) {
    if (!part) return null;
    const { world } = this, { about } = world;
    const seat = world.seats?.find((s) => s.name.endsWith(`/${part.id}`) && /^kode:(servo|tt-motor|dc-motor)\//.test(s.name));
    if (seat) {
      const pins = seat.pins, servo = seat.name.startsWith("kode:servo");
      const at = servo ? [["GND", -0.0011], ["5V", 0], ["SIG", 0.0011]].map(([n, x]) => [n, V(...pins.CABLE[0]).add(V(x, 0, 0))]) : [["1", pins.A[0]], ["2", pins.B[0]]].map(([n, p]) => [n, V(...p)]);
      return { kind: servo ? "servo" : "motor", on: seat.model, body: seat.body, out: V(0, 0, 1), long: 0, pins: Object.fromEntries(at) };
    }
    const piece = [...world.pieces.values()].find((p) => p.servo !== undefined && p.part?.id === part.id);
    if (piece?.wires) return { kind: "servo", on: piece.mesh, body: piece.body, out: Object.values(piece.wires)[0].out, long: 0, pins: Object.fromEntries(Object.entries(piece.wires).map(([n, w]) => [n, w.at])) };
    const drawn = piece ? { mesh: piece.mesh, from: piece.from, body: piece.body } : world.drawn.find((d) => world.partOf(d.from)(part));
    // One that the library has no model of yet has its pins from the middle of what is drawn.
    const own = part.pins ? null : this.library(part.part)?.pins.filter((p) => p.at.length);
    if (!drawn || !(part.pins || own?.length)) return null;
    // Points of the part's file, as MuJoCo keeps the mesh: scaled, centred and turned.
    const { pos, quat: [w, x, y, z], scale } = about.meshes[drawn.from], turn = new THREE.Quaternion(x, y, z, w).invert();
    // Straight out of the side they are on.
    const g = drawn.mesh.geometry, box = g.boundingBox ?? (g.computeBoundingBox(), g.boundingBox), middle = box.getCenter(V());
    const pins = Object.fromEntries(own ? own.map((p) => [p.name, V(...p.at[0]).applyQuaternion(turn).add(middle)])
      : Object.entries(part.pins).map(([n, at]) => [n, V(...at.map((v, i) => v * scale[i])).sub(V(...pos)).applyQuaternion(turn)]));
    const mid = Object.values(pins).reduce((s, p) => s.add(p), V()).divideScalar(Object.keys(pins).length);
    const off = mid.sub(box.getCenter(V())).divide(box.getSize(V()).multiplyScalar(0.5)), axis = ["x", "y", "z"].sort((a, b) => Math.abs(off[b]) - Math.abs(off[a]))[0];
    return { kind: piece ? "servo" : "part", on: drawn.mesh, body: drawn.body, out: V().setComponent("xyz".indexOf(axis), Math.sign(off[axis])), long: piece ? 0 : 4, pins };
  }

  /** Where @wires go into the module: each its .b, in the module's frame. */
  arrives(wires, used) {
    if (this.dot.module === "robotics") {
      // All to the connector that has most of them.
      const pins = this.library("kode:robotics")?.pins ?? [], groups = [...new Set(pins.map((p) => p.group))];
      const at = (group, w) => pins.find((p) => p.group === group && p.name === w.to)?.at[0];
      const most = groups.map((g) => [wires.filter((w) => at(g, w)).length, g]).sort((a, b) => b[0] - a[0])[0]?.[1];
      for (const w of wires) if (at(most, w)) w.b = V(...at(most, w));
      const { out = [0, 1, 0], plug = PLUGS[most]?.out ? undefined : "one" } = PLUGS[most] ?? {};
      return { on: this.dot.maker, out: V(...out), long: plug ? PLUG : 0, plug };
    }
    for (const w of wires) {
      const holes = this.dot.pins[w.to];
      if (holes) w.b = V(...holes[(used[w.to] = (used[w.to] ?? -1) + 1) % holes.length]);
    }
    return { on: this.dot.maker, out: V(0, 1, 0), long: PLUG, plug: "one" };
  }

  // ---- The way ----

  /** The meshes under @root that a wire goes round, their points put through @m. */
  meshes(root, m, skip) {
    const out = [], v = V();
    root.traverseVisible((o) => {
      if (!o.isMesh || o.material.wireframe || skip?.(o)) return;
      const p = o.geometry.attributes.position, to = m.clone().multiply(o.matrixWorld), pos = new Float32Array(p.count * 3);
      for (let i = 0; i < p.count; i++) v.fromBufferAttribute(p, i).applyMatrix4(to).toArray(pos, i * 3);
      out.push({ pos, index: o.geometry.index ? Uint32Array.from(o.geometry.index.array) : null });
    });
    return out;
  }

  /** The places body @i goes to as the joints of @chain turn all they can. */
  poses(i, chain) {
    const { bodies } = this.world.about, each = Math.max(3, Math.min(12, Math.floor(64 ** (1 / chain.length))));
    const rel = (a, b) => this.start(a).invert().multiply(this.start(b));
    let out = [M()], last = this.on;
    for (const k of chain) {
      const { slides, axis, pos, range } = bodies[k].joint, [lo, hi] = range ?? (slides ? [0, 0] : [0, 2 * Math.PI * (1 - 1 / each)]), at = V(...pos).multiplyScalar(1000), back = at.clone().negate(), step = rel(last, k);
      out = out.flatMap((m) => Array.from({ length: each }, (_, q) => {
        const v = lo + (hi - lo) * q / (each - 1), is = m.clone().multiply(step);
        return slides ? is.multiply(M().makeTranslation(...V(...axis).multiplyScalar(v * 1000))) : is.multiply(M().makeTranslation(...at)).multiply(M().makeRotationAxis(V(...axis).normalize(), v)).multiply(M().makeTranslation(...back));
      }));
      last = k;
    }
    return out.map((m) => m.multiply(rel(last, i)));
  }

  lay() {
    const { world, dot, on } = this, { bodies } = world.about, zero = this.start(on).invert();
    // Everything from where the scene starts, wherever it has gone meanwhile.
    const fixed = [], moving = [];
    this.moving = [];
    // Other things that stand on their own, and that a wire comes from: a hand may take them elsewhere.
    const others = new Set(this.ribbons.filter((r) => !r.chain).map((r) => this.root(r.start.body)));
    world.bodies.forEach((b, i) => {
      const chain = this.joints(i), own = MM.clone().multiply(M().copy(b.matrixWorld).invert()), other = !chain && others.has(this.root(i));
      if (!chain && !other && on) return;   // it is not on this machine
      const mine = (o) => { for (let p = o; p && p !== b; p = p.parent) if (p === this.group) return true; return false; };
      if (!chain?.length && !other) { fixed.push(...this.meshes(b, zero.clone().multiply(this.start(i)).multiply(own), mine)); return; }
      const meshes = this.meshes(b, own);
      if (!meshes.length) return;
      const start = zero.clone().multiply(this.start(i)).elements;
      moving.push({ meshes, start, poses: other ? [start] : this.poses(i, chain).map((m) => m.elements) });
      this.moving.push({ b });
    });
    const live = MM.clone().multiply(M().copy(this.frame.matrixWorld).invert());
    fixed.push(...this.meshes(dot.model, live));
    this.floor = -(on ? bodies[on].starts.pos[2] * 1000 : 0);

    const at = (m, v) => v.clone().applyMatrix4(m), way = (m, v) => v.clone().transformDirection(m);
    const ribbons = this.ribbons.map((r) => {
      // As the scene starts, too.
      const s = zero.clone().multiply(this.start(r.start.body)).multiply(MM).multiply(M().copy(world.bodies[r.start.body].matrixWorld).invert()).multiply(r.start.on.matrixWorld), e = this.into(r.end.on);
      const mid = (m, k) => at(m, r.wires.reduce((q, w) => q.add(w[k]), V()).divideScalar(r.wires.length));
      const a = mid(s, "a"), b = mid(e, "b");
      if (r.chain?.length) r.reach = Math.max(...this.poses(r.start.body, r.chain).map((m) => at(m.multiply(zero.clone().multiply(this.start(r.start.body)).invert()), a).distanceTo(b)));
      const pins = (m, k) => r.wires.map((w) => at(m, w[k]).toArray()), outA = way(s, r.start.out).toArray(), outB = way(e, r.end.out).toArray();
      return { ends: { A: pins(s, "a"), B: pins(e, "b"), outA, outB, longA: r.start.long, longB: r.end.long }, a: a.toArray(), outA, longA: r.start.long, b: b.toArray(), outB, longB: r.end.long, wires: r.wires.length, reach: r.reach && r.reach * 1.12 + r.end.long,
        moves: !!r.chain?.length || !r.chain, via: r.via.map((v) => at(zero.clone().multiply(this.start(v.body)), V(...v.pos).multiplyScalar(1000)).toArray()) };
    });
    // In front of the module and of the screen, only if there is no other way.
    const box = new THREE.Box3().setFromObject(dot.maker).applyMatrix4(M().copy(dot.maker.matrixWorld).invert());
    const front = { m: this.into(dot.maker).invert().premultiply(MM).elements, min: [box.min.x * 1000, 0, box.min.z * 1000], max: [box.max.x * 1000, 40, box.max.z * 1000 + 85] };
    const t = performance.now(), worker = new Worker(new URL("route.js", import.meta.url), { type: "module" });
    worker.onerror = (e) => console.error(`the wires: ${e.message}`);
    worker.onmessage = ({ data }) => {
      worker.terminate();
      this.ms = Math.round(performance.now() - t);
      this.still = new Grid(data.fixed);
      this.moving.forEach((m, i) => { m.grid = data.moving[i] && new Grid(data.moving[i]); });
      data.paths.forEach((p, i) => this.draw(this.ribbons[i], p, data.rolls[i], ribbons[i], data.rounds[i], data.looses[i]));
      this.unsaid = true;
    };
    worker.postMessage({ fixed, moving, ribbons, front, floor: this.floor }, [...fixed, ...moving.flatMap((m) => m.meshes)].map((m) => m.pos.buffer));
  }

  // ---- Drawing it ----

  draw(r, path, roll, { moves, a, b, longA, longB }, round, loose) {
    if (!path) return;
    const n = path.length, k = r.wires.length, m = (n - 1) * FINE + 1;
    // One whose end moves has enough for wherever it goes, and some more.
    r.long = Math.max(long(path), moves ? (r.reach ?? 0) * 1.12 + longB : 0);
    r.each = r.long / (n - 1);
    Object.assign(r, { path, roll, straight: [longA + 2, longB + 3], round, loose, was: { a: V(...a), b: V(...b) }, awake: moves ? 60 : 0, moves });
    const colour = new Float32Array(m * k * SIDES * 3), index = [];
    for (let j = 0; j < k; j++) for (let i = 0; i < m; i++) for (let s = 0; s < SIDES; s++) {
      const at = (j * m + i) * SIDES + s, next = (j * m + i) * SIDES + (s + 1) % SIDES;
      r.wires[j].colour.toArray(colour, at * 3);
      if (i < m - 1) index.push(at, next, at + SIDES, next, next + SIDES, at + SIDES);
    }
    const g = new THREE.BufferGeometry();
    for (const name of ["position", "normal"]) g.setAttribute(name, new THREE.BufferAttribute(new Float32Array(m * k * SIDES * 3), 3));
    g.setAttribute("color", new THREE.BufferAttribute(colour, 3));
    g.setIndex(index);
    r.mesh = new THREE.Mesh(g, this.material);
    Object.assign(r.mesh, { castShadow: true, receiveShadow: true, frustumCulled: false, raycast: () => {} });
    this.group.add(r.mesh);
    const box = (w, h) => { const o = new THREE.Mesh(this.boxes[`${w} ${h}`] ??= new RoundedBoxGeometry(w, h, 2.5, 2, 0.35), this.black); Object.assign(o, { castShadow: true, receiveShadow: true, raycast: () => {} }); this.group.add(o); return o; };
    r.plugs = r.end.plug === "row" ? [box(PITCH + 2.54 * k - 1.25, PLUG)] : r.end.plug ? r.wires.map(() => box(2.46, PLUG)) : [];
    if (r.start.long) r.head = box(r.wires[0].a.distanceTo(r.wires[k - 1].a) * 1000 + 2.4, r.start.long);
    r.s = strands(r.path, this.pins(r, this.ends(r)), r.roll, r.loose, 40);
    this.place(r);
  }

  /** Where the two ends of @r are now. */
  ends(r) {
    const s = this.into(r.start.on), e = this.into(r.end.on), mid = (m, k) => r.wires.reduce((q, w) => q.add(w[k]), V()).divideScalar(r.wires.length).applyMatrix4(m);
    return { s, e, a: mid(s, "a"), b: mid(e, "b"), outA: r.start.out.clone().transformDirection(s), outB: r.end.out.clone().transformDirection(e) };
  }

  /** Before each picture: what has moved takes its wires along. */
  follow() {
    let grids = null;
    for (const r of this.ribbons) {
      if (!r.path || !(r.moves || this.dot.moved || r.awake)) continue;
      const e = this.ends(r);
      if (e.a.distanceToSquared(r.was.a) + e.b.distanceToSquared(r.was.b) > 1e-4) r.awake = 45;   // it takes a while to come to rest
      if (!r.awake) continue;
      r.awake--;
      Object.assign(r.was, { a: e.a, b: e.b });
      // One with length to spare has its points nearer each other.
      const n = r.path.length, gap = Math.min(r.each, long(r.path) / (r.path.length - 1));
      r.hold = r.straight.map((v) => Math.max(2, Math.ceil(v / gap)));
      const put = (i, p, out, s) => { r.path[i] = p.clone().addScaledVector(out, s).toArray(); };
      for (let i = 0; i < r.hold[0]; i++) put(i, e.a, e.outA, i * gap);
      for (let i = 0; i < r.hold[1]; i++) put(n - 1 - i, e.b, e.outB, i * gap);
      grids ??= this.grids();
      r.path = even(r.path, n);   // as far from each other, all of its points
      hang(r.path, { hold: r.hold, each: r.each, floor: this.floor, grids, round: r.round });
      // Off the other wires: those at rest only push.
      r.ends = this.pins(r, e);
      r.s = strands(r.path, r.ends, r.roll, r.loose);
      apart(this.ribbons.filter((o) => o.path).map((o) => ({ p: o.path, s: o.s, ends: o.ends, each: o.each, roll: o.roll, hold: o.hold, still: o !== r })));
      this.place(r, e);
    }
    // As they lie once at rest: on their way there they may touch.
    if (this.unsaid && !this.ribbons.some((r) => r.awake)) { this.unsaid = false; this.check(); }
  }

  /** Is their way still being looked for? */
  get laying() { return this.ms === undefined && this.ribbons.length > 0; }

  /** Lets them fall to where they rest, all at once: a page that draws only when it is asked has no pictures for that. */
  rest() { for (let i = 0; i < 100 && this.unsaid; i++) this.follow(); }

  /** What the wires go round, where it is now. */
  grids() {
    return [{ grid: this.still }, ...this.moving.filter((m) => m.grid).map(({ b, grid }) => { const from = this.into(b).multiply(M().copy(MM).invert()); return { b, grid, from: from.elements, to: from.clone().invert().elements }; })];
  }

  /** The two ends of @r's wires, one by one, as strands takes them. */
  pins(r, { s, e, outA, outB }) {
    const at = (m, k) => r.wires.map((w) => w[k].clone().applyMatrix4(m).toArray());
    return { A: at(s, "a"), B: at(e, "b"), outA: outA.toArray(), outB: outB.toArray(), longA: r.start.long, longB: r.end.long };
  }

  place(r, e = this.ends(r)) {
    r.ends = this.pins(r, e);
    r.s = strands(r.path, r.ends, r.roll, r.loose, 1);
    const lines = r.s.lines.map(fine), { position, normal } = r.mesh.geometry.attributes, N = V(0, 0, 1), t = V(), side = V(), q = V(), places = position.array, normals = normal.array;
    let o = 0;
    for (const l of lines) {
      for (let i = 0; i < l.length; i++) {
        t.fromArray(l[Math.min(l.length - 1, i + 1)]).sub(q.fromArray(l[Math.max(0, i - 1)])).normalize();
        N.addScaledVector(t, -N.dot(t));
        if (N.lengthSq() < 1e-4) N.set(t.y, t.z, t.x).cross(t);
        N.normalize();
        side.copy(t).cross(N);
        for (let s = 0; s < SIDES; s++, o += 3) {
          const [c, z] = ROUND[s], x = N.x * c + side.x * z, y = N.y * c + side.y * z, h = N.z * c + side.z * z;
          normals[o] = x; normals[o + 1] = y; normals[o + 2] = h;
          places[o] = l[i][0] + x * R; places[o + 1] = l[i][1] + y * R; places[o + 2] = l[i][2] + h * R;
        }
      }
    }
    position.needsUpdate = normal.needsUpdate = true;
    const seat = (box, at, out, row, h) => {
      const x = row.clone().addScaledVector(out, -row.dot(out)).normalize();
      box.quaternion.setFromRotationMatrix(M().makeBasis(x, out, x.clone().cross(out)));
      box.position.copy(at).addScaledVector(out, h / 2);
    };
    const B = r.wires.map((w) => w.b.clone().applyMatrix4(e.e)), across = V(1, 0, 0).transformDirection(e.e);
    if (r.end.plug === "row") seat(r.plugs[0], e.b, e.outB, B.at(-1).clone().sub(B[0]), PLUG);
    else r.plugs.forEach((x, i) => seat(x, B[i], e.outB, across, PLUG));
    if (r.head) seat(r.head, e.a, e.outA, r.wires.at(-1).a.clone().sub(r.wires[0].a).transformDirection(e.s), r.start.long);
  }

  /** What cannot be done well is said. */
  check() {
    const say = [];
    // Those that touch a piece or cross are in figures(): a person sees them well enough.
    for (const r of this.ribbons) if (!r.path) say.push(["There is no way for {0}'s wires that does not go through a piece: they need an opening", r.id]);
    if (say.length) this.said(say);
  }

  /** How many points of @r's wires are inside something now, away from its ends. */
  touching(r) {
    const at = this.world.bodies[r.start.body], all = this.grids(), skip = (a) => [r.start.long + a, r.end.long + 16].map((v) => Math.ceil(v / r.each));
    // On the piece they come out of they may lie for a while, as on a sensor's board.
    return inside(all.filter((g) => g.b !== at), r.s.lines, skip(9)) + inside(all.filter((g) => g.b === at), r.s.lines, skip(25));
  }

  /** Whose wires go through whose, now: [part, part, how many times]. */
  crossed() {
    const all = this.ribbons.filter((r) => r.path);
    return [...Object.entries(crossings(all)).map(([k, n]) => [...k.split(" ").map((i) => all[i].id), n]), ...all.map((r) => [r.id, r.id, knots(r.s.lines)]).filter(([, , n]) => n)];
  }

  /** For whoever looks from outside: mm, the points of each that are inside something, and whose wires go through whose. */
  figures() {
    this.rest();
    return { ms: this.ms ?? null, laying: this.laying, not_drawn: [...this.notDrawn, ...(this.ms === undefined ? [] : this.ribbons.filter((r) => !r.path)).map((r) => ({ part: r.id, why: "there is no way that does not go through a piece: it needs an opening" }))], crossed: this.crossed(), ribbons: Object.fromEntries(this.ribbons.map((r) => [r.id, r.path ? { mm: Math.round(r.long), wires: r.wires.length, inside: this.touching(r), tightest_mm: Math.round(Math.min(...r.s.lines.map(tightest))) } : null])) };
  }
}

/** A line as it is drawn: curved between its points, which are only some of it. */
function fine(p) {
  const out = [], n = p.length, ends = [p[0].map((v, k) => 2 * v - p[1][k]), p[n - 1].map((v, k) => 2 * v - p[n - 2][k])];
  for (let i = 0; i < n - 1; i++) for (let q = 0; q < (i < n - 2 ? FINE : FINE + 1); q++) {
    const f = q / FINE, g = 1 - f, a = g * g * g / 6, b = (3 * f * f * f - 6 * f * f + 4) / 6, c = (3 * g * g * g - 6 * g * g + 4) / 6, d = f * f * f / 6;
    const A = i ? p[i - 1] : ends[0], B = p[i], C = p[i + 1], D = i < n - 2 ? p[i + 2] : ends[1];
    out.push([a * A[0] + b * B[0] + c * C[0] + d * D[0], a * A[1] + b * B[1] + c * C[1] + d * D[1], a * A[2] + b * B[2] + c * C[2] + d * D[2]]);
  }
  return out;
}

/** The radius of the tightest bend of @p. */
function tightest(p) {
  let least = Infinity;
  for (let i = 2; i < p.length - 2; i++) {
    const [a, b, c] = [p[i - 2], p[i], p[i + 2]].map((q) => V(...q)), area = b.clone().sub(a).cross(c.clone().sub(a)).length();
    if (area > 1e-6) least = Math.min(least, a.distanceTo(b) * b.distanceTo(c) * c.distanceTo(a) / (2 * area));
  }
  return least;
}
