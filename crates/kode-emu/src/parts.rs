//! What is plugged into the Kode Dot's expansion header J3: Espressif's own
//! virtual parts, the `.wasm` modules esp-emu runs inside itself.
//!
//! J3 is fourteen positions, each a P4 GPIO through 68 R (kode-sdk's
//! `kbsp_pins.h`), every one matrix-routed: an app puts its I2C, SPI, UART,
//! PWM or plain I/O on whichever positions it likes, so a part goes on the
//! positions a person picks, and the app is told the same ones. Six of them
//! (EXP8 to EXP12 and EXP14) reach ADC1: an analog part goes only there.
//!
//! esp-emu places its parts when it starts, from a board file
//! (`--cosim-board`), and takes them in and out while it runs (`part NAME
//! add` and `remove` on its control port, 1.4.0), as one would plug a sensor
//! into a board that is on. Only kode-emu's own parts (a LED it reads off
//! its pins) still need a restart: the board's chips subscribe to their pins
//! when they attach. The parts are the ones Espressif publishes with esp-emu, in its
//! examples kit, fetched once for the esp-emu kode-emu runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::emu::ESP_EMU_VERSION;

/// J3's positions 1 to 14, as P4 GPIOs (kode-sdk `KBSP_PIN_EXP_1..14`).
pub const J3: [u8; 14] = [8, 9, 10, 11, 12, 13, 14, 21, 19, 20, 17, 18, 15, 16];

/// The GPIO behind position @pos (1 to 14).
pub fn gpio(pos: u8) -> Option<u8> {
    J3.get(usize::from(pos).checked_sub(1)?).copied()
}

/// Whether position @pos reaches the ADC (kode-sdk `KBSP_EXP[].adc_chan`).
pub fn analog(pos: u8) -> bool {
    matches!(pos, 8..=12 | 14)
}

/// What a part's pin is to the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    /// A digital line: GPIO, PWM, a bus's.
    Digital,
    /// An I2C bus's line: two I2C parts may share SCL and SDA.
    I2c,
    /// A voltage on an ADC pad.
    Analog,
}

/// A control the page shows for a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// Held down: the first interaction, let go: the second.
    Hold(&'static str, &'static str, &'static str),
    /// One interaction a click.
    Tap(&'static str, &'static str),
    /// `set:QUANTITY=VALUE` from a slider: quantity, label, min, max, step, start.
    Set(&'static str, &'static str, f32, f32, f32, f32),
    /// The part draws a picture: `part NAME render`.
    Screen,
    /// A camera part: the page's webcam shown to it, its pictures as frames.
    Webcam,
}

/// One kind of part: Espressif's, or kode-emu's own where Espressif has none.
#[derive(Debug, PartialEq)]
pub struct Kind {
    /// What the page calls it.
    pub id: &'static str,
    /// Its module in Espressif's kit; None, a part kode-emu is itself (an
    /// output it reads off its pin, [`outputs`]).
    pub module: Option<&'static str>,
    pub label: &'static str,
    /// Its pins, by the names its module gives them.
    pub pins: &'static [(&'static str, Wire)],
    pub controls: &'static [Control],
}

use Control::{Hold, Screen, Set, Tap, Webcam};
use Wire::{Analog, Digital, I2c};

