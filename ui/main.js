// The window: one table, with the Kode Dot and what it moves on it.

import { Look } from "./look.js";   // first: it hears what goes wrong in the rest
import * as THREE from "three";
import { Account } from "./account.js";
import { Advanced } from "./advanced.js";
import { Board } from "./board.js";
import { Cards } from "./cards.js";
import { Code } from "./code.js";
import { Connect } from "./connect.js";
import { Dot, loader } from "./dot.js";
import { Ears } from "./ears.js";
import { Hands } from "./hands.js";
import { Kodes } from "./kodes.js";
import { Library } from "./library.js";
import { Link } from "./link.js";
import { KODE_DOT, el } from "./make.js";
import { Objects } from "./objects.js";
import { Opener } from "./open.js";
import { Mine, ofPerson, ofProject } from "./own.js";
import { Print } from "./print.js";
import { Project } from "./project.js";
import { Sound } from "./sound.js";
import { Stage } from "./stage.js";
import { Projects } from "./projects.js";
import { openPlan } from "./plan.js";
import { Sheet } from "./sheet.js";
import { settings } from "./settings.js";
import { PARTS, load as things } from "./things.js";
import { num, said, t } from "./words.js";
import { tidy } from "./tidy.js";
import { Tries } from "./tries.js";
import { View } from "./view.js";
import { Where, placeName } from "./where.js";
import { Wires } from "./wires.js";
import { World } from "./world.js";

const $ = (id) => document.getElementById(id);
/** J3's positions, as kode-sdk's GPIOs, and the magnetic connector's two. */
const J3 = [8, 9, 10, 11, 12, 13, 14, 21, 19, 20, 17, 18, 15, 16, 26, 27];
/** What there is to know of the Kode Dot now, for whoever draws it. */
const now = { battery: { percent: 80, usb: true }, sd: true, j3: [], gpio: (pos) => `GPIO${J3[pos - 1]}`, state: "off", ready: false,
  // What J3's parts show, what they were set to, what each draws, and what a person can do to each kind.
  parts: {}, set: {}, screens: {}, kinds: new Map() };

const link = new Link(new URL("../ws", location.href).href.replace(/^http/, "ws"));
link.on("battery", (b) => { now.battery = b; });
link.on("sd", (s) => { now.sd = !!s; });
link.on("part_state", (s) => Object.assign(now.parts, s));
link.on("j3_catalogue", (c) => { now.kinds = new Map(c.kinds.map((k) => [k.id, k])); });
// An SSD1306's picture: a bit a pixel, rows top to bottom, the first on the left the highest.
link.on("part_render", ({ name, hex }) => {
  const g = (now.screens[name] ??= el("canvas.oled", { width: 128, height: 64 })).getContext("2d"), im = g.createImageData(128, 64);
  for (let i = 0; i < 128 * 64; i++) {
    const lit = (parseInt(hex.substr((i >> 3) * 2, 2), 16) >> (7 - (i & 7))) & 1;
    im.data.set(lit ? [120, 200, 255, 255] : [0, 0, 0, 255], i * 4);
  }
  g.putImageData(im, 0, 0);
});
const wired = new Promise((done) => link.on("j3", (list) => { now.j3 = list; done(); }));

const stage = new Stage($("table"));
loader.packed = stage.renderer.extensions.has("WEBGL_compressed_texture_astc");
const sound = new Sound(link);

// ---- What is on the table ----
//
// All that listens is made first, and then the line is opened: the screen, the
// console so far and what is plugged in come at once, as the page joins.

