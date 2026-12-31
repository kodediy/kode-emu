// The bench: the Kode Dot on a desk in 3D, what is plugged into its J3 lying
// beside it, wired to the Maker module's sockets, all of it the emulator's.
// The glass is the window's own (sim.js draws it), laid on the Dot's model; a
// finger on it is a touch, a press on a button of the model is that button,
// and a press on a part is a hand on it. Everything is in millimetres: x to
// the right, y up, z towards you, the Kode Dot's middle at the origin.
//
// The models are Kode's CAD's (web/models), seated as they lie on a desk; the
// parts are drawn here, one shape a kind.

import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { DRACOLoader } from "three/addons/loaders/DRACOLoader.js";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";

const kd = window.kd;
const host = document.getElementById("bench");

// ---- What the models say ------------------------------------------------------

// The Kode Dot's AMOLED: where its 410 × 502 pixels light, under the cover
// glass. Kode's CAD's model names it DISPLAY_ACTIVE_AREA, and it is measured
// off the model when it loads; these are its numbers (33.0 × 40.6 mm, its
// middle 11.2 mm towards the header from the footprint's), for a model that
// has none.
const GLASS = { w: 33.0, d: 40.6, z: -11.2, y: 18.4 };
// The window's picture of the Kode Dot (kode-dot.png): its glass is the
// screen's 410 × 502 px at (96, 100), so a point of the model maps onto it,
// and onto its buttons (the [data-btn] boxes over it), through the glass.
const PICTURE = { x: 96, y: 100, get pxPerMm() { return 410 / GLASS.w; } };
// Kode's modules, each where it goes on the Kode Dot, in the Dot's own frame
// (its .blend's: X right, Y up the screen, Z out of it, mm, the origin at the
// middle of the glass's front): Kode's CAD's products/kode-dot-and-<module>,
// measured there connector against connector. The Maker, the Robotics and
// the Camera plug their right-angle J401 into J3 on the Dot's top edge (the
// Camera either way round); the F*CK and the Mesh sit on its back, their
// interposer (J201) in J3.
const MODULES = {
  maker: { file: "maker-module", origin: [-0.015, 58.301, -12.73] },
  robotics: { file: "robotics-module", origin: [-0.015, 50.161, -12.73] },
  camera: { file: "camera-module", origin: [-0.015, 50.551, -12.73] },
  "camera-reversed": { file: "camera-module", origin: [-0.015, 50.551, -4.61], x: [-1, 0, 0], z: [0, 0, -1] },
  fck: { file: "fck-module", origin: [-0.025, 0.025, -0.07] },
  mesh: { file: "mesh-module", origin: [-0.025, 0.025, -0.07] },
};
// The module on J3: what ?module= asks for; else the Camera when its sensor
// (the ov5640 part) is plugged in, turned round when its SCCB clock is on
// position 14 (camera_bsp.h: turned, upright position p is on 15 - p); else
// the Robotics when its bridge (the robotics part) is; else the Maker, where
// the other parts are wired.
const ASKED = MODULES[new URLSearchParams(location.search).get("module")] ? new URLSearchParams(location.search).get("module") : null;
function moduleFor(list) {
  if (ASKED) return ASKED;
  const cam = list.find((p) => p.kind === "ov5640");
  if (cam) return Number(cam.pins?.SIOC) === 14 ? "camera-reversed" : "camera";
  if (list.some((p) => p.kind === "robotics")) return "robotics";
  return "maker";
}
let makerIs = null;
// What is on J3 (the Maker module, the parts, their wires) lies on the bench
// beside the Kode Dot; ?parts=0 leaves the Dot alone on it.
const SHOW_J3 = new URLSearchParams(location.search).get("parts") !== "0";

const COLORS = ["#ffac00", "#4aa3ff", "#3ddc84", "#ff5a5f", "#b98cff", "#ffd84a", "#38d6c8", "#ff8fd0"];

// ---- The scene ----------------------------------------------------------------

let dotInner = null;   // the Dot's model as loaded: its .blend's frame, what a module goes on
let dotBaseY = 0;      // the Dot's height on the desk: above 0 when a module on its back holds it up
let renderer, scene, camera, controls, dot = null, glassMesh = null, glassTex = null, glassCtx = null;
let maker = null, makerPins = {};
let ledGuide = null;   // { mat }: the status LED's light guide, lit
const parts = new Map();   // name → { group, kind, update(state), wires }
let wires = new THREE.Group();
let started = false;
let matGroup = null;        // the cutting mat, moved under whatever lies on the bench
let framedByHand = false;   // the person turned or zoomed the desk

function start() {
  if (started) return;
  started = true;
  // Logarithmic depth: the glass, its print and the panel lie hundredths of a
  // millimetre apart, and a linear buffer cannot tell them apart from afar.
  renderer = new THREE.WebGLRenderer({ antialias: true, alpha: false, logarithmicDepthBuffer: true });
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFSoftShadowMap;
  // Khronos's PBR Neutral: made for products, it keeps a material's colour
  // as it is under white light (ACES washes Kody Blue out and burns the
  // cream plastic to white).
  renderer.toneMapping = THREE.NeutralToneMapping;
  renderer.toneMappingExposure = 1;
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  host.append(renderer.domElement);

  scene = new THREE.Scene();
  scene.background = new THREE.Color("#D6CEC2");   // the desk, in the window's Light Grey
  const pmrem = new THREE.PMREMGenerator(renderer);
  scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
  scene.environmentIntensity = 0.55;

  camera = new THREE.PerspectiveCamera(35, 1, 5, 5000);
  controls = new OrbitControls(camera, renderer.domElement);
  // The Kode Dot alone until J3 is known; frameBench() then takes in what lies on it.
  camera.position.set(0, 300, 270); controls.target.set(0, 0, 5);
  // A person who turned the desk keeps their view: the bench no longer frames itself.
  controls.addEventListener("start", () => { framedByHand = true; });
  controls.enableDamping = true;
  controls.maxPolarAngle = Math.PI * 0.48;
  controls.minDistance = 60;
  controls.maxDistance = 900;

  const sun = new THREE.DirectionalLight("#ffffff", 1.1);
  sun.position.set(-120, 300, 160);
  sun.castShadow = true;
  sun.shadow.mapSize.set(2048, 2048);
  Object.assign(sun.shadow.camera, { left: -300, right: 300, top: 300, bottom: -300, near: 10, far: 900 });
  // A texel of this map is 0.3 mm of desk: without the bias a lit face shades
  // itself in stripes that far apart (seen on the housing from close up).
  sun.shadow.normalBias = 0.6;
  // Two lights: the room (scene.environment, what glossy things mirror and
  // the soft fill) and this sun (the shadows, the shape of the edges).
  scene.add(sun);

  scene.add(desk());
  scene.add(wires);
  loadDot();
  new ResizeObserver(fit).observe(host);
  fit();
  // Before the camera's own: a press on something is a hand, not a turn of the desk.
  renderer.domElement.addEventListener("pointerdown", down, { capture: true });
  renderer.domElement.addEventListener("pointermove", move);
  renderer.domElement.addEventListener("pointerup", up);
  renderer.domElement.addEventListener("pointercancel", up);
  renderer.setAnimationLoop(frame);
  // for a look from the browser's console: the camera, the scene, the parts
  window.__bench = { camera, controls, scene, parts, get maker() { return maker; }, get dot() { return dot; } };
}

/**
 * Kode's cutting mat, A4 (300 × 220 mm), Kody Blue, as the projects' bench
 * has it: 1 cm squares, a heavier line every 5 cm, the centimetres along two
 * edges, and the Kode logo in Light Grey (the manual allows it in neither
 * yellow nor blue). The Kode Dot lies in its middle.
 * Around it, a desk in the window's own Light Grey.
 */
