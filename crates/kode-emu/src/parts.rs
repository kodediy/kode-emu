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
use std::sync::{Arc, Mutex, PoisonError};

use kode_physics::Smart;
use serde_json::{json, Value};

use crate::emu::ESP_EMU_VERSION;
use crate::uarts::Talks;

/// J3's positions 1 to 14, as P4 GPIOs (kode-sdk `KBSP_PIN_EXP_1..14`).
pub const J3: [u8; 14] = [8, 9, 10, 11, 12, 13, 14, 21, 19, 20, 17, 18, 15, 16];

/// The magnetic connector's D- and D+, positions 15 and 16 as the schematic
/// has them: plain pins too, while the app does not have its USB on them.
pub const MAGNET: [u8; 2] = [26, 27];

/// The GPIO behind position @pos (1 to 14, or 15 and 16 on the magnetic connector).
pub fn gpio(pos: u8) -> Option<u8> {
    J3.iter().chain(&MAGNET).nth(usize::from(pos).checked_sub(1)?).copied()
}

/// Whether position @pos reaches the ADC (kode-sdk `KBSP_EXP[].adc_chan`).
pub fn analog(pos: u8) -> bool {
    matches!(pos, 8..=12 | 14)
}

/// A module turned round: J3 has its supplies in the same places from both
/// ends, and each line goes to the one across: contact n is 21 - n, position
/// p is 15 - p.
pub fn across(pos: u8) -> u8 {
    15 - pos
}

/// What a part's pin is to the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    /// A digital line: GPIO, PWM, a bus's.
    Digital,
    /// An I2C bus's line: two I2C parts may share SCL and SDA.
    I2c,
    /// A serial bus of one wire: any number of parts share it.
    Bus,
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
use Wire::{Analog, Bus, Digital, I2c};

/// The parts that make sense on J3: no audio (the Kode Dot's own codec
/// holds the I2S), no watchdog (J3 has no EN).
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
    // kode-emu's own: what it says and does is kode-physics' (`smart.rs`).
    Kind { id: "sts3215", module: None, label: "Smart servo", pins: &[("DATA", Bus)], controls: &[] },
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
    // Kode's modules, kode-emu's own parts (parts/ov5640, parts/at8833).
    Kind {
        id: "ov5640",
        module: Some("ov5640.wasm"),
        label: "Camera module (OV5640)",
        pins: &[
            ("SIOC", Digital),
            ("SIOD", Digital),
            ("VSYNC", Digital),
            ("PWDN", Digital),
            ("HREF", Digital),
            ("PCLK", Digital),
            ("D0", Digital),
            ("D1", Digital),
            ("D2", Digital),
            ("D3", Digital),
            ("D4", Digital),
            ("D5", Digital),
            ("D6", Digital),
            ("D7", Digital),
        ],
        controls: &[Webcam],
    },
    Kind {
        id: "robotics",
        module: Some("at8833.wasm"),
        label: "Robotics module (two TT motors and a servo)",
        pins: &[
            ("SCL", Digital),
            ("SDA", Digital),
            ("NFAULT", Digital),
            ("BIN1", Digital),
            ("BIN2", Digital),
            ("AIN2", Digital),
            ("NSLEEP", Digital),
            ("AIN1", Digital),
            ("SERVO", Digital),
        ],
        controls: &[],
    },
    // What goes on the Robotics and the physics works out: kode-emu's own.
    Kind {
        id: "tt_motor",
        module: None,
        label: "TT motor on the Robotics",
        pins: &[("1", Digital), ("2", Digital)],
        controls: &[],
    },
    Kind {
        id: "line_sensor",
        module: None,
        label: "Line sensor, three analog eyes",
        pins: &[("OUT1", Analog), ("OUT2", Analog), ("OUT3", Analog)],
        controls: &[],
    },
    Kind {
        id: "vl53l1x",
        module: None,
        label: "VL53L1X laser distance sensor (I2C)",
        pins: &[("SCL", I2c), ("SDA", I2c)],
        controls: &[],
    },
];

/// Every kind.
pub fn kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter()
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
    /// Its module, or the one it is on, plugged into J3 the other way round:
    /// @pins are as the module prints them, and each is across ([`across`]).
    pub turned: bool,
    /// The smart servo it is: one, wherever this is cloned to.
    pub smart: Option<OnBus>,
}

