// The stage: the light, the table with Kode's mat on it, and the camera.
// Everything on it is in millimetres, y up, z towards the person.

import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { breath, compiled } from "./breath.js";
import { light } from "./light.js";
import { mat, sizeFor, THICK } from "./mat.js";
import { screen } from "./screen.js";
import { Still } from "./still.js";

// A triangle thinner than a pixel takes its depth from the pixel's middle, that is out of it, where depth is
// anything: what is under a case came out on it as dark specks. Taken from inside the triangle, there are none.
// Only for a part's own model (finish.js): of two that lie flat, one on the other, as a line on its sheet, it takes
// the depth of each from another place, and the one under shows through along the triangles of the one on top.
for (const c of ["logdepthbuf_pars_vertex", "logdepthbuf_pars_fragment"]) {
  THREE.ShaderChunk[c] = THREE.ShaderChunk[c].replace("varying float vFragDepth", "\n#ifdef INSIDE_DEPTH\n\tcentroid\n#endif\n\tvarying float vFragDepth");
}

/** Opened by kode-emu for its pictures alone (window.rs): drawn when one is asked for, and not all the time. */
const UNSEEN = new URLSearchParams(location.search).has("unseen");
/** With nothing changed it is drawn this often, in ms, all the same: what still.js does not look at is seen then. */
const AT_LEAST = 1000;

/** The sun's shadows, in pixels each way. */
const SHADE = 2048;

const IS = new THREE.Vector2();

/** What draws, with the graphics card's memory for a whole window's pictures. */
function graphics() {
  // Its edges are smoothed by screen.js, with half the memory. Logarithmic depth: the glass, its print and the panel
  // lie hundredths of a millimetre apart.
  const r = new THREE.WebGLRenderer({ antialias: false, depth: false, alpha: true, logarithmicDepthBuffer: true, powerPreference: "high-performance" });
  r.setPixelRatio(Math.min(devicePixelRatio, 2));
  // What is seen through smoked plastic is blurred by its grain: on a Mac's screen, half the points of the page are enough.
  r.transmissionResolutionScale = r.getPixelRatio() < 2 ? 1 : 0.35;
  r.shadowMap.enabled = true;
  r.shadowMap.type = THREE.PCFShadowMap;
  return { renderer: r, show: screen(r), shade: shade(), front: null, drawn: 0 };
}

/** Where the sun's shadows are drawn, for all tables: only one is seen. three.js would make one for each, and in
 *  colours that nobody looks at; it takes this one as its own while it is of the size that is asked for. */
function shade() {
  const t = new THREE.WebGLRenderTarget(SHADE, SHADE, { format: THREE.RedFormat });
  t.depthTexture = Object.assign(new THREE.DepthTexture(SHADE, SHADE, THREE.UnsignedIntType), { compareFunction: THREE.LessEqualCompare, minFilter: THREE.LinearFilter, magFilter: THREE.LinearFilter });
  return t;
}