const MAT = { w: 300, d: 220, thick: 2, r: 8, at: [0, 0] };
function desk() {
  const g = new THREE.Group();
  const slabShape = new THREE.Shape();
  const { w, d, r } = MAT;
  slabShape.moveTo(r, 0); slabShape.lineTo(w - r, 0); slabShape.quadraticCurveTo(w, 0, w, r);
  slabShape.lineTo(w, d - r); slabShape.quadraticCurveTo(w, d, w - r, d); slabShape.lineTo(r, d);
  slabShape.quadraticCurveTo(0, d, 0, d - r); slabShape.lineTo(0, r); slabShape.quadraticCurveTo(0, 0, r, 0);
  const slab = new THREE.Mesh(new THREE.ExtrudeGeometry(slabShape, { depth: MAT.thick, bevelEnabled: false }),
    new THREE.MeshStandardMaterial({ color: "#028AC2", roughness: 0.85 }));
  slab.rotation.x = Math.PI / 2;   // its depth goes down, its face up
  slab.position.set(-w / 2, 0, -d / 2);
  slab.receiveShadow = true;
  matGroup = new THREE.Group();
  matGroup.position.set(MAT.at[0], 0, MAT.at[1]);
  matGroup.add(slab);
  g.add(matGroup);

  const c = document.createElement("canvas");
  const k = 8;   // pixels a millimetre
  c.width = w * k; c.height = d * k;
  const x = c.getContext("2d");
  const tex = new THREE.CanvasTexture(c);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.anisotropy = 8;
  const draw = (logo) => {
    x.clearRect(0, 0, c.width, c.height);
    const m = 10 * k;   // the printed area stops 1 cm short of the edge
    for (let i = 0; i <= (w - 20) / 10; i++) {
      const heavy = i % 5 === 0;
      x.strokeStyle = heavy ? "rgba(255,255,255,0.55)" : "rgba(255,255,255,0.22)";
      x.lineWidth = heavy ? 3 : 1.5;
      x.beginPath(); x.moveTo(m + i * 10 * k, m); x.lineTo(m + i * 10 * k, c.height - m); x.stroke();
    }
    for (let j = 0; j <= (d - 20) / 10; j++) {
      const heavy = j % 5 === 0;
      x.strokeStyle = heavy ? "rgba(255,255,255,0.55)" : "rgba(255,255,255,0.22)";
      x.lineWidth = heavy ? 3 : 1.5;
      x.beginPath(); x.moveTo(m, c.height - m - j * 10 * k); x.lineTo(c.width - m, c.height - m - j * 10 * k); x.stroke();
    }
    x.fillStyle = "#ffffff"; x.textAlign = "center"; x.textBaseline = "middle";
    x.font = `700 ${5 * k}px "DM Sans", sans-serif`;
    for (let i = 5; i < (w - 20) / 10; i += 5) x.fillText(String(i), m + i * 10 * k, c.height - m / 2);
    for (let j = 5; j < (d - 20) / 10; j += 5) x.fillText(String(j), m / 2, c.height - m - j * 10 * k);
    if (logo) {
      const lw = 62 * k, lh = lw * logo.height / logo.width;
      x.drawImage(logo, m + 8 * k, c.height - m - 26 * k - lh, lw, lh);
    }
    x.fillStyle = "#DED7CD";
    x.textAlign = "left"; x.textBaseline = "alphabetic";
    // Short of the Kode Dot, which lies nearer the edge when J3's parts are beyond it.
    x.font = `700 ${6 * k}px Outfit, sans-serif`;
    x.fillText("Cutting mat A4 · 30 × 22 cm", m + 8 * k, c.height - m - 12 * k);
    tex.needsUpdate = true;
  };
  draw(null);
  const logo = new Image();
  logo.onload = () => document.fonts.ready.then(() => draw(logo));
  logo.src = "brand/logos/kode-light-grey.svg";
  document.fonts.ready.then(() => draw(logo.complete && logo.naturalWidth ? logo : null));
  const face = new THREE.Mesh(new THREE.PlaneGeometry(w, d), new THREE.MeshStandardMaterial({ map: tex, transparent: true, roughness: 0.85, depthWrite: false }));
  face.rotation.x = -Math.PI / 2;
  face.position.set(0, 0.02, 0);
  face.receiveShadow = true;
  matGroup.add(face);

  const table = new THREE.Mesh(new THREE.PlaneGeometry(6000, 6000), new THREE.MeshStandardMaterial({ color: "#D6CEC2", roughness: 1 }));
  table.rotation.x = -Math.PI / 2;
  table.position.y = -MAT.thick;
  table.receiveShadow = true;
  g.add(table);
  g.position.y = 0;
  return g;
}

function fit() {
  const w = host.clientWidth || 1, h = host.clientHeight || 1;
  renderer.setSize(w, h, false);
  camera.aspect = w / h;
  camera.updateProjectionMatrix();
}

const loader = new GLTFLoader().setDRACOLoader(new DRACOLoader().setDecoderPath("vendor/three/draco/"));

/** A model of web/models, in millimetres, resting on the desk centred on its footprint. */
async function model(name) {
  const gltf = await loader.loadAsync(`models/${name}.glb`);
  const inner = gltf.scene;
  inner.scale.setScalar(1000);   // the file's metres
  const holder = new THREE.Group();
  holder.add(inner);
  inner.updateMatrixWorld(true);
  const box = new THREE.Box3().setFromObject(inner);
  const c = box.getCenter(new THREE.Vector3());
  inner.position.set(-c.x, -box.min.y, -c.z);
  inner.traverse((o) => { if (o.isMesh) o.castShadow = o.receiveShadow = true; });
  holder.updateMatrixWorld(true);
  return { holder, inner };
}

