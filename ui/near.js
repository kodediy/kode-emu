// What a person holds near the Kode Dot: a tag or a card on its antennas, and
// a remote pointed at it. One at a time is open; a tag stays there until it is
// taken away, whether its card is open or not.

import { el } from "./make.js";
import { t } from "./words.js";

/** The keys of the small 21-key remote that comes in most kits, and the command of each. It says its address 0. */
const KEYS = [["⏮", 0x44, "Previous"], ["⏯", 0x43, "Play"], ["⏭", 0x40, "Next"], ["1", 0x0C], ["2", 0x18], ["3", 0x5E], ["4", 0x08], ["5", 0x1C], ["6", 0x5A], ["7", 0x42], ["8", 0x52], ["9", 0x4A], ["−", 0x07, "Quieter"], ["0", 0x16], ["+", 0x15, "Louder"]];
/** The classic NEC: eight bits, and the same eight turned over for whoever hears it to check them. */
const both = (byte) => byte | (~byte & 0xFF) << 8;
const hex = (n) => `0x${n.toString(16).toUpperCase().padStart(4, "0")}`;
/** @text without what people put between bytes, if it is @bytes of them in hex; else null. */
export function inHex(text, ...bytes) {
  const x = text.replace(/[\s:-]/g, "").toUpperCase();
  return /^[0-9A-F]*$/.test(x) && bytes.includes(x.length / 2) ? x : null;
}
/** 0 to 0xFFFF, in tens or in hex with its 0x; else null. */
export function sixteen(text) {
  const n = text.trim() === "" ? NaN : Number(text);
  return Number.isInteger(n) && n >= 0 && n <= 0xFFFF ? n : null;
}
/** The tags there are, and how many bytes the number of each can have. */
const TAGS = { ntag213: ["NTAG213", 7, 4], ntag215: ["NTAG215", 7, 4], ntag216: ["NTAG216", 7, 4], ultralight: ["Mifare Ultralight", 7, 4], classic1k: ["Mifare Classic 1K", 4, 7], classic4k: ["Mifare Classic 4K", 4, 7], type4a: ["Type 4A", 7, 4, 10], type4b: ["Type 4B", 4], felica: ["FeliCa", 8], iso15693: ["ISO 15693", 8], topaz: ["Topaz", 4], phone: ["A phone"], waits: ["A device that waits"], calls: ["A device that calls"] };
/** The cards of the 125 kHz antenna: what is first in each one's line, and what kode-emu is told of what is written there, or null. */
const CARDS = {
  em4100: ["EM4100", "0102030405", (v) => { const id = inHex(v, 5); return id && { em4100: id }; }],
  hid: ["HID", "118 1603", (v) => { const [site, card, more] = v.trim().split(/[\s,:-]+/).map(Number); return more === undefined && whole(site, 255) && whole(card, 0xFFFF) ? { hid: { site, card } } : null; }],
  fdx_b: ["Pet microchip", "724098100123456", (v) => { const n = v.replace(/[\s-]/g, ""); return /^\d{15}$/.test(n) ? { fdx_b: n } : null; }],
  blank: ["Blank card", null, () => ({ blank: true })],
  reader: ["A reader", null, () => ({ reader_khz: 125 })],
};
const whole = (n, most) => Number.isInteger(n) && n >= 0 && n <= most;
/** What kode-emu is told of a card of @kind with @written in its line; null if it cannot be. */
export const card = (kind, written) => CARDS[kind][2](written ?? "");
/** @uid if a tag of @kind can have it, else one it can. */
export const uidFor = (kind, uid) => { const [, ...sizes] = TAGS[kind]; return !sizes.length || inHex(uid, ...sizes) ? uid : "04A1B2C3D4E5F60718293A".slice(0, 2 * sizes[0]); };
const ICON = {
  nfc: '<path d="M4 6.5v11M8 8.5a7 7 0 0 1 0 7M12 6.5a11 11 0 0 1 0 11M16 4.5a15 15 0 0 1 0 15"/>',
  rfid: '<rect x="2.5" y="5" width="19" height="14" rx="3"/><path d="M6.5 15h5M15.5 9.5h2"/>',
  ir: '<rect x="8" y="8" width="8" height="13.5" rx="2.5"/><path d="M12 12h.01M12 16.5h.01M8.6 4.6a5 5 0 0 1 6.8 0M6.3 2a8.5 8.5 0 0 1 11.4 0"/>',
};