/// A smart servo, shared by its bus and the table; and the ID it was bought
/// or set with, by which two are the same.
#[derive(Clone, Debug)]
pub struct OnBus {
    pub servo: Arc<Mutex<Smart>>,
    id: u8,
}

impl PartialEq for OnBus {
    fn eq(&self, other: &OnBus) -> bool {
        self.id == other.id
    }
}

impl OnBus {
    fn new(id: u8) -> OnBus {
        OnBus { servo: Arc::new(Mutex::new(Smart::new(id))), id }
    }

    pub fn power(&self, on: bool) {
        self.servo.lock().unwrap_or_else(PoisonError::into_inner).power(on);
    }
}

impl Plugged {
    /// The position on J3 of what the module has on @pos.
    fn lands(&self, pos: u8) -> u8 {
        if self.turned && pos <= 14 {
            across(pos)
        } else {
            pos
        }
    }

    /// Its pins, each with the P4's GPIO it reaches.
    pub fn wires(&self) -> impl Iterator<Item = (&String, u8)> {
        self.pins.iter().filter_map(|(pin, pos)| Some((pin, gpio(self.lands(*pos))?)))
    }

    pub fn gpios(&self) -> impl Iterator<Item = u8> + '_ {
        self.wires().map(|(_, g)| g)
    }

    fn gpio(&self, pin: &str) -> Option<u8> {
        gpio(self.lands(*self.pins.get(pin)?))
    }

    /// Those of its voltages that reach no ADC pad, turned round: the P4
    /// has them on a digital pin, where esp-emu takes no voltage.
    pub fn unread(&self) -> Vec<(&str, u8)> {
        let analog_pin = |pin: &str| self.kind.pins.iter().any(|(n, w)| *n == pin && *w == Analog);
        let lost = self.pins.iter().filter(|(pin, pos)| analog_pin(pin) && !analog(self.lands(**pos)));
        lost.filter_map(|(pin, pos)| Some((pin.as_str(), gpio(self.lands(*pos))?))).collect()
    }

    /// Its module for esp-emu, if it is one that J3 can take.
    fn module(&self) -> Option<&'static str> {
        self.kind.module.filter(|_| self.unread().is_empty())
    }

    pub fn json(&self) -> Value {
        let mut j = json!({"name": self.name, "kind": self.kind.id, "pins": self.pins});
        if let Some(at) = self.at {
            j["at"] = json!(at);
        }
        if self.rotate != 0.0 {
            j["rotate"] = json!(self.rotate);
        }
        if self.turned {
            j["turned"] = json!(true);
        }
        if let Some(s) = &self.smart {
            j["id"] = json!(s.id);
        }
        j
    }
}

/// A pin's position as a person writes it: 6, "EXP6" (J3's), or "GPIO13"
/// (the Maker's silkscreen, the P4's number); "D-" and "D+", or GPIO26 and
/// GPIO27, on the magnetic connector.
fn position(v: &Value) -> Option<u8> {
    let pos = match v {
        Value::Number(n) => u8::try_from(n.as_u64()?).ok()?,
        Value::String(s) => {
            let s = s.trim().to_ascii_uppercase();
            // The magnetic connector's data pads, by what they are.
            if let Some(i) = ["D-", "D+"].iter().position(|d| *d == s) {
                return Some(15 + i as u8);
            }
            if let Some(n) = s.strip_prefix("EXP") {
                n.parse().ok()?
            } else {
                // GPIO21, or IO21 as the case and kode-sdk name it: the same pin.
                let g: u8 = s.strip_prefix("GPIO").or_else(|| s.strip_prefix("IO"))?.parse().ok()?;
                u8::try_from(J3.iter().chain(&MAGNET).position(|j| *j == g)? + 1).ok()?
            }
        }
        _ => return None,
    };
    gpio(pos).map(|_| pos)
}

/// The GPIOs kode-emu reads for its own parts (a LED's level or PWM).
pub fn outputs(parts: &[Plugged]) -> Vec<u8> {
    parts.iter().filter(|p| p.kind.id == "led").flat_map(|p| p.gpios()).collect()
}

/// Kode's model of a part that turns something on the table.
pub fn model(p: &Plugged) -> &'static str {
    match p.kind.id {
        "sg90" => "servo",
        "sts3215" => "smart-servo",
        _ => "tt-motor",
    }
}

/// A servo: its pulses are said as they change, for a physics engine.
pub fn is_servo(p: &Plugged) -> bool {
    p.kind.id == "sg90"
}