async function loadDot() {
  const { holder, inner } = await model("kode-dot");
  dot = holder;
  dotInner = inner;
  scene.add(dot);
  const box = new THREE.Box3().setFromObject(dot);
  // Where the panel lights: the model's own active area, the picture laid on
  // it, under the cover glass. The glass's dark body goes (it stands for an
  // unlit panel); its surface stays, with its reflections, and the black print
  // around the panel with it.
  const active = dot.getObjectByName("DISPLAY_ACTIVE_AREA");
  if (active) {
    const a = new THREE.Box3().setFromObject(active);
    Object.assign(GLASS, { w: a.max.x - a.min.x, d: a.max.z - a.min.z, z: (a.min.z + a.max.z) / 2, y: a.max.y });
  }
  // The cover glass as it is: Kode's CAD models it as its edge (the
  // 1.1 mm band around it, DISPLAY_COVER_GLASS_1: its sides and bevels) and
  // its top surface (DISPLAY_COVER_GLASS_2). The edge is painted black, as on
  // the board; the surface is clear dark glass that mirrors the room.
  const edge = dot.getObjectByName("DISPLAY_COVER_GLASS_1");
  // Both faces, as the model's own materials are: from inside the window it
  // is the edge's back that faces the eye.
  if (edge) edge.material = new THREE.MeshStandardMaterial({ color: "#030303", roughness: 0.7, metalness: 0, envMapIntensity: 0.15, side: THREE.DoubleSide });
  const surface = dot.getObjectByName("DISPLAY_COVER_GLASS_2");
  if (surface) {
    surface.material = new THREE.MeshPhysicalMaterial({
      color: "#000000", transparent: true, opacity: 0.22, roughness: 0.05, metalness: 0,
      clearcoat: 1, clearcoatRoughness: 0.03, envMapIntensity: 1.2, depthWrite: false, side: THREE.DoubleSide,
    });
  }
  // The print around the panel is black, not the grey the room's light made of it.
  const print = dot.getObjectByName("DISPLAY_BLACK_PRINT");
  if (print) print.material = new THREE.MeshStandardMaterial({ color: "#030303", roughness: 0.35, metalness: 0, envMapIntensity: 0.3, side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 });
  // The model's own picture of a home screen, which the firmware's replaces.
  if (active) active.visible = false;
  // Past the lit area's round corners, up to the black print, the panel is
  // there but off: pure black, as an AMOLED's dark pixels, not a gap.
  for (const name of ["DISPLAY_PANEL", "DISPLAY_OCA"]) {
    const layer = dot.getObjectByName(name);
    if (layer) layer.material = new THREE.MeshBasicMaterial({ color: "#000000", side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: 2, polygonOffsetUnits: 2 });
  }
  // The glass: the window's canvas, its corners rounded, dimmed as the panel is.
  const c = document.createElement("canvas");
  c.width = kd.W; c.height = kd.H;
  glassCtx = c.getContext("2d");
  glassTex = new THREE.CanvasTexture(c);
  glassTex.colorSpace = THREE.SRGBColorSpace;
  // Sharp at a slant too: the text stays readable from the side, not only from above.
  glassTex.anisotropy = renderer.capabilities.getMaxAnisotropy();
  glassMesh = new THREE.Mesh(new THREE.PlaneGeometry(GLASS.w, GLASS.d),
    // Opaque, its corners cut by alphaTest: the cover glass above is
    // transmissive, and three.js sees only what is opaque through it.
    new THREE.MeshBasicMaterial({ map: glassTex, toneMapped: false, alphaTest: 0.5, polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: -1 }));
  glassMesh.rotation.x = -Math.PI / 2;
  glassMesh.position.set(0, GLASS.y + 0.02, GLASS.z);
  dot.add(glassMesh);
  // The status LED (KTD2026) shines through the light guide, the frosted
  // corner of the housing (Kode's CAD's LIGHT_GUIDE and its runner): the
  // guide glows the LED's colour. No light spills from it: on the board the
  // guide carries the LED's light out, not onto the glass beside it.
  const guides = ["LIGHT_GUIDE", "LIGHT_GUIDE_RUNNER"].map((n) => dot.getObjectByName(n)).filter(Boolean);
  if (guides.length) {
    const mat = new THREE.MeshStandardMaterial({ color: "#f3f2ee", roughness: 0.55, metalness: 0, emissive: "#000000", emissiveIntensity: 0, toneMapped: false });
    for (const g of guides) g.material = mat;
    ledGuide = { mat };
  }
  // The buttons move as on the board: TOP (BUTTON_B, the blue one) and BOT
  // (BUTTON_A, the red one) go down 0.6 mm, the D-pad rocks 3° towards the
  // arm pressed. In the model's own units (metres): its scene is scaled to mm.
  const press = (names) => names.map((n) => dot.getObjectByName(n)).filter(Boolean);
  for (const [name, meshes] of [["top", press(["BUTTON_B", "BUTTON_B_INSERT"])], ["bot", press(["BUTTON_A", "BUTTON_A_INSERT"])]]) {
    if (meshes.length) keys[name] = { meshes, y: meshes.map((m) => m.position.y) };
  }
  const dpad = dot.getObjectByName("DPAD");
  if (dpad) {
    const pivot = new THREE.Group();
    dpad.parent.add(pivot);
    const c = new THREE.Box3().setFromObject(dpad).getCenter(new THREE.Vector3());
    pivot.position.copy(dpad.parent.worldToLocal(c));
    pivot.attach(dpad);
    keys.dpad = pivot;
  }
  {
    showLed(kd.led);
  }
  plugged(kd.j3());
}

/** A point of the picture (kode-dot.png's pixels) on the model, through the glass. */
function fromPicture(px, py) {
  return { x: (px - PICTURE.x - kd.W / 2) / PICTURE.pxPerMm, z: GLASS.z + (py - PICTURE.y - kd.H / 2) / PICTURE.pxPerMm };
}
function toPicture(x, z) {
  return { px: PICTURE.x + kd.W / 2 + x * PICTURE.pxPerMm, py: PICTURE.y + kd.H / 2 + (z - GLASS.z) * PICTURE.pxPerMm };
}

let lastDrawn = -1, lastDim = -1;
// The vibration motor (AW86233): the Kode Dot buzzes on the desk while it runs,
// and rings after, by how much its motor vibrates (100, all it is rated for): a tenth of a millimetre or so, a tremor.
let buzzUntil = 0, buzzMm = 0;
window.addEventListener("kd-haptic", (e) => {
  const { strength, ms } = e.detail;
  buzzMm = 0.14 * Math.sqrt(strength / 100);   // subtle: a tremor, not a jump
  buzzUntil = strength ? performance.now() + Math.max(ms, 60) : 0;
});
function buzz() {
  if (!dot) return;
  if (performance.now() < buzzUntil) {
    dot.position.set((Math.random() - 0.5) * 2 * buzzMm, dotBaseY, (Math.random() - 0.5) * 2 * buzzMm);
    dot.rotation.y = (Math.random() - 0.5) * 0.004 * buzzMm;
  } else if (dot.position.x || dot.position.z || dot.rotation.y) {
    dot.position.set(0, dotBaseY, 0);
    dot.rotation.y = 0;
  }
}

let lastFrame = 0;
function frame(t = 0) {
  const dt = lastFrame ? Math.min(0.1, (t - lastFrame) / 1000) : 0;
  lastFrame = t;
  for (const [, it] of parts) it.shape.tick?.(dt);
  buzz();
  controls.update();
  if (glassCtx && (kd.drawn !== lastDrawn || kd.dim !== lastDim)) {
    lastDrawn = kd.drawn; lastDim = kd.dim;
    // The panel's corners: as round as the real one's, 115 of its 410 px
    // (the window's picture, #glass in index.html, has the same).
    const g = glassCtx, r = 115;
    g.clearRect(0, 0, kd.W, kd.H);
    g.save();
    g.beginPath(); g.roundRect(0, 0, kd.W, kd.H, r); g.clip();
    g.drawImage(kd.canvas, 0, 0);
    if (kd.dim > 0) { g.fillStyle = `rgba(0,0,0,${kd.dim})`; g.fillRect(0, 0, kd.W, kd.H); }
    g.restore();
    glassTex.needsUpdate = true;
  }
  renderer.render(scene, camera);
}

// ---- The Maker module and the parts -----------------------------------------

