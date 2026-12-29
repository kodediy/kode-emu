// The 3D table tried as a person would, with no hand on the screen: the arm
// writes KODE and knocks the tower down, "Start again" puts it back up, and
// the page itself says how it goes (ui/look.js). Needs node 22.
//     node tools/try_table.mjs http://127.0.0.1:8765/ FOLDER [PICTURES_A_SECOND]
// With a number, fewer pictures a second than that is a failure too.
import { mkdirSync, writeFileSync } from "node:fs";

const [url, out, least = 0] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const look = async () => { const r = await fetch(`${url}api/look`); if (!r.ok) throw Error(`${r.status} ${await r.text()}`); return r.json(); };
const picture = async (name) => writeFileSync(`${out}/${name}.jpg`, Buffer.from(await (await fetch(`${url}api/look.jpg`)).arrayBuffer()));
/** Looks until @is says so of what it sees; what it saw. */
async function until(what, is, seconds) {
  let l = null, why = "";
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await wait(500)) {
    try { l = await look(); if (is(l)) { console.log(`ok: ${what}`); return l; } } catch (e) { why = e.message; }
  }
  throw Error(`not in ${seconds} s: ${what}\n${why}\n${JSON.stringify(l)}`);
}

const ws = new WebSocket(`${url.replace(/^http/, "ws")}ws`);
await new Promise((r, no) => { ws.onopen = r; ws.onerror = () => no(Error("no WebSocket")); });
const BUTTONS = 0x81, TOP = 1;   // crates/kodedot-board/src/proto.rs
const buttons = (mask) => ws.send(new Uint8Array([0x4b, 0x44, BUTTONS, 1, 0, 0, 0, mask]));

const top = (l) => l.bodies.cube3[2] * 1000;   // the tower's highest cube, in mm
const say = (l) => console.log(JSON.stringify({ version: l.version, pictures: l.pictures, pace: l.pace, hidden: l.hidden, size: l.size, graphics: l.graphics }));
const start = await until("the app is on and the tower stands", (l) => l.ready && top(l) > 30, 90);
await picture("1-start");
buttons(TOP); await wait(300); buttons(0);
await until("the arm moves", (l) => Math.abs(l.servos["servo-shoulder"].angle - start.servos["servo-shoulder"].angle) > 0.1, 30);
await wait(5000);
const busy = await look();
say(busy);
await picture("2-writing");
await until("the tower is down", (l) => top(l) < 25, 60);
await wait(1500);
await picture("3-down");
ws.send(JSON.stringify({ power: "again" }));
const end = await until("it starts again, with the tower up", (l) => l.ready && top(l) > 30 && Math.abs(l.servos["servo-shoulder"].angle) < 0.5, 60);
await picture("4-again");
say(end);
ws.close();
if (end.errors.length) throw Error(`the page's errors:\n${end.errors.join("\n")}`);
if (busy.pictures.per_second < +least) throw Error(`${busy.pictures.per_second} pictures a second, fewer than ${least}`);
