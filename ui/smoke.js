// Smoked clear plastic, as a micro servo's case is: the light that crosses it
// is lost by the millimetre, so an edge seen along the plastic is nearly black
// and one wall is not. three.js takes one thickness for a whole material; here
// it is measured at each pixel, from the shapes themselves.
//
// How: before each picture the case is drawn once, each face adding how far it
// is, less where the light goes in and more where it comes out. The sum is the
// plastic crossed. Where a part inside stops the light within the plastic, one
// way in has no way out: the count of them says so, and the part's own
// distance closes it.
//
// Two things of the real one that a straight line through it misses. Light
// bends as it goes in, away from an edge: there it is the plastic further in
// that counts, or edges would fade to clear. And what is inside is seen by
// light that crossed the case to get to it, too.

import * as THREE from "three";
import { breath } from "./breath.js";
import { GRAIN as RELIEF } from "./finish.js";
import { creased } from "./crease.js";

const vertexShader = `varying vec3 at;
void main() { vec4 p = modelViewMatrix * vec4(position, 1.0); at = p.xyz; gl_Position = projectionMatrix * p; }`;
const inside = `varying vec3 at; uniform float near;
void main() { gl_FragColor = vec4(0.0, 0.0, length(at) - near, 1.0); }`;
const plastic = `varying vec3 at; uniform float near;
void main() { float way = gl_FrontFacing ? -1.0 : 1.0; gl_FragColor = vec4(way * (length(at) - near), -way, 0.0, 0.0); }`;

/** What is too small to stop much light: not worth a second drawing. */
const SMALL = /^(LEAD|PASSIVE|SOLDER|BOARD_|CHIP|CONDUCTOR|POT_LEG|LABEL_PRINT|EXIT_WIRE|MOTOR_TERMINAL)/;

/** How far in bent light is looked for, in mm: some of a case's walls. */
const IN = 2.5;
/** How far behind the case what is inside lies, in mm: how much its finish blurs it. */
const BEHIND = 2.2;
/** How far around, in mm, the grain mixes the plastic crossed. */
const GRAIN = 0.5;

/** The grain of its walls scatters light: this much of the case is seen as a
 *  dull grey, of this colour, and not through it. */
const FROST = { part: 0.02, color: "#9a9896" };
/** What is left of what is seen right through it, both walls and all the turns
 *  in between: what the pigment takes in a straight line is not half of it. */
const THROUGH = 0.1;
/** How much light gets to what is inside: its metals mirror the walls around them, too. */
const INSIDE = 0.2, METAL = 0.5, SCREW = 0.15, GREEN = 0.06;
/** What is on the case, or comes out of it: in the full light. */
const ON_IT = /^(LABEL|OUTPUT|EXIT_WIRE|CONDUCTOR|GROMMET)/;

/** Under this on the screen, in CSS pixels across, hardly anybody sees through
 *  it: it is drawn dark and plain, and the table once and not twice, for which
 *  the graphics card wants 150 MB more. A little more to come back, so that it
 *  does not flicker between the two. */
const SEEN = { from: 180, to: 160 };
/** A layer that nothing is in. */
const ALONE = 31;

/** Light kept after each millimetre, where the model does not say. The pigment
 *  of renders-3d's translucent_black_plastic: 0.75 per mm, (0.17, 0.13, 0.09). */
const KEPT = [0.17, 0.13, 0.09].map((c) => Math.exp(-0.75 * (1 - c)));

/** Each shape and its flat one: the same for all who smoke it. */
const flats = new WeakMap();

