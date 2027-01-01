// What a person puts in front of the Kode Dot, on the table: a tag, a card, a
// remote... taken from the library. The Kode Dot reads by its back, so it goes on
// top of what it reads; with a module in it or its wires, the thing is slid under
// it; and on something that moves, it is held to its back and goes with it, or beside it
// where something is behind it. A
// remote is heard only from the side of the Kode Dot's infrared window.
//
// What is near is kode-emu's to know: an AI or a test holds things to it too, and
// then they are here for as long as they are held.

import * as THREE from "three";
import { HEIGHT } from "./dot.js";
import { GLASS } from "./finish.js";
import { SIZES, THICK } from "./mat.js";
import { ANTENNA, MOST_TAGS, ask, both, fresh, same, says, sixteen, told } from "./near.js";
import { THINGS } from "./things.js";
import { t } from "./words.js";

const V = (...a) => new THREE.Vector3(...a), X = V(1, 0, 0), turned = THREE.MathUtils.degToRad;
/** The middle of both antennas, behind the upper half of its back, and its infrared's window, at its right side: from the
 *  middle of its screen, as Kode's antenna board has them (renders-3d). */
const BACK = { x: 0, z: -3.5, w: 34, d: 30 }, WINDOW = V(24, -3, 11);
/** Where the middle of each thing lies: over the antennas, and with some of it to be seen. */
const UNDER = { card: [0, -5], reader: [0, -5], phone: [0, 30], chip: [-23, -4] }, TAGS_AT = [[-19, -10], [19, -10], [-19, 10], [19, 10], [0, -26], [0, 6], [-10, 0], [10, 0]];
/** How far to each side of straight out of its window it hears, in degrees. In the TSOP75338's data sheet (Vishay 82495)
 *  it is where it hears from half as far; a table is small, and here it is the end. */
const HEARS = 50;
/** A remote takes more than its own size: its light has to come out of it. */
const ROOM = { remote: { w: 84, d: 88 } };
/** Between one thing and another, and to the mat's edge, in mm. */
const GAP = 7, EDGE = 8;
/** kode-emu says what is near each time it is told: what it says before it has said it as many times is of before. If
 *  it has not in this long, it will not. */
const ANSWERS_MS = 10000;
/** The Kode Dot goes over things this high, and for this long. */
const HOP = { mm: 34, ms: 420 };
const UNSEEN = new URLSearchParams(location.search).has("unseen"), still = matchMedia("(prefers-reduced-motion: reduce)");

/** Do two things on the table touch? @m, mm between them. */
const over = (a, b, m = 0) => Math.abs(a.x - b.x) < (a.w + b.w) / 2 + m && Math.abs(a.z - b.z) < (a.d + b.d) / 2 + m;
const flat = ({ min, max }) => ({ x: (min.x + max.x) / 2, z: (min.z + max.z) / 2, w: max.x - min.x, d: max.z - min.z });

/** One thing on the table, with what is written in it. */
class Thing {
  constructor(kind, nth, own) {
    Object.assign(this, { kind, id: `object:${kind}-${nth}`, title: t(THINGS[kind].name), is: fresh(kind, nth), own, near: 0, wrote: false, read: null, held: 0, over: 0 });
    this.model = THINGS[kind].make();
    this.turner = new THREE.Group().add(this.model);   // turned over, when it is its back that is read
    this.group = new THREE.Group().add(this.turner);
    this.lit = [];
    this.group.traverse((o) => {
      o.userData.piece = this.id;
      if (!o.isMesh) return;
      o.castShadow = !o.material.transparent && !o.shy;
      o.receiveShadow = !o.shy;
      if (o.material.emissive && o.material !== GLASS && !o.key && o !== this.model.lamp) this.lit.push(o.material.emissive);
    });
    const size = new THREE.Box3().setFromObject(this.model).getSize(V());
    Object.assign(this, { w: size.x, d: size.z, h: size.y, meshes: [this.group] });
    this.to = { at: V(), turn: new THREE.Quaternion() };
    this.from = { at: V(), turn: new THREE.Quaternion() };
  }