const [about, library, opened] = await Promise.all([fetch("../api/scene").then((r) => (r.ok ? r.json() : null)).catch(() => null), fetch("../api/library").then((r) => r.json()).catch(() => ({ parts: [] })), Opener.opened()]);
now.opened = opened;
sound.on = opened?.sound ?? true;
const world = about && new World(stage, about, library.parts);
const [x, y] = about?.scene.dot ?? [0, 0];
const dot = new Dot(stage, link, x * 1000, -y * 1000);
if (world) link.on("poses", (p) => world.hear(p));
const advanced = new Advanced(stage, link, world, now);
new Tries(link);
now.ears = new Ears(link);
const objects = new Objects(stage, link);
/** The Kode account, and compiling in it: made with the code, at the end. */
let account = null;
const connect = new Connect(link, now, () => show(), opened?.agent);
listen();
Opener.follow(link, now);
link.connect();
await wired;
const rides = world?.site("dot");   // on what the scene moves, not on the table
await Promise.all([dot.load(world?.site("robotics") || now.opened?.parts?.some((p) => p.model === "kode:robotics") ? "robotics" : now.j3.length > 0 && "maker"), world?.load(), things()]);
if (rides) (dot.seat = (group) => world.place(rides, group))(dot.group);
// With no pose heard yet, the bodies are where the scene starts: the first pose comes with the clock.
if (world) {
  stage.scene.updateMatrixWorld(true);
  world.wires = new Wires(world, dot, (lines) => opener.notice(t("There's something you should know about the wires"), lines.map(([text, ...x]) => said({ text, with: x })), t("Got it")));
  stage.moving.push(() => world.wires.follow());
}

const boxes = {
  dot: () => new THREE.Box3().setFromObject(dot.glass).expandByVector(new THREE.Vector3(8, 4, 26)).translate(new THREE.Vector3(0, 0, 10)),
  scene: () => rides ? world.box() : world.box().union(new THREE.Box3().setFromCenterAndSize(new THREE.Vector3(-20, 80, 0), new THREE.Vector3(120, 160, 60))),
};
boxes.all = () => { const b = new THREE.Box3().setFromObject(dot.group); if (world) b.union(boxes.scene()); return b.union(objects.box()); };
const from = { dot: new THREE.Vector3(0, 1, 0.42), all: new THREE.Vector3(0.06, 0.62, 1) };
if (!world) from.all = from.dot;
// Riding, it is looked at from in front of its screen, wherever that is now.
if (rides) Object.defineProperty(from, "dot", { get: () => new THREE.Vector3(0, 1, 0.25).applyQuaternion(dot.group.quaternion) });
sound.follow(stage, dot, world);
const look = (what, at_once) => { $("about").classList.toggle("away", what !== "all"); stage.look(boxes[what](), from[what], at_once); };
{
  // As it all starts, whenever this page came: the mat stays the same while things move.
  const b = new THREE.Box3().setFromObject(dot.group, true);
  stage.lay(world ? b.union(world.start()) : b);
}
objects.begin(dot, world, rides, opened?.path);
look("all", true);
// Moved by hand, the table may be under what the project says of itself: it is there again with all in view.
stage.controls.addEventListener("change", () => { if (stage.byHand) $("about").classList.add("away"); });
// It shows whole, with its wires; but a search that takes long keeps nobody waiting.
await Promise.race([world?.wires.ready, new Promise((r) => setTimeout(r, 6000))]);
await stage.warm();
stage.host.classList.add("laid");

// ---- What is over it ----

const cards = new Cards(stage, link, dot, world, now, objects);
const hands = new Hands(stage, link, dot, world, objects, { open: (id, stay) => { if (!stay || cards.id !== id) cards.open(id); }, title: (id) => cards.title(id) });

