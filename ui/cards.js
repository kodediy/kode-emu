// A piece's card: what it is, what it is doing, and what can be done to it.
// It stays beside its piece.

import * as THREE from "three";
import { el, slider, toggle } from "./make.js";
import { idOf, num, percent, weight, t } from "./words.js";

const deg = (r) => r * 180 / Math.PI;
/** A LED's light, by its option in the library. */
const LAMPS = { red: "#FF4B3E", green: "#35C759", blue: "#2F7DFF", yellow: "#FFC400", white: "#FFF6DC" };

export class Cards {
  constructor(stage, link, dot, world, now) {
    Object.assign(this, { stage, link, dot, world, now, id: null });
    this.box = document.getElementById("card");
    stage.moving.push(() => this.follow());
  }

  title(id) {
    if (id === "dot") return t("Kode Dot");
    if (id === "maker") return t(this.dot.module === "robotics" ? "Robotics module" : "Maker module");
    return this.world?.pieces.get(id)?.title ?? "";
  }

  /** Open the card of piece @id; the one open, closed; null closes it. */
  open(id) {
    if (id === this.id) id = null;
    this.id = id;
    this.live = null;
    this.box.hidden = !id;
    if (!id) return;
    const piece = this.world?.pieces.get(id);
    const [note, ...inside] = id === "dot" ? this.ofDot() : id === "maker" ? this.ofMaker() : piece.servo !== undefined ? this.ofServo(piece) : this.ofBody(piece);
    this.box.replaceChildren(
      el("header", {}, el("div", { style: "flex:1" }, el("h2", {}, this.title(id)), note && el("p.note", {}, note)),
        el("button.shut", { onclick: () => this.open(null), "aria-label": t("Close") }, "✕")), ...inside);
    this.box.style.animation = "none"; void this.box.offsetWidth; this.box.style.animation = "";
    this.tall = this.box.offsetHeight;   // its top stays where it is when something in it opens
    this.follow();
  }

  /** The middle of a piece on the table, and how wide it is. */
  spot() {
    const b = new THREE.Box3(), piece = this.world?.pieces.get(this.id);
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
    const shake = () => {
      const from = performance.now();
      const go = () => {
        const left = 1 - (performance.now() - from) / 1000;
        link.motion(0, 0, Math.max(0, left));
        dot.asked.roll = left > 0 ? Math.sin(performance.now() / 26) * 16 * left : 0;
        dot.asked.up = left > 0 ? 24 : 0;
        if (left > 0) setTimeout(go, 30);
      };
      go();
    };
    const hears = toggle(t("It can hear you"), now.ears.on, (on) => { now.ears.ask(on); why.textContent = ""; }), why = el("p.note");
    now.ears.onchange = () => { hears.querySelector("button").setAttribute("aria-checked", String(now.ears.on)); why.textContent = now.ears.wrong ? t(now.ears.wrong) : ""; };
    const battery = () => link.battery(now.battery.percent, now.battery.usb);
    return [t("Touch its screen, press its buttons."), pad,
      el("div.two", {}, el("button.soft", { onclick: shake }, t("Shake it")),
        el("button.soft", { onclick: () => link.knock() }, t("Knock on it"))),
      now.near.box(),
      hears, why,
      slider(t("Battery"), 0, 100, now.battery.percent, percent, (v) => { now.battery.percent = v; battery(); }),
      toggle(t("USB cable"), now.battery.usb, (on) => { now.battery.usb = on; battery(); }),
      toggle(t("microSD card inserted"), now.sd, (on) => link.ask({ sd: on })),
      el("button.soft.wide", { onclick: () => link.ask({ power: "reset" }) }, t("Restart"))];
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
