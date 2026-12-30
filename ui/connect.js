// Connecting an AI: the ones on this computer, each with a button that puts
// kode-emu in its settings, or takes it out (crates/kode-emu/src/connect.rs).
// Nothing is written until a person presses. And which are here now, and what
// they do.

import { el } from "./make.js";
import { said, t } from "./words.js";

const DOES = { design: "{x} is designing the pieces…", pcb: "{x} is making the circuit board…", compile: "{x} is compiling the app…", open: "{x} is opening a project…", test: "{x} is testing it…", look: "{x} is looking at the table…" };

export class Connect {
  /** @show says how it goes; @had, whether one was ever connected. */
  constructor(link, now, show, had) {
    Object.assign(this, { now, show, had, box: document.getElementById("ais"), told: {} });
    now.ais = [];
    link.on("ais", (ais) => this.here(ais));
    this.button = document.getElementById("agents");
    this.button.onclick = () => this.open();
    addEventListener("keydown", (e) => { if (e.key === "Escape") this.close(); });
    addEventListener("pointerdown", (e) => { if (!this.box.hidden && !this.box.contains(e.target) && !this.button.contains(e.target)) this.close(); }, { capture: true });
    this.button.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M10 3.5 12 9l5.5 2-5.5 2-2 5.5L8 13l-5.5-2L8 9z"/><path d="M18.5 3v4M16.5 5h4M18.5 16v4M16.5 18h4"/></svg>';
    this.button.append(el("span", {}, t("Connect your AI agent")));
    this.button.title = t("Connect your AI agent");
    this.shy();
  }

  /** Its button is for whoever never connected one, to know that it can be done; after that, it is in the account's menu. */
  shy() { this.button.hidden = !!this.had && this.box.hidden; }

  /** The AIs that are here now, as kode-emu says every little while. */
  here(ais) {
    if (JSON.stringify(ais) === JSON.stringify(this.now.ais)) return;
    this.now.ais = ais;
    if (ais.length) { this.had = true; this.shy(); }
    this.show();
    if (!this.box.hidden && this.list) this.draw();
  }

  /** Who is here, by name; null, nobody. */
  who() { return [...new Set(this.now.ais.map((a) => a.name || t("An AI")))].join(", ") || null; }

  /** What an AI is doing, in words, if any does anything. */
  doing() {
    const a = this.now.ais.find((a) => DOES[a.does]);
    return a ? t(DOES[a.does], a.name || t("An AI")) : null;
  }

  close() { this.box.hidden = true; this.told = {}; this.shy(); }
  async open() {
    if (!this.box.hidden) { this.close(); return; }
    try { this.list = await this.ask(); } catch (e) { this.list = { ais: [], failed: e.message }; }
    this.draw();
    this.box.hidden = false;
  }

  async ask(what) {
    const r = await fetch("../api/connect", what && { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(what) });
    const j = await r.json();
    if (!r.ok) throw new Error(j.said ? said(j.said) : j.error);
    return j;
  }

  async set(ai, on) {
    try {
      const is = await this.ask({ ai: ai.id, on });
      Object.assign(ai, is);
      if (on) this.had = true;
      const next = !on ? t("Disconnected.") : t(ai.each_chat ? "Done. Start a new conversation in it." : "Done. If it is open, quit it and open it again.");
      this.told[ai.id] = { next, copy: is.copy };
    } catch (e) { this.told[ai.id] = { wrong: e.message }; }
    this.draw();
  }

  row(ai) {
    const here = this.now.ais.some((a) => a.id === ai.id), told = this.told[ai.id];
    const on = ai.is === "on";
    const state = here ? t("Here now") : on ? t("Connected") : ai.is === "old" ? t("Connected to another Kode Emu") : ai.is === "unknown" ? said(ai.why) : null;
    const act = (name, to, kind) => el(`button.${kind}`, { onclick: (e) => { e.target.disabled = true; this.set(ai, to); }, "aria-label": `${name}: ${ai.name}` }, name);
    return el(`li${here ? ".here" : on ? ".on" : ""}`, {},
      el("div.who", {}, el("b", {}, ai.name), state && el("small", {}, state)),
      ai.is === "unknown" ? null : on ? act(t("Disconnect"), false, "off") : act(t("Connect"), true, "go"),
      told && el(`p${told.wrong ? ".wrong" : ""}`, {}, told.wrong ?? told.next, told.copy ? el("small", {}, t("Its previous settings are saved in {x}", told.copy.replace(/^\/(Users|home)\/[^/]+/, "~"))) : null));
  }

  copied(text, name) {
    const b = el("button.off", {}, name);
    b.onclick = async () => { try { await navigator.clipboard.writeText(text); b.textContent = t("Copied"); } catch { b.textContent = t("Select it and copy it"); } };
    return b;
  }

  draw() {
    const { ais, other, failed } = this.list, kept = this.box.querySelector("details")?.open ?? false;
    const say = t("Read Kode Emu's guide and make me something for the Kode Dot: open it in Kode Emu and test it until it works.");
    const config = other && JSON.stringify(other, null, 2);
    this.box.replaceChildren(...[
      el("header", {}, el("h2", {}, t("Connect your AI agent")), el("button.shut", { onclick: () => this.close(), "aria-label": t("Close") }, "✕")),
      el("p", {}, t("It opens what it makes on this table and tests it, and you see it here.")),
      failed ? el("p.wrong", {}, failed) : ais.length ? el("ul", {}, ...ais.map((a) => this.row(a))) : el("p", {}, t("Kode Emu found no AI that it knows on this computer.")),
      ais.some((a) => a.is === "on") ? el("div.ask", {}, el("small", {}, t("Then ask it, in its own window:")), el("q", {}, say), this.copied(say, t("Copy"))) : null,
      config ? el("details", { open: kept }, el("summary", {}, t("Another AI")), el("p", {}, t("Any AI that supports local MCP servers works. Add this to its settings.")), el("pre", {}, config), this.copied(config, t("Copy"))) : null,
    ].filter(Boolean));
  }
}
