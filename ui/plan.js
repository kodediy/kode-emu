// The person's plan in Kode and what they spent of it this month, as shares of
// the plan: never koins, never money, as on Kode's web. What there is to say comes
// from their account (`Cloud::plan`, crates/kode-emu/src/cloud.rs), and nothing is
// said until the account lets Kode Emu read it.

import { el } from "./make.js";
import { language, num, percent, t } from "./words.js";

const PLANS = "https://app.kode.diy/plans";
const DAY = 864e5;

/** Of @m, the account's month: whether the plan `lasts`, `ends` before it renews, is `out`, or goes on with `credits`; and when it ends. */
export function pace(m) {
  if (m.usedPct >= 100) return { is: m.overPct > 0 || m.creditsPct > 0 ? "credits" : "out" };
  const used = Object.values(m.parts).reduce((a, v) => a + v, 0) || m.usedPct;
  if (!(used > 0)) return { is: "unused" };
  const now = Date.parse(m.now), days = Math.max(0.5, (now - Date.parse(m.meterStart ?? m.from)) / DAY);
  const on = now + Math.max(0, 100 - used) / (used / days) * DAY;
  return m.renewsAt && on >= Date.parse(m.renewsAt) ? { is: "lasts" } : { is: "ends", on };
}

/** The account's days are UTC's. */
const day = (at) => new Date(at).toLocaleDateString(language, { day: "numeric", month: "long", timeZone: "UTC" });
/** With a tenth where the whole number would say little: 0.7%. */
const share = (v) => (v < 10 ? (v / 100).toLocaleString(language, { style: "percent", maximumFractionDigits: 1 }) : percent(v));

function words(m) {
  const { is, on } = pace(m);
  const goes = { lasts: () => t("At this pace it lasts until then."), ends: () => t("At this pace it runs out around {x}.", day(on)), unused: () => "",
    credits: () => t("You've used it all, and you're on your extra credits."), out: () => t("You've used it all.") }[is]();
  return [m.renewsAt && t("It renews on {x}.", day(m.renewsAt)), goes].filter(Boolean).join(" ");
}

export function openPlan(sheet, m) {
  const { count, pct } = m.builds;
  const rows = [
    ["builds", t("Compiling apps"), count ? t("{x} this month", num(count)) + (pct > 0 ? `, ${t("each about {x}", share(pct / count))}` : "") : t("None this month")],
    ["kody", "Kody", t("Your chats on app.kode.diy")],
    ["running", t("Running on their own"), t("Your projects' views and functions")],
    ["storage", t("Stored files"), t("From your projects")],
  ];
  const name = m.tier[0].toUpperCase() + m.tier.slice(1);
  sheet.open(t("My plan and usage"), 480,
    el("div.used", {}, el("b.num", {}, percent(m.usedPct)), el("span", {}, t("used of your {x} plan", name))),
    el("div.meter", { "aria-hidden": "true" }, el("i", { style: `width: ${Math.min(100, m.usedPct)}%` })),
    el("p", {}, words(m)),
    el("ul.goes.spent", {}, ...rows.map(([id, what, more]) => el("li", {}, el("div", {}, el("b", {}, what), el("small", {}, more)), el("b.num", {}, share(m.parts[id] ?? 0))))),
    el("div.do.end", {}, el("a.soft", { href: PLANS, target: "_blank", rel: "noopener" }, t("Change plan"))));
}
