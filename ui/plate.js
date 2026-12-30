// How a circuit board looks once it is made: what Kelvin's 3D model of it is
// given to look as Kode's own pictures of boards do. The colours are theirs
// (renders-3d, pipelines/boards/board_look.py and core/materials.py), measured
// there on photos of real boards: under its paint copper is hardly another
// colour, and is seen by its relief; the pads are gold, and tin once a part is
// soldered on them; and the light does not get in between the parts.
//
// The model comes in millimetres, with the board's middle at the origin, y up
// and z as KiCad's y.

import * as THREE from "three";
import { arc } from "./pane.js";

/** The paint over the bare board and over copper, as numbers of light and not of a screen. */
const PAINT = {
  green: [[0.013, 0.09, 0.038], [0.02, 0.112, 0.048]], black: [[0.01, 0.01, 0.011], [0.013, 0.013, 0.014]],
  white: [[0.72, 0.72, 0.7], [0.78, 0.78, 0.76]], red: [[0.2, 0.01, 0.012], [0.25, 0.015, 0.016]],
  blue: [[0.008, 0.045, 0.2], [0.012, 0.06, 0.25]], yellow: [[0.55, 0.33, 0.012], [0.62, 0.39, 0.02]],
  purple: [[0.045, 0.012, 0.11], [0.058, 0.017, 0.135]],
};
const ENIG = [0.9, 0.69, 0.3], TIN = [0.74, 0.74, 0.72], FR4 = [0.47, 0.43, 0.29], LASER = "#A8A8A4";
/** How far each stands up, in millimetres, copper twice what it does, to be seen from as far as a hand holds it: copper, ink, a pad's solder, and what the paint sinks in a hole that it covers. */
const UP = { copper: 0.075, ink: 0.02, solder: 0.09, hole: 0.05 };
/** What metal mirrors, for what it would in a room as light as that of Kode's pictures. */
const SHINES = "1.6";
/** The most points on a side of a picture of the board, and how many on the one of what is on it. */
const FINE = 4096, HEIGHTS = 1024;

const sheet = (width, height) => Object.assign(document.createElement("canvas"), { width, height });
const V = (...a) => new THREE.Vector3(...a);

/** The window goes on between a piece of work and the next. Not a requestAnimationFrame: a covered window has none. */
const breath = () => new Promise((next) => setTimeout(next));

/** The graphics card is through with all it has been told; or it has been waited for long enough: some never say so. */
async function done(gl) {
  const s = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0), until = performance.now() + 500;
  gl.flush();
  do await breath(); while (gl.clientWaitSync(s, 0, 0) === gl.TIMEOUT_EXPIRED && performance.now() < until);
  gl.deleteSync(s);
}

/** One picture, drawn by the graphics card itself from others. */
async function drawn(renderer, w, h, fragment, uniforms, wanted, options) {
  const to = new THREE.WebGLRenderTarget(w, h, { depthBuffer: false, minFilter: THREE.LinearMipmapLinearFilter, generateMipmaps: true, ...options });
  const m = new THREE.ShaderMaterial({ uniforms: Object.fromEntries(Object.entries(uniforms).map(([k, value]) => [k, { value }])), depthTest: false, depthWrite: false, toneMapped: false,
    vertexShader: "varying vec2 at; void main() { at = uv; gl_Position = vec4( position.xy, 0.0, 1.0 ); }", fragmentShader: `varying vec2 at;\n${fragment}` });
  const whole = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), m), was = renderer.getRenderTarget(), scene = new THREE.Scene().add(whole);
  whole.frustumCulled = false;
  const eye = new THREE.Camera(), draw = (f) => { renderer.setRenderTarget(to); try { return f(scene, eye); } finally { renderer.setRenderTarget(was); } };
  await draw((...a) => renderer.compileAsync(...a));
  for (const t of Object.values(uniforms)) if (t.isTexture && !t.isRenderTargetTexture) { renderer.initTexture(t); await breath(); }
  // A strip at a time, each once the one before is there: the graphics card draws the window too.
  const strips = 8;
  to.scissorTest = true;
  to.texture.generateMipmaps = false;
  for (let n = 0; n < strips && wanted(); n++) {
    const from = Math.floor(h * n / strips);
    to.scissor.set(0, from, w, Math.floor(h * (n + 1) / strips) - from);
    to.texture.generateMipmaps = n === strips - 1;
    draw((...a) => renderer.render(...a));
    await done(renderer.getContext());
  }
  whole.geometry.dispose(); m.dispose();
  to.texture.anisotropy = renderer.capabilities.getMaxAnisotropy();
  return to;
}