async function ensureMaker(want, key = "maker") {
  want = want || ASKED !== null;
  // Out of the scene when unplugged: a hidden one would still hold the Dot up (seat()).
  if (!want) { if (maker) { maker.removeFromParent(); seat(); } return; }
  // Another module asked for: the one there goes, with its sockets.
  if (maker && makerIs !== key) {
    maker.removeFromParent();
    maker = null;
    for (const k of Object.keys(makerPins)) delete makerPins[k];
  }
  if (!maker) {
    makerIs = key;
    const m = MODULES[key];
    const [gltf, pins] = await Promise.all([
      loader.loadAsync(`models/${m.file}.glb`),
      fetch(`models/${m.file}.pins.json`).then((r) => r.json()).catch(() => ({})),
    ]);
    maker = gltf.scene;
    maker.traverse((o) => { if (o.isMesh) o.castShadow = o.receiveShadow = true; });
    // On the Dot, as Kode's CAD mounts it: its placement turned into the
    // .glb's frame, where a point (x, y, z) of the .blend is (x, z, -y), in
    // metres (the Dot's model is scaled to millimetres above it).
    const b2g = new THREE.Matrix4().set(1, 0, 0, 0, 0, 0, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1);
    const [x, y, z] = [m.x ?? [1, 0, 0], m.y ?? [0, 1, 0], m.z ?? [0, 0, 1]];
    const place = new THREE.Matrix4().set(
      x[0], y[0], z[0], m.origin[0] / 1000,
      x[1], y[1], z[1], m.origin[1] / 1000,
      x[2], y[2], z[2], m.origin[2] / 1000,
      0, 0, 0, 1);
    maker.matrixAutoUpdate = false;
    maker.matrix.copy(b2g).multiply(place).multiply(b2g.clone().invert());
    dotInner.add(maker);
    seat();
    // Each socket's mouth: its first point, in the module's frame, as it now lies.
    maker.updateMatrixWorld(true);
    for (const [name, points] of Object.entries(pins.pins ?? {})) {
      if (points?.length) makerPins[name] = new THREE.Vector3(...points[0]).applyMatrix4(maker.matrixWorld);
    }
  }
  if (!maker.parent) dotInner.add(maker);
  seat();
}

/** The Dot on the desk: on its back, or on the module on its back that holds it up. */
function seat() {
  dot.position.y = dotBaseY = 0;
  dot.updateMatrixWorld(true);
  const low = new THREE.Box3().setFromObject(dot).min.y;
  dot.position.y = dotBaseY = low < 0 ? -low : 0;
  dot.updateMatrixWorld(true);
}

const mat = (color, extra = {}) => new THREE.MeshStandardMaterial({ color, roughness: 0.6, metalness: 0.05, ...extra });
function box(w, h, d, color, at = [0, h / 2, 0]) {
  const m = new THREE.Mesh(new THREE.BoxGeometry(w, h, d), mat(color));
  m.position.set(...at); m.castShadow = m.receiveShadow = true; return m;
}
function cyl(r, h, color, at = [0, h / 2, 0], seg = 32) {
  const m = new THREE.Mesh(new THREE.CylinderGeometry(r, r, h, seg), mat(color));
  m.position.set(...at); m.castShadow = m.receiveShadow = true; return m;
}
/** A small board with its header along the back edge: what most sensor breakouts are. */
function breakout(w, d, color, n) {
  const g = new THREE.Group();
  g.add(box(w, 1.6, d, color, [0, 0.8, 0]));
  const pins = [];
  for (let i = 0; i < n; i++) {
    const x = (i - (n - 1) / 2) * 2.54;
    g.add(box(2.4, 2.5, 2.4, "#151515", [x, 2.85, -d / 2 + 2]));
    pins.push(new THREE.Vector3(x, 4.2, -d / 2 + 2));
  }
  return { g, pins };
}

/** One kind's shape: its group, where each of its pins is, and how it shows its state. */
const SHAPES = {
  robotics,
  pushbutton() {
    const g = new THREE.Group();
    g.add(box(12, 7, 12, "#1d1d1d"));
    const cap = cyl(4.2, 4, "#e23b2e", [0, 9, 0]);
    g.add(cap);
    return { g, pins: { A: new THREE.Vector3(0, 3, -6) }, hold: true,
             update: (s) => { cap.position.y = s.pressed === "true" ? 7.6 : 9; } };
  },
  potentiometer() {
    const g = new THREE.Group();
    g.add(box(16, 7, 16, "#2a5db0"));
    const knob = new THREE.Group();
    knob.add(cyl(7, 10, "#e9e9e9", [0, 5, 0]));
    knob.add(box(1.4, 1, 5, "#ff5a5f", [0, 10.5, -3.5]));
    knob.position.y = 7;
    g.add(knob);
    return { g, pins: { W: new THREE.Vector3(0, 3, -8) },
             update: (s) => { knob.rotation.y = THREE.MathUtils.degToRad(135 - 2.7 * Number(s.position ?? 50)); } };
  },
  ntc_thermistor() {
    const g = new THREE.Group();
    g.add(cyl(2.2, 3, "#2b2b2b", [0, 1.5, 0]));
    const bead = new THREE.Mesh(new THREE.SphereGeometry(3, 24, 16), mat("#3a3530"));
    bead.position.y = 5; g.add(bead);
    return { g, pins: { OUT: new THREE.Vector3(0, 1, -2) } };
  },
  sht31() { const b = breakout(14, 11, "#1e6b3a", 4); return { g: b.g, pins: { SCL: b.pins[1], SDA: b.pins[2] } }; },
  tmp123() { const b = breakout(14, 11, "#5a2b8a", 4); return { g: b.g, pins: { CS: b.pins[0], SCK: b.pins[1], SO: b.pins[2] } }; },
  dht22() {
    const g = new THREE.Group();
    g.add(box(15, 20, 7.5, "#f2f2f2", [0, 10, 0]));
    for (let i = 0; i < 4; i++) for (let j = 0; j < 5; j++) g.add(box(2.2, 2.4, 0.4, "#c8c8c8", [-4.5 + i * 3, 4 + j * 3, 3.9]));
    return { g, pins: { DATA: new THREE.Vector3(-1.3, 1, -3.7) } };
  },
  mhz19b() {
    const b = breakout(33, 20, "#1b4fa0", 5);
    b.g.add(box(26, 9, 14, "#d8b245", [0, 6, 2]));
    return { g: b.g, pins: { TX: b.pins[1], RX: b.pins[2] } };
  },
  ky040() {
    const b = breakout(26, 19, "#1b4fa0", 5);
    const knob = new THREE.Group();
    knob.add(cyl(6, 14, "#9aa0a6", [0, 7, 0], 20));
    knob.position.set(0, 1.6, 2);
    b.g.add(box(12, 6, 12, "#7b7b7b", [0, 4.6, 2]), knob);
    return { g: b.g, pins: { CLK: b.pins[0], DT: b.pins[1], SW: b.pins[2] }, hold: true,
             update: (s) => { knob.rotation.y = -Number(s.position ?? 0) * (Math.PI / 10); knob.position.y = s.pressed === "true" ? 0.6 : 1.6; } };
  },
  sg90() {
    const sv = servoModel();
    return { g: sv.g, pins: { SIG: sv.cable }, ready: sv.ready, tick: sv.tick,
             update: (st) => { if (st.angle !== undefined) sv.turn(Number(st.angle)); } };
  },
  ssd1306() {
    const b = breakout(27, 27, "#1b4fa0", 4);
    b.g.add(box(26, 1.2, 15, "#050505", [0, 2.2, 2.5]));
    const c = document.createElement("canvas"); c.width = 128; c.height = 64;
    const tex = new THREE.CanvasTexture(c); tex.magFilter = THREE.NearestFilter; tex.colorSpace = THREE.SRGBColorSpace;
    const screen = new THREE.Mesh(new THREE.PlaneGeometry(22, 11), new THREE.MeshBasicMaterial({ map: tex, toneMapped: false }));
    screen.rotation.x = -Math.PI / 2; screen.position.set(0, 2.85, 2.5);
    b.g.add(screen);
    return { g: b.g, pins: { SCL: b.pins[2], SDA: b.pins[3] }, render: (hex) => oled(c, tex, hex) };
  },
  ws2812() {
    const g = new THREE.Group();
    g.add(box(80, 1.2, 10, "#f2f2f2", [0, 0.6, 0]));
    const leds = [];
    for (let i = 0; i < 8; i++) {
      const m = new THREE.Mesh(new THREE.BoxGeometry(5, 1.6, 5), mat("#fffaf0", { emissive: "#000000" }));
      m.position.set(-35 + i * 10, 2, 0); g.add(m); leds.push(m);
    }
    return { g, pins: { DIN: new THREE.Vector3(-40, 1.5, 0) },
             update: (s) => leds.forEach((m, i) => { const c = s[String(i)] ?? "#000000"; m.material.emissive.set(c); m.material.emissiveIntensity = c === "#000000" ? 0 : 2.5; }) };
  },
  led() {
    const g = new THREE.Group();
    g.add(cyl(0.3, 10, "#c9c9c9", [-1.3, 5, 0], 8), cyl(0.3, 10, "#c9c9c9", [1.3, 5, 0], 8));
    const glass = new THREE.MeshStandardMaterial({ color: "#c0262c", emissive: "#ff2a2a", emissiveIntensity: 0, roughness: 0.25, transparent: true, opacity: 0.9 });
    const bulb = new THREE.Mesh(new THREE.CylinderGeometry(2.5, 2.5, 5, 24), glass);
    bulb.position.y = 12.5;
    const dome = new THREE.Mesh(new THREE.SphereGeometry(2.5, 24, 12, 0, Math.PI * 2, 0, Math.PI / 2), glass);
    dome.position.y = 15;
    const halo = new THREE.PointLight("#ff3030", 0, 60, 2);
    halo.position.y = 16;
    g.add(bulb, dome, halo);
    return { g, pins: { A: new THREE.Vector3(-1.3, 0.5, 0) },
             update: (s) => { const b = Number(s.brightness ?? 0); glass.emissiveIntensity = 4 * b; halo.intensity = 600 * b; } };
  },
};