  /** What it takes of the table, where it is going. */
  get takes() { return { x: this.to.at.x, z: this.to.at.z, w: this.w, d: this.d, ...ROOM[this.kind] }; }

  /** What is written on it is seen on it. */
  show() {
    const { kind, model, is, read } = this;
    if (kind === "card") model.say(is.written[is.kind]);
    else if (kind === "phone") model.say(read);
    else if (kind === "reader") model.say(!!read);
  }
}

export class Objects {
  /** @onchange is called with a thing's id when what is said of it is other; @onopen, to open its card. */
  constructor(stage, link) {
    Object.assign(this, { stage, link, all: new Map(), heard: {}, waits: {}, made: 0, nears: 0, held: null, beams: [], note: "", hopping: 0, onchange: () => {}, onopen: () => {}, card: () => null });
    this.group = new THREE.Group();
    stage.scene.add(this.group);
    for (const what of ["nfc", "rfid"]) link.on(what, (it) => {
      this.heard[what] = it;
      if (this.waits[what]?.n) this.waits[what].n--;
      if (this.dot) this.hear(what);
    });
    link.on("ir", ({ sent, came }) => {
      if (sent) this.note = t("It sent {x}", sent.said);
      else if (came) this.note = came.wrong ? t("That is not a signal") : came.heard ? "" : t("Its receiver does not hear that");
      for (const p of this.all.values()) if (p.kind === "remote") this.onchange(p.id);
    });
  }

  /** Once @dot is there, and the mat; @rides if it is on something of @world's that moves. What was on @project's table comes back. */
  begin(dot, world, rides, project) {
    Object.assign(this, { dot, world, rides, project });
    /** Is nothing holding the Kode Dot? Then it is the one that goes to things. */
    this.free = !rides && !dot.maker;
    this.to = dot.at.clone();
    this.home = this.to.clone();
    if (!rides) this.body = new THREE.Box3().setFromObject(dot.model).translate(dot.group.position.clone().negate());
    this.effects();
    this.restore();
    this.stage.moving.push((dt) => this.move(dt));
    addEventListener("pagehide", () => this.save());
    for (const what of ["nfc", "rfid"]) if (what in this.heard) this.hear(what);
  }

  // ---- What is where ----

  /** What is near the Kode Dot, the first that came, first. */
  get under() { return [...this.all.values()].filter((p) => p.near).sort((a, b) => a.near - b.near); }

  /** What the Kode Dot takes of the table, with its middle at @at. */
  its(at = this.to) {
    if (this.rides) return flat(new THREE.Box3().setFromObject(this.dot.glass));
    const b = flat(this.body);
    return { ...b, x: b.x + at.x, z: b.z + at.z };
  }

  /** What the project's own pieces take of it: not what is above, nor a sheet that lies flat. */
  solid() {
    return [...this.world?.pieces.values() ?? []].map((p) => p.meshes.reduce((b, m) => b.expandByObject(m), new THREE.Box3()))
      .filter((b) => !b.isEmpty() && b.max.y > 3 && b.min.y < 45).map(flat);
  }

  /** On the mat, or on the table beside it? How high that is. */
  ground(it) { return over(it, this.stage.laid) ? 0 : -THICK; }

  /** The nearest place to @at where a thing of @size is free, that @ok says is good; on a bigger mat if this one is full. */
  place(size, at, others, ok = () => true) {
    for (;;) {
      const { laid } = this.stage, w = (laid.w - size.w) / 2 - EDGE, d = (laid.d - size.d) / 2 - EDGE;
      let best = null, near = Infinity;
      for (let x = laid.x - w; x <= laid.x + w; x += 6) for (let z = laid.z - d; z <= laid.z + d; z += 6) {
        const far = Math.hypot(x - at.x, z - at.z);
        if (far < near && !others.some((o) => over({ ...size, x, z }, o, GAP)) && ok(x, z)) { best = V(x, 0, z); near = far; }
      }
      if (best) return best;
      const next = SIZES[SIZES.findIndex((s) => s.w === laid.w) + 1];
      if (!next) return V(at.x, this.ground({ ...size, x: at.x, z: at.z }), at.z);
      this.lay(next);
      this.grew = true;
    }
  }

