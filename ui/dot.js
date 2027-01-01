// The Kode Dot on the table: Kode's own model, with the emulated screen on its
// glass, its light, its buttons, and the Maker module plugged into it.

import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { DRACOLoader } from "three/addons/loaders/DRACOLoader.js";
import { GLASS, finish } from "./finish.js";
import { SCREEN } from "./link.js";

/** Reads the models. Those that unpack them are four threads, each with its
 *  memory: they are let go once there is nothing more to read, for now. A model
 *  is read once: each who asks for it gets its own, of the same shapes and pictures.
 *  one() reads what only one asks for. */
export const loader = {
  /** Does the graphics card read ASTC? main.js knows. */
  packed: false,
  reading: 0,
  read: new Map(),
  async loadAsync(url) {
    if (!this.read.has(url)) this.read.set(url, this.one(url).catch((e) => { this.read.delete(url); throw e; }));
    return { scene: (await this.read.get(url)).clone(true) };
  },
  async one(url) {
    this.unpack ??= new DRACOLoader().setDecoderPath("../vendor/three/draco/");
    this.reading++;
    const from = new GLTFLoader().setDRACOLoader(this.unpack).register((parser) => ({ name: "KODE_pictures", loadTexture: (i) => this.picture(parser, i, url) }));
    try { return (await from.loadAsync(url)).scene; } finally {
      if (!--this.reading) { this.unpack.dispose(); this.unpack = null; }
    }
  },
  /** Those of @url's pictures that are not read as they are there: nothing for the rest. */
  picture(parser, i, url) {
    const { source } = parser.json.textures[i], name = parser.json.images[source].name ?? "";
    // The clock on the Kode Dot's screen: nobody sees it, for there is the real screen, or it is off.
    if (name.startsWith("clock")) return Promise.resolve(new THREE.DataTexture(new Uint8Array(4), 1, 1));
    return this.packed && name.startsWith("BOARD_SUBSTRATE") ? packed(url.replace(".glb", `.${source}.astc.gz`)) : null;
  },
};
/** A board's picture as tools/models/pack_boards.py leaves it: a quarter of the memory, and nothing to unpack. */
async function packed(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  const all = new Uint8Array(await new Response(r.body.pipeThrough(new DecompressionStream("gzip"))).arrayBuffer()), sizes = [];
  let at = 0;
  for (let w = 2048; w >= 1; w /= 2) {
    const long = Math.ceil(w / 4) ** 2 * 16;
    sizes.push({ data: all.subarray(at, at += long), width: w, height: w });
  }
  if (at !== all.length) throw new Error(`${url} is not a picture of 2048 × 2048`);
  const t = new THREE.CompressedTexture(sizes, 2048, 2048, THREE.RGBA_ASTC_4x4_Format);
  Object.assign(t, { wrapS: THREE.RepeatWrapping, wrapT: THREE.RepeatWrapping, minFilter: THREE.LinearMipmapLinearFilter, magFilter: THREE.LinearFilter, needsUpdate: true });
  // Once the graphics card has it, it is of no more use here.
  t.onUpdate = () => { for (const s of sizes) s.data = null; };
  return t;
}

/** Each module's middle from the middle of the screen, as Kode's CAD mounts it, in metres. */
const MODULES = { maker: [-0.000015, -0.01273, -0.058301], robotics: [-0.000015, -0.01273, -0.050161] };
/** The table is this far under the front of the glass. */
export const HEIGHT = 19.5;
const TRAVEL = 0.0006, ROCK = THREE.MathUtils.degToRad(3);
/** The light's window while it is off: frosted, over the dark inside. */
export const UNLIT = "#3d3e3f";

/** The Kode Dot's glass: its edge and its print black, its surface clear and shiny over the panel. */
export function glaze(model) {
  const black = (extra) => new THREE.MeshBasicMaterial({ color: "#000", side: THREE.DoubleSide, ...extra });
  const paint = (n, m) => { const o = model.getObjectByName(n); if (o) o.material = m; };
  paint("DISPLAY_COVER_GLASS_1", black());
  paint("DISPLAY_BLACK_PRINT", black({ polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 }));
  paint("DISPLAY_COVER_GLASS_2", GLASS);
  for (const n of ["DISPLAY_PANEL", "DISPLAY_OCA"]) paint(n, new THREE.MeshBasicMaterial({ color: "#000", side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: 2, polygonOffsetUnits: 2 }));
}

