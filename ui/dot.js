// The Kode Dot on the table: Kode's own model, with the emulated screen on its
// glass, its light, its buttons, and the Maker module plugged into it.

import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { DRACOLoader } from "three/addons/loaders/DRACOLoader.js";
import { SCREEN } from "./link.js";

export const loader = new GLTFLoader().setDRACOLoader(new DRACOLoader().setDecoderPath("../vendor/three/draco/"));
/** Each module's middle from the middle of the screen, as Kode's CAD mounts it, in metres. */
const MODULES = { maker: [-0.000015, -0.01273, -0.058301], robotics: [-0.000015, -0.01273, -0.050161] };
/** The table is this far under the front of the glass. */
const HEIGHT = 19.5;
const TRAVEL = 0.0006, ROCK = THREE.MathUtils.degToRad(3);
const RB = Uint8Array.from({ length: 32 }, (_, i) => (i * 527 + 23) >> 6), G = Uint8Array.from({ length: 64 }, (_, i) => (i * 259 + 33) >> 6);

export class Dot {
  /** @link's Kode Dot, the middle of its screen at (@x, @z) on the table. */
  constructor(stage, link, x, z) {
    this.group = new THREE.Group();      // on the table
    this.group.position.set(x, HEIGHT, z);
    this.model = new THREE.Group();      // the model's metres
    this.model.scale.setScalar(1000);
    this.group.add(this.model);
    stage.scene.add(this.group);
    this.sockets = {};
    this.tilt = { pitch: 0, roll: 0, up: 0 };   // where it is, eased
    this.asked = { pitch: 0, roll: 0, up: 0 };
    this.held = new Set();
    this.moved = true;

    const c = this.canvas = document.createElement("canvas");
    c.width = SCREEN.w; c.height = SCREEN.h;
    const g = c.getContext("2d");
    g.fillRect(0, 0, c.width, c.height);
    this.glassMap = new THREE.CanvasTexture(c);
    Object.assign(this.glassMap, { colorSpace: THREE.SRGBColorSpace, anisotropy: stage.renderer.capabilities.getMaxAnisotropy() });
    link.on("screen", ({ x, y, w, h, px }) => {
      if (!w || !h || px.length < w * h) return;
      const im = g.createImageData(w, h), d = im.data;
      for (let i = 0, o = 0; i < w * h; i++, o += 4) { const v = px[i]; d[o] = RB[v >> 11]; d[o + 1] = G[(v >> 5) & 63]; d[o + 2] = RB[v & 31]; d[o + 3] = 255; }
      g.putImageData(im, x, y);
      this.glassMap.needsUpdate = true;
    });
    this.glassMaterial = new THREE.MeshBasicMaterial({ map: this.glassMap, toneMapped: false, polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: -1 });
    link.on("panel", ({ on, brightness }) => this.glassMaterial.color.setScalar(on ? Math.pow(brightness / 100, 0.6) : 0));
    link.on("led", (rgb) => { this.rgb = rgb; this.light(); });
    link.on("button", (b) => this.press(b));
    link.on("haptic", ({ strength, ms }) => { this.buzz = { mm: 0.06 + strength / 1275, until: strength ? performance.now() + Math.max(ms, 60) : 0 }; });
    stage.moving.push((dt) => this.move(dt));
  }

  /** With @module in its back, one of MODULES, or none. */
  async load(module) {
    const [dot, maker, pins] = await Promise.all([
      loader.loadAsync("../models/kode-dot.glb"),
      module && loader.loadAsync(`../models/${module}-module.glb`),
      module && fetch(`../models/${module}-module.pins.json`).then((r) => r.json()),
    ]);
    const part = (n) => dot.scene.getObjectByName(n);
    dot.scene.traverse((o) => { if (o.isMesh) o.castShadow = o.receiveShadow = true; o.userData.piece = "dot"; });

    // The glass: its edge and its print black, its surface clear and shiny over the lit panel.
    const black = (extra) => new THREE.MeshStandardMaterial({ color: "#030303", roughness: 0.5, envMapIntensity: 0.2, side: THREE.DoubleSide, ...extra });
    const paint = (n, m) => { const o = part(n); if (o) o.material = m; };
    paint("DISPLAY_COVER_GLASS_1", black());
    paint("DISPLAY_BLACK_PRINT", black({ polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 }));
    paint("DISPLAY_COVER_GLASS_2", new THREE.MeshPhysicalMaterial({ color: "#000", transparent: true, opacity: 0.16, roughness: 0.05, clearcoat: 1, clearcoatRoughness: 0.03, depthWrite: false, side: THREE.DoubleSide }));
    for (const n of ["DISPLAY_PANEL", "DISPLAY_OCA"]) paint(n, new THREE.MeshBasicMaterial({ color: "#000", side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: 2, polygonOffsetUnits: 2 }));
    this.model.add(dot.scene);
    this.group.updateMatrixWorld(true);   // nothing is drawn yet, nor will be in a covered window
    const active = part("DISPLAY_ACTIVE_AREA");
    const lit = new THREE.Box3().setFromObject(active), size = lit.getSize(new THREE.Vector3());
    active.visible = false;
    this.glass = new THREE.Mesh(rounded(size.x, size.z, size.x * 115 / SCREEN.w), this.glassMaterial);
    this.glass.rotation.x = -Math.PI / 2;
    this.glass.position.copy(this.group.worldToLocal(new THREE.Vector3((lit.min.x + lit.max.x) / 2, lit.max.y + 0.02, (lit.min.z + lit.max.z) / 2)));
    this.glass.userData.piece = "dot";
    this.group.add(this.glass);

    this.guide = new THREE.MeshStandardMaterial({ color: "#f3f2ee", roughness: 0.55, toneMapped: false });
    for (const n of ["LIGHT_GUIDE", "LIGHT_GUIDE_RUNNER"]) paint(n, this.guide);
    this.light();

    // B is the blue one, on top; A the red one. What hits one of them is that button's.
    const key = (names, name) => names.map(part).filter(Boolean).map((o) => { o.traverse((m) => { m.userData.button = name; }); return { o, y: o.position.y }; });
    this.keys = { top: key(["BUTTON_B", "BUTTON_B_INSERT"], "top"), bottom: key(["BUTTON_A", "BUTTON_A_INSERT"], "bottom") };
    const pad = part("DPAD");
    this.pad = new THREE.Group();
    pad.parent.add(this.pad);
    this.pad.position.copy(pad.parent.worldToLocal(new THREE.Box3().setFromObject(pad).getCenter(new THREE.Vector3())));
    this.pad.attach(pad);
    pad.traverse((m) => { m.userData.button = "pad"; });

    if (!maker) return;
    maker.scene.position.set(...MODULES[module]);
    this.module = module;
    maker.scene.traverse((o) => { if (o.isMesh) o.castShadow = o.receiveShadow = true; o.userData.piece = "maker"; });
    this.model.add(maker.scene);
    this.maker = maker.scene;
    this.sockets = Object.fromEntries(Object.entries(pins.pins ?? {}).map(([n, at]) => [n, at.map((p) => new THREE.Vector3(...p).add(maker.scene.position))]));
  }