  /** The mat of @size where the one there is. */
  lay({ w, d }) {
    const { laid } = this.stage, c = V(laid.x, 0, laid.z), half = V(w / 2 - EDGE, 0, d / 2 - EDGE);
    this.stage.lay(new THREE.Box3(c.clone().sub(half), c.clone().add(half)));
  }

  /** What there is on the table but @p. */
  others(p) { return [...[...this.all.values()].filter((q) => q !== p && !(q === this.held?.p)).map((q) => q.takes), this.its(), ...this.solid()]; }

  /** Beside the Kode Dot; for a remote, where its light is seen. */
  beside(p) {
    const { w, d } = p.takes, others = this.others(p);
    if (p.kind !== "remote") return this.place({ w, d }, this.its().x === undefined ? this.to : V(this.its().x - 78, 0, this.its().z), others);
    const { at, out } = this.eye(), from = V(at.x + out.x * 64 - out.z * 37, 0, at.z + out.z * 64 + out.x * 37);
    return this.place({ w, d }, from, others, (x, z) => this.sees(V(x, 0, z)));
  }

  /** Its infrared's window, and which way is straight out of it over the table. */
  eye() {
    if (!this.rides) return { at: this.to.clone().add(WINDOW), out: X.clone() };
    const { group } = this.dot;
    return { at: group.localToWorld(WINDOW.clone()), out: X.clone().applyQuaternion(group.quaternion).setY(0).normalize() };
  }

  sees(p) {
    const { at, out } = this.eye(), to = p.clone().sub(at).setY(0);
    return to.length() > 1 && THREE.MathUtils.radToDeg(to.angleTo(out)) <= HEARS;
  }

  /** Does the Kode Dot hear remote @p from where it is? */
  hears(p) { return this.sees(p.to.at); }

  /** Everything to its place, as it is now. */
  settle() {
    let high = 0, tags = 0;
    // The biggest at the bottom.
    for (const p of this.under.sort((a, b) => b.w * b.d - a.w * a.d)) { p.low = high; high += p.h; p.at = p.kind === "tag" ? TAGS_AT[tags++ % TAGS_AT.length] : UNDER[p.kind]; }
    const { to } = this;
    this.high = high;
    const held = this.under.map((p) => p.id).join();
    if (this.rides && held !== this.offOf) { this.off = high ? this.aSide(high) : null; this.offOf = held; }
    if (!this.rides) to.y = HEIGHT + this.ground(this.its()) + high;
    for (const p of this.under) { p.to.at.set(to.x + p.at[0], to.y - HEIGHT - high + p.low, to.z + p.at[1]); p.to.turn.identity(); }
    // What is in the way moves over.
    const taken = this.rides ? [] : [this.its(), ...this.under.map((q) => q.takes)];
    for (const p of this.all.values()) if (!p.near && p !== this.held?.p && taken.some((o) => over(p.takes, o, 1))) p.to.at.copy(this.beside(p));
    clearTimeout(this.saving);
    this.saving = setTimeout(() => this.save(), 300);
  }

