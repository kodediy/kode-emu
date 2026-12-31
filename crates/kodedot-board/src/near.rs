//! What is held to the Kode Dot's two antennas, as a page, a test or an AI
//! says it in JSON, and what is said back once the app has read or written:
//! the same in kode-emu and in a browser's tab.
//!
//! - `{"nfc": {"kind": "ntag213", "uid": "04A1B2C3D4E5F6", "text": "hello"}}`,
//!   a list of them, `{"nfc": {"phone": true}}`,
//!   `{"nfc": {"peer": {"text": "hello", "starts": true, "kbps": 424}}}`, or null.
//! - `{"rfid": {"em4100": "0102030405"}}`, `{"hid": {"site": 118, "card": 1603}}`
//!   or its 44 bits in hex, `{"fdx_b": "724098100123456"}`, `{"blank": true}`
//!   or a list of its blocks in hex, `{"load_us": [256, 256]}`,
//!   `{"reader_khz": 125}`, or null.
//!
//! What pages are told is the same, with what came of it: `written`, `read`.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::dot::{Near, Out};
use crate::nfc::{Tag, KINDS};
use crate::page::{em4100_id, hex_bytes};
use crate::rfid::code::{self, Said};
use crate::rfid::{Front, T5577};

/// What is near, and how it is said to the pages.
#[derive(Clone, Debug, Default)]
pub struct Held {
    pub nfc: (Near, Value),
    pub rfid: (Front, Value),
    /// The tags that have been near, by their UID, with all that an app wrote on them.
    been: HashMap<String, Tag>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// Each of the tags in `j`, one or a list of them.
fn tags(j: &Value) -> impl Iterator<Item = &Value> {
    j.as_array().map_or(std::slice::from_ref(j), Vec::as_slice).iter()
}

fn tag_of(j: &Value) -> Result<(Tag, Value), String> {
    let kind = j.get("kind").map_or(Some("ntag213"), Value::as_str).unwrap_or("");
    if !KINDS.contains(&kind) {
        return Err(format!("a tag is one of {}", KINDS.join(", ")));
    }
    let uid = j.get("uid").and_then(Value::as_str).and_then(hex_bytes).ok_or("a tag's UID is in hex")?;
    let text = j.get("text").and_then(Value::as_str).filter(|t| !t.is_empty());
    let shown = json!({"kind": kind, "uid": hex(&uid), "text": text.unwrap_or("")});
    Ok((Tag::of(kind, uid, text)?, shown))
}

fn nfc(j: &Value) -> Result<(Near, Value), String> {
    Ok(match j {
        Value::Null => (Near::Nothing, Value::Null),
        Value::Array(all) if all.is_empty() => (Near::Nothing, Value::Null),
        Value::Array(all) if all.len() > 8 => return Err("no more than 8 tags fit".into()),
        Value::Array(all) => {
            let (tags, shown): (Vec<_>, Vec<_>) =
                all.iter().map(tag_of).collect::<Result<Vec<_>, _>>()?.into_iter().unzip();
            (Near::Tags(tags), Value::Array(shown))
        }
        _ if j["phone"] == json!(true) => (Near::Phone, json!({"phone": true})),
        _ if !j["peer"].is_null() => {
            let p = &j["peer"];
            let text = p.get("text").map_or(Some(""), Value::as_str).filter(|t| t.len() <= 200);
            let text = text.ok_or("what another device says is a text of up to 200 bytes")?;
            let starts = p.get("starts").map_or(Some(false), Value::as_bool);
            let starts = starts.ok_or("whether another device starts is true or false")?;
            let kbps = p.get("kbps").map_or(Some(106), Value::as_u64);
            let rate = kbps.and_then(|k| [106, 212, 424].iter().position(|r| *r == k));
            let rate = rate.ok_or("another device speaks at 106, 212 or 424 kbps")? as u8;
            let near = Near::Peer { text: text.to_string(), starts, rate };
            (near, json!({"peer": {"text": text, "starts": starts, "kbps": kbps}}))
        }
        _ => {
            let (tag, shown) = tag_of(j)?;
            (Near::Tags(vec![tag]), shown)
        }
    })
}

/// A card's 32-bit blocks, in hex.
fn blocks(card: &T5577) -> Vec<String> {
    card.pages[0].iter().map(|b| format!("{b:08X}")).collect()
}

fn rfid(j: &Value) -> Result<(Front, Value), String> {
    let none = (Front::Nothing, json!({"em4100": null}));
    let Some((what, v)) = j.as_object().and_then(|o| o.iter().next()) else {
        return if j.is_null() {
            Ok(none)
        } else {
            Err("a card says what it is, as {\"em4100\": \"0102030405\"}".into())
        };
    };
    Ok(match (what.as_str(), v) {
        (_, Value::Null) => none,
        ("em4100", _) => {
            let id = v.as_str().and_then(em4100_id).ok_or(format!("{v} is not an EM4100 ID (10 hex digits)"))?;
            (Front::em4100(id), json!({"em4100": hex(&id)}))
        }
        ("hid", _) => {
            let part = |k: &str, max: u64| v.get(k).and_then(Value::as_u64).filter(|n| *n <= max);
            let raw = match (v.as_str(), part("site", 255), part("card", 65_535)) {
                (Some(raw), ..) => u64::from_str_radix(raw, 16).ok().filter(|r| r >> 44 == 0),
                (_, Some(site), Some(card)) => Some(code::hid_26(site as u8, card as u16)),
                _ => None,
            };
            let raw = raw.ok_or("a HID card is {\"site\": 0-255, \"card\": 0-65535}, or its 44 bits in hex")?;
            (Front::hid(raw), json!({"hid": format!("{raw:010X}"), "says": said(&Said::Hid(raw))}))
        }
        ("fdx_b", _) => {
            let n = v.as_str().filter(|n| n.len() == 15 && n.bytes().all(|b| b.is_ascii_digit()));
            let n = n.ok_or("an animal's chip is its 15 digits")?;
            let (country, animal) = (n[..3].parse().unwrap_or(0), n[3..].parse().unwrap_or(0));
            (Front::fdx_b(country, animal), json!({"fdx_b": n}))
        }
        ("blank", _) => {
            let given: Option<Vec<u32>> = match v {
                Value::Array(all) if all.len() <= 8 => {
                    all.iter().map(|b| u32::from_str_radix(b.as_str()?, 16).ok()).collect()
                }
                Value::Bool(true) => Some(vec![]),
                _ => None,
            };
            let given = given.ok_or("a blank card is true, or up to 8 blocks of 32 bits in hex")?;
            let card = T5577::new(&given);
            let shown = blank(&card);
            (Front::Blank(Box::new(card)), shown)
        }
        ("load_us", _) => {
            let all: Option<Vec<u32>> =
                v.as_array().map(|a| a.iter().map(|n| u32::try_from(n.as_u64()?).ok()).collect()).unwrap_or_default();
            let all = all.filter(|a| !a.is_empty() && a.len() <= 100_000 && a.iter().all(|n| *n > 0));
            let all = all.ok_or("a load is how many us it is on, off, on...: up to 100000 of them")?;
            let shown = json!({"load_us": all});
            (Front::Load(all), shown)
        }
        ("reader_khz", _) => {
            let khz = v.as_f64().filter(|k| (50.0..=200.0).contains(k)).ok_or("a reader is at 50 to 200 kHz")?;
            (Front::Reader(khz), json!({"reader_khz": khz}))
        }
        _ => return Err(format!("{what:?} is not a kind of card: em4100, hid, fdx_b, blank, load_us, reader_khz")),
    })
}

fn blank(card: &T5577) -> Value {
    json!({"blank": blocks(card), "says": card.said().map(|s| said(&s))})
}

/// What a card says, for a person: a number.
pub fn said(s: &Said) -> String {
    match s {
        Said::Em4100(id) => hex(id),
        Said::Hid(raw) => {
            let (site, card) = ((raw >> 17) as u8, (raw >> 1) as u16);
            if code::hid_26(site, card) == *raw {
                format!("{site} {card:05}")
            } else {
                format!("{raw:010X}")
            }
        }
        Said::FdxB { country, animal } => format!("{country:03}{animal:012}"),
    }
}

impl Held {
    /// Something else to hold, by a page's `nfc` or `rfid`; what is wrong with it.
    /// A tag that says `"again": true` is the one there was with that UID, as the app left it.
    pub fn hold(&mut self, what: &str, j: &Value) -> Result<(), String> {
        match what {
            "nfc" => {
                let mut held = nfc(j)?;
                if let Near::Tags(were) = &self.nfc.0 {
                    let uids = tags(&self.nfc.1).filter_map(|t| t["uid"].as_str().map(str::to_string));
                    self.been.extend(uids.zip(were.iter().cloned()));
                }
                if let Near::Tags(new) = &mut held.0 {
                    for (tag, asked) in new.iter_mut().zip(tags(j)).filter(|(_, asked)| asked["again"] == json!(true)) {
                        let uid = asked["uid"].as_str().and_then(hex_bytes).map(|u| hex(&u)).unwrap_or_default();
                        if let Some(was) = self.been.get(&uid) {
                            *tag = was.clone();
                        }
                    }
                }
                self.nfc = held;
            }
            _ => self.rfid = rfid(j)?,
        }
        Ok(())
    }

