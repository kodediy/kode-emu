// Small makers of the page's own elements.

/** An element: its tag and classes ("div.row"), what it has, what is in it. */
export function el(what, props = {}, ...inside) {
  const [tag, ...classes] = what.split("."), e = document.createElement(tag);
  if (classes.length) e.className = classes.join(" ");
  for (const [k, v] of Object.entries(props)) if (k in e) e[k] = v; else e.setAttribute(k, v);
  e.append(...inside.filter((x) => x !== null && x !== undefined));
  return e;
}

/** A switch, on or off, that says so to @on. */
export function toggle(label, is, on) {
  const b = el("button.switch", { role: "switch", "aria-label": label, "aria-checked": String(is) });
  b.onclick = () => { const now = b.getAttribute("aria-checked") !== "true"; b.setAttribute("aria-checked", String(now)); on(now); };
  return el("div.row", {}, el("span", {}, label), b);
}

/** A slider from @min to @max at @is, its value written by @say. */
export function slider(label, min, max, is, say, on) {
  const v = el("span.num", {}, say(is)), r = el("input", { type: "range", min, max, "aria-label": label });
  const at = () => r.style.setProperty("--at", `${(r.value - min) / (max - min) * 100}%`);
  r.value = is; at();
  r.oninput = () => { at(); v.textContent = say(Number(r.value)); on(Number(r.value)); };
  return el("div", {}, el("div.row", {}, el("span", {}, label), v), r);
}
