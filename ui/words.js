// What the window says, in the language the person chose; American English until
// they choose one. The texts are in English in the code, and languages/ has a
// file for each other language (docs/TRANSLATING.md). kode-emu keeps the choice
// and gives it as a module, as what is imported is there before anything else runs
// (crates/kode-emu/src/language.rs).

import { language, languages, words } from "../api/language.js";

export { language, languages };
document.documentElement.lang = language;

/** What people call a part of a project. */
export const called = (p) => p?.name && t(p.name);
/** The id the project gives the part J3 has as @name (servo_door is servo-door). */
export const idOf = (now, name) => now.opened?.parts?.find((p) => p.j3 === name)?.id ?? name;

/** @text in the window's language, its {x} filled with @x. */
export const t = (text, x) => (words[text] || text).replace("{x}", () => x);
/** What kode-emu says as a text and what goes in its {0}, {1}… */
export const said = ({ text, with: what }) => t(text).replace(/\{(\d)\}/g, (_, i) => t(what[i] ?? ""));
/** A number as this language writes it, with @digits after the point, or as few as @least if the rest are zeros. */
export const num = (v, digits = 0, least = digits) => v.toLocaleString(language, { minimumFractionDigits: least, maximumFractionDigits: digits });
/** @v of 100, as this language writes it: 80%, 80 %. */
export const percent = (v) => (v / 100).toLocaleString(language, { style: "percent" });

/** @kg as a person reads it. Tenths only under 10 g: "291,9 g" is taken for hundreds of kilos. */
export function weight(kg) {
  const g = kg * 1000;
  return Math.round(g) >= 1000 ? `${num(kg, 1)} kg` : `${num(g, g < 9.95 ? 1 : 0)} g`;
}
