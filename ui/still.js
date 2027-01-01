// Whether a scene would be drawn as it was the last time: then it is not
// drawn again, and a table on which nothing moves costs next to nothing.
// It looks at what is there and not at who changed it, so that nobody has to say.

/** What nobody sees: hundredths of a millimetre, and of a degree. */
const MOVED = 0.02, TURNED = 2e-4;

export class Still {
  constructor() { this.was = []; this.cast = []; }

  /** Is the shade of @scene other than when this last said yes? Neither the camera nor a paint changes it:
   *  who looks around the table, or a screen that moves, has the shadows that there were. */
  shaded(scene) {
    const { cast } = this;
    let n = 0, yes = false;
    const is = (v, off = 0) => {
      if (yes || !(Math.abs(cast[n] - v) <= off)) { cast[n] = v; yes = true; }
      n++;
    };
    const all = () => {
      n = 0;
      scene.traverseVisible((o) => {
        if (!o.isLight && !(o.castShadow && o.geometry)) return;
        is(o.id);
        const { elements } = o.matrixWorld;
        for (let i = 0; i < 16; i++) is(elements[i], i > 11 ? MOVED : TURNED);
        if (o.isLight) { if (o.target) for (let i = 12; i < 15; i++) is(o.target.matrixWorld.elements[i]); return; }
        is(o.geometry.id);
        const { position } = o.geometry.attributes;
        is((position?.data ?? position)?.version ?? 0);
        if (o.isInstancedMesh) { is(o.count); is(o.instanceMatrix.version); }
      });
    };
    all();
    if (cast.length !== n) { cast.length = n; yes = true; }
    if (yes) all();
    return yes;
  }

  /** Is anything of @scene, seen by @camera, other than when this last said yes? */
  changed(scene, camera) {
    const { was } = this;
    let n = 0, yes = false;
    const is = (v, off = 0) => {
      if (yes || !(Math.abs(was[n] - v) <= off)) { was[n] = v; yes = true; }
      n++;
    };
    const place = (e) => { for (let i = 0; i < 16; i++) is(e[i], i > 11 ? MOVED : TURNED); };
    const colour = (c) => { is(c.r); is(c.g); is(c.b); };
    const paint = (m) => {
      is(m.id); is(m.opacity); is(m.map?.version ?? 0);
      if (m.color) colour(m.color);
      if (m.emissive) { colour(m.emissive); is(m.emissiveIntensity); }
    };
    // What creeps adds up: @was is of the last picture, and not of the last time it was asked.
    const all = () => {
      n = 0;
      place(camera.matrixWorld.elements);
      for (const v of camera.projectionMatrix.elements) is(v);
      scene.traverseVisible((o) => {
        is(o.id);
        place(o.matrixWorld.elements);
        if (o.isLight) { colour(o.color); is(o.intensity); }
        if (!o.geometry) return;
        is(o.geometry.id);
        const { position } = o.geometry.attributes;
        is((position?.data ?? position)?.version ?? 0);
        if (o.isInstancedMesh) { is(o.count); is(o.instanceMatrix.version); }
        // Not a material's version: in clear ones with two sides, drawing them is what raises it.
        if (Array.isArray(o.material)) o.material.forEach(paint); else paint(o.material);
      });
    };
    scene.updateMatrixWorld();
    camera.updateMatrixWorld();
    all();
    if (was.length !== n) { was.length = n; yes = true; }
    if (yes) all();   // whole, as it is about to be drawn
    return yes;
  }
}
