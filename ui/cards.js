// A piece's card: what it is, what it is doing, and what can be done to it.
// It stays beside its piece.

import * as THREE from "three";
import { el, slider, toggle } from "./make.js";
import { CARDS, PHONES, TAGS, card, inHex, says, sixteen, uidFor } from "./near.js";
import { THINGS } from "./things.js";
import { idOf, num, percent, weight, t } from "./words.js";

const deg = (r) => r * 180 / Math.PI;
/** A LED's light, by its option in the library. */
const LAMPS = { red: "#FF4B3E", green: "#35C759", blue: "#2F7DFF", yellow: "#FFC400", white: "#FFF6DC" };

export class Cards {
  constructor(stage, link, dot, world, now, objects) {
    Object.assign(this, { stage, link, dot, world, now, objects, id: null });
    objects.onchange = (id) => { if (id === this.id) this.again(); };
    objects.onopen = (id) => { if (id !== this.id) this.open(id); };
    objects.card = () => this.id;
    this.box = document.getElementById("card");
    stage.moving.push(() => this.follow());
  }

  piece(id) { return this.world?.pieces.get(id) ?? this.objects.all.get(id); }

  title(id) {
    if (id === "dot") return t("Kode Dot");
    if (id === "maker") return t(this.dot.module === "robotics" ? "Robotics module" : "Maker module");
    return this.piece(id)?.title ?? "";
  }

  /** Open the card of piece @id; the one open, closed; null closes it. */
  open(id) {
    if (id === this.id) id = null;
    this.id = id;
    this.live = null;
    this.box.hidden = !id;
    if (!id) return;
    const piece = this.piece(id);
    const [note, ...inside] = id === "dot" ? this.ofDot() : id === "maker" ? this.ofMaker() : this.objects.all.has(id) ? this.ofThing(piece) : piece.servo !== undefined ? this.ofServo(piece) : this.ofBody(piece);
    this.box.replaceChildren(
      el("header", {}, el("div", { style: "flex:1" }, el("h2", {}, this.title(id)), note && el("p.note", {}, note)),
        el("button.shut", { onclick: () => this.open(null), "aria-label": t("Close") }, "✕")), ...inside);
    this.box.style.animation = "none"; void this.box.offsetWidth; this.box.style.animation = "";
    this.tall = this.box.offsetHeight;   // its top stays where it is when something in it opens
    this.follow();
  }

  /** The one that is open, as it is now; what is being written in it stays as it is. */
  again() {
    if (this.box.contains(document.activeElement) && document.activeElement.matches("input")) return;
    const { id } = this;
    this.id = null;
    this.open(id);
    this.box.style.animation = "none";
  }

  /** The middle of a piece on the table, and how wide it is. A thing's card is over neither it nor the Kode Dot. */
  spot() {
    const b = new THREE.Box3(), piece = this.piece(this.id);
    if (this.objects.all.has(this.id)) b.setFromObject(this.dot.glass);
    if (piece) piece.meshes.forEach((m) => b.expandByObject(m));
    else b.setFromObject(this.id === "maker" ? this.dot.maker : this.dot.glass);
    return b;
  }

  follow() {
    if (!this.id) return;
    this.live?.();
    const b = this.spot(), c = b.getCenter(new THREE.Vector3());
    let left = Infinity, right = -Infinity;
    for (let i = 0; i < 8; i++) {
      const x = this.stage.onPage(new THREE.Vector3(i & 1 ? b.max.x : b.min.x, i & 2 ? b.max.y : b.min.y, i & 4 ? b.max.z : b.min.z)).x;
      left = Math.min(left, x); right = Math.max(right, x);
    }
    const w = this.box.offsetWidth, h = this.box.offsetHeight, W = this.stage.host.clientWidth - this.stage.toAside - 62, H = this.stage.host.clientHeight;
    // On the side that leaves the middle of the table in sight, if it fits there; not over the table's own buttons, at the right.
    const fits = { right: right + 26 + w < W - 14, left: left - 26 - w > 14 }, outer = left + right < W ? "left" : "right";
    const x = fits[outer] ? (outer === "left" ? left - 26 - w : right + 26) : fits.right ? right + 26 : Math.max(14, left - 26 - w), y = this.stage.onPage(c).y - this.tall / 2;
    this.box.style.translate = `${Math.round(x)}px ${Math.round(Math.min(Math.max(14, y), Math.max(14, H - h - 86)))}px`;
  }

