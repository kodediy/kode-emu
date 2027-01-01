// How the table is doing, for whoever asks kode-emu (GET /api/look and
// /api/look.jpg): a change is checked with this, and nobody has to take over
// the screen of the person who is using it.

import { idOf } from "./words.js";

/** Pictures are counted over this long. */
const OVER_MS = 5000;
/** A picture this late is seen: the journal says so. */
const LATE_MS = 50;
/** Not a page that a person looks at: it draws when it is asked. */
const UNSEEN = new URLSearchParams(location.search).has("unseen");

const errors = [];
const note = (what) => { if (errors.length < 50) errors.push(String(what).slice(0, 500)); };
addEventListener("error", (e) => note(e.message ?? `it did not load: ${e.target?.src ?? e.target?.href}`), true);
addEventListener("unhandledrejection", (e) => note(e.reason?.stack ?? e.reason));
const said = console.error;
console.error = (...a) => { note(a.join(" ")); said.apply(console, a); };

export class Look {
  /** @status gives what the page tells the person, if anything. */
  constructor(link, stage, world, now, status, shelf, code, board, objects, print) {
    Object.assign(this, { link, stage, world, now, status, shelf, code, board, objects, print, at: [], drawn: [], answered: new Set() });
    this.watch(stage);
    stage.renderer.domElement.addEventListener("webglcontextlost", () => note("the graphics were lost"));
    shelf.onlaid = board.onlaid = print.onlaid = (its) => this.watch(its);
    const seen = () => {
      this.second = null;
      if (!UNSEEN) link.ask({ log: { is: "hidden", hidden: document.hidden } });
    };
    document.addEventListener("visibilitychange", seen);
    // It may open hidden, and then nothing changes to say so.
    if (document.hidden) { if (link.ws?.readyState === WebSocket.OPEN) seen(); else link.addEventListener("state", seen, { once: true }); }
    link.on("look", async ({ id, picture }) => {
      if (this.answered.has(id)) return;   // asked again meanwhile
      this.answered.add(id);
      const body = picture ? await this.picture() : JSON.stringify(this.figures());
      await fetch(`../api/look/${id}`, { method: "POST", body });
    });
  }

  /** The table in front: the project's, or over it the library's, the one with its board or a printer's bed. */
  get front() { return this.shelf.open && this.shelf.stage || this.board.open && this.board.at === "solid" && this.board.stage || this.print.open && this.print.stage || this.stage; }

  /** Counts @stage's pictures while it is the one in front. */
  watch(stage) {
    stage.moving.push(() => {
      if (stage !== this.front) return;
      // Asleep under something that is no table, it is only brought to now for a picture that was asked for.
      if (!stage.awake) return;
      if (stage !== this.counted || stage.woke !== this.woke) { this.counted = stage; this.woke = stage.woke; this.at.length = this.drawn.length = 0; this.second = null; }
      const at = performance.now();
      this.at.push(at);
      this.drawn.push(stage.drawn);
      while (at - this.at[0] > OVER_MS) { this.at.shift(); this.drawn.shift(); }
      // Hidden, it only draws when it is asked: what goes by between is nobody's wait.
      if (!UNSEEN && !document.hidden) this.keep(this.link, at);
    });
  }

  /** For kode-emu's journal: each second's pictures, and at once the ones that came late.
   *  `ours_ms` is what the page itself took to draw: the rest was waited for. */
  keep(link, at) {
    const s = this.second ??= { from: at, last: at, n: 0, worst: 0, ours: 0, errors: errors.length };
    const gap = at - s.last, ours = this.front.took;
    if (gap > LATE_MS) link.ask({ log: { is: "slow", for_ms: Math.round(gap), ours_ms: Math.round(ours), seen: this.shelf.open ? "library" : this.board.open ? "board" : this.print.open ? "print" : "table" } });
    if (errors.length > s.errors) link.ask({ log: { is: "page_error", text: errors.at(-1) } });
    s.last = at;
    s.n++;
    s.worst = Math.max(s.worst, gap);
    s.ours = Math.max(s.ours, ours);
    s.errors = errors.length;
    if (at - s.from < 1000) return;
    link.ask({ log: { is: "pictures", per_second: Math.round(1000 * (s.n - 1) / (at - s.from)), worst_ms: Math.round(s.worst), ours_ms: Math.round(s.ours * 10) / 10 } });
    this.second = { from: at, last: at, n: 1, worst: 0, ours: 0, errors: errors.length };
  }

