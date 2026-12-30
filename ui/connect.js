// Connecting an AI: the ones on this computer, each with a button that puts
// kode-emu in its settings, or takes it out (crates/kode-emu/src/connect.rs).
// Nothing is written until a person presses. Any other AI connects itself, with
// what the person pastes to it. And which are here now, and what they do.

import { el } from "./make.js";
import { language, said, t } from "./words.js";

/** An AI kode-emu does not know is taken for gone when it has not come for this long, in days. */
const FORGOTTEN = 30;
const DOES = { design: "{x} is designing the pieces…", pcb: "{x} is making the circuit board…", compile: "{x} is compiling the app…", open: "{x} is opening a project…", test: "{x} is testing it…", look: "{x} is looking at the table…" };

export class Connect {
  /** @show says how it goes; @had, whether one was ever connected. */
  constructor(link, now, show, had) {
    Object.assign(this, { now, show, had, box: document.getElementById("ais"), told: {}, list: { ais: [] } });
    now.ais = [];
    this.read();
    link.on("ais", (ais) => this.here(ais));
    this.button = document.getElementById("agents");
    this.button.onclick = () => this.open();
    addEventListener("keydown", (e) => { if (e.key === "Escape") this.close(); });
    addEventListener("pointerdown", (e) => { if (!this.box.hidden && !this.box.contains(e.target) && !this.button.contains(e.target)) this.close(); }, { capture: true });
    this.button.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M10 3.5 12 9l5.5 2-5.5 2-2 5.5L8 13l-5.5-2L8 9z"/><path d="M18.5 3v4M16.5 5h4M18.5 16v4M16.5 18h4"/></svg>';
    this.button.append(el("span", {}, t("Connect your AI")));
    this.button.title = t("Connect your AI");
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
    this.read();
  }

  /** What there is to connect, and what is connected. */
  async read() {
    try { this.list = await this.ask(); } catch (e) { this.list = { ais: [], failed: e.message }; }
    if (!this.box.hidden) this.draw();
  }

  /** The connected ones: in whose settings it is, or here now, or that came by themselves not long ago. */
  connected() {
    const { ais, seen = [] } = this.list, here = this.now.ais;
    const known = ais.filter((a) => a.is === "on" || here.some((h) => h.id === a.id));
    const long = Date.now() / 1000 - FORGOTTEN * 86400;
    const others = [...here, ...seen.filter((s) => s.used > long)].filter((a) => a.name && !ais.some((k) => k.id === a.id));
    return [...known, ...others.filter((a, i) => others.findIndex((b) => b.name === a.name) === i)];
  }

  /** For the menu: which one is connected, or how many. */
  state() {
    const all = this.connected();
    if (all.length > 1) return t("{x} connected", all.length);
    return all[0]?.name ?? (this.now.ais.length ? t("Connected") : t("Connect"));
  }

  /** When @ai was last used, in words. */
  used(ai) {
    const at = this.list.seen?.find((s) => (ai.id ? s.id === ai.id : s.name === ai.name))?.used;
    if (!at) return t("Connected");
    const ago = Date.now() / 1000 - at;
    const [unit, long] = [["day", 86400], ["hour", 3600], ["minute", 60]].find(([, long]) => ago >= long) ?? [];
    return unit ? t("Used {x}", new Intl.RelativeTimeFormat(language).format(-Math.floor(ago / long), unit)) : t("Used just now");
  }

  /** What an AI is doing, in words, if any does anything. */
  doing() {
    const a = this.now.ais.find((a) => DOES[a.does]);
    return a ? t(DOES[a.does], a.name || t("Your AI")) : null;
  }

  close() { this.box.hidden = true; this.told = {}; this.shy(); }
  async open() {
    if (!this.box.hidden) { this.close(); return; }
    await this.read();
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
    const here = this.now.ais.some((a) => (ai.id ? a.id === ai.id : a.name === ai.name)), told = this.told[ai.id];
    const on = ai.is === "on", known = ai.is !== undefined;
    const state = here ? t("Here now") : on || !known ? this.used(ai) : ai.is === "old" ? t("Connected to another Kode Emu") : ai.is === "unknown" ? said(ai.why) : null;
    const act = (name, to, kind) => el(`button.${kind}`, { onclick: (e) => { e.target.disabled = true; this.set(ai, to); }, "aria-label": `${name}: ${ai.name}` }, name);
    return el(`li${here ? ".here" : ""}`, {},
      el("div.who", {}, el("b", {}, ai.name), state && el("small", {}, state)),
      !known || ai.is === "unknown" ? null : on ? act(t("Disconnect"), false, "off") : act(t("Connect"), true, "go"),
      told && el(`p${told.wrong ? ".wrong" : ""}`, {}, told.wrong ?? told.next, told.copy ? el("small", {}, t("Its previous settings are saved in {x}", told.copy.replace(/^\/(Users|home)\/[^/]+/, "~"))) : null));
  }

  copied(text, name) {
    const b = el("button.off", {}, name);
    b.onclick = async () => { try { await navigator.clipboard.writeText(text); b.textContent = t("Copied"); } catch { b.textContent = t("Select it and copy it"); } };
    return b;
  }

  /** What any other AI is told to connect itself: in English to all of them, and to answer in the person's language. */
  itself() {
    const { command, args } = this.list.other.mcpServers["kode-emu"];
    return `Connect yourself to Kode Emu, the emulator of the Kode Dot on this computer. It is a local MCP server that talks over stdio.

Name: kode-emu
Command: ${command}
Arguments: ${args.join(" ")}

As JSON, if your settings take it like this:
${JSON.stringify(this.list.other)}

Add it to your own MCP settings, for every project, with your own command for adding servers if you have one. Leave the rest of your settings as they are. Then tell me whether I have to restart you or start a new conversation, and what to ask you first. If you can't run programs on this computer, say so: it can't work from there.`;
  }

  draw() {
    const { ais, other, failed } = this.list, connected = this.connected(), rest = ais.filter((a) => !connected.includes(a));
    const say = t("Read Kode Emu's guide and make me something for the Kode Dot: open it in Kode Emu and test it until it works.");
    const list = (all) => el("ul", {}, ...all.map((a) => this.row(a)));
    this.box.replaceChildren(...[
      el("header", {}, el("h2", {}, connected.length ? t("AI") : t("Connect your AI")), el("button.shut", { onclick: () => this.close(), "aria-label": t("Close") }, "✕")),
      el("p", {}, t("It opens what it makes on this table and tests it, and you see it here.")),
      failed ? el("p.wrong", {}, failed) : null,
      ...(connected.length ? [list(connected),
        el("div.ask", {}, el("small", {}, t("Ask it, in its own window:")), el("q", {}, say), this.copied(say, t("Copy"))),
        el("h3", {}, t("Connect another AI"))] : []),
      rest.length ? list(rest) : null,
      other ? el("div.any", {}, el("div", {}, el("b", {}, t("Any other AI")), el("small", {}, t("Copy this message and paste it to your AI: it connects itself."))), this.copied(this.itself(), t("Copy message"))) : null,
    ].filter(Boolean));
  }
}
