// The person's projects: those that were opened on this computer, and those of
// their Kode account. One that is in both is there once.

import { el } from "./make.js";
import { num, said, t } from "./words.js";

const HOME = "https://app.kode.diy/projects/edit/";
const WIDE = 940;
const OUT = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 16 17 7M9.5 7H17v7.5"/></svg>';
const MAC = /Mac/.test(navigator.platform);

export class Projects {
  constructor(sheet, account, opener, now) { Object.assign(this, { sheet, account, opener, now }); }

  /** What is known with nothing asked of the account: as the menu opens, for the window to have it from its first picture. */
  async know() {
    const who = this.account.is.account?.username;
    if (this.last?.who !== who) this.last = { who, here: null, account: null };
    const is = this.last;
    if (is.here) return;
    const k = await this.account.ask({ do: "projects", known: true }).catch(() => ({}));
    is.here ??= k.here ?? null; is.account ??= k.account ?? null; is.uploads ??= k.uploads;
  }

  /** At its size from the start: what is known is there at once, and what the account says now takes its place. */
  async open() {
    const turn = this.turn = (this.turn ?? 0) + 1;
    // Closed meanwhile, or something else is there.
    const gone = () => turn !== this.turn || !this.sheet.shown || !this.sheet.box.classList.contains("tall");
    const known = this.know(), is = this.last;
    is.wrong = null;
    this.sheet.open(t("My projects"), WIDE);
    this.sheet.box.classList.add("tall");
    this.drawn = null;
    this.draw(is);
    known.then(() => { if (!gone()) this.draw(is); });
    let now;
    try { now = await this.account.ask({ do: "projects" }); } catch (e) { now = { here: is.here ?? [], account: [], uploads: is.uploads, wrong: { text: e.message, with: [] } }; }
    // It could not be known now: what was known before is still the best there is.
    if (now.wrong) await known;
    Object.assign(is, { here: now.here, uploads: now.uploads, wrong: now.wrong }, now.wrong ? {} : { account: now.account });
    if (!gone()) this.draw(is);
  }

  /** @is as it is known now; its `account`, null while nothing is known of it. */
  draw(is) {
    const says = JSON.stringify([is, this.account.is.uploading]);
    if (says === this.drawn || !is.here) return;
    this.drawn = says;
    const all = is.account ?? [], kept = new Map(all.map((p) => [p.id, p])), here = new Set(is.here.map((p) => p.project));
    const mine = is.here.map((p) => {
      const open = p.path === this.now.opened?.path, both = kept.has(p.project), unsure = !is.account && !!p.project;
      const it = tile(open ? "div" : "button", { title: p.path, onclick: open ? null : () => { this.sheet.close(); this.opener.open(p.path); } },
        this.picture(p, kept.get(p.project)), p.title, open ? t("It's open") : both ? t("Also in your account") : unsure ? "\u00a0" : "");
      if (both || unsure || !is.who) return it;
      const going = this.account.is.uploading === p.path;
      // Off until Kode's web knows how a project here says its parts (cloud/upload.rs).
      return el("div.with", {}, it, el("button.up", { disabled: !is.uploads || !!this.account.is.uploading, title: is.uploads ? "" : t("Coming soon"), onclick: () => this.upload(p) },
        going ? t("Uploading…") : is.uploads ? t("Upload to Kode") : t("Upload to Kode, soon")));
    });
    const web = all.filter((p) => !here.has(p.id)).map((p) => {
      const a = tile("a", { href: HOME + encodeURIComponent(p.id), target: "_blank", rel: "noopener", title: t("See it on the web") }, squares(p.thumbnail) ?? none(p.title), p.title);
      a.lastChild.insertAdjacentHTML("beforeend", OUT);
      return a;
    });
    const waits = is.who && !is.account && !is.wrong;
    const part = (name, tiles, wrong) => (tiles.length || wrong ? [el("h3", {}, name, wrong ? el("span.wrong", { role: "alert" }, said(wrong)) : ""), el("div.tiles", {}, ...tiles)] : []);
    const box = this.sheet.box.querySelector(".in"), held = box.contains(document.activeElement) && [...box.querySelectorAll("button, a")].indexOf(document.activeElement);
    box.setAttribute("aria-busy", String(!!waits));
    box.replaceChildren(...part(MAC ? t("On this Mac") : t("On this computer"), mine), ...part(t("In your account"), waits ? Array.from({ length: 8 }, soon) : web, is.wrong),
      mine.length + web.length || waits || is.wrong ? "" : el("p.empty", {}, t("You don't have any yet. The ones you open show up here.")));
    if (held !== false && held >= 0) box.querySelectorAll("button, a")[held]?.focus({ focusVisible: false });
  }

