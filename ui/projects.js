// The person's projects: those that were opened on this computer, and those of
// their Kode account. One that is in both is there once.

import { el } from "./make.js";
import { said, t } from "./words.js";

const HOME = "https://app.kode.diy/projects/edit/";
const MAC = /Mac/.test(navigator.platform);

export class Projects {
  constructor(sheet, account, opener, now) { Object.assign(this, { sheet, account, opener, now }); }

  async open() {
    const title = t("My projects"), mine = this.turn = (this.turn ?? 0) + 1;
    this.sheet.open(title, 700, el("p", { role: "status" }, t("Looking for them…")));
    const waits = this.sheet.box.lastChild;
    let is;
    try { is = await this.account.ask({ do: "projects" }); } catch (e) { is = { here: [], account: [], wrong: { text: e.message, with: [] } }; }
    // Closed meanwhile, or something else is there.
    if (mine !== this.turn || !this.sheet.shown || !waits.isConnected) return;
    const kept = new Map(is.account.map((p) => [p.id, p])), here = new Set(is.here.map((p) => p.project));
    const place = MAC ? [t("On this Mac"), t("On this Mac and in your account")] : [t("On this computer"), t("On this computer and in your account")];
    const tiles = [
      ...is.here.map((p) => this.tile(p.title, this.picture(p, kept.get(p.project)), place[+kept.has(p.project)],
        p.path === this.now.opened?.path ? el("small", {}, t("It's open")) : el("button", { onclick: () => { this.sheet.close(); this.opener.open(p.path); } }, t("Open")), p.path)),
      ...is.account.filter((p) => !here.has(p.id)).map((p) => this.tile(p.title, squares(p.thumbnail) ?? none(p.title), t("In your account"),
        el("a.soft", { href: HOME + encodeURIComponent(p.id), target: "_blank", rel: "noopener" }, t("See it on the web")))),
    ];
    this.sheet.open(title, 700, is.wrong ? el("p.wrong", { role: "alert" }, said(is.wrong)) : "",
      tiles.length ? el("div.tiles", {}, ...tiles) : el("p", {}, t("You don't have any yet. The ones you open show up here.")));
  }

  tile(name, picture, where, does, path = "") {
    return el("div.tile", { title: path }, picture, el("div.is", {}, el("div", {}, el("b", {}, name), el("small", {}, where)), does));
  }

  /** How it looked the last time it was open here; or its picture in the account. */
  picture(p, kept) {
    const img = el("img", { alt: "", src: `../api/picture?path=${encodeURIComponent(p.path)}` });
    img.onerror = () => img.replaceWith(squares(kept?.thumbnail) ?? none(p.title));
    return img;
  }
}

const none = (name) => el("div.none", { "aria-hidden": "true" }, [...name][0]?.toUpperCase() ?? "");

/** The account's picture of a project: rows of keys, each a colour of its palette. */
function squares(is) {
  if (!Array.isArray(is?.rows) || !is.rows.length) return null;
  const c = el("canvas", { width: is.rows[0].length, height: is.rows.length }), g = c.getContext("2d");
  is.rows.forEach((row, y) => [...row].forEach((k, x) => { if (is.palette?.[k]) { g.fillStyle = is.palette[k]; g.fillRect(x, y, 1, 1); } }));
  return c;
}
