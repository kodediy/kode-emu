// The person's projects: those that were opened on this computer, and those of
// their Kode account. One that is in both is there once.

import { el } from "./make.js";
import { said, t } from "./words.js";

const HOME = "https://app.kode.diy/projects/edit/";
const WIDE = 940;
const OUT = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 16 17 7M9.5 7H17v7.5"/></svg>';
const MAC = /Mac/.test(navigator.platform);

export class Projects {
  constructor(sheet, account, opener, now) { Object.assign(this, { sheet, account, opener, now }); }

  async open() {
    const title = t("My projects"), turn = this.turn = (this.turn ?? 0) + 1;
    this.sheet.open(title, WIDE, el("p", { role: "status" }, t("Looking for them…")));
    const waits = this.sheet.box.lastChild;
    let is;
    try { is = await this.account.ask({ do: "projects" }); } catch (e) { is = { here: [], account: [], wrong: { text: e.message, with: [] } }; }
    // Closed meanwhile, or something else is there.
    if (turn !== this.turn || !this.sheet.shown || !waits.isConnected) return;
    const kept = new Map(is.account.map((p) => [p.id, p])), here = new Set(is.here.map((p) => p.project));
    const mine = is.here.map((p) => {
      const open = p.path === this.now.opened?.path, both = kept.has(p.project) ? t("Also in your account") : "";
      return tile(open ? "div" : "button", { title: p.path, onclick: open ? null : () => { this.sheet.close(); this.opener.open(p.path); } },
        this.picture(p, kept.get(p.project)), p.title, open ? t("It's open") : both);
    });
    const web = is.account.filter((p) => !here.has(p.id)).map((p) => {
      const a = tile("a", { href: HOME + encodeURIComponent(p.id), target: "_blank", rel: "noopener", title: t("See it on the web") }, squares(p.thumbnail) ?? none(p.title), p.title);
      a.lastChild.insertAdjacentHTML("beforeend", OUT);
      return a;
    });
    const part = (name, tiles) => (tiles.length ? [el("h3", {}, name), el("div.tiles", {}, ...tiles)] : []);
    this.sheet.open(title, WIDE, is.wrong ? el("p.wrong", { role: "alert" }, said(is.wrong)) : "",
      ...part(MAC ? t("On this Mac") : t("On this computer"), mine), ...part(t("In your account"), web),
      mine.length + web.length ? "" : el("p", {}, t("You don't have any yet. The ones you open show up here.")));
  }

  /** How it looked the last time it was open here; or its picture in the account. */
  picture(p, kept) {
    const img = el("img", { alt: "", src: `../api/picture?path=${encodeURIComponent(p.path)}` });
    img.onerror = () => img.replaceWith(squares(kept?.thumbnail) ?? none(p.title));
    return img;
  }
}

/** One project, all of it to be pressed: @what it is, its @picture, its @name and @words about it. */
const tile = (what, does, picture, name, words = "") => el(`${what}.tile`, does, picture, el("div.is", {}, el("div", {}, el("b", {}, name), words && el("small", {}, words))));

/** For one with no picture: its first letter, on one of three colours that is always the same for it. */
const none = (name) => el(`div.none.t${[...name].reduce((n, c) => n + c.codePointAt(0), 0) % 3}`, { "aria-hidden": "true" }, [...name][0]?.toUpperCase() ?? "");

/** The account's picture of a project: rows of keys, each a colour of its palette. */
function squares(is) {
  if (!Array.isArray(is?.rows) || !is.rows.length) return null;
  const c = el("canvas", { width: is.rows[0].length, height: is.rows.length }), g = c.getContext("2d");
  is.rows.forEach((row, y) => [...row].forEach((k, x) => { if (is.palette?.[k]) { g.fillStyle = is.palette[k]; g.fillRect(x, y, 1, 1); } }));
  return c;
}
