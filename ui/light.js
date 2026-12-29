// The light on the table: that of Kode's own pictures (white_box in
// renders-3d), so that a part is seen here as in them. A white room, a big soft
// panel from the front left and a faint one from the right. A panel casts no
// shadow here: a third of what the big one gives comes from a sun behind it, which does.

import * as THREE from "three";

/** What the white room gives, from every side: between what it lights with there, 0.3, and what is mirrored, 0.5. */
const ROOM = 0.36;
/** Of that, what comes from right below; as much more comes from above. */
const DOWN = 0.55;
/** The panels: how bright, from where in degrees (0 is the front), and how wide and high, for a distance of one. */
const KEY = { shines: 3.15, turn: -50, up: 40, w: 1.16, h: 0.87 }, FILL = { shines: 0.5, turn: 70, up: 18, w: 1, h: 1 };
/** The sun's share, and where it comes from: higher than its panel, for shorter shadows. */
const SUN = { shines: 1.3, turn: -42, up: 50 };

const from = ({ turn, up }) => new THREE.Vector3().setFromSphericalCoords(1, THREE.MathUtils.degToRad(90 - up), THREE.MathUtils.degToRad(turn));

/** The room and its panels, as what is on the table mirrors them. */
function room(renderer) {
  const scene = new THREE.Scene(), paint = (v) => new THREE.MeshBasicMaterial({ color: new THREE.Color(v, v, v), side: THREE.DoubleSide, toneMapped: false });
  // Less from below, where the table is: it is what gives a metal its shape.
  const up = new THREE.Color(ROOM, ROOM, ROOM), sky = new THREE.SphereGeometry(5, 32, 24), y = sky.attributes.position, c = new Float32Array(y.count * 3);
  for (let i = 0; i < y.count; i++) c.fill(THREE.MathUtils.lerp(DOWN, 1 + (1 - DOWN), y.getY(i) / 10 + 0.5), i * 3, i * 3 + 3);
  sky.setAttribute("color", new THREE.BufferAttribute(c, 3));
  scene.add(new THREE.Mesh(sky, Object.assign(paint(1), { color: up, vertexColors: true })));
  for (const p of [KEY, FILL]) {
    const m = new THREE.Mesh(new THREE.PlaneGeometry(p.w, p.h), paint(p.shines + ROOM));
    m.position.copy(from(p));
    m.lookAt(0, 0, 0);
    scene.add(m);
  }
  const maker = new THREE.PMREMGenerator(renderer), { texture } = maker.fromScene(scene, 0.02, 0.01, 10);
  maker.dispose();
  return texture;
}

/** Colours come out as they are, and only what would burn is held back.
 *  three.js's own way of that (Khronos's) takes some of every dark away, and what is black loses its shape. */
THREE.ShaderChunk.tonemapping_pars_fragment = THREE.ShaderChunk.tonemapping_pars_fragment.replace(
  "vec3 CustomToneMapping( vec3 color ) { return color; }", `vec3 CustomToneMapping( vec3 color ) {
	color *= toneMappingExposure;
	float top = max( color.r, max( color.g, color.b ) );
	if ( top < 0.8 ) return color;
	float held = 1.0 - 0.04 / ( top - 0.6 );
	return mix( vec3( held ), color * held / top, 1.0 / ( 0.15 * ( top - held ) + 1.0 ) );
}`);

/** Lights @scene; the sun is given back, for its shadows to be fitted to the table. The room is the same one on every table. */
export function light(shared, scene) {
  shared.renderer.toneMapping = THREE.CustomToneMapping;
  scene.environment = shared.room ??= room(shared.renderer);
  const sun = new THREE.DirectionalLight("#fff", SUN.shines);
  sun.position.copy(from(SUN)).multiplyScalar(480);
  scene.add(sun);
  return sun;
}
