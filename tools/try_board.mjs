// The board in the window tried with no hand on the screen: a project that has
// one is opened, it is seen in its three ways, and it follows its files. While
// FOLDER/<way>.there exists, that way is on the screen, for its picture. Needs node 22.
//     node tools/try_board.mjs http://127.0.0.1:8765/ FOLDER PCB
import { cpSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const [url, out, pcb] = process.argv.slice(2);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const json = async (path) => (await fetch(url + path)).json();
const post = (path, body) => fetch(url + path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
async function until(what, is, seconds) {
  let last;
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await wait(300)) {
    try { last = await is(); if (last) { console.log(`ok: ${what}`); return last; } } catch (e) { last = e.message; }
  }
  throw Error(`not in ${seconds} s: ${what}\n${last}\n${JSON.stringify((await json("api/look").catch(() => null))?.board)}`);
}

const project = join(mkdtempSync(join(tmpdir(), "kode-emu-board-")), "dimmer"), folder = join(project, "hardware/pcb");
cpSync(resolve(import.meta.dirname, "../examples/dimmer"), project, { recursive: true });
cpSync(pcb, folder, { recursive: true });
const before = await json("api/open"), said = await post("api/open", { path: project });
if (!said.ok) throw Error(await said.text());
await until("a project with a board opens", async () => (await json("api/open")).run !== before.run, 60);
const { board } = await until("it has a board", async () => { const s = await json("api/stats"); return s.board && s; }, 30);

let from;
for (const way of ["schematic", "copper", "solid"]) {
  from = Date.now();
  // Asked again until it is: the page starts again with each project, and what it was asked before is gone.
  await until(`its ${way} is seen`, async () => { await post("api/show", { board: way }); const b = (await json("api/look")).board; return b?.seen === way && b.there && !b.says; }, 90);
  await wait(1500);
  writeFileSync(join(out, `${way}.there`), "");
  await until("its picture is taken", () => !existsSync(join(out, `${way}.there`)), 30);
}
// Each time the window stopped, and how long after its solid was asked for: here nothing of it is kept from another time.
const stops = ((await json("api/log?is=slow&last=400")).events ?? []).filter((e) => e.at * 1000 >= from);
console.log("the window stopped, in ms (the page's own work):", stops.map((e) => `${e.for_ms} (${e.ours_ms}) at ${((e.at * 1000 - from) / 1000).toFixed(1)} s`).join(", ") || "never");
console.log("a picture of it takes, in ms:", (await json("api/look")).draw_ms);
writeFileSync(join(out, "board-look.jpg"), Buffer.from(await (await fetch(`${url}api/look.jpg`)).arrayBuffer()));

const file = join(folder, readdirSync(folder).find((f) => f.endsWith(".kicad_pcb")));
writeFileSync(file, `${readFileSync(file, "utf8").trimEnd()}\n\n`);
await until("it follows its files", async () => { const s = await json("api/stats"); return s.board && s.board !== board; }, 30);
await wait(3000);
await until("and is seen again", async () => { const b = (await json("api/look")).board; return b?.there && !b.says; }, 60);

// From one to another before the one before is there, and to the table and back.
for (const way of ["solid", "schematic", "solid", false, "solid", "copper", "solid", false, "solid"]) await post("api/show", { board: way });
await until("and changed in a hurry, it is seen", async () => { const b = (await json("api/look")).board; return b?.seen === "solid" && b.there && !b.says; }, 60);
await wait(3000);

const { errors } = await json("api/look");
if (errors.length) throw Error(`the page's errors:\n${errors.join("\n")}`);
await post("api/show", { board: false });
rmSync(resolve(project, ".."), { recursive: true });