  ofDot() {
    const { link, dot, now } = this;
    const pad = el("div.pad", {}, el("i"), el("span", {}, t("Drag to tilt it")));
    const lean = (pitch, roll) => {
      Object.assign(dot.asked, { pitch, roll, up: pitch || roll ? 34 : 0 });
      pad.firstChild.style.transform = `translate(${roll * 1.7}px, ${pitch * 0.8}px)`;
      link.motion(-pitch, roll);
    };
    pad.onpointerdown = (e) => { pad.setPointerCapture(e.pointerId); pad.classList.add("held"); pad.onpointermove(e); };
    pad.onpointermove = (e) => {
      if (!pad.classList.contains("held")) return;
      const r = pad.getBoundingClientRect(), at = (v, from, size) => Math.max(-1, Math.min(1, ((v - from) / size - 0.5) * 2));
      lean(at(e.clientY, r.top, r.height) * 45, at(e.clientX, r.left, r.width) * 45);
    };
    pad.onpointerup = pad.onpointercancel = () => { pad.classList.remove("held"); lean(0, 0); };
    const hears = toggle(t("It can hear you"), now.ears.on, (on) => { now.ears.ask(on); why.textContent = ""; }), why = el("p.note");
    now.ears.onchange = () => { hears.querySelector("button").setAttribute("aria-checked", String(now.ears.on)); why.textContent = now.ears.wrong ? t(now.ears.wrong) : ""; };
    const battery = () => link.battery(now.battery.percent, now.battery.usb);
    return [t("Touch its screen, press its buttons."), pad,
      hears, why,
      slider(t("Battery"), 0, 100, now.battery.percent, percent, (v) => { now.battery.percent = v; battery(); }),
      toggle(t("USB cable"), now.battery.usb, (on) => { now.battery.usb = on; battery(); }),
      toggle(t("microSD card"), now.sd, (on) => link.ask({ sd: on })),
      el("button.soft.wide", { onclick: () => link.ask({ power: "reset" }) }, t("Restart"))];
  }

  /** A line to write in; @set gets what is written and says whether it can be. */
  line(name, value, set) {
    const i = el("input", { type: "text", value, spellcheck: false, autocomplete: "off", "aria-label": name });
    i.oninput = () => i.classList.toggle("bad", !set(i.value));
    i.onkeydown = (e) => { if (e.key === "Enter") { i.blur(); (i.closest(".any, .two") ?? i.closest(".near")).querySelector("button")?.click(); } };
    return el("label", {}, el("span", {}, name), i);
  }

  /** Which one of @all it is, to choose; @set gets it. */
  pick(all, is, set) {
    const names = Object.entries(all).map(([value, [name]]) => el("option", { value, selected: value === is }, t(name)));
    return el("label", {}, el("span", {}, t("Kind")), el("select", { "aria-label": t("Kind"), onchange: (e) => { set(e.target.value); this.again(); } }, ...names));
  }

  /** Something from the library that is on the table. */
  ofThing(p) {
    const { objects } = this, { kind, is } = p, off = el("button.off", { onclick: () => objects.drop(p) }, t("Take it off the table"));
    if (kind === "remote") {
      const heard = objects.hears(p);
      // Either of them can move with the card open.
      this.live = () => { if (objects.hears(p) !== heard) this.again(); };
      return [heard ? t("Press its keys on the table.") : t("The Kode Dot doesn't hear it from here: its infrared window is on its right side."),
        el("div.near", {}, heard ? null : el("button.soft.wide.go", { onclick: () => { p.to.at.copy(objects.beside(p)); objects.settle(); this.again(); } }, t("Put it in front of its window")), ...this.ofRemote(p), off)];
    }
    const hold = p.near ? el("button.soft.wide", { onclick: () => objects.leave([p]) }, t("Take it away"))
      : el("button.soft.wide.go", { onclick: () => objects.bring(p) }, objects.free ? t("Put the Kode Dot on it") : t("Hold it to its back"));
    const note = p.near ? (objects.off ? t("At the Kode Dot's back, and drawn beside it so that it is seen.") : objects.rides ? t("At the Kode Dot's back.") : t("Under the Kode Dot.")) : objects.free ? t("Or drag the Kode Dot onto it.") : t("Or drag it to the Kode Dot.");
    return [note, el("div.near", {}, ...(p.near || kind === "reader" ? this.asItIs(p) : this.toWrite(p)), hold, off)];
  }

