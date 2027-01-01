// The library: Kode's parts on a table of their own, each as big as it is, over
// the project's while it is open. They are in trays, a mat for each kind of
// part, chosen at the left. One that is pressed is taken in the hand: it
// comes up off the mat, turns with the pointer, and says what it is. What is
// said of a part comes from kode-emu (GET /api/library); only how each lies on
// the mat and is held is written here.

import * as THREE from "three";
import { glaze, loader, UNLIT } from "./dot.js";
import { finish } from "./finish.js";
import { el, slider, toggle } from "./make.js";
import { mat, sizeFor } from "./mat.js";
import { nameOf } from "./own.js";
import { Smoke } from "./smoke.js";
import { Stage } from "./stage.js";
import { tidy } from "./tidy.js";
import { num, t } from "./words.js";
import { SERVO_OUTSIDE } from "./world.js";

const V = (...a) => new THREE.Vector3(...a);
/** The trays, and the kinds of part that go in each. One with nothing in it is not there. */
const TRAYS = [
  { name: "Kode", kinds: ["board", "module", "accessory"] },
  { name: "Motors", kinds: ["motor", "mechanical"] },
  { name: "Sensors", kinds: ["sensor"] },
  { name: "Electronics", kinds: ["input", "light", "passive"] },
  // What is put in front of the Kode Dot, which is not a part of an invention.
  { name: "Objects", kinds: ["object"] },
];
/** What goes in none of them. */
const REST = { name: "More parts", kinds: [] };
/** Whose they are, when not Kode's: a tray for the open project's own, the first, and one for the person's, the last. */
const OWNED = { project: { name: "This invention" }, mine: { name: "My parts" } };
/** The aerials, in mm: a part lies in line with the others by its case, and they go beyond it. */
const AERIAL = { "kode:mesh": 50, "kode:fck": 50 };
/** Between a part and the next, room for its name under it, how wide a name can be, and what the mat's own logo takes of a corner. */
const GAP = 24, NAME = 26, TAG = 46, LOGO = { w: 128, d: 44 }, EDGE = 14;
/** How each lies, when not as its file has it: its label up. */
const Q = Math.PI / 2, LIES = { "kode:servo": [0, -Q, Q], "kode:tt-motor": [0, 0, -Q] };
/** How each is held out to be seen, when not as a board is. */
const HELD = { "kode:servo": [0.25, -0.75], "kode:tt-motor": [0.85, 0.45, true], "kode:mesh": [0.85, -0.5, true], "kode:fck": [0.85, -0.5, true], "kode:tt-wheel": [1.0, 0.45] };
/** The table from above. */
const HOME = V(0, 1, 0.62);
/** What the trays take at the left, in pixels, and how far one goes to leave its place to another, in mm. */
const SIDE = 176, AWAY = 420;
/** The size of a tray's picture. */
const SEEN = { w: 104, h: 74 };
/** The room the card takes at the side. */
const CARD = 372;

/** The parts in rows on the smallest mat they fit on, the last row beside the mat's logo. */
function arrange(pieces) {
  // One that is not Kode's may be tiny: its name is wider than it, and has its room.
  const wide = (p) => (p.about.whose ? Math.max(p.as.x, TAG) : p.as.x), deep = (p) => p.as.z - (AERIAL[p.about.part] ?? 0);
  let best = null;
  for (let n = 1; n <= pieces.length; n++) {
    const each = Math.ceil(pieces.length / n), rows = [];
    for (let i = 0; i < pieces.length; i += each) rows.push(pieces.slice(i, i + each));
    const sizes = rows.map((row) => ({
      w: row.reduce((sum, p) => sum + wide(p), GAP * (row.length - 1)),
      back: Math.max(...row.map((p) => deep(p) / 2 + (AERIAL[p.about.part] ?? 0))), front: Math.max(...row.map(deep)) / 2,
    }));
    if (rows.length > 1) sizes.at(-1).w += LOGO.w;
    const w = Math.max(...sizes.map((s) => s.w)) + 2 * EDGE;
    const d = sizes.reduce((sum, s) => sum + s.back + s.front + NAME, 2 * EDGE) + (rows.length > 1 ? 0 : LOGO.d);
    const box = new THREE.Box3(V(-w / 2, 0, -d / 2), V(w / 2, 40, d / 2)), size = sizeFor(box);
    if (w <= size.w && d <= size.d && (!best || size.w < best.size.w)) best = { rows, sizes, d, box, size };
  }
  const { rows, sizes, d, size } = best, spare = (size.d - d) / rows.length;   // over each row: under the last there is its name
  let z = -size.d / 2 + EDGE;
  rows.forEach((row, i) => {
    const s = sizes[i], beside = i && i === rows.length - 1 ? LOGO.w : 0;
    // What is left of the row goes between its parts, and at its ends.
    const room = (size.w - beside - 2 * EDGE - row.reduce((sum, p) => sum + wide(p), 0)) / row.length;
    let x = -size.w / 2 + EDGE + beside;
    z += spare + s.back;
    for (const p of row) {
      p.rest.x = x + room / 2 + wide(p) / 2;
      p.rest.z = z - (AERIAL[p.about.part] ?? 0) / 2;
      p.group.position.copy(p.rest);
      x += room + wide(p);
    }
    z += s.front + NAME;
  });
  return best;
}

