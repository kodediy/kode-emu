// Opening other things tried as a person would, with no hand on the screen:
// what cannot be opened is said and changes nothing, another project works
// with its parts, an app opens by itself, and the arm comes back. The page has
// to follow by itself each time (ui/look.js says how it goes). Needs node 22.
//     node tools/try_open.mjs http://127.0.0.1:8765/ FOLDER
import { copyFileSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const [url, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const examples = resolve(import.meta.dirname, "../examples");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const json = async (path) => (await fetch(url + path)).json();
async function until(what, is, seconds) {
  let last;
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await wait(300)) {
    try { last = await is(); if (last) { console.log(`ok: ${what}`); return last; } } catch (e) { last = e.message; }
  }
  throw Error(`not in ${seconds} s: ${what}\n${last}`);
}
const open = async (path) => { const r = await fetch(`${url}api/open`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ path }) }); return { code: r.status, ...(await r.json()) }; };
const same = (what, is, wanted) => { if (is !== wanted) throw Error(`${what}: ${is}, not ${wanted}`); console.log(`ok: ${what}: ${is}`); };
const picture = async (name) => writeFileSync(`${out}/${name}.jpg`, Buffer.from(await (await fetch(`${url}api/look.jpg`)).arrayBuffer()));

/** Open @path; once its app is on in the page, what is open. */
async function opens(path, title, bodies) {
  const before = await json("api/open"), from = Date.now(), said = await open(path);
  same(`it takes ${title}`, `${said.code} ${said.name}`, `200 ${title}`);
  const now = await until("it starts again", async () => { const o = await json("api/open"); return o.run !== before.run && o; }, 60);
  const look = await until("the page followed, and the app is on", async () => { const l = await json("api/look"); return l.ready && Object.keys(l.bodies).length > 0 === bodies && l; }, 90);
  console.log(`${title}: ${((Date.now() - from) / 1000).toFixed(1)} s, pace ${look.pace}`);
  now.took = (Date.now() - from) / 1000;
  // Where the time went, if it was long: what the journal says, from the start of this run.
  if (now.took > 12) for (const e of (await json("api/log?is=state,console,slow,hidden,page_error&last=400")).events ?? []) if (e.is !== "console" || /mailbox|, an app|start/.test(e.text)) console.log(`    ${((e.at * 1000 - from) / 1000).toFixed(1)} s ${JSON.stringify({ ...e, at: undefined, n: undefined }).slice(0, 160)}`);
  if (look.errors.length) throw Error(`the page's errors:\n${look.errors.join("\n")}`);
  return now;
}

// What cannot be opened.
const first = await json("api/open"), bad = join(tmpdir(), `kode-emu-try-${process.pid}`);
mkdirSync(bad, { recursive: true });
writeFileSync(join(bad, "photo.bin"), "not an app at all");
for (const [path, why] of [[bad, "not a Kode project"], [join(bad, "photo.bin"), "not an app"], [join(bad, "gone"), "not there"]]) {
  const said = await open(path);
  same("refused", `${said.code} ${said.error.includes(why)}`, "422 true");
  console.log(`    ${said.error}`);
}
await wait(1000);
same("what was open is still there", (await json("api/open")).run, first.run);

// Another project: its knob dims its light, its button turns it off.
const dimmer = await opens(join(examples, "dimmer"), "Dimmer", false);
same("with nothing left out", dimmer.notes.length, 0);
const ws = new WebSocket(`${url.replace(/^http/, "ws")}ws`), parts = {};
ws.onmessage = (m) => { if (typeof m.data === "string") Object.assign(parts, JSON.parse(m.data).part_state); };
await new Promise((r, no) => { ws.onopen = r; ws.onerror = () => no(Error("no WebSocket")); });
const part = (name, input) => ws.send(JSON.stringify({ part: { name, input } }));
const light = (about) => () => Math.abs(Number(parts.led?.brightness) - about) < 0.04 && parts.led;
await until("the light is at half, as the knob", light(0.5), 30);
part("potentiometer", "set:position=90");
await until("the knob brings it up", light(0.9), 30);
await picture("1-dimmer");
part("button", "press"); await wait(400); part("button", "release");
await until("the button turns it off", light(0), 30);
ws.close();

// An app by itself, in a folder with nothing else.
copyFileSync(join(examples, "dimmer/.kode/artifacts/firmware/dimmer/dimmer.bin"), join(bad, "loose.bin"));
const loose = await opens(join(bad, "loose.bin"), "Dimmer", false);
same("an app by itself", loose.kind, "app");
same("already installed once, it does not wait for kodeOS to copy it", loose.took < 15, true);
await picture("2-loose");

await opens(join(examples, "servo-arm"), "Servo arm", true);
await picture("3-arm");
rmSync(bad, { recursive: true });
