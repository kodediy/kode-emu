// The project's printed parts on a printer's bed, over its table while it is
// open: as the printer will leave them, line by line. One that is dragged down
// is seen inside. What they are for is all that is asked, and from here they go
// to the printer. kode-emu makes the lines (crates/kode-emu/src/print.rs).

import * as THREE from "three";
import { el } from "./make.js";
import { Stage } from "./stage.js";
import { called, num, said, t } from "./words.js";

const $ = (id) => document.getElementById(id);
const V = (...a) => new THREE.Vector3(...a);
const still = matchMedia("(prefers-reduced-motion: reduce)");
/** What they can be for, as kode-slicer has it. */
const USES = [["try", "Check the fit", "The fastest"], ["use", "Use them", "The usual"], ["strong", "Make them strong", "For knocks and weight"]];
/** Each kind of line, in kode-slicer's order, and the mark of one that is only seen from inside. */
const WALL = "#FFAC00", FILL = "#FFD27A", HOLD = "#E9E1D3";
const KINDS = [HOLD, HOLD, HOLD, "#F59A00", WALL, WALL, WALL, FILL, "#FFB51F", FILL], COVERED = 0x80;
/** How thick the bed is drawn, and how far down one sees into a piece, in layers. */
const BED = 3, DEEP = 24;
/** What the panel takes at the right, in pixels. */
const PANEL = 348;
const CONNECT = "https://wiki.bambulab.com/en/software/bambu-connect";

export class Print {
  /** @under is the project's table; @button is its place in the bar, there only with something to print; @now knows the parts; @leave goes back to the table. */
  constructor(under, button, now, leave) {
    Object.assign(this, { under, button, now, leave, version: null, what: "use", out: new Set(), pieces: [], over: null, held: null });
    this.box = $("print");
    this.host = el("div.table");
    this.tag = el("div.tag", { hidden: true });
    this.tip = el("p.tip", { hidden: true }, t("Drag a part down to see inside it"));
    this.say = el("p.wait", { role: "status", hidden: true });
    this.panel = el("aside.panel");
    this.box.append(this.host, this.tag, this.tip, this.say, this.panel);
    button.hidden = true;
    // The table's keys are the Kode Dot's buttons: not while it is covered.
    addEventListener("keydown", (e) => {
      if (!this.open || !($("ais")?.hidden ?? true) || !$("notice").hidden) return;
      if (e.key === "Escape") { e.stopImmediatePropagation(); if (this.sent) this.back(); else this.leave(); }
      else if (!this.box.contains(e.target)) e.stopImmediatePropagation();
    }, { capture: true });
  }

  get open() { return !this.box.hidden; }

  /** For ui/look.js: what is on the bed, and what it says. */
  figures() {
    return this.open ? { for: this.what, printer: this.printer?.id ?? null, there: !!this.head, says: this.say.hidden ? null : this.say.textContent, sent: this.sent ?? null,
      pieces: Object.fromEntries(this.pieces.map((p) => [p.id, { layers: p.layers, lines: p.many, seen: +p.cut.toFixed(3) }])) } : null;
  }

  /** What /api/stats says of them: another @version when their files change, null with none. */
  hear(version) {
    if (version === this.version) return;
    this.version = version;
    this.button.hidden = !version;
    if (!this.open) return;
    if (version) this.read(); else this.leave();
  }

  show(on) {
    if (on === this.open) return;
    this.box.hidden = !on;
    if (on) return this.read();
    this.turn++;
    this.clear();
    this.sent = this.head = null;
    this.stage?.sleep(true);
    // kode-emu lets go of them too.
    this.ask({ done: true }).catch(() => {});
  }