const small = () => innerWidth <= 760;
const still = matchMedia("(prefers-reduced-motion: reduce)");

export class Library {
  /** @parts as kode-emu gives them, and things.js's and own.js's; @under is the project's table; @leave is called to go back to the
   *  project's table, and @onput with one of things.js's that goes to it. @mine keeps the person's own. */
  constructor(parts, under, leave, onput, mine) {
    // Those with a model that is the part's own, and not a stand-in for one still to be chosen.
    this.parts = parts.filter((p) => p.model && !p.provisional);
    this.box = document.getElementById("library");
    this.under = under;
    this.leave = leave;
    this.onput = onput;
    this.mine = mine;
    this.saved = new Set();   // the names of those saved while this page is open
    this.pieces = [];
    this.trays = [];
    this.tray = null;
    this.held = this.over = null;
    // Before the table's own keys, which are the Kode Dot's buttons.
    addEventListener("keydown", (e) => this.key(e), { capture: true });
  }

  get open() { return !this.box.hidden; }

  show(on) {
    if (on === this.open) return;
    this.box.hidden = !on;
    if (!on) { this.drop(); this.stage.sleep(true); return; }
    if (!this.stage) this.laid = this.lay(); else this.stage.sleep(false);
    this.home(true);
  }

  /** The table, the first time it is opened. */
  async lay() {
    const host = el("div.table"), say = el("p", {}, t("Loading the parts…"));
    this.tags = el("div.tags"); this.spots = el("div.spots"); this.sheet = el("aside.sheet", { hidden: true });
    this.list = el("nav.trays", { "aria-label": t("Trays") });
    this.box.append(host, el("header", {}, el("h1", {}, t("Library")), say), this.tags, this.list, this.rail(), this.spots, this.sheet);
    const stage = this.stage = new Stage(host, this.under);
    this.onlaid?.(stage);
    this.smoke = new Smoke(stage);
    // Its words are over the mat once it is seen from nearer.
    stage.controls.addEventListener("start", () => this.box.classList.add("moved"));
    stage.moving.push((dt) => this.move(dt));
    stage.before.push(() => this.label());
    this.hands(host);
    addEventListener("resize", () => { if (this.open && !this.held && !stage.byHand) this.home(true); });
    try {
      this.pieces = await this.all(this.parts);
      this.fill();
      this.home(true);
      await stage.warm();
      await Promise.all(this.trays.map((tray) => tray.mat.drawn));
      for (const tray of this.trays) this.picture(tray);
      this.choose(this.trays[0], true);
      stage.draw();
      say.textContent = t("The parts, at their real size. Click one to pick it up.");
    } catch (e) { console.error(e); say.textContent = t("The parts could not be loaded: {x}", e.message); }
    host.classList.add("laid");
    tidy(stage);
  }