/** What there is on a side of the board, from its files: red its copper, green the pads with solder, blue the holes under the paint. */
function traced(copper, side, w, h, middle, size, soldered) {
  const canvas = sheet(w, h), g = canvas.getContext("2d"), layer = side ? copper.layers.length - 1 : 0;
  g.fillStyle = "#000"; g.fillRect(0, 0, w, h);
  g.setTransform(w / size.x, 0, 0, h / size.z, w / 2 - middle[0] * w / size.x, h / 2 - middle[1] * h / size.z);
  // Each in its own colour, and none over another's.
  g.globalCompositeOperation = "lighter";
  const alone = (colour, draw) => { g.fillStyle = g.strokeStyle = colour; draw(); };
  const poly = (pts) => { g.beginPath(); pts.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); g.fill(); };
  const pad = (p, less = 0) => {
    const [pw, ph] = p.size.map((v) => Math.max(0.02, v - less * 2)), high = p.shape === "circle" ? pw : ph;
    g.save(); g.translate(...p.at); g.rotate(-p.turn * Math.PI / 180);
    g.beginPath(); g.roundRect(-pw / 2, -high / 2, pw, high, { circle: pw / 2, oval: Math.min(pw, ph) / 2, roundrect: (p.round ?? 0) * Math.min(pw, ph) }[p.shape] ?? 0); g.fill();
    for (const q of less ? [] : p.polys ?? []) poly(q);
    g.restore();
  };
  const on = copper.pads.filter((p) => p.layers.includes(layer));
  alone("#f00", () => {
    for (const z of copper.zones) if (z.layer === layer) poly(z.pts);
    g.lineCap = "round";
    for (const x of copper.tracks) if (x.layer === layer) { g.lineWidth = x.w; g.stroke(new Path2D(x.pts.length === 3 ? arc(x.pts) : `M${x.pts[0].join(" ")}L${x.pts[1].join(" ")}`)); }
    for (const v of copper.vias) { g.beginPath(); g.arc(...v.at, v.d / 2, 0, 7); g.fill(); }
    for (const p of on) pad(p);
  });
  // Rounded as a drop is: a little less of it each time.
  for (const p of on) if (soldered.has(p.ref)) { const most = Math.min(...p.size) * 0.3; for (let i = 0; i < 5; i++) alone("#003000", () => pad(p, most * i / 5)); }
  alone("#00f", () => { for (const v of copper.vias) { g.beginPath(); g.arc(...v.at, v.hole / 2, 0, 7); g.fill(); } });
  const t = new THREE.CanvasTexture(canvas);
  // As the model's own pictures are: their first row is the board's back edge.
  t.flipY = false;
  t.generateMipmaps = false; t.minFilter = THREE.LinearFilter;
  return t;
}

/** Red copper, green bare metal (whole: gold; less: under solder, and how much of it), blue ink, alpha holes under the paint. */
const MAPS = `uniform sampler2D made, colour, surface;
void main() {
	vec4 is = texture2D( made, at ), how = texture2D( surface, at );
	vec3 c = texture2D( colour, at ).rgb;
	float metal = smoothstep( 0.3, 0.7, how.b ), ink = ( 1.0 - metal ) * smoothstep( 0.1, 0.75, min( c.r, min( c.g, c.b ) ) ) * ( 1.0 - smoothstep( 0.6, 1.0, how.r ) );
	float bare = ( 1.0 - metal ) * ( 1.0 - ink ) * step( how.r, 0.15 ) * step( min( c.r, min( c.g, c.b ) ), 0.12 );
	// Neither paint nor ink nor metal: the board itself, that has holes and solder at once.
	gl_FragColor = vec4( is.r * ( 1.0 - bare ), bare > 0.5 ? 0.3 : metal * ( is.g > 0.02 ? 0.4 + 0.35 * min( 1.0, is.g * 1.06 ) : 1.0 ), ink, bare > 0.5 ? 1.0 : is.b * ( 1.0 - metal ) * 0.6 );
}`;

