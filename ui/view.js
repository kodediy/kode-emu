// The app's view: a page of the project's (blueprint.json's `views`), in a
// window of its own over the table that is moved about and closed. kode-emu
// serves it, with the room it shares with the app (crates/kode-emu/src/room.rs).
// For whoever wants it in Kode too (where.js), under it is how that is, and what
// publishes it: only then does it leave this computer.

import { el } from "./make.js";
import { t } from "./words.js";

const $ = (id) => document.getElementById(id);
const svg = (path) => { const s = el("i"); s.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${path}</svg>`; return s.firstChild; };
const ICON = {
  phone: '<rect x="7" y="3" width="10" height="18" rx="2.5"/><path d="M11 18h2"/>',
  wide: '<rect x="3" y="5.5" width="18" height="13" rx="2.5"/>',
  out: '<path d="M9.5 5H6a1.5 1.5 0 0 0-1.5 1.5V18A1.5 1.5 0 0 0 6 19.5h11.5A1.5 1.5 0 0 0 19 18v-3.5M13.5 4.5h6v6M19 5l-8 8"/>',
  shut: '<path d="m6 6 12 12M18 6 6 18"/>',
};
/** Kept until the window closes: how it was, for when the page starts again. */
const kept = { get: (k) => sessionStorage.getItem(`view.${k}`), set: (k, v) => sessionStorage.setItem(`view.${k}`, v) };

export class View {
  /** @button opens and closes it, and is there only when there is a view; @room says when there is room for it to open by itself. */
  constructor(button, room) {
    Object.assign(this, { button, room, box: $("view"), views: [], at: Number(kept.get("at") ?? 0), wide: kept.get("wide") === "yes" });
    this.page = el("iframe", { title: t("App view") });
    // It is a page of somebody's: it does not take the window with it.
    this.page.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-modals");
    button.onclick = () => this.show(this.box.hidden);
    button.hidden = true;
    addEventListener("resize", () => { if (!this.box.hidden) this.stay(); });
  }

  /** What /api/stats says of the room; null, there is none. */
  hear(room) {
    const views = room?.views ?? [], key = JSON.stringify([views, room?.more, room?.kode]);
    if (key === this.key) return;
    const first = this.key === undefined || !this.views.length;
    Object.assign(this, { key, views, more: room?.more, kode: room?.kode });
    this.button.hidden = !views.length;
    if (this.at >= views.length) this.at = 0;
    if (!views.length) this.show(false, true);
    // It opens by itself: the person never has to know that the app has one.
    else if (first && kept.get("shut") !== "yes" && this.room()) this.show(true, true);
    else if (!this.box.hidden) this.draw();
  }

  show(on, alone) {
    if (!alone) kept.set("shut", on ? "no" : "yes");
    this.box.hidden = !on;
    this.button.setAttribute("aria-pressed", String(on));
    if (on) { this.draw(); this.stay(); } else { this.src = null; this.page.remove(); }
  }

  draw() {
    const is = this.views[this.at];
    const does = (icon, name, act) => el("button", { title: name, "aria-label": name, onclick: act }, svg(ICON[icon]));
    const go = el("a", { href: is.out ?? is.url, target: "_blank", rel: "noopener", title: t("Open in the browser"), "aria-label": t("Open in the browser") }, svg(ICON.out));
    const name = this.views.length < 2 ? el("b", {}, is.label) : el("select", { "aria-label": t("App view"), onchange: (e) => { this.at = e.target.selectedIndex; kept.set("at", this.at); this.draw(); } }, ...this.views.map((v, i) => el("option", { selected: i === this.at }, v.label)));
    const head = el("header", {}, name,
      does(this.wide ? "phone" : "wide", this.wide ? t("As on a phone") : t("Wider"), () => { this.wide = !this.wide; kept.set("wide", this.wide ? "yes" : "no"); this.draw(); this.stay(); }),
      go, does("shut", t("Close"), () => { this.show(false); this.button.focus({ focusVisible: false }); }));
    head.onpointerdown = (e) => this.move(head, e);
    this.box.classList.toggle("big", this.wide);
    this.box.querySelector("header")?.remove();
    this.box.prepend(head);
    if (!this.page.isConnected) this.box.append(this.page);
    this.box.querySelector("footer")?.remove();
    const foot = this.foot(is);
    if (foot) this.box.append(foot);
    // The file changed, or it is another: only then does it start again.
    const src = `${is.url}?${is.made}${this.kode && this.kode !== "out" ? "-kode" : ""}`;
    if (src !== this.src) this.page.src = this.src = src;
  }

  /** What there is to know under it: where it is, and what is missing for it to be in Kode. */
  foot(is) {
    const { account: who, publishing } = this.account?.is ?? {};
    if (!this.kode) return this.more ? el("footer", {}, el("p", {}, t("Its functions and collections only work in Kode."))) : null;
    const go = (name, act) => el("button.go", { disabled: !!publishing, onclick: act }, publishing ? t("Publishing…") : name);
    if (!who) return el("footer", {}, el("p", {}, t("To open it on your phone, sign in to Kode.")), el("button.go", { onclick: () => this.account.enter() }, t("Sign in")));
    if (this.kode === "out") return el("footer", {}, el("p", {}, t("It's only here for now. Publish it to open it on your phone: only you will see it.")), go(t("Publish"), () => this.publish()));
    if (this.kode === "changed") return el("footer", {}, el("p", {}, t("You've changed it since you published it.")), go(t("Publish again"), () => this.publish()));
    return el("footer", {}, el("p", {}, t("It's in your account. Open it and scan its code with your phone.")), is.out ? el("a.soft", { href: is.out, target: "_blank", rel: "noopener" }, t("Open")) : "");
  }

  async publish() {
    try {
      await this.account.ask({ do: "publish" });
      this.account.is = { ...this.account.is, publishing: true };
      this.draw(); this.account.follow();
    } catch (e) { this.account.failed({ of: "views", said: { text: e.message, with: [] } }); }
  }

  /** Who is signed in, or what goes up, is another. */
  told() {
    const { account: who, publishing } = this.account.is, key = `${!!who} ${!!publishing}`;
    if (key !== this.is && !this.box.hidden) this.draw();
    this.is = key;
  }

  move(head, e) {
    if (e.button || e.target.closest("button, a, select")) return;
    const r = this.box.getBoundingClientRect(), dx = e.clientX - r.left, dy = e.clientY - r.top;
    head.setPointerCapture(e.pointerId);
    head.onpointermove = (m) => this.stay(m.clientX - dx, m.clientY - dy);
    head.onpointerup = head.onpointercancel = () => { head.onpointermove = null; };
  }

  /** At @x and @y, or where it was: always with its bar at hand. */
  stay(x = this.box.offsetLeft, y = this.box.offsetTop) {
    this.box.style.left = `${Math.max(8, Math.min(innerWidth - this.box.offsetWidth - 8, x))}px`;
    this.box.style.top = `${Math.max(8, Math.min(innerHeight - 60, y))}px`;
  }
}
