// What is put in front of the Kode Dot, in mm, y up, lying on the table with its
// middle over the origin; and what changes on it. What the library has is Kode's
// own model of each; what only a test or an AI holds to it is drawn here.

import * as THREE from "three";
import { loader } from "./dot.js";
import { GLASS, finish } from "./finish.js";
import { t } from "./words.js";

const plastic = (color, more) => new THREE.MeshPhysicalMaterial({ color, roughness: 0.55, ...more });
const BLACK = "#191919", PAPER = "#F7F4EF";
/** What is inside the tag, in lines thinner than a pixel. The rest are sheets that almost touch: stage.js says how the
 *  depth of each is taken. */
const INSIDE = /^(BRIDGE|COIL|CHIP)/;

/** The model of each, once load() is done. */
const models = {};
/** Reads them all. */
export const load = () => Promise.all(Object.entries(THINGS).filter(([, { model }]) => model).map(async ([kind, { model }]) => {
  const scene = await loader.one(`../models/${model}.glb`);
  await finish(scene, model);
  models[kind] = scene;
}));
/** Where @model says that something goes, in metres. */
const place = async (model, pin) => (await (await fetch(`../models/${model}.pins.json`)).json()).pins[pin][0];
const NUMBER = place("rfid-card", "NUMBER");

/** One more of @kind: its shapes are everyone's and its materials its own, for it is lit when it is chosen. */
function copy(kind) {
  const model = models[kind].clone(true), own = new Map();
  model.scale.setScalar(1000);
  model.traverse((o) => {
    if (!o.isMesh || o.material === GLASS) return;
    const from = o.material;
    if (!own.has(from)) own.set(from, Object.assign(from.clone(), { onBeforeCompile: from.onBeforeCompile, customProgramCacheKey: from.customProgramCacheKey, defines: { ...from.defines, INSIDE_DEPTH: INSIDE.test(o.name) && "" } }));
    o.material = own.get(from);
  });
  // On the table is its lowest part.
  model.position.y = -new THREE.Box3().setFromObject(model).min.y;
  return new THREE.Group().add(model);
}

/** A flat piece of @w × @d and @h high, its corners of radius @r and its edges eased */
function slab(w, d, h, r, ease = 0.4) {
  const round = (S, w, d, r, x = 0, y = 0) => { const a = w / 2, b = d / 2, s = new S(); s.moveTo(x - a + r, y - b).lineTo(x + a - r, y - b).absarc(x + a - r, y - b + r, r, -Math.PI / 2, 0).lineTo(x + a, y + b - r).absarc(x + a - r, y + b - r, r, 0, Math.PI / 2).lineTo(x - a + r, y + b).absarc(x - a + r, y + b - r, r, Math.PI / 2, Math.PI).lineTo(x - a, y - b + r).absarc(x - a + r, y - b + r, r, Math.PI, 1.5 * Math.PI); return s; };
  const s = round(THREE.Shape, w - 2 * ease, d - 2 * ease, Math.max(0.1, r - ease));
  return new THREE.ExtrudeGeometry(s, { depth: h - 2 * ease, bevelThickness: ease, bevelSize: ease, bevelSegments: 4, curveSegments: 24 }).rotateX(-Math.PI / 2).translate(0, ease, 0);
}
/** A picture of @w × @d mm at @y, drawn by @draw(g, k) in mm; it can be drawn again. */
function print(w, d, y, draw, material = {}) {
  const k = 12, c = Object.assign(document.createElement("canvas"), { width: w * k, height: d * k }), map = new THREE.CanvasTexture(c);
  Object.assign(map, { colorSpace: THREE.SRGBColorSpace, anisotropy: 8 });
  const m = new THREE.Mesh(new THREE.PlaneGeometry(w, d).rotateX(-Math.PI / 2), new THREE.MeshPhysicalMaterial({ map, transparent: true, depthWrite: false, roughness: 0.55, ...material }));
  m.position.y = y + 0.06; m.receiveShadow = true;
  m.again = (...x) => { const g = c.getContext("2d"); g.setTransform(k, 0, 0, k, 0, 0); g.clearRect(0, 0, w, d); g.textAlign = "center"; g.textBaseline = "middle"; g.lineCap = "round"; draw(g, ...x); map.needsUpdate = true; };
  m.again();
  return m;
}
const waves = (g, x, y, r, n, color, wide) => { g.strokeStyle = color; g.lineWidth = wide; for (let i = 1; i <= n; i++) { g.beginPath(); g.arc(x, y, r * i, -0.75, 0.75); g.stroke(); } };
const word = (g, text, x, y, size, color, weight = 700) => { g.fillStyle = color; g.font = `${weight} ${size}px Outfit, sans-serif`; g.fillText(text, x, y); };
const group = (...all) => { const g = new THREE.Group(); g.add(...all); return g; };
const mesh = (geometry, material) => new THREE.Mesh(geometry, material);

function card() {
  // Its number, where Kode's print has one.
  const g = copy("card"), w = 44, d = 5;
  const number = print(w, d, 0, (x, says = "0102030405") => { if (says) { x.textAlign = "left"; word(x, says, 0, 2.5, 3, BLACK, 500); } }, { roughness: 0.45 });
  NUMBER.then(([x, y, z]) => number.position.set(x * 1000 + w / 2, y * 1000 + 0.04, z * 1000 - 1.05));
  g.add(number);
  g.say = (v) => number.again(v);
  return g;
}