/** How much of the room each point of the board sees over what is on it: the highest thing each way, near and far. */
const SEES = `uniform sampler2D heights; uniform vec2 size;
void main() {
	float all = 0.0;
	for ( int i = 0; i < 24; i ++ ) {
		float a = ( float( i ) + 0.5 ) * 0.2617994, top = 0.0;
		for ( int j = 0; j < 16; j ++ ) {
			float r = 0.08 * pow( 1.35, float( j ) );
			// The further, the more of it at once: else each step is seen.
			top = max( top, textureLod( heights, at + vec2( cos( a ), sin( a ) ) * r / size, log2( max( 1.0, r * 0.3 * ${HEIGHTS.toFixed(1)} / size.x ) ) ).r / r );
		}
		all += top * top / ( 1.0 + top * top );
	}
	gl_FragColor = vec4( vec3( 1.0 - all / 24.0 ), 1.0 );
}`;

/** How high what is on each side of the board is, seen from right over it, in millimetres. */
function heights(renderer, model, parts, box, thick) {
  const size = box.getSize(V()), middle = box.getCenter(V()), seen = parts.map((p) => p.visible), board = model.getObjectByName("PCB"), was = [renderer.getRenderTarget(), renderer.shadowMap.enabled];
  const flat = new THREE.ShaderMaterial({ side: THREE.DoubleSide, uniforms: { side: { value: 1 } }, vertexShader: "varying float high; uniform float side; void main() { vec4 p = modelMatrix * vec4( position, 1.0 ); high = p.y * side; gl_Position = projectionMatrix * viewMatrix * p; }",
    fragmentShader: `varying float high; void main() { gl_FragColor = vec4( max( 0.0, high - ${(thick / 2).toFixed(4)} ), 0.0, 0.0, 1.0 ); }` });
  const scene = new THREE.Scene();
  scene.overrideMaterial = flat;
  const home = model.parent;
  scene.add(model);
  board.visible = false;
  for (const p of parts) p.visible = true;
  renderer.shadowMap.enabled = false;
  const both = [1, -1].map((side) => {
    const to = new THREE.WebGLRenderTarget(HEIGHTS, HEIGHTS, { format: THREE.RedFormat, type: THREE.HalfFloatType, minFilter: THREE.LinearMipmapLinearFilter, generateMipmaps: true });
    const eye = new THREE.OrthographicCamera(-size.x / 2, size.x / 2, size.z / 2, -size.z / 2, 1, 1000);
    eye.position.set(middle.x, side * 500, middle.z);
    // Its first row is the board's back edge and x goes to the right, from under it too, as in the board's own pictures.
    eye.up.set(0, 0, 1);
    eye.lookAt(middle.x, 0, middle.z);
    if (side > 0) { eye.left *= -1; eye.right *= -1; eye.updateProjectionMatrix(); }
    flat.uniforms.side.value = side;
    renderer.setRenderTarget(to);
    renderer.setClearColor(0, 0); renderer.clear();
    renderer.render(scene, eye);
    return to;
  });
  renderer.setRenderTarget(was[0]); renderer.shadowMap.enabled = was[1];
  board.visible = true;
  parts.forEach((p, i) => { p.visible = seen[i]; });
  scene.remove(model); home?.add(model);
  flat.dispose();
  return both;
}

