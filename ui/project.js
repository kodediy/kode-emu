// The open project's name, at the top left, and what is done with a project:
// opening another, going back to a recent one, finding it in the Finder.

import { el } from "./make.js";
import { t } from "./words.js";

const $ = (id) => document.getElementById(id);
const MAC = /Mac/.test(navigator.platform);

export class Project {
  /** @opener opens another. */
  constructor(now, opener) {
    Object.assign(this, { now, opener, name: $("project"), box: $("projects") });
    const { title, summary } = now.opened ?? {};
    this.name.append(title ?? t("Open…"));
    this.name.insertAdjacentHTML("beforeend", '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="m7 10 5 5 5-5"/></svg>');
    $("about").querySelector("p").textContent = summary ?? "";
    $("about").hidden = false;
    this.box.setAttribute("aria-label", title ?? t("Open…"));
    this.name.onclick = () => (this.box.hidden ? this.open() : this.close());
    addEventListener("keydown", (e) => { if (e.key === "Escape" && !this.box.hidden) { e.stopImmediatePropagation(); this.close(); } }, { capture: true });
    addEventListener("pointerdown", (e) => { if (!this.box.hidden && !this.box.contains(e.target) && !this.name.contains(e.target)) this.close(); }, { capture: true });
  }

  close() { this.box.hidden = true; }
  open() {
    const { recent = [], path, app } = this.now.opened ?? {};
    const does = (name, act, more = {}, ...beside) => el("button", { onclick: () => { this.close(); act(); }, ...more }, el("span", {}, name), ...beside);
    this.box.replaceChildren(...[
      does(t("Open…"), () => this.opener.pick(), {}, MAC && window.inApp ? el("kbd", {}, "⌘O") : null),
      recent.length ? el("div", {}, el("h3", {}, t("Recent")), ...recent.map((r) => does(r.title, () => this.opener.open(r.path), { title: r.path }))) : null,
      MAC && path ? el("div", {}, does(t("Show in Finder"), () => this.show())) : null,
      app ? el("div", {}, does(t("Erase what the app saved…"), () => this.forget())) : null].filter(Boolean));
    this.box.hidden = false;
    this.box.querySelector("button").focus({ focusVisible: false });
  }

  forget() {
    const erase = async () => {
      const r = await fetch("../api/saved/forget", { method: "POST" }).catch(() => null);
      if (!r?.ok) this.opener.notice(t("It can't be erased"), [(await r?.json().catch(() => null))?.error ?? ""], t("Got it"));
    };
    this.opener.notice(t("Erase what the app saved?"), [t("Its settings, a game's progress and anything else it keeps in the Kode Dot go away for good, and it starts again as on the first day. The memory card is not touched.")], t("Erase"), erase);
  }

  async show() {
    const r = await fetch("../api/reveal", { method: "POST" }).catch(() => null);
    if (!r?.ok) this.opener.notice(t("It can't be shown in Finder"), [this.now.opened.path], t("Got it"));
  }
}
