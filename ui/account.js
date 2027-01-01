// The person's Kode account, and compiling their app in it or on this computer
// (crates/kode-emu/src/cloud.rs): where.js has the choice. Signing in goes through the person's own browser;
// Compile is over the code, and the app it leaves goes into the Kode Dot by itself.

import { el } from "./make.js";
import { percent, said, t } from "./words.js";

const $ = (id) => document.getElementById(id);
const HOME = "https://app.kode.diy";
const CLOUD = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 18.5a4.5 4.5 0 0 1-.6-8.96A6 6 0 0 1 18 11a3.8 3.8 0 0 1-.5 7.5z"/><path d="m9.7 13.6 2.3-2.3 2.3 2.3M12 11.5v5"/></svg>';

export class Account {
  /** @show says how it goes; @code is the open project's, if one is; @opener has the notices; @settings makes what goes under all of it. */
  constructor(now, show, code, opener, settings) {
    Object.assign(this, { now, show, code, opener, settings, is: {}, me: $("me"), box: $("profile") });
    this.me.onclick = () => (this.box.hidden ? this.open() : this.close());
    if (code) {
      this.make = el("button.make", { onclick: () => this.compile() });
      this.make.innerHTML = CLOUD;
      this.make.append(el("span"));
      // The cloud takes a Kode project: an app by itself is compiled where it was made.
      this.make.hidden = now.opened?.kind !== "project";
      code.head.append(this.make);
    }
    // Before the code's own Escape, which goes back to the table.
    addEventListener("keydown", (e) => { if (e.key === "Escape" && !this.box.hidden) { e.stopImmediatePropagation(); this.close(); } }, { capture: true });
    addEventListener("pointerdown", (e) => { if (!this.box.hidden && !this.box.contains(e.target) && !this.me.contains(e.target) && !this.make?.contains(e.target)) this.close(); }, { capture: true });
    // The app's own call: where the person wants their copy.
    window.copyTo = (folder) => this.copy(folder);
    // The copy of an example, open now: compiling it was what was wanted.
    const next = sessionStorage.getItem("compile");
    sessionStorage.removeItem("compile");
    this.follow().then(() => { if (next && next === now.opened?.path) this.compile(); });
  }

  async ask(what) {
    const r = await fetch("../api/cloud", what && { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(what) });
    const j = await r.json();
    if (!r.ok) throw new Error(j.said ? said(j.said) : j.error);
    return j;
  }

  /** How it is, and again every little while as long as something goes on. */
  async follow() {
    if (this.following) return;
    this.following = true;
    try {
      do {
        this.take(await this.ask());
        if (this.busy) await new Promise((r) => setTimeout(r, 700));
      } while (this.busy);
    } catch { /* the line is lost: the page says so, and starts again */ }
    this.following = false;
  }

  get busy() { return !!(this.is.entering || this.is.build || this.is.kode?.does || this.is.publishing || this.is.uploading); }

  take(is) {
    const was = this.is;
    this.is = is;
    this.draw();
    // What was wanted was to compile: it goes on by itself.
    if (was.entering && is.account && this.then) { this.then = false; this.compile(); }
    else if (!is.entering) this.then = false;
    if (is.failed) { this.failed(is.failed); this.ask({ do: "heard" }).catch(() => {}); }
    this.show();
    this.onchange?.();
  }

  draw() {
    const who = this.is.account;
    this.me.hidden = false;
    this.me.className = who ? "in" : "";
    this.me.title = who ? t("Your account") : t("Sign in to Kode");
    this.me.replaceChildren(...(who ? [face(who), el("span", {}, who.name)] : [t("Sign in")]));
    if (this.make) {
      this.make.disabled = this.busy;
      this.make.lastChild.textContent = this.is.build ? t("Compiling") : t("Compile");
    }
  }

  // ---- The profile ----

  close() { this.box.hidden = true; }
  open(wrong) {
    const who = this.is.account;
    const go = (name, path) => el("a", { href: `${HOME}${path}`, target: "_blank", rel: "noopener", onclick: () => this.close() }, name);
    this.box.replaceChildren(...(who ? [
      el("div.who", {}, face(who), el("div", {}, el("h2", {}, who.name), el("small", {}, t("Kode account")))),
      wrong ? el("p.wrong", { role: "alert" }, wrong) : "",
      el("nav", {}, el("button", { onclick: () => { this.close(); this.onprojects(); } }, t("My projects")), this.plan(go), el("button", { onclick: () => this.leave() }, t("Sign out"))),
    ] : [
      el("h2", {}, t("Sign in to Kode")),
      el("p", {}, t("Compile your apps without installing anything.")),
      wrong ? el("p.wrong", { role: "alert" }, wrong) : "",
      el("button.go", { onclick: () => this.enter() }, t("Sign in with the browser")),
    ]), this.settings());
    this.box.hidden = false;
    this.onopen?.();
    this.box.querySelector(".go, nav > *").focus({ focusVisible: false });
  }

