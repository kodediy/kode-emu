// The project's code, over its table while it is open: the tree of firmware/, or of
// the ESP-IDF project of an app by itself,
// and the file that is pressed. It is only seen: nothing here changes a file.
// Each is read again as it is opened, as an AI may be writing it meanwhile.

import { el } from "./make.js";
import { language, t } from "./words.js";

const last = (path) => path.slice(path.lastIndexOf("/") + 1);
/** CodeMirror, as the old page has it, got the first time that code is opened. */
const EDITOR = new URL("../vendor/codemirror/", import.meta.url);

export class Code {
  /** @folder gives { name, files }; @file gives one, by its path, as a Response; @leave goes back to the table. */
  constructor(folder, file, leave) {
    Object.assign(this, { folder, file, leave, open_dirs: new Set(), docs: new Map(), files: [] });
    this.box = document.getElementById("code");
    this.tree = el("nav.tree", { "aria-label": t("Files") });
    this.path = el("span");
    this.head = el("header", {}, this.path);
    this.page = el("div.page");
    this.box.append(this.tree, el("article", {}, this.head, this.page));
    // The table's keys are the Kode Dot's buttons: not while it is covered.
    addEventListener("keydown", (e) => {
      if (!this.open || !(document.getElementById("ais")?.hidden ?? true)) return;
      if (e.key === "Escape") { e.stopImmediatePropagation(); this.leave(); }
      else if (!this.box.contains(e.target)) e.stopImmediatePropagation();
    }, { capture: true });
    this.box.addEventListener("keydown", (e) => this.key(e));
  }

  get open() { return !this.box.hidden; }

  show(on) { return (this.shown = this.turn(on)); }
  async turn(on) {
    if (on === this.open) return;
    this.box.hidden = !on;
    if (!on) return;
    try {
      const [{ name, files }] = await Promise.all([this.folder(), this.editor()]);
      this.name = name; this.files = files;
      this.cm.refresh();
      if (!files.includes(this.at)) this.at = first(files);
      if (!this.at) { this.draw(); return this.say(t("This project has no code yet.")); }
      await this.go(this.at);
    } catch (e) { console.error(e); this.say(t("The files cannot be read: {x}", e.message)); }
  }

  /** What is used to show code, once. */
  editor() { return (this.ready ??= this.lay()); }
  async lay() {
    const get = (tag, props) => new Promise((done, failed) => document.head.append(el(tag, { ...props, onload: done, onerror: () => failed(new Error("CodeMirror")) })));
    const script = (at) => get("script", { src: new URL(at, EDITOR).href });
    await Promise.all([get("link", { rel: "stylesheet", href: new URL("codemirror.css", EDITOR).href }), script("codemirror.js")]);
    await Promise.all(["clike", "cmake", "markdown"].map((m) => script(`mode/${m}/${m}.js`)));
    few(window.CodeMirror);
    this.holder = el("div.holder");
    this.cm = window.CodeMirror(this.holder, { readOnly: true, lineNumbers: true, cursorBlinkRate: -1, tabSize: 4 });
    this.cm.getInputField().setAttribute("aria-label", t("Code"));
  }

  // ---- The tree ----

  draw() {
    const root = { dirs: new Map(), files: [] };
    for (const path of this.files) {
      let d = root;
      for (const n of path.split("/").slice(0, -1)) { if (!d.dirs.has(n)) d.dirs.set(n, { dirs: new Map(), files: [] }); d = d.dirs.get(n); }
      d.files.push(path);
    }
    const by = new Intl.Collator(language, { numeric: true }).compare;
    const rows = (d, at, deep) => [
      ...[...d.dirs].sort(([a], [b]) => by(a, b)).map(([name, inside]) => {
        const here = `${at}${name}/`, on = this.open_dirs.has(here);
        const e = el("details", { open: on }, el("summary", { style: `--deep: ${deep}` }, name));
        const fill = () => { if (e.open && e.childElementCount === 1) e.append(...rows(inside, here, deep + 1)); };
        fill();
        e.ontoggle = () => { this.open_dirs[e.open ? "add" : "delete"](here); fill(); };
        return e;
      }),
      ...d.files.sort((a, b) => by(last(a), last(b))).map((path) =>
        el("button", { style: `--deep: ${deep}`, "aria-current": String(path === this.at), onclick: () => this.go(path) }, last(path))),
    ];
    const was = this.tree.scrollTop;
    this.tree.replaceChildren(el("h2", {}, this.name), ...rows(root, "", 0));
    this.tree.scrollTop = was;
  }

