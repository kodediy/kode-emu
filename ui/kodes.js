// The person's own Kodes, and the open app into one of them over the air
// (crates/kode-emu/src/cloud/kodes.rs). Its button is over everything, and says
// whether one is there and how an app's going is, also with the list closed.

import { KODE_DOT, el } from "./make.js";
import { language, percent, said, t } from "./words.js";

const $ = (id) => document.getElementById(id);
const DOT = `<svg viewBox="0 0 24 24" aria-hidden="true">${KODE_DOT}</svg>`;
/** How often it is asked which are there: with the list in sight, and without. */
const SEEN = 5000, UNSEEN = 60000;

export class Kodes {
  /** @account knows who is signed in and follows what goes on. */
  constructor(now, account) {
    Object.assign(this, { now, account, all: null, wrong: null, me: $("mine"), box: $("kodes") });
    this.me.innerHTML = DOT;
    this.me.append(el("span"), el("i.there"));
    this.me.hidden = false;
    this.me.onclick = () => this.show(this.box.hidden);
    addEventListener("keydown", (e) => { if (e.key === "Escape" && !this.box.hidden) { e.stopImmediatePropagation(); this.show(false); } }, { capture: true });
    addEventListener("pointerdown", (e) => { if (!this.box.hidden && !this.box.contains(e.target) && !this.me.contains(e.target)) this.show(false); }, { capture: true });
    document.addEventListener("visibilitychange", () => { if (!document.hidden) this.look(); });
    account.onchange = () => this.changed();
    this.changed();
  }

  /** How the app's going is, or how the last one's was. */
  get going() { return this.account.is.kode ?? {}; }

  show(on) {
    this.box.hidden = !on;
    this.me.setAttribute("aria-expanded", String(on));
    if (on) { this.account.close(); this.draw(); this.box.querySelector("button")?.focus({ focusVisible: false }); this.look(); }
  }

  changed() {
    const who = this.account.is.account?.username ?? null;
    if (who !== this.who) { this.who = who; this.all = this.wrong = null; if (who) this.look(); }
    this.draw();
  }

  /** Which there are, now and again from time to time while the window is in sight. */
  async look() {
    clearTimeout(this.next);
    const who = this.who;
    if (!who || document.hidden) return;
    const mine = this.turn = (this.turn ?? 0) + 1;
    let all = this.all, wrong = null;
    try { all = (await this.account.ask({ do: "kodes" })).kodes; } catch (e) { wrong = e.message; }
    if (mine !== this.turn || who !== this.who) return;
    // The key was ended from the account's page: nobody is signed in.
    if (wrong) this.account.follow();
    this.all = all; this.wrong = wrong;
    this.draw();
    this.next = setTimeout(() => this.look(), this.box.hidden ? UNSEEN : SEEN);
  }

  async send(kode) {
    try {
      await this.account.ask({ do: "send", serial: kode.serial });
      this.account.is = { ...this.account.is, kode: { serial: kode.serial, does: "uploading" } };
      this.draw(); this.account.follow();
    } catch (e) { this.wrong = e.message; this.draw(); }
  }

  /** What it does now, in words. */
  doing({ does, pct }) {
    if (does === "joining") return t("Joining your app's room…");
    if (does === "approving") return t("Approve your Kode Dot in the browser…");
    if (does === "uploading") return t("Uploading the app…");
    return does === "installing" && pct != null ? t("Installing… {x}", percent(pct)) : does === "installing" ? t("Installing…") : t("Sending the app…");
  }