function chip() {
  const lie = (geometry) => geometry.rotateZ(Math.PI / 2).translate(0, 1.06, 0), coil = [];
  for (let i = 0; i <= 900; i++) { const a = i / 900 * 26 * 2 * Math.PI; coil.push(new THREE.Vector3(-3.6 + 5.4 * i / 900, 1.06 + 0.62 * Math.cos(a), 0.62 * Math.sin(a))); }
  const g = group(
    mesh(lie(new THREE.CylinderGeometry(0.45, 0.45, 7.4, 20)).translate(-0.6, 0, 0), plastic("#2a2523")),
    mesh(new THREE.TubeGeometry(new THREE.CatmullRomCurve3(coil), 1400, 0.09, 6), plastic("#c8743a", { metalness: 0.8, roughness: 0.3 })),
    mesh(new THREE.BoxGeometry(1.5, 0.35, 0.9).translate(3.7, 1.06, 0), plastic("#1c1c1c")),
    mesh(lie(new THREE.CapsuleGeometry(1.06, 9.9, 16, 32)), new THREE.MeshPhysicalMaterial({ color: "#e8f3f0", transparent: true, opacity: 0.3, roughness: 0.05, depthWrite: false })));
  // It is as small as a grain of rice: what is pressed is a little bigger.
  g.easy = mesh(new THREE.BoxGeometry(20, 6, 10).translate(0, 3, 0), new THREE.MeshBasicMaterial({ colorWrite: false, depthWrite: false }));
  g.easy.shy = true;
  g.add(g.easy);
  return g;
}

function reader() {
  const w = 48, d = 86, h = 15, g = group(mesh(slab(w, d, h, 7, 2.2), plastic(BLACK, { roughness: 0.6 })));
  g.add(print(w - 5, d - 5, h, (x) => { waves(x, 13, 42, 5.4, 3, PAPER, 2); word(x, "125 kHz", 21.5, 66, 5.4, PAPER); }));
  g.lamp = mesh(slab(16, 2.4, 0.8, 1.2, 0.2).translate(0, h - 0.3, -30), new THREE.MeshStandardMaterial({ color: "#3b0d0d", emissive: "#ff3b30", emissiveIntensity: 1 }));
  g.add(g.lamp);
  g.say = (v) => { g.lamp.material.emissive.set(v ? "#35C759" : "#ff3b30"); };
  return g;
}

function phone() {
  const w = 71, d = 146, h = 8, g = group(mesh(slab(w, d, h, 11, 1.6), plastic("#3a3a3c", { metalness: 0.6, roughness: 0.35 })));
  g.add(mesh(slab(w - 2.4, d - 2.4, 0.4, 10, 0.1).translate(0, h - 0.2, 0), plastic("#050505", { roughness: 0.08 })));
  const s = print(w - 5, d - 5, h + 0.25, (x, says) => {
    const W = w - 5, D = d - 5; x.save(); x.beginPath(); x.roundRect(0, 0, W, D, 8.6); x.clip();
    const bg = x.createLinearGradient(0, 0, 0, D); bg.addColorStop(0, "#1d5f7d"); bg.addColorStop(1, "#0b2430"); x.fillStyle = bg; x.fillRect(0, 0, W, D);
    word(x, "9:41", W / 2, 34, 19, "#fff", 600);
    if (says) {
      x.fillStyle = PAPER; x.beginPath(); x.roundRect(4, 62, W - 8, 27, 5); x.fill();
      x.textAlign = "left"; word(x, t("NFC tag"), 9, 70.5, 5, BLACK, 700); word(x, says, 9, 80, 4.6, "#4d4843", 500);
    }
    x.restore();
  }, { roughness: 0.2, emissiveIntensity: 0.6 });
  // Its back, that is seen when it is turned over: the cameras, over its antenna.
  g.add(mesh(slab(28, 28, 1.4, 8, 0.4).translate(-18, -1, -54), plastic("#2c2c2e", { metalness: 0.5, roughness: 0.3 })));
  for (const [x, z] of [[-24, -60], [-24, -48], [-12, -54]]) g.add(mesh(new THREE.CylinderGeometry(4.6, 4.6, 0.6, 40).translate(x, -1.1, z), plastic("#08090b", { roughness: 0.05, clearcoat: 1 })));
  g.add(s); g.say = (v) => s.again(v);
  return g;
}

/** Its keys are named after the command that each sends: KEY_45. */
function remote() {
  const g = copy("remote");
  g.traverse((o) => {
    const code = /^KEY_([0-9A-F]{2})$/.exec(o.name)?.[1];
    if (code) o.traverse((part) => { part.key = { code: parseInt(code, 16) }; part.cap = o; });
  });
  return g;
}

/** All there are: what is said of each, how it is made, and the model of what the library has. */
export const THINGS = {
  tag: { name: "NFC tag", summary: "A sticker with a chip. The Kode Dot reads it and writes on it.", model: "nfc-tag", make: () => copy("tag"), most: 8 },
  card: { name: "125 kHz card", summary: "The kind that opens doors. The Kode Dot reads it, and writes on a blank one.", model: "rfid-card", make: card },
  chip: { name: "Pet microchip", summary: "The one a dog or a cat has under its skin, with its number.", make: chip },
  phone: { name: "Phone", summary: "It reads the NFC tag that your app is being.", make: phone },
  reader: { name: "125 kHz reader", summary: "The one at a door. It reads the card that your app is being.", make: reader },
  remote: { name: "Remote", summary: "The small one that comes in most kits. Its keys work on the table.", model: "ir-remote", make: remote },
};
/** Those that the library has, as its other parts are. */
export const PARTS = Object.entries(THINGS).filter(([, a]) => a.model).map(([part, a]) => ({ ...a, part, kind: "object", provisional: false, pins: [], figures: {} }));