  /** How far down the trays are, when they do not all fit: a short mark on a line beside them, that can be dragged. They fade where they go on. */
  rail() {
    const { list } = this, mark = el("i"), line = el("div.rail", { hidden: true, "aria-hidden": "true" }, mark);
    const more = () => list.scrollHeight - list.clientHeight;
    const show = () => {
      const all = more(), at = list.scrollTop;
      line.hidden = all < 2;
      list.style.setProperty("--above", `${Math.min(28, Math.max(0, at))}px`);
      list.style.setProperty("--below", `${Math.min(28, Math.max(0, all - at))}px`);
      if (all >= 2) mark.style.transform = `translateY(${Math.min(1, Math.max(0, at / all)) * (line.clientHeight - mark.offsetHeight)}px)`;
    };
    let from = null;
    line.onpointerdown = (e) => {
      line.setPointerCapture(e.pointerId);
      const r = line.getBoundingClientRect(), long = r.height - mark.offsetHeight;
      if (e.target !== mark) list.scrollTop = (e.clientY - r.top - mark.offsetHeight / 2) / long * more();
      from = { y: e.clientY, at: list.scrollTop, long };
    };
    line.onpointermove = (e) => { if (from) list.scrollTop = from.at + (e.clientY - from.y) / from.long * more(); };
    line.onpointerup = line.onpointercancel = () => { from = null; };
    list.addEventListener("scroll", show);
    const sizes = new ResizeObserver(show);
    sizes.observe(list);
    new MutationObserver(show).observe(list, { childList: true });
    return line;
  }

  /** Each part to its tray, and each tray with its mat. */
  fill() {
    const known = TRAYS.flatMap((x) => x.kinds), { stage } = this;
    const kodes = this.pieces.filter((p) => !p.about.whose);
    for (const about of [OWNED.project, ...TRAYS, REST, OWNED.mine]) {
      const pieces = about.kinds ? kodes.filter((p) => (about === REST ? !known.includes(p.about.kind) : about.kinds.includes(p.about.kind)))
        : this.pieces.filter((p) => OWNED[p.about.whose] === about);
      if (pieces.length) this.add(about, pieces);
    }
    this.reach();
    this.tray = this.trays[0];
  }

  /** One more tray at the end, with @pieces on its mat. */
  add(about, pieces) {
    const { size, box } = arrange(pieces), group = new THREE.Group(), tray = { about, name: t(about.name), pieces, size, box, group, to: 0 };
    tray.mat = mat(size, this.stage.renderer.capabilities.getMaxAnisotropy());
    group.add(tray.mat, ...pieces.map((p) => p.group));
    this.stage.scene.add(group);
    tray.view = el("canvas", { width: SEEN.w * 2, height: SEEN.h * 2 });
    tray.button = el("button", { onclick: () => this.choose(tray) }, tray.view, el("span", {}, tray.name));
    for (const p of pieces) { p.tray = tray; this.tags.append(p.tag); }
    this.trays.push(tray);
    this.list.append(tray.button);
    return tray;
  }

  /** The light reaches the corners of the biggest. */
  reach() { this.stage.reach(this.trays.reduce((a, b) => (b.size.w > a.size.w ? b : a)).size); }

  /** The person's own parts are @parts now; the one called @fresh is not as it was. */
  async renew(parts, fresh) {
    this.parts = [...this.parts.filter((p) => p.whose !== "mine"), ...parts];
    await this.laid;
    if (!this.trays.length) return;   // not open yet: they will be there
    const is = (p) => p.about.whose === "mine", there = new Map(this.pieces.filter(is).map((p) => [p.about.part, p]));
    const pieces = (await Promise.all(parts.map(async (a) => (nameOf(a) !== fresh && there.get(a.part)) || (await this.all([a]))[0]))).filter(Boolean);
    const old = this.trays.find((x) => x.about === OWNED.mine), here = this.tray === old;
    if (this.held && is(this.held)) this.drop();
    if (old) {
      this.stage.scene.remove(old.group);
      old.button.remove();
      for (const p of old.pieces) p.tag.remove();
      this.trays.splice(this.trays.indexOf(old), 1);
    }
    this.pieces = [...this.pieces.filter((p) => !is(p)), ...pieces];
    const tray = pieces.length ? this.add(OWNED.mine, pieces) : null;
    this.reach();
    if (here) this.choose(tray ?? this.trays[0], true);
    if (!tray) return;
    if (!here) { tray.group.visible = false; for (const p of pieces) p.tag.hidden = true; tray.button.setAttribute("aria-pressed", "false"); }
    await tray.mat.drawn;
    const seen = this.trays.map((x) => x.group.visible);
    this.picture(tray);
    this.trays.forEach((x, i) => { x.group.visible = seen[i]; });
    this.stage.draw();
  }