  /** The plan: on the web, until the account says it to Kode Emu too (cloud.rs); then, a window here. */
  plan(go) {
    const name = t("My plan and usage");
    const here = (month) => el("button.agents", { onclick: () => { this.close(); this.onplan(month); } }, name, el("span", {}, `${percent(month.usedPct)} ›`));
    const line = go(name, "/usage");
    // One no is enough until the window is opened again.
    if (!this.noplan) {
      this.ask({ do: "plan" }).then(({ month }) => {
        if (month) line.replaceWith(here(month));
        else this.noplan = true;
      }, () => {});
    }
    return line;
  }

  async enter() {
    const then = this.then;
    this.close();
    try { await this.ask({ do: "enter" }); this.is = { ...this.is, entering: true }; this.then = then; this.draw(); this.show(); this.follow(); }
    catch (e) { this.open(e.message); this.then = then; }
  }

  async leave() {
    this.noplan = false;
    try { await this.ask({ do: "leave" }); this.close(); } catch (e) { this.open(e.message); }
    this.follow();
  }

  // ---- Compiling ----

  /** The app whose code is seen, if it is one's. */
  app() {
    const in_ = this.code.at?.split("/")[0];
    return this.code.files.includes(`${in_}/CMakeLists.txt`) ? in_ : undefined;
  }

  async compile() {
    if (this.busy) return;
    this.opener.close();
    this.code.unmark();
    const at = this.is.compiles?.at;
    if (!at) { this.close(); this.askWhere(); return; }
    if (at === "kode" && !this.is.account) { this.then = true; this.open(); return; }
    this.close();
    if (this.now.opened?.carried && window.inApp) {
      this.opener.notice(t("This example comes with Kode Emu"), [t("Save your own copy to change it and compile it.")], t("Choose where to save it"), () => { location.href = "kode-emu://copy"; });
      return;
    }
    try {
      await this.ask({ do: "build", app: this.app() });
      this.is = { ...this.is, build: at === "here" ? { does: "compiling", seconds: 0 } : { does: "sending" } };
      this.draw(); this.show(); this.follow();
    } catch (e) { this.opener.notice(t("Can't compile it"), [e.message], t("Got it")); }
  }

  /** The example that is open, copied into @folder, opened there and compiled. */
  async copy(folder) {
    try {
      const { path } = await this.ask({ do: "copy", to: folder });
      sessionStorage.setItem("compile", path);
      if (!(await this.opener.open(path))) sessionStorage.removeItem("compile");
    } catch (e) { this.opener.notice(t("The copy wasn't saved"), [e.message], t("Got it")); }
  }

  /** What goes on, in words. */
  doing() {
    const b = this.is.build;
    if (this.is.entering) return t("Waiting for your approval in the browser…");
    if (!b) return null;
    if (b.does === "sending") return t("Uploading the app…");
    if (b.does === "queued") return b.place > 0 ? t("Waiting in line: {x} ahead", b.place) : t("Waiting in line…");
    return b.does === "compiling" ? t("Compiling… {x}", `${Math.floor(b.seconds / 60)}:${String(b.seconds % 60).padStart(2, "0")}`) : t("Installing the app…");
  }
  /** What stops it, for beside those words: a browser that was closed never answers. */
  stops() { return this.is.entering ? el("button", { onclick: async () => { this.then = false; await this.ask({ do: "cancel" }).catch(() => {}); } }, t("Cancel")) : null; }

  failed({ of, said: why, errors, log }) {
    if (of === "account") { this.opener.notice(t("You're not signed in"), [said(why)], t("Got it")); return; }
    const [first, ...rest] = errors ?? [];
    if (!first && !log) { this.opener.notice(of === "views" ? t("The view wasn't published") : of === "upload" ? t("The project wasn't uploaded") : t("Can't compile it"), [said(why)], t("Got it")); return; }
    const path = first?.file.replace(/^firmware\//, ""), seen = !!this.code?.files.includes(path);
    const where = (e) => `${e.file.split("/").pop()}${e.line ? `, ${t("line {x}", e.line)}` : ""}\n${e.message}`;
    const all = [said(why), ...(errors ?? []).map((e) => `${e.file}:${e.line}: ${e.message}`), errors?.length ? "" : log].join("\n").trim();
    const copy = el("button.off", {}, t("Copy for your AI"));
    copy.onclick = async () => { try { await navigator.clipboard.writeText(all); copy.textContent = t("Copied"); } catch { copy.textContent = t("Select it and copy it"); } };
    this.opener.notice(said(why), [el("p.at", {}, first ? where(first) : log.split("\n").slice(-8).join("\n")), ...(rest.length ? [t("And {x} more", rest.length)] : [])],
      seen && first.line ? t("Show in code") : t("Got it"), () => { if (seen && first.line) this.see(path, first.line); }, copy);
  }

  async see(path, line) {
    if (!this.code.open) await this.oncode();
    await this.code.mark(path, line);
  }
}

const face = (who) => el("i.face", { style: "font-style: normal", "aria-hidden": "true" }, [...who.name][0]?.toUpperCase() ?? "K");
