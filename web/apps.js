// The Apps panel: apps.kode.diy's apps for kodeOS, installed into the Kode
// Dot as the marketplace does with a real one: by the cable when the
// computer has kodeOS's USB console open, else by the phone over Bluetooth
// (kodeOS downloads it over its own Wi-Fi when it has an address, or the
// bytes go over the radio). kode-emu picks the road; this lists and asks.
(() => {
  const $ = (id) => document.getElementById(id);
  const root = document.documentElement;
  const list = $("appslist"), st = $("appsst"), search = $("appssearch");
  let apps = null, busy = null;

  const size = (b) => (b = Number(b)) >= 1 << 20 ? `${(b / (1 << 20)).toFixed(1)} MB` : `${Math.round(b / 1024)} KB`;

  function open(on) {
    root.classList.toggle("apps", on);
    if (on) root.classList.remove("panel");
    if (on && !apps) load();
  }
  $("appsbtn").onclick = () => open(!root.classList.contains("apps"));
  $("settings").addEventListener("click", () => root.classList.remove("apps"));

  async function load() {
    st.textContent = "Asking apps.kode.diy…";
    try {
      const r = await fetch("api/apps");
      const j = await r.json();
      if (!r.ok) throw new Error(j.error || r.statusText);
      apps = j.filter((a) => a.installKind === "kodeos-app" && a.url);
      st.textContent = "";
      draw();
    } catch (e) {
      st.textContent = `Could not list the apps: ${e.message}`;
    }
  }

  function draw() {
    const q = search.value.trim().toLowerCase();
    list.replaceChildren();
    for (const a of apps.filter((a) => !q || `${a.name} ${a.category} ${a.description}`.toLowerCase().includes(q))) {
      const li = document.createElement("li");
      li.dataset.name = a.name;
      const img = document.createElement("img");
      img.alt = ""; img.loading = "lazy";
      if (a.coverImageUrl) img.src = a.coverImageUrl;
      const txt = document.createElement("div");
      txt.className = "txt";
      const h = document.createElement("b"); h.textContent = a.name;
      const m = document.createElement("span"); m.className = "meta";
      m.textContent = [a.category, a.version && `v${a.version.replace(/^0+(\d)/, "$1").replace(/\.0+(\d)/g, ".$1")}`, a.size && size(a.size)].filter(Boolean).join(" · ");
      const d = document.createElement("p"); d.textContent = a.description || "";
      const bar = document.createElement("i"); bar.className = "bar";
      txt.append(h, m, d, bar);
      const b = document.createElement("button");
      b.textContent = "Install";
      b.onclick = () => install(a, li, b);
      li.append(img, txt, b);
      list.append(li);
    }
    if (!list.children.length) st.textContent = q ? "No app matches." : "apps.kode.diy has no apps for kodeOS.";
    else if (!busy) st.textContent = "";
  }
  search.oninput = () => apps && draw();

  async function install(a, li, b) {
    if (busy) return;
    busy = a.name;
    li.classList.add("going");
    for (const x of list.querySelectorAll("button")) x.disabled = true;
    st.textContent = `${a.name}: starting…`;
    try {
      const r = await fetch("api/apps/install", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ id: a.id }) });
      const j = await r.json();
      if (!r.ok) throw new Error(j.error || r.statusText);
    } catch (e) {
      done({ name: a.name, ok: false, error: e.message });
    }
  }

  function done(j) {
    st.textContent = j.ok ? `${j.name}: ${j.road}.` : `${j.name}: not installed: ${j.error}`;
    st.className = j.ok ? "ok" : "bad";
    busy = null;
    for (const li of list.children) { li.classList.remove("going"); li.querySelector(".bar").style.width = ""; }
    for (const x of list.querySelectorAll("button")) x.disabled = false;
  }

  window.addEventListener("kd-appinstall", (e) => {
    const j = e.detail;
    if ("ok" in j) return done(j);
    st.className = "";
    if (j.said) st.textContent = `${j.name}: ${j.said}`;
    if (j.of) {
      const li = [...list.children].find((l) => l.dataset.name === j.name);
      if (li) li.querySelector(".bar").style.width = `${(100 * j.done) / j.of}%`;
      st.textContent = `${j.name}: ${size(j.done)} of ${size(j.of)}`;
    }
  });
})();
