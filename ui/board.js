// The project's circuit board, over its table while it is open: its schematic,
// its copper and how it is once made. It is only seen: an AI makes it (`pcb`),
// and a person changes it in KiCad. What there is of it comes from kode-emu
// (crates/kode-emu/src/board.rs), and comes again when its files change.

import * as THREE from "three";
import { loader } from "./dot.js";
import { el } from "./make.js";
import { arc, around, Pane, svg } from "./pane.js";
import { Stage } from "./stage.js";
import { t } from "./words.js";

const $ = (id) => document.getElementById(id);
const MAC = /Mac/.test(navigator.platform);
const ICON = {
  schematic: '<path d="M2 12h4l1.5-4 3 8 3-8 3 8L18 12h4"/>',
  copper: '<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M6 8.500V13l5 5h4.500M12 4h4l4 4v5"/>',
  solid: '<path d="M12 3 4 7.500v9L12 21l8-4.500v-9zM4 7.500l8 4.500 8-4.500M12 12v9"/>',
  every: '<path d="m12 4 9 4.500-9 4.500-9-4.500z"/><path d="m3 12 9 4.500 9-4.500M3 15.500l9 4.500 9-4.500"/>',
  front: '<path d="m12 4 9 4.500-9 4.500-9-4.500z" fill="currentColor"/><path d="m3 15.500 9 4.500 9-4.500" opacity=".45"/>',
  back: '<path d="m3 8.500 9-4.500 9 4.500" opacity=".45"/><path d="m12 11 9 4.500-9 4.500-9-4.500z" fill="currentColor"/>',
  flip: '<path d="M3 12h18" stroke-dasharray="2.500 3"/><path d="M8 8.500V4.500h8v4M8 15.500v4h8v-4"/>',
  bare: '<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><path d="M8 9.500h3v5H8zM15 9.500v5" stroke-dasharray="2 2"/>',
};
const icon = (name) => { const i = el("i"); i.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICON[name]}</svg>`; return i.firstChild; };
/** KiCad's own colours for the copper, from the front to the back. */
const FRONT = "#C83434", BACK = "#4D7FC4", INSIDE = ["#7FC87F", "#CE7D2C", "#4FCBCB", "#DB628B", "#A7A5C6", "#28CCD9"], THROUGH = "#D9B04A";
/** A tracks' net without the sheet it is on. */
const plain = (net) => net.replace(/^\//, "");
const V = (...a) => new THREE.Vector3(...a);
const still = matchMedia("(prefers-reduced-motion: reduce)");

/** What a board is painted, by its name in KiCad: over copper, and where there is none. As it comes off a
 *  factory: KiCad's own shows the copper's yellow through it, and green comes out khaki. */
const PAINT = {
  green: ["#15643A", "#0C4226"], black: ["#1E1E1E", "#111111"], white: ["#F2F2EF", "#E2E2DC"], red: ["#A81F24", "#7D151A"],
  blue: ["#1B4BA3", "#123473"], yellow: ["#D3A81E", "#AE8713"], purple: ["#4E2478", "#371857"],
};
/** Bare copper with its gold, and how much brighter a part's gold is than in its model: Kode's room is dimmer than KiCad's. */
const GOLD = "#FAD488", GOLDEN = 1.5;
const bytes = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
const shine = ([r, g, b]) => 0.3 * r + 0.59 * g + 0.11 * b;

/** Paints @m, a side of the board, with @mask: its surface says where there is any (red), and where bare metal (blue). */
export function paint(m, mask) {
  const own = /^#[0-9a-f]{6}/i.exec(mask)?.[0];
  const [over, off] = (own ? [own, `#${bytes(own).map((v) => Math.round(v * 0.72).toString(16).padStart(2, "0")).join("")}`] : PAINT[mask.toLowerCase()] ?? PAINT.green).map(bytes), gold = bytes(GOLD);
  const { width, height } = m.map.image, at = (t) => {
    const c = new OffscreenCanvas(width, height).getContext("2d", { willReadFrequently: true });
    c.drawImage(t.image, 0, 0, width, height);
    return [c, c.getImageData(0, 0, width, height)];
  };
  const [c, is] = at(m.map), [, how] = at(m.metalnessMap), p = is.data, s = how.data;
  // How bright its paint is over copper and where there is none: the two that there is most of.
  const many = new Uint32Array(256);
  let all = 0;
  for (let i = 0; i < p.length; i += 4 * 7) if (s[i] > 250) { many[Math.round(shine([p[i], p[i + 1], p[i + 2]]))]++; all++; }
  const some = [...many.keys()].filter((v) => many[v] > all * 0.02), low = some[0] ?? 0, high = some.at(-1) ?? 255;
  for (let i = 0; i < p.length; i += 4) {
    const painted = s[i] / 255, metal = s[i + 2] / 255, yellow = p[i + 2] < 60;
    if (!painted && !(metal && yellow)) continue;
    const k = high - low > 3 ? Math.min(1, Math.max(0, (shine([p[i], p[i + 1], p[i + 2]]) - low) / (high - low))) : 1;
    for (let j = 0; j < 3; j++) {
      if (painted) p[i + j] += (off[j] + (over[j] - off[j]) * k - p[i + j]) * painted;
      else p[i + j] += (gold[j] - p[i + j]) * metal;
    }
  }
  c.putImageData(is, 0, 0);
  const was = m.map, map = new THREE.CanvasTexture(c.canvas);
  Object.assign(map, { colorSpace: was.colorSpace, flipY: was.flipY, wrapS: was.wrapS, wrapT: was.wrapT, minFilter: was.minFilter, magFilter: was.magFilter, channel: was.channel });
  was.dispose(); was.image.close?.();
  m.map = map;
}