/** What a part is made of, from the colour that its model has: a model says no more than that. */
function stuff(m, refs) {
  const { r, g, b } = m.color, grey = Math.max(r, g, b) - Math.min(r, g, b) < 0.09 * Math.max(r, g, b) + 0.02, light = (r + g + b) / 3;
  const kind = /^[A-Z]+/.exec(refs[0] ?? "")?.[0] ?? "", chip = ["U", "Q", "D", "IC"].includes(kind), small = ["R", "C", "L", "FB", "F"].includes(kind);
  const set = (colour, roughness, metalness = 0) => { m.color.setRGB(...colour); m.roughness = roughness; m.metalness = metalness; };
  if (/gold/i.test(m.name)) return set(ENIG, 0.3, 1);
  if (/tin/i.test(m.name)) return set(TIN, 0.3, 1);
  if (/ink/i.test(m.name)) return;
  // A big capacitor's can, or a tin end: models have both of a bluish grey.
  if (light > 0.4 && b > r * 1.02) return m.can ? set([0.68, 0.68, 0.69], 0.5, 1) : set(TIN, 0.3, 1);
  if (grey && light < 0.09) return set([Math.max(0.015, r * 0.5), Math.max(0.015, g * 0.5), Math.max(0.017, b * 0.5)], chip ? 0.42 : 0.5);
  if (grey && light > 0.4 && light < 0.85 && (small || chip)) return set(TIN, 0.32, 1);
  // A radio's shield.
  if (kind === "U" && grey && light >= 0.85) return set([0.62, 0.62, 0.61], 0.4, 1);
  if (grey && light > 0.2 && light < 0.5 && kind === "J") return set([0.7, 0.695, 0.67], 0.32, 1);
  // The bare copper of a chip's legs, which are tinned.
  if (chip && r > 0.5 && g < 0.4 && b < 0.3) return set(TIN, 0.32, 1);
  if (kind === "J" && r > 0.5 && g > 0.3 && b < 0.1) return set(ENIG, 0.3, 1);
  // A ceramic capacitor.
  if (kind === "C" && r > g && g > b * 2) return set([0.4, 0.27, 0.14], 0.45);
  m.roughness = light > 0.4 ? 0.5 : 0.42;
}

/** What is written on a chip whose model has nothing on it: what it is, as the laser marks it. */
function marked(part, value, made) {
  let body = null;
  part.traverse((o) => { if (o.isMesh && o.material.color.r + o.material.color.g + o.material.color.b < 0.3 && (!body || o.geometry.index?.count > body.geometry.index?.count)) body = o; });
  // One with so many sides has its own letters already, or with so many on its top, of whichever colour.
  if (!body || !value || (body.geometry.index?.count ?? 0) > 3000) return;
  const p = body.geometry.attributes.position, i = body.geometry.index, at = (n) => V().fromBufferAttribute(p, i ? i.getX(n) : n).applyMatrix4(body.matrixWorld);
  const whole = new THREE.Box3().setFromObject(part), side = whole.max.y + whole.min.y > 0 ? 1 : -1, top = side > 0 ? whole.max.y : whole.min.y, flat = new THREE.Box3();
  let area = 0, letters = 0;
  part.traverse((o) => {
    if (!o.isMesh) return;
    const p = o.geometry.attributes.position, i = o.geometry.index, v = V();
    for (let n = 0, on = 0, all = i?.count ?? p.count; n < all; n++) {
      on = (n % 3 ? on : 0) + (Math.abs(v.fromBufferAttribute(p, i ? i.getX(n) : n).applyMatrix4(o.matrixWorld).y - top) < 0.06);
      if (n % 3 === 2 && on === 3) letters++;
    }
  });
  if (letters > 120) return;
  for (let n = 0, all = i?.count ?? p.count; n < all; n += 3) {
    const [a, b, c] = [at(n), at(n + 1), at(n + 2)];
    if ([a, b, c].some((v) => Math.abs(v.y - top) > 0.01)) continue;
    for (const v of [a, b, c]) flat.expandByPoint(v);
    area += b.sub(a).cross(c.sub(a)).length() / 2;
  }
  const size = flat.getSize(V());
  if (flat.isEmpty() || area < size.x * size.z * 0.8 || Math.min(size.x, size.z) < 1.3) return;
  // Along the part, as its maker holds it: turned on the board, it is turned with it.
  const along = V(1, 0, 0).transformDirection(part.matrixWorld), turned = Math.abs(along.x) > 0.7 ? (along.x > 0 ? 0 : 2) : Math.abs(along.z) > 0.7 ? (along.z > 0 ? 3 : 1) : -1;
  if (turned < 0) return;
  const [w, h] = turned % 2 ? [size.z, size.x] : [size.x, size.z], dots = 96, canvas = sheet(Math.round(w * dots), Math.round(h * dots)), g = canvas.getContext("2d");
  const words = value.length > 7 ? (/^(.{3,}\d)([A-Z].*)$/.exec(value)?.slice(1) ?? value.match(new RegExp(`.{1,${Math.ceil(value.length / 2)}}`, "g"))) : [value];
  g.fillStyle = LASER; g.textAlign = "center"; g.textBaseline = "middle";
  g.font = "600 100px Outfit, sans-serif";
  const high = Math.min(canvas.height * 0.2, 100 * canvas.width * 0.72 / Math.max(...words.map((x) => g.measureText(x).width)));
  g.font = `600 ${high}px Outfit, sans-serif`;
  words.forEach((x, n) => g.fillText(x, canvas.width / 2, canvas.height / 2 + (n - (words.length - 1) / 2) * high * 1.25));
  // Its first leg.
  g.beginPath(); g.arc(canvas.height * 0.13, canvas.height * 0.87, canvas.height * 0.045, 0, 7); g.fill();
  const map = new THREE.CanvasTexture(canvas);
  map.colorSpace = THREE.SRGBColorSpace; map.anisotropy = 8;
  const label = new THREE.Mesh(new THREE.PlaneGeometry(w, h), new THREE.MeshStandardMaterial({ map, transparent: true, depthWrite: false, roughness: 0.75, polygonOffset: true, polygonOffsetFactor: -2 }));
  const middle = flat.getCenter(V());
  label.position.set(middle.x, top + side * 0.012, middle.z);
  label.rotation.set(-side * Math.PI / 2, 0, side * turned * Math.PI / 2);
  label.receiveShadow = true;
  made.push(map, label.geometry, label.material);
  return label;
}