  draw() {
    const { does, pct } = this.going, [svg, name, lamp] = this.me.children;
    svg.setAttribute("aria-hidden", "true");
    name.textContent = does && pct != null ? percent(pct) : t("My Kode Dot");
    const there = this.all?.some((k) => k.online);
    lamp.className = `there${does ? " busy" : there ? " on" : ""}`;
    this.me.title = does ? this.doing(this.going) : `${t("My Kode Dot")}: ${(there ? t("Online") : t("Offline")).toLowerCase()}`;
    if (this.box.hidden) return;
    // What is pressed stays pressed: the list is only made again when it says something else.
    const says = JSON.stringify([this.who, this.all, this.wrong, this.going, this.now.opened?.app, this.now.opened?.title]);
    if (says === this.says && this.box.childElementCount) return;
    this.says = says;
    const held = this.box.contains(document.activeElement) && document.activeElement.dataset.of;
    this.box.replaceChildren(...this.inside());
    if (held) this.box.querySelector(`[data-of="${CSS.escape(held)}"]`)?.focus({ focusVisible: false });
  }

  inside() {
    const app = this.now.opened?.app && (this.now.opened.title || t("the app"));
    const wrong = this.wrong ? el("p.wrong", { role: "alert" }, this.wrong) : "";
    if (!this.who) return [
      el("h2", {}, t("Sign in to Kode")), el("p", {}, t("To see your Kodes and send them your apps.")),
      el("button.go", { onclick: () => { this.show(false); this.account.enter(); } }, t("Sign in with the browser"))];
    const head = [el("h2", {}, app ? t("Send {x} to…", app) : t("Your Kodes")), app ? "" : el("p", {}, t("Compile the app first and you can send it to them."))];
    // While they are looked for, the place of one: nothing moves when it comes.
    if (!this.all) return wrong ? [head[0], wrong] : [...head, el("ul", { "aria-busy": "true" }, el("li.soon", {}, el("i.there"), el("div", {}, el("b", {}, t("Looking for them…")), el("small", {}, "\u00a0"))))];
    if (!this.all.length) return [
      el("h2", {}, t("You don't have a Kode yet")), el("p", {}, t("Add your Kode Dot to your account and it shows up here.")), wrong,
      el("a.go", { href: "https://app.kode.diy/kodes", target: "_blank", rel: "noopener" }, t("Add my Kode Dot"))];
    return [
      ...head, wrong, el("ul", {}, ...this.all.map((k) => this.row(k, app))),
      this.all.some((k) => k.online) ? "" : el("p.help", {}, t("Turn your Kode Dot on, leave the app it has open and connect it to Wi-Fi. It shows up here by itself."))];
  }

  row(k, app) {
    const mine = this.going.serial === k.serial ? this.going : {}, went = !mine.does && "failed" in mine;
    const words = mine.does ? this.doing(mine) : mine.failed ? said(mine.failed) : went ? t("{x} is open on it", app || t("the app")) : k.online ? t("Online") : seen(k.seen);
    const can = app && k.online && !this.going.does;
    return el(`li${k.online || mine.does ? "" : ".off"}`, {},
      el(`i.there${mine.does ? ".busy" : k.online ? ".on" : ""}`),
      el("div", {}, el("b", {}, k.name || k.serial), el(`small${mine.failed ? ".wrong" : ""}`, { role: "status" }, words)),
      can ? el("button.go", { "data-of": k.serial, onclick: () => this.send(k) }, mine.failed ? t("Try again") : went ? t("Send again") : t("Send app")) : "",
      // Its page may have been closed.
      mine.url ? el("a.soft", { "data-of": k.serial, href: mine.url, target: "_blank", rel: "noopener" }, t("Open")) : "",
      mine.does ? el("div.bar", {}, el("i", { style: `width: ${mine.pct ?? 0}%` })) : "");
  }
}

/** When it was last there: "Offline, seen 2 hours ago". */
function seen(at) {
  const s = (Date.parse(at) - Date.now()) / 1000;
  if (!Number.isFinite(s)) return t("Offline");
  const [unit, of] = [["day", 86400], ["hour", 3600], ["minute", 60]].find(([, of]) => -s >= of) ?? ["minute", 60];
  return t("Offline, seen {x}", new Intl.RelativeTimeFormat(language, { numeric: "auto" }).format(Math.min(Math.round(s / of), -1), unit));
}