// ---- The Robotics module's motors ------------------------------------------------
//
// Two of Kode's DC motors with their wheels, Kode's CAD's models
// (products/kode-dc-motor, props/tt-wheel), laid either side of the Kode Dot
// as on a little robot's chassis: their shafts across, in line with the
// module's back edge, the wheels outward on the mat, the motors alongside the
// Dot. Their shaft comes out on both sides, so both lie label up, each with
// its wheel on the end that faces out. All of it fits on the A4 mat. Motor A is on J501 (AOUT1, AOUT2), on the
// module's right as it lies; B on J502, on its left. Each wheel turns at the
// rpm the part works out (parts/at8833), forward clockwise as seen from its
// own side.

/**
 * The motor's frame (glTF, metres): the shaft along Y, the can towards +Z.
 * Its gearbox stands from `far` to 0 on the shaft; the collar round the shaft
 * at 0 stands `collar` over it, and the wheel's hub stops there.
 */
const MOTOR = { wheelR: 0.06892 / 2, clear: 0.004, collar: 0.0012, far: -0.0188 };
let motorModels = null;
function motorLoad() {
  motorModels ||= Promise.all([
    loader.loadAsync("models/kode-dc-motor.glb"), loader.loadAsync("models/tt-wheel.glb"),
    fetch("models/kode-dc-motor.pins.json").then((r) => r.json()), fetch("models/tt-wheel.pins.json").then((r) => r.json()),
  ]);
  return motorModels;
}

let servoModels = null;
function servoLoad() {
  servoModels ||= Promise.all([loader.loadAsync("models/kode-servo.glb"), fetch("models/kode-servo.pins.json").then((r) => r.json())]);
  return servoModels;
}

/**
 * Kode's micro servo, Kode's CAD's (products/kode-servo), in mm: its output shaft on the group's Y axis, its bottom on the mat, the end
 * its cable leaves by towards +Z. The model has no horn: a white cross horn,
 * a micro servo's own, goes on the spline and turns.
 * `cable` is where its cable ends, cut short, and `wires` its three wires'
 * materials, brown, red and orange: known once `ready`.
 */
function servoModel() {
  const g = new THREE.Group();
  const horn = new THREE.Group();
  const white = "#EDEBE6";   // the K002's servo_brazo
  horn.add(cyl(3.6, 4.2, white, [0, -1.2, 0]));
  horn.add(box(32, 1.6, 4.6, white, [0, 0.9, 0]));
  horn.add(box(4.6, 1.6, 21, white, [0, 0.9, 0]));
  const cable = new THREE.Vector3(0, 6, 9.1);
  const wires = [];
  const ready = servoLoad().then(([model, pins]) => {
    const m = model.scene.clone(true);
    m.traverse((o) => { if (o.isMesh) o.castShadow = o.receiveShadow = true; });
    const top = new THREE.Vector3(...pins.pins.SHAFT_TOP[0]);
    m.position.set(-top.x, 0, -top.z);
    const inner = new THREE.Group();
    inner.add(m);
    inner.scale.setScalar(1000);
    g.add(inner);
    horn.position.y = top.y * 1000;
    g.add(horn);
    wires.push(...["BROWN", "RED", "ORANGE"].map((c) => m.getObjectByName(`EXIT_WIRE_${c}`).material));
    cable.set(...pins.pins.CABLE[0]).sub(new THREE.Vector3(top.x, 0, top.z)).multiplyScalar(1000);
  });
  // 0 degrees with the long arm across, 90 along the servo. The part's angle
  // comes every 0.2 s (the bridge's poll): the horn goes from where it is to
  // each new one over the time that one took to come, so it turns on
  // smoothly, a poll behind the part.
  let shown = 90, from = 90, want = 90, t = 0, span = 0, last = null;
  const turn = (deg) => {
    if (deg === want) return;
    const now = performance.now() / 1000;
    span = last === null ? 0 : Math.min(Math.max(now - last, 0.05), 0.4);
    last = now;
    from = shown; want = deg; t = 0;
  };
  const tick = (dt) => {
    t += dt;
    shown = span > 0 && t < span ? from + (want - from) * (t / span) : want;
    horn.rotation.y = THREE.MathUtils.degToRad(shown);
  };
  tick(0);
  return { g, horn, cable, wires, ready, turn, tick };
}

function robotics() {
  const g = new THREE.Group();
  // Each shaft this far from the middle: the gearbox (23.3 mm from the shaft
  // inward) clear of the Kode Dot's side.
  const dotHalf = dot ? new THREE.Box3().setFromObject(dot).getSize(new THREE.Vector3()).x / 2000 : 0.03;
  const halfGap = dotHalf + 0.0233 + MOTOR.clear;
  const motors = [];   // [A, B]: { holder, spin, tabs: {A, B}, wires: {A, B} }
  const ready = motorLoad().then(([motor, wheel, mpins, wpins]) => {
    // A on the right (+X), B on the left: the same way up, +Y to the right.
    for (const side of [1, -1]) {
      const m = motor.scene.clone(true);
      m.traverse((o) => { if (o.isMesh) o.castShadow = o.receiveShadow = true; });
      const holder = new THREE.Group();
      holder.add(m);
      holder.rotation.z = -Math.PI / 2;
      // The gearbox's outward face as far from the middle on both sides.
      const face = side > 0 ? 0 : MOTOR.far;
      holder.position.set(side * halfGap - face, MOTOR.wheelR, 0);
      // The wheel on the shaft's outward end, its hub against the gearbox.
      const spin = new THREE.Group();
      const w = wheel.scene.clone(true);
      w.traverse((o) => { if (o.isMesh) o.castShadow = o.receiveShadow = true; });
      const seat = new THREE.Group();
      seat.add(w);
      w.position.set(...wpins.pins.BORE_INNER[0].map((v) => -v));
      if (side < 0) seat.rotation.z = Math.PI;
      seat.position.y = face + side * MOTOR.collar;
      spin.add(seat);
      // The white output shaft, through the gearbox on the same axis, turns
      // with the wheel.
      const shaft = m.getObjectByName("SHAFT");
      if (shaft) spin.add(shaft);
      holder.add(spin);
      const tabs = Object.fromEntries(["A", "B"].map((k) => [k, new THREE.Vector3(...mpins.pins[k][0])]));
      const leads = { A: m.getObjectByName("LEAD_A_RED").material, B: m.getObjectByName("LEAD_B_BLACK").material };
      motors.push({ holder, spin, tabs, wires: leads });
      g.add(holder);
    }
    g.scale.setScalar(1000);
    return motors;
  });
  // The servo on J402, behind the module, its cable's end towards it.
  const servo = servoModel();
  servo.g.position.set(0, 0, -30);
  const top = new THREE.Group();   // in mm, beside g (which is in metres)
  top.add(g, servo.g);
  const all = Promise.all([ready, servo.ready]).then(() => motors);
  const rpm = [0, 0];
  return {
    g: top, pins: {}, ready: all, motors, servo,
    update: (s) => {
      rpm[0] = Number(s.a_rpm ?? 0); rpm[1] = Number(s.b_rpm ?? 0);
      if (s.servo_angle !== undefined) servo.turn(Number(s.servo_angle));
    },
    tick: (dt) => {
      motors.forEach((m, i) => { m.spin.rotation.y -= (rpm[i] / 60) * 2 * Math.PI * dt; });
      servo.tick(dt);
    },
  };
}