/// Every GPIO kode-emu listens to: [`outputs`], the servos' signals and what
/// drives the motors' bridge.
pub fn heard(parts: &[Plugged]) -> Vec<u8> {
    let servos = parts.iter().filter(|p| is_servo(p)).flat_map(|p| p.gpios());
    let motors = wired(parts).motors.into_iter().flat_map(|m| [m.inputs[0], m.inputs[1], m.awake]);
    let mut all: Vec<u8> = outputs(parts).into_iter().chain(servos).collect();
    for g in motors {
        if !all.contains(&g) {
            all.push(g);
        }
    }
    all
}

/// Whether @p lives off J3's 3.3 V. A button, a LED or an encoder does with
/// ground, a servo, a strip and the CO₂ sensor with 5 V, and so does the
/// Robotics' bridge.
pub fn on_3v3(p: &Plugged) -> bool {
    matches!(
        p.kind.id,
        "potentiometer"
            | "ntc_thermistor"
            | "sht31"
            | "ssd1306"
            | "tmp123"
            | "dht22"
            | "ov5640"
            | "line_sensor"
            | "vl53l1x"
    )
}

/// What esp-emu has of @parts with J3's 3.3 V on or off. Off, what lives off
/// them is gone, but for the dividers (a potentiometer, an NTC), whose
/// voltage falls to ground: a potentiometer, at 0 ([`grounded`]).
pub fn fed(parts: &[Plugged], on: bool) -> Vec<Plugged> {
    if on {
        return parts.to_vec();
    }
    let left = |p: &Plugged| match divider(p) {
        Some(pos) => {
            let kind = kind("potentiometer")?;
            Some(Plugged { kind, pins: BTreeMap::from([("W".to_string(), pos)]), ..p.clone() })
        }
        None => (!on_3v3(p)).then(|| p.clone()),
    };
    parts.iter().filter_map(left).collect()
}

/// Where a divider of esp-emu's gives its voltage; None, it is another part.
fn divider(p: &Plugged) -> Option<u8> {
    matches!(p.kind.id, "potentiometer" | "ntc_thermistor").then(|| p.pins.values().next().copied()).flatten()
}

/// What puts the dividers of @parts at 0 V, or the potentiometers back.
pub fn grounded(parts: &[Plugged], off: bool) -> Vec<String> {
    let held = parts.iter().filter(|p| p.module().is_some() && divider(p).is_some());
    let held = held.filter(|p| off || p.kind.id == "potentiometer");
    held.map(|p| format!("part {} input set:position={}", p.name, if off { 0 } else { 50 })).collect()
}

/// What talks through a serial port, by its GPIOs.
pub fn serial(parts: &[Plugged]) -> Vec<Talks> {
    let alone = parts.iter().filter_map(|p| Some(Talks::Alone { hears: p.gpio("RX")?, says: p.gpio("TX")? }));
    let mut buses: BTreeMap<u8, Vec<Arc<Mutex<Smart>>>> = BTreeMap::new();
    for p in parts {
        if let (Some(s), Some(g)) = (&p.smart, p.gpio("DATA")) {
            buses.entry(g).or_default().push(s.servo.clone());
        }
    }
    alone.chain(buses.into_iter().map(|(on, servos)| Talks::Bus { on, servos })).collect()
}

/// The smart servos of @was that @parts still has are the same ones: what
/// they keep, they keep.
pub fn same_servos(was: &[Plugged], parts: &mut [Plugged]) {
    for p in parts.iter_mut().filter(|p| p.smart.is_some()) {
        if let Some(old) = was.iter().find(|o| o.name == p.name && o.smart == p.smart) {
            p.smart.clone_from(&old.smart);
        }
    }
}

/// Does any talk I2C?
pub fn on_i2c(parts: &[Plugged]) -> bool {
    parts.iter().any(|p| p.kind.pins.iter().any(|(_, w)| *w == I2c))
}

/// What kode-emu's own sensors put on J3.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sensed {
    /// The GPIOs they give a voltage on.
    pub analog: Vec<u8>,
    /// The SCL and SDA of the distance sensor.
    pub ranger: Option<(u8, u8)>,
}

pub fn sensed(parts: &[Plugged]) -> Sensed {
    Sensed {
        analog: wired(parts).eyes.iter().map(|e| e.gpio).collect(),
        ranger: parts.iter().find(|p| p.kind.id == "vl53l1x").and_then(|p| Some((p.gpio("SCL")?, p.gpio("SDA")?))),
    }
}

