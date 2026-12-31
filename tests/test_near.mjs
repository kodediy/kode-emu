// ui/near.js in node: what can be written of a card and of a remote. node --test tests/test_near.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

// The window's words come from kode-emu, which is not here.
register(`data:text/javascript,${encodeURIComponent(`export async function resolve(s, c, next) {
  return s.endsWith("api/language.js") ? { url: "data:text/javascript,export const language='en', languages={}, words={}", shortCircuit: true } : next(s, c);
}`)}`);
globalThis.document = { documentElement: {} };
const { inHex, sixteen, card, uidFor } = await import("../ui/near.js");

test("a card's number is so many bytes, however they are written", () => {
  assert.equal(inHex("04:a1 b2-c3", 4, 7), "04A1B2C3");
  assert.equal(inHex("0102030405", 5), "0102030405");
  for (const no of ["", "04A1B2", "04A1B2C3D4", "04A1B2CG", "04A1B2C"]) assert.equal(inHex(no, 4, 7), null, no);
});

test("a remote's address and command are sixteen bits", () => {
  assert.equal(sixteen("0xE718"), 0xE718);
  assert.equal(sixteen(" 24 "), 24);
  for (const no of ["", "0x10000", "-1", "1.5", "x"]) assert.equal(sixteen(no), null, no);
});

test("each kind of 125 kHz card has its own way to be written", () => {
  assert.deepEqual(card("em4100", "01:02:03:04:05"), { em4100: "0102030405" });
  assert.deepEqual(card("hid", "118 01603"), { hid: { site: 118, card: 1603 } });
  assert.deepEqual(card("fdx_b", "724 098100123456"), { fdx_b: "724098100123456" });
  assert.deepEqual([card("blank"), card("reader")], [{ blank: true }, { reader_khz: 125 }]);
  for (const [kind, no] of [["em4100", "01"], ["hid", "256 1"], ["hid", "118"], ["hid", "1 2 3"], ["fdx_b", "7240981"]]) assert.equal(card(kind, no), null, no);
});

test("a tag of another kind keeps its number if it can have it", () => {
  assert.equal(uidFor("classic1k", "04A1B2C3D4E5F6"), "04A1B2C3D4E5F6");
  assert.equal(uidFor("felica", "04A1B2C3D4E5F6"), "04A1B2C3D4E5F607");
  assert.equal(uidFor("topaz", "04A1B2C3D4E5F6"), "04A1B2C3");
});
