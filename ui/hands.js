// The person's hands on the table: a finger on the glass, a press on a button, a
// pull on what can move, a thing taken from one place to another; a click on any
// piece opens its card, and anywhere else the pointer turns the table.

import * as THREE from "three";
import { t } from "./words.js";

const KEYS = { a: "top", t: "top", b: "bottom", ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" };
/** The pointer goes this far, in pixels, before a click is a pull. */
const SLACK = 5;

export class Hands {
  /** @open is called with a piece's id, or null for none, and true if it is to stay when it is open already; @names gives a piece's title. */
  constructor(stage, link, dot, world, objects, { open, title }) {
    Object.assign(this, { stage, link, dot, world, objects, open, title });
    this.held = null;
    const c = stage.host;
    // Before the camera's own: a press on something is a hand, not a turn of the table.
    c.addEventListener("pointerdown", (e) => this.down(e), { capture: true });
    c.addEventListener("pointermove", (e) => this.over(e));
    for (const n of ["pointerup", "pointercancel"]) c.addEventListener(n, (e) => this.up(e));
    c.addEventListener("pointerleave", () => this.hover(null));
    this.keys();

    // The hand's pull, as a rubber band.
    this.band = new THREE.Mesh(new THREE.CylinderGeometry(0.7, 0.7, 1, 8).rotateX(Math.PI / 2), new THREE.MeshBasicMaterial({ color: "#191919" }));
    this.knob = new THREE.Mesh(new THREE.SphereGeometry(2.4, 20, 14), new THREE.MeshBasicMaterial({ color: "#FFAC00", toneMapped: false }));
    for (const m of [this.band, this.knob]) { m.visible = false; m.raycast = () => {}; stage.scene.add(m); }
    stage.moving.push(() => this.stretch());
  }

  hit(e) {
    const on = [this.dot.group, this.world?.group, this.objects.group].filter(Boolean);
    const hits = this.stage.ray(e).intersectObjects(on, true).filter((h) => h.object.userData.piece !== undefined);
    // The lit panel is under the cover glass: a finger through it is on it.
    const glass = hits.find((h) => h.object === this.dot.glass);
    return glass && glass.distance < hits[0].distance + 3 ? glass : hits[0];
  }

  down(e) {
    if (e.button !== 0 || this.held) return;
    const h = this.hit(e);
    this.pressed = { x: e.clientX, y: e.clientY, piece: h?.object.userData.piece ?? null, dragged: false };
    if (!h) return;
    const piece = this.world?.pieces.get(this.pressed.piece);
    const on = this.pressed.piece === "dot" ? this.dot.hand(h) : null;
    if (on?.touch) { this.held = { touch: true }; this.link.touch(true, ...on.touch); }
    else if (on?.button) { this.held = on; this.link.button(on.button, true); }
    else if (piece?.movable) {
      const body = this.world.bodies[piece.body];
      const plane = new THREE.Plane().setFromNormalAndCoplanarPoint(this.stage.camera.getWorldDirection(new THREE.Vector3()), h.point);
      this.held = { pull: piece.body, body, at: body.worldToLocal(h.point.clone()), to: h.point.clone(), plane, on: false };
    } else {
      const its = this.objects.grab(h, e);
      if (!its) return;
      this.held = { [its]: true };
    }
    e.stopImmediatePropagation();
    this.stage.host.setPointerCapture(e.pointerId);
    this.cursor(this.held.pull || this.held.thing ? "taken" : "press");
  }

  over(e) {
    const p = this.pressed, h = this.held;
    if (p && Math.hypot(e.clientX - p.x, e.clientY - p.y) > SLACK) p.dragged = true;
    if (!h) { if (!e.buttons) this.hover(this.hit(e), e); return; }
    this.hover(null);
    if (h.touch) {
      const g = this.stage.ray(e).intersectObject(this.dot.glass)[0];
      if (g && e.timeStamp - (h.sent ?? 0) > 16) { h.sent = e.timeStamp; this.link.touch(true, ...this.dot.hand(g).touch); }
    } else if (h.thing && p.dragged) {
      this.objects.drag(e);
    } else if (h.pull && p.dragged) {
      h.on = true;
      this.stage.ray(e).ray.intersectPlane(h.plane, h.to);
      h.to.y = Math.max(h.to.y, 1);
      this.link.ask({ table: { grab: { body: h.pull, at: h.at.toArray(), to: this.world.group.worldToLocal(h.to.clone()).toArray() } } });
    }
  }

  up(e) {
    const p = this.pressed, h = this.held;
    this.pressed = this.held = null;
    if (h?.touch) { const g = this.stage.ray(e).intersectObject(this.dot.glass)[0]; this.link.touch(false, ...(g ? this.dot.hand(g).touch : [0, 0])); }
    if (h?.button) this.link.button(h.button, false);
    if (h?.on) this.link.ask({ table: { grab: null } });
    this.cursor("");
    if (h?.thing) { const id = this.objects.let_go(); if (id) this.open(id, true); }
    // A button, a key or the glass is used, not opened.
    if (p && !p.dragged && !h?.touch && !h?.button && !h?.key) this.open(p.piece);
  }

  hover(h, e) {
    const id = h?.object.userData.piece ?? null, piece = this.world?.pieces.get(id);
    const use = (id === "dot" && this.dot.hand(h)) || h?.object.key;
    this.cursor(use ? "press" : piece?.movable || this.objects.all.has(id) || (id === "dot" && this.objects.free) ? "take" : id ? "press" : "");
    const tag = document.getElementById("name"), title = !use && id ? this.title(id) : "";
    tag.hidden = !title;
    if (title) { tag.textContent = title; tag.style.left = `${e.clientX}px`; tag.style.top = `${e.clientY}px`; }
  }

  cursor(what) { this.stage.host.dataset.cursor = what; }

  stretch() {
    const h = this.held, on = !!h?.on;
    this.band.visible = this.knob.visible = on;
    if (!on) return;
    const from = h.body.localToWorld(h.at.clone());
    this.knob.position.copy(h.to);
    this.band.position.lerpVectors(from, h.to, 0.5);
    this.band.lookAt(h.to);
    this.band.scale.set(1, 1, Math.max(0.1, from.distanceTo(h.to)));
  }

  keys() {
    const down = new Map();   // by code: a key is let go wherever it is let go
    addEventListener("keydown", (e) => {
      if (e.key === "Escape") return this.open(null);
      const name = KEYS[e.key.length === 1 ? e.key.toLowerCase() : e.key];
      if (!name || e.repeat || e.metaKey || e.ctrlKey || e.altKey || e.target.closest?.("input, button, [role=slider]")) return;
      e.preventDefault();
      down.set(e.code, name);
      this.link.button(name, true);
    });
    const let_go = (code) => { const n = down.get(code); down.delete(code); if (n && ![...down.values()].includes(n)) this.link.button(n, false); };
    addEventListener("keyup", (e) => let_go(e.code));
    addEventListener("blur", () => [...down.keys()].forEach(let_go));
  }
}