  /** The tray as it is seen from above, small, for its button. */
  picture(tray) {
    const { stage } = this, { camera, size } = stage, was = { at: camera.position.clone(), turned: camera.quaternion.clone(), aspect: camera.aspect };
    for (const x of this.trays) x.group.visible = x === tray;
    stage.size = new THREE.Vector2(SEEN.w, SEEN.h);
    camera.aspect = SEEN.w / SEEN.h;
    const tan = Math.tan(camera.fov * Math.PI / 360);
    camera.position.set(0, Math.max(tray.size.d / tan, tray.size.w / tan / camera.aspect) / 2 * 1.06, 0);
    camera.quaternion.setFromEuler(new THREE.Euler(-Math.PI / 2, 0, 0));
    camera.updateProjectionMatrix();
    stage.draw();
    tray.view.getContext("2d").drawImage(stage.renderer.domElement, 0, 0, tray.view.width, tray.view.height);
    stage.size = size;
    stage.drawnAt = 0;   // what is in the window now is this small one
    camera.aspect = was.aspect;
    camera.position.copy(was.at); camera.quaternion.copy(was.turned);
    camera.updateProjectionMatrix();
  }

  /** Another tray: it comes from where it is in the list, and the one that was there goes the other way. */
  choose(tray, now = false) {
    const from = this.tray, down = this.trays.indexOf(tray) > this.trays.indexOf(from) ? 1 : -1;
    if (tray === from && !now) return;
    this.put();
    this.freed();
    this.hover(null);
    for (const x of this.trays) {
      x.button.setAttribute("aria-pressed", String(x === tray));
      for (const p of x.pieces) p.tag.hidden = x !== tray;
      if (x !== tray && x !== from) x.group.visible = false;
    }
    this.tray = tray;
    tray.button.scrollIntoView({ block: "nearest", inline: "nearest" });
    tray.group.visible = true;
    if (now) { for (const x of this.trays) { x.group.visible = x === tray; x.group.position.z = x.to = 0; } } else {
      if (Math.abs(tray.group.position.z) < 1) tray.group.position.z = down * AWAY;
      tray.to = 0;
      from.to = -down * AWAY;
    }
    this.home(now);
  }

  /** The pieces of @parts. One of the person's or the project's that cannot be read is not there, and the rest are. */
  async all(parts) {
    const got = await Promise.all(parts.map((p) => this.piece(p).catch((e) => { if (!p.whose) throw e; console.error(`${p.part}: ${e.message}`); return null; })));
    return got.filter(Boolean);
  }

  async piece(about) {
    const model = about.make ? about.make() : about.whose ? await loader.one(about.model) : (await loader.loadAsync(`../models/${about.model}`)).scene, inner = new THREE.Group(), group = new THREE.Group();
    if (!about.make) model.scale.setScalar(1000);   // things.js draws in mm
    inner.add(model); group.add(inner);
    const box = new THREE.Box3().setFromObject(model), middle = box.getCenter(V()), size = box.getSize(V());
    model.position.sub(middle);   // it turns about its middle
    const lies = new THREE.Quaternion().setFromEuler(new THREE.Euler(...(LIES[about.part] ?? [0, 0, 0]), "YXZ"));
    const as = new THREE.Box3().setFromCenterAndSize(V(), size).applyMatrix4(new THREE.Matrix4().makeRotationFromQuaternion(lies)).getSize(V());
    inner.quaternion.copy(lies);
    const p = { about, lies, as, model, inner, group, size, middle, to: lies.clone(), rest: V(0, as.y / 2 + 0.3, 0) };
    const servo = about.part === "kode:servo";
    model.traverse((o) => { if (o.isMesh) { o.castShadow = o.receiveShadow = about.make ? !o.shy && !o.material.transparent : !servo || SERVO_OUTSIDE.test(o.name); o.userData.piece = p; } });
    if (servo) this.smoke.add(model); else if (!about.make && !about.whose) await finish(model, about.model.replace(".glb", ""));
    if (about.part === "kode:dot") this.off(model);
    p.tag = el("button", { onclick: () => this.take(p) }, t(about.name));
    p.tag.onpointerenter = () => this.hover(p); p.tag.onpointerleave = () => this.hover(null);
    return p;
  }

