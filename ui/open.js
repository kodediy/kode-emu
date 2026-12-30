// Opening something else: a Kode project's folder, or an app's .bin. In the
// app a person picks it or drops it on the window, and the app says its path
// (app/src/main.rs); in a browser, which gives no paths, an app's .bin goes
// into the Kode Dot that is on. kode-emu reads all of it before it stops what
// is running, starts again with it, and the page follows.

import { el } from "./make.js";
import { said, t } from "./words.js";

const $ = (id) => document.getElementById(id);

export class Opener {
  /** @now.opened is what is open; @show says how it goes; @put puts a file's app in the Kode Dot. */
  constructor(now, show, put) {
    Object.assign(this, { now, show, put });
    // The app's own calls.
    window.openPath = (path) => this.open(path);
    window.dropping = (on) => { $("drop").hidden = !on; };
    $("drop").textContent = t("Drop a Kode project's folder, or an app's .bin");

    let over = 0;
    addEventListener("dragenter", (e) => { e.preventDefault(); over++; window.dropping(true); });
    addEventListener("dragleave", () => { if (--over <= 0) { over = 0; window.dropping(false); } });
    addEventListener("dragover", (e) => e.preventDefault());
    addEventListener("drop", (e) => {
      e.preventDefault();
      over = 0;
      window.dropping(false);
      const file = e.dataTransfer.files[0];
      if (e.dataTransfer.items[0]?.webkitGetAsEntry?.()?.isDirectory) this.cannot(file?.name, t("A folder is opened from Kode Emu's app, or in a terminal with kode-emu run and the folder."));
      else if (file) this.file(file);
    });
    // Only what changes what the person sees; the rest is in the log.
    const plain = [...new Set((now.opened?.notes ?? []).map((n) => said({ text: n.plainly, with: n.with })))];
    // With its app not compiled, what comes next is in its code.
    const bare = now.opened?.kind === "project" && !now.opened.app;
    if (plain.length) this.notice(t("It's open, but there's something you should know"), plain, bare ? t("Go to the code") : t("Got it"), () => bare && this.oncode?.());
  }

  /** Before the line is opened, as it may be lost while the page is still being laid: with another run at its end, the page starts again. */
  static follow(link, now) {
    let lost = false;
    link.on("state", async ({ state }) => {
      if (state === "lost") { lost = true; return; }
      if (!lost) return;
      const is = await Opener.opened();
      lost = !is;
      if (is && is.run !== now.opened?.run) location.reload();
    });
  }

  static opened() { return fetch("../api/open").then((r) => (r.ok ? r.json() : null)).catch(() => null); }

  /** The person picks: the app shows its own window for it. */
  pick() {
    if (window.inApp) { location.href = "kode-emu://open"; return; }
    const pick = el("input", { type: "file", accept: ".bin" });
    pick.onchange = () => pick.files[0] && this.file(pick.files[0]);
    pick.click();
  }

  async file(file) {
    this.close();
    const why = await this.put(file);
    if (why) this.cannot(file.name, t(why));
  }

  /** Whether it is being opened. */
  async open(path) {
    this.close();
    const name = path.replace(/\/+$/, "").split("/").pop();
    this.now.opening = name;
    this.show();
    let why;
    try {
      const r = await fetch("../api/open", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ path }) });
      if (r.ok) return true;   // it starts again, and the line lost brings the page along
      const j = await r.json();
      why = j.said ? said(j.said) : j.error;
    } catch (e) { why = e.message; }
    this.now.opening = null;
    this.show();
    this.cannot(name, why);
    return false;
  }

  cannot(name, why) { this.notice(t("{x} cannot be opened", name), [why], t("Open another"), () => this.pick()); }

  /** @lines under @title until the person closes it, what else they may do, and @more buttons beside. */
  notice(title, lines, does, act = () => {}, ...more) {
    const box = $("notice");
    box.replaceChildren(
      el("header", {}, el("h2", {}, title), el("button.shut", { onclick: () => this.close(), "aria-label": t("Close") }, "✕")),
      ...lines.map((l) => (l instanceof Node ? l : el("p", {}, l))),
      el("footer", {}, el("button.go", { onclick: () => { this.close(); act(); } }, does), ...more));
    box.hidden = false;
  }
  close() { $("notice").hidden = true; }
}