export class Stage {
  /** @under is the one that this one goes over, if any: only one is seen at a
   *  time, and what draws goes from one to the other. */
  constructor(host, under = null) {
    this.host = host;
    this.shared = under?.shared ?? graphics();
    this.before = [];   // called right before each picture
    this.moving = [];   // called with the seconds since the last picture
    this.renderer = this.shared.renderer;

    const scene = this.scene = new THREE.Scene();
    const sun = this.sun = light(this.shared, scene);
    sun.castShadow = true;
    sun.shadow.mapSize.set(SHADE, SHADE);
    sun.shadow.map = this.shared.shade;
    sun.shadow.autoUpdate = false;
    Object.assign(sun.shadow.camera, { left: -300, right: 300, top: 300, bottom: -300, near: 10, far: 1000 });
    sun.shadow.normalBias = 0.5;
    sun.shadow.radius = 5;

    // The table is the window's own background: only the shadows are drawn on it.
    const floor = new THREE.Mesh(new THREE.PlaneGeometry(4000, 4000), new THREE.ShadowMaterial({ opacity: 0.2 }));
    floor.rotation.x = -Math.PI / 2;
    floor.position.y = -THICK;
    floor.receiveShadow = true;
    scene.add(floor);

    this.camera = new THREE.PerspectiveCamera(32, 1, 5, 5000);
    const c = this.controls = new OrbitControls(this.camera, host);
    Object.assign(c, { enableDamping: true, dampingFactor: 0.09, maxPolarAngle: Math.PI * 0.495, minDistance: 70, maxDistance: 1300, zoomToCursor: true });
    c.addEventListener("start", () => { this.flight = null; this.byHand = true; });

    this.aside = this.toAside = 0;   // what a panel covers at the right, in CSS pixels, now and soon
    new ResizeObserver(() => {
      this.fit();
      // Before the browser shows it: until it is drawn at its new size, the last picture is stretched.
      if (this.drawn && this.shared.front === this && !this.warming && this.resized()) this.draw();
    }).observe(host);
    this.fit();
    this.last = 0;
    this.took = 0;   // the last picture, in ms of this page's own work
    this.drawn = 0;  // pictures so far
    this.still = new Still();
    this.sleep(false);
  }

  /** While something else covers it whole, it draws nothing of its own accord. */
  sleep(asleep) {
    const { shared, renderer } = this;
    if (asleep) {
      if (shared.front === this) { shared.front = null; renderer.setAnimationLoop(null); }
      return;
    }
    shared.front = this;
    this.woke = performance.now();   // what went by asleep is nobody's wait
    this.host.append(renderer.domElement);
    this.drawnAt = -AT_LEAST;
    renderer.setAnimationLoop((now) => {
      const from = performance.now();
      this.step(now);
      const late = from - this.drawnAt >= AT_LEAST;
      if (!UNSEEN && !this.warming && (this.still.changed(this.scene, this.camera) || this.resized() || late)) this.draw(late);
      this.took = performance.now() - from;
    });
  }

  get awake() { return this.shared.front === this; }

