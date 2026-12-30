// Kode's cutting mat, under what is on the table: Kody Blue, 1 cm squares, a
// heavier line every 5 cm, the centimetres along two edges, and the logo in
// Light Grey (the manual allows it in neither yellow nor blue).

import * as THREE from "three";

/** A mat shines little: the room's light on it would wash its blue out. */
const DULL = { roughness: 0.9, specularIntensity: 0.25 };
const LIGHT_GREY = "#DED7CD";
export const THICK = 2;
/** The sizes cutting mats are sold in, in mm: each paper's, and a border. */
export const SIZES = [
  { name: "A5", w: 220, d: 150 }, { name: "A4", w: 300, d: 220 }, { name: "A3", w: 450, d: 300 },
  { name: "A2", w: 600, d: 450 }, { name: "A1", w: 900, d: 600 }, { name: "A0", w: 1200, d: 900 },
];
/** How much of it is to be seen round what is on it. */
const ROUND = 8;

/** The smallest one where what stands on @box fits; the biggest, if none. */
export const sizeFor = ({ min, max }) => SIZES.find((s) => max.x - min.x + 2 * ROUND <= s.w && max.z - min.z + 2 * ROUND <= s.d) ?? SIZES.at(-1);

export function mat({ name, w, d }, anisotropy) {
  const g = new THREE.Group(), r = 9;
  const s = new THREE.Shape();
  s.moveTo(r, 0).lineTo(w - r, 0).quadraticCurveTo(w, 0, w, r).lineTo(w, d - r).quadraticCurveTo(w, d, w - r, d)
    .lineTo(r, d).quadraticCurveTo(0, d, 0, d - r).lineTo(0, r).quadraticCurveTo(0, 0, r, 0);
  // A little under the lines drawn on it: seen from far, in a triangle this big, closer ones are lost.
  const under = 0.4;
  const slab = new THREE.Mesh(new THREE.ExtrudeGeometry(s, { depth: THICK - under, bevelEnabled: false, curveSegments: 16 }),
    new THREE.MeshPhysicalMaterial({ color: "#028AC2", ...DULL }));
  slab.rotation.x = Math.PI / 2;
  slab.position.set(-w / 2, -under, -d / 2);
  slab.receiveShadow = slab.castShadow = true;

  // 8 pixels a millimetre, as far as a graphics card takes it; 1 cm of margin.
  // A big one is seen from further: its lines and its words grow with it.
  const k = Math.min(8, 4096 / w), big = Math.min(2.5, Math.max(0.8, w / 300)), m = 10 * k, c = document.createElement("canvas");
  c.width = Math.round(w * k); c.height = Math.round(d * k);
  // Drawn in white on black, and only how much there is of it is kept: a quarter of a picture in colours.
  const x = c.getContext("2d", { alpha: false }), map = new THREE.CanvasTexture(c);
  Object.assign(map, { format: THREE.RedFormat, anisotropy });
  const line = (heavy, x0, y0, x1, y1) => {
    x.strokeStyle = heavy ? "rgba(255,255,255,0.55)" : "rgba(255,255,255,0.22)"; x.lineWidth = (heavy ? 0.375 : 0.19) * k * big;
    x.beginPath(); x.moveTo(x0, y0); x.lineTo(x1, y1); x.stroke();
  };
  const said = `Cutting mat ${name} · ${w / 10} × ${d / 10} cm`, cream = { value: new THREE.Vector4() };
  const draw = (logo) => {
    const across = (w - 20) / 10, down = (d - 20) / 10, words = 6 * k * big;
    x.fillStyle = "#000"; x.fillRect(0, 0, c.width, c.height);
    for (let i = 0; i <= across; i++) line(i % 5 === 0, m + i * m, m, m + i * m, c.height - m);
    for (let i = 0; i <= down; i++) line(i % 5 === 0, m, c.height - m - i * m, c.width - m, c.height - m - i * m);
    x.fillStyle = "#fff"; x.textAlign = "center"; x.textBaseline = "middle"; x.font = `700 ${Math.min(5 * big, 8) * k}px "DM Sans", sans-serif`;
    for (let i = 5; i < across; i += 5) x.fillText(String(i), m + i * m, c.height - m / 2);
    for (let i = 5; i < down; i += 5) x.fillText(String(i), m / 2, c.height - m - i * m);
    const left = m + 8 * k * big, foot = c.height - m - 12 * k * big;
    x.fillStyle = "#fff"; x.textAlign = "left"; x.textBaseline = "alphabetic"; x.font = `700 ${words}px Outfit, sans-serif`;
    if (logo) {
      const lw = 62 * k * big, lh = lw * logo.height / logo.width; const top = foot - 14 * k * big - lh;
      x.drawImage(whitened(logo, lw, lh), left, top, lw, lh);
      // Its corner, as three.js counts: from the left and from the bottom.
      cream.value.set(left / c.width, 1 - (foot + words) / c.height, (left + Math.max(lw, x.measureText(said).width)) / c.width, 1 - top / c.height);
    }
    x.fillText(said, left, foot);
    map.needsUpdate = true;
    // Once the graphics card has it, it is of no more use here.
    if (logo) map.onUpdate = () => { c.width = c.height = 0; };
  };
  draw();
  const logo = new Image();
  logo.src = "../brand/logos/kode-light-grey.svg";
  g.drawn = Promise.all([logo.decode(), document.fonts.load('700 48px "DM Sans"'), document.fonts.load("700 48px Outfit")]).then(() => draw(logo), () => {});
  const face = new THREE.Mesh(new THREE.PlaneGeometry(w, d), printed(new THREE.MeshPhysicalMaterial({ map, transparent: true, depthWrite: false, ...DULL }), cream));
  face.rotation.x = -Math.PI / 2;
  face.position.y = 0.03;
  face.receiveShadow = true;
  g.add(slab, face);
  return g;
}

/** @logo, all of it white. */
function whitened(logo, w, h) {
  const c = Object.assign(document.createElement("canvas"), { width: Math.ceil(w), height: Math.ceil(h) }), x = c.getContext("2d");
  x.drawImage(logo, 0, 0, c.width, c.height);
  x.globalCompositeOperation = "source-in";
  x.fillStyle = "#fff"; x.fillRect(0, 0, c.width, c.height);
  return c;
}

/** @m, whose picture says only how much ink there is: white, and the logo and what is under it, in the corner @cream,
 *  in Light Grey; the lines that go through there are too thin of ink to be of it. */
function printed(m, cream) {
  m.onBeforeCompile = (s) => {
    s.uniforms.cream = cream;
    s.fragmentShader = s.fragmentShader.replace("#include <common>", "#include <common>\nuniform vec4 cream;").replace("#include <map_fragment>", `{
	float ink = texture2D( map, vMapUv ).r;
	vec2 in_it = step( cream.xy, vMapUv ) * step( vMapUv, cream.zw );
	diffuseColor.rgb = mix( vec3( 1.0 ), vec3( ${new THREE.Color(LIGHT_GREY).toArray().map((v) => v.toFixed(4)).join(", ")} ), in_it.x * in_it.y * smoothstep( 0.55, 0.85, ink ) );
	diffuseColor.a *= ink;
}`);
  };
  m.customProgramCacheKey = () => "mat";
  return m;
}