/// The parts that make sense on J3: no audio (the Kode Dot's own codec
/// holds the I2S), no watchdog (J3 has no EN). More can be given beside
/// them ([`extra_dir`]).
pub const KINDS: &[Kind] = &[
    Kind {
        id: "pushbutton",
        module: Some("pushbutton.wasm"),
        label: "Push button",
        pins: &[("A", Digital)],
        controls: &[Hold("Press", "press", "release")],
    },
    Kind {
        id: "potentiometer",
        module: Some("potentiometer.wasm"),
        label: "Potentiometer",
        pins: &[("W", Analog)],
        controls: &[Set("position", "Position %", 0.0, 100.0, 1.0, 50.0)],
    },
    Kind {
        id: "ntc_thermistor",
        module: Some("ntc_thermistor.wasm"),
        label: "NTC thermistor",
        pins: &[("OUT", Analog)],
        controls: &[Set("temperature", "Temperature °C", -20.0, 80.0, 0.5, 25.0)],
    },
    Kind {
        id: "sht31",
        module: Some("sht31.wasm"),
        label: "SHT31 temperature and humidity (I2C)",
        pins: &[("SCL", I2c), ("SDA", I2c)],
        controls: &[
            Set("temperature", "Temperature °C", -10.0, 60.0, 0.5, 25.0),
            Set("humidity", "Humidity %", 0.0, 100.0, 1.0, 50.0),
        ],
    },
    Kind {
        id: "ssd1306",
        module: Some("ssd1306.wasm"),
        label: "SSD1306 OLED 128×64 (I2C)",
        pins: &[("SCL", I2c), ("SDA", I2c)],
        controls: &[Screen],
    },
    Kind {
        id: "tmp123",
        module: Some("tmp123.wasm"),
        label: "TMP123 thermometer (SPI)",
        pins: &[("CS", Digital), ("SCK", Digital), ("SO", Digital)],
        controls: &[Set("temperature", "Temperature °C", -20.0, 80.0, 0.5, 25.0)],
    },
    Kind {
        id: "mhz19b",
        module: Some("mhz19b.wasm"),
        label: "MH-Z19B CO₂ (UART)",
        pins: &[("TX", Digital), ("RX", Digital)],
        controls: &[Tap("More CO₂", "more"), Tap("Less CO₂", "less")],
    },
    Kind {
        id: "ky040",
        module: Some("ky040.wasm"),
        label: "KY-040 rotary encoder",
        pins: &[("CLK", Digital), ("DT", Digital), ("SW", Digital)],
        controls: &[Tap("⟲", "ccw"), Tap("⟳", "cw"), Hold("Press", "press", "release")],
    },
    Kind { id: "sg90", module: Some("sg90.wasm"), label: "SG90 servo", pins: &[("SIG", Digital)], controls: &[] },
    Kind {
        id: "dht22",
        module: Some("dht22.wasm"),
        label: "DHT22 temperature and humidity",
        pins: &[("DATA", Digital)],
        controls: &[
            Set("temperature", "Temperature °C", -20.0, 60.0, 0.5, 25.0),
            Set("humidity", "Humidity %", 0.0, 100.0, 1.0, 50.0),
        ],
    },
    Kind {
        id: "ws2812",
        module: Some("ws2812.wasm"),
        label: "WS2812 LED strip",
        pins: &[("DIN", Digital)],
        controls: &[],
    },
    // Espressif has no LED: kode-emu reads its pin, a level or a PWM's duty.
    Kind { id: "led", module: None, label: "LED", pins: &[("A", Digital)], controls: &[] },
];

/// A folder of parts beyond these: `kinds.json` (the kinds, as the
/// catalogue spells them, each with its module) and the modules, in it or
/// one folder down. None unless `KODE_EMU_EXTRA_PARTS` names one.
pub fn extra_dir() -> Option<PathBuf> {
    std::env::var_os("KODE_EMU_EXTRA_PARTS").filter(|p| !p.is_empty()).map(PathBuf::from)
}

/// The kinds of [`extra_dir`]'s `kinds.json`, read once.
fn extra() -> &'static [Kind] {
    static EXTRA: std::sync::OnceLock<Vec<Kind>> = std::sync::OnceLock::new();
    EXTRA.get_or_init(|| {
        let Some(dir) = extra_dir() else { return vec![] };
        let path = dir.join("kinds.json");
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| kinds_of(&t)) {
            Ok(k) => k,
            Err(e) => {
                eprintln!("kode-emu: {}: {e}", path.display());
                vec![]
            }
        }
    })
}