  /** The Kode Dot, as it is when it is off. */
  off(model) {
    glaze(model);
    const paint = (n, m) => { const o = model.getObjectByName(n); if (o) o.material = m; };
    paint("DISPLAY_ACTIVE_AREA", new THREE.MeshBasicMaterial({ color: "#000", side: THREE.DoubleSide }));
    const guide = new THREE.MeshStandardMaterial({ color: UNLIT, roughness: 0.55 });
    paint("LIGHT_GUIDE", guide); paint("LIGHT_GUIDE_RUNNER", guide);
  }

  // ---- Taking one ----

  /** The part @name, such as "kode:servo", in the hand, once the table is there. */
  async bring(name) {
    await this.laid;
    const p = this.pieces.find((x) => x.about.part === name);
    if (!p) { console.error(`no part ${name} in the library`); return; }
    this.choose(p.tray);
    if (this.open) this.take(p);
  }

  home(now) {
    this.box.classList.remove("moved");
    if (!this.tray) return;
    const { w, d } = this.tray.size, all = new THREE.Box3(V(-w / 2, 0, -d / 2), V(w / 2, 20, d / 2));
    // The trays are at its left: that much of the picture is not for the mat.
    if (!small()) all.min.x -= w * Math.max(0, SIDE / this.stage.host.clientWidth - 0.08) * 1.3;
    this.stage.look(all, HOME, now);
  }

  take(p) {
    const { stage } = this;
    if (this.held === p) return;
    this.put();
    this.held = p;
    this.hover(null);
    this.box.classList.add("held");
    Object.assign(stage.controls, { enableRotate: false, enablePan: false, zoomToCursor: false });
    // Held out over the table, looked at a little from above, the card at its side.
    const big = Math.max(p.size.x, p.size.y, p.size.z), dir = V(0, 0.62, 1).normalize(), right = V(1, 0, 0), up = dir.clone().cross(right);
    p.lift = big * 0.55 + 95;
    const w = stage.host.clientWidth, tan = Math.tan(stage.camera.fov * Math.PI / 360), { aspect } = stage.camera;
    const [across, high] = small() ? [0.86, 0.44] : [(w - CARD) / w * 0.72, 0.6];
    const far = Math.max(big / 2 / (tan * high), big / 2 / (tan * aspect * across)), to = V(p.rest.x, p.lift, p.rest.z);
    if (small()) to.addScaledVector(up, -tan * far * 0.5);
    else to.addScaledVector(right, tan * far * aspect * CARD / w).addScaledVector(up, -tan * far * 0.08);
    stage.looked = null;
    stage.flight = { at: to.clone().addScaledVector(dir, far), to };
    const [x, y, lying] = HELD[p.about.part] ?? [0.62, -0.45];
    p.to.setFromEuler(new THREE.Euler(x, y, 0));
    if (lying) p.to.multiply(p.lies);   // the side that is up on the mat
    this.card(p);
    this.mark(p);
  }

  /** What is held goes back to its place. */
  put() {
    if (!this.held) return;
    this.held.to.copy(this.held.lies);
    this.held.spin = false;
    this.held = null;
    this.box.classList.remove("held");
    this.sheet.hidden = true;
    this.spots.replaceChildren();
  }

  /** The same, and the whole table is seen again. */
  drop() {
    if (!this.held) return;
    this.put();
    this.freed();
    this.home(false);
  }

  /** The table is moved by hand again, and not what was held. */
  freed() { Object.assign(this.stage.controls, { enableRotate: true, enablePan: true, zoomToCursor: true }); }