export class Board {
  /** @under is the project's table; @button is its place in the bar, there only with a board; @opener tells the person things; @leave goes back to the table. */
  constructor(under, button, opener, leave) {
    Object.assign(this, { under, button, opener, leave, version: null, at: null, layer: "every", bare: false, turned: false, sheet: null });
    this.box = $("board");
    this.host = el("div.seen");
    this.card = el("aside.said", { hidden: true });
    this.pages = el("nav.pages", { "aria-label": t("Sheets"), hidden: true });
    this.side = el("nav.side");
    this.say = el("p.wait", { role: "status", hidden: true });
    this.box.append(this.host, this.pages, this.card, this.side, this.say);
    this.finds = el("button.finds", { hidden: true, onclick: () => this.list() });
    this.kicad = el("button.kicad", { hidden: true, onclick: () => this.edit() }, el("span", {}, t("Open in KiCad")));
    button.hidden = true;
    // The table's keys are the Kode Dot's buttons: not while it is covered.
    addEventListener("keydown", (e) => {
      if (!this.open || !($("ais")?.hidden ?? true) || !$("notice").hidden) return;
      if (e.key === "Escape") { e.stopImmediatePropagation(); if (this.card.hidden) this.leave(); else this.none(); }
      else if (!this.box.contains(e.target)) e.stopImmediatePropagation();
    }, { capture: true });
  }

  get open() { return !this.box.hidden; }

  /** @way to see it, "schematic", "copper" or "solid", now or once it is open. */
  see(way) {
    if (!["schematic", "copper", "solid"].includes(way) || way === this.at) return;
    if (this.open && this.can?.[way]) this.go(way); else this.at = way;
  }

  /** For ui/look.js: how it is seen, once it is there, and what it says if it is not. */
  figures() { return this.open ? { seen: this.at, there: !!(this.at === "solid" ? this.model : this.pane), says: this.say.hidden ? null : this.say.textContent } : null; }

