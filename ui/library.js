// The library: Kode's parts on a table of their own, each as big as it is, over
// the project's while it is open. One that is pressed is taken in the hand: it
// comes up off the mat, turns with the pointer, and says what it is. What is
// said of a part comes from kode-emu (GET /api/library); only how each lies on
// the mat and is held is written here.

import * as THREE from "three";
import { glaze, loader, UNLIT } from "./dot.js";
import { finish } from "./finish.js";
import { el, slider, toggle } from "./make.js";
import { Smoke } from "./smoke.js";
import { Stage } from "./stage.js";
import { mine, num, t } from "./words.js";
import { SERVO_OUTSIDE } from "./world.js";

const V = (...a) => new THREE.Vector3(...a);
/** Where each lies: the back row is Kode's hardware, the front one what moves. Middle x, middle z, in mm. */
const LAID = {
  "kode:dot": [-172, -52], "kode:maker": [-99, -52], "kode:robotics": [-27, -52], "kode:camera": [40, -52],
  "kode:mesh": [107, -77], "kode:fck": [174, -77],   // their case in line with the row, their aerials beyond it
  "kode:servo": [-30, 72], "kode:tt-motor": [36, 66], "kode:tt-wheel": [118, 72],
};
/** How each lies, when not as its file has it: its label up. */
const Q = Math.PI / 2, LIES = { "kode:servo": [0, -Q, Q], "kode:tt-motor": [0, 0, -Q] };
/** How each is held out to be seen, when not as a board is. */
const HELD = { "kode:servo": [0.25, -0.75], "kode:tt-motor": [0.85, 0.45, true], "kode:mesh": [0.85, -0.5, true], "kode:fck": [0.85, -0.5, true], "kode:tt-wheel": [1.0, 0.45] };
/** The table from above, and the mat's middle on it. */
const HOME = V(0, 1, 0.62), ALL = new THREE.Box3(V(-215, 0, -112), V(215, 20, 122));
/** The room the card takes at the side. */
const CARD = 372;

const small = () => innerWidth <= 760;
const still = matchMedia("(prefers-reduced-motion: reduce)");

export class Library {
  /** @parts as kode-emu gives them; @under is the project's table; @leave is called to go back to the project's table. */
  constructor(parts, under, leave) {
    // Those with a model that is the part's own, and not a stand-in for one still to be chosen.
    this.parts = parts.filter((p) => p.model && !p.provisional);
    this.box = document.getElementById("library");
    this.under = under;
    this.leave = leave;
    this.pieces = [];
    this.held = this.over = null;
    // Before the table's own keys, which are the Kode Dot's buttons.
    addEventListener("keydown", (e) => this.key(e), { capture: true });
  }

  get open() { return !this.box.hidden; }

  show(on) {
    if (on === this.open) return;
    this.box.hidden = !on;
    if (!on) { this.drop(); this.stage.sleep(true); return; }
    if (!this.stage) this.lay(); else this.stage.sleep(false);
    this.home(true);
  }

  /** The table, the first time it is opened. */
  async lay() {
    const host = el("div.table"), say = el("p", {}, t("Getting the parts out…"));
    this.tags = el("div.tags"); this.spots = el("div.spots"); this.sheet = el("aside.sheet", { hidden: true });
    this.box.append(host, el("header", {}, el("h1", {}, t("Library")), say), this.tags, this.spots, this.sheet);
    const stage = this.stage = new Stage(host, this.under);
    this.onlaid?.(stage);
    this.smoke = new Smoke(stage);
    stage.lay(new THREE.Box3(V(-210, 0, -135), V(210, 40, 135)));
    // Its words are over the mat once it is seen from nearer.
    stage.controls.addEventListener("start", () => this.box.classList.add("moved"));
    stage.moving.push((dt) => this.move(dt));
    stage.before.push(() => this.label());
    this.hands(host);
    try {
      this.pieces = await Promise.all(this.parts.map((p) => this.piece(p)));
      for (const p of this.pieces) { stage.scene.add(p.group); this.tags.append(p.tag); }
      await stage.warm();
      say.textContent = t("The parts, as big as they are. Press one to pick it up.");
    } catch (e) { console.error(e); say.textContent = t("The parts could not be got out: {x}", e.message); }
    host.classList.add("laid");
  }

