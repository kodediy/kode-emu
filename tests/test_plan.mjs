// How long a plan lasts (ui/plan.js). node --test tests/test_plan.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// The page's other modules need a page: only the sums are tried here.
const src = readFileSync(new URL("../ui/plan.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { pace } = await import(`data:text/javascript,${encodeURIComponent(src)}`);

const month = (more) => ({ usedPct: 30, overPct: 0, creditsPct: 0, parts: { kody: 20, builds: 10 }, from: "2026-12-01T00:00:00Z", meterStart: null, now: "2026-12-16T00:00:00Z", renewsAt: "2027-01-01T00:00:00Z", ...more });

test("a plan spent slowly lasts until it renews", () => assert.equal(pace(month()).is, "lasts"));
test("one spent fast says the day it ends", () => {
  const p = pace(month({ usedPct: 75, parts: { kody: 75 } }));
  assert.deepEqual([p.is, new Date(p.on).toISOString().slice(0, 10)], ["ends", "2026-12-21"]);
});
test("the pace is counted from the last reset", () => assert.equal(pace(month({ meterStart: "2026-12-14T00:00:00Z" })).is, "ends"));
test("with nothing spent there is no pace", () => assert.equal(pace(month({ usedPct: 0, parts: { kody: 0 } })).is, "unused"));
test("a spent plan is out, or on credits", () => {
  assert.equal(pace(month({ usedPct: 100 })).is, "out");
  assert.equal(pace(month({ usedPct: 100, creditsPct: 12 })).is, "credits");
});