/**
 * The motors' leads: from each screw terminal of the module (J501 for A, J502
 * for B; pin 1, OUT1, on the board's left end, as its netlist has it) to the
 * motor's own two wires, cut short behind it: OUT1 on the red, OUT2 on the
 * black, which go on as they are, side by side.
 */
function motorLeads(it) {
  if (!maker || !it.shape.motors?.length) return;
  maker.updateMatrixWorld(true);
  const toMaker = maker.matrixWorld.clone().invert();
  it.shape.motors.forEach((m, i) => {
    const node = maker.getObjectByName(i === 0 ? "BOARD_J501" : "BOARD_J502");
    if (!node) return;
    // The terminal's box in the module's own frame: its two screws along X.
    const box = new THREE.Box3();
    node.traverse((o) => {
      if (!o.isMesh) return;
      o.geometry.computeBoundingBox();
      box.union(o.geometry.boundingBox.clone().applyMatrix4(toMaker.clone().multiply(o.matrixWorld)));
    });
    const c = box.getCenter(new THREE.Vector3());
    const pitch = 0.00381 / 2;   // 3.81 mm between its screws
    [["A", -pitch], ["B", pitch]].forEach(([tab, dx]) => {
      const end = new THREE.Vector3(c.x + dx, box.max.y, c.z).applyMatrix4(maker.matrixWorld);
      const a = m.tabs[tab].clone().applyMatrix4(m.holder.matrixWorld);
      const curve = new THREE.CatmullRomCurve3([
        a, a.clone().add(new THREE.Vector3(0, 0.5, 6)), a.clone().add(new THREE.Vector3(0, 14, 9)),
        new THREE.Vector3((a.x + end.x) / 2, Math.max(a.y, end.y) + 10, (a.z + end.z) / 2),
        end.clone().add(new THREE.Vector3(0, 6, 0)), end,
      ]);
      const tube = new THREE.Mesh(new THREE.TubeGeometry(curve, 64, 0.6, 10), m.wires[tab]);
      tube.castShadow = true;
      wires.add(tube);
    });
  });
}

/**
 * The servo's cable: from where the servo's own ends to J402, a black Dupont on
 * its three pins. The silkscreen reads GND, 5V, GPIO11 from the back of the
 * module: brown on GND, red on 5 V, orange on the signal.
 */
function servoLead(it) {
  const sv = it.shape.servo;
  const node = maker?.getObjectByName("BOARD_J402");
  if (!sv?.wires.length || !node) return;
  maker.updateMatrixWorld(true);
  const toMaker = maker.matrixWorld.clone().invert();
  const box3 = new THREE.Box3();
  node.traverse((o) => {
    if (!o.isMesh) return;
    o.geometry.computeBoundingBox();
    box3.union(o.geometry.boundingBox.clone().applyMatrix4(toMaker.clone().multiply(o.matrixWorld)));
  });
  const c = box3.getCenter(new THREE.Vector3()), size = box3.getSize(new THREE.Vector3());
  // Its three pins along its long side, 2.54 mm apart, GND at the back.
  const along = size.z >= size.x ? new THREE.Vector3(0, 0, 1) : new THREE.Vector3(1, 0, 0);
  const pitch = 0.00254;
  // A vertical header, its pins 6 mm over its plastic: the housing goes down
  // over them to the plastic and stands 6 mm over their tips.
  const housing = new THREE.Mesh(new THREE.BoxGeometry(0.0026, 0.012, 0.0078), mat("#141414", { roughness: 0.5 }));
  housing.position.set(c.x, box3.max.y, c.z);
  if (along.x) housing.rotation.y = Math.PI / 2;
  housing.applyMatrix4(maker.matrixWorld);
  housing.castShadow = true;
  wires.add(housing);
  const exit = sv.cable.clone().applyMatrix4(sv.g.matrixWorld);
  [-1, 0, 1].forEach((k, i) => {
    const end = c.clone().addScaledVector(along, k * pitch).setY(box3.max.y + 0.006).applyMatrix4(maker.matrixWorld);
    const a = exit.clone().add(new THREE.Vector3(k * 1.1, 0, 0));
    const curve = new THREE.CatmullRomCurve3([
      a, a.clone().add(new THREE.Vector3(0, 0.5, 6)),
      new THREE.Vector3((a.x + end.x) / 2 + k * 1.1, Math.max(a.y, end.y) + 8, (a.z + end.z) / 2),
      end.clone().add(new THREE.Vector3(0, 6, 0)), end,
    ]);
    const tube = new THREE.Mesh(new THREE.TubeGeometry(curve, 40, 0.5, 10), sv.wires[i]);
    tube.castShadow = true;
    wires.add(tube);
  });
}

function oled(c, tex, hex) {
  const g = c.getContext("2d"), img = g.createImageData(128, 64);
  for (let y = 0; y < 64; y++) for (let x = 0; x < 128; x++) {
    const byte = parseInt(hex.substr((y * 16 + (x >> 3)) * 2, 2), 16) || 0;
    const on = (byte >> (7 - (x & 7))) & 1, o = (y * 128 + x) * 4;
    img.data[o] = on ? 140 : 4; img.data[o + 1] = on ? 210 : 6; img.data[o + 2] = on ? 255 : 10; img.data[o + 3] = 255;
  }
  g.putImageData(img, 0, 0);
  tex.needsUpdate = true;
}

/** A name tag over a part, with what it shows. */
function tag(text) {
  const c = document.createElement("canvas"); c.width = 768; c.height = 96;
  const tex = new THREE.CanvasTexture(c); tex.colorSpace = THREE.SRGBColorSpace;
  const s = new THREE.Sprite(new THREE.SpriteMaterial({ map: tex, depthTest: false, transparent: true }));
  s.scale.set(72, 9, 1); s.renderOrder = 10;
  s.userData.say = (t) => {
    const g = c.getContext("2d");
    g.clearRect(0, 0, 768, 96);
    g.font = "600 40px ui-sans-serif, system-ui";
    const w = Math.min(756, g.measureText(t).width + 36);
    g.fillStyle = "rgba(20,21,24,0.82)"; g.beginPath(); g.roundRect((768 - w) / 2, 14, w, 68, 18); g.fill();
    g.fillStyle = "#f3f1ea"; g.textAlign = "center"; g.textBaseline = "middle"; g.fillText(t, 384, 49);
    tex.needsUpdate = true;
  };
  s.userData.say(text);
  return s;
}