const ICON = {
  all: '<path d="M4 9V5a1 1 0 0 1 1-1h4M20 9V5a1 1 0 0 0-1-1h-4M4 15v4a1 1 0 0 0 1 1h4M20 15v4a1 1 0 0 1-1 1h-4"/>',
  dot: KODE_DOT,
  library: '<rect x="3.5" y="3.5" width="7" height="7" rx="1.8"/><circle cx="17" cy="7" r="3.5"/><path d="M7 13.5 10.8 20H3.2z"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.8"/>',
  code: '<path d="M8 6.5 2.8 12 8 17.5M16 6.5l5.2 5.5-5.2 5.5M13.6 4.5l-3.2 15"/>',
  board: '<rect x="6.5" y="6.5" width="11" height="11" rx="2"/><path d="M9.5 6.5V3M14.5 6.5V3M9.5 21v-3.500M14.5 21v-3.500M6.5 9.500H3M6.5 14.500H3M21 9.500h-3.500M21 14.500h-3.500"/>',
  print: '<path d="M9 3h6v5l-3 4-3-4zM4 20h16M6 16h12"/>',
  table: '<path d="M6.5 5h11L21 16H3zM5 16v3.5M19 16v3.5"/>',
  view: '<rect x="3" y="4.5" width="18" height="15" rx="3"/><path d="M3 9.2h18M6.3 6.9h.01M9 6.9h.01"/>',
  back: '<path d="M4 5v5h5"/><path d="M4.6 10A8 8 0 1 1 4 13.5"/>',
  advanced: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
};
const button = (icon, name, act) => {
  const b = el("button", { onclick: act, title: name });
  b.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICON[icon]}</svg>`;
  b.append(el("span", {}, name));
  return b;
};
/** How much of the window Advanced takes, as .wide in style.css. */
const ADVANCED = 434;
const more = button("advanced", t("Advanced"), () => advanced.show(advanced.box.hidden));
advanced.onshow = (on) => { more.setAttribute("aria-pressed", String(on)); document.body.classList.toggle("wide", on); stage.toAside = on ? ADVANCED : 0; };
/** Kode's parts, on their own table; the project's goes on underneath, and is drawn when it is back. */
const sheet = new Sheet(), mine = new Mine(sheet, library, (...now) => shelf.renew(...now));
const shelf = new Library([...library.parts, ...PARTS, ...ofProject(about), ...ofPerson(library)], stage, () => cover(null), (kind) => {
  cover(null);
  objects.grew = false;
  const { id } = objects.put(kind), b = objects.box(), seen = (x, z) => { const p = stage.onPage(new THREE.Vector3(x, 0, z)); return p.x > 40 && p.x < stage.size.x - 90 && p.y > 40 && p.y < stage.size.y - 90; };
  if (objects.grew || !seen(b.min.x, b.min.z) || !seen(b.max.x, b.min.z) || !seen(b.min.x, b.max.z) || !seen(b.max.x, b.max.z)) look("all");
  setTimeout(() => objects.onopen(id), 420);   // once it is down
}, mine);
const parts = button("library", t("Library"), () => cover(shelf));
/** Its code; a .bin away from what it was built from has none. */
const code = opened?.code ? new Code(() => fetch("../api/files").then((r) => (r.ok ? r.json() : Promise.reject(new Error(r.status)))), (path) => fetch(`../api/files/one?path=${encodeURIComponent(path)}`), () => cover(null)) : null;
now.code = code;   // the state can come before this line runs
const pages = code && button("code", t("Code"), () => cover(code));
/** Its circuit board; its place is there once it has one, which an AI may make meanwhile. */
const plate = button("board", t("Board"), () => cover(board));
const board = new Board(stage, plate, { notice: (...a) => opener.notice(...a) }, () => cover(null));
/** Its printed parts on a printer's bed; its place is there with something to print. */
const press = button("print", t("Print"), () => cover(print));
const print = new Print(stage, press, now, () => cover(null));
const table = button("table", t("Table"), () => cover(null));
/** @what goes over the project's table, which is not drawn meanwhile: the library, the code, the board, what is printed or nothing. */
function cover(what) {
  if (what) { cards.open(null); hands.hover(null); if (!advanced.box.hidden) advanced.show(false); }
  document.body.classList.toggle("over", !!what);
  for (const [it, its] of [[null, table], [shelf, parts], [code, pages], [board, plate], [print, press]]) {
    its?.setAttribute("aria-pressed", String(it === what));
    if (it !== what) it?.show(false);
  }
  // Who is here stays at the top right; the code has a bar of its own there.
  if (what && what === code) code.head.insertBefore($("corner"), account.make); else document.body.insertBefore($("corner"), $("profile"));
  what?.show(true);
  stage.sleep(!!what);
  tidy(stage);
  seen.counted = null;   // no picture was late while none was asked for
}
$("dock").append(...[table, plate, pages, parts, press].filter(Boolean));
table.setAttribute("aria-pressed", "true");
// What is of the table and nowhere else.
const pane = button("view", t("App view"));
$("tools").append(pane, button("dot", t("Kode Dot"), () => look("dot")), button("all", t("Everything"), () => look("all")), el("hr"), button("back", t("Start again"), () => { world?.clearTrail(); link.ask({ power: "again" }); }), more);

/** The app's view floats at the left, by itself where it leaves the Kode Dot in sight. */
const view = new View(pane, () => innerWidth >= 1000);

// ---- A newer Kode Emu ----
//
// The app says it (app/src/update.rs), before this page is made or after. The
// button is not called "newer": an element's id is a name of the window's too,
// and window.newer was then always there.
window.onnewer = () => {
  const b = $("restart-update");
  b.textContent = t("Restart and update");
  b.title = t("Kode Emu {x} is ready. If you don't click, it installs when you close the app.", window.newer);
  b.onclick = () => { b.disabled = true; location.href = `kode-emu://update?open=${encodeURIComponent(now.opened?.path ?? "")}`; };
  b.hidden = false;
};
if (window.newer) window.onnewer();