  /** What /api/stats says of it: another @version when its files change, null with no board. */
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
    for (const b of [this.finds, this.kicad]) b.hidden = true;
    if (on) return this.read();
    this.clear();
    this.is = null;
    this.stage?.sleep(true);
  }

  ask(part) { return fetch(`../api/board/${part}?version=${this.is.version}`).then(async (r) => (r.ok ? r : Promise.reject(new Error((await r.json().catch(() => null))?.error ?? r.status)))); }

  /** All of it, as it is now. */
  async read() {
    const turn = (this.turn = (this.turn ?? 0) + 1), again = !!this.is;
    if (!again) this.wait(t("Reading the board…"));
    let is;
    try {
      const r = await fetch("../api/board");
      is = await r.json();
      if (!r.ok) throw new Error(is.error);
    } catch (e) {
      // Half written, it is read again with its next change.
      if (this.turn === turn && !again) this.wait(t("The board cannot be read: {x}", e.message));
      return;
    }
    if (this.turn !== turn || !this.open) return;
    // Read before the page heard of it, it is the same one.
    this.version = is.version;
    this.is = is;
    this.can = { schematic: is.sheets.length > 0, copper: !!is.copper, solid: !!is.copper };
    // As it is once made is how it is first seen; then, as it was left.
    if (!this.can[this.at]) this.at = ["solid", "schematic"].find((v) => this.can[v]);
    this.kicad.hidden = !MAC;
    $("corner").prepend(this.finds, this.kicad);
    await this.go(this.at, again);
    this.check(turn);
  }

  // ---- What its checks find ----

  async check(turn) {
    const [text, dot] = [el("span"), el("i.there")];
    const tell = (words, how) => { text.textContent = words; dot.className = `there ${how}`; this.finds.disabled = !this.found?.length; this.finds.hidden = false; };
    this.finds.replaceChildren(dot, text);
    this.found = null;
    tell(t("Checking…"), "busy");
    try {
      const { errors } = await (await this.ask("check")).json();
      if (this.turn !== turn || !this.open) return;
      this.found = errors;
      if (!errors.length) tell(t("No errors"), "on");
      else tell(errors.length === 1 ? t("1 error") : t("{x} errors", errors.length), "bad");
    } catch (e) { if (this.turn === turn) { this.finds.hidden = true; console.warn(e.message); } }
  }
  /** KiCad's own words, in English. */
  list() {
    const most = 12, more = this.found.length - most;
    const lines = this.found.slice(0, most).map((f) => el("p", {}, el("b", {}, f.what), el("br"), f.where.join(" · ")));
    if (more > 0) lines.push(t("And {x} more.", more));
    this.opener.notice(t("What its checks find"), lines, t("Got it"));
  }

  async edit() {
    const r = await fetch("../api/board/open", { method: "POST" }).catch(() => null);
    if (!r?.ok) this.opener.notice(t("It can't be opened in KiCad"), [t("KiCad has to be installed on this Mac. It is free, at kicad.org.")], t("Got it"));
  }

  // ---- The three ways to see it ----

  clear() {
    this.pane?.gone(); this.pane = null;
    this.none();
    if (this.model) { this.drop(this.model); this.model = null; }
    this.table?.remove();
    this.pages.hidden = true;
  }

  /** @kept, the board has changed and it is seen from where it was. */
  async go(what, kept = false) {
    const from = kept && this.pane?.byHand && this.at === what ? this.pane : null;
    const how = from && [from.x, from.y, from.k, from.home];
    this.at = what;
    this.box.dataset.at = what;
    this.wait(null);
    this.sides();
    if (what !== "solid" || !kept) this.clear();
    if (what !== "solid") this.stage?.sleep(true);
    const at = (this.going = {});
    try { await this[what](() => this.going === at && this.open && this.at === what); } catch (e) {
      if (this.going === at) { console.error(e); this.wait(t("The board cannot be read: {x}", e.message)); }
    }
    if (how && this.pane) { [this.pane.x, this.pane.y, this.pane.k] = how; this.pane.byHand = true; this.pane.draw(); }
  }

  wait(text) { this.say.textContent = text ?? ""; this.say.hidden = !text; }

  /** The column: the ways to see it, and then what there is to choose in this one. */
  sides() {
    const does = (name, inside, on, act) => el("button", { title: name, "aria-label": name, "aria-pressed": String(on), onclick: act }, inside);
    const ways = [["schematic", t("Schematic")], ["copper", t("PCB")], ["solid", t("3D")]].filter(([v]) => this.can[v])
      .map(([v, name]) => does(name, icon(v), v === this.at, () => v !== this.at && this.go(v)));
    let own = [];
    if (this.at === "copper") {
      const all = this.is.copper.layers, last = all.length - 1;
      const see = (layer) => () => { this.layer = layer; this.shown(); this.sides(); };
      own = [does(t("All layers"), icon("every"), this.layer === "every", see("every")),
        ...all.map((l, i) => does(i === 0 ? t("Top") : i === last ? t("Bottom") : l.name, i === 0 ? icon("front") : i === last ? icon("back") : el("b.num", {}, i + 1), this.layer === i, see(i)))];
    } else if (this.at === "solid") {
      own = [does(t("Turn it over"), icon("flip"), this.turned, () => { this.turned = !this.turned; this.sides(); }),
        does(t("Without its parts"), icon("bare"), this.bare, () => { this.bare = !this.bare; this.undress(); this.sides(); })];
    }
    this.side.replaceChildren(...ways, ...(own.length ? [el("hr"), ...own] : []));
  }

  /** What is said of what was pressed. */
  tell(title, ...lines) {
    this.card.replaceChildren(el("header", {}, el("h2", {}, title), el("button.shut", { onclick: () => this.none(), "aria-label": t("Close") }, "✕")), ...lines.filter(Boolean));
    this.card.hidden = false;
  }
  none() { this.card.hidden = true; for (const e of this.host.querySelectorAll(".on")) e.classList.remove("on"); this.pane?.root.classList.remove("lit"); }

  // ---- Its schematic ----

  async schematic(here) {
    const { sheets } = this.is;
    let i = sheets.findIndex((s) => s.name === this.sheet);
    // The first with something on it: before it there may be a cover.
    if (i < 0) i = Math.max(0, sheets.findIndex((s) => s.parts.length));
    const sheet = sheets[i];
    this.sheet = sheet.name;
    this.pages.replaceChildren(...sheets.map((s) => el("button", { "aria-current": String(s === sheet), onclick: () => { this.sheet = s.name; this.go("schematic"); } }, s.name)));
    this.pages.hidden = sheets.length < 2;
    const { image, w, h } = await this.drawing(`sheet-${i}.svg`);
    if (!here()) return;
    const parts = sheet.parts.map((p) => {
      const [x, y, pw, ph] = p.box, r = svg("rect", { x: x - 1, y: y - 1, width: pw + 2, height: ph + 2, rx: 0.8, class: "part" });
      r.piece = p;
      return r;
    });
    // A small part over a big one is the one that is pressed.
    parts.sort((a, b) => b.piece.box[2] * b.piece.box[3] - a.piece.box[2] * a.piece.box[3]);
    const pane = this.pane = new Pane(this.host.appendChild(el("div.pane")), (seen) => {
      const r = seen.find((e) => e.piece);
      this.none();
      if (r) { r.classList.add("on"); this.part(r.piece); }
    });
    pane.all.append(image, ...parts);
    pane.fit([0, 0, w, h]);
  }

  part(p) {
    const row = (name, what) => what && what !== "~" ? el("div", {}, el("dt", {}, name), el("dd", {}, what)) : null;
    const sheet = /^https?:\/\//.test(p.datasheet) ? el("a", { href: p.datasheet, target: "_blank", rel: "noopener" }, t("Datasheet")) : null;
    this.tell(p.ref, el("p", {}, p.value), p.about && p.about !== p.value ? el("p.about", {}, p.about) : null,
      el("dl", {}, row(t("Footprint"), p.footprint.split(":").at(-1)), ...p.more.map(([n, v]) => row(n, v))), sheet);
  }

  /** @part, a drawing that Kelvin made, and its size in millimetres. */
  async drawing(part) {
    const text = await (await this.ask(part)).text(), [, , w, h] = text.match(/viewBox="([\d.\s-]+)"/)[1].trim().split(/\s+/).map(Number);
    // In a picture of its own: nothing that is written in a file of the project's runs here.
    const href = URL.createObjectURL(new Blob([text], { type: "image/svg+xml" }));
    const image = svg("image", { x: 0, y: 0, width: w, height: h });
    await new Promise((done, failed) => { image.onload = done; image.onerror = () => failed(new Error(part)); image.setAttribute("href", href); this.host.append(svg("svg", { width: 0, height: 0 }, image)); }).finally(() => { image.parentNode?.remove(); URL.revokeObjectURL(href); });
    return { image, w, h };
  }

  // ---- Its copper ----

  async copper(here) {
    const { layers, nets, tracks, vias, pads, zones } = this.is.copper, last = layers.length - 1;
    const [front, back, edge] = await Promise.all(["front.svg", "back.svg", "edge.svg"].map((p) => this.drawing(p).then((d) => d.image, () => svg("g"))));
    if (!here()) return;
    const colour = (i) => (i === 0 ? FRONT : i === last ? BACK : INSIDE[(i - 1) % INSIDE.length]);
    const poly = (pts) => `M${pts.map((p) => p.join(" ")).join("L")}Z`;
    const of = (e, net, zone) => { e.net = net; if (zone) e.zone = true; return e; };
    const on = layers.map((_, i) => svg("g", { fill: colour(i), stroke: colour(i) }));
    const through = svg("g", { fill: THROUGH, stroke: "none" }), holes = svg("g", { fill: "#001023", stroke: "none", class: "holes" });
    for (const z of zones) on[z.layer].append(of(svg("path", { d: poly(z.pts), class: "zone", stroke: "none" }), z.net, true));
    for (const x of tracks) on[x.layer].append(of(svg("path", { d: x.pts.length === 3 ? arc(x.pts) : `M${x.pts[0].join(" ")}L${x.pts[1].join(" ")}`, fill: "none", "stroke-width": x.w, "stroke-linecap": "round" }), x.net));
    for (const p of pads) {
      const e = of(this.pad(p), p.net);
      e.pad = p;
      if (p.layers.length > 1) through.append(e); else if (p.layers.length) on[p.layers[0]].append(e);
      if (p.hole) { const [w, h] = p.hole; holes.append(svg("rect", { x: -w / 2, y: -h / 2, width: w, height: h, rx: Math.min(w, h) / 2, transform: `translate(${p.at}) rotate(${-p.turn})` })); }
    }
    for (const v of vias) {
      through.append(of(svg("circle", { cx: v.at[0], cy: v.at[1], r: v.d / 2 }), v.net));
      holes.append(svg("circle", { cx: v.at[0], cy: v.at[1], r: v.hole / 2 }));
    }
    const pane = this.pane = new Pane(this.host.appendChild(el("div.pane")), (seen) => {
      // What is thin is over a pour, and is what was meant.
      const e = seen.find((e) => e.net && !e.zone) ?? seen.find((e) => e.net);
      this.none();
      if (e) this.net(e.net, e.pad);
    });
    this.drawnOn = { on, front, back };
    pane.all.append(back, ...on.toReversed(), through, holes, front, edge);
    // Its edge is on a page: how big it is, by what is on it, and by its own line once it is there.
    const box = around([...zones.flatMap((z) => z.pts), ...tracks.flatMap((x) => x.pts), ...pads.flatMap((p) => { const r = Math.hypot(...p.size) / 2; return [[p.at[0] - r, p.at[1] - r], [p.at[0] + r, p.at[1] + r]]; })]);
    pane.fit(box ?? [0, 0, 297, 210]);
    this.shown();
    this.nets = nets;
  }

  pad(p) {
    const [w, h] = p.size, at = { transform: `translate(${p.at}) rotate(${-p.turn})`, stroke: "none" };
    const round = { circle: w / 2, oval: Math.min(w, h) / 2, roundrect: (p.round ?? 0) * Math.min(w, h) }[p.shape] ?? 0;
    const whole = svg("rect", { x: -w / 2, y: -(p.shape === "circle" ? w : h) / 2, width: w, height: p.shape === "circle" ? w : h, rx: round });
    if (!p.polys) { for (const [k, v] of Object.entries(at)) whole.setAttribute(k, v); return whole; }
    // One of a shape of its own: its polygons, and what it was made from.
    const r = (x) => Math.round(x * 1000) / 1000, box = `M${r(-w / 2)} ${r(-h / 2)}H${r(w / 2)}V${r(h / 2)}H${r(-w / 2)}Z`;
    return svg("path", { ...at, d: box + p.polys.map((q) => `M${q.map((c) => c.join(" ")).join("L")}Z`).join("") });
  }

  /** Which of its layers are seen. */
  shown() {
    const { on, front, back } = this.drawnOn, last = on.length - 1, seen = (e, is) => { e.style.display = is ? "" : "none"; };
    on.forEach((g, i) => seen(g, this.layer === "every" || this.layer === i));
    seen(front, this.layer === "every" || this.layer === 0);
    seen(back, this.layer === last && last > 0);
  }

  /** All that is joined to what was pressed. */
  net(n, pad) {
    const joined = [];
    for (const e of this.pane.all.querySelectorAll("*")) if (e.net === n) { e.classList.add("on"); if (e.pad) joined.push(e.pad); }
    this.pane.root.classList.add("lit");
    const ends = [...new Set(joined.map((p) => t("{x} pin ", p.ref) + p.pad))].sort(new Intl.Collator(undefined, { numeric: true }).compare), most = 40;
    this.tell(plain(this.nets[n]), pad ? el("p", {}, t("{x} pin ", pad.ref) + pad.pad) : null,
      el("p.about", {}, ends.slice(0, most).join(", ") + (ends.length > most ? "…" : "")));
  }

  // ---- As it is once made ----

  async solid(here) {
    const slow = setTimeout(() => here() && this.wait(t("Making its 3D model… The first time it can take a minute.")), 900);
    let model;
    try {
      const url = URL.createObjectURL(await (await this.ask("board.glb")).blob());
      model = await loader.one(url).finally(() => URL.revokeObjectURL(url));
    } finally { clearTimeout(slow); }
    if (!here()) return this.drop(model);
    this.wait(null);
    const first = !this.stage, host = (this.table ??= el("div.table"));
    this.host.append(host);
    if (first) this.lay(host); else this.stage.sleep(false);
    const { stage } = this;
    model.scale.setScalar(1000);
    const sharp = stage.renderer.capabilities.getMaxAnisotropy(), middle = new THREE.Box3().setFromObject(model.getObjectByName("PCB") ?? model).getCenter(V());
    model.position.sub(middle);
    model.traverse((o) => {
      if (!o.isMesh) return;
      o.castShadow = o.receiveShadow = true;
      for (const m of Object.values(o.material)) if (m?.isTexture) m.anisotropy = sharp;
    });
    const { mask, bare } = this.is.copper, golden = new Set();
    model.traverse((o) => {
      const side = ["Board top", "Board bottom"].indexOf(o.material?.name);
      if (side >= 0) paint(o.material, mask[side]);
      if (o.material?.name === "Plated holes") o.material.color.set(GOLD);
      if (o.material?.name === "Gold coloured metal" && !golden.has(o.material)) { golden.add(o.material); o.material.color.multiplyScalar(GOLDEN); }
    });
    // Its parts are all beside it. One that is only copper is given a body, which it has not.
    model.parts = (model.getObjectByName("PCB")?.parent.children ?? []).filter((o) => o.name !== "PCB");
    const made = [];
    model.traverse((o) => { if (o.userData.synthesized && bare.includes(o.userData.reference)) made.push(o); });
    for (const o of made) { o.removeFromParent(); this.drop(o); }
    const was = this.model;
    if (was) { stage.scene.remove(was.holder); this.drop(was); }
    const holder = new THREE.Group().add(model), box = new THREE.Box3().setFromObject(model), size = box.getSize(V());
    model.holder = holder;
    this.model = model;
    // It is held over the table so that it does not touch it when it turns.
    this.reach = { up: Math.max(-box.min.y, box.max.y) + 1, half: size.z / 2 };
    stage.scene.add(holder);
    const cam = stage.sun.shadow.camera, far = Math.hypot(size.x, size.z) * 0.8;
    Object.assign(cam, { left: -far, right: far, top: far, bottom: -far });
    cam.updateProjectionMatrix();
    this.undress();
    this.pose(this.turned ? 1 : 0);
    // Changed while it is looked at, it is seen from where it was.
    if (!was || !stage.byHand) stage.look(box.clone().expandByScalar(-size.x * 0.06).translate(V(0, this.reach.up, 0)), V(-0.22, 0.8, 0.8), true);
    host.classList.add("laid");
  }

  lay(host) {
    const stage = this.stage = new Stage(host, this.under);
    Object.assign(stage.controls, { minDistance: 12, maxDistance: 600 });
    stage.camera.near = 1;
    // Its parts are a tenth of what the table was made for.
    stage.sun.shadow.normalBias = 0.2;
    stage.sun.shadow.radius = 3;
    stage.moving.push((dt) => {
      const to = this.turned ? 1 : 0, is = this.over ?? to;
      if (is === to || !this.model) return;
      const by = still.matches ? 1 : 1 - Math.exp(-dt * 9), next = is + (to - is) * by;
      this.pose(Math.abs(to - next) < 0.002 ? to : next);
    });
    this.onlaid?.(stage);
  }

  /** @over, from 0 to 1, is how far it is turned over. */
  pose(over) {
    this.over = over;
    const { holder } = this.model, turn = over * Math.PI;
    holder.rotation.x = turn;
    holder.position.y = this.reach.up + this.reach.half * Math.sin(turn);
  }

  /** With its parts or without them. */
  undress() { for (const o of this.model?.parts ?? []) o.visible = !this.bare; }

  drop(model) {
    model.holder?.removeFromParent();
    model.traverse((o) => {
      if (!o.isMesh) return;
      o.geometry.dispose();
      for (const m of Object.values(o.material)) if (m?.isTexture) { m.dispose(); m.image?.close?.(); }
      o.material.dispose();
    });
  }
}