  /** Up and down, through what is seen of it. */
  key(e) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step || !this.tree.contains(e.target)) return;
    const seen = [...this.tree.querySelectorAll("summary, button")].filter((x) => x.offsetParent);
    seen[seen.indexOf(e.target) + step]?.focus();
    e.preventDefault();
  }

  // ---- The file ----

  async go(path) {
    this.at = path;
    this.unmark();
    path.split("/").slice(0, -1).reduce((at, n) => { this.open_dirs.add(`${at}${n}/`); return `${at}${n}/`; }, "");
    // Pressed, it stays where the pointer and the keys have it: the tree is only drawn again for others.
    const row = document.activeElement, pressed = this.tree.contains(row) && row.tagName === "BUTTON";
    if (pressed) for (const b of this.tree.querySelectorAll("button")) b.setAttribute("aria-current", String(b === row));
    else this.draw();
    this.path.textContent = path.split("/").join(" / ");
    const r = await this.file(path);
    if (this.at !== path) return;   // another was pressed meanwhile
    if (!r.ok) return this.say(r.status === 413 ? t("It's too big to show here.") : r.status === 415 ? t("It's not text.") : t("It's no longer there."));
    if (r.headers.get("content-type").startsWith("image/")) {
      const src = URL.createObjectURL(await r.blob()), img = el("img", { src, alt: last(path) });
      img.onload = img.onerror = () => URL.revokeObjectURL(src);
      this.page.replaceChildren(el("div.other", {}, img));
      return;
    }
    const text = await r.text();
    if (this.at !== path) return;
    // Each keeps where it was being read.
    let doc = this.docs.get(path);
    if (!doc) this.docs.set(path, doc = window.CodeMirror.Doc(text, mode(path)));
    else if (doc.getValue("\n") !== text.replace(/\r\n?/g, "\n")) doc.setValue(text);
    if (!this.holder.isConnected) this.page.replaceChildren(this.holder);
    if (this.cm.getDoc() !== doc) this.cm.swapDoc(doc);
    this.cm.refresh();
  }

  /** @line of @path, seen and marked until it is opened again. */
  async mark(path, line) {
    if (!this.open || !this.files.includes(path)) return;
    await this.go(path);
    const doc = this.docs.get(path);
    if (!doc || line < 1 || line > doc.lineCount()) return;
    this.marked = [doc, doc.addLineClass(line - 1, "background", "wrong-line")];
    this.cm.scrollIntoView({ line: line - 1, ch: 0 }, 160);
  }
  unmark() { if (this.marked) this.marked[0].removeLineClass(this.marked[1], "background", "wrong-line"); this.marked = null; }

  say(text) { this.page.replaceChildren(el("div.other", {}, el("p", {}, text))); }
}

/** The one to begin with: the app's own, or what there is to read. */
function first(files) {
  for (const like of [/(^|\/)main\/app_ao\.c$/, /(^|\/)main\/app_main\.c$/, /(^|\/)main\/[^/]+\.c(pp)?$/, /README\.md$/]) { const f = files.find((p) => like.test(p)); if (f) return f; }
  return files[0];
}

const mode = (path) => (/\.(c|h|cpp|hpp|cc|ino)$/i.test(path) ? "text/x-c++src" : /(^|\/)CMakeLists\.txt$|\.cmake$/.test(path) ? "text/x-cmake" : /\.md$/i.test(path) ? "text/x-markdown"
  : /\.(json|js|ts)$/.test(path) ? "few" : /\.(ya?ml|py|sh|toml|defaults|csv)$|(^|\/)(\.gitignore|sdkconfig)$/.test(path) ? { name: "few", hash: true } : null);

/** Words, numbers and what is said, for the small files that CodeMirror's modes here do not know. */
function few(CodeMirror) {
  CodeMirror.defineMode("few", (_, { hash }) => ({ token(s) {
    if (s.eatSpace()) return null;
    if (s.match(hash ? /^#.*/ : /^\/\/.*/)) return "comment";
    if (s.match(/^"(?:[^"\\]|\\.)*"/) || s.match(/^'(?:[^'\\]|\\.)*'/)) return s.match(/^\s*:/, false) ? "key" : "string";
    if (hash && !s.string.slice(0, s.pos).trim() && s.match(/^[\w./-]+(?=\s*[:=])/)) return "key";
    if (s.match(/^-?\d+(\.\d+)?\b/)) return "number";
    if (s.match(/^(true|false|null|None|True|False|import|from|export|const|let|function|def|for|in|if|elif|else|return|with|as)\b/)) return "keyword";
    if (!s.match(/^[\w$]+/)) s.next();
    return null;
  } }));
}