  /** How far from the Kode Dot's back what is @high there goes, in its own axes, to be seen: null if nothing that goes with it is there. */
  aSide(high) {
    const { dot: { group } } = this, all = new THREE.Box3();
    for (const p of this.under) all.union(new THREE.Box3(V(p.at[0] - p.w / 2, -high, p.at[1] - p.d / 2), V(p.at[0] + p.w / 2, 0, p.at[1] + p.d / 2)));
    group.updateMatrixWorld(true);
    const { min, max } = all, into = group.matrixWorld.clone().invert(), back = all.clone().translate(V(0, -HEIGHT - 0.3, 0));
    const walls = this.world.joined(this.rides.body).map((o) => {
      o.geometry.boundingBox ?? o.geometry.computeBoundingBox();
      return o.geometry.boundingBox.clone().applyMatrix4(into.clone().multiply(o.matrixWorld));
    });
    if (!walls.some((b) => b.intersectsBox(back))) return null;
    // Level with its screen, past all that goes with it on the side where there is less; its infrared looks out of the right one.
    const its = new THREE.Box3(V(-24, -1, -1), V(24, 1, 1)), row = new THREE.Box3(V(-1e4, min.y, min.z), V(1e4, 0, max.z));
    for (const b of walls) if (b.intersectsBox(row)) its.union(b);
    const left = its.min.x - GAP - max.x, right = its.max.x + GAP - min.x, off = V(-left <= right + 20 ? left : right, HEIGHT, 0);
    const low = Math.min(...[min.x, max.x].flatMap((x) => [min.z, max.z].map((z) => group.localToWorld(V(x, -high, z).add(V(off.x, 0, 0))).y)));
    if (low < GAP) off.add(V(0, GAP - low, 0).applyQuaternion(group.quaternion.clone().invert()));
    return off;
  }

  // ---- Bringing things to it, and taking them away ----

  make(kind, own) {
    const p = new Thing(kind, ++this.made, own);
    if (kind === "tag") while ([...this.all.values()].some((q) => q.is.uid === p.is.uid)) p.is = fresh(kind, Math.ceil(Math.random() * 255));
    this.all.set(p.id, p);
    this.group.add(p.group);
    return p;
  }

  /** One more @kind from the library; if there are as many as there can be, one of those. */
  put(kind) {
    const those = [...this.all.values()].filter((p) => p.kind === kind);
    if (those.length >= (THINGS[kind].most ?? 1)) return those[0];
    const p = this.make(kind, true);
    p.to.at.copy(this.beside(p));
    p.group.position.copy(p.to.at).add(V(0, 60, 0));
    this.settle();
    return p;
  }

  /** @p to the back of the Kode Dot, which goes to it if @go and it can. */
  bring(p, { go = true, tell = true } = {}) {
    const what = ANTENNA[p.kind], there = this.under.filter((q) => q !== p && ANTENNA[q.kind] === what);
    // An antenna has one thing in front, or as many tags as fit.
    const out = there.filter((q) => q.kind !== "tag" || p.kind !== "tag");
    if (!out.length && there.length >= MOST_TAGS) out.push(there[0]);
    if (tell) p.own = true;
    this.quiet(out);
    const first = !this.under.length;
    p.near = ++this.nears;
    Object.assign(p, { held: 0, from: { at: p.group.position.clone(), turn: p.group.quaternion.clone() } });
    if (this.free) {
      this.hopping = performance.now() + HOP.ms;
      const [x, z] = p.kind === "tag" ? TAGS_AT[0] : UNDER[p.kind], at = V(p.to.at.x - x, 0, p.to.at.z - z);
      if (go && first && !this.solid().some((o) => over(this.its(at), o))) { this.to.x = at.x; this.to.z = at.z; }
    }
    this.settle();
    for (const q of out) this.aside(q);
    this.ripples.at = performance.now() + 450;
    if (tell) this.tell(what);
    this.onchange(p.id);
  }

  quiet(those) { for (const p of those) { Object.assign(p, { near: 0, read: null }); p.show(); this.onchange(p.id); } }

  /** @p, that was near, is not: beside it, or off the table if nobody put it there. */
  aside(p) { if (p.own) p.to.at.copy(this.beside(p)); else this.remove(p); }

