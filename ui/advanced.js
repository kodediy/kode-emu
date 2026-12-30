// What is under the bonnet, out of the way until it is asked for: the pace,
// the servos' numbers, what the physics sees, the Kode Dot's console, and the
// window's language.

import { el, toggle } from "./make.js";
import { idOf, language, languages, num, t } from "./words.js";

const KEPT = 1500;

export class Advanced {
  constructor(stage, link, world, now) {
    Object.assign(this, { world, now, waiting: [] });
    const box = this.box = document.getElementById("advanced");
    const fact = (name) => { const b = el("b", {}, "–"); return [b, el("div", {}, b, name)]; };
    const [pace, paceBox] = fact(t("real time")), [fps, fpsBox] = fact(t("frames/s")), [clock, clockBox] = fact(t("emulated"));
    this.log = el("pre");
    const type = el("input", { type: "text", placeholder: t("Type to the Kode Dot"), spellcheck: false, autocomplete: "off" });
    type.onkeydown = (e) => { if (e.key === "Enter") { link.ask({ console_in: type.value }); type.value = ""; } };
    const rows = el("tbody"), servos = world?.about.servos ?? [];
    const cells = servos.map((s) => { const c = [0, 1, 2].map(() => el("td")); rows.append(el("tr", {}, el("td", {}, idOf(now, s.part)), ...c)); return c; });
    box.append(...[
      el("h2", {}, t("Advanced"), el("button", { onclick: () => this.show(false), "aria-label": t("Close") }, "✕")),
      this.languages(),
      el("div.facts", {}, paceBox, fpsBox, clockBox),
      servos.length ? el("table", {}, el("thead", {}, el("tr", {}, ...["Servo", "target", "now", "force"].map((h) => el("th", {}, t(h))))), rows) : null,
      world ? el("div", {}, el("h3", {}, t("Show")),
        toggle(t("What the physics sees"), false, (on) => world.see(on)),
        toggle(t("Wires"), true, (on) => world.wires?.show(on))) : null,
      el("div.console", {}, el("h3", {}, t("Console")), this.log, type)].filter(Boolean));

    link.on("console", (line) => { this.waiting.push(line); if (this.waiting.length > KEPT) this.waiting.shift(); });
    let pictures = 0, since = performance.now();
    stage.moving.push(() => {
      pictures++;
      const at = performance.now();
      if (at - since > 1000) { now.fps = pictures * 1000 / (at - since); pictures = 0; since = at; }
      if (box.hidden) return;
      this.write();
      pace.textContent = now.pace ? `${num(now.pace, 2)}×` : "–";
      fps.textContent = num(now.fps ?? 0);
      clock.textContent = `${num((now.ms ?? 0) / 1000, 1)} s`;
      cells.forEach((c, i) => {
        const [to, is, force] = world.servos[i] ?? [];
        if (to === undefined) return;
        c[0].textContent = `${num(to * 180 / Math.PI, 1)}°`; c[1].textContent = `${num(is * 180 / Math.PI, 1)}°`; c[2].textContent = `${num(force * 1000)} mN·m`;
      });
    });
  }

  /** The language to choose. kode-emu keeps it, and the page starts again in it;
   *  in the app its menus change too, so it is the app that starts it again (app/src/main.rs). */
  languages() {
    const pick = el("select", { "aria-label": t("Language") }, ...Object.entries(languages).map(([code, name]) => el("option", { value: code, lang: code }, name)));
    pick.value = language;
    pick.onchange = async () => {
      try {
        const r = await fetch("../api/language", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ language: pick.value }) });
        if (!r.ok) throw new Error((await r.json()).error);
        if (window.inApp) location.href = "kode-emu://language"; else location.reload();
      } catch (e) {
        pick.value = language;
        this.wrong?.(t("Language"), t("The language could not be changed: {x}", e.message));
      }
    };
    return el("div.row.language", {}, el("span", {}, t("Language")), pick);
  }

  show(on) { this.box.hidden = !on; this.onshow?.(on); if (on) this.log.scrollTop = this.log.scrollHeight; }

  /** The lines that came since the last picture, in one go. */
  write() {
    if (!this.waiting.length) return;
    const l = this.log, end = l.scrollTop + l.clientHeight >= l.scrollHeight - 8;
    l.append(...this.waiting.splice(0).map((line) => el(/^!E|^E \(|Guru|abort/.test(line) ? "div.e" : /^!W|^W \(/.test(line) ? "div.w" : "div", {}, line.replace(/\x1b\[[0-9;]*[A-Za-z]/g, "") || " ")));
    while (l.childElementCount > KEPT) l.firstChild.remove();
    if (end) l.scrollTop = l.scrollHeight;
  }
}