export class Smoke {
  constructor(stage) {
    this.scene = new THREE.Scene();
    this.scene.matrixWorldAutoUpdate = false;
    this.models = [];
    this.target = stage.shared.smoke ??= new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType });
    this.across = { value: this.target.texture };
    this.size = { value: new THREE.Vector2() };
    this.done = new Map();   // materials already smoked
    stage.before.push(() => this.measure(stage));
  }

  /** @model's clear parts are smoked plastic from now on. */
  add(model) {
    const near = { value: 0 }, make = (fragmentShader, more) => new THREE.ShaderMaterial({ vertexShader, fragmentShader, uniforms: { near }, ...more });
    const solid = make(inside, { side: THREE.DoubleSide });
    const clear = make(plastic, { side: THREE.DoubleSide, forceSinglePass: true, transparent: true, depthWrite: false, blending: THREE.CustomBlending, blendSrc: THREE.OneFactor, blendDst: THREE.OneFactor });
    const cases = [];
    model.traverse((o) => {
      if (!o.isMesh) return;
      const smoked = o.material.transmission > 0;
      if (smoked) o.geometry = this.flat(o.geometry);
      else if (!ON_IT.test(o.name)) o.material = this.shaded(o.material);
      // Drawn after the case: else the blur of what is behind it takes the label's yellow all around.
      else if (o.name.startsWith("LABEL")) { o.material = this.over(o.material); o.renderOrder = o.name === "LABEL" ? 1 : 2; }
      if (SMALL.test(o.name)) return;
      if (smoked) { const plain = this.plain(o.material); cases.push({ o, clear: this.smoked(o.material), plain }); o.material = plain; }
      const m = new THREE.Mesh(o.geometry, smoked ? clear : solid);
      m.matrixAutoUpdate = false;
      m.matrixWorld = o.matrixWorld;   // the same one: it goes where the part goes
      this.scene.add(m);
    });
    model.updateWorldMatrix(true, true);
    const ball = new THREE.Box3().setFromObject(model).getBoundingSphere(new THREE.Sphere());
    this.models.push({ model, near, cases, across: ball.radius * 2, clear: false });
  }

  /** Its flat walls shine flat: from the file they come leaning towards their corners. */
  flat(g) {
    if (!flats.has(g)) flats.set(g, creased(g, 0.6));
    return flats.get(g);
  }

  /** Of @from, in the half light inside. */
  shaded(from) {
    if (!this.done.has(from)) { const m = from.clone(); m.color.multiplyScalar(/screw/.test(m.name) ? SCREW : /green/.test(m.name) ? GREEN : m.metalness > 0.5 ? METAL : INSIDE); this.done.set(from, m); }
    return this.done.get(from);
  }

  over(from) {
    if (!this.done.has(from)) this.done.set(from, Object.assign(from.clone(), { transparent: true }));
    return this.done.get(from);
  }

  /** As it is seen from far: dark, with a little of what is inside. */
  plain(from) {
    const m = from.clone();
    return Object.assign(m, { transmission: 0, transparent: true, opacity: 0.92, color: new THREE.Color("#211e1b"), side: THREE.FrontSide });
  }

  smoked(from) {
    if (this.done.has(from)) return this.done.get(from);
    const m = from.clone();
    // Its own, in metres, once the model carries it; three.js is left with none.
    const kept = Number.isFinite(from.attenuationDistance)
      ? from.attenuationColor.toArray().map((c) => c ** (1 / (from.attenuationDistance * 1000))) : KEPT;
    m.attenuationDistance = Infinity;
    m.thickness = 0;   // the picture itself stays where it is
    m.transmission = 1 - FROST.part;
    m.color.set(FROST.color);
    m.normalScale.multiplyScalar(RELIEF);
    m.specularIntensity = 0.7;   // its grain breaks what it mirrors
    m.side = THREE.FrontSide;   // both sides would cost a second picture of the table
    const lost = { value: new THREE.Vector3(...kept.map((k) => -Math.log(Math.max(k, 1e-4)))) };
    m.onBeforeCompile = (s) => {
      Object.assign(s.uniforms, { across: this.across, acrossSize: this.size, lost });
      s.fragmentShader = s.fragmentShader
        .replace("#include <transmission_pars_fragment>", `#include <transmission_pars_fragment>
uniform sampler2D across; uniform vec2 acrossSize; uniform vec3 lost;
// The light kept on the way to @uv: around it, too, for the grain blurs what stops it as it does all else.
vec3 kept( vec2 uv, float wide ) {
	vec3 all = vec3( 0.0 );
	float seen = 0.0;
	for ( int i = 0; i < 8; i ++ ) {
		float turn = float( i ) * 2.4;
		vec4 way = texture2D( across, uv + vec2( cos( turn ), sin( turn ) ) * wide * sqrt( ( float( i ) + 0.5 ) / 8.0 ) / acrossSize );
		float in_it = clamp( way.a, 0.0, 1.0 ), there = step( 1e-3, abs( way.r ) + abs( way.g ) );   // of the case, and not beside it
		seen += there;
		all += there * exp( - lost * max( way.r + way.g * way.b, 0.0 ) * ( 1.0 + in_it ) ) * mix( ${THROUGH.toFixed(2)}, 1.0, in_it );
	}
	return seen > 0.0 ? all / seen : vec3( 1.0 );
}`)
        .replace("#include <transmission_fragment>", THREE.ShaderChunk.transmission_fragment
          .replace("material.diffuseContribution", "vec3( 1.0 )")
          // three.js blurs by the picture's width, whatever the distance: here, by the millimetre.
          .replace("v, material.roughness,", `v, log2( max( 1.0, material.roughness * ${BEHIND.toFixed(1)} * transmissionSamplerSize.y * projectionMatrix[ 1 ][ 1 ] * 0.5 / length( cameraPosition - pos ) ) ) / ( log2( transmissionSamplerSize.x ) * clamp( material.ior * 2.0 - 2.0, 0.01, 1.0 ) ),`)
          .replace("material.transmissionAlpha = mix", `vec4 bent = projectionMatrix * viewMatrix * vec4( pos + refract( - v, n, 1.0 / material.ior ) * ${IN.toFixed(1)}, 1.0 );
	float wide = ${GRAIN.toFixed(2)} * acrossSize.y * projectionMatrix[ 1 ][ 1 ] * 0.5 / length( cameraPosition - pos );
	vec3 left = min( kept( gl_FragCoord.xy / acrossSize, wide ), kept( bent.xy / bent.w * 0.5 + 0.5, wide ) );
	transmitted.rgb *= left;
	// Behind the table there is only the page, which the browser puts under the picture: as much of it is
	// kept as of the rest, and in the page's own colours, not in amounts of light.
	transmitted.a = 1.0 - ( 1.0 - transmitted.a ) * pow( dot( left, vec3( 1.0 / 3.0 ) ), 1.0 / 2.2 );
	material.transmissionAlpha = mix`));
    };
    m.customProgramCacheKey = () => "smoke";
    this.done.set(from, m);
    return m;
  }

  /** All that is drawn a second time once a case is seen through, handed to the graphics card a little at a time: in
   *  one go it held the window, and for seconds the first time a new version did it. */
  async prepare(stage) {
    this.ready = false;
    const { renderer: r, camera, scene } = stage, { o: through, clear, plain } = this.models[0].cases[0], lights = [], one = new Map();
    scene.traverse((o) => {
      if (o.isLight) lights.push(o);
      if (o.isMesh && o !== through) for (const m of [o.material].flat()) one.set(`${m.uuid} ${Object.keys(o.geometry.attributes)} ${o.isInstancedMesh} ${o.receiveShadow}`, o);
    });
    let from = performance.now();
    for (const o of one.values()) {
      if (performance.now() - from > 8) { await breath(); from = performance.now(); }
      const seen = [o, through, ...lights], were = seen.map((x) => x.frustumCulled), { mask } = camera.layers;
      for (const x of seen) { x.layers.enable(ALONE); x.frustumCulled = false; }
      through.material = clear;
      camera.layers.set(ALONE);
      r.shadowMap.autoUpdate = false;
      r.render(scene, camera);   // on what the next picture clears
      r.shadowMap.autoUpdate = true;
      camera.layers.mask = mask;
      through.material = plain;
      seen.forEach((x, i) => { x.layers.disable(ALONE); x.frustumCulled = were[i]; });
    }
    this.ready = true;
    stage.drawnAt = 0;   // with nothing moving, the next picture would take a second
  }

  measure(stage) {
    const { renderer: r, camera, scene } = stage;
    // Until all is laid the camera may be anywhere, inside a case too.
    if (!this.models.length || !stage.host.classList.contains("laid")) return;
    scene.updateMatrixWorld();
    camera.updateMatrixWorld();
    const eye = camera.getWorldPosition(new THREE.Vector3());
    const pixels = r.domElement.clientHeight * camera.projectionMatrix.elements[5] / 2;
    for (const m of this.models) {
      m.near.value = eye.distanceTo(new THREE.Vector3().setFromMatrixPosition(m.model.matrixWorld));
      const clear = m.across / m.near.value * pixels > (m.clear ? SEEN.to : SEEN.from);
      if (clear && this.ready === undefined) this.prepare(stage);
      if (clear && !this.ready) continue;
      if (clear !== m.clear) for (const c of m.cases) c.o.material = clear ? c.clear : c.plain;
      m.clear = clear;
    }
    if (!this.models.some((m) => m.clear)) return;
    r.getDrawingBufferSize(this.size.value);
    // One for each point of the page: what is read of it is blurred further than that.
    this.target.setSize(...this.size.value.clone().divideScalar(r.getPixelRatio()).ceil());
    const alpha = r.getClearAlpha();
    r.setClearAlpha(0);
    r.setRenderTarget(this.target);
    r.render(this.scene, camera);
    r.setRenderTarget(null);
    r.setClearAlpha(alpha);
  }
}