  /** @those, that are near, are not any more. If nothing else is, it is the Kode Dot that goes, to @at or to a free place near its own. */
  leave(those, at = null, tell = true) {
    if (tell) for (const p of those) p.own = true;
    this.quiet(those);
    for (const p of those) if (!p.own) this.remove(p);
    const own = those.filter((p) => p.own);
    if (own.length && this.free && !this.under.length) {
      this.hopping = performance.now() + HOP.ms;
      for (const p of own) p.to.at.y = this.ground(p.takes);
      const { x, z, w, d } = this.its(V());
      const to = at ?? this.place({ w, d }, V(this.home.x + x, 0, this.home.z + z), [...[...this.all.values()].map((p) => p.takes), ...this.solid()]).sub(V(x, 0, z));
      this.to.x = to.x; this.to.z = to.z;
    } else for (const p of own) p.to.at.copy(this.beside(p));
    this.settle();
    if (tell) for (const what of new Set(those.map((p) => ANTENNA[p.kind]))) this.tell(what);
  }

  remove(p) {
    this.all.delete(p.id);
    this.group.remove(p.group);
    // A model's shapes and pictures are of all of its kind.
    p.group.traverse((o) => { if (!o.isMesh || o.material === GLASS) return; if (!THINGS[p.kind].model) o.geometry.dispose(); if (o.material.map?.isCanvasTexture) o.material.map.dispose(); o.material.dispose(); });
    if (this.card() === p.id) this.onopen(null);
  }

  /** @p off the table. */
  drop(p) {
    const { near } = p;
    this.remove(p);
    p.near = 0;
    this.settle();
    if (near) this.tell(ANTENNA[p.kind]);
  }

  // ---- With kode-emu ----

  tell(what) {
    this.waits[what] = { n: (this.waits[what]?.n ?? 0) + 1, from: performance.now() };
    this.link.ask(ask(what, this.under));
  }

  /** What is near is what kode-emu says that is, whoever told it. */
  hear(what) {
    const { n, from } = this.waits[what] ?? {};
    if (n && performance.now() - from < ANSWERS_MS) return;
    this.waits[what] = null;
    const left = this.under.filter((p) => ANTENNA[p.kind] === what);
    const its = told(what, this.heard[what]).map((it) => {
      const i = left.findIndex((p) => same(p, it));
      return { it, p: i < 0 ? null : left.splice(i, 1)[0] };
    });
    if (left.length) this.leave(left, null, false);
    for (const { it, p: near } of its) {
      const lies = near ?? [...this.all.values()].find((p) => !p.near && p !== this.held?.p && same(p, it) && says(p) === says(it));
      const p = lies ?? this.make(it.kind, false);
      const was = JSON.stringify([p.is, p.wrote, p.read]);
      p.is = { ...p.is, ...it.is, ...(it.is.written ? { written: { ...p.is.written, ...it.is.written } } : {}) };
      p.wrote ||= !!it.wrote; p.read = it.read ?? null;
      p.show();
      if (!lies) { p.to.at.copy(this.beside(p)); p.group.position.copy(p.to.at); }
      if (!near) this.bring(p, { go: false, tell: false });
      else if (JSON.stringify([p.is, p.wrote, p.read]) !== was) { this.onchange(p.id); this.settle(); }
    }
  }

  // ---- From one page to the next ----

  get key() { return `on the table of ${this.project}`; }

  save() {
    const all = [...this.all.values()].map((p) => ({ kind: p.kind, is: p.is, own: p.own, near: p.near, wrote: p.wrote, x: p.to.at.x, z: p.to.at.z }));
    // Only for what a page keeps: one that has no room for it starts with a clear table.
    try { sessionStorage.setItem(this.key, JSON.stringify({ all, dot: [this.to.x, this.to.z], mat: { w: this.stage.laid.w, d: this.stage.laid.d } })); } catch { sessionStorage.removeItem(this.key); }
  }

  restore() {
    const kept = JSON.parse(sessionStorage.getItem(this.key) ?? "null");
    if (!kept) return;
    if (kept.all.length && kept.mat.w > this.stage.laid.w) this.lay(kept.mat);
    if (this.free) [this.to.x, this.to.z] = kept.dot;
    for (const { kind, is, own, near, wrote, x, z } of kept.all) {
      const p = this.make(kind, own);
      Object.assign(p, { is, near, wrote, held: 1 });
      p.to.at.set(x, 0, z).setY(this.ground(p.takes));
      this.nears = Math.max(this.nears, near);
      p.show();
    }
    this.settle();
    this.at_once = true;
  }