  async piece(about) {
    const { scene: model } = await loader.loadAsync(`../models/${about.model}`), inner = new THREE.Group(), group = new THREE.Group();
    model.scale.setScalar(1000);
    inner.add(model); group.add(inner);
    const box = new THREE.Box3().setFromObject(model), middle = box.getCenter(V()), size = box.getSize(V());
    model.position.sub(middle);   // it turns about its middle
    const lies = new THREE.Quaternion().setFromEuler(new THREE.Euler(...(LIES[about.part] ?? [0, 0, 0]), "YXZ"));
    const as = new THREE.Box3().setFromCenterAndSize(V(), size).applyMatrix4(new THREE.Matrix4().makeRotationFromQuaternion(lies)).getSize(V());
    inner.quaternion.copy(lies);
    const [x, z] = LAID[about.part];
    const p = { about, lies, as, model, inner, group, size, middle, to: lies.clone(), rest: V(x, as.y / 2 + 0.3, z) };
    group.position.copy(p.rest);
    const servo = about.part === "kode:servo";
    model.traverse((o) => { if (o.isMesh) { o.castShadow = o.receiveShadow = !servo || SERVO_OUTSIDE.test(o.name); o.userData.piece = p; } });
    if (servo) this.smoke.add(model); else await finish(model, about.model.replace(".glb", ""));
    if (about.part === "kode:dot") this.off(model);
    p.tag = el("button", { onclick: () => this.take(p) }, mine(about.name));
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

  home(now) { this.box.classList.remove("moved"); this.stage.look(ALL, HOME, now); }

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
    Object.assign(this.stage.controls, { enableRotate: true, enablePan: true, zoomToCursor: true });
    this.home(false);
  }

  hover(p) {
    if (this.over === p) return;
    this.over?.tag.classList.remove("on");
    p?.tag.classList.add("on");
    this.over = p;
    this.stage.host.dataset.cursor = p ? "press" : this.held ? "take" : "";
  }

  hands(host) {
    const hit = (e) => this.stage.ray(e).intersectObjects(this.pieces.map((p) => p.group), true)[0]?.object.userData.piece ?? null;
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
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key], n = this.pieces.length;
    if (this.held && step && e.target.type !== "range") this.take(this.pieces[(this.pieces.indexOf(this.held) + step + n) % n]);
  }

  move(dt) {
    const by = (rate) => (still.matches ? 1 : 1 - Math.exp(-dt * rate));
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
    for (const p of this.pieces) {
      const at = this.stage.onPage(V(p.rest.x, 0, p.rest.z + p.as.z / 2 + 5));
      p.tag.style.transform = `translate(${at.x}px, ${at.y}px) translate(-50%, 0)`;
    }
  }

  // ---- What is said of it ----

  card(p) {
    const a = p.about, size = p.size.toArray().sort((x, y) => y - x).map((v) => num(v)).join(" × ");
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
    if (a.part === "kode:tt-motor") { p.turns = p.model.getObjectByName("SHAFT"); play = toggle(t("Make it turn"), false, (on) => { p.spin = on; }); }
    this.sheet.replaceChildren(...[
      el("header", {}, el("h2", {}, mine(a.name)), el("button.shut", { onclick: () => this.drop(), "aria-label": t("Put it back") }, "✕")),
      el("p", {}, mine(a.summary)),
      a.shown_only && el("div.aside", {}, t("So far it can only be seen: Kode Emu does not make it work in a project yet.")),
      play, el("dl", {}, row(t("Size"), `${size} mm`)), ...figures(a), a.note && el("div.aside", {}, mine(a.note)),
      ...(a.pins.length ? [el("h3", {}, t("Pins")), el("div.pins", {}, ...[...groups].flatMap(([g, all]) => [g && el("b", {}, title(g)), ...all.map(pin)].filter(Boolean)))] : []),
      el("h3", {}, t("Its name in a project")), el("div.code", {}, el("span", {}, a.part), copy)].filter(Boolean));
    this.sheet.hidden = false;
    this.sheet.scrollTop = 0;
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

const FIGURES = { weight: "Weight", torque: "Top strength", speed: "Speed", voltage: "Voltage", current: "Current", stall_current: "Current if it is stuck", motor_current: "Current for each motor" };
const GROUPS = { power: "Power", signals: "Signals", sensors: "Sensors" };
const title = (g) => (GROUPS[g] ? t(GROUPS[g]) : g[0].toUpperCase() + g.slice(1));
/** Where a pin is, in a word. Its power rails are apart, each at its side. */
const connector = (pin) => (pin.group === "power" ? pin.name : pin.group ?? t("Cable"));
const row = (name, value) => el("div", {}, el("dt", {}, name), el("dd", {}, value));

function figure(name, f, a) {
  // Whoever buys a servo reads kg·cm, and how long it takes to turn 60°: 1 N·m is 10.2 kg·cm.
  const [v, unit] = f.unit === "N m" ? [num(f.value * 10.197, 1, 0), "kg·cm"]
    : a.part === "kode:servo" && f.unit === "rpm" ? [num(10 / f.value, 2, 0), t("s for 60°")] : [num(f.value, 2, 0), f.unit];
  return row(t(FIGURES[name]), `${f.origin === "estimate" ? "≈ " : ""}${v} ${unit}`);
}

/** The figures, those from one place together under its name: which are known, and which are guessed. */
function figures(a) {
  const by = new Map();
  for (const n of Object.keys(FIGURES)) {
    const f = a.figures[n];
    if (!f) continue;
    const from = mine(f.source);
    by.set(from, [...(by.get(from) ?? []), [n, f]]);
  }
  return [...by].map(([from, all]) => el(all[0][1].origin === "estimate" ? "dl.guess" : "dl", {}, el("small", {}, from), ...all.map(([n, f]) => figure(n, f, a))));
}
