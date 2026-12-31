// A window over all of it, one at a time: for what needs more room than a menu.

import { el } from "./make.js";
import { t } from "./words.js";

const $ = (id) => document.getElementById(id);

export class Sheet {
  constructor() {
    Object.assign(this, { veil: $("veil"), box: $("sheet") });
    this.veil.onpointerdown = (e) => { if (e.target === this.veil) this.close(); };
    addEventListener("keydown", (e) => {
      if (this.veil.hidden) return;
      if (e.key === "Escape") { e.stopImmediatePropagation(); this.close(); }
      // What is under it is not reached with the keyboard.
      if (e.key === "Tab") {
        const all = [...this.box.querySelectorAll("button, a[href]")], end = e.shiftKey ? all[0] : all.at(-1);
        if (document.activeElement === end || !this.box.contains(document.activeElement)) { e.preventDefault(); (e.shiftKey ? all.at(-1) : all[0]).focus(); }
      }
    }, { capture: true });
  }

  get shown() { return !this.veil.hidden; }

  /** @title over what is @inside, @wide pixels at most. */
  open(title, wide, ...inside) {
    if (!this.shown) this.before = document.activeElement;
    this.box.className = "";
    this.box.style.setProperty("--w", `${wide}px`);
    this.box.setAttribute("aria-label", title);
    this.box.replaceChildren(el("header", {}, el("h2", {}, title), el("button.shut", { onclick: () => this.close(), "aria-label": t("Close") }, "✕")), el("div.in", {}, ...inside));
    this.veil.hidden = false;
    this.box.focus();
  }

  close() { this.veil.hidden = true; this.before?.focus?.({ focusVisible: false }); }
}
