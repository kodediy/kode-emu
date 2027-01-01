// The parts that are not Kode's: the open project's, and the person's own, that
// they saved to have in any project. The second are files in a folder of theirs,
// which they choose; kode-emu keeps it (crates/kode-emu/src/mine.rs).

import { el } from "./make.js";
import { said, t } from "./words.js";

/** What part @p is called in the person's folder. */
export const nameOf = (p) => p.part.replace("own:", "");

/** Those of @about's project, the first of each, as the library's are. They are seen as the design drew them, or not there. */
export function ofProject(about) {
  if (!about?.project) return [];
  const { scene, project } = about, stem = (f) => f.split("/").pop().replace(/\.[^.]*$/, ""), all = new Map();
  for (const p of project.parts) {
    const own = project.own?.find((o) => o.part === p.part);
    if (!own && !p.print) continue;
    const of = stem(p.print?.file ?? p.id), i = scene.meshes.findIndex((m) => m.look && [of, p.id].includes(stem(m.file)));
    const is = own ?? { part: p.id, name: p.name ?? p.id, kind: "mechanical", pins: [] };
    if (i < 0 || all.has(is.part)) continue;
    const kg = scene.bodies.find((b) => b.name === p.id)?.mass, figures = { ...is.figures };
    if (kg > 0.0005) figures.weight ??= { value: Math.round(kg * 1000), unit: "g", origin: "estimate", source: "From its shape and its material" };
    all.set(is.part, { ...is, figures, id: p.id, whose: "project", model: `../api/scene/look/${i}` });
  }
  return [...all.values()];
}

/** The person's, by what GET /api/library says. */
export const ofPerson = (library) => (library.mine ?? []).map((p) => ({ ...p, figures: p.figures ?? {}, whose: "mine", model: `../api/library/mine/${nameOf(p)}` }));

/** The person's folder, and what they do with it. @onchange gets its parts, and the name of the one that is new. */
export class Mine {
  constructor(sheet, library, onchange) {
    Object.assign(this, { sheet, library, onchange });
    // The app's own window to pick a folder says which here.
    window.partsTo = (path) => this.move(path);
  }

  has(name) { return (this.library.mine ?? []).some((p) => nameOf(p) === name); }

  async ask(what) {
    const r = await fetch("../api/library/mine", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(what) }), j = await r.json();
    if (!r.ok) throw new Error(j.said ? said(j.said) : j.error);
    this.library = await (await fetch("../api/library")).json();
    await this.onchange(ofPerson(this.library), j.name);
  }

  /** The project's part @p, in the place of the one called like it, if there is one: its button says so. */
  keep(p) { return this.ask({ keep: p.id, again: this.has(nameOf(p)) }); }
  forget(p) { return this.ask({ forget: nameOf(p) }); }
  async move(folder) { try { await this.ask({ folder }); this.open(); } catch (e) { this.open(e.message); } }

  /** The folder's own name, for the settings. */
  get folder() { return this.library.folder?.split("/").pop() ?? ""; }

  open(wrong) {
    const { folder, usual } = this.library;
    this.sheet.open(t("My parts"), 520, wrong ? el("p.wrong", { role: "alert" }, wrong) : "",
      el("p", {}, t("The parts you save from your projects are in this folder:")),
      el("p.path", {}, folder),
      el("p", {}, t("If you choose another, the ones already here stay here. To take them with you, move them yourself.")),
      el("div.foot.do", {}, window.inApp ? el("button.go", { onclick: () => { location.href = "kode-emu://parts"; } }, t("Choose another folder")) : el("p", {}, t("The folder is chosen in Kode Emu's app.")),
        usual ? null : el("button.soft", { onclick: () => this.move(null) }, t("Use the usual folder"))));
  }
}