export class Near {
  constructor(link) {
    Object.assign(this, { link, open: null, nfc: null, rfid: null, note: "", any: "" });
    this.tag = { kind: "ntag213", uid: "04A1B2C3D4E5F6", text: "Hello from Kode Emu" };
    this.card = { kind: "em4100", written: Object.fromEntries(Object.entries(CARDS).map(([k, [, first]]) => [k, first])) };
    this.addr = hex(both(0)); this.cmd = hex(both(0x18));
    // As kode-emu has them: an AI may have held them, too.
    link.on("nfc", (n) => { this.nfc = n; if (n?.uid) this.tag = { kind: n.kind, uid: n.uid, text: n.text ?? "" }; this.draw(); });
    link.on("rfid", (r) => {
      this.rfid = r && r.em4100 !== null ? r : null;
      const kind = r?.reader_khz ? "reader" : Object.keys(CARDS).find((k) => r?.[k]);
      if (kind) { this.card.kind = kind; if (this.card.written[kind]) this.card.written[kind] = r.says ?? r[kind]; }
      this.draw();
    });
    link.on("ir", ({ sent, came }) => {
      if (sent) this.note = t("It sent {x}", sent.said);
      else if (came) this.note = came.wrong ? t("That is not a signal") : came.heard ? "" : t("Its receiver does not hear that");
      this.draw();
    });
  }

  /** For the Kode Dot's card. */
  box() {
    this.at = el("div.near");
    this.shown = null;
    this.draw();
    return this.at;
  }