  hover(p) {
    if (this.over === p) return;
    this.over?.tag.classList.remove("on");
    p?.tag.classList.add("on");
    this.over = p;
    this.stage.host.dataset.cursor = p ? "press" : this.held ? "take" : "";
  }

  hands(host) {
    const hit = (e) => this.stage.ray(e).intersectObjects((this.tray?.pieces ?? []).map((p) => p.group), true)[0]?.object.userData.piece ?? null;
    let from = null;
    host.addEventListener("pointerdown", (e) => {
      from = { x: e.clientX, y: e.clientY, lx: e.clientX, ly: e.clientY, id: e.pointerId };
      if (this.held) this.stage.host.dataset.cursor = "taken";
    });
    host.addEventListener("pointermove", (e) => {
      if (from && this.held && e.pointerId === from.id) {
        // The piece goes with the pointer, as a ball would.
        this.held.to.premultiply(new THREE.Quaternion().setFromEuler(new THREE.Euler((e.clientY - from.ly) * 0.009, (e.clientX - from.lx) * 0.009, 0)));
        from.lx = e.clientX; from.ly = e.clientY;
      } else if (!this.held && !from) this.hover(hit(e));
    });
    host.addEventListener("pointerup", (e) => {
      if (from && Math.hypot(e.clientX - from.x, e.clientY - from.y) < 5) {
        const p = hit(e);
        if (!this.held) { if (p) this.take(p); } else if (!p) this.drop();
      }
      from = null;
      this.stage.host.dataset.cursor = this.held ? "take" : "";
    });
    host.addEventListener("pointercancel", () => { from = null; });
  }