export class Dot {
  /** @link's Kode Dot, the middle of its screen at (@x, @z) on the table. */
  constructor(stage, link, x, z) {
    this.group = new THREE.Group();      // on the table
    this.group.position.set(x, HEIGHT, z);
    this.at = this.group.position.clone();   // where it is put, by objects.js
    this.model = new THREE.Group();      // the model's metres
    this.model.scale.setScalar(1000);
    this.group.add(this.model);
    stage.scene.add(this.group);
    this.tilt = { pitch: 0, roll: 0, up: 0 };   // where it is, eased
    this.asked = { pitch: 0, roll: 0, up: 0 };
    this.held = new Set();
    this.moved = true;

    // One picture for all that come, and straight to the graphics card, its rows from the bottom up as it wants them:
    // through a canvas each one leaves 1 MB behind, some tens a second, that the browser is in no hurry to clean up.
    const { w: W, h: H } = SCREEN, d = new Uint8Array(W * H * 4);
    for (let i = 3; i < d.length; i += 4) d[i] = 255;
    this.glassMap = new THREE.DataTexture(d, W, H);
    Object.assign(this.glassMap, { colorSpace: THREE.SRGBColorSpace, magFilter: THREE.LinearFilter, minFilter: THREE.LinearFilter, generateMipmaps: false, needsUpdate: true });
    link.on("screen", ({ x, y, w, h, px }) => {
      if (!w || !h || x + w > W || y + h > H || px.length < w * h * 3) return;
      for (let j = 0, i = 0; j < h; j++) for (let k = 0, o = ((H - 1 - y - j) * W + x) * 4; k < w; k++, i += 3, o += 4) {
        d[o] = px[i]; d[o + 1] = px[i + 1]; d[o + 2] = px[i + 2];
      }
      this.glassMap.needsUpdate = true;
    });
    this.glassMaterial = new THREE.MeshBasicMaterial({ map: this.glassMap, toneMapped: false, polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: -1 });
    // Seen from far, many of its pixels fall in one: they are read there, 16 times. The usual way, smaller pictures of
    // each picture, takes 72 MB of the graphics card's for as long as an app draws.
    this.glassMaterial.onBeforeCompile = (s) => {
      s.fragmentShader = s.fragmentShader.replace("#include <map_fragment>", `{
	vec2 across = dFdx( vMapUv ), down = dFdy( vMapUv );
	vec3 all = vec3( 0.0 );
	for ( int i = 0; i < 16; i ++ ) all += texture2D( map, vMapUv + across * ( float( i % 4 ) / 4.0 - 0.375 ) + down * ( float( i / 4 ) / 4.0 - 0.375 ) ).rgb;
	diffuseColor.rgb *= all / 16.0;
}`);
    };
    link.on("panel", ({ on, brightness }) => this.glassMaterial.color.setScalar(on ? Math.pow(brightness / 100, 0.6) : 0));
    link.on("led", (rgb) => { this.rgb = rgb; this.light(); });
    link.on("button", (b) => this.press(b));
    link.on("haptic", ({ strength, ms }) => { this.buzz = { mm: 0.14 * Math.sqrt(strength / 100), until: strength ? performance.now() + Math.max(ms, 60) : 0 }; });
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

    await Promise.all([finish(dot.scene, "kode-dot"), maker && finish(maker.scene, `${module}-module`)]);
    glaze(dot.scene);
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

    this.guide = new THREE.MeshStandardMaterial({ color: UNLIT, roughness: 0.55, toneMapped: false });
    for (const n of ["LIGHT_GUIDE", "LIGHT_GUIDE_RUNNER"]) { const o = part(n); if (o) o.material = this.guide; }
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
    this.pins = pins.pins ?? {};   // where its sockets are, in its own frame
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
    const [r, g, b] = this.rgb, m = Math.max(r, g, b);   // microamperes through each die: 24 000 at most
    this.guide.color.set(m ? "#1c1c1c" : UNLIT);
    if (m) this.guide.emissive.setRGB(r / m, g / m, b / m);
    this.guide.emissiveIntensity = (m / 24000) ** 0.4;   // an eye sees 5 mA as well over a fifth of 24
  }

  move(dt) {
    if (this.seat) { this.seat(this.group); this.model.position.set(0, 0, 0); }
    const t = this.tilt, k = 1 - Math.exp(-dt * 14);
    let going = 0;
    for (const a in t) { const d = this.asked[a] - t[a]; going += Math.abs(d); t[a] = Math.abs(d) < 0.01 ? this.asked[a] : t[a] + d * k; }
    const buzzing = this.buzz && performance.now() < this.buzz.until;
    const { group, at } = this, x = group.position.x - at.x, y = group.position.y - at.y - t.up, z = group.position.z - at.z;
    this.moved = going > 0 || buzzing || !!this.buzz || (!this.seat && Math.abs(x) + Math.abs(y) + Math.abs(z) > 1e-3);
    if (!this.moved) return;
    if (!buzzing) this.buzz = null;
    const mm = () => (buzzing ? (Math.random() - 0.5) * 2 * this.buzz.mm : 0);
    if (this.seat) return;   // it leans with what it is on
    this.group.rotation.set(THREE.MathUtils.degToRad(t.pitch), 0, THREE.MathUtils.degToRad(-t.roll));
    this.group.position.copy(this.at).y += t.up;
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