  /** What would go up, before it does. */
  async upload(p) {
    const wrong = (why) => el("p.wrong", { role: "alert" }, why);
    let is;
    try { is = await this.account.ask({ do: "weigh", path: p.path }); } catch (e) { this.sheet.open(p.title, 480, wrong(e.message)); return; }
    const words = { firmware: t("The app's code"), hardware: t("Parts, wires and 3D design"), rest: t("Everything else in the project") };
    this.sheet.open(t("Upload {x} to Kode", p.title), 480,
      el("p", {}, t("You'll have it in your account and on the web. Only you can see it, and it stays on this computer too.")),
      el("ul.goes", {}, ...Object.entries(words).filter(([k]) => is[k]).map(([k, name]) => el("li", {}, name, el("span", {}, size(is[k]))))),
      el("div.do", {}, el("button.go", { onclick: () => this.go(p) }, t("Upload")), el("button.soft", { onclick: () => this.open() }, t("Cancel"))));
  }

  async go(p) {
    try { await this.account.ask({ do: "upload", path: p.path }); } catch (e) { this.account.failed({ of: "upload", said: { text: e.message, with: [] } }); return; }
    this.account.is = { ...this.account.is, uploading: p.path };
    await this.open();
    await this.account.follow();
    if (this.sheet.shown && !this.account.is.uploading) this.open();
  }

  /** How it looked the last time it was open here; or its picture in the account. */
  picture(p, kept) {
    const img = el("img", { alt: "", src: `../api/picture?path=${encodeURIComponent(p.path)}` });
    img.onerror = () => img.replaceWith(squares(kept?.thumbnail) ?? none(p.title));
    return img;
  }
}

/** @bytes as a person reads them. */
const size = (bytes) => (bytes < 1e6 ? `${num(Math.max(1, bytes / 1000))} KB` : `${num(bytes / 1e6, 1)} MB`);

/** One project, all of it to be pressed: @what it is, its @picture, its @name and @words about it. */
const tile = (what, does, picture, name, words = "") => el(`${what}.tile`, does, picture, el("div.is", {}, el("div", {}, el("b", {}, name), words && el("small", {}, words))));

/** The place of one that is not known yet, as big as it will be. */
const soon = () => el("div.tile.soon", { "aria-hidden": "true" }, el("div.none"), el("div.is", {}, el("b", {}, "\u00a0")));

/** For one with no picture: its first letter, on one of three colours that is always the same for it. */
const none = (name) => el(`div.none.t${[...name].reduce((n, c) => n + c.codePointAt(0), 0) % 3}`, { "aria-hidden": "true" }, [...name][0]?.toUpperCase() ?? "");

/** The account's picture of a project: rows of keys, each a colour of its palette. */
function squares(is) {
  if (!Array.isArray(is?.rows) || !is.rows.length) return null;
  const c = el("canvas", { width: is.rows[0].length, height: is.rows.length }), g = c.getContext("2d");
  is.rows.forEach((row, y) => [...row].forEach((k, x) => { if (is.palette?.[k]) { g.fillStyle = is.palette[k]; g.fillRect(x, y, 1, 1); } }));
  return c;
}