/** What a part's tag says: its name, and what it measures or shows. */
function said(name, kind, s) {
  const n = (k, unit, d = 1) => (s[k] !== undefined ? `${Number(s[k]).toFixed(d)}${unit}` : null);
  const bits = {
    potentiometer: [n("position", " %", 0)], ntc_thermistor: [n("temperature", " °C")],
    sht31: [n("temperature", " °C"), n("humidity", " %", 0)], dht22: [n("temperature", " °C"), n("humidity", " %", 0)],
    tmp123: [n("temperature", " °C")], mhz19b: [n("co2", " ppm", 0)], sg90: [n("angle", "°", 0)],
    robotics: [s.a ? `A ${n("a_rpm", "", 0)} · B ${n("b_rpm", " rpm", 0)}` : null,
               s.servo === "holding" ? `servo ${n("servo_angle", "°", 0)}` : null],
    led: [s.on === "true" ? "on" : s.on === "false" ? "off" : null],
  }[kind] ?? [];
  return [name, ...bits.filter(Boolean)].join(" · ");
}

/** J3 as it is now, on the bench: parts come and go, wires follow. */
async function plugged(list) {
  if (!dot) return;
  if (!SHOW_J3) list = [];
  await ensureMaker(list.length > 0, moduleFor(list));
  const want = new Set(list.map((p) => p.name));
  for (const [name, p] of parts) if (!want.has(name)) { scene.remove(p.group); parts.delete(name); }
  // Where a part with no "at" goes: an arc beyond the Maker, facing the Dot.
  const loose = list.filter((p) => !p.at && p.kind !== "robotics");
  list.forEach((p) => {
    let it = parts.get(p.name);
    if (!it || it.kind !== p.kind) {
      if (it) scene.remove(it.group);
      // The kind comes from the bridge: only a shape of this table is called.
      const make = Object.hasOwn(SHAPES, p.kind) ? SHAPES[p.kind] : null;
      if (typeof make !== "function") return;
      const shape = make();
      const group = new THREE.Group();
      group.add(shape.g);
      group.traverse((o) => { o.userData.part = p.name; });
      const label = tag(p.name);
      group.add(label);
      label.position.y = new THREE.Box3().setFromObject(shape.g).max.y + 9;
      it = { group, kind: p.kind, shape, label, state: kd.state(p.name) };
      parts.set(p.name, it);
      scene.add(group);
      // A part made of models: once they are in, its wires and the view again.
      shape.ready?.then(() => {
        if (parts.get(p.name) !== it) return;
        label.position.y = new THREE.Box3().setFromObject(shape.g).max.y + 9;
        group.updateMatrixWorld(true);
        rewire();
        frameBench();
      });
    }
    if (p.at) it.group.position.set(...p.at);
    else if (p.kind === "robotics") {
      // Its motors' frame starts at the module's back edge, the middle of it.
      const b = maker?.parent ? new THREE.Box3().setFromObject(maker) : null;
      it.group.position.set(b ? (b.min.x + b.max.x) / 2 : 0, 0, b ? b.min.z : -60);
    } else {
      const i = loose.indexOf(p), n = loose.length;
      const a = n === 1 ? 0 : (-0.55 + (1.1 * i) / (n - 1)) * Math.PI / 2;
      const r = 95;
      it.group.position.set(Math.sin(a) * r, 0, (maker?.parent ? new THREE.Box3().setFromObject(maker).getCenter(new THREE.Vector3()).z : -60) - 15 - Math.cos(a) * r * 0.55);
    }
    it.group.rotation.y = THREE.MathUtils.degToRad(p.rotate ?? 0);
    it.group.updateMatrixWorld(true);
    it.pins = p.pins;
    it.shape.update?.(it.state);
    it.label.userData.say(said(p.name, p.kind, it.state));
  });
  rewire();
  frameBench();
}

/**
 * The mat under the Kode Dot and all that lies on J3, as a person would lay
 * them on it, and the camera on the lot, until the person turns the desk.
 */
function frameBench() {
  if (!parts.size) {
    // The Kode Dot alone, in the middle of its mat.
    matGroup.position.set(MAT.at[0], 0, MAT.at[1]);
    if (!framedByHand) { camera.position.set(0, 300, 270); controls.target.set(0, 0, 5); controls.update(); }
    return;
  }
  const box = new THREE.Box3().setFromObject(dot);
  // The module is the Dot's child: its box is in the Dot's.
  for (const [, it] of parts) box.union(new THREE.Box3().setFromObject(it.shape.g));   // world already
  const c = box.getCenter(new THREE.Vector3());
  // The mat's middle on the lot's, but never so far that the Dot leaves it.
  const half = { x: MAT.w / 2 - 15, z: MAT.d / 2 - 12 };
  const db = new THREE.Box3().setFromObject(dot);
  const cx = THREE.MathUtils.clamp(c.x, db.max.x - half.x, db.min.x + half.x);
  const cz = THREE.MathUtils.clamp(c.z, db.max.z - half.z, db.min.z + half.z);
  matGroup.position.set(cx, 0, cz);
  if (framedByHand) return;
  // Far enough back that the lot fits, looking down at it as at a desk.
  const size = box.getSize(new THREE.Vector3());
  const reach = Math.max(size.x / camera.aspect, size.z * 1.3, 90);
  controls.target.set(c.x, 0, c.z);
  camera.position.set(c.x, reach * 1.55, c.z + reach * 1.2);
  controls.update();
}

/** A wire from each pin of each part to its socket on the Maker. */
function rewire() {
  scene.remove(wires);
  wires = new THREE.Group();
  let i = 0;
  for (const [, it] of parts) {
    motorLeads(it);
    servoLead(it);
    for (const [pin, pos] of Object.entries(it.pins ?? {})) {
      const local = it.shape.pins[pin];
      const gpio = kd.gpioOf ? kd.gpioOf(pos) : null;
      const end = makerPins[`GPIO${gpio}`];
      if (!local || !end) continue;
      const a = local.clone().applyMatrix4(it.group.matrixWorld);
      const lift = 14 + (i % 4) * 3;
      const curve = new THREE.CatmullRomCurve3([
        a, a.clone().add(new THREE.Vector3(0, lift, 0)),
        new THREE.Vector3((a.x + end.x) / 2, Math.max(a.y, end.y) + lift + 8, (a.z + end.z) / 2),
        end.clone().add(new THREE.Vector3(0, lift * 0.7, 0)), end,
      ]);
      const tube = new THREE.Mesh(new THREE.TubeGeometry(curve, 48, 0.55, 8), mat(COLORS[i % COLORS.length], { roughness: 0.4 }));
      tube.castShadow = true;
      wires.add(tube);
      i++;
    }
  }
  scene.add(wires);
}

// ---- Hands --------------------------------------------------------------------

const ray = new THREE.Raycaster();
let held = null;   // { kind: "touch" | "button" | "part", name?, up?, at }
// A press on a part lasts at least this long, as a finger's does: an app that
// reads its pin every few tens of milliseconds would miss a click's.
const MIN_PART_PRESS_MS = 200;

