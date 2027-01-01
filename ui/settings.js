// What the person chooses once and for all: whether it sounds, and the
// language; the AIs, connected once too, and where an app is compiled and its views are. It is in their menu, signed in or not (account.js).

import { el, toggle } from "./make.js";
import { language, languages, t } from "./words.js";

/** @mine is the person's own parts (own.js). @compiles says where that is, and @where opens the choice; @ai says which AI is connected, and @agents opens their window; @wrong is told what could not be changed. */
export function settings(sound, ai, agents, compiles, where, mine, wrong) {
  return el("div.settings", {}, el("h3", {}, t("Settings")),
    el("button.agents", { onclick: agents }, t("AI"), el("span", {}, `${ai} ›`)),
    el("button.agents", { onclick: where }, t("Compile and cloud"), el("span", {}, `${compiles} ›`)),
    el("button.agents", { onclick: mine.open }, t("My parts"), el("span", {}, `${mine.folder} ›`)),
    toggle(t("Sound"), sound.on, (on) => sound.choose(on)), speaks(wrong));
}

/** The language to choose. kode-emu keeps it, and tells every page to start again in it (main.js). */
function speaks(wrong) {
  const pick = el("select", { "aria-label": t("Language") }, ...Object.entries(languages).map(([code, name]) => el("option", { value: code, lang: code }, name)));
  pick.value = language;
  pick.onchange = async () => {
    try {
      const r = await fetch("../api/language", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ language: pick.value }) });
      if (!r.ok) throw new Error((await r.json()).error);
    } catch (e) {
      pick.value = language;
      wrong(t("Language"), t("The language could not be changed: {x}", e.message));
    }
  };
  return el("div.row", {}, el("span", {}, t("Language")), pick);
}
