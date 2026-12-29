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
const BEHIND = 3;

/** Under this on the screen, in CSS pixels across, nobody sees through it: it
 *  is drawn dark and plain, and the table once and not twice. A little more to
 *  come back, so that it does not flicker between the two. */
const SEEN = { from: 80, to: 66 };

/** Light kept after each millimetre, where the model does not say. The pigment
 *  of renders-3d's translucent_black_plastic: 0.75 per mm, (0.17, 0.13, 0.09). */
const KEPT = [0.17, 0.13, 0.09].map((c) => Math.exp(-0.75 * (1 - c)));

export class Smoke {
  constructor(stage) {
    this.scene = new THREE.Scene();
    this.scene.matrixWorldAutoUpdate = false;
    this.models = [];
    this.target = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType });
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
      if (!o.isMesh || SMALL.test(o.name)) return;
      const smoked = o.material.transmission > 0;
      if (smoked) { const plain = this.plain(o.material); o.material = this.smoked(o.material); cases.push({ o, clear: o.material, plain }); }
      const m = new THREE.Mesh(o.geometry, smoked ? clear : solid);
      m.matrixAutoUpdate = false;
      m.matrixWorld = o.matrixWorld;   // the same one: it goes where the part goes
      this.scene.add(m);
    });
    model.updateWorldMatrix(true, true);
    const ball = new THREE.Box3().setFromObject(model).getBoundingSphere(new THREE.Sphere());
    this.models.push({ model, near, cases, across: ball.radius * 2, clear: true });
  }

  /** As it is seen from far: dark, with a little of what is inside. */
  plain(from) {
    const m = from.clone();
    return Object.assign(m, { transmission: 0, transparent: true, opacity: 0.8, color: new THREE.Color("#1a1714"), side: THREE.FrontSide });
  }

  smoked(from) {
    if (this.done.has(from)) return this.done.get(from);
    const m = from.clone();
    // Its own, in metres, once the model carries it; three.js is left with none.
    const kept = Number.isFinite(from.attenuationDistance)
      ? from.attenuationColor.toArray().map((c) => c ** (1 / (from.attenuationDistance * 1000))) : KEPT;
    m.attenuationDistance = Infinity;
    m.thickness = 0;   // the picture itself stays where it is
    m.side = THREE.FrontSide;   // both sides would cost a second picture of the table
    const lost = { value: new THREE.Vector3(...kept.map((k) => -Math.log(Math.max(k, 1e-4)))) };
    m.onBeforeCompile = (s) => {
      Object.assign(s.uniforms, { across: this.across, acrossSize: this.size, lost });
      s.fragmentShader = s.fragmentShader
        .replace("#include <transmission_pars_fragment>", `#include <transmission_pars_fragment>
uniform sampler2D across; uniform vec2 acrossSize; uniform vec3 lost;
float crossed( vec2 uv ) {
	vec4 way = texture2D( across, uv );
	return max( way.r + way.g * way.b, 0.0 ) * ( 1.0 + clamp( way.a, 0.0, 1.0 ) );
}`)
        .replace("#include <transmission_fragment>", THREE.ShaderChunk.transmission_fragment
          .replace("material.diffuseContribution", "vec3( 1.0 )")
          // three.js blurs by the picture's width, whatever the distance: here, by the millimetre.
          .replace("v, material.roughness,", `v, log2( max( 1.0, material.roughness * ${BEHIND.toFixed(1)} * transmissionSamplerSize.y * projectionMatrix[ 1 ][ 1 ] * 0.5 / length( cameraPosition - pos ) ) ) / ( log2( transmissionSamplerSize.x ) * clamp( material.ior * 2.0 - 2.0, 0.01, 1.0 ) ),`)
          .replace("material.transmissionAlpha = mix", `vec4 bent = projectionMatrix * viewMatrix * vec4( pos + refract( - v, n, 1.0 / material.ior ) * ${IN.toFixed(1)}, 1.0 );
	transmitted.rgb *= exp( - lost * max( crossed( gl_FragCoord.xy / acrossSize ), crossed( bent.xy / bent.w * 0.5 + 0.5 ) ) );
	material.transmissionAlpha = mix`));
    };
    m.customProgramCacheKey = () => "smoke";
    this.done.set(from, m);
    return m;
  }

  measure({ renderer: r, camera, scene }) {
    if (!this.models.length) return;
    scene.updateMatrixWorld();
    camera.updateMatrixWorld();
    const eye = camera.getWorldPosition(new THREE.Vector3());
    const pixels = r.domElement.clientHeight * camera.projectionMatrix.elements[5] / 2;
    for (const m of this.models) {
      m.near.value = eye.distanceTo(new THREE.Vector3().setFromMatrixPosition(m.model.matrixWorld));
      const clear = m.across / m.near.value * pixels > (m.clear ? SEEN.to : SEEN.from);
      if (clear !== m.clear) for (const c of m.cases) c.o.material = clear ? c.clear : c.plain;
      m.clear = clear;
    }
    if (!this.models.some((m) => m.clear)) return;
    r.getDrawingBufferSize(this.size.value);
    this.target.setSize(this.size.value.x, this.size.value.y);
    const alpha = r.getClearAlpha();
    r.setClearAlpha(0);
    r.setRenderTarget(this.target);
    r.render(this.scene, camera);
    r.setRenderTarget(null);
    r.setClearAlpha(alpha);
  }
}
