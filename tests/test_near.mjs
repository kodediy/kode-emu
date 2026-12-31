// ui/near.js in node: what can be written of a card and of a remote, and what
// goes to kode-emu and comes from it. node --test tests/test_near.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { ask, both, card, fresh, inHex, same, says, sixteen, told, uidFor } from "../ui/near.js";

test("a card's number is so many bytes, however they are written", () => {
  assert.equal(inHex("04:a1 b2-c3", 4, 7), "04A1B2C3");
  assert.equal(inHex("0102030405", 5), "0102030405");
  for (const no of ["", "04A1B2", "04A1B2C3D4", "04A1B2CG", "04A1B2C"]) assert.equal(inHex(no, 4, 7), null, no);
});

test("a remote's address and command are sixteen bits", () => {
  assert.equal(sixteen("0xE718"), 0xE718);
  assert.equal(sixteen(" 24 "), 24);
  for (const no of ["", "0x10000", "-1", "1.5", "x"]) assert.equal(sixteen(no), null, no);
  assert.deepEqual([both(0), both(0x18)], ["0xFF00", "0xE718"]);
});

test("each kind of 125 kHz card has its own way to be written", () => {
  assert.deepEqual(card("em4100", "01:02:03:04:05"), { em4100: "0102030405" });
  assert.deepEqual(card("hid", "118 01603"), { hid: { site: 118, card: 1603 } });
  assert.deepEqual(card("fdx_b", "724 098100123456"), { fdx_b: "724098100123456" });
  assert.deepEqual(card("blank"), { blank: true });
  for (const [kind, no] of [["em4100", "01"], ["hid", "256 1"], ["hid", "118"], ["hid", "1 2 3"], ["fdx_b", "7240981"]]) assert.equal(card(kind, no), null, no);
});

test("a tag of another kind keeps its number if it can have it", () => {
  assert.equal(uidFor("classic1k", "04A1B2C3D4E5F6"), "04A1B2C3D4E5F6");
  assert.equal(uidFor("felica", "04A1B2C3D4E5F6"), "04A1B2C3D4E5F607");
  assert.equal(uidFor("topaz", "04A1B2C3D4E5F6"), "04A1B2C3");
});

const thing = (kind, nth) => ({ kind, is: fresh(kind, nth) });

test("each antenna is told what is in front of it, and nothing of the other's", () => {
  const tag = thing("tag", 1), all = [thing("card"), tag];
  assert.deepEqual(ask("nfc", all), { nfc: { kind: "ntag213", uid: "04A1B2C3D4E5F6", text: "Hello from Kode Emu" } });
  assert.deepEqual(ask("rfid", all), { rfid: { em4100: "0102030405" } });
  assert.deepEqual([ask("nfc", []), ask("rfid", [tag])], [{ nfc: null }, { rfid: null }]);
  assert.deepEqual(ask("nfc", [tag, thing("tag", 2)]).nfc.map((n) => n.uid), ["04A1B2C3D4E5F6", "04A1B2C3D4E5F7"]);
  assert.deepEqual([ask("nfc", [thing("phone")]), ask("rfid", [thing("reader")]), ask("rfid", [thing("chip")])], [{ nfc: { phone: true } }, { rfid: { reader_khz: 125 } }, { rfid: { fdx_b: "724098100123456" } }]);
});

test("what kode-emu says is near is a thing, and goes back as it was said", () => {
  for (const [what, it] of [["rfid", { hid: "1DEC0C8600" }], ["rfid", { blank: ["00088040", "00000000"] }], ["rfid", { load_us: [256, 512] }], ["rfid", { fdx_b: "724098100123456" }], ["rfid", { reader_khz: 125 }], ["nfc", { phone: true }], ["nfc", { peer: { text: "hi", starts: true, kbps: 424 } }]]) assert.deepEqual(ask(what, told(what, it)), { [what]: it });
  assert.deepEqual([told("rfid", { em4100: null }), told("nfc", null)], [[], []]);
  const [tag] = told("nfc", { kind: "ntag213", uid: "01020304", text: "a", written: true });
  assert.ok(tag.wrote && same({ kind: "tag", is: { uid: "01020304" } }, tag) && !same(thing("tag"), tag));
  assert.equal(ask("nfc", [tag]).nfc.again, true);
  const [hid] = told("rfid", { hid: "1DEC0C8600", says: "118 01603", written: false });
  assert.deepEqual([says(hid), hid.kind], ["118 01603", "card"]);
  assert.equal(says(told("rfid", { reader_khz: 125, read: "0102030405" })[0]), "");
});
