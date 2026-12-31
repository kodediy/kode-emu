// Where an app is compiled: on this computer, with the person's own ESP-IDF, or
// in Kode's cloud, for whoever wants to install nothing. And where its views and
// data are: only here, or in Kode too, for a phone and a real Kode Dot. kode-emu
// keeps both (crates/kode-emu/src/cloud/here.rs and views.rs); the first is asked
// only of who can do neither yet, the second never.

import { el } from "./make.js";
import { t } from "./words.js";

const GUIDE = "https://docs.kode.diy/build/setup";
const MAC = /Mac/.test(navigator.platform);
const ICON = {
  here: '<rect x="4.5" y="5" width="15" height="10.5" rx="1.8"/><path d="M2.5 19h19"/>',
  kode: '<path d="M7 18.5a4.5 4.5 0 0 1-.6-8.96A6 6 0 0 1 18 11a3.8 3.8 0 0 1-.5 7.5z"/>',
};

const names = { here: () => (MAC ? t("This Mac") : t("This computer")), kode: () => "Kode" };
/** For the settings, in a word: @compiles is where, or nowhere yet, and @views too. */
export const placeName = (compiles, views = "here") => !names[compiles] ? t("Choose") : compiles === views ? names[views]() : t("Both");

export class Where {
  constructor(sheet, account) { Object.assign(this, { sheet, account }); }

  /** From the settings: it is changed, and nothing else happens. */
  open(wrong) {
    const { at, idf } = this.account.is.compiles ?? {};
    this.sheet.open(t("Compile and cloud"), 600, wrong ? el("p.wrong", { role: "alert" }, wrong) : "",
      el("h3", {}, t("Compile your apps")),
      this.pick(at, idf, async (to) => { await this.choose(to); if (to === "here" && !idf) this.guide(false); else this.open(); }),
      el("h3", {}, t("Your apps' views and data")), this.views(this.account.is.views),
      el("p.foot", {}, t("Does your app use a server of yours? It connects to it over Wi-Fi from its own code, with nothing to choose here.")));
  }

  /** Compile was pressed, and there is nowhere yet. */
  ask(wrong) {
    this.sheet.open(t("Where do we compile?"), 560, wrong ? el("p.wrong", { role: "alert" }, wrong) : "",
      this.pick(null, null, async (to) => {
        await this.choose(to);
        if (to === "here") { this.guide(true); return; }
        this.sheet.close();
        this.account.compile();
      }),
      el("p.foot", {}, t("You can change it whenever you want in your account's menu.")));
    this.again = (why) => this.ask(why);
  }

  pick(at, idf, then) {
    const words = {
      here: idf ? t("Free, with the ESP-IDF {x} you already have.", idf) : t("Free. You need to install ESP-IDF, about 7 GB."),
      kode: this.account.is.account ? t("Nothing to install. It uses your plan.") : t("Nothing to install. You sign in to your account and it uses your plan."),
    };
    return this.two(at, words, then);
  }

  /** Nothing goes up by choosing it: that is a button on the view (view.js). */
  views(at) {
    return this.two(at, {
      here: t("Free and offline. They can only be seen here."),
      kode: t("They open on your phone and with your real Kode Dot. It uses your plan."),
    }, async (to) => {
      await this.choose(to, "views");
      this.open();
      if (to === "kode" && !this.account.is.account) { this.sheet.close(); this.account.open(); }
    });
  }

  two(at, words, then) {
    this.again = (why) => this.open(why);
    return el("div.pick", {}, ...["here", "kode"].map((id) => {
      const name = el("b", {}, names[id]());
      name.insertAdjacentHTML("afterbegin", `<svg viewBox="0 0 24 24" aria-hidden="true">${ICON[id]}</svg>`);
      return el("button", { "aria-pressed": String(at === id), onclick: () => then(id).catch((e) => this.again(e.message)) }, name, el("small", {}, words[id]));
    }));
  }

  async choose(at, of) {
    await this.account.ask({ do: "where", of, at });
    this.account.take(await this.account.ask());
  }

  /** What is missing to compile here; @on, to go on with it once it is there. */
  guide(on) {
    const go = el("a.go", { href: GUIDE, target: "_blank", rel: "noopener" }, t("See how to install it"));
    const wrong = el("p.wrong", { role: "alert", hidden: true }, t("ESP-IDF 6.1 isn't here yet."));
    const there = el("button.soft", { onclick: async () => {
      this.account.take(await this.account.ask());
      if (!this.account.is.compiles?.idf) { wrong.hidden = false; return; }
      this.sheet.close();
      if (on) this.account.compile();
    } }, t("It's installed"));
    this.sheet.open(t("ESP-IDF is missing"), 480, wrong, el("p", {}, t("It's Espressif's free tool that compiles apps. Install version 6.1 and come back.")), el("div.foot.do", {}, go, there));
  }
}