  // ---- The remote ----

  /** Remote @p sends @ir, as kode-emu is told of it: it gets there from where it can be heard. */
  send(p, ir) {
    const heard = this.hears(p), from = p.group.localToWorld(V(0, p.h / 2, -p.d / 2 - 3)), to = this.dot.group.localToWorld(WINDOW.clone());
    this.note = "";
    for (let i = 0; i < 3; i++) {
      const m = new THREE.Mesh(new THREE.TorusGeometry(4 + i, 0.9, 10, 48), new THREE.MeshBasicMaterial({ color: "#ff5a4d", transparent: true, opacity: 0, toneMapped: false }));
      m.raycast = () => {};
      m.position.copy(from); m.lookAt(to);
      this.stage.scene.add(m);
      this.beams.push({ m, from, to: heard ? to : from.clone().lerp(to, 0.6), at: -i * 0.22 });
    }
    if (heard) this.link.ask({ ir }); else this.onopen(p.id);
    this.onchange(p.id);
  }

  sendKey(p) {
    const addr = sixteen(p.is.addr), cmd = sixteen(p.is.cmd);
    if (addr !== null && cmd !== null) this.send(p, { nec: { addr, cmd } });
  }

  // ---- In the hand: hands.js says what the pointer does ----

  /** Is what @hit is on taken? A key of a remote is pressed. */
  grab(hit, e) {
    const p = this.all.get(hit.object.userData.piece), its = !p && this.free && hit.object.userData.piece === "dot";
    if (!p && !its) return null;
    const { key } = hit.object;
    if (key) {
      const { cap } = hit.object, down = 0.0009;   // its model is in metres
      cap.position.y -= down; setTimeout(() => { cap.position.y += down; }, 130);
      Object.assign(p.is, { addr: both(0), cmd: both(key.code) });
      this.onchange(p.id);
      this.sendKey(p);
      return "key";
    }
    const off = this.onTable(e, hit.point.y);
    if (!off) return null;
    this.held = { p, its, high: hit.point.y, off: off.sub(its ? this.dot.group.position : p.group.position), dragged: false };
    return "thing";
  }

  onTable(e, y) { return this.stage.ray(e).ray.intersectPlane(new THREE.Plane(V(0, 1, 0), -y), V()); }

  drag(e) {
    const { held } = this, { p, its } = held;
    if (!held.dragged) {
      held.dragged = true;
      if (its && this.under.length) this.leave(this.under, this.to.clone());
      if (p?.near) {
        const at = p.group.position.clone(), what = ANTENNA[p.kind];
        this.quiet([p]); p.own = true;
        this.settle(); this.tell(what);
        p.to.at.copy(at);
      }
    }
    const at = this.onTable(e, held.high)?.sub(held.off), { laid } = this.stage;
    if (!at) return;   // over the horizon
    at.x = THREE.MathUtils.clamp(at.x, laid.x - laid.w / 2 - 150, laid.x + laid.w / 2 + 150);
    at.z = THREE.MathUtils.clamp(at.z, laid.z - laid.d / 2 - 150, laid.z + laid.d / 2 + 150);
    if (its) {
      this.to.x = at.x; this.to.z = at.z;
      // Over a thing that it can read: that one is marked.
      const back = { ...BACK, x: at.x + BACK.x, z: at.z + BACK.z }, far = (q) => Math.hypot(q.to.at.x - at.x, q.to.at.z - at.z);
      held.onto = [...this.all.values()].filter((q) => q.kind !== "remote" && over(back, q.takes)).sort((a, b) => far(a) - far(b))[0] ?? null;
      return;
    }
    p.to.at.set(at.x, this.rides ? 14 : 9, at.z);
    const near = this.its();
    // On a robot the Kode Dot is up from the table: over it, as it is seen, is near it too.
    held.side = p.kind !== "remote" && (over({ x: at.x, z: at.z, w: p.w, d: p.d }, this.rides ? { ...near, w: near.w + 40, d: near.d + 30 } : near, 2)
      || !!this.rides && this.stage.ray(e).ray.intersectsBox(new THREE.Box3().setFromObject(this.dot.glass).expandByScalar(15)));
  }