// ---- How it goes ----

function status(text, act, kind = act ? "bad" : "") {
  const s = $("status");
  s.hidden = !text;
  s.className = kind;
  s.replaceChildren(text ?? "", ...(act ? [act] : []));
}
function turnOn() { return el("button", { onclick: () => link.ask({ power: "on" }) }, t("Turn on")); }   // a state can come before this line runs
/** Why the app crashed, and where in its code: a press goes there. */
function crashed() {
  const c = now.crash;
  if (!c) return t("The app crashed");
  const at = c.file && `${c.file.split("/").pop()}:${c.line}`;
  const there = c.shown && now.code ? el("button.at", { title: c.file, onclick: async () => { cover(now.code); await now.code.shown; now.code.mark(c.shown, c.line); } }, at) : at && el("span.at", { title: c.file }, at);
  return el("p", {}, el("b", {}, t("The app crashed")), `: ${said(c.why)}`, there ? " · " : "", there ?? "");
}
function show() {
  if (account) view.told();
  if (now.opening) status(t("Opening {x}…", now.opening));
  else if (now.state === "lost") status(t("Lost the emulator. Reconnecting…"));
  else if (account?.doing()) status(account.doing(), account.stops(), "asks");
  else if (now.state === "crashed") status(crashed(), turnOn());
  else if (now.state === "off" && now.known) status(t("The Kode Dot is off"), turnOn());
  // With no ELF of the app, its Kode Dot starts again by itself, as a real one.
  else if (now.crash) status(crashed(), el("button", { onclick: () => { now.crash = null; show(); link.ask({ power: "again" }); } }, t("Start the app again")));
  else if (!now.ready) status(t(now.putting ? "Installing the app…" : "Turning the Kode Dot on…"));
  else if (connect.doing()) status(connect.doing());
  else if (now.pace && now.pace < 0.85) status(t("Slower than a real one: {x}×", num(now.pace, 1)));
  else status(null);
}
function listen() {
  link.on("state", ({ state }) => { now.state = state; now.known = true; if (state !== "running") now.ready = now.putting = false; show(); });
  link.on("crash", (c) => { now.crash = c; show(); });
  link.on("console", (line) => {
    if (/into the mailbox/.test(line)) { now.putting = true; now.ready = false; }
    // kodeOS says each program as it starts: its own, then the app.
    else if (/, an app$/.test(line.trim())) { now.ready = true; now.putting = false; }
    else if (/did not (install|start again)/.test(line)) { now.ready = true; now.putting = false; }
    else return;
    show();
  });
}

