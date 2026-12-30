// The window: one table, with the Kode Dot and what it moves on it.

import { Look } from "./look.js";   // first: it hears what goes wrong in the rest
import * as THREE from "three";
import { Account } from "./account.js";
import { Advanced } from "./advanced.js";
import { Cards } from "./cards.js";
import { Code } from "./code.js";
import { Connect } from "./connect.js";
import { Dot } from "./dot.js";
import { Ears } from "./ears.js";
import { Hands } from "./hands.js";
import { Kodes } from "./kodes.js";
import { Library } from "./library.js";
import { Link } from "./link.js";
import { el } from "./make.js";
import { Near } from "./near.js";
import { Opener } from "./open.js";
import { Sound } from "./sound.js";
import { Stage } from "./stage.js";
import { num, said, t } from "./words.js";
import { Tries } from "./tries.js";
import { Wires } from "./wires.js";
import { World } from "./world.js";

const $ = (id) => document.getElementById(id);
/** J3's positions, as kode-sdk's GPIOs. */
const J3 = [8, 9, 10, 11, 12, 13, 14, 21, 19, 20, 17, 18, 15, 16];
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
const sound = new Sound(link);

// ---- What is on the table ----
//
// All that listens is made first, and then the line is opened: the screen, the
// console so far and what is plugged in come at once, as the page joins.

const [about, library, opened] = await Promise.all([fetch("../api/scene").then((r) => (r.ok ? r.json() : null)).catch(() => null), fetch("../api/library").then((r) => r.json()).catch(() => ({ parts: [] })), Opener.opened()]);
now.opened = opened;
const world = about && new World(stage, about, library.parts);
const [x, y] = about?.scene.dot ?? [0, 0];
const dot = new Dot(stage, link, x * 1000, -y * 1000);
if (world) link.on("poses", (p) => world.hear(p));
const advanced = new Advanced(stage, link, world, now);
new Tries(link);
Object.assign(now, { near: new Near(link), ears: new Ears(link) });
/** The Kode account, and compiling in it: made with the code, at the end. */
let account = null;
const connect = new Connect(link, now, () => show());
listen();
Opener.follow(link, now);
link.connect();
await wired;
const rides = world?.site("dot");   // on what the scene moves, not on the table
await Promise.all([dot.load(world?.site("robotics") || now.opened?.parts?.some((p) => p.model === "kode:robotics") ? "robotics" : now.j3.length > 0 && "maker"), world?.load()]);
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
boxes.all = () => { const b = new THREE.Box3().setFromObject(dot.group); return world ? b.union(boxes.scene()) : b; };
const from = { dot: new THREE.Vector3(0, 1, 0.42), scene: new THREE.Vector3(-0.12, 0.3, 1), all: new THREE.Vector3(0.06, 0.62, 1) };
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
look("all", true);
await stage.warm();
stage.host.classList.add("laid");

if (opened?.title) {
  $("about").hidden = false;
  $("about").classList.toggle("over", !world);   // closer, the mat is under it
  $("about").querySelector("h1").textContent = opened.title;
  $("about").querySelector("p").textContent = opened.summary ?? "";
}

// ---- What is over it ----

const cards = new Cards(stage, link, dot, world, now);
const hands = new Hands(stage, link, dot, world, { open: (id) => cards.open(id), title: (id) => cards.title(id) });