  /** Let go: the id of the thing whose card is to be opened, if one is. */
  let_go() {
    const { p, its, dragged, side, onto } = this.held;
    this.held = null;
    if (!dragged) return null;
    if (its) {
      if (onto) { this.bring(onto); return onto.id; }
      const { w, d, x, z } = this.its(), away = V(x - this.to.x, 0, z - this.to.z), solid = this.solid();
      if (solid.some((o) => over({ w, d, x, z }, o))) this.to.copy(this.place({ w, d }, V(x, 0, z), solid).sub(away));
      this.settle();
      return null;
    }
    if (side) { this.bring(p, { go: false }); return p.id; }
    const others = this.others(p);
    p.to.at.y = 0;
    if (others.some((o) => over(p.takes, o))) p.to.at.copy(this.place(p.takes, p.to.at, others));
    p.to.at.y = this.ground(p.takes);
    this.settle();
    return p.kind === "remote" ? p.id : null;
  }

  // ---- What is seen ----

  /** Where a remote is heard from, on the table, and the waves that go out as something comes near. */
  effects() {
    const c = Object.assign(document.createElement("canvas"), { width: 256, height: 256 }), g = c.getContext("2d"), f = g.createRadialGradient(128, 128, 0, 128, 128, 128);
    // Brighter by its window, and nothing where it ends.
    f.addColorStop(0, "#fff"); f.addColorStop(0.75, "#ffffffb0"); f.addColorStop(1, "#ffffff00"); g.fillStyle = f; g.fillRect(0, 0, 256, 256);
    const map = new THREE.CanvasTexture(c);
    map.colorSpace = THREE.SRGBColorSpace;
    this.fan = new THREE.Mesh(new THREE.CircleGeometry(150, 48, turned(-HEARS), turned(2 * HEARS)).rotateX(-Math.PI / 2), new THREE.MeshBasicMaterial({ map, transparent: true, opacity: 0, depthWrite: false, toneMapped: false }));
    this.fan.raycast = () => {}; this.fan.visible = false;
    this.stage.scene.add(this.fan);
    this.ripples = { at: -1e9, all: [] };
    const round = (S, w, d, r) => { const a = w / 2, b = d / 2; return new S().moveTo(r - a, -b).lineTo(a - r, -b).absarc(a - r, r - b, r, -Math.PI / 2, 0).lineTo(a, b - r).absarc(a - r, b - r, r, 0, Math.PI / 2).lineTo(r - a, b).absarc(r - a, b - r, r, Math.PI / 2, Math.PI).lineTo(-a, r - b).absarc(r - a, r - b, r, Math.PI, 1.5 * Math.PI); };
    const ring = round(THREE.Shape, 50.6, 80.6, 9.8);
    ring.holes.push(round(THREE.Path, 47, 77, 8));
    for (let i = 0; i < 3; i++) {
      const m = new THREE.Mesh(new THREE.ShapeGeometry(ring, 16).rotateX(-Math.PI / 2), new THREE.MeshBasicMaterial({ color: "#FFAC00", transparent: true, opacity: 0, side: THREE.DoubleSide, toneMapped: false, depthWrite: false }));
      m.raycast = () => {}; m.visible = false;
      this.ripples.all.push(m);
      this.stage.scene.add(m);
    }
  }