  /** What a thing says, and what came of it once the app has read or written. */
  asItIs(p) {
    const { kind, is } = p, number = says(p);
    if (kind === "phone" && is.kind !== "reads") return [el("p.note", {}, t("It exchanges data with your app.")), el("p.note", {}, `${t(PHONES[is.kind][0])}: ${number}`), p.read ? el("p.note", {}, t("It has read {x}", p.read)) : null];
    const name = { tag: () => TAGS[is.kind]?.[0] ?? is.kind, card: () => (is.kind === "load_us" ? t("A recorded card") : t(CARDS[is.kind][0])), chip: () => t("Number") }[kind]?.();
    return [el("p.note", {}, !name ? t(THINGS[kind].summary) : number ? `${name}: ${number}` : name),
      p.wrote ? el("p.note", {}, t("The app has written it")) : null, p.read ? el("p.note", {}, t("It has read {x}", p.read)) : null];
  }

  /** What is written in a thing, to be changed. It is then no longer what the app left there. */
  toWrite(p) {
    const { kind, is } = p, change = (more) => { Object.assign(is, more, { told: null }); p.wrote = false; this.objects.settle(); };
    if (kind === "tag") {
      return [this.pick(TAGS, is.kind, (k) => change({ kind: k, uid: uidFor(k, is.uid) })), this.line(t("What it says"), is.text, (text) => { change({ text }); return true; }),
        this.line(t("Number"), is.uid, (v) => { const uid = inHex(v, ...TAGS[is.kind].slice(1)); if (uid) change({ uid }); return uid; })];
    }
    if (kind === "phone") {
      return [this.pick(PHONES, is.kind, (k) => change({ kind: k })), is.kind === "reads" ? el("p.note", {}, t(THINGS.phone.summary)) : this.line(t("What it says"), is.text, (text) => { change({ text }); return true; })];
    }
    const written = is.written[is.kind], number = written === null || written === undefined ? null
      : this.line(t("Number"), written, (v) => { const good = card(is.kind, v); if (good) { change({ written: { ...is.written, [is.kind]: v } }); p.show(); } return good; });
    if (kind === "chip") return [number];
    const all = is.kind === "load_us" ? { load_us: ["A recorded card"], ...CARDS } : CARDS;
    return [this.pick(all, is.kind, (k) => { change({ kind: k }); p.show(); }), number, p.wrote ? el("p.note", {}, t("The app has written it")) : null];
  }

  ofRemote(p) {
    const { objects } = this, { is } = p;
    const any = this.line(t("Any signal"), is.any, (v) => { is.any = v; return true; });
    any.querySelector("input").placeholder = "raw 38000 9000 4500 560";
    any.title = t("What the Kode Dot learned from a remote, a Pronto code, or how long its light is on and off, in microseconds");
    return [el("div.two", {}, this.line(t("Address"), is.addr, (v) => { is.addr = v; return sixteen(v) !== null; }), this.line(t("Command"), is.cmd, (v) => { is.cmd = v; return sixteen(v) !== null; }),
      el("button.soft.go", { onclick: () => objects.sendKey(p) }, t("Send"))),
    el("div.any", {}, any, el("button.soft", { onclick: () => { if (is.any.trim()) objects.send(p, { signal: is.any }); } }, t("Send"))),
    objects.note ? el("p.note", {}, objects.note) : null];
  }

  ofMaker() {
    const live = [];
    const rows = this.now.j3.flatMap((p) => {
      const name = idOf(this.now, p.name);
      const [shows, ...controls] = this.ofPart(p, live);
      return [el("div.row.part", {}, el("span", {}, name), shows, el("span.num", {}, Object.values(p.pins).map(this.now.gpio).join(" "))), ...controls];
    });
    if (live.length) this.live = () => live.forEach((f) => f());
    return [rows.length ? t("Connected to it:") : null, ...rows];
  }

