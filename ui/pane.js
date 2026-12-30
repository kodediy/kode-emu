// A drawing that is moved about and seen from nearer, as the table is: dragged
// with the pointer, nearer or further with the wheel, always at the pointer. It
// is an svg with the drawing in its own millimetres.

const NS = "http://www.w3.org/2000/svg";
/** An svg's element, with what it has and what is in it. */
export function svg(what, has = {}, ...inside) {
  const e = document.createElementNS(NS, what);
  for (const [k, v] of Object.entries(has)) e.setAttribute(k, v);
  e.append(...inside);
  return e;
}
/** The way through three points of a circle, as KiCad keeps an arc. */
export function arc([[x0, y0], [x1, y1], [x2, y2]]) {
  const d = 2 * (x0 * (y1 - y2) + x1 * (y2 - y0) + x2 * (y0 - y1));
  if (Math.abs(d) < 1e-9) return `M${x0} ${y0}L${x2} ${y2}`;
  const a = x0 * x0 + y0 * y0, b = x1 * x1 + y1 * y1, c = x2 * x2 + y2 * y2;
  const cx = (a * (y1 - y2) + b * (y2 - y0) + c * (y0 - y1)) / d, cy = (a * (x2 - x1) + b * (x0 - x2) + c * (x1 - x0)) / d;
  const round = Math.PI * 2, at = (x, y) => Math.atan2(y - cy, x - cx), past = (p, q) => ((q - p) % round + round) % round;
  const from = at(x0, y0), on = past(from, at(x2, y2)), clockwise = past(from, at(x1, y1)) < on, long = clockwise ? on > Math.PI : on < Math.PI;
  const r = Math.hypot(x0 - cx, y0 - cy);
  return `M${x0} ${y0}A${r} ${r} 0 ${long ? 1 : 0} ${clockwise ? 1 : 0} ${x2} ${y2}`;
}

/** The box around @points, [x, y, w, h]. */
export function around(points) {
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const [x, y] of points) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
  return x0 <= x1 ? [x0, y0, x1 - x0, y1 - y0] : null;
}

/** Pressed and let go no further than this, in CSS pixels, it is a click. */
const CLICK = 5;
/** How far around the pointer something thin is looked for, in CSS pixels. */
const NEAR = [[0, 0], [4, 0], [-4, 0], [0, 4], [0, -4], [7, 7], [-7, 7], [7, -7], [-7, -7]];

export class Pane {
  /** In @host. @tap is told what elements are under a click, the ones nearest first. */
  constructor(host, tap) {
    this.host = host;
    this.root = svg("svg");
    this.all = svg("g");
    this.root.append(this.all);
    host.append(this.root);
    Object.assign(this, { x: 0, y: 0, k: 1, drawn: null, home: null });
    const down = new Map();
    let from = null;
    host.addEventListener("pointerdown", (e) => {
      if (e.button) return;
      host.setPointerCapture(e.pointerId);
      down.set(e.pointerId, e);
      from = down.size === 1 ? { x: e.clientX, y: e.clientY } : null;
    });
    host.addEventListener("pointermove", (e) => {
      const was = down.get(e.pointerId);
      if (!was) return;
      if (down.size === 2) {
        const other = [...down.values()].find((o) => o !== was), far = (a) => Math.hypot(a.clientX - other.clientX, a.clientY - other.clientY);
        this.nearer(far(e) / Math.max(1, far(was)), other.clientX, other.clientY);
      } else this.move(e.clientX - was.clientX, e.clientY - was.clientY);
      down.set(e.pointerId, e);
    });
    host.addEventListener("pointerup", (e) => {
      if (from && Math.hypot(e.clientX - from.x, e.clientY - from.y) < CLICK) {
        const seen = NEAR.map(([x, y]) => document.elementFromPoint(e.clientX + x, e.clientY + y)).filter((x) => x && this.root.contains(x));
        tap(seen);
      }
      down.delete(e.pointerId); from = null;
    });
    host.addEventListener("pointercancel", (e) => { down.delete(e.pointerId); from = null; });
    host.addEventListener("wheel", (e) => {
      e.preventDefault();
      this.nearer(Math.exp(-Math.max(-60, Math.min(60, e.deltaMode ? e.deltaY * 16 : e.deltaY)) * 0.006), e.clientX, e.clientY);
    }, { passive: false });
    host.addEventListener("dblclick", () => this.fit());
    this.watch = new ResizeObserver(() => { if (this.home && !this.byHand) this.fit(); });
    this.watch.observe(host);
  }

  /** @box of it, [x, y, w, h] in millimetres, is what is seen from now on; without one, the last. */
  fit(box = this.home) {
    if (!box) return;
    this.home = box;
    this.byHand = false;
    const { clientWidth: w, clientHeight: h } = this.host;
    if (!w || !h) return;
    // The bar is at the bottom, the buttons at the top and at the right.
    const left = 40, right = 90, top = 84, bottom = 100;
    this.k = Math.min((w - left - right) / box[2], (h - top - bottom) / box[3]);
    this.x = left + (w - left - right - box[2] * this.k) / 2 - box[0] * this.k;
    this.y = top + (h - top - bottom - box[3] * this.k) / 2 - box[1] * this.k;
    this.least = this.k / 3;
    this.draw();
  }

  move(x, y) { this.x += x; this.y += y; this.byHand = true; this.soon(); }
  nearer(by, cx, cy) {
    const r = this.host.getBoundingClientRect(), k = Math.min(Math.max(this.k * by, this.least ?? 0.1), 400), x = cx - r.left, y = cy - r.top;
    this.x = x - (x - this.x) * k / this.k;
    this.y = y - (y - this.y) * k / this.k;
    this.k = k;
    this.byHand = true;
    this.soon();
  }

  /** While it moves, what is already drawn is moved, and it is drawn sharp once it is still:
   *  a big sheet takes too long to be drawn sixty times a second. */
  soon() {
    const d = this.drawn;
    if (!d) return this.draw();
    const k = this.k / d.k;
    this.root.style.transform = `translate(${this.x - d.x * k}px, ${this.y - d.y * k}px) scale(${k})`;
    clearTimeout(this.wait);
    this.wait = setTimeout(() => this.draw(), 140);
  }
  draw() {
    clearTimeout(this.wait);
    this.drawn = { x: this.x, y: this.y, k: this.k };
    this.root.style.transform = "";
    this.all.setAttribute("transform", `translate(${this.x} ${this.y}) scale(${this.k})`);
  }

  gone() { clearTimeout(this.wait); this.watch.disconnect(); this.host.remove(); }
}