/// The parts that move the scene or look at it, for the physics. A motor needs
/// the Robotics whose bridge it is on.
pub fn wired(parts: &[Plugged]) -> kode_physics::Wired {
    let awake = parts.iter().find(|p| p.kind.id == "robotics").and_then(|p| p.gpio("NSLEEP"));
    let mut w = kode_physics::Wired::default();
    for p in parts {
        match p.kind.id {
            "sg90" => w.servos.push(p.name.clone()),
            "sts3215" => w.smart.extend(p.smart.iter().map(|s| (p.name.clone(), s.servo.clone()))),
            "vl53l1x" => w.rangers.push(p.name.clone()),
            "line_sensor" => {
                let eyes =
                    p.wires().filter(|(_, g)| J3.iter().position(|j| j == g).is_some_and(|i| analog(i as u8 + 1)));
                w.eyes.extend(eyes.map(|(pin, gpio)| kode_physics::Eye {
                    part: p.name.clone(),
                    pin: pin.clone(),
                    gpio,
                }));
            }
            "tt_motor" => {
                if let (Some(a), Some(b), Some(awake)) = (p.gpio("1"), p.gpio("2"), awake) {
                    w.motors.push(kode_physics::OnBridge { part: p.name.clone(), inputs: [a, b], awake });
                }
            }
            _ => {}
        }
    }
    w
}

/// Whether @rider, a part's kind, plugs into the Robotics' connector that its
/// line @line comes out of: they are on the same position, one through the other.
fn on_robotics(rider: &str, line: &str) -> bool {
    match line {
        "SERVO" => rider == "sg90",
        "AIN1" | "AIN2" | "BIN1" | "BIN2" => rider == "tt_motor",
        // Its I2C port takes any part that talks I2C.
        "SCL" | "SDA" => kind(rider).is_some_and(|k| k.pins.iter().any(|(n, w)| *w == I2c && *n == line)),
        _ => false,
    }
}

/// What a page asks to plug in, checked as J3 takes it: a known kind, every
/// one of its pins on a position, an analog pin where the ADC reaches, and no
/// position taken twice but by I2C parts sharing their bus. A part with
/// `"turned": true` is on a module plugged in the other way round.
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
        let turned = p["turned"] == true;
        let mut pins = BTreeMap::new();
        for (pin, wire) in kind.pins {
            let pos = position(&p["pins"][*pin]).ok_or_else(|| {
                format!("J3: {name}'s {pin} goes on a position, 1 to 14 (EXP1, or IO8 as the case names it)")
            })?;
            if *wire == Analog && !analog(pos) {
                return Err(format!("J3: {name}'s {pin} is analog: EXP8 to EXP12 or EXP14, not EXP{pos}"));
            }
            let lands = if turned && pos <= 14 { across(pos) } else { pos };
            if let Some((other, other_wire, other_pin)) = taken.get(&lands) {
                // Two I2C parts on one bus: the same line on the same position.
                let shared = matches!(wire, I2c | Bus) && other_wire == wire && *other_pin == *pin;
                let through = |a: &str, line: &str, rider: &str| a == "robotics" && on_robotics(rider, line);
                let kind_of = |n: &str| out.iter().find(|o| o.name == n).map_or("", |o| o.kind.id);
                if through(id, pin, kind_of(other)) {
                    pins.insert((*pin).to_string(), pos);
                    continue; // the part keeps the position: another one cannot take it
                }
                if !shared && !through(kind_of(other), other_pin, id) {
                    return Err(format!("J3: EXP{lands} has {other}'s {other_pin} already"));
                }
            }
            taken.insert(lands, (name.to_string(), *wire, pin));
            pins.insert((*pin).to_string(), pos);
        }
        let at = p["at"].as_array().and_then(|a| {
            let v: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
            <[f64; 3]>::try_from(v).ok()
        });
        let rotate = p["rotate"].as_f64().unwrap_or(0.0);
        let smart = match (id, &p["id"]) {
            ("sts3215", Value::Null) => Some(OnBus::new(1)),
            ("sts3215", n) => {
                let n = n.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n <= 253);
                Some(OnBus::new(n.ok_or_else(|| format!("J3: {name}'s id goes from 0 to 253"))?))
            }
            _ => None,
        };
        out.push(Plugged { name: name.to_string(), kind, pins, at, rotate, turned, smart });
    }
    Ok(out)
}