  /** What a part on J3 shows, and what a person does to it; @live, called at every picture. */
  ofPart(p, live) {
    const { link, now } = this, ask = (input) => link.ask({ part: { name: p.name, input } });
    const shows = el("span.shows"), out = [shows], state = () => now.parts[p.name] ?? {};
    if (p.kind === "led") {
      const lamp = el("i.lamp"), at = el("span.num");
      const colour = LAMPS[now.opened?.parts?.find((q) => q.j3 === p.name)?.options?.color];
      if (colour) lamp.style.setProperty("--colour", colour);
      shows.append(lamp, at);
      live.push(() => { const b = Number(state().brightness ?? 0); lamp.style.setProperty("--on", b); at.textContent = percent(b * 100); });
    } else if (state().angle !== undefined || p.kind === "sg90") {
      live.push(() => { const a = state().angle; shows.textContent = a === undefined ? "" : `${num(Number(a))}°`; });
    }
    for (const c of now.kinds.get(p.kind)?.controls ?? []) {
      if (c.hold) {
        const b = el("button.soft.wide", {}, t(c.hold));
        let since = 0;
        b.onpointerdown = (e) => { b.setPointerCapture(e.pointerId); since = performance.now(); b.classList.add("held"); ask(c.down); };
        // As long as a finger is, at least: the app looks at it now and then.
        b.onpointerup = b.onpointercancel = () => { if (!since) return; setTimeout(() => ask(c.up), Math.max(0, 200 - (performance.now() - since))); since = 0; b.classList.remove("held"); };
        out.push(b);
      } else if (c.tap) out.push(el("button.soft.wide", { onclick: () => ask(c.input) }, t(c.tap)));
      else if (c.set) {
        const is = `${p.name}.${c.set}`;
        out.push(slider(t(c.label), c.min, c.max, Number(state()[c.set] ?? now.set[is] ?? c.start), (v) => num(v), (v) => { now.set[is] = v; ask(`set:${c.set}=${v}`); }));
      } else if (c.screen) {
        const screen = now.screens[p.name] ??= el("canvas.oled", { width: 128, height: 64 });
        out.push(screen);
      }
    }
    return out;
  }

  ofServo(p) {
    const wired = this.now.j3.find((q) => q.name === p.part.j3);
    const dial = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    dial.setAttribute("viewBox", "0 0 236 128");
    dial.classList.add("dial");
    const arc = "M 28 116 A 90 90 0 0 1 208 116";
    dial.innerHTML = `<path d="${arc}" fill="none" stroke="#1919191a" stroke-width="14" stroke-linecap="round"/>
      <g class="s"><line class="sent" x1="118" y1="16" x2="118" y2="36" stroke-width="5" stroke-linecap="round"/></g>
      <g class="i"><circle cx="118" cy="26" r="11" fill="#FFAC00"/></g><text x="118" y="104" text-anchor="middle"></text>`;
    const turn = (c, a) => dial.querySelector(c).setAttribute("transform", `rotate(${a} 118 116)`);
    const sent = el("span.num"), bar = el("i");
    const [low, high] = this.world.about.servos[p.servo].range, middle = (low + high) / 2, scale = 180 / deg(high - low);
    this.live = () => {
      const [to, is, force] = this.world.servos[p.servo] ?? [0, 0, 0];
      turn(".s", deg(to - middle) * scale); turn(".i", deg(is - middle) * scale);
      dial.querySelector("text").textContent = `${num(deg(is))}°`;
      sent.textContent = t("Sent to {x}°", num(deg(to)));
      const e = Math.min(100, Math.abs(force) / 0.1765 * 100);
      bar.style.width = `${e}%`;
    };
    return [p.part.notes ?? null, dial, el("div.row", { style: "justify-content:center;margin-top:0" }, sent),
      el("div.row", {}, el("span", {}, t("Effort"))), el("div.bar", {}, bar),
      wired && el("div.row", {}, el("span", {}, t("Pin")), el("span.num", {}, this.now.gpio(Object.values(wired.pins)[0]))),
      p.movable ? el("p.note", { style: "margin-top:12px" }, t("Drag it to feel its strength.")) : null].filter(Boolean);
  }

  ofBody(p) {
    const w = this.world, holdsTip = w.marks?.body === p.body, all = w.massOfAll(p.body);
    return [p.loose ? t("Loose: drag it wherever you like.") : p.movable ? t("Drag it: it gives as far as its servos let it.") : t("Fixed to the table."),
      p.mass > 0 && el("div.row", {}, el("span", {}, t("Weight")), el("span.num", {}, weight(p.mass))),
      all > p.mass && el("div.row", {}, el("span", {}, t("Total")), el("span.num", {}, weight(all))),
      holdsTip ? toggle(t("Light trail"), w.trailOn, (on) => { w.trailOn = on; w.clearTrail(); }) : null].filter(Boolean);
  }
}