  draw() {
    if (!this.at) return;
    const tile = (id, name, on) => {
      const b = el(`button${on ? ".on" : ""}`, { "aria-pressed": String(this.open === id), onclick: () => { this.open = this.open === id ? null : id; this.draw(); } });
      b.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICON[id]}</svg>`;
      b.append(name);
      return b;
    };
    const tiles = el("nav", {}, tile("nfc", t("NFC tag"), this.nfc), tile("rfid", t("125 kHz card"), this.rfid), tile("ir", t("Remote"), false));
    // What is being written in stays as it is.
    const is = JSON.stringify([this.open, this.nfc, this.rfid]);
    if (is !== this.shown) { this.shown = is; this.inside = el("div", {}, ...(this.open ? this[`of_${this.open}`]() : [])); }
    if (this.said) this.said.textContent = this.note;
    this.at.replaceChildren(tiles, this.inside);
  }

  /** A line to write in; @set gets what is written and says whether it can be. */
  line(name, value, set) {
    const i = el("input", { type: "text", value, spellcheck: false, autocomplete: "off", "aria-label": name });
    i.oninput = () => i.classList.toggle("bad", !set(i.value));
    i.onkeydown = (e) => { if (e.key === "Enter") i.closest(".near").querySelector(".go")?.click(); };
    return el("label", {}, el("span", {}, name), i);
  }

  /** The button that holds a thing to it, or takes it away. */
  hold(held, put, away) {
    return el(`button.soft.wide${held ? "" : ".go"}`, { onclick: held ? away : put }, t(held ? "Take it away" : "Hold it to the Kode Dot"));
  }

  /** Which one of @all it is, to choose; @set gets it. */
  pick(all, is, set) {
    const names = Object.entries(all).map(([value, [name]]) => el("option", { value, selected: value === is }, t(name)));
    return el("label", {}, el("span", {}, t("Kind")), el("select", { "aria-label": t("Kind"), onchange: (e) => { set(e.target.value); this.shown = null; this.draw(); } }, ...names));
  }

  /** A line of what came of it, once the app has read or written. */
  came(it) {
    if (!it.written && !it.read) return [];
    return [el("p.note", {}, it.written ? t("The app has written it") : t("It has read {x}", it.read.text || it.read.uid || it.read))];
  }

  of_nfc() {
    const { link, tag, nfc } = this;
    if (nfc) {
      const says = (n) => (n.phone ? t("A phone") : n.peer ? `${t(n.peer.starts ? "A device that calls" : "A device that waits")}: “${n.peer.text}”` : `${TAGS[n.kind]?.[0] ?? n.kind}: ${n.text ? `“${n.text}”` : n.uid}`);
      const all = [nfc].flat();
      return [...all.flatMap((n) => [el("p.note", {}, says(n)), ...this.came(n)]), this.hold(true, null, () => link.ask({ nfc: null }))];
    }
    const which = this.pick(TAGS, tag.kind, (kind) => { tag.uid = uidFor(tag.kind = kind, tag.uid); });
    if (tag.kind === "phone") return [which, this.hold(false, () => link.ask({ nfc: { phone: true } }))];
    const text = this.line(t("What it says"), tag.text, (v) => { tag.text = v; return true; });
    // Another device, to exchange data with: a console, a phone, another Kode Dot.
    if (tag.kind === "waits" || tag.kind === "calls") return [which, text, this.hold(false, () => link.ask({ nfc: { peer: { text: tag.text, starts: tag.kind === "calls" } } }))];
    const good = (v) => inHex(v, ...TAGS[tag.kind].slice(1));
    return [which, text,
      this.line(t("Number"), tag.uid, (v) => { tag.uid = v; return good(v); }),
      this.hold(false, () => { const uid = good(tag.uid); if (uid) link.ask({ nfc: { kind: tag.kind, uid, text: tag.text } }); })];
  }

  of_rfid() {
    const { link, rfid, card: { kind, written } } = this;
    if (rfid) {
      const is = rfid.load_us ? t("A recorded card") : t(CARDS[kind][0]), says = rfid.says ?? rfid[kind];
      return [el("p.note", {}, typeof says === "string" ? `${is}: ${says}` : is), ...this.came(rfid), this.hold(true, null, () => link.ask({ rfid: null }))];
    }
    const which = this.pick(CARDS, kind, (k) => { this.card.kind = k; });
    const put = this.hold(false, () => { const it = card(kind, written[kind]); if (it) link.ask({ rfid: it }); });
    if (written[kind] === null) return [which, put];
    return [which, this.line(t("Number"), written[kind], (v) => { written[kind] = v; return card(kind, v); }), put];
  }

  of_ir() {
    const send = () => { const addr = sixteen(this.addr), cmd = sixteen(this.cmd); if (addr !== null && cmd !== null) this.link.ask({ ir: { nec: { addr, cmd } } }); };
    const addr = this.line(t("Address"), this.addr, (v) => { this.addr = v; return sixteen(v) !== null; });
    const cmd = this.line(t("Command"), this.cmd, (v) => { this.cmd = v; return sixteen(v) !== null; });
    const show = (label, v) => { const i = label.querySelector("input"); i.value = v; i.classList.remove("bad"); };
    // A key says its own, which can be read and changed below.
    const key = ([face, code, name]) => el("button.soft", { "aria-label": name ? t(name) : face, onclick: () => { show(addr, this.addr = hex(both(0))); show(cmd, this.cmd = hex(both(code))); send(); } }, face);
    const any = this.line(t("Any signal"), this.any, (v) => { this.any = v; return true; });
    any.querySelector("input").placeholder = "raw 38000 9000 4500 560";
    any.title = t("What the Kode Dot learned from a remote, a Pronto code, or how long its light is on and off, in microseconds");
    const sendAny = () => { if (this.any.trim()) this.link.ask({ ir: { signal: this.any } }); };
    any.querySelector("input").onkeydown = (e) => { if (e.key === "Enter") sendAny(); };
    this.said = el("p.note");
    return [el("div.keys", {}, ...KEYS.map(key)), el("div.two", {}, addr, cmd, el("button.soft.go", { onclick: send }, t("Send"))), el("div.any", {}, any, el("button.soft", { onclick: sendAny }, t("Send"))), this.said];
  }
}