  figures() {
    const { now, world, stage } = this;
    const front = this.front, at = front.awake ? this.at : [], library = this.shelf.open;
    if (performance.now() - stage.last > 200) stage.step(performance.now());
    const gaps = at.slice(1).map((t, i) => t - at[i]).sort((a, b) => a - b);
    const gl = stage.renderer.getContext(), info = gl.getExtension("WEBGL_debug_renderer_info");
    const of = (n) => +n.toFixed(4), c = stage.renderer.domElement;
    return {
      version: now.version, ready: now.ready, state: now.state, status: this.status(), errors,
      // Hidden, a window draws nothing, and its pictures say nothing.
      hidden: document.hidden,
      // The library is over the table: the pictures counted, and their cost, are its own.
      library,
      // The code covers it, and it is not drawn: only as it is asked.
      code: !!this.code?.open,
      // How its board is seen, if it is: "schematic", "copper" or "solid".
      board: this.board.figures(),
      // What is on the bed of a printer, and what for, if it is seen.
      print: this.print.figures(),
      // What a picture costs is known all the same: under 16 ms, there is time for 60 a second.
      draw_ms: document.hidden || this.board.at === "solid" || this.print.open ? this.cost() : null,
      pictures: gaps.length ? { per_second: of(1000 * gaps.length / (at.at(-1) - at[0])), usual_ms: of(gaps[gaps.length >> 1]), slow_ms: of(gaps[Math.floor(gaps.length * 0.99)]), worst_ms: of(gaps.at(-1)),
        // Those with something new: with nothing moving, the one before stays.
        drawn_per_second: of(1000 * (this.drawn.at(-1) - this.drawn[0]) / (at.at(-1) - at[0])) } : null,
      pace: now.pace ?? null, sim_ms: now.ms ?? null,
      size: [c.width, c.height], graphics: gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER),
      servos: Object.fromEntries((world?.servos ?? []).map(([sent, angle, torque], i) => [idOf(now, world.about.servos[i].part), { sent: of(sent), angle: of(angle), torque: of(torque) }])),
      wires: world?.wires?.figures() ?? null,
      // What was put on the table from the library, and whether the Kode Dot has it near or hears it.
      objects: this.objects.figures(),
      // Metres, z up, as in the project's scene.
      bodies: Object.fromEntries((world?.bodies ?? []).map((b) => [b.name, b.position.toArray().map(of)])),
    };
  }

  /** How long a picture takes, in ms, to its last dot: the usual one of some. */
  cost() {
    const stage = this.front, gl = stage.renderer.getContext(), dot = new Uint8Array(4);
    const took = Array.from({ length: 15 }, () => {
      const t = performance.now();
      stage.draw();
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, dot);
      return performance.now() - t;
    }).sort((a, b) => a - b);
    return +took[7].toFixed(1);
  }

  /** What is drawn, on the window's background; the cards and buttons over it are not in it. Nothing, if it came out empty. */
  async picture() {
    const front = this.front, wires = front === this.stage ? this.world?.wires : null;
    // With its wires, which take a moment as it opens.
    for (const until = performance.now() + 5000; wires?.laying && performance.now() < until;) await new Promise((r) => setTimeout(r, 50));
    wires?.rest();
    const from = front.renderer.domElement, to = document.createElement("canvas");
    front.drawNow();   // in this same turn: the browser drops a picture once shown; and before its size, which may be of another table
    const k = Math.min(1, 1600 / from.width);
    to.width = from.width * k; to.height = from.height * k;
    const g = to.getContext("2d");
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

  /** The middle of it, 480 x 300. */
  async small() {
    const all = await this.picture();
    if (!all) return null;
    const from = await createImageBitmap(all), to = document.createElement("canvas");
    to.width = 480; to.height = 300;
    const w = Math.min(from.width, from.height * 1.6) * 0.8, h = w / 1.6;
    to.getContext("2d").drawImage(from, (from.width - w) / 2, (from.height - h) / 2, w, h, 0, 0, 480, 300);
    from.close();
    return new Promise((done) => to.toBlob(done, "image/jpeg", 0.85));
  }
}