/** @model, as Kelvin makes it, looking as it will be made; @copper is what /api/board says of it. What is given back
 *  has `turn(matrix)`, for where the board is each time it moves, `bare(is)`, for when it is seen without its parts,
 *  and `drop()`. It is made a little at a time, so that the window does not stop, and
 *  left, giving nothing back, once it is not @wanted. */
export async function plate(model, parts, copper, renderer, wanted) {
  model.updateMatrixWorld(true);
  const faces = {}, others = new Set(), refs = new Map();
  model.traverse((o) => {
    if (!o.isMesh) return;
    const side = ["Board top", "Board bottom"].indexOf(o.material.name);
    if (side >= 0) { faces[side] = o; return; }
    if (o.material.name === "Board edge FR4") { o.material.color.setRGB(...FR4); o.material.roughness = 0.7; return; }
    if (o.material.name === "Plated holes") { o.material.color.setRGB(...ENIG); o.material.roughness = 0.38; return; }
    let part = o;
    while (part && !part.userData.reference) part = part.parent;
    if (!refs.has(o.material)) refs.set(o.material, []);
    if (part) refs.get(o.material).push(part.userData.reference);
    if (o.material.color.b > o.material.color.r * 1.02 && new THREE.Box3().setFromObject(o).getSize(V()).y > 3) o.material.can = true;
    others.add(o.material);
  });
  const board = new THREE.Box3().setFromObject(model.getObjectByName("PCB")), size = board.getSize(V()), made = [];
  const around = new THREE.Box3().setFromObject(model).expandByScalar(1), wide = around.getSize(V());
  await breath();
  const over = heights(renderer, model, parts, around, size.y);
  await done(renderer.getContext());
  const drop = () => { for (const t of [...made, ...over]) t.dispose(); };
  const into = { value: new THREE.Matrix4() }, there = { value: 1 };
  const on = new Set([...refs.values()].flat()), box = copper.outline ?? [0, 0, 0, 0], middle = [box[0] + box[2] / 2, box[1] + box[3] / 2];
  for (const [side, o] of Object.entries(faces).map(([k, v]) => [Number(k), v])) {
    const from = o.material, name = copper.mask[side]?.toLowerCase() ?? "", own = /^#[0-9a-f]{6}/.exec(name)?.[0];
    const paint = own ? [1, 1.18].map((k) => new THREE.Color(own).multiplyScalar(k).toArray()) : PAINT[name] ?? PAINT.green;
    const w = Math.min(FINE, from.map.image.width), h = Math.round(w * size.z / size.x), is = traced(copper, side, w, h, middle, size, on);
    await breath();
    for (const t of [from.map, from.metalnessMap]) { t.generateMipmaps = false; t.minFilter = THREE.LinearFilter; }
    const maps = await drawn(renderer, w, h, MAPS, { made: is, colour: from.map, surface: from.metalnessMap }, wanted);
    // Where its sides end, in the picture of what is on it.
    const at = new THREE.Vector4((board.min.x - around.min.x) / wide.x, (board.min.z - around.min.z) / wide.z, size.x / wide.x, size.z / wide.z);
    const sees = await drawn(renderer, 640, 640, SEES, { heights: over[side].texture, size: new THREE.Vector2(wide.x, wide.z) }, wanted, { format: THREE.RedFormat });
    is.dispose();
    for (const t of new Set([from.map, from.metalnessMap, from.normalMap, from.clearcoatMap])) if (t) { t.dispose(); t.image?.close?.(); }
    made.push(maps, sees);
    if (!wanted()) { drop(); return null; }
    const m = o.material = new THREE.MeshStandardMaterial({ name: from.name, roughness: 1, metalness: 1 });
    from.dispose();
    const its = { maps: { value: maps.texture }, sees: { value: sees.texture }, there, where: { value: at }, dots: { value: new THREE.Vector2(w, h) }, dot: { value: size.x / w } };
    m.onBeforeCompile = (s) => {
      Object.assign(s.uniforms, its);
      const v3 = (c) => `vec3( ${c.map((x) => x.toFixed(4)).join(", ")} )`;
      s.vertexShader = s.vertexShader.replace("#include <common>", "#include <common>\nvarying vec2 vOn;").replace("#include <begin_vertex>", "#include <begin_vertex>\nvOn = uv;");
      s.fragmentShader = s.fragmentShader.replace("#include <common>", `#include <common>
varying vec2 vOn; uniform sampler2D maps, sees; uniform float there, dot_; uniform vec2 dots; uniform vec4 where;
float solderOf( vec4 m ) { return step( 0.35, m.g ) * ( 1.0 - smoothstep( 0.78, 0.9, m.g ) ) * there; }
float highOf( vec4 m ) {
	float pad = smoothstep( 0.35, 0.5, m.g ), full = clamp( ( m.g - 0.4 ) / 0.35, 0.0, 1.0 ) * solderOf( m );
	return m.r * ${UP.copper} * ( 1.0 - 0.75 * m.b ) + m.b * ${UP.ink} + full * ${UP.solder} - m.a * ( 1.0 - pad ) * ${UP.hole};
}`.replace("dot_", "wide"))
        .replace("#include <color_fragment>", `#include <color_fragment>
	vec4 is = texture2D( maps, vOn );
	float bare = step( 0.9, is.a ), metal = smoothstep( 0.33, 0.45, is.g ) * ( 1.0 - bare ), tin = solderOf( is ), ink = smoothstep( 0.2, 0.8, is.b );
	vec3 its = mix( ${v3(paint[0])}, ${v3(paint[1])}, is.r );
	its *= 1.0 - 0.6 * smoothstep( 0.2, 0.6, is.a );
	its = mix( its, vec3( 0.87, 0.87, 0.85 ), ink );
	its = mix( its, mix( ${v3(ENIG)}, ${v3(TIN)}, tin ), metal );
	diffuseColor.rgb = mix( its, ${v3(FR4)} * 0.35, bare );`)
        .replace("#include <roughnessmap_fragment>", "float roughnessFactor = mix( mix( mix( 0.5, 0.42, is.r ), 0.62, ink ), mix( 0.38, 0.24, tin ), metal );")
        .replace("#include <metalnessmap_fragment>", "float metalnessFactor = metal;")
        .replace("#include <normal_fragment_maps>", `{
	// Its relief, from how high it is at each side: in a picture's own dots, or in the screen's if those are bigger.
	vec2 px = max( 1.0 / dots, fwidth( vOn ) * 0.5 );
	vec2 rise = vec2( highOf( texture2D( maps, vOn + vec2( px.x, 0.0 ) ) ) - highOf( texture2D( maps, vOn - vec2( px.x, 0.0 ) ) ), highOf( texture2D( maps, vOn + vec2( 0.0, px.y ) ) ) - highOf( texture2D( maps, vOn - vec2( 0.0, px.y ) ) ) ) / ( 2.0 * px );
	vec3 dx = dFdx( - vViewPosition ), dy = dFdy( - vViewPosition ), r1 = cross( dy, normal ), r2 = cross( normal, dx );
	float det = dot( dx, r1 ) * faceDirection;
	normal = normalize( abs( det ) * normal - sign( det ) * ( dot( rise, dFdx( vOn ) ) * r1 + dot( rise, dFdy( vOn ) ) * r2 ) );
}`)
        .replace("#include <aomap_fragment>", `{
	float s = mix( 1.0, texture2D( sees, where.xy + vOn * where.zw ).r, there );
	reflectedLight.indirectDiffuse *= s; reflectedLight.indirectSpecular *= mix( s, 1.0, 0.35 * metalnessFactor ) * mix( 1.0, ${SHINES}, metalnessFactor );
}`);
      s.fragmentShader = s.fragmentShader.replace("uniform float there, wide;", "uniform float there;");
    };
    m.customProgramCacheKey = () => `board ${paint}`;
  }
  // A part, too, sees less of the room down by the board and beside another.
  const near = { upper: { value: over[0].texture }, lower: { value: over[1].texture }, into, around: { value: new THREE.Vector4(around.min.x, around.min.z, wide.x, wide.z) }, half: { value: size.y / 2 } };
  for (const m of others) {
    stuff(m, refs.get(m));
    m.onBeforeCompile = (s) => {
      Object.assign(s.uniforms, near);
      s.vertexShader = s.vertexShader.replace("#include <common>", "#include <common>\nuniform mat4 into; varying vec3 vOver, vFaces;")
        .replace("#include <project_vertex>", "#include <project_vertex>\nvOver = ( into * modelMatrix * vec4( transformed, 1.0 ) ).xyz; vFaces = mat3( into ) * mat3( modelMatrix ) * objectNormal;");
      s.fragmentShader = s.fragmentShader.replace("#include <common>", `#include <common>
varying vec3 vOver, vFaces; uniform sampler2D upper, lower; uniform vec4 around; uniform float half_;
float over( vec2 p, float r ) { vec2 at = ( p - around.xy ) / around.zw; float far = log2( max( 1.0, r * 0.5 * ${HEIGHTS.toFixed(1)} / around.z ) ); return vOver.y > 0.0 ? textureLod( upper, at, far ).r : textureLod( lower, at, far ).r; }`)
        .replace("#include <aomap_fragment>", `{
	vec3 n = normalize( vFaces ) * faceDirection;
	float high = abs( vOver.y ) - half_, up = n.y * sign( vOver.y ), all = 0.0;
	for ( int i = 0; i < 12; i ++ ) {
		float a = float( i ) * 2.399963, r = 0.12 * pow( 1.38, float( i ) );
		vec2 d = vec2( cos( a ), sin( a ) );
		// Only what is before this face, and from a little off it, so that it does not hide itself.
		vec2 to = d * r; float before = dot( d, n.xz ); if ( before < 0.0 && up < 0.7 ) to = - to;
		float top = max( 0.0, over( vOver.xz + n.xz * 0.06 + to, r ) - high - 0.03 ) / r;
		all += top * top / ( 1.0 + top * top );
	}
	// A wall sees half a room at the most, and less of it down by the board.
	float s = ( 1.0 - all / 12.0 * 0.9 ) * mix( mix( 0.5, 1.0, smoothstep( 0.0, 1.2, high ) ), 1.0, smoothstep( 0.2, 0.9, up ) );
	reflectedLight.indirectDiffuse *= s; reflectedLight.indirectSpecular *= mix( s, 1.0, 0.35 * metalnessFactor ) * mix( 1.0, ${SHINES}, metalnessFactor );
}`);
      s.uniforms.half_ = near.half;
    };
    m.customProgramCacheKey = () => "on a board";
  }
  const labels = new THREE.Group();
  model.traverse((o) => { if (/^(U|IC)\d/.test(o.userData.reference ?? "")) { const l = marked(o, o.userData.value, made); if (l) labels.add(l); } });
  return {
    labels,
    turn(matrix) { into.value.copy(matrix).invert(); },
    bare(is) { there.value = is ? 0 : 1; labels.visible = !is; },
    drop,
  };
}
