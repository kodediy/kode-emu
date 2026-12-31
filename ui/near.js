// What there is in what is put in front of the Kode Dot: the kinds of tag and of
// card, what can be written of each, and how kode-emu is told of them and tells
// of them. Where they are on the table is objects.js's; their shapes, things.js's.

const hex = (n) => `0x${n.toString(16).toUpperCase().padStart(4, "0")}`;
/** The classic NEC's eight bits, as sixteen: the same eight go turned over, for whoever hears them to check them. */
export const both = (byte) => hex(byte | (~byte & 0xFF) << 8);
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
export const TAGS = { ntag213: ["NTAG213", 7, 4], ntag215: ["NTAG215", 7, 4], ntag216: ["NTAG216", 7, 4], ultralight: ["Mifare Ultralight", 7, 4], classic1k: ["Mifare Classic 1K", 4, 7], classic4k: ["Mifare Classic 4K", 4, 7], type4a: ["Type 4A", 7, 4, 10], type4b: ["Type 4B", 4], felica: ["FeliCa", 8], iso15693: ["ISO 15693", 8], topaz: ["Topaz", 4] };
const whole = (n, most) => Number.isInteger(n) && n >= 0 && n <= most;
/** What a card has written, its first, and what kode-emu is told of it, or null if it cannot be. */
const WRITTEN = {
  em4100: ["0102030405", (v) => { const id = inHex(v, 5); return id && { em4100: id }; }],
  hid: ["118 1603", (v) => { const [site, card, more] = v.trim().split(/[\s,:-]+/).map(Number); return more === undefined && whole(site, 255) && whole(card, 0xFFFF) ? { hid: { site, card } } : null; }],
  fdx_b: ["724098100123456", (v) => { const n = v.replace(/[\s-]/g, ""); return /^\d{15}$/.test(n) ? { fdx_b: n } : null; }],
  blank: [null, () => ({ blank: true })],
};
/** The kinds a card can be; a pet's microchip is a thing of its own. */
export const CARDS = { em4100: ["EM4100"], hid: ["HID"], blank: ["Blank card"] };
/** What kode-emu is told of a card of @kind with @written in its line; null if it cannot be. */
export const card = (kind, written) => WRITTEN[kind][1](written ?? "");
/** @uid if a tag of @kind can have it, else one it can. */
export const uidFor = (kind, uid) => { const [, ...sizes] = TAGS[kind]; return inHex(uid, ...sizes) ? uid : "04A1B2C3D4E5F60718293A".slice(0, 2 * sizes[0]); };

/** What a phone does: read the tag that an app is, or exchange data with it, as any other device that can. */
export const PHONES = { reads: ["Reads a tag"], waits: ["Waits to be called"], calls: ["Calls the Kode Dot"] };

/** Which of the two antennas each thing is for. */
export const ANTENNA = { tag: "nfc", phone: "nfc", card: "rfid", chip: "rfid", reader: "rfid" };
/** As many tags as fit in front of the NFC's; of all the rest, one. */
export const MOST_TAGS = 8;

/** What is in a new thing of @kind, the @nth of them. */
export function fresh(kind, nth = 1) {
  if (kind === "tag") return { kind: "ntag213", uid: `04A1B2C3D4E5${(0xF5 + nth & 0xFF).toString(16).toUpperCase()}`, text: "Hello from Kode Emu" };
  if (kind === "card") return { kind: "em4100", written: { em4100: WRITTEN.em4100[0], hid: WRITTEN.hid[0], blank: null } };
  if (kind === "chip") return { kind: "fdx_b", written: { fdx_b: WRITTEN.fdx_b[0] } };
  if (kind === "phone") return { kind: "reads", text: "Hello from Kode Emu" };
  if (kind === "remote") return { addr: both(0), cmd: both(0x18), any: "" };
  return {};
}

/** What a thing says, for a person; "" if nothing. */
export const says = ({ kind, is }) => (kind === "phone" ? (is.kind === "reads" ? "" : `“${is.text}”`) : kind === "tag" ? (is.text ? `“${is.text}”` : is.uid) : is.written?.[is.kind] ?? "");

/**
 * What kode-emu is told is in front of antenna @what, with @things there, each
 * { kind, is }. What it has told of them goes back as it said it (is.told), and
 * so a tag keeps all that the app wrote on it, and not only its text.
 */
export function ask(what, things) {
  const its = things.filter((p) => ANTENNA[p.kind] === what), [one] = its;
  if (!one) return { [what]: null };
  if (one.kind === "phone") return { nfc: one.is.kind === "reads" ? { phone: true } : { peer: { text: one.is.text, starts: one.is.kind === "calls", ...(one.is.kbps ? { kbps: one.is.kbps } : {}) } } };
  if (one.kind === "reader") return { rfid: { reader_khz: 125 } };
  if (what === "rfid") return { rfid: one.is.told ?? card(one.is.kind, one.is.written[one.is.kind]) };
  const all = its.map(({ is: { kind, uid, text, told } }) => ({ kind, uid, text, ...(told ? { again: true } : {}) }));
  return { nfc: all.length > 1 ? all : all[0] };
}

/** The things there are in front of antenna @what, by what kode-emu says of it: { kind, is, wrote, read }. */
export function told(what, it) {
  if (what === "nfc") {
    return (it ? [it].flat() : []).map((n) => (n.phone ? { kind: "phone", is: { kind: "reads" }, read: n.read ? n.read.text || n.read.uid : null }
      : n.peer ? { kind: "phone", is: { kind: n.peer.starts ? "calls" : "waits", text: n.peer.text, kbps: n.peer.kbps }, read: n.read ? n.read.text || n.read.uid : null }
      : { kind: "tag", is: { kind: n.kind, uid: n.uid, text: n.text ?? "", told: true }, wrote: !!n.written }));
  }
  if (!it || it.em4100 === null) return [];
  if (it.reader_khz) return [{ kind: "reader", is: {}, read: it.read ?? null }];
  const kind = ["em4100", "hid", "fdx_b", "blank", "load_us"].find((k) => it[k]);
  const number = kind === "load_us" ? null : it.says ?? (kind === "blank" ? null : it[kind]);
  return [{ kind: kind === "fdx_b" ? "chip" : "card", is: { kind, written: { [kind]: number }, told: { [kind]: it[kind] } }, wrote: !!it.written }];
}

/** Is thing @p the one that @t, one of told()'s, tells of? */
export const same = (p, t) => p.kind === t.kind && (p.kind !== "tag" || p.is.uid === t.is.uid);
