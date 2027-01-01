// ui/still.js in node: when a scene has to be drawn again. node --test tests/test_still.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { Still } from "../ui/still.js";

const place = () => ({ elements: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1] });
const colour = () => ({ r: 1, g: 1, b: 1 });
const mesh = (id) => ({ id, matrixWorld: place(), geometry: { id, attributes: { position: { version: 0 } } }, material: { id, version: 0, opacity: 1, map: { version: 0 }, color: colour(), emissive: colour(), emissiveIntensity: 0 } });
const table = () => {
  const all = [{ id: 1, isLight: true, matrixWorld: place(), color: colour(), intensity: 2 }, mesh(2), mesh(3)];
  const scene = { all, updateMatrixWorld() {}, traverseVisible(f) { all.forEach(f); } }, camera = { matrixWorld: place(), projectionMatrix: place(), updateMatrixWorld() {} };
  const still = new Still(), changed = () => still.changed(scene, camera);
  assert.ok(changed(), "the first time");
  assert.ok(!changed(), "nothing has moved");
  return { all, camera, changed, still, scene };
};

test("each thing that is seen to change is drawn once", () => {
  const { all, camera, changed } = table(), [light, , last] = all;
  for (const [what, does] of Object.entries({
    "the camera": () => { camera.matrixWorld.elements[12] += 1; },
    "its zoom": () => { camera.projectionMatrix.elements[0] = 2; },
    "a light": () => { light.intensity = 1; },
    "a piece": () => { last.matrixWorld.elements[13] += 1; },
    "a turn": () => { last.matrixWorld.elements[1] = 0.01; },
    "a wire's shape": () => { last.geometry.attributes.position.version++; },
    "the panel's picture": () => { last.material.map.version++; },
    "a colour": () => { last.material.color.r = 0.5; },
    "one less": () => { all.pop(); },
    "another in its place": () => { all[1] = mesh(9); },
    "one more": () => { all.push(mesh(10)); },
  })) {
    does();
    assert.ok(changed(), what);
    assert.ok(!changed(), `${what}, once drawn`);
  }
});

test("the shadows change with what casts them, and not with who looks nor with a paint", () => {
  const { all, camera, still, scene } = table(), last = all[2];
  const shaded = () => { scene.updateMatrixWorld(); return still.shaded(scene); };
  last.castShadow = true;
  assert.ok(shaded(), "the first time");
  camera.matrixWorld.elements[12] += 1; last.material.map.version++; all[1].matrixWorld.elements[12] += 1;
  assert.ok(!shaded(), "the camera, a picture, and what casts none");
  for (const does of [() => { last.matrixWorld.elements[13] += 1; }, () => { last.geometry.attributes.position.version++; }, () => { all[0].matrixWorld.elements[12] += 1; }, () => { all.pop(); }]) {
    does();
    assert.ok(shaded(), String(does));
    assert.ok(!shaded(), `${does}, once drawn`);
  }
});

test("what trembles is not drawn, and what creeps is, sooner or later", () => {
  const { all, changed } = table(), { elements } = all[2].matrixWorld;
  for (let i = 0; i < 100; i++) { elements[12] = i % 2 ? 0.005 : -0.005; assert.ok(!changed()); }
  let drawn = 0;
  for (let i = 0; i < 100; i++) { elements[12] += 0.005; drawn += changed(); }
  assert.ok(drawn > 15 && drawn < 40, String(drawn));
});