  key(e) {
    // The window for connecting an AI may be over it, and has its own.
    if (!this.open || !document.getElementById("ais").hidden) return;
    e.stopImmediatePropagation();
    if (e.key === "Escape") { if (this.held) this.drop(); else this.leave(); }
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key], all = this.tray?.pieces ?? [];
    if (this.held && step && e.target.type !== "range") this.take(all[(all.indexOf(this.held) + step + all.length) % all.length]);
    const other = !this.held && this.trays[this.trays.indexOf(this.tray) + ({ ArrowDown: 1, ArrowUp: -1 }[e.key] ?? 0)];
    if (other) this.choose(other);
  }

  move(dt) {
    const by = (rate) => (still.matches ? 1 : 1 - Math.exp(-dt * rate));
    for (const { group, to } of this.trays) {
      if (!group.visible) continue;
      group.position.z += (to - group.position.z) * by(11);
      if (Math.abs(to - group.position.z) < 0.5) { group.position.z = to; group.visible = !to; }
      if (!group.visible) group.position.z = 0;
    }
    for (const p of this.pieces) {
      p.group.position.y += ((p === this.held ? p.lift : p.rest.y) - p.group.position.y) * by(9);
      p.inner.quaternion.slerp(p.to, by(14));
      if (p.spin) p.turns.rotation.y += dt * p.about.figures.speed.value / 60 * 2 * Math.PI * 0.2;   // a fifth of its speed, to be seen
      p.group.updateMatrixWorld(true);
    }
  }

  /** Names under the pieces, or what the one in the hand has on it. */
  label() {
    if (this.held) return this.follow();
    for (const p of this.tray?.pieces ?? []) {
      const at = this.stage.onPage(V(p.rest.x, 0, p.rest.z + p.as.z / 2 + 5 + p.tray.group.position.z));
      p.tag.style.transform = `translate(${at.x}px, ${at.y}px) translate(-50%, 0)`;
    }
  }

  // ---- What is said of it ----

  card(p) {
    const a = p.about, size = p.size.toArray().sort((x, y) => y - x).map((v) => num(v, v < 1 ? 1 : 0)).join(" × ");
    const groups = new Map();
    for (const pin of a.pins) { const g = pin.group ?? ""; groups.set(g, [...(groups.get(g) ?? []), pin]); }
    const pin = (x) => {
      const b = el(`button.${x.type}`, {}, x.name);
      b.onpointerenter = b.onfocus = () => this.point(x);
      b.onpointerleave = b.onblur = () => this.point(null);
      return b;
    };
    const copy = el("button", { onclick: () => navigator.clipboard.writeText(a.part).then(() => { copy.textContent = t("Copied"); }, () => { copy.textContent = t("Select it and copy it"); }) }, t("Copy"));
    let play = null;
    if (a.part === "kode:servo") {
      const horn = p.model.getObjectByName("OUTPUT"), to = (v) => { horn.rotation.y = THREE.MathUtils.degToRad(v - 90); };
      to(90);
      play = slider(t("Move it"), 0, 180, 90, (v) => `${v}°`, to);
    }
    if (a.part === "kode:smart-servo") {
      const turn = ["HORN", "HORN_SCREW", "OUTPUT"].map((n) => p.model.getObjectByName(n)).filter(Boolean);
      play = slider(t("Move it"), -180, 180, 0, (v) => `${v}°`, (v) => turn.forEach((o) => { o.rotation.y = THREE.MathUtils.degToRad(v); }));
    }
    if (a.part === "kode:tt-motor") { p.turns = p.model.getObjectByName("SHAFT"); play = toggle(t("Spin it"), false, (on) => { p.spin = on; }); }
    this.sheet.replaceChildren(...[
      el("header", {}, el("h2", {}, t(a.name)), el("button.shut", { onclick: () => this.drop(), "aria-label": t("Put it back") }, "✕")),
      a.summary && el("p", {}, t(a.summary)),
      a.shown_only && el("div.aside", {}, t("For now you can only look at it: Kode Emu can't run it in a project yet.")),
      a.make && el("button.soft.wide.put", { onclick: () => this.onput(a.part) }, t("Put it on the table")),
      ...this.toKeep(p),
      play, el("dl", {}, row(t("Size"), `${size} mm`)), ...figures(a), a.note && el("div.aside", {}, t(a.note)),
      ...(a.pins.length ? [el("h3", {}, t("Pins")), el("div.pins", {}, ...[...groups].flatMap(([g, all]) => [g && el("b", {}, title(g)), ...all.map(pin)].filter(Boolean)))] : []),
      ...(a.make ? [] : [el("h3", {}, t("Its name in a project")), el("div.code", {}, el("span", {}, a.part), copy)]),
      a.whose === "mine" && el("button.off", { disabled: !!p.busy, onclick: () => this.does(p, () => this.mine.forget(a)) }, t("Remove from My parts"))].filter(Boolean));
    this.sheet.hidden = false;
    this.sheet.scrollTop = 0;
  }

  /** What there is to say or do of @p, one that is not Kode's, with the person's own. */
  toKeep(p) {
    const wrong = p.wrong && el("p.wrong", { role: "alert" }, p.wrong), a = p.about, name = nameOf(a);
    if (a.whose !== "project") return [wrong];
    const there = this.mine.has(name);
    if (there && this.saved.has(name)) return [el("div.aside", { role: "status" }, t("It's in My parts: you can use it in any project."))];
    return [there && !p.busy && el("div.aside", {}, t("There is already one with this name in My parts.")), wrong,
      el("button.soft.wide.put", { disabled: !!p.busy, onclick: () => this.does(p, async () => { this.saved.delete(name); await this.mine.keep(a); this.saved.add(name); }) },
        p.busy ? t("Saving…") : there ? t("Replace it with this one") : t("Save to My parts"))];
  }

  /** @what, that takes a while, with @p; its card says how it goes, if it is still in the hand. */
  async does(p, what) {
    const card = () => { if (this.held === p) this.card(p); };
    Object.assign(p, { busy: true, wrong: null });
    card();
    try { await what(); } catch (e) { p.wrong = e.message; }
    p.busy = false;
    card();
  }

  /** A label on each connector of the piece, and a dot on the pin that is pointed at. */
  mark(p) {
    const groups = new Map();
    for (const pin of p.about.pins) for (const at of pin.at) { const g = connector(pin); groups.set(g, [...(groups.get(g) ?? []), V(...at)]); }
    this.labels = [];
    for (const [g, all] of groups) {
      // The Maker has GND at both sides: a label for each.
      const sides = p.about.part === "kode:maker" && g === "GND" ? [all.filter((v) => v.x < 0), all.filter((v) => v.x >= 0)] : [all];
      for (const at of sides) {
        const mid = at.reduce((s, v) => s.add(v), V()).divideScalar(at.length), off = mid.clone().multiplyScalar(1000).sub(p.middle);
        const out = Math.abs(off.x / p.size.x) > Math.abs(off.z / p.size.z) ? V(Math.sign(off.x), 0, 0) : V(0, 0, Math.sign(off.z));
        this.labels.push({ e: el("span", {}, title(g)), g, mid, out });
      }
    }
    this.dots = el("div");
    this.pointed = null;
    this.spots.replaceChildren(...this.labels.map((l) => l.e), this.dots);
    this.follow();
  }

  point(pin) {
    this.pointed = pin?.at.length ? pin : null;
    this.dots.replaceChildren(...(this.pointed?.at ?? []).map(() => el("i")));
    for (const l of this.labels) l.e.classList.toggle("on", !!this.pointed && connector(this.pointed) === l.g);
  }

  follow() {
    const { held, stage, pointed } = this, on = (v) => stage.onPage(held.model.localToWorld(v.clone()));
    held.model.updateWorldMatrix(true, false);
    const settled = Math.abs(held.group.position.y - held.lift) < 4;
    for (const l of this.labels) {
      // Beside the piece, out from where the connector is.
      const a = on(l.mid), b = on(l.mid.clone().addScaledVector(l.out, 0.006)), d = Math.hypot(b.x - a.x, b.y - a.y) || 1;
      const ux = (b.x - a.x) / d, uy = (b.y - a.y) / d, w = l.e.offsetWidth / 2 + 12, h = l.e.offsetHeight / 2 + 12;
      const reach = d * 0.45 + Math.min(w / Math.max(Math.abs(ux), 1e-3), h / Math.max(Math.abs(uy), 1e-3));
      l.e.style.transform = `translate(${a.x + ux * reach}px, ${a.y + uy * reach}px) translate(-50%, -50%)`;
      l.e.style.opacity = settled ? 1 : 0;
    }
    pointed?.at.forEach((v, i) => { const a = on(V(...v)); this.dots.children[i].style.transform = `translate(${a.x}px, ${a.y}px)`; });
  }
}