/// esp-emu's board file for @parts, its GPIOs for their positions.
pub fn board_json(parts: &[Plugged]) -> Value {
    let mut placed = serde_json::Map::new();
    for p in parts {
        let Some(module) = p.module() else { continue };
        let pins: serde_json::Map<String, Value> = p.wires().map(|(pin, g)| (pin.clone(), json!(g))).collect();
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
        _ => crate::files::home().join("parts"),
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
    sync_kit(&parts_dir(), &kit_dir())
}

fn sync_kit(from: &Path, dir: &Path) -> Result<PathBuf, String> {
    let have = modules_in(from);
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
    if heard(old) != heard(new) || sensed(old) != sensed(new) {
        return None;
    }
    swaps(old, new, kit)
}

/// The same with kode-emu's own parts left as they are.
pub fn swaps(old: &[Plugged], new: &[Plugged], kit: &Path) -> Option<Vec<String>> {
    let same = |a: &Plugged, b: &Plugged| a.name == b.name && a.kind.id == b.kind.id && a.wires().eq(b.wires());
    let mut steps = vec![];
    for o in old.iter().filter(|o| o.module().is_some()) {
        if !new.iter().any(|n| same(o, n)) {
            steps.push(format!("part {} remove", o.name));
        }
    }
    for n in new.iter().filter(|n| n.module().is_some()) {
        if old.iter().any(|o| same(o, n)) {
            continue;
        }
        let module = kit.join(n.module()?);
        let module = module.to_str().filter(|m| !m.contains(char::is_whitespace))?;
        let pins: Vec<String> = n.wires().map(|(pin, g)| format!("{pin}={g}")).collect();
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
    fn servos_are_heard_beside_kode_emu_s_own_parts() {
        let two = plan(&json!([
            {"name": "shoulder", "kind": "sg90", "pins": {"SIG": "IO12"}},
            {"name": "elbow", "kind": "sg90", "pins": {"SIG": "IO13"}},
        ]))
        .unwrap();
        assert_eq!(heard(&two), [12, 13]);
        assert!(outputs(&two).is_empty(), "a servo is the kit's, not one kode-emu draws");
    }

    #[test]
    fn a_robot_s_parts_plug_into_the_robotics() {
        let robotics = json!({"name": "robotics", "kind": "robotics", "pins": {
            "SCL": "IO8", "SDA": "IO9", "SERVO": "IO11", "NFAULT": "IO12", "BIN1": "IO13", "BIN2": "IO14",
            "AIN2": "IO21", "NSLEEP": "IO19", "AIN1": "IO20"}});
        let left = json!({"name": "left", "kind": "tt_motor", "pins": {"1": "IO20", "2": "IO21"}});
        let lift = json!({"name": "lift", "kind": "sg90", "pins": {"SIG": "IO11"}});
        let laser = json!({"name": "laser", "kind": "vl53l1x", "pins": {"SCL": "IO8", "SDA": "IO9"}});
        let line =
            json!({"name": "line", "kind": "line_sensor", "pins": {"OUT1": "IO16", "OUT2": "IO17", "OUT3": "IO18"}});
        // Whichever is said first.
        for list in [json!([robotics, left, lift, laser, line]), json!([line, laser, lift, left, robotics])] {
            let j3 = plan(&list).unwrap();
            let mut h = heard(&j3);
            h.sort_unstable();
            assert_eq!(h, [11, 19, 20, 21]);
            assert_eq!(sensed(&j3).ranger, Some((8, 9)));
            assert_eq!(sensed(&j3).analog, [16, 17, 18]);
            assert_eq!(wired(&j3).motors[0].inputs, [20, 21]);
            assert_eq!(board_json(&j3)["parts"].as_object().unwrap().len(), 2, "the bridge and the servo are modules");
        }
        let other = json!({"name": "other", "kind": "sg90", "pins": {"SIG": "IO11"}});
        for list in [json!([robotics, lift, other]), json!([lift, robotics, other])] {
            assert!(plan(&list).unwrap_err().contains("already"), "one servo on its connector");
        }
        let button = json!({"name": "b", "kind": "pushbutton", "pins": {"A": "IO20"}});
        assert!(plan(&json!([robotics, button])).is_err());
    }

    #[test]
    fn j3_s_positions_are_kode_sdk_s_gpios() {
        assert_eq!(gpio(1), Some(8));
        assert_eq!(gpio(7), Some(14));
        assert_eq!(gpio(8), Some(21), "EXP8 is GPIO21: the order is the connector's, not the chip's");
        assert_eq!(gpio(13), Some(15));
        assert_eq!(gpio(14), Some(16));
        assert_eq!((gpio(15), gpio(16)), (Some(26), Some(27)), "the magnetic connector's");
        assert_eq!((gpio(0), gpio(17)), (None, None));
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
    fn a_module_turned_round_has_each_line_on_the_one_across() {
        let across: Vec<u8> = (1..=14).map(|p| gpio(super::across(p)).unwrap()).collect();
        assert_eq!(across, [16, 15, 18, 17, 20, 19, 21, 14, 13, 12, 11, 10, 9, 8], "contact n is 21 - n");
        let turned = plan(&json!([
            {"name": "button", "kind": "pushbutton", "pins": {"A": "IO8"}, "turned": true},
            {"name": "knob", "kind": "potentiometer", "pins": {"W": "IO21"}, "turned": true},
            {"name": "line", "kind": "line_sensor", "turned": true, "pins": {"OUT1": "IO16", "OUT2": "IO17", "OUT3": "IO18"}},
        ]))
        .unwrap();
        let button = json!({"parts": {"button": {"module": "pushbutton.wasm", "pins": {"A": 16}}}});
        assert_eq!(board_json(&turned), button, "no voltage where no ADC reaches");
        assert_eq!(turned[1].unread(), [("W", 14)]);
        assert_eq!(turned[2].unread().len(), 3);
        assert!(sensed(&turned).analog.is_empty());
        let again: Vec<Value> = turned.iter().map(Plugged::json).collect();
        assert_eq!(plan(&json!(again)).unwrap(), turned, "a page sends back what it was sent");
        // In its place, taken out and put back the other way.
        let straight = plan(&json!([{"name": "button", "kind": "pushbutton", "pins": {"A": "IO8"}}])).unwrap();
        let steps = hotplug(&straight, &turned[..1], Path::new("/kit")).unwrap();
        assert_eq!(steps, ["part button remove", "part button add /kit/pushbutton.wasm A=16"]);
    }

    #[test]
    fn with_its_3_3_v_off_j3_keeps_what_lives_off_the_rest() {
        let all = plan(&json!([
            {"name": "button", "kind": "pushbutton", "pins": {"A": 6}},
            {"name": "air", "kind": "sht31", "pins": {"SCL": 1, "SDA": 2}},
            {"name": "door", "kind": "sg90", "pins": {"SIG": 3}},
            {"name": "heat", "kind": "ntc_thermistor", "pins": {"OUT": 8}},
        ]))
        .unwrap();
        assert_eq!(
            swaps(&all, &fed(&all, false), Path::new("/kit")).unwrap(),
            ["part air remove", "part heat remove", "part heat add /kit/potentiometer.wasm W=21"]
        );
        assert_eq!(grounded(&all, true), ["part heat input set:position=0"]);
        assert_eq!(fed(&all, true), all);
    }

    #[test]
    fn j3_refuses_what_the_header_cannot_take() {
        let one = |p: Value| plan(&json!([p])).unwrap_err();
        assert!(one(json!({"name": "knob", "kind": "potentiometer", "pins": {"W": 4}})).contains("analog"));
        assert!(one(json!({"name": "x", "kind": "lm75", "pins": {}})).contains("no part"));
        assert!(one(json!({"name": "b", "kind": "pushbutton", "pins": {"A": 17}})).contains("1 to 14"));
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
        let pads = plan(
            &json!([{"name": "a", "kind": "ky040", "pins": {"CLK": "D-", "DT": "IO27", "SW": "IO8"}, "turned": true}]),
        );
        assert_eq!(pads.unwrap()[0].gpios().collect::<Vec<_>>(), [26, 27, 16], "the magnetic connector does not turn");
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
        assert_eq!(sync_kit(&from, &dir).unwrap(), dir);
        assert_eq!(std::fs::read_to_string(dir.join("pushbutton.wasm")).unwrap(), "pushbutton.wasm");
        assert_eq!(std::fs::read_to_string(dir.join("mine.wasm")).unwrap(), "one");
        std::fs::write(from.join("mine/mine.wasm"), "two").unwrap();
        sync_kit(&from, &dir).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("mine.wasm")).unwrap(), "two", "a rebuilt part is taken");
        std::fs::remove_file(from.join("espressif/sg90.wasm")).unwrap();
        assert!(sync_kit(&from, &dir).unwrap_err().contains("sg90.wasm"));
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