  move(dt) {
    const now = performance.now(), { dot, held } = this, d = dot.group;
    // By the clock: a covered window goes from one picture to the next in one step.
    const since = (now - (this.last ?? now)) / 1000, k = this.at_once || UNSEEN || still.matches ? 1 : 1 - Math.exp(-since * 13);
    this.last = now; this.at_once = false;
    if (!this.rides) {
      const high = k === 1 ? 0 : now < this.hopping ? HOP.mm : held?.its && held.dragged ? 26 : 0;
      dot.at.lerp(this.to.clone().setY(this.to.y + high), k);
      if (dot.at.distanceTo(this.to) < 0.01) dot.at.copy(this.to);
    }
    for (const p of this.all.values()) {
      let { at, turn } = p.to;
      if (p.near && this.rides) {   // held to its back, and it goes with it
        p.held = k === 1 ? 1 : Math.min(1, p.held + since * 3);
        const s = THREE.MathUtils.smoothstep(p.held, 0, 1);
        p.group.position.lerpVectors(p.from.at, d.localToWorld(V(p.at[0], -HEIGHT - 0.3 - this.high + p.low, p.at[1]).add(this.off ?? V())), s);
        p.group.quaternion.slerpQuaternions(p.from.turn, d.quaternion, s);
      } else {
        if (p.kind === "remote") {
          const to = this.eye().at.sub(at);
          turn = new THREE.Quaternion().setFromAxisAngle(V(0, 1, 0), THREE.MathUtils.clamp(Math.atan2(-to.x, -to.z), -1.1, 1.1));
        }
        p.group.position.lerp(at, k);
        p.group.quaternion.slerp(turn, k);
      }
      if (p.kind === "phone") {   // its antenna is in its back
        p.over += ((p.near ? 1 : 0) - p.over) * k;
        p.turner.rotation.z = Math.PI * p.over; p.turner.position.y = p.h * p.over + 30 * Math.sin(Math.PI * p.over);
      }
      const on = held?.onto === p || (held?.p === p && held.side) ? 0.16 : 0;
      for (const c of p.lit) c.setScalar(on);
    }
    this.shine(dt, k);
  }

  shine(dt, k) {
    const { fan, dot: { group: d } } = this, now = performance.now(), remote = [this.held?.p, this.all.get(this.card())].find((p) => p?.kind === "remote");
    fan.material.opacity += ((remote ? 0.5 : 0) - fan.material.opacity) * k;
    fan.visible = fan.material.opacity > 0.01;
    if (fan.visible) {
      const { at, out } = this.eye();
      fan.position.set(at.x, 0.25, at.z); fan.rotation.y = Math.atan2(-out.z, out.x);
      if (remote) fan.material.color.set(this.hears(remote) ? "#FFD27A" : "#ffffff");
    }
    this.ripples.all.forEach((m, i) => {
      const s = ((now - this.ripples.at) / 1000 - i * 0.22) / 1.1;
      m.visible = s > 0 && s < 1;
      if (!m.visible) return;
      m.position.copy(d.localToWorld(V(0, this.off ? -4 : -HEIGHT + 0.8, 11.2))); m.quaternion.copy(d.quaternion);
      m.scale.setScalar(1 + 0.45 * s); m.material.opacity = 1 - s;
    });
    this.beams = this.beams.filter((b) => {
      b.at += dt * 1.9;
      if (b.at >= 1) { this.stage.scene.remove(b.m); b.m.geometry.dispose(); b.m.material.dispose(); return false; }
      b.m.position.lerpVectors(b.from, b.to, Math.max(0, b.at));
      b.m.material.opacity = b.at <= 0 ? 0 : 0.95 * Math.sin(Math.PI * b.at) ** 0.5;
      return true;
    });
  }

  /** All there is on the table, where it is going. */
  box() {
    const b = new THREE.Box3();
    for (const { takes: { x, z, w, d }, h } of this.all.values()) b.union(new THREE.Box3(V(x - w / 2, 0, z - d / 2), V(x + w / 2, h, z + d / 2)));
    return b;
  }

  /** For whoever asks how the table is (look.js). */
  figures() {
    return Object.fromEntries([...this.all.values()].map((p) => [p.id.slice("object:".length), { near: !!p.near, says: says(p) || undefined, beside: p.near && this.off ? true : undefined, heard: p.kind === "remote" ? this.hears(p) : undefined, at_mm: p.near && this.rides ? undefined : [p.to.at.x, -p.to.at.z].map(Math.round) }]));
  }
}