const FIGURES = { weight: "Weight", torque: "Maximum strength", speed: "Speed", voltage: "Voltage", current: "Current", stall_current: "Current when stuck", motor_current: "Current per motor" };
const GROUPS = { power: "Power", signals: "Signals", sensors: "Sensors" };
const title = (g) => (GROUPS[g] ? t(GROUPS[g]) : g[0].toUpperCase() + g.slice(1));
/** Where a pin is, in a word. Its power rails are apart, each at its side. */
const connector = (pin) => (pin.group === "power" ? pin.name : pin.group ?? t("Cable"));
const row = (name, value) => el("div", {}, el("dt", {}, name), el("dd", {}, value));

function figure(name, f, a) {
  // Whoever buys a servo reads kg·cm, and how long it takes to turn 60°: 1 N·m is 10.2 kg·cm.
  const [v, unit] = f.unit === "N m" ? [num(f.value * 10.197, 1, 0), "kg·cm"]
    : /^kode:(smart-)?servo$/.test(a.part) && f.unit === "rpm" ? [num(10 / f.value, 2, 0), t("s per 60°")] : [num(f.value, 2, 0), f.unit];
  return row(t(FIGURES[name]), `${f.origin === "estimate" ? "≈ " : ""}${v} ${unit}`);
}

/** The figures, those from one place together under its name: which are known, and which are guessed. */
function figures(a) {
  const by = new Map();
  for (const n of Object.keys(FIGURES)) {
    const f = a.figures[n];
    if (!f) continue;
    const from = t(f.source ?? "");
    by.set(from, [...(by.get(from) ?? []), [n, f]]);
  }
  return [...by].map(([from, all]) => el(all[0][1].origin === "estimate" ? "dl.guess" : "dl", {}, el("small", {}, from), ...all.map(([n, f]) => figure(n, f, a))));
}
