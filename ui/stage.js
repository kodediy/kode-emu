// The stage: the light, the table with Kode's mat on it, and the camera.
// Everything on it is in millimetres, y up, z towards the person.

import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { mat, sizeFor, THICK } from "./mat.js";

/** Opened by kode-emu for its pictures alone (window.rs): drawn when one is asked for, and not all the time. */
const UNSEEN = new URLSearchParams(location.search).has("unseen");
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
    this.sun = sun;
    scene.add(sun, back, new THREE.HemisphereLight("#ffffff", "#f0dcc4", 0.45));

    // The table is the window's own background: only the shadows are drawn on it.
    const floor = new THREE.Mesh(new THREE.PlaneGeometry(4000, 4000), new THREE.ShadowMaterial({ opacity: 0.2 }));
    floor.rotation.x = -Math.PI / 2;
    floor.position.y = -THICK;
    floor.receiveShadow = true;
    scene.add(floor);

    this.camera = new THREE.PerspectiveCamera(32, 1, 5, 5000);
    const c = this.controls = new OrbitControls(this.camera, r.domElement);
    Object.assign(c, { enableDamping: true, dampingFactor: 0.09, maxPolarAngle: Math.PI * 0.495, minDistance: 70, maxDistance: 1300, zoomToCursor: true });
    c.addEventListener("start", () => { this.flight = null; this.byHand = true; });

    new ResizeObserver(() => this.fit()).observe(host);
    this.fit();
    this.last = 0;
    this.took = 0;   // the last picture, in ms of this page's own work
    this.sleep(false);
  }

  /** While something else covers it whole, it draws nothing of its own accord. */
  sleep(asleep) {
    this.renderer.setAnimationLoop(asleep ? null : (now) => {
      const from = performance.now();
      this.step(now);
      if (!UNSEEN && !this.warming) this.draw();
      this.took = performance.now() - from;
    });
  }

  /** Hands all that is on it to the graphics card a little at a time, before it is seen:
   *  drawn for the first time in one go, it holds the window for some tenths of a second. */
  async warm() {
    if (UNSEEN) return;
    this.warming = true;
    try {
      const r = this.renderer, pictures = new Set(), shapes = new Set();
      await r.compileAsync(this.scene, this.camera);
      this.scene.traverse((o) => {
        if (o.isMesh) shapes.add(o.geometry);
        for (const m of [o.material ?? []].flat()) for (const v of Object.values(m)) if (v?.isTexture && v.image && !v.isRenderTargetTexture) pictures.add(v);
      });
      let from = performance.now();
      // Not a requestAnimationFrame: a covered window has none, and would never open.
      const breathe = async () => {
        if (performance.now() - from < 8) return;
        await new Promise((next) => setTimeout(next));
        from = performance.now();
      };
      for (const p of pictures) { r.initTexture(p); await breathe(); }
      // A shape goes over when it is first drawn: each is, on a single dot that nobody sees.
      const dot = new THREE.WebGLRenderTarget(1, 1), one = new THREE.Mesh(undefined, new THREE.MeshBasicMaterial()), alone = new THREE.Scene().add(one);
      one.frustumCulled = false;
      for (const g of shapes) {
        one.geometry = g;
        r.setRenderTarget(dot);
        r.render(alone, this.camera);
        r.setRenderTarget(null);
        await breathe();
      }
      dot.dispose(); one.material.dispose();
    } finally { this.warming = false; }
  }

  /** Kode's mat under what stands on @box, of the smallest size it all fits on. */
  lay(box) {
    const size = sizeFor(box), c = box.getCenter(new THREE.Vector3());
    this.mat = mat(size, this.renderer.capabilities.getMaxAnisotropy());
    this.mat.position.set(c.x, 0, c.z);
    this.scene.add(this.mat);
    // A big one is seen from further, and has shadows to its corners.
    this.controls.maxDistance = Math.max(1300, size.w * 3.5);
    const far = Math.max(300, size.w * 0.65), cam = this.sun.shadow.camera;
    this.sun.position.multiplyScalar(far / 300).add(new THREE.Vector3(c.x, 0, c.z));
    this.sun.target.position.set(c.x, 0, c.z);
    this.sun.target.updateMatrixWorld();
    Object.assign(cam, { left: -far, right: far, top: far, bottom: -far, far: far * 3.4 });
    cam.updateProjectionMatrix();
  }

  /** All that moves, brought to @now. */
  step(now) {
    const dt = Math.min(0.1, Math.max(0, now - this.last) / 1000);
    this.last = now;
    this.fly(dt);
    this.controls.update();
    for (const f of this.moving) f(dt);
  }

  /** The table as it is now, even in a window that the system does not draw, as a covered one is not. */
  drawNow() {
    const now = performance.now();
    if (now - this.last > 200) {
      if (this.flight) { this.camera.position.copy(this.flight.at); this.controls.target.copy(this.flight.to); this.flight = null; }
      this.fit();
      this.step(now);
    }
    this.draw();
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