/// Kinds as the catalogue spells them (`{"kinds": [...]}`), for good: a
/// kind lives as long as kode-emu does.
fn kinds_of(text: &str) -> Result<Vec<Kind>, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let leak = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
    let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(leak);
    let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let mut out = vec![];
    for k in j["kinds"].as_array().ok_or("no \"kinds\" list")? {
        let id = str_of(k, "id").ok_or("a kind with no id")?;
        let pins: Vec<(&'static str, Wire)> = k["pins"]
            .as_array()
            .ok_or(format!("{id}: no pins"))?
            .iter()
            .map(|p| {
                let wire = match p.get("wire").and_then(Value::as_str) {
                    Some("analog") => Wire::Analog,
                    Some("i2c") => Wire::I2c,
                    _ if p.get("analog").and_then(Value::as_bool) == Some(true) => Wire::Analog,
                    _ => Wire::Digital,
                };
                Ok((str_of(p, "name").ok_or(format!("{id}: a pin with no name"))?, wire))
            })
            .collect::<Result<_, String>>()?;
        let controls: Vec<Control> = k["controls"]
            .as_array()
            .map(|cs| {
                cs.iter()
                    .filter_map(|c| {
                        if let Some(l) = str_of(c, "hold") {
                            Some(Hold(l, str_of(c, "down")?, str_of(c, "up")?))
                        } else if let Some(l) = str_of(c, "tap") {
                            Some(Tap(l, str_of(c, "input")?))
                        } else if let Some(q) = str_of(c, "set") {
                            Some(Set(
                                q,
                                str_of(c, "label")?,
                                num(c, "min"),
                                num(c, "max"),
                                num(c, "step"),
                                num(c, "start"),
                            ))
                        } else if c.get("screen").is_some() {
                            Some(Screen)
                        } else if c.get("webcam").is_some() {
                            Some(Webcam)
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(Kind {
            id,
            module: str_of(k, "module"),
            label: str_of(k, "label").unwrap_or(id),
            pins: Box::leak(pins.into_boxed_slice()),
            controls: Box::leak(controls.into_boxed_slice()),
        });
    }
    Ok(out)
}

/// Every kind: these and [`extra_dir`]'s.
pub fn kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter().chain(extra().iter())
}

pub fn kind(id: &str) -> Option<&'static Kind> {
    kinds().find(|k| k.id == id)
}

/// The catalogue, for the page.
pub fn catalogue() -> Value {
    let kinds: Vec<Value> = kinds()
        .map(|k| {
            let controls: Vec<Value> = k
                .controls
                .iter()
                .map(|c| match *c {
                    Hold(label, down, up) => json!({"hold": label, "down": down, "up": up}),
                    Tap(label, input) => json!({"tap": label, "input": input}),
                    Set(q, label, min, max, step, start) => {
                        json!({"set": q, "label": label, "min": min, "max": max, "step": step, "start": start})
                    }
                    Screen => json!({"screen": true}),
                    Webcam => json!({"webcam": true}),
                })
                .collect();
            let pins: Vec<Value> = k.pins.iter().map(|(n, w)| json!({"name": n, "analog": *w == Analog})).collect();
            json!({"id": k.id, "label": k.label, "module": k.module, "pins": pins, "controls": controls})
        })
        .collect();
    let positions: Vec<Value> = (1..=14u8).map(|p| json!({"pos": p, "gpio": gpio(p), "analog": analog(p)})).collect();
    json!({"kinds": kinds, "positions": positions})
}

/// One part plugged into J3: its name (what `part NAME ...` calls it), its
/// kind, and the position each of its pins is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Plugged {
    pub name: String,
    pub kind: &'static Kind,
    pub pins: BTreeMap<String, u8>,
    /// Where a page may lay it out, in millimetres from the Kode Dot's middle
    /// (x right, y up, z towards you), as bench.json gives it; None, its choice.
    pub at: Option<[f64; 3]>,
    /// Degrees about the vertical.
    pub rotate: f64,
}

impl Plugged {
    pub fn json(&self) -> Value {
        let mut j = json!({"name": self.name, "kind": self.kind.id, "pins": self.pins});
        if let Some(at) = self.at {
            j["at"] = json!(at);
        }
        if self.rotate != 0.0 {
            j["rotate"] = json!(self.rotate);
        }
        j
    }
}

/// A pin's position as a person writes it: 6, "EXP6" (J3's), or "GPIO13"
/// (the Maker's silkscreen, the P4's number).
fn position(v: &Value) -> Option<u8> {
    let pos = match v {
        Value::Number(n) => u8::try_from(n.as_u64()?).ok()?,
        Value::String(s) => {
            let s = s.trim().to_ascii_uppercase();
            if let Some(n) = s.strip_prefix("EXP") {
                n.parse().ok()?
            } else {
                // GPIO21, or IO21 as the case and kode-sdk name it: the same pin.
                let g: u8 = s.strip_prefix("GPIO").or_else(|| s.strip_prefix("IO"))?.parse().ok()?;
                u8::try_from(J3.iter().position(|j| *j == g)? + 1).ok()?
            }
        }
        _ => return None,
    };
    gpio(pos).map(|_| pos)
}

/// The GPIOs kode-emu reads for its own parts (a LED's level or PWM).
pub fn outputs(parts: &[Plugged]) -> Vec<u8> {
    parts
        .iter()
        .filter(|p| p.kind.module.is_none())
        .flat_map(|p| p.pins.values().filter_map(|pos| gpio(*pos)))
        .collect()
}

/// What a page asks to plug in, checked as J3 takes it: a known kind, every
/// one of its pins on a position, an analog pin where the ADC reaches, and no
/// position taken twice but by I2C parts sharing their bus.
pub fn plan(asked: &Value) -> Result<Vec<Plugged>, String> {
    let list = asked.as_array().ok_or("J3: a list of parts")?;
    let mut out: Vec<Plugged> = vec![];
    // Each position, and the part and wire on it.
    let mut taken: BTreeMap<u8, (String, Wire, &str)> = BTreeMap::new();
    for p in list {
        let name = p["name"].as_str().unwrap_or("");
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("J3: {name:?} is not a part's name: letters, digits and _"));
        }
        if out.iter().any(|o| o.name == name) {
            return Err(format!("J3: two parts called {name}"));
        }
        let id = p["kind"].as_str().unwrap_or("");
        let kind = kind(id).ok_or_else(|| format!("J3: no part {id:?}"))?;
        let mut pins = BTreeMap::new();
        for (pin, wire) in kind.pins {
            let pos = position(&p["pins"][*pin]).ok_or_else(|| {
                format!("J3: {name}'s {pin} goes on a position, 1 to 14 (EXP1, or IO8 as the case names it)")
            })?;
            if *wire == Analog && !analog(pos) {
                return Err(format!("J3: {name}'s {pin} is analog: EXP8 to EXP12 or EXP14, not EXP{pos}"));
            }
            if let Some((other, other_wire, other_pin)) = taken.get(&pos) {
                // Two I2C parts on one bus: the same line on the same position.
                let shared = *wire == I2c && *other_wire == I2c && *other_pin == *pin;
                if !shared {
                    return Err(format!("J3: EXP{pos} has {other}'s {other_pin} already"));
                }
            }
            taken.insert(pos, (name.to_string(), *wire, pin));
            pins.insert((*pin).to_string(), pos);
        }
        let at = p["at"].as_array().and_then(|a| {
            let v: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
            <[f64; 3]>::try_from(v).ok()
        });
        out.push(Plugged { name: name.to_string(), kind, pins, at, rotate: p["rotate"].as_f64().unwrap_or(0.0) });
    }
    Ok(out)
}

