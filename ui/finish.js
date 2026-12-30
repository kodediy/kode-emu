// What Kode's models need to be seen as in Kode's pictures, and that three.js
// does not do alone: glass that only shines, and less of the room's light where
// it does not get to, as down a pin's hole or between the pins themselves.

import * as THREE from "three";

/** Clear glass over something: only what it mirrors is seen, and that is added to what is under it. */
export const GLASS = new THREE.MeshPhysicalMaterial({ color: "#000", transparent: true, roughness: 0.05, blending: THREE.AdditiveBlending, depthWrite: false, side: THREE.DoubleSide });
/** A motor's milky clamp. */
const MILKY = { transmission: 0, transparent: true, opacity: 0.82, color: new THREE.Color("#a3a29f") };
/** Kode's plastics are moulded with a fine grain. At their files' depth, a light that comes from one point makes bark of it. */
const GRAIN = 0.45;

/** How much of the room each vertex of @model sees, as tools/shade_models.mjs left it beside its file. */
async function shades(model, file) {
  const r = await fetch(`../models/${file}.shade`), meshes = [];
  if (!r.ok) throw new Error(`${file}.shade: ${r.status}`);
  model.traverse((o) => { if (o.isMesh) meshes.push(o); });
  const all = new Uint8Array(await r.arrayBuffer());
  if (all.length !== meshes.reduce((n, o) => n + o.geometry.attributes.position.count, 0)) throw new Error(`${file}.shade is of another model: run tools/shade_models.mjs`);
  let at = 0;
  for (const o of meshes) {
    const n = o.geometry.attributes.position.count;
    o.geometry.setAttribute("shade", new THREE.BufferAttribute(all.slice(at, at + n), 1, true));
    at += n;
  }
}

/** @m, with the room's light taken from it by its vertices' shade. */
function shaded(m) {
  m.onBeforeCompile = (s) => {
    s.vertexShader = s.vertexShader.replace("#include <common>", "#include <common>\nattribute float shade; centroid varying float vShade;").replace("#include <begin_vertex>", "#include <begin_vertex>\nvShade = shade;");
    s.fragmentShader = s.fragmentShader.replace("#include <common>", "#include <common>\ncentroid varying float vShade;")
      .replace("#include <aomap_fragment>", `{
	// Down a hole of something white there is light yet, that its walls hand on (Jimenez et al., 2016).
	vec3 c = diffuseColor.rgb;
	float sees = clamp( vShade, 0.0, 1.0 );   // past a thin triangle's edge it is anything
	reflectedLight.indirectDiffuse *= max( vec3( sees ), ( ( sees * ( 2.0404 * c - 0.3324 ) - 4.7951 * c + 0.6417 ) * sees + 2.7552 * c + 0.6903 ) * sees );
	reflectedLight.indirectSpecular *= sees;
}`);
  };
  m.customProgramCacheKey = () => "shade";
  return m;
}

/** How far behind its place, in mm, the black inside of a case is taken to be. The depth of a sliver of the
 *  case is off by more than the millimetre there is between them, and the black came out on it as specks. */
const BEHIND = 3;
const inside = (m) => Object.assign(m.clone(), {
  onBeforeCompile: (s) => { s.fragmentShader = s.fragmentShader.replace("#include <logdepthbuf_fragment>", `gl_FragDepth = log2( vFragDepth + ${BEHIND.toFixed(1)} ) * logDepthBufFC * 0.5;`); },
  customProgramCacheKey: () => "inside",
});

/** @model, just read from @file.glb, made ready to be seen. */
export async function finish(model, file) {
  const is = await shades(model, file).then(() => true, (e) => (console.error(e.message), false)), done = new Map();
  model.traverse((o) => {
    if (!o.isMesh) return;
    if (o.name === "FILL") { o.material = inside(o.material); return; }
    const from = o.material;
    if (!done.has(from)) {
      const m = from.clone();
      if (m.normalScale) m.normalScale.multiplyScalar(GRAIN);
      // Small and see-through, in the simple way: light bent through it would have the whole table drawn a second time.
      if (from.transmission > 0) Object.assign(m, MILKY);
      done.set(from, from.transmission > 0 && from.roughness < 0.1 ? GLASS : is ? shaded(m) : m);
    }
    o.material = done.get(from);
  });
}
