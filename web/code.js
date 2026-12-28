// The Code tab: the project's app (kode-emu run <project>), its files as a
// tree on the left and the one open in an editor on the right, after the
// projects of apps.kode.diy. Save writes it back, Run saves it, builds the app
// again and restarts the Kode Dot with it. Hidden when kode-emu runs no project.

(() => {
  const $ = (id) => document.getElementById(id);
  const tab = $("codebtn"), sim = $("tabsim"), tree = $("codetree"), st = $("codest");
  let editor = null, path = null, saved = "", busy = false, app = "";

  const say = (t) => { st.textContent = t; };
  const modeOf = (p) => /\.(c|h|cpp|hpp)$/i.test(p) ? "text/x-csrc" : /\.md$/i.test(p) ? { name: "markdown", xml: false }
    : /CMakeLists\.txt$|\.cmake$/i.test(p) ? "cmake" : null;
  const dirty = () => editor && path && editor.getValue() !== saved;

  async function open(p) {
    if (p === path) return;
    if (dirty() && !confirm(`${short(path)} has changes that are not saved. Open ${short(p)} anyway?`)) return;
    const r = await fetch(`api/project/file?path=${encodeURIComponent(p)}`);
    if (!r.ok) { say(`Could not open ${short(p)}: ${(await r.json().catch(() => ({}))).error ?? r.status}`); return; }
    saved = await r.text();
    path = p;
    editor.setOption("mode", modeOf(p));
    editor.setValue(saved);
    editor.clearHistory();
    for (const f of tree.querySelectorAll(".file")) f.classList.toggle("on", f.dataset.path === p);
    say("");
  }
  const short = (p) => (p ?? "").slice(app.length + 1);

  async function save() {
    if (!path || !dirty()) return true;
    const text = editor.getValue();
    const r = await fetch(`api/project/file?path=${encodeURIComponent(path)}`, { method: "PUT", body: text });
    if (!r.ok) { say(`Not saved: ${(await r.json().catch(() => ({}))).error ?? r.status}`); return false; }
    saved = text;
    say(`Saved ${short(path)}.`);
    return true;
  }

  async function run() {
    if (busy) return;
    busy = true; $("coderun").disabled = true;
    try {
      if (!(await save())) return;
      say("Building… (the console in Settings says how it goes)");
      const t0 = performance.now();
      const r = await fetch("api/project/run", { method: "POST" });
      const j = await r.json().catch(() => ({}));
      say(j.ok ? `Built in ${((performance.now() - t0) / 1000).toFixed(0)} s: the Kode Dot runs it.` : `The build failed: ${(j.error ?? "").split("\n").slice(-6).join(" ").slice(0, 400)}`);
    } finally {
      busy = false; $("coderun").disabled = false;
    }
  }

  async function copy() {
    try { await navigator.clipboard.writeText(editor.getValue()); say(`Copied ${short(path)}.`); }
    catch { say("Could not copy: the browser said no."); }
  }

  // The app's files as a tree: folders first, then files, each in name order.
  function drawTree(files) {
    const root = { dirs: new Map(), files: [] };
    for (const f of files) {
      const parts = f.slice(app.length + 1).split("/");
      let d = root;
      for (const seg of parts.slice(0, -1)) {
        if (!d.dirs.has(seg)) d.dirs.set(seg, { dirs: new Map(), files: [] });
        d = d.dirs.get(seg);
      }
      d.files.push({ name: parts.at(-1), path: f });
    }
    const out = [];
    const walk = (d, depth) => {
      for (const [name, sub] of [...d.dirs].sort(([a], [b]) => a.localeCompare(b))) {
        const el = document.createElement("div");
        el.className = "dir"; el.textContent = name; el.style.paddingLeft = `${10 + depth * 16}px`;
        out.push(el);
        walk(sub, depth + 1);
      }
      for (const f of d.files.sort((a, b) => a.name.localeCompare(b.name))) {
        const el = document.createElement("div");
        el.className = "file"; el.textContent = f.name; el.dataset.path = f.path; el.title = short(f.path);
        el.style.paddingLeft = `${10 + depth * 16}px`;
        el.onclick = () => open(f.path);
        out.push(el);
      }
    };
    const top = document.createElement("div");
    top.className = "dir"; top.textContent = app.split("/").at(-1);
    out.push(top);
    walk(root, 1);
    tree.replaceChildren(...out);
  }

  function show(coding) {
    document.documentElement.classList.toggle("coding", coding);
    tab.classList.toggle("on", coding);
    sim.classList.toggle("on", !coding);
    if (coding) setTimeout(() => editor.refresh(), 0);
  }

  async function init() {
    sim.onclick = () => show(false);
    const r = await fetch("api/project").catch(() => null);
    if (!r || !r.ok) return;   // no project: no Code tab
    const p = await r.json();
    app = p.app;
    $("projname").textContent = p.name;
    document.title = `${p.name} · Kode Dot Emulator`;
    tab.hidden = false;
    editor = CodeMirror.fromTextArea($("codetext"), { lineNumbers: true, indentUnit: 4, tabSize: 4 });
    editor.setOption("extraKeys", { "Cmd-S": save, "Ctrl-S": save, "Cmd-Enter": run, "Ctrl-Enter": run });
    editor.on("change", () => { if (dirty()) say(`${short(path)}: not saved`); });
    drawTree(p.files);
    const main = p.files.find((f) => /\/main\/[^/]+\.(c|cpp)$/.test(f)) ?? p.files[0];
    if (main) await open(main);
    $("codesave").onclick = save;
    $("coderun").onclick = run;
    $("codecopy").onclick = copy;
    tab.onclick = () => show(true);
    window.addEventListener("beforeunload", (e) => { if (dirty()) e.preventDefault(); });
  }
  init();
})();