/// esp-emu's board file for @parts, its GPIOs for their positions.
pub fn board_json(parts: &[Plugged]) -> Value {
    let mut placed = serde_json::Map::new();
    for p in parts {
        let Some(module) = p.kind.module else { continue };
        let pins: serde_json::Map<String, Value> =
            p.pins.iter().map(|(pin, pos)| (pin.clone(), json!(gpio(*pos)))).collect();
        placed.insert(p.name.clone(), json!({"module": module, "pins": pins}));
    }
    json!({ "parts": placed })
}

/// The parts' modules in the checkout this binary was built from:
/// `parts/espressif/` holds Espressif's, as their esp-emu examples kit has
/// them, and `parts/<name>/` each of kode-emu's own, built. `$KODE_EMU_PARTS`
/// names another.
pub fn parts_dir() -> PathBuf {
    match std::env::var_os("KODE_EMU_PARTS") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../parts")),
    }
}

/// Where the esp-emu kode-emu runs finds the modules: one folder, with the
/// board files beside them, as esp-emu looks for a module next to its board.
pub fn kit_dir() -> PathBuf {
    crate::emu::tools_dir().join(format!("esp-emu-parts-{ESP_EMU_VERSION}"))
}

/// Every `.wasm` in @from and in its folders one level down, by file name.
fn modules_in(from: &Path) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    let mut dirs = vec![from.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(from) {
        dirs.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    }
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for p in rd.flatten().map(|e| e.path()) {
            if p.extension().is_some_and(|x| x == "wasm") {
                if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                    found.insert(n.to_string(), p.clone());
                }
            }
        }
    }
    found
}

