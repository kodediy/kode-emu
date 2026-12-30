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

/** The Kode Dot in small, in its own colours: its shape is the real one's, as wide to its height. For a svg of 24 x 24. */
export const KODE_DOT = '<rect x="5.1" y="1.1" width="13.8" height="21.8" rx="3.1" fill="#fff" stroke="#191919" stroke-width="1.3"/><rect x="7" y="3" width="10" height="11.3" rx="2.9" fill="#191919" stroke="none"/><path stroke="#191919" stroke-width="1.7" d="M9.4 16.3v3.8M7.5 18.2h3.8"/><g stroke="none"><circle cx="15.6" cy="16.7" r="1.35" fill="#028AC2"/><circle cx="13.9" cy="19.9" r="1.35" fill="#D8262C"/></g>';
