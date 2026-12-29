// The stage: the light, the table with Kode's mat on it, and the camera.
// Everything on it is in millimetres, y up, z towards the person.

import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";

/** Opened by kode-emu for its pictures alone (window.rs): drawn when one is asked for, and not all the time. */
const UNSEEN = new URLSearchParams(location.search).has("unseen");
const MAT = { w: 300, d: 220, r: 9, thick: 2 };

export class Stage {
  constructor(host) {
    this.host = host;
    this.before = [];   // called right before each picture
    this.moving = [];   // called with the seconds since the last picture
    // Logarithmic depth: the glass, its print and the panel lie hundredths of a millimetre apart.
    const r = this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, logarithmicDepthBuffer: true, powerPreference: "high-performance" });
    r.setPixelRatio(Math.min(devicePixelRatio, 2));
    r.shadowMap.enabled = true;
    r.shadowMap.type = THREE.PCFShadowMap;
    r.toneMapping = THREE.NeutralToneMapping;   // it keeps a product's colours as they are
    host.append(r.domElement);

    const scene = this.scene = new THREE.Scene();
    scene.environment = new THREE.PMREMGenerator(r).fromScene(new RoomEnvironment(), 0.04).texture;
    scene.environmentIntensity = 0.55;
    const sun = new THREE.DirectionalLight("#fff6e8", 1.15);
    sun.position.set(-170, 380, 210);
    sun.castShadow = true;
    sun.shadow.mapSize.set(2048, 2048);
    Object.assign(sun.shadow.camera, { left: -300, right: 300, top: 300, bottom: -300, near: 10, far: 1000 });
    sun.shadow.normalBias = 0.5;
    sun.shadow.radius = 5;
    // Light back off a warm room: without it a yellow side in the shade goes olive.
    const back = new THREE.DirectionalLight("#fff1dd", 0.6);
    back.position.set(260, 150, -300);
    scene.add(sun, back, new THREE.HemisphereLight("#ffffff", "#f0dcc4", 0.45));

    // The table is the window's own background: only the shadows are drawn on it.
    const floor = new THREE.Mesh(new THREE.PlaneGeometry(4000, 4000), new THREE.ShadowMaterial({ opacity: 0.2 }));
    floor.rotation.x = -Math.PI / 2;
    floor.position.y = -MAT.thick;
    floor.receiveShadow = true;
    scene.add(floor, this.mat = mat(r.capabilities.getMaxAnisotropy()));

    this.camera = new THREE.PerspectiveCamera(32, 1, 5, 5000);
    const c = this.controls = new OrbitControls(this.camera, r.domElement);
    Object.assign(c, { enableDamping: true, dampingFactor: 0.09, maxPolarAngle: Math.PI * 0.495, minDistance: 70, maxDistance: 1300, zoomToCursor: true });
    c.addEventListener("start", () => { this.flight = null; this.byHand = true; });

    new ResizeObserver(() => this.fit()).observe(host);
    this.fit();
    let last = 0;
    r.setAnimationLoop((now) => {
      const dt = Math.min(0.1, (now - last) / 1000);
      last = now;
      this.fly(dt);
      c.update();
      for (const f of this.moving) f(dt);
      if (!UNSEEN) this.draw();
    });
  }

  draw() {
    for (const f of this.before) f();
    this.renderer.render(this.scene, this.camera);
  }

  fit() {
    const w = this.host.clientWidth || 1, h = this.host.clientHeight || 1;
    this.renderer.setSize(w, h, false);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    if (this.looked && !this.byHand) this.look(...this.looked, true);
  }

  /** The camera on @box, from @from (a direction); at once, or flying there. */
  look(box, from, now = false) {
    this.looked = [box, from];
    this.byHand = false;
    const dir = from.clone().normalize(), to = box.getCenter(new THREE.Vector3());
    // As far as it takes for the box's corners to be in the picture.
    const right = new THREE.Vector3(0, 1, 0).cross(dir).normalize(), up = dir.clone().cross(right);
    const tan = Math.tan(this.camera.fov * Math.PI / 360);
    let far = 60;
    for (let i = 0; i < 8; i++) {
      const p = new THREE.Vector3(i & 1 ? box.max.x : box.min.x, i & 2 ? box.max.y : box.min.y, i & 4 ? box.max.z : box.min.z).sub(to);
      const x = Math.abs(p.dot(right)) / (tan * this.camera.aspect * 0.84), y = Math.abs(p.dot(up)) / (tan * 0.72);
      far = Math.max(far, p.dot(dir) + Math.max(x, y));
    }
    // A little up in the picture: the dock is at the bottom.
    to.addScaledVector(up, -far * tan * 0.1);
    far *= 0.92;   // the corners of a box are mostly air
    const at = to.clone().addScaledVector(dir, far);
    if (now) { this.camera.position.copy(at); this.controls.target.copy(to); this.flight = null; } else this.flight = { at, to };
  }

  fly(dt) {
    if (!this.flight) return;
    const k = 1 - Math.exp(-dt * 6);
    this.camera.position.lerp(this.flight.at, k);
    this.controls.target.lerp(this.flight.to, k);
    if (this.camera.position.distanceTo(this.flight.at) < 0.2) this.flight = null;
  }

  /** Where on the page a point of the table is, in CSS pixels. */
  onPage(p) {
    const v = p.clone().project(this.camera);
    return { x: (v.x + 1) / 2 * this.host.clientWidth, y: (1 - v.y) / 2 * this.host.clientHeight };
  }

  /** The ray under the pointer of event @e. */
  ray(e) {
    const r = this.renderer.domElement.getBoundingClientRect(), ray = new THREE.Raycaster();
    ray.setFromCamera(new THREE.Vector2((e.clientX - r.left) / r.width * 2 - 1, 1 - (e.clientY - r.top) / r.height * 2), this.camera);
    return ray;
  }
}

