// How the table is doing, for whoever asks kode-emu (GET /api/look and
// /api/look.jpg): a change is checked with this, and nobody has to take over
// the screen of the person who is using it.

/** Pictures are counted over this long. */
const OVER_MS = 5000;

const errors = [];
const note = (what) => { if (errors.length < 50) errors.push(String(what).slice(0, 500)); };
addEventListener("error", (e) => note(e.message ?? `it did not load: ${e.target?.src ?? e.target?.href}`), true);
addEventListener("unhandledrejection", (e) => note(e.reason?.stack ?? e.reason));
const said = console.error;
console.error = (...a) => { note(a.join(" ")); said.apply(console, a); };

export class Look {
  /** @status gives what the page tells the person, if anything. */
  constructor(link, stage, world, now, status) {
    Object.assign(this, { stage, world, now, status, at: [], answered: new Set() });
    const canvas = stage.renderer.domElement;
    canvas.addEventListener("webglcontextlost", () => note("the graphics were lost"));
    stage.moving.push(() => {
      const at = performance.now();
      this.at.push(at);
      while (at - this.at[0] > OVER_MS) this.at.shift();
    });
    link.on("look", async ({ id, picture }) => {
      if (this.answered.has(id)) return;   // asked again meanwhile
      this.answered.add(id);
      const body = picture ? await this.picture() : JSON.stringify(this.figures());
      await fetch(`../api/look/${id}`, { method: "POST", body });
    });
  }

  figures() {
    const { now, world, stage, at } = this;
    if (performance.now() - stage.last > 200) stage.step(performance.now());
    const gaps = at.slice(1).map((t, i) => t - at[i]).sort((a, b) => a - b);
    const gl = stage.renderer.getContext(), info = gl.getExtension("WEBGL_debug_renderer_info");
    const of = (n) => +n.toFixed(4), c = stage.renderer.domElement;
    return {
      version: now.version, ready: now.ready, state: now.state, status: this.status(), errors,
      // Hidden, a window draws nothing, and its pictures say nothing.
      hidden: document.hidden,
      pictures: gaps.length ? { per_second: of(1000 * gaps.length / (at.at(-1) - at[0])), usual_ms: of(gaps[gaps.length >> 1]), slow_ms: of(gaps[Math.floor(gaps.length * 0.99)]), worst_ms: of(gaps.at(-1)) } : null,
      pace: now.pace ?? null, sim_ms: now.ms ?? null,
      size: [c.width, c.height], graphics: gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER),
      servos: Object.fromEntries((world?.servos ?? []).map(([sent, angle, torque], i) => [world.about.servos[i].part, { sent: of(sent), angle: of(angle), torque: of(torque) }])),
      wires: world?.wires?.figures() ?? null,
      // Metres, z up, as in the project's scene.
      bodies: Object.fromEntries((world?.bodies ?? []).map((b) => [b.name, b.position.toArray().map(of)])),
    };
  }

  /** What is drawn, on the window's background; the cards and buttons over it are not in it. Nothing, if it came out empty. */
  picture() {
    const from = this.stage.renderer.domElement, to = document.createElement("canvas");
    const k = Math.min(1, 1600 / from.width);
    to.width = from.width * k; to.height = from.height * k;
    const g = to.getContext("2d");
    this.stage.drawNow();   // in this same turn: the browser drops a picture once shown
    g.drawImage(from, 0, 0, to.width, to.height);
    const dots = g.getImageData(0, 0, to.width, to.height).data;
    let there = false;
    for (let i = 3; i < dots.length && !there; i += 4 * 97) there = dots[i] > 200;   // the table itself is clear
    if (!there) return "";
    g.globalCompositeOperation = "destination-over";
    g.fillStyle = "#DED7CD";
    g.fillRect(0, 0, to.width, to.height);
    return new Promise((done) => to.toBlob(done, "image/jpeg", 0.85));
  }
}