  ask(what, to = "") {
    return fetch(`../api/print${to}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(what) }).then(async (r) => {
      if (r.ok) return r;
      const j = await r.json().catch(() => null);
      throw new Error(j?.said ? said(j.said) : j?.error ?? r.status);
    });
  }
  /** What is asked for: these, for this, in this printer. */
  get job() { return { printer: this.printer.id, for: this.what, pieces: this.is.pieces.filter((id) => !this.out.has(id)) }; }

  name(id) { return called(this.now.opened?.parts?.find((p) => p.id === id)) || id.replaceAll("-", " ").replace(/^./, (c) => c.toUpperCase()); }

  async read() {
    if (!this.stage) this.lay(); else this.stage.sleep(false);
    try {
      const r = await fetch("../api/print"), is = await r.json();
      if (!r.ok) throw new Error(is.error);
      this.is = is;
    } catch (e) { this.wait(t("The parts can't be read: {x}", e.message)); return; }
    this.version = this.is.version;
    this.chosen = !!this.is.printer;
    this.printer = this.is.printers.find((p) => p.id === (this.is.printer ?? this.is.usual));
    await this.make();
  }

  /** The lines of what is on the bed, as it is now asked for. */
  async make() {
    const turn = (this.turn = (this.turn ?? 0) + 1), here = () => this.turn === turn && this.open;
    this.bed();
    this.head = null;
    this.draw();
    if (!this.job.pieces.length) { this.clear(); return this.wait(t("There is nothing on the bed")); }
    const slow = setTimeout(() => here() && this.wait(t("Working out each line…")), this.pieces.length ? 250 : 0);
    let all;
    try { all = await (await this.ask(this.job, "/seen")).arrayBuffer(); } catch (e) {
      if (here()) { this.clear(); this.wait(e.message); }
      return;
    } finally { clearTimeout(slow); }
    if (!here()) return;
    this.wait(null);
    const long = new DataView(all).getUint32(0, true), head = JSON.parse(new TextDecoder().decode(new Uint8Array(all, 4, long)));
    const cuts = new Map(this.pieces.map((p) => [p.id, p.cut])), first = !this.shown;
    this.clear();
    let at = 4 + long;
    for (const p of head.pieces) {
      this.pieces.push(this.piece(p, head, new DataView(all, at, p.bytes)));
      at += p.bytes;
    }
    for (const p of this.pieces) { this.stage.scene.add(p.group); p.group.updateMatrixWorld(true); this.cut(p, cuts.get(p.id) ?? 1); }
    this.head = head;
    this.draw();
    this.host.classList.add("laid");
    if (!this.stage.byHand) this.look(first);
    // One opens by itself the first time: it says what can be done.
    if (first) {
      this.shown = true;
      this.tip.hidden = false;
      const most = this.pieces.reduce((a, b) => (b.grams > a.grams ? b : a));
      this.opening = { p: most, to: 0.5 };
      this.over = most;
    }
  }

  wait(text) { this.say.textContent = text ?? ""; this.say.hidden = !text; }

  clear() {
    for (const p of this.pieces.splice(0)) {
      p.group.removeFromParent();
      p.skin.dispose(); p.fill.dispose();
      p.touch.geometry.dispose();
    }
    this.over = this.held = this.opening = null;
  }

  // ---- The bed and the pieces ----

  lay() {
    const stage = this.stage = new Stage(this.host, this.under);
    stage.aside = stage.toAside = innerWidth > 900 ? PANEL : 0;
    stage.fit();
    addEventListener("resize", () => { stage.toAside = innerWidth > 900 ? PANEL : 0; });
    stage.controls.minDistance = 40;
    stage.moving.push((dt) => {
      const o = this.opening;
      if (!o) return;
      const next = still.matches ? o.to : o.p.cut + (o.to - o.p.cut) * (1 - Math.exp(-dt * 3.5));
      this.cut(o.p, Math.abs(next - o.to) < 0.004 ? o.to : next);
      if (o.p.cut === o.to) this.opening = null;
    });
    stage.before.push(() => this.follow());
    this.touches();
    this.onlaid?.(stage);
  }

  /** The printer's, on a mat where it fits. */
  bed() {
    if (this.laid === this.printer.id) return;
    this.laid = this.printer.id;
    const { stage } = this, [w, d] = this.printer.bed, had = this.plate;
    if (had) { had.removeFromParent(); had.traverse((o) => { o.geometry?.dispose(); o.material?.dispose(); }); }
    const s = new THREE.Shape(), a = w / 2, b = d / 2, r = 6;
    s.moveTo(-a + r, -b).lineTo(a - r, -b).quadraticCurveTo(a, -b, a, -b + r).lineTo(a, b - r).quadraticCurveTo(a, b, a - r, b).lineTo(-a + r, b).quadraticCurveTo(-a, b, -a, b - r).lineTo(-a, -b + r).quadraticCurveTo(-a, -b, -a + r, -b);
    const slab = new THREE.Mesh(new THREE.ExtrudeGeometry(s, { depth: BED, bevelEnabled: false, curveSegments: 12 }), new THREE.MeshStandardMaterial({ color: "#35322F", roughness: 0.85 }));
    slab.rotation.x = -Math.PI / 2;
    slab.castShadow = slab.receiveShadow = true;
    const plate = this.plate = new THREE.Group().add(slab);
    for (const [step, opacity] of [[10, 0.1], [50, 0.24]]) {
      const p = [], in_ = 2;
      for (let x = Math.ceil(-a / step) * step; x <= a; x += step) if (Math.abs(x) < a - in_) p.push(x, 0, -b + in_, x, 0, b - in_);
      for (let z = Math.ceil(-b / step) * step; z <= b; z += step) if (Math.abs(z) < b - in_) p.push(-a + in_, 0, z, a - in_, 0, z);
      const lines = new THREE.LineSegments(new THREE.BufferGeometry().setAttribute("position", new THREE.Float32BufferAttribute(p, 3)), new THREE.LineBasicMaterial({ color: "#DED7CD", transparent: true, opacity }));
      lines.position.y = BED + 0.05;
      plate.add(lines);
    }
    stage.scene.add(plate);
    stage.lay(new THREE.Box3(V(-a, 0, -b), V(a, 1, b)));
    stage.byHand = false;
  }

  look(now) {
    const box = new THREE.Box3();
    for (const p of this.pieces) box.union(new THREE.Box3().setFromObject(p.touch));
    // Some of the bed round them: that is where they are.
    this.stage.look(box.expandByVector(V(6, 0, 6)), V(-0.25, 0.72, 0.9), now);
  }

  /** @p of @head as lines: those that are seen from outside, and under them, near where it is cut, those that are not. */
  piece(p, head, v) {
    const [w, d, h] = p.size, [bw, bd] = this.printer.bed, colours = KINDS.map((c) => new THREE.Color(c));
    const sets = [[], []];   // where each of their lines is in @v, and its layer
    const ends = [[], []];
    for (let l = 0, at = 0; l < p.layers; l++) {
      const many = v.getUint32(at, true);
      at += 4;
      for (let i = 0; i < many; i++, at += 10) sets[v.getUint8(at + 9) & COVERED ? 1 : 0].push(at, l);
      sets.forEach((s, k) => ends[k].push(s.length / 2));
    }
    const meshes = sets.map((s) => {
      const n = s.length / 2, where = new Float32Array(n * 16), paint = new Float32Array(n * 3);
      for (let k = 0; k < n; k++) {
        const at = s[k * 2], l = s[k * 2 + 1], [x0, y0, x1, y1] = [0, 2, 4, 6].map((o) => v.getInt16(at + o, true) / 100);
        const dx = x1 - x0, dy = y1 - y0, long = Math.hypot(dx, dy) || 1e-3, c = dx / long, q = dy / long, wide = v.getUint8(at + 8) / 100, o = k * 16;
        // Its x goes along it, y up and z across; the bed's y goes away from us.
        where[o] = c * long; where[o + 2] = -q * long; where[o + 5] = head.height; where[o + 8] = q * wide; where[o + 10] = c * wide;
        where[o + 12] = x0; where[o + 13] = (l + 0.5) * head.height; where[o + 14] = -y0; where[o + 15] = 1;
        // A hair darker every other one, or they cannot be told apart.
        const t = colours[v.getUint8(at + 9) & ~COVERED], j = l % 2 ? 0.96 : 1;
        paint[k * 3] = t.r * j; paint[k * 3 + 1] = t.g * j; paint[k * 3 + 2] = t.b * j;
      }
      return [where, paint, n];
    });
    const mesh = ([where, paint, n], most = n) => {
      const m = new THREE.InstancedMesh(bar(), plastic(), 0);
      m.instanceMatrix = new THREE.InstancedBufferAttribute(most === n ? where : new Float32Array(most * 16), 16);
      m.instanceColor = new THREE.InstancedBufferAttribute(most === n ? paint : new Float32Array(most * 3), 3);
      m.frustumCulled = false;
      m.receiveShadow = true;
      return m;
    };
    // Of the inside, only as much as is ever seen at once goes to the graphics card.
    const inside = ends[1], room = Math.max(1, ...inside.map((e, i) => e - (inside[i - DEEP] ?? 0)));
    const skin = mesh(meshes[0]), fill = mesh(meshes[1], room === meshes[1][2] ? room + 1 : room);
    skin.castShadow = true;
    const touch = new THREE.Mesh(new THREE.BoxGeometry(w, h, d).translate(w / 2, h / 2, -d / 2), new THREE.MeshBasicMaterial({ visible: false }));
    const group = new THREE.Group().add(skin, fill, touch);
    group.position.set(p.at[0] - bw / 2, BED + 0.02, bd / 2 - p.at[1]);
    return { ...p, group, skin, fill, touch, ends, inside: meshes[1], many: meshes[0][2] + meshes[1][2], cut: 1 };
  }

  /** @p up to @part of its height, from 0 to 1. */
  cut(p, part) {
    p.cut = Math.min(1, Math.max(1 / p.layers, part));
    const l = Math.round(p.cut * p.layers), [skin, inside] = p.ends, from = inside[l - DEEP - 1] ?? 0, to = inside[l - 1];
    p.skin.count = skin[l - 1];
    if (p.from === from && p.to === to) return;
    Object.assign(p, { from, to });
    const [where, paint] = p.inside;
    p.fill.instanceMatrix.array.set(where.subarray(from * 16, to * 16));
    p.fill.instanceColor.array.set(paint.subarray(from * 3, to * 3));
    p.fill.instanceMatrix.needsUpdate = p.fill.instanceColor.needsUpdate = true;
    p.fill.count = to - from;
  }

  // ---- Touching them ----

  touches() {
    const { host, stage } = this;
    const under = (e) => {
      const hit = stage.ray(e).intersectObjects(this.pieces.map((p) => p.touch))[0];
      return hit ? this.pieces.find((p) => p.touch === hit.object) : null;
    };
    host.addEventListener("pointerdown", (e) => {
      const p = e.button === 0 && e.isPrimary ? under(e) : null;
      if (!p) return;
      // Not the camera's.
      e.stopPropagation();
      host.setPointerCapture(e.pointerId);
      const [low, high] = [0, p.size[2]].map((y) => stage.onPage(this.middle(p, y)).y);
      this.opening = null;
      this.held = { p, y: e.clientY, cut: p.cut, tall: Math.max(110, low - high) };
      this.over = p;
      this.tip.hidden = true;
      host.dataset.cursor = "taken";
    }, { capture: true });
    host.addEventListener("pointermove", (e) => {
      const { held } = this;
      if (held) return this.cut(held.p, held.cut - (e.clientY - held.y) / held.tall);
      if (e.buttons || this.opening) return;
      this.over = under(e);
      host.dataset.cursor = this.over ? "take" : "";
      this.follow();
    });
    const drop = () => { if (this.held) host.dataset.cursor = "take"; this.held = null; };
    host.addEventListener("pointerup", drop);
    host.addEventListener("pointercancel", drop);
    host.addEventListener("dblclick", (e) => { const p = under(e); if (p) this.opening = { p, to: 1 }; });
  }

  middle(p, y) { return V(p.size[0] / 2, y, -p.size[1] / 2).add(p.group.position); }

  /** The name over the one that is pointed at. */
  follow() {
    const p = this.over;
    this.tag.hidden = !p;
    if (!p) return;
    const high = p.size[2] * p.cut, { x, y } = this.stage.onPage(this.middle(p, high));
    this.tag.textContent = `${this.name(p.id)} · ${p.cut < 1 ? `${num(high, 1)} / ${num(p.size[2], 1)} mm` : grams(p.grams)}`;
    this.tag.style.transform = `translate(${x}px, ${y}px) translate(-50%, calc(-100% - 14px))`;
  }

  // ---- The panel ----

  draw() {
    const { is, head, panel } = this;
    if (this.sent) return panel.replaceChildren(...this.after());
    const focus = panel.contains(document.activeElement) ? document.activeElement.dataset.is : null;
    const one = is.pieces.length === 1;
    const does = (id, on, act, ...inside) => el("button", { "aria-pressed": String(on), "data-is": id, onclick: act }, ...inside);
    const uses = el("div.uses", {}, ...USES.map(([id, name, more]) => does(id, id === this.what, () => { if (id !== this.what) { this.what = id; this.make(); } }, el("b", {}, t(name)), el("small", {}, t(more)))));
    const pieces = el("div.pieces", { role: "group", "aria-label": t("Parts on the bed") }, ...is.pieces.map((id) => {
      const b = does(`piece ${id}`, !this.out.has(id), () => { this.out[this.out.has(id) ? "delete" : "add"](id); this.stage.byHand = false; this.make(); }, this.name(id));
      // What the pointer does by dragging, the arrows do here.
      b.onkeydown = (e) => {
        const by = { ArrowDown: -1, ArrowUp: 1 }[e.key], p = this.pieces.find((p) => p.id === id);
        if (!by || !p) return;
        e.preventDefault();
        this.opening = null; this.over = p;
        this.cut(p, p.cut + by / p.layers);
      };
      return b;
    }));
    const which = el("select", { "aria-label": t("Printer"), "data-is": "printer" }, ...(this.chosen ? [] : [el("option", { value: "", selected: true }, t("Choose your printer"))]),
      ...is.printers.map((p) => el("option", { value: p.id, selected: this.chosen && p.id === this.printer.id }, p.name)));
    which.onchange = () => {
      this.printer = is.printers.find((p) => p.id === which.value);
      this.chosen = true;
      this.ask({ choose: this.printer.id }).catch((e) => console.warn(e.message));
      this.make();
    };
    const sum = el("div.sums", {}, el("div.sum", {}, el("div", {}, el("b.num", {}, head ? grams(head.grams) : "…"), el("small", {}, t("of PLA"))), el("div", {}, el("b.num", {}, head ? time(head.seconds) : "…"), el("small", {}, t("more or less")))),
      head?.waste > 1 ? el("p.note", {}, t("The white is support, {x} that you pull off afterwards.", grams(head.waste))) : "");
    const go = el("button.go", { "data-is": "go", disabled: !head || !this.chosen || this.sending, onclick: () => this.send() }, this.sending ? this.printer.connect ? t("Opening Bambu Connect…") : t("Saving…") : this.printer.connect || !this.chosen ? t("Print") : t("Save the file"));
    panel.replaceChildren(...[el("h2", {}, one ? t("What is it for?") : t("What are they for?")), uses, one ? null : el("h3", {}, t("Parts on the bed")), one ? null : pieces,
      el("h3", {}, t("Printer")), which, sum, this.wrong ? el("p.wrong", { role: "alert" }, this.wrong) : null, go,
      el("p.note", {}, t("Being tested: nothing has been printed with this yet. Stay by the printer."))].filter(Boolean));
    if (focus) panel.querySelector(`[data-is="${CSS.escape(focus)}"]`)?.focus({ focusVisible: false });
  }

  async send(file = false) {
    this.sending = true; this.wrong = null;
    this.draw();
    try { this.sent = await (await this.ask({ ...this.job, file })).json(); } catch (e) { this.wrong = e.message; }
    this.sending = false;
    if (this.open) this.draw();
  }
  back() { this.sent = null; this.draw(); }

  /** What is left to do, once it has left here. */
  after() {
    const { to, name } = this.sent, back = el("button.soft", { onclick: () => this.back() }, t("Back"));
    const steps = (...all) => el("ol", {}, ...all.map((s) => el("li", {}, s)));
    if (to === "connect") return [el("h2", {}, t("Finish it in Bambu Connect")), el("p", {}, t("A window to bring the file in should have appeared there:")),
      steps(t("Press “Import Gcode 3MF”."), t("Choose your printer and the plastic."), t("Check that the bed is empty and press “Print”.")),
      el("p.note", {}, t("Hasn't it appeared? Leave Bambu Connect open and set up, and send the file again.")),
      el("button.go", { disabled: this.sending, onclick: () => this.send() }, this.sending ? t("Opening Bambu Connect…") : t("Send it again")), back];
    if (to === "file") return [el("h2", {}, t("The file is saved")), el("p.path", {}, name), el("p", {}, this.printer.connect ? t("It's in your downloads. Open it in Bambu Connect when you have it.") : t("It's in your downloads. Upload it on your printer's page and start it there.")), back];
    return [el("h2", {}, t("You need Bambu Connect")), el("p", {}, t("It's Bambu Lab's free program to print from others. Install it, open it once to set it up, and come back.")),
      el("a.go", { href: CONNECT, target: "_blank", rel: "noopener" }, t("Get Bambu Connect")), el("button.soft", { disabled: this.sending, onclick: () => this.send() }, this.sending ? t("Opening Bambu Connect…") : t("I have it now")), el("button.soft", { onclick: () => this.send(true) }, t("Save the file")), back];
  }
}

const grams = (g) => `${num(g, g < 9.95 ? 1 : 0)} g`;
function time(s) {
  const m = Math.max(1, Math.round(s / 60));
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}`;
}

let shape = null, paint = null;
/** A line of plastic, one long, wide and high: flat, with its edges taken off. */
function bar() {
  if (shape) return shape;
  const ring = [[-0.5, 0], [-0.32, 0.5], [0.32, 0.5], [0.5, 0], [0.32, -0.5], [-0.32, -0.5]], at = [], out = [];
  ring.forEach((a, i) => {
    const b = ring[(i + 1) % 6], n = V(0, -(b[0] - a[0]), b[1] - a[1]).normalize();
    if (n.y * (a[1] + b[1]) + n.z * (a[0] + b[0]) < 0) n.negate();
    // Round the way that leaves its outside in front.
    for (const [x, q] of [[0, a], [0, b], [1, b], [0, a], [1, b], [1, a]]) { at.push(x, q[1], q[0]); out.push(0, n.y, n.z); }
  });
  shape = new THREE.BufferGeometry().setAttribute("position", new THREE.Float32BufferAttribute(at, 3)).setAttribute("normal", new THREE.Float32BufferAttribute(out, 3));
  return shape;
}
// Cut, a line shows what it has inside: its other side.
const plastic = () => (paint ??= new THREE.MeshStandardMaterial({ roughness: 0.5, side: THREE.DoubleSide }));