/**
 * Kode's cutting mat, A4, Kody Blue: 1 cm squares, a heavier line every 5 cm,
 * the centimetres along two edges, and the logo in Light Grey (the manual
 * allows it in neither yellow nor blue).
 */
function mat(anisotropy) {
  const g = new THREE.Group(), { w, d, r } = MAT;
  const s = new THREE.Shape();
  s.moveTo(r, 0).lineTo(w - r, 0).quadraticCurveTo(w, 0, w, r).lineTo(w, d - r).quadraticCurveTo(w, d, w - r, d)
    .lineTo(r, d).quadraticCurveTo(0, d, 0, d - r).lineTo(0, r).quadraticCurveTo(0, 0, r, 0);
  const slab = new THREE.Mesh(new THREE.ExtrudeGeometry(s, { depth: MAT.thick, bevelEnabled: false, curveSegments: 16 }),
    new THREE.MeshStandardMaterial({ color: "#028AC2", roughness: 0.85 }));
  slab.rotation.x = Math.PI / 2;
  slab.position.set(-w / 2, 0, -d / 2);
  slab.receiveShadow = slab.castShadow = true;

  const k = 8, m = 10 * k, c = document.createElement("canvas");   // 8 pixels a millimetre; 1 cm of margin
  c.width = w * k; c.height = d * k;
  const x = c.getContext("2d"), map = new THREE.CanvasTexture(c);
  Object.assign(map, { colorSpace: THREE.SRGBColorSpace, anisotropy });
  const line = (heavy, x0, y0, x1, y1) => {
    x.strokeStyle = heavy ? "rgba(255,255,255,0.55)" : "rgba(255,255,255,0.22)"; x.lineWidth = heavy ? 3 : 1.5;
    x.beginPath(); x.moveTo(x0, y0); x.lineTo(x1, y1); x.stroke();
  };
  const draw = (logo) => {
    x.clearRect(0, 0, c.width, c.height);
    for (let i = 0; i <= (w - 20) / 10; i++) line(i % 5 === 0, m + i * m, m, m + i * m, c.height - m);
    for (let i = 0; i <= (d - 20) / 10; i++) line(i % 5 === 0, m, c.height - m - i * m, c.width - m, c.height - m - i * m);
    x.fillStyle = "#fff"; x.textAlign = "center"; x.textBaseline = "middle"; x.font = `700 ${5 * k}px "DM Sans", sans-serif`;
    for (let i = 5; i < (w - 20) / 10; i += 5) x.fillText(String(i), m + i * m, c.height - m / 2);
    for (let i = 5; i < (d - 20) / 10; i += 5) x.fillText(String(i), m / 2, c.height - m - i * m);
    if (logo) { const lw = 62 * k, lh = lw * logo.height / logo.width; x.drawImage(logo, m + 8 * k, c.height - m - 26 * k - lh, lw, lh); }
    x.fillStyle = "#DED7CD"; x.textAlign = "left"; x.textBaseline = "alphabetic"; x.font = `700 ${6 * k}px Outfit, sans-serif`;
    x.fillText("Cutting mat A4 · 30 × 22 cm", m + 8 * k, c.height - m - 12 * k);
    map.needsUpdate = true;
  };
  draw();
  const logo = new Image();
  logo.src = "../brand/logos/kode-light-grey.svg";
  Promise.all([logo.decode(), document.fonts.load('700 48px "DM Sans"'), document.fonts.load("700 48px Outfit")]).then(() => draw(logo), () => {});
  const face = new THREE.Mesh(new THREE.PlaneGeometry(w, d), new THREE.MeshStandardMaterial({ map, transparent: true, roughness: 0.85, depthWrite: false }));
  face.rotation.x = -Math.PI / 2;
  face.position.y = 0.03;
  face.receiveShadow = true;
  g.add(slab, face);
  return g;
}