  /** The mouth of socket @name on the table, its @i-th hole. */
  socket(name, i = 0) {
    const all = this.sockets[name];
    return all?.length ? this.model.localToWorld(all[i % all.length].clone()) : null;
  }

  /** What a hit on the model is: a touch at a pixel, a button, or neither. */
  hand(hit) {
    if (hit.object === this.glass) return { touch: [hit.uv.x * SCREEN.w, (1 - hit.uv.y) * SCREEN.h] };
    const b = hit.object.userData.button;
    if (b !== "pad") return b ? { button: b } : null;
    const p = this.pad.worldToLocal(hit.point.clone());
    return { button: Math.abs(p.x) > Math.abs(p.z) ? (p.x > 0 ? "right" : "left") : p.z > 0 ? "down" : "up" };
  }

  press({ name, down }) {
    this.held[down ? "add" : "delete"](name);
    for (const { o, y } of this.keys?.[name] ?? []) o.position.y = y - (down ? TRAVEL : 0);
    const is = (n) => (this.held.has(n) ? ROCK : 0);
    this.pad?.rotation.set(is("down") - is("up"), 0, is("left") - is("right"));
  }

  light() {
    if (!this.guide || !this.rgb) return;
    const [r, g, b] = this.rgb, m = Math.max(r, g, b);
    this.guide.color.set(m ? "#1c1c1c" : "#f3f2ee");
    if (m) this.guide.emissive.setRGB(r / m, g / m, b / m);
    this.guide.emissiveIntensity = m / 255;
  }

  move(dt) {
    if (this.seat) { this.seat(this.group); this.model.position.set(0, 0, 0); }
    const t = this.tilt, k = 1 - Math.exp(-dt * 14);
    let going = 0;
    for (const a in t) { const d = this.asked[a] - t[a]; going += Math.abs(d); t[a] = Math.abs(d) < 0.01 ? this.asked[a] : t[a] + d * k; }
    const buzzing = this.buzz && performance.now() < this.buzz.until;
    this.moved = going > 0 || buzzing || !!this.buzz;
    if (!this.moved) return;
    if (!buzzing) this.buzz = null;
    const mm = () => (buzzing ? (Math.random() - 0.5) * 2 * this.buzz.mm : 0);
    if (this.seat) return;   // it leans with what it is on
    this.group.rotation.set(THREE.MathUtils.degToRad(t.pitch), 0, THREE.MathUtils.degToRad(-t.roll));
    this.group.position.y = HEIGHT + t.up;
    this.model.position.set(mm(), 0, mm());
    this.group.updateMatrixWorld(true);
  }
}

/** A @w × @h rectangle with corners of radius @r, its picture across it. */
function rounded(w, h, r) {
  const x = w / 2, y = h / 2, s = new THREE.Shape();
  s.moveTo(r - x, -y).lineTo(x - r, -y).absarc(x - r, r - y, r, -Math.PI / 2, 0).lineTo(x, y - r).absarc(x - r, y - r, r, 0, Math.PI / 2)
    .lineTo(r - x, y).absarc(r - x, y - r, r, Math.PI / 2, Math.PI).lineTo(-x, r - y).absarc(r - x, r - y, r, Math.PI, 1.5 * Math.PI);
  const g = new THREE.ShapeGeometry(s, 24), p = g.attributes.position, uv = g.attributes.uv;
  for (let i = 0; i < p.count; i++) uv.setXY(i, p.getX(i) / w + 0.5, p.getY(i) / h + 0.5);
  return g;
}
