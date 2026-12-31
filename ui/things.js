// What is put in front of the Kode Dot: each one's shape, in mm, y up, lying on
// the table with its middle over the origin.

import * as THREE from "three";
import { t } from "./words.js";

const plastic = (color, more) => new THREE.MeshPhysicalMaterial({ color, roughness: 0.55, ...more });
const YELLOW = "#FFAC00", BLACK = "#191919", PAPER = "#F7F4EF", BLUE = "#028AC2";

/** A flat piece of @w × @d and @h high, its corners of radius @r and its edges eased; @hole, a slot in it. */
function slab(w, d, h, r, ease = 0.4, hole = null) {
  const round = (S, w, d, r, x = 0, y = 0) => { const a = w / 2, b = d / 2, s = new S(); s.moveTo(x - a + r, y - b).lineTo(x + a - r, y - b).absarc(x + a - r, y - b + r, r, -Math.PI / 2, 0).lineTo(x + a, y + b - r).absarc(x + a - r, y + b - r, r, 0, Math.PI / 2).lineTo(x - a + r, y + b).absarc(x - a + r, y + b - r, r, Math.PI / 2, Math.PI).lineTo(x - a, y - b + r).absarc(x - a + r, y - b + r, r, Math.PI, 1.5 * Math.PI); return s; };
  const s = round(THREE.Shape, w - 2 * ease, d - 2 * ease, Math.max(0.1, r - ease));
  if (hole) s.holes.push(round(THREE.Path, hole.w, hole.d, hole.d / 2 - 0.01, 0, hole.y));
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

function tag() {
  const r = 15, g = group(mesh(new THREE.CylinderGeometry(r, r, 0.6, 96).translate(0, 0.3, 0), plastic("#fff", { roughness: 0.4 })));
  g.add(print(2 * r, 2 * r, 0.6, (x) => {
    x.strokeStyle = YELLOW; x.lineWidth = 1.7; x.beginPath(); x.arc(r, r, 12.6, 0, 7); x.stroke();
    waves(x, r - 5.6, r - 2.6, 2.7, 3, BLACK, 1.35); word(x, "NFC", r, r + 6, 4.6, BLACK, 800);
  }));
  return g;
}

function card() {
  // Lying on its side, as it is held to something.
  const w = 54, d = 85.6, g = group(mesh(slab(w, d, 1.8, 3.4, 0.35, { w: 14, d: 3.4, y: 36 }), plastic("#fff", { roughness: 0.38 })));
  const p = print(w, d, 1.8, (x, says = "0102030405") => {
    waves(x, w / 2 - 9, d / 2 - 2, 5, 3, BLACK, 1.9); word(x, "125 kHz", w / 2, d / 2 + 19, 6, BLACK, 800);
    if (says) word(x, says, w / 2, d - 8, 4.6, "#6b655e", 500);
  });
  g.add(p); g.say = (v) => p.again(v);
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

/** The keys of the small remote of most kits, as they are on it, and the command of each. */
export const KEYS = [["CH−", 0x45], ["CH", 0x46], ["CH+", 0x47], ["⏮", 0x44], ["⏭", 0x40], ["⏯", 0x43], ["−", 0x07], ["+", 0x15], ["EQ", 0x09], ["0", 0x16], ["100+", 0x19], ["200+", 0x0D],
  ["1", 0x0C], ["2", 0x18], ["3", 0x5E], ["4", 0x08], ["5", 0x1C], ["6", 0x5A], ["7", 0x42], ["8", 0x52], ["9", 0x4A]];
function remote() {
  const w = 40, d = 86, h = 6.5, g = group(mesh(slab(w, d, h, 5, 1.2), plastic(BLACK)));
  const at = (i) => [(i % 3 - 1) * 11.6, -31 + Math.floor(i / 3) * 10.4], colour = [YELLOW, BLUE, "#d9d3ca", "#d9d3ca"];
  KEYS.forEach(([face, code], i) => {
    const k = mesh(slab(9.4, 7.4, 1.6, 3.1, 0.4), plastic(colour[Math.floor(i / 3)] ?? PAPER, { roughness: 0.6 })), [x, z] = at(i);
    k.position.set(x, h - 0.4, z); k.key = { face, code };
    k.add(print(9.4, 7.4, 1.6, (c) => {
      const ink = i > 2 && i < 6 ? "#fff" : BLACK;
      if (i < 3 || i > 5) return word(c, face, 4.7, 3.9, face.length > 2 ? 2.7 : 4.2, ink, 800);
      // Its signs are drawn: a font may not have them.
      c.fillStyle = ink; const tri = (x, s) => { c.beginPath(); c.moveTo(x, 2.2); c.lineTo(x + 2.4 * s, 3.7); c.lineTo(x, 5.2); c.fill(); }, bar = (x) => c.fillRect(x, 2.2, 0.7, 3);
      if (i === 3) { bar(2.2); tri(5, -1); tri(7.3, -1); } else if (i === 4) { tri(2.1, 1); tri(4.4, 1); bar(6.8); } else { tri(2.3, 1); bar(5.3); bar(6.8); }
    }));
    k.children[0].key = k.key; k.children[0].cap = k;
    g.add(k);
  });
  const led = mesh(new THREE.SphereGeometry(2.2, 24, 16).scale(1, 0.9, 0.9).translate(0, h / 2, -d / 2), plastic("#4a1420", { roughness: 0.1 }));
  g.add(led);
  return g;
}

/** All there are: what the library says of each, and how it is made. */
export const THINGS = {
  tag: { name: "NFC tag", summary: "A sticker with a chip. The Kode Dot reads it and writes on it.", make: tag, most: 8 },
  card: { name: "125 kHz card", summary: "The kind that opens doors. The Kode Dot reads it, and writes on a blank one.", make: card },
  chip: { name: "Pet microchip", summary: "The one a dog or a cat has under its skin, with its number.", make: chip },
  phone: { name: "Phone", summary: "It reads the NFC tag that your app is being.", make: phone },
  reader: { name: "125 kHz reader", summary: "The one at a door. It reads the card that your app is being.", make: reader },
  remote: { name: "Remote", summary: "The small one that comes in most kits. Its keys work on the table.", make: remote },
};
/** The same, as the library's parts are. */
export const PARTS = Object.entries(THINGS).map(([part, a]) => ({ ...a, part, kind: "object", provisional: false, model: part, pins: [], figures: {} }));