const ICON = {
  all: '<path d="M4 9V5a1 1 0 0 1 1-1h4M20 9V5a1 1 0 0 0-1-1h-4M4 15v4a1 1 0 0 0 1 1h4M20 15v4a1 1 0 0 1-1 1h-4"/>',
  dot: '<rect x="6" y="2.5" width="12" height="19" rx="3"/><rect x="8.7" y="5.3" width="6.6" height="7.6" rx="1.6"/><path d="M9.7 17h.01M14.3 17h.01"/>',
  ai: '<path d="M10 3.5 12 9l5.5 2-5.5 2-2 5.5L8 13l-5.5-2L8 9z"/><path d="M18.5 3v4M16.5 5h4M18.5 16v4M16.5 18h4"/>',
  scene: '<path d="M4 21h8M8 21v-5M8 16l4-8 6 3"/><circle cx="8" cy="16" r="1.6"/><circle cx="12" cy="8" r="1.6"/><path d="M18 9v4"/>',
  library: '<rect x="3.5" y="3.5" width="7" height="7" rx="1.8"/><circle cx="17" cy="7" r="3.5"/><path d="M7 13.5 10.8 20H3.2z"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.8"/>',
  code: '<path d="M8 6.5 2.8 12 8 17.5M16 6.5l5.2 5.5-5.2 5.5M13.6 4.5l-3.2 15"/>',
  table: '<path d="M6.5 5h11L21 16H3zM5 16v3.5M19 16v3.5"/>',
  back: '<path d="M4 5v5h5"/><path d="M4.6 10A8 8 0 1 1 4 13.5"/>',
  sound: '<path d="M4 9.5v5h3.5L12 19V5L7.5 9.5z"/><path d="M16 9a4.5 4.5 0 0 1 0 6M18.7 6.5a8 8 0 0 1 0 11"/>',
  open: '<path d="M3 18V6.5A1.5 1.5 0 0 1 4.5 5h4l2 2.5h7A1.5 1.5 0 0 1 19 9v1.5"/><path d="M3 18.5 5.6 11h15.9L19 18.5z"/>',
  parts: '<path d="M8 3v5M16 3v5M5.5 8h13v3.5a6.5 6.5 0 0 1-13 0zM12 18v3.5"/>',
  advanced: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
};
const button = (icon, name, act, kind = "") => {
  const b = el(`button${kind}`, { onclick: act, title: name });
  b.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICON[icon]}</svg>`;
  b.append(el("span", {}, name));
  return b;
};
const speaker = button("sound", t("Sound"), () => { sound.on = !sound.on; heard(); }, ".quiet.of-table");
const heard = () => { speaker.setAttribute("aria-pressed", String(!sound.on)); speaker.style.opacity = sound.on ? 1 : 0.55; };
heard();
const more = button("advanced", t("Advanced"), () => advanced.show(advanced.box.hidden), ".quiet.of-table");
advanced.onshow = (on) => { more.setAttribute("aria-pressed", String(on)); document.body.classList.toggle("wide", on); };
const brain = button("ai", t("Connect an AI"), () => connect.open(), ".ai");
/** Who is here now, on its button; perhaps since before there was one. */
connect.onhere = (name) => { brain.querySelector("span").textContent = name ?? t("Connect an AI"); brain.classList.toggle("here", !!name); };
connect.onhere(connect.who());
/** Kode's parts, on their own table; the project's goes on underneath, and is drawn when it is back. */
const shelf = new Library(library.parts, stage, () => cover(null));
const parts = button("library", t("Library"), () => cover(shelf.open ? null : shelf), ".quiet");
/** The project's code; an app opened by itself has none. */
const code = opened?.kind === "project" ? new Code(() => fetch("../api/files").then((r) => (r.ok ? r.json() : Promise.reject(new Error(r.status)))), (path) => fetch(`../api/files/one?path=${encodeURIComponent(path)}`), () => cover(null)) : null;
const pages = code && button("code", t("Code"), () => cover(code.open ? null : code), ".quiet");
/** @what goes over the project's table, which is not drawn meanwhile: the library, the code or nothing. */
function cover(what) {
  if (what) { cards.open(null); hands.hover(null); if (!advanced.box.hidden) advanced.show(false); }
  document.body.classList.toggle("over", !!what);
  for (const [it, its] of [[shelf, parts], [code, pages]]) {
    if (!it) continue;
    its.setAttribute("aria-pressed", String(it === what));
    if (it !== what) it.show(false);
  }
  what?.show(true);
  stage.sleep(!!what);
  seen.counted = null;   // no picture was late while none was asked for
}
$("dock").append(...[
  button("open", t("Open…"), () => opener.pick(), ".quiet"),
  brain, parts, pages,
  button("table", t("Table"), () => cover(null), ".back"),
  el("hr.of-table"),
  button("all", t("Everything"), () => look("all"), ".view.of-table"),
  button("dot", t("Kode Dot"), () => look("dot"), ".view.of-table"),
  world && button("scene", t("Scene"), () => look("scene"), ".view.of-table"),
  // With no scene to touch, what is plugged in is reached here.
  !world && now.j3.length > 0 && button("parts", t("Parts"), () => cards.open("maker"), ".view.of-table"),
  el("hr.of-table"),
  button("back", t("Start again"), () => { world?.clearTrail(); link.ask({ power: "again" }); }, ".of-table"),
  speaker, more].filter(Boolean));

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
function show() {
  if (now.opening) status(t("Opening {x}…", now.opening));
  else if (now.state === "lost") status(t("Lost the emulator. Reconnecting…"));
  else if (account?.doing()) status(account.doing(), account.stops(), "asks");
  else if (now.state === "crashed") status(t("The app crashed"), turnOn());
  else if (now.state === "off" && now.known) status(t("The Kode Dot is off"), turnOn());
  else if (!now.ready) status(t(now.putting ? "Installing the app…" : "Turning the Kode Dot on…"));
  else if (connect.doing()) status(connect.doing());
  else if (now.pace && now.pace < 0.85) status(t("Slower than a real one: {x}×", num(now.pace, 1)));
  else status(null);
}
function listen() {
  link.on("state", ({ state }) => { now.state = state; now.known = true; if (state !== "running") now.ready = now.putting = false; show(); });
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
    const at = performance.now(), { sim_ms: ms, version, app_on, ais, cloud } = await (await fetch("../api/stats")).json();
    connect.here(ais ?? []);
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
account = new Account(now, show, code, opener);
account.oncode = async () => { cover(code); await code.shown; };
new Kodes(now, account);
advanced.wrong = (title, why) => opener.notice(title, [why], t("Got it"));

const seen = new Look(link, stage, world, now, () => $("status").hidden ? "" : $("status").textContent, shelf, code);
link.on("show", (to) => { cover(to.library ? shelf : to.code ? code : null); if (typeof to.library === "string") shelf.bring(to.library); });
// In the app its menus change too, so it is the app that starts the page again (app/src/main.rs).
link.on("language", () => { if (window.inApp) location.href = "kode-emu://language"; else location.reload(); });

window.kode = { stage, dot, world, link, now, cards, look, shelf, code };   // for the console, and the tests