// Its pace: the emulated clock against this one, over the last few seconds.
let read = [];
setInterval(async () => {
  try {
    const at = performance.now(), { run, sim_ms: ms, version, app_on, ais, cloud, saved, room, board: plated, print: printed } = await (await fetch("../api/stats")).json();
    // Another project's already, at the same address: this page is about to go (Opener.follow), and nothing of that one is for it.
    if (opened && run !== opened.run) return;
    connect.here(ais ?? []);
    now.saved = saved;
    view.hear(room);
    board.hear(plated ?? null);
    print.hear(printed ?? null);
    if (cloud) account?.follow();
    $("version").textContent = now.version = version;
    if (ms < (now.ms ?? 0)) read = [];   // it was reset
    now.ms = ms;
    // Joined late, or in kodeOS itself: no app to wait for. With one to put in,
    // the engine says when it is on; or kodeOS takes 6 s of its own time to do it.
    if (!now.putting && now.state === "running" && (app_on || ms > (now.opened?.app ? 9000 : 4000))) now.ready = true;
    read.push({ ms, at });
    if (read.length > 4) read.shift();
    now.pace = read.length > 1 ? (ms - read[0].ms) / (at - read[0].at) : null;
  } catch { read = []; }
  show();
}, 2000);
show();

/** An app's .bin into the Kode Dot that is on; why not, if it does not go in. */
async function put(file) {
  now.ready = false; now.putting = true; show();
  const r = await fetch("../api/install", { method: "POST", body: file, headers: { "Content-Type": "application/octet-stream" } });
  if (r.ok) return null;
  now.ready = true; now.putting = false; show();
  return (await r.json()).error;
}
const opener = new Opener(now, show, put);
opener.oncode = () => code && cover(code);
new Project(now, opener);
account = new Account(now, show, code, opener, () => settings(sound, connect.state(), () => { account.close(); connect.open(); }, placeName(account.is.compiles?.at, account.is.views), () => { account.close(); where.open(); }, { folder: mine.folder, open: () => { account.close(); mine.open(); } }, (title, why) => opener.notice(title, [why], t("Got it"))));
account.oncode = async () => { cover(code); await code.shown; };
new Kodes(now, account);
const where = new Where(sheet, account);
account.askWhere = () => where.ask();
view.account = account;
const projects = new Projects(sheet, account, opener, now);
account.onprojects = () => projects.open();
account.onplan = (month) => openPlan(sheet, month);
account.onopen = () => projects.know();

const seen = new Look(link, stage, world, now, () => $("status").hidden ? "" : $("status").textContent, shelf, code, board, objects, print);
// For the person's list: as it stands when it has settled, with all of it in view.
if (opened?.kind === "project" && !opened.carried && !new URLSearchParams(location.search).has("unseen")) {
  let on = 0;
  const wait = setInterval(async () => {
    // The app on for a while, not kodeOS as it starts.
    if ((on = now.ready ? on + 1 : 0) < 3) return;
    clearInterval(wait);
    if (stage.byHand || shelf.open || code?.open || board.open || print.open || document.hidden) return;
    const jpg = await seen.small();
    if (jpg) fetch("../api/picture", { method: "POST", body: jpg }).catch(() => {});
  }, 2500);
}
link.on("show", (to) => { (to.board && !plate.hidden ? board.see(to.board) : null, cover(to.library ? shelf : to.code ? code : to.board && !plate.hidden ? board : to.print && !press.hidden ? print : null)); if (typeof to.library === "string") shelf.bring(to.library); });
// In the app its menus change too, so it is the app that starts the page again (app/src/main.rs).
link.on("language", () => { if (window.inApp) location.href = "kode-emu://language"; else location.reload(); });

// The app's window goes nowhere else: a link out of it is opened by the app, in the person's browser.
if (window.inApp) addEventListener("click", (e) => {
  const to = e.target.closest?.("a[target=_blank]");
  if (to) { e.preventDefault(); location.href = `kode-emu://browse?url=${encodeURIComponent(to.href)}`; }
});

tidy(stage);

window.kode = { stage, dot, world, link, now, cards, look, shelf, code, board, objects, print };   // for the console, and the tests
