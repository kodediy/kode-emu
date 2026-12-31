// What an AI, or a person's own test, is doing to the invention: each step as
// it is played, and how it went, for whoever is looking.

import { el } from "./make.js";
import { num, t } from "./words.js";

/** The list stays this long once it is over, if all went well. */
const STAYS_MS = 12000;

const BUTTON = { top: "top", bottom: "bottom", bot: "bottom", left: "left", right: "right", up: "up", down: "down" };

/** @step in a few words, when it does not "say" them itself. */
export function inWords(step) {
  if (step.say) return step.say;
  if (step.button) return t("Press {x}", t(BUTTON[step.button] ?? step.button));
  if (step.tap) return t("Touch the screen");
  if (step.wait !== undefined) return t("Wait {x} s", num(step.wait, step.wait % 1 ? 1 : 0));
  if (step.expect) { const e = step.expect; return t("Check {x}", e.body ?? e.servo ?? e.part ?? "Kode Dot"); }
  if (step.expect_console !== undefined) return t("Check what the app says");
  if (step.part) return t("Use {x}", step.part);
  if (step.hand) return t("Move {x} by hand", step.hand);
  if (step.tilt) return t("Tilt the Kode Dot");
  if (step.knock) return t("Knock on it");
  if (step.walk) return t("Walk with it");
  if (step.shake) return t("Shake it");
  if (step.nfc !== undefined || step.rfid !== undefined) return t("Hold a card to it");
  if (step.ir) return t("Point a remote at it");
  if (step.console !== undefined) return t("Type to the Kode Dot");
  return t("Take a picture");
}

export class Tries {
  constructor(link) {
    const box = this.box = document.getElementById("tries");
    link.on("try", (said) => {
      clearTimeout(this.over);
      if (said.begins) { this.begin(said.of); return; }
      if (box.hidden || !this.list) this.begin(said.of);   // joined half-way
      if (said.ends) { this.end(said.ok); return; }
      this.row(said);
    });
  }

  begin(of) {
    this.of = of;
    this.list = el("ol");
    this.title = el("h2", {}, t("Testing it…"));
    this.count = el("span.num", {}, `0/${of}`);
    this.box.className = "";
    this.box.replaceChildren(el("header", {}, this.title, this.count, el("button", { onclick: () => { this.box.hidden = true; }, "aria-label": t("Close") }, "✕")), this.list);
    this.box.hidden = false;
    this.rows = [];
  }

  row({ step, is, ok }) {
    if (ok) this.count.textContent = `${step + 1}/${this.of}`;
    // A picture that says nothing of itself is no news for whoever is looking.
    if (!is.say && ok !== false && (is.picture ?? is.screenshot) !== undefined) return;
    const r = this.rows[step] ??= this.list.appendChild(el("li", {}, inWords(is)));
    r.className = ok === null ? "now" : ok ? "ok" : "bad";
    r.scrollIntoView({ block: "nearest" });
  }

  end(ok) {
    this.title.textContent = t(ok ? "It works" : "Something failed");
    this.box.className = ok ? "ok" : "bad";
    if (ok) this.over = setTimeout(() => { this.box.hidden = true; }, STAYS_MS);
  }
}