/// The modules, from the repository's parts/ into [`kit_dir`]: a module is
/// copied again when it is not the same there, so a part rebuilt in parts/
/// is the one the next run takes.
pub fn ensure_kit() -> Result<PathBuf, String> {
    sync_kit(&parts_dir(), extra_dir().as_deref(), &kit_dir())
}

fn sync_kit(from: &Path, extra: Option<&Path>, dir: &Path) -> Result<PathBuf, String> {
    let mut have = modules_in(from);
    if let Some(e) = extra {
        have.extend(modules_in(e));
    }
    if let Some(m) = kinds().filter_map(|k| k.module).find(|m| !have.contains_key(*m)) {
        return Err(format!("{m} is not in {}: the checkout has no parts/", from.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (name, src) in have {
        let to = dir.join(&name);
        let bytes = std::fs::read(&src).map_err(|e| format!("{}: {e}", src.display()))?;
        if std::fs::read(&to).ok().as_deref() != Some(&bytes[..]) {
            // Beside it, then renamed: a second kode-emu never reads half a module.
            let tmp = dir.join(format!(".{name}.{}", std::process::id()));
            std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(dir.to_path_buf())
}

/// The board file for @parts, written beside the modules (where esp-emu
/// looks for them), one per kode-emu. Written with nothing plugged in too:
/// a board file is what lets esp-emu take parts in later.
pub fn write_board(parts: &[Plugged]) -> Result<PathBuf, String> {
    let dir = ensure_kit()?;
    let path = board_path(&dir);
    std::fs::write(&path, board_json(parts).to_string()).map_err(|e| e.to_string())?;
    Ok(path)
}

/// From J3 as @old to J3 as @new on a Kode Dot that runs: esp-emu's
/// `part` commands, the parts taken out first so a freed pin can be taken
/// again. None when that cannot be done without a restart: kode-emu's own
/// parts changed, or a module's path has a space, which the command cannot
/// carry.
pub fn hotplug(old: &[Plugged], new: &[Plugged], kit: &Path) -> Option<Vec<String>> {
    if outputs(old) != outputs(new) {
        return None;
    }
    let same = |a: &Plugged, b: &Plugged| a.name == b.name && a.kind.id == b.kind.id && a.pins == b.pins;
    let mut steps = vec![];
    for o in old.iter().filter(|o| o.kind.module.is_some()) {
        if !new.iter().any(|n| same(o, n)) {
            steps.push(format!("part {} remove", o.name));
        }
    }
    for n in new.iter().filter(|n| n.kind.module.is_some()) {
        if old.iter().any(|o| same(o, n)) {
            continue;
        }
        let module = kit.join(n.kind.module?);
        let module = module.to_str().filter(|m| !m.contains(char::is_whitespace))?;
        let pins: Vec<String> =
            n.pins.iter().filter_map(|(pin, pos)| gpio(*pos).map(|g| format!("{pin}={g}"))).collect();
        steps.push(format!("part {} add {module} {}", n.name, pins.join(" ")));
    }
    Some(steps)
}

fn board_path(dir: &Path) -> PathBuf {
    dir.join(format!("j3-{}.json", std::process::id()))
}

/// `part NAME state`'s answer (`ok pressed=false angle=90`) as fields.
pub fn state_of(answer: &str) -> Option<BTreeMap<String, String>> {
    let rest = answer.trim().strip_prefix("ok")?;
    Some(
        rest.split_whitespace()
            .filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn j3_s_positions_are_kode_sdk_s_gpios() {
        assert_eq!(gpio(1), Some(8));
        assert_eq!(gpio(7), Some(14));
        assert_eq!(gpio(8), Some(21), "EXP8 is GPIO21: the order is the connector's, not the chip's");
        assert_eq!(gpio(13), Some(15));
        assert_eq!(gpio(14), Some(16));
        assert_eq!((gpio(0), gpio(15)), (None, None));
        let adc: Vec<u8> = (1..=14).filter(|p| analog(*p)).collect();
        assert_eq!(adc, [8, 9, 10, 11, 12, 14]);
        // Every analog position is a P4 ADC pad (GPIO 16-23).
        assert!(adc.iter().all(|p| (16..=23).contains(&gpio(*p).unwrap())));
    }

    #[test]
    fn expansion_io_s_parts_become_esp_emu_s_board() {
        let parts = plan(&json!([
            {"name": "button", "kind": "pushbutton", "pins": {"A": 6}},
            {"name": "knob", "kind": "potentiometer", "pins": {"W": 8}},
        ]))
        .unwrap();
        assert_eq!(
            board_json(&parts),
            json!({"parts": {
                "button": {"module": "pushbutton.wasm", "pins": {"A": 13}},
                "knob": {"module": "potentiometer.wasm", "pins": {"W": 21}},
            }})
        );
    }

    #[test]
    fn j3_refuses_what_the_header_cannot_take() {
        let one = |p: Value| plan(&json!([p])).unwrap_err();
        assert!(one(json!({"name": "knob", "kind": "potentiometer", "pins": {"W": 4}})).contains("analog"));
        assert!(one(json!({"name": "x", "kind": "lm75", "pins": {}})).contains("no part"));
        assert!(one(json!({"name": "b", "kind": "pushbutton", "pins": {"A": 15}})).contains("1 to 14"));
        assert!(one(json!({"name": "b", "kind": "pushbutton", "pins": {}})).contains("1 to 14"));
        assert!(one(json!({"name": "a b", "kind": "pushbutton", "pins": {"A": 1}})).contains("name"));
        let two = plan(&json!([
            {"name": "a", "kind": "pushbutton", "pins": {"A": 4}},
            {"name": "b", "kind": "pushbutton", "pins": {"A": 4}},
        ]));
        assert!(two.unwrap_err().contains("EXP4 has a's A"));
    }

    #[test]
    fn two_i2c_parts_share_their_bus_but_not_crossed() {
        let shared = plan(&json!([
            {"name": "sensor", "kind": "sht31", "pins": {"SCL": 5, "SDA": 4}},
            {"name": "oled", "kind": "ssd1306", "pins": {"SCL": 5, "SDA": 4}},
        ]));
        assert_eq!(shared.unwrap().len(), 2);
        let crossed = plan(&json!([
            {"name": "sensor", "kind": "sht31", "pins": {"SCL": 5, "SDA": 4}},
            {"name": "oled", "kind": "ssd1306", "pins": {"SCL": 4, "SDA": 5}},
        ]));
        assert!(crossed.is_err());
    }

    #[test]
    fn a_pin_goes_on_a_position_by_its_number_its_silkscreen_or_its_gpio() {
        let parts = plan(&json!([
            {"name": "a", "kind": "pushbutton", "pins": {"A": 4}},
            {"name": "b", "kind": "pushbutton", "pins": {"A": "EXP6"}},
            {"name": "c", "kind": "pushbutton", "pins": {"A": "GPIO21"}},
        ]))
        .unwrap();
        let at: Vec<u8> = parts.iter().map(|p| p.pins["A"]).collect();
        assert_eq!(at, [4, 6, 8], "GPIO21 is EXP8, the Maker's silkscreen");
        assert!(plan(&json!([{"name": "d", "kind": "pushbutton", "pins": {"A": "GPIO22"}}])).is_err(), "not on J3");
    }

    #[test]
    fn a_pin_goes_on_a_position_by_the_io_number_kode_sdk_names_it_by() {
        let parts = plan(&json!([{"name": "a", "kind": "pushbutton", "pins": {"A": "IO21"}}])).unwrap();
        assert_eq!(parts[0].pins["A"], 8, "IO21, as the case and kode-sdk name it, is EXP8");
        assert!(plan(&json!([{"name": "b", "kind": "pushbutton", "pins": {"A": "IO7"}}])).is_err(), "not on J3");
    }

    #[test]
    fn a_led_is_kode_emu_s_own_and_not_in_esp_emu_s_board() {
        let parts = plan(&json!([
            {"name": "led", "kind": "led", "pins": {"A": "EXP4"}},
            {"name": "button", "kind": "pushbutton", "pins": {"A": "EXP6"}},
        ]))
        .unwrap();
        assert_eq!(board_json(&parts), json!({"parts": {"button": {"module": "pushbutton.wasm", "pins": {"A": 13}}}}));
        assert_eq!(outputs(&parts), [11], "EXP4: the LED's pin, read by kode-emu");
    }

    #[test]
    fn where_a_page_may_lay_a_part_out_is_kept_in_millimetres() {
        let parts =
            plan(&json!([{"name": "b", "kind": "pushbutton", "pins": {"A": 6}, "at": [-80, 0, 30], "rotate": 90}]))
                .unwrap();
        assert_eq!(parts[0].json()["at"], json!([-80.0, 0.0, 30.0]));
        assert_eq!(parts[0].json()["rotate"], json!(90.0));
        let bare = plan(&json!([{"name": "b", "kind": "pushbutton", "pins": {"A": 6}}])).unwrap();
        assert!(bare[0].json().get("at").is_none(), "none given: the page lays it out");
    }

    #[test]
    fn the_repository_s_parts_are_copied_where_esp_emu_finds_them_and_again_when_rebuilt() {
        let root = std::env::temp_dir().join(format!("kode-emu-kit-{}", std::process::id()));
        let (from, dir) = (root.join("parts"), root.join("kit"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(from.join("espressif")).unwrap();
        std::fs::create_dir_all(from.join("mine")).unwrap();
        for m in KINDS.iter().filter_map(|k| k.module) {
            std::fs::write(from.join("espressif").join(m), m).unwrap();
        }
        std::fs::write(from.join("mine/mine.wasm"), "one").unwrap();
        assert_eq!(sync_kit(&from, None, &dir).unwrap(), dir);
        assert_eq!(std::fs::read_to_string(dir.join("pushbutton.wasm")).unwrap(), "pushbutton.wasm");
        assert_eq!(std::fs::read_to_string(dir.join("mine.wasm")).unwrap(), "one");
        std::fs::write(from.join("mine/mine.wasm"), "two").unwrap();
        sync_kit(&from, None, &dir).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("mine.wasm")).unwrap(), "two", "a rebuilt part is taken");
        let extra = root.join("extra");
        std::fs::create_dir_all(extra.join("theirs")).unwrap();
        std::fs::write(extra.join("theirs/theirs.wasm"), "x").unwrap();
        sync_kit(&from, Some(&extra), &dir).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("theirs.wasm")).unwrap(),
            "x",
            "an extra folder's modules are taken too"
        );
        std::fs::remove_file(from.join("espressif/sg90.wasm")).unwrap();
        assert!(sync_kit(&from, None, &dir).unwrap_err().contains("sg90.wasm"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_checkout_carries_every_module_kode_emu_names() {
        let have = modules_in(&parts_dir());
        for m in KINDS.iter().filter_map(|k| k.module) {
            assert!(have.contains_key(m), "{m} is not in parts/");
        }
    }

    #[test]
    fn a_part_s_state_is_its_fields() {
        let s = state_of("ok position=50 millivolts=1650").unwrap();
        assert_eq!(s["millivolts"], "1650");
        assert!(state_of("err: knob shows nothing").is_none());
    }

    #[test]
    fn the_catalogue_says_every_kind_and_position() {
        let c = catalogue();
        assert_eq!(c["kinds"].as_array().unwrap().len(), KINDS.len());
        assert_eq!(c["positions"][7], json!({"pos": 8, "gpio": 21, "analog": true}));
        assert_eq!(kind("pushbutton").unwrap().pins, &[("A", Wire::Digital)]);
    }

    #[test]
    fn extra_kinds_are_read_as_the_catalogue_spells_them() {
        let k = kinds_of(r#"{"kinds": [{"id": "cam", "module": "cam.wasm", "label": "A camera",
            "pins": [{"name": "SIOC", "analog": false}, {"name": "W", "analog": true}],
            "controls": [{"webcam": true}, {"set": "temperature", "label": "T", "min": 0, "max": 9, "step": 1, "start": 3}]}]}"#)
        .unwrap();
        assert_eq!(k[0].id, "cam");
        assert_eq!(k[0].module, Some("cam.wasm"));
        assert_eq!(k[0].pins, &[("SIOC", Wire::Digital), ("W", Wire::Analog)]);
        assert_eq!(k[0].controls, &[Webcam, Set("temperature", "T", 0.0, 9.0, 1.0, 3.0)]);
        assert!(kinds_of(r#"{"kinds": [{"label": "no id"}]}"#).is_err());
    }

    #[test]
    fn a_change_to_j3_is_esp_emu_s_part_commands_the_ones_taken_out_first() {
        let kit = Path::new("/kit");
        let old = plan(&json!([
            {"name": "button", "kind": "pushbutton", "pins": {"A": 6}},
            {"name": "air", "kind": "sht31", "pins": {"SCL": 1, "SDA": 2}},
        ]))
        .unwrap();
        // The button moves to EXP7, the sensor stays, a knob comes in where the button was.
        let new = plan(&json!([
            {"name": "button", "kind": "pushbutton", "pins": {"A": 7}},
            {"name": "air", "kind": "sht31", "pins": {"SCL": 1, "SDA": 2}, "at": [1.0, 2.0, 3.0]},
            {"name": "knob", "kind": "potentiometer", "pins": {"W": 8}},
        ]))
        .unwrap();
        assert_eq!(
            hotplug(&old, &new, kit).unwrap(),
            vec![
                "part button remove".to_string(),
                "part button add /kit/pushbutton.wasm A=14".to_string(),
                "part knob add /kit/potentiometer.wasm W=21".to_string(),
            ],
            "a part only moved on the bench is left alone"
        );
        assert_eq!(hotplug(&new, &[], kit).unwrap().len(), 3, "J3 emptied: each taken out");
        assert_eq!(hotplug(&new, &new, kit).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn kode_emu_s_own_parts_or_a_path_with_a_space_still_restart() {
        let led = plan(&json!([{"name": "red", "kind": "led", "pins": {"A": 3}}])).unwrap();
        assert_eq!(hotplug(&[], &led, Path::new("/kit")), None, "the chips subscribe to a LED's pin at attach");
        let button = plan(&json!([{"name": "b", "kind": "pushbutton", "pins": {"A": 6}}])).unwrap();
        assert_eq!(hotplug(&[], &button, Path::new("/my kit")), None);
    }
}