    /// What pages are told of one of the two.
    pub fn said(&self, what: &str) -> Value {
        let it = if what == "nfc" { &self.nfc.1 } else { &self.rfid.1 };
        if what == "rfid" && it.is_null() {
            return json!({"rfid": {"em4100": null}});
        }
        json!({ what: it })
    }

    /// What a check can ask of each: the number of what is there and what it
    /// says, or what the phone or the reader there has read.
    pub fn figures(&self, what: &str) -> Value {
        let it = if what == "nfc" { &self.nfc.1 } else { &self.rfid.1 };
        let it = it.get("read").filter(|r| !r.is_null()).unwrap_or(it.get(0).unwrap_or(it));
        if what == "nfc" {
            return json!({"uid": it["uid"], "says": it["text"]});
        }
        let says = it.as_str().or_else(|| ["says", "em4100", "hid", "fdx_b"].iter().find_map(|k| it[*k].as_str()));
        json!({"says": says})
    }

    /// The app read or wrote with an antenna: which one, and a line of it.
    pub fn heard(&mut self, o: &Out) -> Option<(&'static str, String)> {
        Some(match o {
            Out::NfcWritten { at, tag } => {
                let says = tag.says().unwrap_or_default();
                if let Near::Tags(tags) = &mut self.nfc.0 {
                    *tags.get_mut(*at)? = tag.clone();
                }
                let one = self.nfc.1.is_object();
                let shown = if one { &mut self.nfc.1 } else { self.nfc.1.get_mut(*at)? };
                shown["text"] = json!(says);
                shown["written"] = json!(true);
                ("nfc", format!("NFC: the tag was written, and says {says:?}"))
            }
            Out::NfcRead(r) => {
                let says = r.says.clone().unwrap_or_default();
                self.nfc.1["read"] = json!({"uid": hex(&r.uid), "sak": r.sak, "text": says});
                let id = hex(&r.uid);
                let line = match self.nfc.0 {
                    Near::Peer { .. } => format!("NFC: the Kode Dot, {id}, told the other device {says:?}"),
                    _ => format!("NFC: the phone read a tag, {id}, that says {says:?}"),
                };
                ("nfc", line)
            }
            Out::RfidWritten(card) => {
                self.rfid = (Front::Blank(card.clone()), blank(card));
                self.rfid.1["written"] = json!(true);
                let says = self.rfid.1["says"].as_str().unwrap_or("nothing known").to_string();
                ("rfid", format!("RFID: the card was written, and says {says}"))
            }
            Out::RfidRead(s) => {
                self.rfid.1["read"] = json!(said(s));
                ("rfid", format!("RFID: the reader read a card, {}", said(s)))
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_held_is_said_back_as_it_was_understood() {
        let mut h = Held::default();
        assert_eq!(h.said("rfid"), json!({"rfid": {"em4100": null}}));
        h.hold("nfc", &json!({"uid": "04 a1:b2-c3 d4e5f6", "text": "hi"})).unwrap();
        assert_eq!(h.said("nfc"), json!({"nfc": {"kind": "ntag213", "uid": "04A1B2C3D4E5F6", "text": "hi"}}));
        assert_eq!(h.figures("nfc"), json!({"uid": "04A1B2C3D4E5F6", "says": "hi"}));
        h.hold("rfid", &json!({"em4100": "01:02:03:04:05"})).unwrap();
        assert_eq!(h.figures("rfid"), json!({"says": "0102030405"}));
        h.hold("rfid", &json!({"hid": {"site": 118, "card": 1603}})).unwrap();
        assert_eq!(h.said("rfid"), json!({"rfid": {"hid": "2006EC0C86", "says": "118 01603"}}));
        for (what, no) in [
            ("nfc", json!({"uid": "0102"})),
            ("nfc", json!({"uid": "01020304", "kind": "bus ticket"})),
            ("nfc", json!({"peer": {"kbps": 848}})),
            ("rfid", json!({"em4100": "0102"})),
            ("rfid", json!({"fdx_b": "12"})),
            ("rfid", json!({"load_us": [0]})),
            ("rfid", json!("0102030405")),
        ] {
            assert!(h.hold(what, &no).is_err(), "{no}");
        }
        assert_eq!(h.said("rfid"), json!({"rfid": {"hid": "2006EC0C86", "says": "118 01603"}}), "what was there stays");
        h.hold("rfid", &json!({"em4100": null})).unwrap();
        assert_eq!(h.said("rfid"), json!({"rfid": {"em4100": null}}));
    }

    #[test]
    fn what_the_app_reads_and_writes_is_told_and_kept() {
        let mut h = Held::default();
        h.hold("rfid", &json!({"reader_khz": 125})).unwrap();
        let read = Out::RfidRead(Said::FdxB { country: 724, animal: 98_100_123_456 });
        assert_eq!(h.heard(&read).unwrap().0, "rfid");
        assert_eq!(h.figures("rfid"), json!({"says": "724098100123456"}));
        h.hold("nfc", &json!([{"uid": "01020304"}, {"uid": "05060708", "text": "a"}])).unwrap();
        let tag = Tag::of("ntag213", vec![5, 6, 7, 8], Some("b")).unwrap();
        h.heard(&Out::NfcWritten { at: 1, tag }).unwrap();
        assert_eq!(h.said("nfc")["nfc"][1]["text"], "b");
        h.hold("nfc", &json!({"peer": {"text": "hi", "starts": true, "kbps": 424}})).unwrap();
        let said = Out::NfcRead(crate::nfc::Reading { uid: vec![1; 10], sak: None, says: Some("hello".into()) });
        assert!(h.heard(&said).unwrap().1.contains("told the other device \"hello\""));
        assert_eq!(h.figures("nfc")["says"], "hello");
    }

    #[test]
    fn a_tag_that_comes_back_has_all_that_was_written_on_it() {
        let mut h = Held::default();
        h.hold("nfc", &json!({"uid": "01020304", "text": "a"})).unwrap();
        let tag = Tag::of("ntag213", vec![1, 2, 3, 4], Some("b")).unwrap();
        h.heard(&Out::NfcWritten { at: 0, tag }).unwrap();
        // It is asked for with no text: what says "b" is the tag itself.
        let there = |h: &Held| matches!(&h.nfc.0, Near::Tags(t) if t.iter().any(|t| t.says().as_deref() == Some("b")));
        h.hold("nfc", &json!([{"uid": "05060708"}, {"uid": "01020304", "again": true}])).unwrap();
        assert!(there(&h));
        h.hold("nfc", &Value::Null).unwrap();
        h.hold("nfc", &json!({"uid": "01020304", "again": true})).unwrap();
        assert!(there(&h));
        // Not told that it is the same, it is another one with that UID.
        h.hold("nfc", &json!({"uid": "01020304"})).unwrap();
        assert!(!there(&h));
    }
}