  /** Hands all that is on it to the graphics card a little at a time, before it is seen:
   *  drawn for the first time in one go, it holds the window for some tenths of a second. */
  async warm() {
    if (UNSEEN) return;
    this.warming = true;
    try {
      const r = this.renderer, pictures = new Set(), shapes = new Set();
      await compiled(r, this.scene, this.camera);
      this.scene.traverse((o) => {
        if (o.isMesh) shapes.add(o.geometry);
        for (const m of [o.material ?? []].flat()) for (const v of Object.values(m)) if (v?.isTexture && v.image && !v.isRenderTargetTexture) pictures.add(v);
      });
      let from = performance.now();
      // Not a requestAnimationFrame: a covered window has none, and would never open.
      const breathe = async () => {
        if (performance.now() - from < 8) return;
        await breath();
        from = performance.now();
      };
      for (const p of pictures) { r.initTexture(p); await breathe(); }
      // The graphics card has them now: here they would only take room, 16 MB the biggest ones.
      for (const { image } of pictures) if (image instanceof ImageBitmap) image.close();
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

  /** Kode's mat under what stands on @box, of the smallest size it all fits on; in place of the one there was. */
  lay(box) {
    const size = sizeFor(box), c = box.getCenter(new THREE.Vector3());
    if (this.mat) { this.scene.remove(this.mat); this.mat.traverse((o) => { o.geometry?.dispose(); o.material?.map?.dispose(); o.material?.dispose(); }); }
    this.laid = { ...size, x: c.x, z: c.z };
    this.mat = mat(size, this.renderer.capabilities.getMaxAnisotropy());
    this.mat.position.set(c.x, 0, c.z);
    this.scene.add(this.mat);
    this.reach(size, c);
  }

  /** The camera and the light, for a mat of @size with its middle at @c. */
  reach(size, c = new THREE.Vector3()) {
    // A big one is seen from further, and has shadows to its corners.
    this.controls.maxDistance = Math.max(1300, size.w * 3.5);
    const far = Math.max(300, size.w * 0.65), cam = this.sun.shadow.camera;
    this.sunny ??= this.sun.position.clone();
    this.sun.position.copy(this.sunny).multiplyScalar(far / 300).add(new THREE.Vector3(c.x, 0, c.z));
    this.sun.target.position.set(c.x, 0, c.z);
    this.sun.target.updateMatrixWorld();
    Object.assign(cam, { left: -far, right: far, top: far, bottom: -far, far: far * 3.4 });
    cam.updateProjectionMatrix();
  }

  /** All that moves, brought to @now. */
  step(now) {
    const dt = Math.min(0.1, Math.max(0, now - this.last) / 1000);
    this.last = now;
    if (this.aside !== this.toAside) {
      this.aside += (this.toAside - this.aside) * (1 - Math.exp(-dt * 14));
      if (Math.abs(this.toAside - this.aside) < 0.5) this.aside = this.toAside;
      this.fit();
    }
    this.fly(dt);
    this.controls.update();
    for (const f of this.moving) f(dt);
  }

  /** The table as it is now, even in a window that the system does not draw, as a covered one is not. */
  drawNow() {
    const now = performance.now();
    if (now - this.last > 200) {
      this.aside = this.toAside;
      if (this.flight) { this.camera.position.copy(this.flight.at); this.controls.target.copy(this.flight.to); this.flight = null; }
      this.fit();
      this.step(now);
    }
    this.draw();
  }

  resized() {
    const is = this.renderer.getSize(IS);
    return is.x !== this.size.x || is.y !== this.size.y;
  }

  /** @whole: with its shadows drawn again too, whatever moved. */
  draw(whole = true) {
    if (this.resized()) this.renderer.setSize(this.size.x, this.size.y, false);
    this.drawn++;
    this.drawnAt = performance.now();
    for (const f of this.before) f();
    if (this.still.shaded(this.scene) || whole) this.sun.shadow.needsUpdate = true;
    this.renderer.render(this.scene, this.camera);
    this.shared.show();
    this.shared.drawn++;
  }

  fit() {
    const w = this.host.clientWidth || 1, h = this.host.clientHeight || 1;
    this.size = new THREE.Vector2(w, h);   // of its pictures, from the next one on
    this.camera.aspect = w / h;
    // Its middle, in the middle of what is left.
    if (this.aside) this.camera.setViewOffset(w, h, this.aside / 2, 0, w, h);
    else this.camera.clearViewOffset();
    if (this.looked && !this.byHand) this.look(...this.looked, !this.flight);
  }

  /** The camera on @box, from @from (a direction); at once, or flying there. */
  look(box, from, now = false) {
    this.looked = [box, from];
    this.byHand = false;
    const dir = from.clone().normalize(), to = box.getCenter(new THREE.Vector3());
    // As far as it takes for the box's corners to be in the picture.
    const right = new THREE.Vector3(0, 1, 0).cross(dir).normalize(), up = dir.clone().cross(right);
    const tan = Math.tan(this.camera.fov * Math.PI / 360), aspect = Math.max(1, this.size.x - this.aside) / this.size.y;
    let far = 60;
    for (let i = 0; i < 8; i++) {
      const p = new THREE.Vector3(i & 1 ? box.max.x : box.min.x, i & 2 ? box.max.y : box.min.y, i & 4 ? box.max.z : box.min.z).sub(to);
      const x = Math.abs(p.dot(right)) / (tan * aspect * 0.84), y = Math.abs(p.dot(up)) / (tan * 0.72);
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
    const r = this.host.getBoundingClientRect(), ray = new THREE.Raycaster();
    ray.setFromCamera(new THREE.Vector2((e.clientX - r.left) / r.width * 2 - 1, 1 - (e.clientY - r.top) / r.height * 2), this.camera);
    return ray;
  }
}