function hit(e) {
  const r = renderer.domElement.getBoundingClientRect();
  const p = new THREE.Vector2(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(p, camera);
  const targets = [dot, ...[...parts.values()].map((x) => x.group)].filter(Boolean);
  const first = ray.intersectObjects(targets, true).find((h) => !h.object.isSprite && h.object !== glassMesh) ?? null;
  // The panel lies under the cover glass: a finger through the glass is on it.
  const glass = glassMesh ? ray.intersectObject(glassMesh)[0] : null;
  if (glass && (!first || first.object.name.startsWith("DISPLAY_") || glass.distance <= first.distance + 3)) return glass;
  return first;
}

function down(e) {
  const h = hit(e);
  if (!h) return;
  if (h.object === glassMesh && h.uv) {
    held = { kind: "touch" };
    kd.touch(true, h.uv.x * kd.W, (1 - h.uv.y) * kd.H);
  } else if (h.object.userData.part) {
    const name = h.object.userData.part, it = parts.get(name);
    select(name);
    e.stopImmediatePropagation();   // a click on a part opens it; it does not turn the desk
    if (it?.shape.hold) {
      const k = kd.kinds().find((x) => x.id === it.kind);
      const hold = k?.controls.find((c) => c.hold);
      if (hold) { kd.part(name, hold.down); held = { kind: "part", name, up: hold.up }; }
    }
  } else {
    // the Dot's body: one of its buttons, where the picture has them
    const local = dot.worldToLocal(h.point.clone());
    const { px, py } = toPicture(local.x, local.z);
    for (const el of document.querySelectorAll("[data-btn]")) {
      const l = parseFloat(el.style.left), t = parseFloat(el.style.top), w = parseFloat(el.style.width), hh = parseFloat(el.style.height);
      if (px >= l && px <= l + w && py >= t && py <= t + hh) { kd.button(el.dataset.btn, true); held = { kind: "button", name: el.dataset.btn }; break; }
    }
  }
  if (held) {
    held.at = performance.now();
    e.stopImmediatePropagation();
    controls.enabled = false;
    renderer.domElement.setPointerCapture(e.pointerId);
  }
}

function move(e) {
  if (held?.kind !== "touch") return;
  const h = hit(e);
  if (h?.object === glassMesh && h.uv) kd.touch(true, h.uv.x * kd.W, (1 - h.uv.y) * kd.H);
}

function up(e) {
  if (!held) return;
  if (held.kind === "touch") {
    const h = hit(e);
    const at = h?.object === glassMesh && h.uv ? [h.uv.x * kd.W, (1 - h.uv.y) * kd.H] : [kd.W / 2, kd.H / 2];
    setTimeout(() => kd.touch(false, ...at), 80);
  } else if (held.kind === "button") kd.button(held.name, false);
  else if (held.kind === "part") {
    const { name, up: input } = held;
    setTimeout(() => kd.part(name, input), Math.max(0, MIN_PART_PRESS_MS - (performance.now() - held.at)));
  }
  held = null;
  controls.enabled = true;
}

// The part last pressed: its controls, over the bench.
function select(name) {
  const it = parts.get(name), box = document.getElementById("benchpart");
  const k = it && kd.kinds().find((x) => x.id === it.kind);
  box.replaceChildren();
  if (!k) { box.hidden = true; return; }
  const title = document.createElement("div");
  title.className = "row";
  title.innerHTML = `<b></b><span class="muted"></span><span style="flex:1"></span><button title="Close">✕</button>`;
  title.querySelector("b").textContent = name;
  title.querySelector(".muted").textContent = k.label;
  title.querySelector("button").onclick = () => { box.hidden = true; };
  box.append(title);
  for (const c of k.controls) {
    if (c.set) {
      const row = document.createElement("div"); row.className = "row";
      const l = document.createElement("span"); l.className = "muted"; l.textContent = c.label;
      const r = document.createElement("input");
      Object.assign(r, { type: "range", min: c.min, max: c.max, step: c.step, value: it.state[c.set] ?? c.start });
      const v = document.createElement("span"); v.className = "v"; v.textContent = r.value;
      r.oninput = () => { v.textContent = r.value; kd.part(name, `set:${c.set}=${r.value}`); };
      row.append(l, r, v); box.append(row);
    } else if (c.tap) {
      const b = document.createElement("button"); b.textContent = c.tap; b.onclick = () => kd.part(name, c.input);
      box.append(b);
    }
  }
  const hint = document.createElement("div");
  hint.className = "muted";
  hint.textContent = it.shape.hold ? "Press it on the bench to hold it down." : k.controls.length ? "" : "It shows what the Kode Dot does to it.";
  box.append(hint);
  box.hidden = false;
}

// ---- The window's news ------------------------------------------------------

window.addEventListener("kd-j3", (e) => { if (started) plugged(e.detail); });
window.addEventListener("kd-part", (e) => {
  const it = parts.get(e.detail.name);
  if (!it) return;
  it.state = e.detail.state;
  it.shape.update?.(it.state);
  it.label.userData.say(said(e.detail.name, it.kind, it.state));
});
window.addEventListener("kd-render", (e) => parts.get(e.detail.name)?.shape.render?.(e.detail.hex));
window.addEventListener("kd-led", (e) => showLed(e.detail));
const keys = {};          // the model's buttons, found when it loads
const held_ = new Set();  // the buttons down now
const TRAVEL_M = 0.0006, ROCK = THREE.MathUtils.degToRad(3);
window.addEventListener("kd-button", (e) => {
  const { name, down } = e.detail;
  if (down) held_.add(name); else held_.delete(name);
  const k = keys[name];
  if (k?.meshes) k.meshes.forEach((m, i) => { m.position.y = k.y[i] - (down ? TRAVEL_M : 0); });
  if (keys.dpad && ["up", "down", "left", "right"].includes(name)) {
    keys.dpad.rotation.x = (held_.has("down") ? ROCK : 0) - (held_.has("up") ? ROCK : 0);
    keys.dpad.rotation.z = (held_.has("left") ? ROCK : 0) - (held_.has("right") ? ROCK : 0);
  }
});
/** The status LED's colour on its light guide; the last one when the model loads. */
function showLed([r, g, b]) {
  if (!ledGuide) return;
  const m = Math.max(r, g, b);
  const k = (m / 24000) ** 0.4;   // microamperes; an eye sees 5 mA as well over a fifth of 24
  if (m) {
    ledGuide.mat.emissive.setRGB(r / m, g / m, b / m);
  }
  // Lit, the frosted plastic is the LED's colour, its own white giving way.
  ledGuide.mat.color.set(m ? "#1c1c1c" : "#f3f2ee");
  ledGuide.mat.emissiveIntensity = k;   // above 1 a channel clips, and orange turns yellow
}

// The view: the bench in 3D (by default, as the projects' Simulate) or the
// Kode Dot alone, flat (the picture).
const v3 = document.getElementById("view3d"), v2 = document.getElementById("view2d");
function show(on) {
  document.documentElement.classList.toggle("bench", on);
  v3.classList.toggle("on", on);
  v2.classList.toggle("on", !on);
  if (on) { start(); fit(); }
  try { localStorage.setItem("kode-emu-view", on ? "bench" : "dot"); } catch { /* a private window */ }
}
v3.onclick = () => show(true);
v2.onclick = () => show(false);
let wanted = null;
try { wanted = localStorage.getItem("kode-emu-view"); } catch { /* a private window */ }
const asked = new URLSearchParams(location.search).get("view");
show(!document.documentElement.classList.contains("embed") && (asked ? asked === "bench" : wanted !== "dot"));

// Off or crashed: said over the bench too, with the way back on.
const stateBox = document.getElementById("benchstate");
stateBox.querySelector("button").onclick = () => kd.power();
window.addEventListener("kd-state", (e) => {
  const s = e.detail.state;
  stateBox.querySelector("span").textContent = { off: "The Kode Dot is off.", crashed: "The firmware crashed.", busy: "Every simulator is in use." }[s] ?? "";
  stateBox.querySelector("button").hidden = s === "busy";
  stateBox.classList.toggle("show", s !== "running" && s !== "starting");
});
