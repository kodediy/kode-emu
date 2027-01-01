//! `kode-emu review`: an app put through a scenario, headless, with a verdict.
//!
//! For apps.kode.diy's review: one emulator per review, kodeOS booted from
//! its own image, the app installed as a person would install it, a
//! scenario played (buttons, taps, console lines, waits, what the console
//! must say, screenshots), and a verdict:
//!
//! ```text
//! <out>/verdict.json   {"ok", "checks": [{"name", "ok", "detail"}],
//!                       "screenshots": [...], "log": "console.log", "duration_s"}
//! <out>/console.log    everything the Kode Dot said
//! <out>/journal.jsonl  what happened (crate::journal)
//! <out>/*.png          the screen, 410x502
//! ```
//!
//! The exit code is 0 when every check passed, 1 when one failed, and 2
//! when the review could not run at all (not an app image, a bad scenario,
//! an out folder it cannot write) - so CI can tell a failing app from a
//! failing review.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{json, Value};
use tokio::sync::Notify;

use crate::bridge::{truthy, Bridge, Config, H, W};
use crate::emu::Launch;
use crate::proto;

/// The review could not run: say why, and exit 2.
#[derive(Debug, PartialEq, Eq)]
pub struct ReviewError(pub String);

impl std::fmt::Display for ReviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

const BUTTONS: [(&str, u8); 7] = [
    ("top", kodedot_chips::BTN_TOP),
    ("bottom", kodedot_chips::BTN_BOT),
    ("bot", kodedot_chips::BTN_BOT),
    ("left", kodedot_chips::BTN_LEFT),
    ("right", kodedot_chips::BTN_RIGHT),
    ("up", kodedot_chips::BTN_UP),
    ("down", kodedot_chips::BTN_DOWN),
];
/// The names of the buttons of @mask.
pub fn button_names(mask: u8) -> Vec<&'static str> {
    BUTTONS.iter().filter(|(name, bit)| mask & bit != 0 && *name != "bot").map(|(name, _)| *name).collect()
}

const SCENARIO_KEYS: [&str; 9] =
    ["timeout_s", "settle_s", "network", "wifi", "sd", "home_reset", "forbid", "steps", "measure"];
/// Each step's kind, in the order a step is recognised by, and the other
/// keys it may have. Any of them may also "say" what it is for, to a person.
const STEP_KEYS: [(&str, &[&str]); 26] = [
    ("wait", &[]),
    ("button", &["hold_ms"]),
    ("tap", &["hold_ms"]),
    ("slide", &["ms", "second"]),
    ("console", &[]),
    ("expect_console", &["timeout_s"]),
    ("screenshot", &[]),
    // What is around the Kode Dot: its table, J3's parts, what is held to it.
    ("expect", &["timeout_s", "for_s"]),
    ("picture", &[]),
    ("part", &["input"]),
    ("hand", &["to_mm", "for_s"]),
    ("put", &["to_mm", "turn_deg"]),
    ("tilt", &[]),
    ("turn", &[]),
    ("battery", &[]),
    ("knock", &["times"]),
    ("walk", &[]),
    ("shake", &[]),
    ("nfc", &[]),
    ("rfid", &[]),
    ("ir", &[]),
    ("usb_c", &[]),
    ("magnet", &[]),
    ("fingers", &[]),
    ("turned", &[]),
    ("memory", &["most_bytes", "timeout_s"]),
];

/// The screen, a byte of red, green and blue a pixel, as a PNG.
pub fn png(fb: &[u8], w: usize, h: usize) -> Vec<u8> {
    use std::io::Write;
    let mut rows = Vec::with_capacity(h * (1 + w * 3));
    for row in fb.chunks_exact(w * 3) {
        rows.push(0); // no filter
        rows.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::new(6));
    z.write_all(&rows).expect("compressing into memory");
    let idat = z.finish().expect("compressing into memory");

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crate::install::crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8 bits, RGB
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &idat);
    chunk(&mut out, b"IEND", &[]);
    out
}

pub fn check_image(image: &[u8]) -> Result<(), ReviewError> {
    if !crate::install::is_app_image(image) {
        return Err(ReviewError("not an ESP-IDF app image (.bin)".into()));
    }
    Ok(())
}

/// A value as Python's str() would show it, near enough: strings bare.
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A scenario's regular expression, as Python's `re` reads it near enough
/// (fancy-regex): lookarounds and backreferences, and a `{` that starts no
/// `{m}`, `{m,}`, `{,n}` or `{m,n}` is a `{`. See the README for the rest.
pub type Pattern = fancy_regex::Regex;

fn pattern(v: &Value) -> Result<(String, Pattern), ReviewError> {
    let not = |why: String| ReviewError(format!("{v} is not a regular expression: {why}"));
    let p = v.as_str().ok_or_else(|| not("not a string".into()))?;
    let re = Pattern::new(p).map_err(|e| not(e.to_string().lines().last().unwrap_or("").trim().to_string()))?;
    Ok((p.to_string(), re))
}

/// A line of the emulator's own (`[INFO  user-net] backend ready`, `[kode-emu] ...`), and not of what runs in it.
fn of_emulator(line: &str) -> bool {
    ["[kode-emu]", "[TRACE ", "[DEBUG ", "[INFO ", "[WARN ", "[ERROR "].iter().any(|s| line.trim_start().starts_with(s))
}

/// Does `re` find something in `line`? A line that takes it past its
/// backtracking limit is a line it did not find anything in.
fn matches(re: &Pattern, line: &str) -> bool {
    re.is_match(line).unwrap_or(false)
}

/// The longest any time in a scenario may be, in seconds: a day.
pub const MAX_S: f64 = 86_400.0;
/// The longest a button may be held, in ms.
pub const MAX_HOLD_MS: f64 = 60_000.0;
/// The longest a screenshot's name may be.
const MAX_NAME: usize = 100;

/// A number of seconds (or ms) from 0 to `max`, or why not.
fn in_range(v: &Value, max: f64, what: &str) -> Result<f64, String> {
    match v.as_f64() {
        Some(x) if x.is_finite() && (0.0..=max).contains(&x) => Ok(x),
        Some(_) => Err(format!("{what} are from 0 to {} ({v})", secs(max))),
        None => Err(format!("{what} are a number ({v})")),
    }
}

/// A place on the screen, [x, y].
fn place(v: &Value) -> Option<[u16; 2]> {
    match v.as_array()?[..] {
        [ref x, ref y] => {
            Some([x.as_u64().filter(|x| *x < W as u64)? as u16, y.as_u64().filter(|y| *y < H as u64)? as u16])
        }
        _ => None,
    }
}

/// A screenshot's name: a file in the out folder, nowhere else.
fn shot_name(v: &Value) -> Result<String, String> {
    let name = text(v);
    let name = [".png", ".jpg"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(&name).to_string();
    let plain = !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.contains(['/', '\\', '\0'])
        && !name.contains("..")
        && name != "."
        && !name.chars().any(char::is_control);
    if plain {
        Ok(name)
    } else {
        Err(format!("a screenshot's name is a plain file name of up to {MAX_NAME} characters, no /, \\ or .. ({v})"))
    }
}

/// One step of a scenario.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(f64),
    Button {
        mask: u8,
        hold_s: f64,
    },
    /// A finger that goes from a place to another, and a second one with it.
    Finger {
        path: [[u16; 2]; 2],
        second: Option<[[u16; 2]; 2]>,
        for_s: f64,
    },
    Console(String),
    ExpectConsole {
        pattern: String,
        timeout_s: f64,
    },
    Screenshot(String),
    /// It is so within `timeout_s`, and stays so for `for_s`.
    Expect {
        what: Expect,
        timeout_s: f64,
        for_s: f64,
    },
    /// The 3D table, as it is drawn.
    Picture(String),
    /// The memory the app asks for is counted from here.
    MemoryMark,
    /// Of what it has asked for since, no more than this is left within `timeout_s`.
    MemoryLeft {
        most: u64,
        timeout_s: f64,
    },
    /// A person's hand on one of J3's parts.
    Part {
        name: String,
        input: String,
    },
    /// A hand takes a body of the table there, and lets it go after `for_s`.
    Hand {
        body: String,
        to_mm: [f64; 3],
        for_s: f64,
    },
    /// A loose thing of the table there at once, still and as it stood at the
    /// start, turned so much; without a height, the one it started at.
    Put {
        body: String,
        to_mm: [f64; 2],
        z_mm: Option<f64>,
        turn_deg: f64,
    },
    /// The Kode Dot held at this pitch and roll, in degrees.
    /// Its pitch, its roll and its heading.
    Tilt([f64; 3]),
    /// Turned every way for so many seconds.
    Turn(f64),
    /// What is set of the battery: the rest stays.
    Battery(Value),
    /// Knocks on it, or steps with it: MOVE's three bytes.
    Move([u8; 3]),
    /// What a page would send as it is: a tag, a card or a remote near it.
    Near(Value),
}

/// Every kind of step, for the guide's test.
#[cfg(test)]
pub fn step_kinds() -> impl Iterator<Item = &'static str> {
    STEP_KEYS.iter().map(|(k, _)| *k)
}

/// What must be so of a body of the table, a servo of it or a part of J3.
#[derive(Clone, Debug, PartialEq)]
pub struct Expect {
    kind: Thing,
    name: String,
    wants: Vec<(String, Want)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Thing {
    Body,
    Servo,
    Motor,
    Part,
    /// Something of the Kode Dot itself: its LED, what is at its antennas...
    Dot,
    /// Two bodies, and how far they are from each other.
    Pair,
}

#[derive(Clone, Debug, PartialEq)]
enum Want {
    /// Above the first, below the second.
    Between(f64, f64),
    /// This very word, or this one among several.
    Is(String),
}

/// What can be asked of a body, of a servo and of a motor: see [`kode_physics::World::state`].
const OF_BODY: [&str; 7] = ["x_mm", "y_mm", "z_mm", "moved_mm", "tilt_deg", "design_tilt_deg", "touches"];
const OF_SERVO: [&str; 5] = ["angle_deg", "sent_deg", "off_deg", "torque_mNm", "overcome_ms"];
const OF_MOTOR: [&str; 4] = ["rpm", "current_mA", "torque_mNm", "stalled_ms"];

/// …and of what the Kode Dot itself has: see [`Bridge::dot_figures`].
const OF_DOT: [(&str, &[&str]); 8] = [
    ("led", &["on", "red_mA", "green_mA", "blue_mA", "most_mA"]),
    ("battery", &["percent", "usb", "temp_c", "mV", "mA", "charging", "five_volts", "usb_mA"]),
    ("haptic", &["on", "V", "mA", "vibration_g", "most_V", "most_g", "buzzes"]),
    ("speaker", &["on", "amplifier", "level_dB", "mW", "most_mW"]),
    ("microphone", &["on", "level_dB"]),
    ("ir", &["sent", "said", "carrier_kHz", "marks", "lasts_ms"]),
    ("nfc", &["says", "uid"]),
    ("rfid", &["says", "uid"]),
];
/// What is no measure: so or not, or a text.
const SAYS: [&str; 9] = ["touches", "on", "amplifier", "usb", "charging", "five_volts", "said", "says", "uid"];

const OF_PAIR: [&str; 2] = ["mm", "closest_mm"];
/// Between the two names of a pair, in one.
const AND: &str = " and ";

impl Expect {
    fn read(v: &Value) -> Result<Expect, String> {
        let mut o = v.as_object().ok_or("\"expect\" is an object")?.clone();
        if let Some(two) = o.get("between") {
            let names: Vec<&str> = two.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let [a, b] = names[..] else { return Err("\"between\" is the names of two bodies".into()) };
            o["between"] = json!([a, b].join(AND));
        }
        let things = [
            ("body", Thing::Body),
            ("servo", Thing::Servo),
            ("motor", Thing::Motor),
            ("part", Thing::Part),
            ("dot", Thing::Dot),
            ("between", Thing::Pair),
        ];
        let named: Vec<_> = things.iter().filter_map(|(k, t)| Some((*k, *t, o.get(*k)?.as_str()?))).collect();
        let [(key, kind, name)] = named[..] else {
            return Err(
                "\"expect\" names one \"body\", \"servo\", \"motor\", \"part\" or \"dot\", or two bodies \"between\""
                    .into(),
            );
        };
        let of_dot = OF_DOT.iter().find(|(n, _)| *n == name).map(|(_, has)| *has);
        if kind == Thing::Dot && of_dot.is_none() {
            let names = OF_DOT.map(|(n, _)| n).join(", ");
            return Err(format!("the \"dot\" itself has {names} to ask for, not {name:?}"));
        }
        let mut wants = vec![];
        for (k, v) in o.iter().filter(|(k, _)| *k != key) {
            let known: &[&str] = match kind {
                Thing::Body => &OF_BODY,
                Thing::Servo => &OF_SERVO,
                Thing::Motor => &OF_MOTOR,
                Thing::Part => &[],
                Thing::Dot => of_dot.unwrap_or_default(),
                Thing::Pair => &OF_PAIR,
            };
            if !known.is_empty() && !known.contains(&k.as_str()) {
                return Err(format!("a {key} has no {k:?} ({})", known.join(", ")));
            }
            let want = match v {
                Value::Object(r)
                    if !r.is_empty()
                        && r.iter().all(|(k, v)| matches!(k.as_str(), "above" | "below") && v.is_number()) =>
                {
                    let at = |k: &str, none: f64| r.get(k).and_then(Value::as_f64).unwrap_or(none);
                    Want::Between(at("above", f64::NEG_INFINITY), at("below", f64::INFINITY))
                }
                Value::Object(_) | Value::Array(_) | Value::Null => {
                    return Err(format!("{k:?} is a value, or {{\"above\": .., \"below\": ..}} with numbers ({v})"))
                }
                v if kind != Thing::Part && !SAYS.contains(&k.as_str()) => {
                    return Err(format!("{k:?} is a measure: {{\"above\": .., \"below\": ..}}, not {v}"))
                }
                v => Want::Is(text(v)),
            };
            wants.push((k.clone(), want));
        }
        if wants.is_empty() {
            return Err(format!("\"expect\" says nothing of the {key} {name}"));
        }
        Ok(Expect { kind, name: name.into(), wants })
    }

    /// What this kind of thing is called, of all that there are in @how.
    fn among(&self, how: &Value) -> Result<Value, String> {
        if self.kind == Thing::Pair {
            fn of(n: &Value) -> [&str; 2] {
                [&n["between"][0], &n["between"][1]].map(|v| v.as_str().unwrap_or(""))
            }
            let all = how["table"]["nearest"].as_array().map(Vec::as_slice).unwrap_or_default();
            let it = all.iter().find(|n| of(n).join(AND) == self.name || [of(n)[1], of(n)[0]].join(AND) == self.name);
            return it.cloned().ok_or_else(|| {
                let names: Vec<String> = all.iter().map(|n| of(n).join(AND)).collect();
                format!("how far it is from {} is not known: only between things that can move, by what carries them all ({})", self.name, names.join(", "))
            });
        }
        let (all, what) = match self.kind {
            Thing::Body => (&how["table"]["bodies"], "body of the table"),
            Thing::Servo => (&how["table"]["servos"], "servo of the table"),
            Thing::Motor => (&how["table"]["motors"], "motor of the table"),
            Thing::Part => (&how["parts"], "part on J3"),
            Thing::Dot => (&how["dot"], "part of the Kode Dot"),
            Thing::Pair => unreachable!("found above"),
        };
        // J3 has a part by its id with no hyphens (servo-door is servo_door): either is it.
        let bare = |name: &str| name.replace('-', "_");
        let near = || all.as_object()?.iter().find(|(k, _)| bare(k) == bare(&self.name)).map(|(_, v)| v);
        all.get(&self.name).or_else(near).cloned().ok_or_else(|| {
            let names: Vec<&str> = all.as_object().into_iter().flatten().map(|(k, _)| k.as_str()).collect();
            let names = if names.is_empty() { "there is none".into() } else { names.join(", ") };
            format!("there is no {what} called {:?} ({names})", self.name)
        })
    }

    /// Is it so of @it? And how it is, to say.
    fn met(&self, it: &Value) -> (bool, String) {
        let mut said = vec![];
        let mut ok = true;
        for (k, want) in &self.wants {
            let is = match (self.kind, k.as_str()) {
                (Thing::Body, "x_mm") => it["at_mm"][0].clone(),
                (Thing::Body, "y_mm") => it["at_mm"][1].clone(),
                (Thing::Body, "z_mm") => it["at_mm"][2].clone(),
                (Thing::Servo, "off_deg") => match (it["sent_deg"].as_f64(), it["angle_deg"].as_f64()) {
                    (Some(a), Some(b)) => json!(((a - b).abs() * 100.0).round() / 100.0),
                    _ => Value::Null,
                },
                (Thing::Servo, "torque_mNm") => json!(it[k].as_f64().map(f64::abs)),
                (Thing::Servo, "overcome_ms") | (Thing::Motor, "stalled_ms") => it["so_far"][k].clone(),
                (Thing::Part, _) => it["shows"][k].clone(),
                _ => it[k].clone(),
            };
            let (good, wanted) = match want {
                Want::Between(a, b) => {
                    // A part's figures come as text.
                    let v = is.as_f64().or_else(|| is.as_str()?.trim().parse().ok());
                    let wanted = match (a.is_finite(), b.is_finite()) {
                        (true, true) => format!("between {a} and {b}"),
                        (true, false) => format!("above {a}"),
                        _ => format!("below {b}"),
                    };
                    (v.is_some_and(|v| v > *a && v < *b), wanted)
                }
                Want::Is(w) => match &is {
                    Value::Array(all) => (all.iter().any(|v| v == w), format!("{w} among them")),
                    v => (!v.is_null() && text(v) == *w, w.clone()),
                },
            };
            ok &= good;
            let is = if is.is_null() { "not known".into() } else { text(&is) };
            said.push(if good { format!("{k} is {is}") } else { format!("{k} is {is}, wanted {wanted}") });
        }
        (ok, format!("{}: {}", self.name, said.join("; ")))
    }
}

/// How often its pose is told while it is turned.
const TURN_S: f64 = 0.03;
/// How fast it turns to a new way, in degrees a second.
const TURN_DPS: f64 = 120.0;

/// Something of the world - to the east, to the north and up - in the axes of
/// a Kode Dot at a pitch, a roll and a heading, clockwise from north, in degrees.
fn in_its_axes([e, n, u]: [f64; 3], way: [f64; 3]) -> [f64; 3] {
    let [p, r, h] = way.map(f64::to_radians);
    let (x, n) = (h.cos() * e - h.sin() * n, h.sin() * e + h.cos() * n);
    let (y, z) = (p.cos() * n + p.sin() * u, -p.sin() * n + p.cos() * u);
    [r.cos() * x - r.sin() * z, y, r.sin() * x + r.cos() * z]
}

/// How it turns from one way to another in @dt seconds, in degrees a second round its own axes.
fn spin(from: [f64; 3], to: [f64; 3], dt: f64) -> [f64; 3] {
    // What stands still in the world goes the other way round in its axes.
    let world = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut w = [0.0; 3];
    for v in world {
        let (a, b) = (in_its_axes(v, from), in_its_axes(v, to));
        for (i, w) in w.iter_mut().enumerate() {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            *w -= (a[j] * b[k] - a[k] * b[j]) / 2.0;
        }
    }
    w.map(|v| (v / dt).to_degrees())
}

/// MOTION's ten numbers for a Kode Dot at a pitch, a roll and a heading, in
/// degrees, that turns at @spin degrees a second: as ui/link.js works them out.
fn tilted(way: [f64; 3], spin: [f64; 3]) -> Vec<u8> {
    let field = in_its_axes([0.0, 250.0, -380.0], way);
    let all = [in_its_axes([0.0, 0.0, 1000.0], way), spin.map(|v| v * 1000.0), field];
    all.concat().into_iter().chain([250.0]).flat_map(|v| (v.round() as i32).to_le_bytes()).collect()
}

/// A scenario with its defaults.
#[derive(Clone, Debug)]
pub struct Scenario {
    pub timeout_s: f64,
    pub settle_s: f64,
    /// "none": nothing out but DNS; "internet".
    pub network: String,
    pub wifi: bool,
    pub sd: bool,
    /// Reset at the end, as a person leaves an app, and see kodeOS boot.
    pub home_reset: bool,
    /// Each pattern, and what it says.
    pub forbid: Vec<(String, Pattern)>,
    pub steps: Vec<Step>,
    /// Say what the processor's time goes in while they are played.
    pub measure: bool,
    /// The same steps as they were written, for who watches.
    pub written: Vec<Value>,
}

impl Scenario {
    fn counts_memory(&self) -> bool {
        self.steps.contains(&Step::MemoryMark)
    }
}

/// The scenario with its defaults, or what is wrong with it.
pub fn check_scenario(s: &Value) -> Result<Scenario, ReviewError> {
    let err = |m: String| Err(ReviewError(m));
    let Some(s) = s.as_object() else {
        return err("the scenario is a JSON object".into());
    };
    let mut unknown: Vec<&str> = s.keys().map(String::as_str).filter(|k| !SCENARIO_KEYS.contains(k)).collect();
    if !unknown.is_empty() {
        unknown.sort();
        return err(format!("the scenario has keys it does not know: {}", unknown.join(", ")));
    }
    let seconds = |k: &str, default: f64| match s.get(k) {
        None => Ok(default),
        Some(v) if v.is_number() => in_range(v, MAX_S, &format!("\"{k}\"'s seconds")).map_err(ReviewError),
        Some(v) => Err(ReviewError(format!("\"{k}\" is a number of seconds ({v})"))),
    };
    let flag = |k: &str| s.get(k).is_none_or(truthy);
    let network = match s.get("network") {
        None => "none".to_string(),
        Some(Value::String(n)) if n == "none" || n == "internet" => n.clone(),
        Some(_) => return err("\"network\" is \"none\" or \"internet\"".into()),
    };
    let list = |k: &str| match s.get(k) {
        None => Ok(vec![]),
        Some(Value::Array(a)) => Ok(a.clone()),
        Some(v) => Err(ReviewError(format!("\"{k}\" is a list ({v})"))),
    };
    let kinds: Vec<&str> = STEP_KEYS.iter().map(|(k, _)| *k).collect();
    let mut steps = vec![];
    let written = list("steps")?;
    for (i, step) in written.iter().enumerate() {
        let n = i + 1;
        let o = step.as_object();
        let kind = STEP_KEYS.iter().find(|(k, _)| o.is_some_and(|o| o.contains_key(*k)));
        let Some((kind, _)) = kind.filter(|(k, others)| {
            o.unwrap().keys().all(|key| key == k || key == "say" || others.contains(&key.as_str()))
        }) else {
            return err(format!("step {n} is not one of: {} ({step})", kinds.join(", ")));
        };
        let o = o.unwrap();
        let v = &o[*kind];
        let number = |v: &Value| in_range(v, MAX_S, "seconds").map_err(|e| ReviewError(format!("step {n}: {e}")));
        let held = |key: &str, or: f64| match o.get(key) {
            None => Ok(or / 1000.0),
            Some(h) => match in_range(h, MAX_HOLD_MS, key) {
                Ok(ms) => Ok(ms / 1000.0),
                Err(e) => Err(ReviewError(format!("step {n}: {e}"))),
            },
        };
        steps.push(match *kind {
            "wait" => Step::Wait(number(v)?),
            "button" => {
                let Some(&(_, mask)) = BUTTONS.iter().find(|(name, _)| v.as_str() == Some(*name)) else {
                    let names: Vec<&str> = BUTTONS.iter().map(|(b, _)| *b).collect();
                    return err(format!("step {n}: no button {v} ({})", names.join(", ")));
                };
                Step::Button { mask, hold_s: held("hold_ms", 150.0)? }
            }
            "tap" => {
                let Some(at) = place(v) else {
                    return err(format!("step {n}: a tap is [x, y] on the {W}x{H} screen"));
                };
                Step::Finger { path: [at, at], second: None, for_s: held("hold_ms", 100.0)? }
            }
            "slide" => {
                let path = |v: &Value| match v.as_array().map(Vec::as_slice) {
                    Some([from, to]) => Some([place(from)?, place(to)?]),
                    _ => None,
                };
                let (Some(first), second) = (path(v), o.get("second").map(path)) else {
                    return err(format!("step {n}: a slide is [[x, y], [x, y]] on the {W}x{H} screen, from and to"));
                };
                if second == Some(None) {
                    return err(format!("step {n}: the \"second\" finger is [[x, y], [x, y]] too"));
                }
                Step::Finger { path: first, second: second.flatten(), for_s: held("ms", 300.0)? }
            }
            "console" => Step::Console(text(v)),
            "expect_console" => {
                let timeout_s = match o.get("timeout_s") {
                    None => 10.0,
                    Some(t) => number(t)?,
                };
                Step::ExpectConsole { pattern: pattern(v)?.0, timeout_s }
            }
            "screenshot" => Step::Screenshot(shot_name(v).map_err(|e| ReviewError(format!("step {n}: {e}")))?),
            "picture" => Step::Picture(shot_name(v).map_err(|e| ReviewError(format!("step {n}: {e}")))?),
            "expect" => Step::Expect {
                what: Expect::read(v).map_err(|e| ReviewError(format!("step {n}: {e}")))?,
                timeout_s: o.get("timeout_s").map_or(Ok(10.0), number)?,
                for_s: o.get("for_s").map_or(Ok(0.0), number)?,
            },
            "part" => match (v.as_str(), o.get("input").and_then(Value::as_str)) {
                (Some(name), Some(input)) => Step::Part { name: name.into(), input: input.into() },
                _ => return err(format!("step {n}: a part's step has its name and an \"input\"")),
            },
            "hand" => {
                let to: Vec<f64> =
                    o.get("to_mm").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64).collect();
                match (v.as_str(), &to[..]) {
                    (Some(body), &[x, y, z]) => Step::Hand {
                        body: body.into(),
                        to_mm: [x, y, z],
                        for_s: o.get("for_s").map_or(Ok(1.0), number)?,
                    },
                    _ => return err(format!("step {n}: a hand takes a body, by its name, \"to_mm\": [x, y, z]")),
                }
            }
            "put" => {
                let to: Vec<f64> =
                    o.get("to_mm").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64).collect();
                let turn_deg = match o.get("turn_deg") {
                    None => 0.0,
                    Some(t) => t.as_f64().ok_or_else(|| ReviewError(format!("step {n}: turn_deg is a number")))?,
                };
                match (v.as_str(), &to[..]) {
                    (Some(body), &[x, y, ref z @ ..]) if z.len() < 2 => {
                        Step::Put { body: body.into(), to_mm: [x, y], z_mm: z.first().copied(), turn_deg }
                    }
                    _ => {
                        return err(format!(
                            "step {n}: what is put is a body, by its name, \"to_mm\": [x, y] or [x, y, z]"
                        ))
                    }
                }
            }
            "tilt" => {
                let at: Vec<f64> = v.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
                match at[..] {
                    [pitch, roll] => Step::Tilt([pitch, roll, 0.0]),
                    [pitch, roll, heading] => Step::Tilt([pitch, roll, heading]),
                    _ => {
                        return err(format!("step {n}: a tilt is [pitch, roll] or [pitch, roll, heading], in degrees"))
                    }
                }
            }
            "turn" => match v.as_f64() {
                Some(s) if s > 0.0 && s <= 120.0 => Step::Turn(s),
                _ => return err(format!("step {n}: it is turned for up to 120 seconds")),
            },
            "battery" => {
                let known = |(k, v): (&String, &Value)| match k.as_str() {
                    "percent" => v.as_u64().is_some_and(|p| p <= 100),
                    "usb" => v.is_boolean(),
                    "temp_c" => v.as_i64().is_some_and(|t| (-40..=85).contains(&t)),
                    _ => false,
                };
                match v.as_object() {
                    Some(b) if !b.is_empty() && b.iter().all(known) => Step::Battery(v.clone()),
                    _ => {
                        return err(format!(
                            "step {n}: a battery has its \"percent\" (0 to 100), its \"usb\" cable (true or false) or its \"temp_c\" (-40 to 85)"
                        ))
                    }
                }
            }
            "knock" => {
                let side = kodedot_chips::SIDES.iter().position(|(name, ..)| Some(*name) == v.as_str());
                let times = o.get("times").map_or(Some(1), Value::as_u64).filter(|n| (1..=10).contains(n));
                match (side, times) {
                    (Some(side), Some(times)) => Step::Move([0, side as u8, times as u8]),
                    _ => {
                        return err(format!(
                            "step {n}: a knock is on its \"glass\", \"back\", \"left\", \"right\", \"top\" or \"bottom\", 1 to 10 \"times\""
                        ))
                    }
                }
            }
            "walk" => match v.as_u64() {
                Some(steps @ 1..=200) => Step::Move([1, 0, steps as u8]),
                _ => return err(format!("step {n}: a walk is how many steps, 1 to 200")),
            },
            "shake" => match v.as_f64() {
                Some(s) if (0.1..=20.0).contains(&s) => Step::Move([2, 0, (s * 10.0).round() as u8]),
                _ => return err(format!("step {n}: a shake is how many seconds, 0.1 to 20")),
            },
            "ir" => {
                crate::ir::asked(v).map_err(|e| ReviewError(format!("step {n}: {e}")))?;
                Step::Near(json!({ "ir": v }))
            }
            "fingers" => {
                crate::touch_pads::channels(v).map_err(|e| ReviewError(format!("step {n}: {e}")))?;
                Step::Near(json!({ "fingers": v }))
            }
            "turned" => match v {
                Value::Bool(_) => Step::Near(json!({ "turned": v })),
                _ => return err(format!("step {n}: the module on J3 is \"turned\" round, true or false")),
            },
            "memory" => match v.as_str() {
                Some("mark") if o.keys().all(|k| k == "memory" || k == "say") => Step::MemoryMark,
                Some("left") if !steps.contains(&Step::MemoryMark) => {
                    return err(format!(
                        "step {n}: what is left is counted from a step {{\"memory\": \"mark\"}} before it"
                    ))
                }
                Some("left") => Step::MemoryLeft {
                    most: match o.get("most_bytes") {
                        None => 0,
                        Some(m) => {
                            m.as_u64().ok_or_else(|| ReviewError(format!("step {n}: most_bytes is a number")))?
                        }
                    },
                    timeout_s: o.get("timeout_s").map_or(Ok(5.0), number)?,
                },
                _ => return err(format!("step {n}: the memory's step is \"mark\" or \"left\" ({step})")),
            },
            near => {
                if near == "nfc" || near == "rfid" {
                    let held = kodedot_board::near::Held::default().hold(near, v);
                    held.map_err(|e| ReviewError(format!("step {n}: {e}")))?;
                }
                Step::Near(json!({ near: v }))
            }
        });
    }
    let forbid = list("forbid")?.iter().map(pattern).collect::<Result<Vec<_>, _>>()?;
    Ok(Scenario {
        timeout_s: seconds("timeout_s", 300.0)?,
        settle_s: seconds("settle_s", 5.0)?,
        network,
        wifi: flag("wifi"),
        sd: flag("sd"),
        home_reset: flag("home_reset"),
        forbid,
        measure: s.get("measure").is_some_and(truthy),
        steps,
        written,
    })
}

// ---- the run ----------------------------------------------------------------

/// The project name [`PROJECT`] found in `line`, from whichever of its forms.
fn project_of(re: &Regex, line: &str) -> Option<String> {
    let c = re.captures(line)?;
    (1..c.len()).find_map(|i| c.get(i)).map(|m| m.as_str().to_string())
}

/// The program that says on @line that it starts, by its name.
pub fn project_in(line: &str) -> Option<String> {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    project_of(RE.get_or_init(|| Regex::new(PROJECT).unwrap()), line)
}

/// What a crash looks like on the console: a panic, a watchdog, an abort, a
/// failed assert, QP's error handler.
const CRASH: &str =
    r"task_wdt|Guru Meditation|abort\(\)|Firmware abort|assertion|assert failed|Q_onError|failed assert";
/// The firmware a boot runs, by its project name, in whichever line says it
/// first: ESP-IDF's app_init (at info level, which KodeOS keeps quiet),
/// kode-sdk's boot line ("kode kodeos 0.1.1 (...), the OS" / "kode audio 1
/// (...), an app"), or esp-emu's loader ("App kodeos 0.1.1 from flash").
const PROJECT: &str =
    r"Project name:\s+(\S+)|\bkode (\S+) \S+ \(.*\), (?:the OS|an app)|\bApp (\S+) \S+ from flash offset";
pub const KODEOS: &str = "kodeos";
/// kodeOS up and answering its console.
const BOOT_S: f64 = 60.0;
/// The app booted after its install.
const START_S: f64 = 60.0;
/// Seconds as Python's `{t:g}` shows them, near enough: 10, 1.5.
fn secs(t: f64) -> String {
    if t.fract() == 0.0 && t.abs() < 1e15 {
        format!("{}", t as i64)
    } else {
        format!("{t}")
    }
}

/// `s` seconds, the longest a Duration holds if more, none if negative.
fn duration(s: f64) -> Duration {
    Duration::try_from_secs_f64(s.max(0.0)).unwrap_or(Duration::MAX)
}

/// `s` seconds from now - or as far on as the clock goes.
fn after(s: f64) -> Instant {
    let now = Instant::now();
    now.checked_add(duration(s)).or_else(|| now.checked_add(Duration::from_secs(100 * 365 * 86_400))).unwrap_or(now)
}

fn sleep(s: f64) -> tokio::time::Sleep {
    tokio::time::sleep(duration(s))
}

/// How much longer than its own time a hold may take on the wall when the
/// firmware's clock does not reach it (a chip that stopped).
const HOLD_SLACK: Duration = Duration::from_secs(30);

/// `d` on the firmware's clock - `clock`, its emulated nanoseconds, which a
/// slow Mac runs slower than the wall's - or on the wall's, without one.
/// Never more than `slack` past `d` on the wall.
async fn hold(clock: &(dyn Fn() -> Option<u64> + Sync), d: Duration, slack: Duration) {
    if clock().is_none() {
        tokio::time::sleep(d).await;
        return;
    }
    let mut ran = Ran::new(clock);
    while !ran.past(d, slack) && clock().is_some() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The firmware's clock going back by no more than this is no reset, ns.
const OUT_OF_ORDER_NS: u64 = 50_000_000;

/// How long the firmware's clock has run since this was made; the wall's,
/// where there is none. The clock starts again at a chip reset (kodeOS going
/// home reboots): what it ran is summed, step by step, a step back counting
/// from where it went.
struct Ran<'a> {
    clock: &'a (dyn Fn() -> Option<u64> + Sync),
    last: Option<u64>,
    ran: u64,
    since: Instant,
}

impl Ran<'_> {
    fn new(clock: &(dyn Fn() -> Option<u64> + Sync)) -> Ran<'_> {
        Ran { clock, last: clock(), ran: 0, since: Instant::now() }
    }

    fn so_far(&mut self) -> Duration {
        let Some(last) = self.last else { return self.since.elapsed() };
        if let Some(now) = (self.clock)() {
            // Two messages may come in the wrong order, a moment apart: the
            // time stands still until the later one's. Only a reset goes back more.
            if now >= last {
                self.ran = self.ran.saturating_add(now - last);
                self.last = Some(now);
            } else if last - now > OUT_OF_ORDER_NS {
                self.ran = self.ran.saturating_add(now);
                self.last = Some(now);
            }
        }
        Duration::from_nanos(self.ran)
    }

    /// Has it run for `d`? Or has the wall's gone `slack` past it?
    fn past(&mut self, d: Duration, slack: Duration) -> bool {
        self.so_far() >= d || self.since.elapsed() >= d.saturating_add(slack)
    }
}

/// [`HOLD_SLACK`], and more for a long wait: an emulator at a fifth of the
/// board's pace still gets there.
fn slack(s: f64) -> Duration {
    HOLD_SLACK.saturating_add(duration(4.0 * s))
}

/// The Kode Dot's emulated time, in ns, for holds the firmware sees as long
/// as they are meant (kodeOS's 600 ms home hold, a scenario's hold_ms).
///
/// None before the chips have heard from the emulator: then the wall's.
fn sim_now(bridge: &Bridge) -> Option<u64> {
    bridge.sim_time_ns().filter(|&t| t > 0)
}

/// A review's own folder (its flash, its card): gone when this is dropped,
/// however the review ends.
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(path: PathBuf) -> std::io::Result<TempDir> {
        std::fs::create_dir_all(&path)?;
        Ok(TempDir(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// SIGTERM (a CI's timeout), SIGINT (Ctrl-C) or SIGHUP (a closed terminal),
/// listened for from the moment this is called: the one that came.
fn stop_signal() -> impl std::future::Future<Output = i32> {
    use tokio::signal::unix::{signal, SignalKind};
    let kinds = [
        (SignalKind::terminate(), libc::SIGTERM),
        (SignalKind::interrupt(), libc::SIGINT),
        (SignalKind::hangup(), libc::SIGHUP),
    ];
    let mut signals: Vec<_> = kinds.into_iter().filter_map(|(k, n)| signal(k).ok().map(|s| (s, n))).collect();
    async move {
        if signals.is_empty() {
            return std::future::pending().await;
        }
        let each = signals.iter_mut().map(|(s, n)| {
            let n = *n;
            Box::pin(async move {
                s.recv().await;
                n
            })
        });
        futures_util::future::select_all(each).await.0
    }
}

struct Run {
    bridge: Arc<Bridge>,
    out: PathBuf,
    /// Everything the Kode Dot said, with when (seconds since the start).
    lines: Arc<Mutex<Vec<(f64, String)>>>,
    news: Arc<Notify>,
    checks: Vec<Value>,
    shots: Vec<String>,
    project: Regex,
    /// From which line of the console on the app may start.
    asked: usize,
    /// How many steps were played to their end.
    played: usize,
    /// From when to when they were, in the emulator's ns.
    during: Option<(u64, u64)>,
    /// Its pitch, its roll and its heading, as the steps left them.
    way: [f64; 3],
}

impl Run {
    fn new(bridge: Arc<Bridge>, out: &Path) -> Run {
        Run {
            bridge,
            out: out.to_path_buf(),
            lines: Arc::default(),
            news: Arc::new(Notify::new()),
            checks: vec![],
            shots: vec![],
            project: Regex::new(PROJECT).unwrap(),
            asked: 0,
            played: 0,
            during: None,
            way: [0.0; 3],
        }
    }

    fn check(&mut self, name: &str, ok: bool, detail: &str) -> bool {
        self.checks.push(json!({"name": name, "ok": ok, "detail": detail}));
        ok
    }

    fn running(&self) -> bool {
        self.bridge.state().0 == "running"
    }

    fn said(&self) -> usize {
        self.lines.lock().unwrap().len()
    }

    fn shoot(&mut self, name: &str) {
        let file = format!("{name}.png");
        if let Err(e) = std::fs::write(self.out.join(&file), png(&self.bridge.framebuffer(), W, H)) {
            eprintln!("kode-emu review: could not write {}: {e}", self.out.join(&file).display());
            return;
        }
        if !self.shots.contains(&file) {
            self.shots.push(file);
        }
    }

    /// What `pred` makes of the first line from `since` on that it likes, or
    /// None by `timeout` or when the Kode Dot stops.
    async fn until(&self, pred: impl Fn(&str) -> Option<String>, timeout: f64, since: usize) -> Option<String> {
        let end = after(timeout);
        let mut seen = since;
        loop {
            let fresh: Vec<String> = {
                let lines = self.lines.lock().unwrap();
                lines.get(seen..).map(|l| l.iter().map(|(_, s)| s.clone()).collect()).unwrap_or_default()
            };
            for line in fresh {
                seen += 1;
                if let Some(got) = pred(&line) {
                    return Some(got);
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || !self.running() {
                return None;
            }
            let _ = tokio::time::timeout(left.min(Duration::from_millis(500)), self.news.notified()).await;
        }
    }

    /// Has the screen something on it, by `timeout`?
    async fn drawn(&self, timeout: f64) -> bool {
        let end = after(timeout);
        while self.bridge.framebuffer().iter().all(|&b| b == 0) {
            if Instant::now() > end || !self.running() {
                return false;
            }
            sleep(0.2).await;
        }
        true
    }

    /// Held for `s` as the firmware counts time (see [`sim_now`]).
    async fn held(&self, s: f64) {
        let b = self.bridge.clone();
        hold(&move || sim_now(&b), duration(s), slack(s)).await;
    }

    /// It turns from how it is held to @to, as a hand would: a compass that
    /// saw it jump there, with no turn felt, would take it for a magnet.
    async fn turned_to(&mut self, to: [f64; 3]) {
        let from = self.way;
        let by = [0, 1, 2].map(|i| (to[i] - from[i] + 180.0).rem_euclid(360.0) - 180.0);
        let lasts = by.iter().fold(0.0, |m: f64, v| m.max(v.abs())) / TURN_DPS;
        let way = |t: f64| [0, 1, 2].map(|i| from[i] + by[i] * t / lasts);
        for i in 0..(lasts / TURN_S) as u32 {
            let t = f64::from(i) * TURN_S;
            let spin = spin(way(t), way(t + 0.001), 0.001);
            self.bridge.from_page(proto::MOTION, &tilted(way(t), spin)).await;
            self.held(TURN_S).await;
        }
        self.bridge.from_page(proto::MOTION, &tilted(to, [0.0; 3])).await;
        self.way = to;
    }

    async fn buttons(&self, mask: u8, hold_s: f64) {
        self.bridge.from_page(proto::BUTTONS, &[mask]).await;
        self.held(hold_s).await;
        self.bridge.from_page(proto::BUTTONS, &[0]).await;
    }

    /// A finger, or two, from one place to another in @for_s.
    async fn finger(&self, path: [[u16; 2]; 2], second: Option<[[u16; 2]; 2]>, for_s: f64) {
        const EACH_S: f64 = 0.01;
        let at = |[from, to]: [[u16; 2]; 2], part: f64| {
            [0, 1].map(|i| (from[i] as f64 + (to[i] as f64 - from[i] as f64) * part).round() as u16)
        };
        let touch = |down: u8, part: f64| {
            let places = [Some(path), second].into_iter().flatten().flat_map(|p| at(p, part));
            [down].into_iter().chain(places.flat_map(u16::to_le_bytes)).collect::<Vec<u8>>()
        };
        let still = [Some(path), second].into_iter().flatten().all(|[from, to]| from == to);
        self.bridge.from_page(proto::TOUCH, &touch(1, 0.0)).await;
        if still {
            self.held(for_s).await;
        } else {
            let steps = (for_s / EACH_S).ceil().max(1.0);
            for n in 1..=steps as u32 {
                self.held(for_s / steps).await;
                self.bridge.from_page(proto::TOUCH, &touch(1, n as f64 / steps)).await;
            }
            // Seen there before it goes.
            self.held(2.0 * EACH_S).await;
        }
        self.bridge.from_page(proto::TOUCH, &touch(0, 1.0)).await;
    }

    /// The scenario's steps, and from when to when they were played.
    async fn steps(&mut self, s: &Scenario) -> bool {
        let from = sim_now(&self.bridge);
        self.during = from.map(|f| (f, f));
        let ok = self.each_step(s).await;
        self.ended();
        ok
    }

    /// The steps end here, if they were cut short.
    fn ended(&mut self) {
        if let (Some(d), Some(now)) = (&mut self.during, self.bridge.last_ns()) {
            d.1 = d.1.max(now);
        }
    }

    /// What the processor's time went in during the steps, out of @trace, that
    /// ends at @stopped. Its functions, only if nothing ran before the app:
    /// what did would be counted as the app's.
    fn processor(&self, trace: &Path, stopped: Option<u64>, alone: bool) -> Value {
        let read = || {
            let (from, to) = self.during?;
            let before_end = |t: u64| stopped.unwrap_or(to).saturating_sub(t) as f64 / 1000.0;
            crate::measure::processor(&std::fs::read(trace).ok()?, before_end(from), before_end(to))
        };
        match read() {
            Some(mut is) if !alone => {
                is.as_object_mut().map(|is| is.remove("functions"));
                is
            }
            Some(is) => is,
            None => json!({"wrong": "the emulator did not leave its measures"}),
        }
    }

    /// The scenario's steps, one after another; false once one fails, or the
    /// Kode Dot stops. Whoever has the page open sees each as it goes.
    async fn each_step(&mut self, s: &Scenario) -> bool {
        for (i, step) in s.steps.iter().enumerate() {
            if !self.running() {
                return false;
            }
            let of = s.steps.len();
            self.tell(json!({"step": i, "of": of, "is": s.written[i], "ok": null}));
            let ok = self.step(step).await;
            self.tell(json!({"step": i, "of": of, "is": s.written[i], "ok": ok}));
            if !ok {
                return false;
            }
            self.played = i + 1;
        }
        true
    }

    fn tell(&self, how: Value) {
        self.bridge.note("step", how.clone());
        self.bridge.broadcast(json!({"try": how}));
    }

    async fn step(&mut self, step: &Step) -> bool {
        let b = self.bridge.clone();
        match step {
            Step::Wait(t) => self.held(*t).await,
            Step::Button { mask, hold_s } => self.buttons(*mask, *hold_s).await,
            Step::Finger { path, second, for_s } => self.finger(*path, *second, *for_s).await,
            Step::Console(line) => b.console_in(line),
            Step::ExpectConsole { pattern, timeout_s } => {
                let re = Pattern::new(pattern).expect("checked with the scenario");
                // said at any time so far
                let got = self.said_in(&re, *timeout_s).await;
                let detail = got.clone().unwrap_or_else(|| format!("not said within {}s", secs(*timeout_s)));
                return self.check(&format!("expect_console: {pattern}"), got.is_some(), &detail);
            }
            Step::Screenshot(name) => self.shoot(name),
            Step::Expect { what, timeout_s, for_s } => {
                let (ok, detail) = self.expected(what, *timeout_s, *for_s).await;
                return self.check(&format!("expect: {}", what.name), ok, &detail);
            }
            Step::Picture(name) => {
                let file = format!("{name}.jpg");
                let drawn = match b.picture_of_table().await {
                    Ok(p) => std::fs::write(self.out.join(&file), p).map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                };
                match drawn {
                    Ok(()) if !self.shots.contains(&file) => self.shots.push(file),
                    Ok(()) => {}
                    Err(e) => return self.check(&format!("picture: {name}"), false, &e),
                }
            }
            Step::Part { name, input } => {
                if let Err(e) = b.part_do(name, input).await {
                    let detail = format!("{e} (on J3: {})", b.part_names().join(", "));
                    return self.check(&format!("part: {name}"), false, &detail);
                }
            }
            Step::Hand { body, to_mm, for_s } => {
                if !b.table().is_some_and(|t| t.take(body, to_mm.map(|v| v / 1000.0))) {
                    return self.check(&format!("hand: {body}"), false, "there is no such thing on the table to take");
                }
                self.held(*for_s).await;
                if let Some(t) = b.table() {
                    t.let_go();
                }
            }
            Step::Put { body, to_mm, z_mm, turn_deg } => {
                let at = to_mm.map(|v| v / 1000.0);
                let put = match b.table() {
                    Some(t) => t.put(body, at, z_mm.map(|z| z / 1000.0), turn_deg.to_radians()).await,
                    None => false,
                };
                if !put {
                    return self.check(&format!("put: {body}"), false, "there is no such loose thing on the table");
                }
            }
            Step::MemoryMark => {
                if let Err(e) = b.memory_mark().await {
                    return self.check("memory: mark", false, &e);
                }
            }
            Step::MemoryLeft { most, timeout_s } => {
                let (ok, detail) = self.memory_left(*most, *timeout_s).await;
                return self.check("memory: left", ok, &detail);
            }
            Step::Tilt(way) => self.turned_to(*way).await,
            Step::Turn(seconds) => {
                // Round its three axes, each at a pace of its own, some 100 degrees a second in all.
                let way = |t: f64| [80.0 * t, 55.0 * t, 20.0 * t];
                self.turned_to(way(0.0)).await;
                for i in 0..(seconds / TURN_S).ceil() as u32 {
                    let t = f64::from(i) * TURN_S;
                    let spin = spin(way(t), way(t + 0.001), 0.001);
                    b.from_page(proto::MOTION, &tilted(way(t), spin)).await;
                    self.held(TURN_S).await;
                }
                self.way = way(*seconds);
                self.turned_to([0.0; 3]).await;
            }
            Step::Battery(what) => {
                let is = b.battery();
                let now = |k: &str| if what[k].is_null() { &is[k] } else { &what[k] };
                let temp = now("temp_c").as_i64().unwrap_or(25) as i8;
                let set = [now("percent").as_u64().unwrap_or(0) as u8, (now("usb") == true) as u8, temp as u8];
                b.from_page(proto::BATTERY, &set).await;
            }
            Step::Move(what) => b.from_page(proto::MOVE, what).await,
            Step::Near(what) => b.from_page_json(what).await,
        }
        true
    }

    /// Has the app given back all but @most of the memory it has asked for
    /// since the mark, within `timeout_s`? What is left, and who asked for it.
    async fn memory_left(&self, most: u64, timeout_s: f64) -> (bool, String) {
        let b = self.bridge.clone();
        let clock = move || sim_now(&b);
        let mut ran = Ran::new(&clock);
        loop {
            let over = ran.past(duration(timeout_s), slack(timeout_s));
            let (bytes, blocks, places) = match self.bridge.memory_left().await {
                Ok(left) => left,
                Err(e) => return (false, e),
            };
            if bytes <= most || over {
                let said = match blocks {
                    0 => "all of it given back".into(),
                    _ => format!("{bytes} bytes in {blocks} blocks not given back\n{}", places.join("\n")),
                };
                return (bytes <= most, said);
            }
            sleep(0.1).await;
        }
    }

    /// The first line of the Kode Dot, of all said so far and within `timeout_s` more of the
    /// firmware's time, that the pattern finds something in.
    async fn said_in(&self, re: &Pattern, timeout_s: f64) -> Option<String> {
        let b = self.bridge.clone();
        let clock = move || sim_now(&b);
        let mut ran = Ran::new(&clock);
        let mut seen = 0;
        loop {
            // Read before the lines: what is said as time runs out counts.
            let over = !self.running() || ran.past(duration(timeout_s), slack(timeout_s));
            {
                let lines = self.lines.lock().unwrap();
                if let Some((_, l)) = lines[seen..].iter().find(|(_, l)| !of_emulator(l) && matches(re, l)) {
                    return Some(l.clone());
                }
                seen = lines.len();
            }
            if over {
                return None;
            }
            sleep(0.01).await;
        }
    }

    /// Is it as @what says within `timeout_s` of the firmware's time, and then
    /// for `for_s` on end? And how it was when that was settled.
    async fn expected(&self, what: &Expect, timeout_s: f64, for_s: f64) -> (bool, String) {
        let b = self.bridge.clone();
        let clock = move || sim_now(&b);
        let mut ran = Ran::new(&clock);
        // Since when it has been so.
        let mut since: Option<Duration> = None;
        loop {
            let over = !self.running() || ran.past(duration(timeout_s), slack(timeout_s));
            let it = match self.thing(what).await {
                Ok(it) => it,
                Err(e) => return (false, e),
            };
            let (so, how) = what.met(&it);
            let at = ran.so_far();
            if so {
                let from = *since.get_or_insert(at);
                if at.saturating_sub(from) >= duration(for_s) {
                    return (true, how);
                }
                if !self.running() {
                    return (false, format!("{how}, and the Kode Dot stopped"));
                }
            } else {
                let lasted = since.take().map(|from| (at.saturating_sub(from).as_secs_f64() * 10.0).round() / 10.0);
                if over {
                    let kept =
                        lasted.map_or(String::new(), |s| format!(", after {s}s as wanted out of {}s", secs(for_s)));
                    return (false, format!("{how} (after {}s{kept})", secs(timeout_s)));
                }
            }
            sleep(0.01).await;
        }
    }

    /// The thing @what is about, as it is now.
    async fn thing(&self, what: &Expect) -> Result<Value, String> {
        let how = match (what.kind, self.bridge.table()) {
            (Thing::Part, _) => {
                let parts = self.bridge.part_names().into_iter().map(|n| {
                    let shows = self.bridge.part_shows(&n);
                    (n, json!({"shows": shows}))
                });
                json!({"parts": parts.collect::<serde_json::Map<_, _>>()})
            }
            (Thing::Dot, _) => json!({"dot": self.bridge.dot_figures()}),
            (_, Some(t)) => json!({"table": t.state(false).await}),
            (_, None) => {
                return Err("there is nothing on the table: the project has no scene, or it does not load".into())
            }
        };
        what.among(&how)
    }

    fn app_named(&self, line: &str) -> Option<String> {
        project_of(&self.project, line)
    }
}

/// @kept: where the install is kept for the next time, and it @is_in the flash already.
async fn play(r: &mut Run, image: &[u8], s: &Scenario, kept: Option<PathBuf>, is_in: bool) {
    if is_in {
        r.check("installs", true, "as kodeOS left it in the first test of this app");
    } else if !installs(r, image, kept.clone()).await {
        return;
    }
    let project = r.project.clone();
    let mark = r.asked;
    let name = r.until(|l| project_of(&project, l).filter(|n| n != KODEOS), START_S, mark).await;
    let detail = match &name {
        Some(n) => format!("booted {n}"),
        None => format!("no app booted in {}s", secs(START_S)),
    };
    if let Some(file) = kept.filter(|_| is_in && name.is_none()) {
        let _ = std::fs::remove_file(file);
    }
    if !r.check("app_starts", name.is_some(), &detail) {
        return;
    }
    plays(r, s).await;
}

/// kodeOS starts, and takes the app.
async fn installs(r: &mut Run, image: &[u8], kept: Option<PathBuf>) -> bool {
    let b = r.bridge.clone();
    // kodeOS up, answering its console as kcli would find it.
    let mut up = None;
    let end = after(BOOT_S);
    while up.is_none() && Instant::now() < end && r.running() {
        let mark = r.said();
        b.console_in("ping");
        up = r.until(|l| l.starts_with(">ok").then(String::new), 2.0, mark).await;
    }
    let drawn = up.is_some() && r.drawn(end.saturating_duration_since(Instant::now()).as_secs_f64().max(1.0)).await;
    let why = if drawn {
        String::new()
    } else if up.is_none() {
        format!("no answer to ping in {}s", secs(BOOT_S))
    } else {
        "its screen stayed dark".into()
    };
    if !r.check("kodeos_boots", drawn, &why) {
        return false;
    }
    sleep(2.0).await; // the UI's first frames, past its first rows
    r.shoot("kodeos");

    r.asked = r.said();
    let went = match kept {
        Some(file) => b.install_kept(image.to_vec(), file).await,
        None => b.install_image(image.to_vec()).await,
    };
    match went {
        Ok(()) => r.check("installs", true, &format!("{} bytes", image.len())),
        Err(e) => r.check("installs", false, &e.0),
    }
}

async fn plays(r: &mut Run, s: &Scenario) {
    let b = r.bridge.clone();
    r.held(s.settle_s).await;
    r.shoot("app");
    if let Some(t) = b.table() {
        t.state(true).await; // what has happened is counted from here
    }

    if !r.steps(s).await {
        return;
    }

    if s.home_reset && r.running() {
        let mark = r.said();
        b.reset().await;
        let home = r.until(|l| r.app_named(l).filter(|n| n == KODEOS), 30.0, mark).await;
        r.check("home_by_reset", home.is_some(), if home.is_some() { "" } else { "a reset did not bring kodeOS back" });
        if home.is_some() {
            sleep(2.0).await;
            r.shoot("home");
        }
    }
}

/// kodeOS to review in: its image and its ELF.
pub struct KodeOs {
    pub merged_bin: PathBuf,
    pub elf: Option<PathBuf>,
}

/// What is around the Kode Dot under review: nothing, or a project's.
#[derive(Default)]
pub struct Bench {
    pub j3: Vec<crate::parts::Plugged>,
    pub table: Option<PathBuf>,
    /// What it says of itself.
    pub about: Option<Value>,
    /// The app's own, for where a crash was.
    pub elf: Option<PathBuf>,
    /// A project's tests are of its app, not of how kodeOS installs it: that
    /// is done once, and kept here for all of them.
    pub keeps: Option<PathBuf>,
}

/// How a review that gave no verdict ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// It could not run (exit 2).
    Cannot(ReviewError),
    /// A signal stopped it, this one: the emulator stopped and its files
    /// gone (exit 128 + it, as a shell has it).
    Stopped(i32),
}

impl From<ReviewError> for Ended {
    fn from(e: ReviewError) -> Ended {
        Ended::Cannot(e)
    }
}

/// Put `image` through `scenario` in a Kode Dot of its own; the verdict,
/// also written to `out` with the console log and the screenshots. A
/// SIGTERM, SIGINT or SIGHUP on the way stops the emulator and takes the
/// review's files away.
pub async fn review(image: &[u8], kodeos: &KodeOs, bench: Bench, scenario: &Value, out: &Path) -> Result<Value, Ended> {
    check_image(image)?;
    let s = check_scenario(scenario)?;
    let cannot = |e: std::io::Error| ReviewError(format!("cannot write {}: {e}", out.display()));
    std::fs::create_dir_all(out).map_err(cannot)?;
    let probe = out.join(".probe");
    std::fs::write(&probe, b"").map_err(cannot)?;
    std::fs::remove_file(&probe).map_err(cannot)?;
    let stop = stop_signal();
    let t0 = Instant::now();
    let tmp = std::env::temp_dir().join(format!(
        "kode-emu-review-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    ));
    let tmp = TempDir::new(tmp.clone()).map_err(|e| ReviewError(format!("could not make {}: {e}", tmp.display())))?;
    let running: Mutex<Option<Arc<Bridge>>> = Mutex::new(None);
    tokio::select! {
        verdict = review_in(tmp.path(), image, kodeos, bench, &s, out, t0, &running) => Ok(verdict?),
        sig = stop => {
            // review_in is dropped by now: a launch under way has stopped its esp-emu.
            let bridge = running.lock().unwrap().take();
            if let Some(b) = bridge {
                b.close().await;
            }
            Err(Ended::Stopped(sig))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn review_in(
    tmp: &Path,
    image: &[u8],
    kodeos: &KodeOs,
    bench: Bench,
    s: &Scenario,
    out: &Path,
    t0: Instant,
    running: &Mutex<Option<Arc<Bridge>>>,
) -> Result<Value, ReviewError> {
    if s.counts_memory() && bench.elf.is_none() {
        return Err(ReviewError(crate::bridge::NO_ELF.into()));
    }
    let flash = tmp.join("flash.bin");
    let unread = |e| ReviewError(format!("{}: {e}", kodeos.merged_bin.display()));
    // Not with its WiFi, whose state kodeOS keeps too, nor where esp-emu has to have followed kodeOS first.
    let keeps = bench.keeps.filter(|_| !s.wifi && !s.counts_memory());
    let mut kept = None;
    let mut is_in = false;
    if let Some(dir) = &keeps {
        let clean = crate::memory::Mapped::open(&kodeos.merged_bin).map_err(unread)?;
        let file = crate::installed::kept_at(dir, &clean, image);
        is_in = crate::installed::lay(&file, &clean, image, &flash).unwrap_or(false);
        kept = Some(file);
    }
    if !is_in {
        std::fs::copy(&kodeos.merged_bin, &flash).map_err(unread)?;
    }
    let card = if s.sd {
        let card = tmp.join("card.img");
        crate::sdcard::make_card(&card).map_err(ReviewError)?;
        Some(card)
    } else {
        None
    };
    let written = out.join("journal.jsonl");
    // The 3D table is drawn by a page, and a page needs serving.
    let drawn = s.steps.iter().any(|s| matches!(s, Step::Picture(_)));
    let page = match drawn {
        true => Some(tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| ReviewError(e.to_string()))?),
        false => None,
    };
    let bridge = Bridge::new(Config {
        launch: Launch {
            firmware: flash,
            elf: bench.elf.or(kodeos.elf.clone()),
            forwards: vec![],
            restrict: s.network == "none",
            save_state: false,
            sd: None,
            board: None,
            outputs: vec![],
            sensed: Default::default(),
            i2c: false,
            serial: vec![],
            measured: crate::emu::Measured { memory: s.counts_memory(), processor: None },
            wifi: s.wifi,
            phone: true,
        },
        http_port: page.as_ref().and_then(|l| l.local_addr().ok()).map_or(0, |a| a.port()),
        sd: card,
        sd_in: true,
        project: None,
        sdk: None,
        j3: bench.j3,
        table: bench.table,
        about: bench.about,
        app: None,
        journal: Arc::new(
            crate::journal::Journal::written(&written).unwrap_or_else(|_| crate::journal::Journal::unwritten()),
        ),
    });
    *running.lock().unwrap() = Some(bridge.clone());
    let _served = page.map(|l| {
        let app = crate::web::app(bridge.clone());
        Stop(tokio::spawn(async move { drop(axum::serve(l, app).await) }))
    });
    let mut r = Run::new(bridge.clone(), out);
    let (lines, news) = (r.lines.clone(), r.news.clone());
    {
        let (lines, news) = (lines.clone(), news.clone());
        bridge.on_line(Box::new(move |l| {
            lines.lock().unwrap().push((t0.elapsed().as_secs_f64(), l.to_string()));
            news.notify_one();
        }));
    }
    let (state_tx, mut states) = tokio::sync::mpsc::unbounded_channel();
    bridge.on_state(state_tx);
    {
        let news = news.clone();
        tokio::spawn(async move {
            while states.recv().await.is_some() {
                news.notify_one();
            }
        });
    }
    if drawn {
        // It takes its time to open: not in the middle of the scenario.
        bridge.open_eyes().await.map_err(ReviewError)?;
    }
    if let Err(e) = bridge.start_headless().await {
        bridge.close().await;
        return Err(ReviewError(e));
    }
    if tokio::time::timeout(duration(s.timeout_s), play(&mut r, image, s, kept, is_in)).await.is_err() {
        r.ended();
        r.check("in_time", false, &format!("the scenario took more than {}s", secs(s.timeout_s)));
    }
    if r.running() {
        sleep(0.5).await; // what it says as it goes down is part of the log
    }
    let failed = r.checks.iter().any(|c| c["ok"] != true);
    if failed && bridge.framebuffer().iter().any(|&b| b != 0) {
        r.shoot("failed");
    }
    let table = match bridge.table() {
        Some(t) => t.state(false).await,
        None => Value::Null,
    };
    let dot = bridge.dot_figures();
    bridge.close().await;

    let said: Vec<(f64, String)> = r.lines.lock().unwrap().clone();
    let crash = Regex::new(CRASH).unwrap();
    let mut crashes: Vec<String> = said.iter().filter(|(_, l)| crash.is_match(l)).map(|(_, l)| l.clone()).collect();
    let (state, detail) = bridge.state();
    let why = bridge.crash();
    if let Some(c) = &why {
        crashes.insert(0, c.to_string());
    } else if state == "crashed" {
        crashes.push(detail.lines().next().unwrap_or("").to_string());
    }
    let first: Vec<String> = crashes.iter().take(10).cloned().collect();
    r.check("no_crash", crashes.is_empty(), &first.join("\n"));
    for (pat, re) in &s.forbid {
        let hits: Vec<String> = said.iter().filter(|(_, l)| matches(re, l)).take(5).map(|(_, l)| l.clone()).collect();
        r.check(&format!("forbid: {pat}"), hits.is_empty(), &hits.join("\n"));
    }
    let log: String = said.iter().map(|(t, l)| format!("{t:9.3} {l}\n")).collect();
    std::fs::write(out.join("console.log"), log)
        .map_err(|e| ReviewError(format!("cannot write {}: {e}", out.display())))?;
    let ok = r.checks.iter().all(|c| c["ok"] == true);
    let mut verdict = json!({
        "ok": ok,
        "checks": r.checks,
        "screenshots": r.shots,
    });
    crate::bridge::all_of(&mut verdict, dot);
    verdict["log"] = json!("console.log");
    verdict["duration_s"] = json!((t0.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    if !table.is_null() {
        verdict["table"] = table;
    }
    if let Some(c) = why {
        verdict["crash"] = c.json();
    }
    if s.measure {
        // esp-emu follows whatever runs first, and here that is kodeOS: it would name its tasks for the app's.
        let why = "a review does not measure the processor: play this test with `kode-emu test`, or an AI's `test`";
        verdict["measured"] = json!({"wrong": why});
    }
    let text = serde_json::to_string_pretty(&verdict).expect("a verdict is JSON") + "\n";
    std::fs::write(out.join("verdict.json"), text)
        .map_err(|e| ReviewError(format!("cannot write {}: {e}", out.display())))?;
    Ok(verdict)
}

/// A task that ends with this.
struct Stop(tokio::task::JoinHandle<()>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// How long an app has to be running again as a try starts.
const AGAIN_S: f64 = 90.0;

/// A scenario played on the Kode Dot @bridge has running, on its table and in
/// front of whoever has its page open: [`review`]'s steps and checks, on what
/// is there. Unless @on, all starts again first: the app, and what is on the
/// table. The screenshots and pictures go to @out.
pub async fn try_on(bridge: &Arc<Bridge>, scenario: &Value, on: bool, out: &Path) -> Result<Value, ReviewError> {
    let s = check_scenario(scenario)?;
    std::fs::create_dir_all(out).map_err(|e| ReviewError(format!("cannot write {}: {e}", out.display())))?;
    if !bridge.is_running() {
        let why = bridge.crash().map_or(String::new(), |c| format!(", as the app crashed: {c}"));
        return Err(ReviewError(format!("the Kode Dot is off{why}")));
    }
    let t0 = Instant::now();
    let mut r = Run::new(bridge.clone(), out);
    let _heard = {
        let (lines, news, mut heard) = (r.lines.clone(), r.news.clone(), bridge.hear());
        Stop(tokio::spawn(async move {
            while let Some(l) = heard.recv().await {
                lines.lock().unwrap().push((t0.elapsed().as_secs_f64(), l));
                news.notify_one();
            }
        }))
    };
    if s.steps.iter().any(|s| matches!(s, Step::Picture(_))) && bridge.page_count() == 0 {
        bridge.open_eyes().await.map_err(ReviewError)?;
    }
    r.tell(json!({"of": s.steps.len(), "begins": true}));
    let mut ready = true;
    bridge.crash_is_past();
    // Its file goes with it.
    let measured = match s.measure || s.counts_memory() {
        true if on => {
            return Err(ReviewError("what is measured needs the app to start again: leave \"go_on\" out".into()))
        }
        true => Some(bridge.temp_dir("measured").map_err(ReviewError)?),
        false => None,
    };
    let trace = measured.as_ref().filter(|_| s.measure).map(|dir| dir.0.join("trace.json"));
    if !on {
        if measured.is_some() {
            let what = crate::emu::Measured { memory: s.counts_memory(), processor: trace.clone() };
            bridge.measure(what).await.map_err(ReviewError)?;
        } else {
            bridge.again().await;
        }
        let app = r.until(|l| r.app_named(l).filter(|n| n != KODEOS), AGAIN_S, 0).await;
        let detail = app.as_ref().map_or(format!("no app booted in {}s", secs(AGAIN_S)), |n| format!("booted {n}"));
        ready = r.check("app_starts", app.is_some(), &detail);
        if ready {
            r.held(s.settle_s).await;
        }
    }
    if let Some(t) = bridge.table() {
        t.state(true).await; // what has happened is counted from here
    }
    let from = bridge.cfg.journal.last();
    let clock_at = bridge.clone();
    let clock = move || sim_now(&clock_at);
    let (mut ran, began) = (Ran::new(&clock), Instant::now());
    if ready && tokio::time::timeout(duration(s.timeout_s), r.steps(&s)).await.is_err() {
        if let Some(t) = bridge.table() {
            t.let_go(); // a hand that was cut short
        }
        let _ = bridge.from_page(proto::BUTTONS, &[0]).await;
        r.ended();
        r.check("in_time", false, &format!("the scenario took more than {}s", secs(s.timeout_s)));
    }
    let (sim_s, wall_s) = (ran.so_far().as_secs_f64(), began.elapsed().as_secs_f64());

    let said: Vec<String> = r.lines.lock().unwrap().iter().map(|(_, l)| l.clone()).collect();
    let crash = Regex::new(CRASH).unwrap();
    let mut crashes: Vec<String> = said.iter().filter(|l| crash.is_match(l)).take(10).cloned().collect();
    let (state, detail) = bridge.state();
    if let Some(c) = bridge.crash() {
        crashes.insert(0, c.to_string());
    } else if state != "running" {
        crashes.push(format!("the Kode Dot is {state}: {}", detail.lines().next().unwrap_or("")));
    }
    r.check("no_crash", crashes.is_empty(), &crashes.join("\n"));
    for (pat, re) in &s.forbid {
        let hits: Vec<String> = said.iter().filter(|l| matches(re, l)).take(5).cloned().collect();
        r.check(&format!("forbid: {pat}"), hits.is_empty(), &hits.join("\n"));
    }
    let ok = r.checks.iter().all(|c| c["ok"] == true);
    r.tell(json!({"of": s.steps.len(), "ends": true, "ok": ok}));
    let mut how = bridge.how().await;
    let skip = said.len().saturating_sub(60);
    how["console"] = json!(said[skip..]);
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let is = ["touch", "apart", "closest", "goes", "stops", "tips", "upright", "slow", "state"].map(String::from);
    let wanted = crate::journal::Wanted { since: Some(from), is: is.to_vec(), last: Some(80) };
    let happened = bridge.cfg.journal.read(&wanted)["events"].take();
    let mut verdict = json!({
        "ok": ok, "checks": r.checks, "steps_played": r.played, "steps": s.steps.len(),
        "happened": happened, "screenshots": r.shots, "out": out, "emulated_s": round(sim_s), "pace": round(sim_s / wall_s.max(0.001)),
        "how": how,
    });
    if let Some(trace) = trace {
        let (stopped, alone) = (bridge.last_ns(), bridge.straight());
        bridge.measured().await;
        verdict["measured"] = r.processor(&trace, stopped, alone);
    }
    Ok(verdict)
}

/// The official kodeOS, for who does not say which.
fn official_kodeos() -> Result<KodeOs, ReviewError> {
    let (_, merged_bin) =
        crate::kodeos::ensure().map_err(|e| ReviewError(format!("no kodeOS to boot (--kodeos gives it one): {e}")))?;
    Ok(KodeOs { merged_bin, elf: None })
}

/// kodeOS: built files (merged-binary.bin and kodeos.elf), or a KodeOS
/// checkout to build.
fn kodeos(path: &Path) -> Result<KodeOs, ReviewError> {
    let (merged_bin, elf) = (path.join("merged-binary.bin"), path.join("kodeos.elf"));
    if merged_bin.exists() && elf.exists() {
        return Ok(KodeOs { merged_bin, elf: Some(elf) });
    }
    eprintln!("kode-emu: building {} ...", path.display());
    let fw = crate::build::build(path, None).map_err(|e| ReviewError(e.0))?;
    Ok(KodeOs { merged_bin: fw.merged_bin, elf: Some(fw.elf) })
}

/// `kode-emu review`: 0 when every check passed, 1 when one failed, 2 when
/// the review could not run.
///
/// A Kode project with tests of its own (tests/*.json) and no scenario given
/// goes through each, its verdict in a folder of @out with its name.
pub async fn command(app: &Path, scenario: Option<&Path>, out: &Path, kodeos_at: Option<&Path>) -> i32 {
    let own = match (scenario, crate::kode_project::KodeProject::open(app)) {
        (None, Some(Ok(k))) => k.tests(),
        _ => vec![],
    };
    if own.is_empty() {
        return one(app, scenario, out, kodeos_at).await;
    }
    let mut worst = 0;
    for test in &own {
        eprintln!("kode-emu review: {}", crate::open::name(test));
        let code = one(app, Some(test), &out.join(test.file_stem().unwrap_or_default()), kodeos_at).await;
        if code > 2 {
            return code; // stopped by a signal
        }
        worst = worst.max(code);
    }
    worst
}

async fn one(app: &Path, scenario: Option<&Path>, out: &Path, kodeos_at: Option<&Path>) -> i32 {
    let verdict = async {
        let io = |p: &Path, e: std::io::Error| ReviewError(format!("{}: {e}", p.display()));
        let mut scenario: Value = match scenario {
            Some(p) => {
                let text = std::fs::read_to_string(p).map_err(|e| io(p, e))?;
                serde_json::from_str(&text).map_err(|e| ReviewError(format!("{}: {e}", p.display())))?
            }
            None => json!({}),
        };
        let mut bench = Bench::default();
        let image = if crate::kode_project::KodeProject::is(app) {
            // A Kode project: its app as it was built, with its circuit and its table.
            let o = crate::open::project(app, None).map_err(|e| ReviewError(e.to_string()))?;
            bench.about = Some(o.about());
            bench.keeps = Some(crate::emu::cache_dir().join("tested"));
            // As in the app, where the C5 is off: its firmware takes an ESP-IDF to build.
            if let Some(s) = scenario.as_object_mut() {
                s.entry("wifi").or_insert(json!(false));
            }
            let Some(built) = o.app else {
                let why = o.kode.and_then(|k| k.app(&mut vec![]).err());
                return Err(ReviewError(why.map_or("it has no app".into(), |w| w.to_string())).into());
            };
            if let Some(k) = o.kode {
                k.say(Some(&built));
                bench.table = k.scene();
                bench.j3 = k.j3;
            }
            for n in &o.notes {
                eprintln!("kode-emu:   {n}");
            }
            bench.elf = crate::crash::elf_of(&built);
            std::fs::read(&built).map_err(|e| io(&built, e))?
        } else if app.is_dir() {
            eprintln!("kode-emu: building {} ...", app.display());
            let fw = crate::build::build(app, None).map_err(|e| ReviewError(e.0))?;
            let bin = fw.app_bin.expect("a build leaves its app");
            bench.elf = Some(fw.elf);
            bench.about = crate::open::Opened::built(&bin);
            std::fs::read(&bin).map_err(|e| io(&bin, e))?
        } else {
            bench.elf = crate::crash::elf_of(app);
            bench.about = crate::open::Opened::built(app);
            std::fs::read(app).map_err(|e| io(app, e))?
        };
        // What is wrong with the app or the scenario is said before kodeOS is built.
        check_image(&image)?;
        check_scenario(&scenario)?;
        let kodeos = kodeos_at.map_or_else(official_kodeos, kodeos)?;
        review(&image, &kodeos, bench, &scenario, out).await
    }
    .await;
    let verdict = match verdict {
        Ok(v) => v,
        Err(Ended::Cannot(e)) => {
            eprintln!("kode-emu review: {e}");
            return 2;
        }
        Err(Ended::Stopped(sig)) => {
            eprintln!(
                "kode-emu review: stopped by signal {sig}: no verdict; the emulator is stopped and its files gone"
            );
            return 128 + sig;
        }
    };
    for c in verdict["checks"].as_array().into_iter().flatten() {
        let ok = c["ok"] == true;
        let detail = c["detail"].as_str().unwrap_or("");
        let why = if !ok && !detail.is_empty() {
            format!(": {}", detail.lines().next().unwrap_or(""))
        } else {
            String::new()
        };
        eprintln!("{} {}{why}", if ok { "ok  " } else { "FAIL" }, c["name"].as_str().unwrap_or(""));
    }
    let ok = verdict["ok"] == true;
    eprintln!(
        "kode-emu review: {} in {}s; {}",
        if ok { "passed" } else { "failed" },
        verdict["duration_s"],
        out.join("verdict.json").display()
    );
    if ok {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn inflate(data: &[u8]) -> Vec<u8> {
        use std::io::Read;
        let mut out = vec![];
        flate2::read::ZlibDecoder::new(data).read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn what_the_emulator_says_is_not_the_app() {
        assert!(of_emulator("[INFO  host::net_user] user-net: backend ready"));
        assert!(of_emulator("[kode-emu] IR in: NEC"));
        assert!(!of_emulator("I (1240) app: ready") && !of_emulator("[line] ready"));
    }

    #[test]
    fn what_is_put_and_how_near_two_things_came() {
        let one = |step: Value| check_scenario(&json!({"steps": [step]})).map(|s| s.steps[0].clone());
        let put = |z_mm| Step::Put { body: "post".into(), to_mm: [90.0, -172.0], z_mm, turn_deg: 0.0 };
        assert_eq!(one(json!({"put": "post", "to_mm": [90, -172]})), Ok(put(None)));
        assert_eq!(one(json!({"put": "post", "to_mm": [90, -172, 5]})), Ok(put(Some(5.0))));
        for wrong in [
            json!({"put": "post"}),
            json!({"put": "post", "to_mm": [90, -172], "turn_deg": "a lot"}),
            json!({"expect": {"between": ["robot"], "mm": {"above": 1}}}),
            json!({"expect": {"between": ["robot", "post"], "z_mm": {"above": 1}}}),
        ] {
            assert!(one(wrong.clone()).is_err(), "{wrong}");
        }
        let how = json!({"table": {"nearest": [{"between": ["robot", "post"], "mm": 88.0, "closest_mm": 22.0}]}});
        let met = |two: [&str; 2], above: f64| {
            let e = Expect::read(&json!({"between": two, "closest_mm": {"above": above}})).unwrap();
            e.among(&how).map(|it| e.met(&it).0)
        };
        assert_eq!(met(["robot", "post"], 20.0), Ok(true));
        assert_eq!(met(["post", "robot"], 25.0), Ok(false), "in whichever order");
        assert!(met(["robot", "pot"], 20.0).unwrap_err().contains("robot and post"));
    }

    #[test]
    fn a_knock_a_walk_and_a_shake_are_the_boards_own_moves() {
        let one = |step: Value| check_scenario(&json!({"steps": [step]})).map(|s| s.steps[0].clone());
        assert_eq!(one(json!({"knock": "back", "times": 2})), Ok(Step::Move([0, 1, 2])));
        assert_eq!(one(json!({"knock": "glass"})), Ok(Step::Move([0, 0, 1])));
        assert_eq!(one(json!({"walk": 12})), Ok(Step::Move([1, 0, 12])));
        assert_eq!(one(json!({"shake": 1.5})), Ok(Step::Move([2, 0, 15])));
        let back = kodedot_chips::Move::Knock { axis: 2, back: false, times: 2 };
        assert_eq!(kodedot_chips::Move::of(&[0, 1, 2]), Some(back));
        for wrong in [
            json!({"knock": "corner"}),
            json!({"knock": "back", "times": 0}),
            json!({"walk": 0}),
            json!({"shake": 0}),
            json!({"shake": true}),
        ] {
            assert!(one(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_current_of_the_led_is_asked_for() {
        let read = |what: Value| Expect::read(&what);
        let how =
            json!({"dot": {"led": {"on": true, "red_mA": 0.0, "green_mA": 5.0, "blue_mA": 0.0, "most_mA": 24.0}}});
        let met = |what: Value| {
            let e = read(what).unwrap();
            e.among(&how).map(|it| e.met(&it).0)
        };
        assert_eq!(met(json!({"dot": "led", "on": true, "green_mA": {"above": 4.9, "below": 5.1}})), Ok(true));
        assert_eq!(met(json!({"dot": "led", "most_mA": {"below": 10}})), Ok(false));
        assert!(read(json!({"dot": "screen", "on": true})).is_err());
        assert!(read(json!({"dot": "speaker", "on": true, "most_mW": {"below": 100}})).is_ok());
        assert!(read(json!({"dot": "speaker", "amplifier": false})).is_ok());
        assert!(read(json!({"dot": "microphone", "most_mA": {"below": 100}})).is_err());
        let how = json!({"dot": {"ir": {"sent": 2, "said": "NEC addr=0x0004 cmd=0x0008", "carrier_kHz": 38.0}}});
        let e = read(json!({"dot": "ir", "said": "NEC addr=0x0004 cmd=0x0008", "sent": {"above": 1}})).unwrap();
        assert!(e.met(&e.among(&how).unwrap()).0);
        assert!(read(json!({"dot": "ir", "on": true})).is_err());
        assert!(read(json!({"dot": "led", "volts": {"below": 3}})).is_err());
        assert!(read(json!({"dot": "haptic", "most_V": {"below": 1.9}, "buzzes": {"above": 0}})).is_ok());
        assert!(read(json!({"dot": "haptic", "red_mA": {"below": 3}})).is_err());
    }

    #[test]
    fn the_battery_is_set_and_asked_for() {
        let how = json!({"dot": {"battery": {"percent": 9, "usb": false, "temp_c": 25, "mV": 3570, "mA": -75, "charging": false}}});
        let met =
            |what: Value| Expect::read(&what).unwrap().among(&how).map(|it| Expect::read(&what).unwrap().met(&it).0);
        assert_eq!(met(json!({"dot": "battery", "percent": {"below": 10}, "charging": false})), Ok(true));
        assert_eq!(met(json!({"dot": "battery", "mA": {"above": 0}})), Ok(false));
        assert!(Expect::read(&json!({"dot": "battery", "red_mA": {"below": 1}})).is_err());

        let step = |b: Value| check_scenario(&json!({"steps": [{"battery": b}]}));
        assert!(step(json!({"percent": 10, "usb": false, "temp_c": -5})).is_ok());
        for wrong in [json!({}), json!(10), json!({"percent": 101}), json!({"usb": 1}), json!({"volts": 3})] {
            assert!(step(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_card_written_wrong_is_said_before_the_test_starts() {
        let one = |step: Value| check_scenario(&json!({"steps": [step]}));
        for right in
            [json!({"rfid": {"fdx_b": "724098100123456"}}), json!({"rfid": null}), json!({"nfc": {"phone": true}})]
        {
            assert!(one(right.clone()).is_ok(), "{right}");
        }
        for wrong in [json!({"rfid": {"fdx_b": "nonsense"}}), json!({"nfc": {"uid": "01"}})] {
            assert!(one(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn what_a_card_says_is_asked_for() {
        let how = json!({"dot": {"nfc": {"uid": "04A1B2C3", "says": "hello"}, "rfid": {"says": null}}});
        let met = |what: Value| {
            let e = Expect::read(&what).unwrap();
            e.among(&how).map(|it| e.met(&it).0)
        };
        assert_eq!(met(json!({"dot": "nfc", "says": "hello", "uid": "04A1B2C3"})), Ok(true));
        assert_eq!(met(json!({"dot": "nfc", "says": "hola"})), Ok(false));
        assert_eq!(met(json!({"dot": "rfid", "says": "0102030405"})), Ok(false));
        assert!(Expect::read(&json!({"dot": "nfc", "most_mA": {"below": 3}})).is_err());
    }

    #[test]
    fn a_boot_is_named_by_esp_idf_kode_sdk_or_esp_emu() {
        let re = Regex::new(PROJECT).unwrap();
        let name = |l: &str| project_of(&re, l);
        assert_eq!(name("I (629) app_init: Project name:     kodeos").as_deref(), Some("kodeos"));
        assert_eq!(
            name("!N 2026-11-13T15:09:59.127Z kode kodeos 0.1.1 (Nov 13 2026 15:23:26, ESP-IDF v6.1), the OS, from factory")
                .as_deref(),
            Some("kodeos")
        );
        assert_eq!(
            name("!N 2026-11-13T13:19:41.397Z kode audio 1 (Nov 13 2026 14:19:22, ESP-IDF v6.1), an app").as_deref(),
            Some("audio")
        );
        assert_eq!(
            name("[INFO  machine] App display_lvgl 1 from flash offset 0x20000: application ELF #1 is its build")
                .as_deref(),
            Some("display_lvgl")
        );
        assert_eq!(name("!N 2026-11-13T13:19:41.397Z kode sdk 0.1.1"), None);
        assert_eq!(name("!N kode hardware Kode Dot DVT, ESP32-P4 v3.1"), None);
    }

    #[test]
    fn a_screenshot_is_a_png_of_the_screen() {
        let (w, h) = (3, 2);
        let mut fb = vec![0u8; w * h * 3];
        fb[0..3].copy_from_slice(&[255, 0, 0]);
        fb[3..6].copy_from_slice(&[0, 255, 0]);
        fb[12..15].copy_from_slice(&[255; 3]); // white, second row
        let png = png(&fb, w, h);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let ihdr = &png[16..29];
        assert_eq!(&ihdr[..8], &[0, 0, 0, 3, 0, 0, 0, 2]);
        assert_eq!(&ihdr[8..], &[8, 2, 0, 0, 0]);
        let crc = u32::from_be_bytes(png[29..33].try_into().unwrap());
        assert_eq!(crc, crate::install::crc32(&png[12..29]), "IHDR's CRC covers its type and data");
        let at = png.windows(4).position(|x| x == b"IDAT").unwrap();
        let size = u32::from_be_bytes(png[at - 4..at].try_into().unwrap()) as usize;
        let rows = inflate(&png[at + 4..at + 4 + size]);
        assert_eq!(rows.len(), h * (1 + w * 3));
        assert_eq!(rows[0], 0);
        assert_eq!(&rows[1..7], &[255, 0, 0, 0, 255, 0]);
        assert_eq!(rows[1 + w * 3], 0);
        assert_eq!(&rows[2 + w * 3 + 3..2 + w * 3 + 6], &[255, 255, 255]);
        assert!(png.ends_with(b"IEND\xaeB`\x82"));
    }

    #[test]
    fn an_app_built_for_the_board_is_reviewed() {
        let board = [&[0xE9u8][..], &[0; 4000]].concat();
        assert_eq!(check_image(&board), Ok(()));
        assert!(check_image(b"not an app at all").unwrap_err().0.contains("not an ESP-IDF app image"));
    }

    fn bad(s: Value) -> String {
        check_scenario(&s).unwrap_err().0
    }

    #[test]
    fn a_scenario_has_its_defaults() {
        let s = check_scenario(&json!({})).unwrap();
        assert_eq!((s.timeout_s, s.settle_s), (300.0, 5.0));
        assert_eq!(s.network, "none");
        assert!(s.wifi && s.sd && s.home_reset);
        assert!(s.forbid.is_empty() && s.steps.is_empty());
    }

    #[test]
    fn a_scenario_s_steps_are_read() {
        let s = check_scenario(&json!({"settle_s": 0.5, "network": "internet", "wifi": false, "forbid": ["E \\("],
            "steps": [{"wait": 0.2}, {"button": "right", "hold_ms": 100}, {"button": "bot"}, {"tap": [10, 20]},
                      {"console": "hola"}, {"expect_console": "echo: hola", "timeout_s": 5}, {"expect_console": "x"},
                      {"screenshot": "after"}]}))
        .unwrap();
        assert_eq!(s.settle_s, 0.5);
        assert_eq!(s.network, "internet");
        assert!(!s.wifi);
        assert!(matches(&s.forbid[0].1, "E (12) oops") && s.forbid[0].0 == "E \\(");
        assert_eq!(
            s.steps,
            vec![
                Step::Wait(0.2),
                Step::Button { mask: kodedot_chips::BTN_RIGHT, hold_s: 0.1 },
                Step::Button { mask: kodedot_chips::BTN_BOT, hold_s: 0.15 },
                Step::Finger { path: [[10, 20]; 2], second: None, for_s: 0.1 },
                Step::Console("hola".into()),
                Step::ExpectConsole { pattern: "echo: hola".into(), timeout_s: 5.0 },
                Step::ExpectConsole { pattern: "x".into(), timeout_s: 10.0 },
                Step::Screenshot("after".into()),
            ]
        );
    }

    #[test]
    fn a_scenario_it_does_not_understand_is_refused() {
        assert!(bad(json!([])).contains("JSON object"));
        assert!(bad(json!({"timeout": 5})).contains("keys it does not know: timeout"));
        assert!(bad(json!({"network": "lan"})).contains("\"network\" is \"none\" or \"internet\""));
        assert!(bad(json!({"steps": [{"dance": true}]})).contains("step 1 is not one of: wait, button, tap"));
        assert!(bad(json!({"steps": [{"wait": 1}, {"wait": 1, "hold_ms": 3}]})).starts_with("step 2 is not one of"));
        assert!(bad(json!({"steps": [{"button": "middle"}]})).contains("step 1: no button \"middle\""));
        assert!(bad(json!({"steps": [{"tap": [410, 0]}]})).contains("a tap is [x, y] on the 410x502 screen"));
        assert!(bad(json!({"steps": [{"tap": [1]}]})).contains("a tap is [x, y]"));
        assert!(bad(json!({"steps": [{"slide": [[1, 2]]}]})).contains("from and to"));
        assert!(bad(json!({"steps": [{"slide": [[1, 2], [3, 4]], "second": [1, 2]}]})).contains("\"second\""));
        assert!(bad(json!({"steps": [{"wait": "a while"}]})).contains("seconds are a number"));
        assert!(bad(json!({"steps": [{"expect_console": "x", "timeout_s": "5"}]})).contains("seconds are a number"));
    }

    #[test]
    fn a_scenario_with_a_bad_pattern_is_refused() {
        assert!(bad(json!({"steps": [{"expect_console": "(unclosed"}]})).contains("is not a regular expression"));
        assert!(bad(json!({"forbid": ["[x"]})).contains("is not a regular expression"));
        assert!(bad(json!({"forbid": [3]})).contains("is not a regular expression"));
    }

    #[test]
    fn a_scenario_s_times_are_from_0_to_a_day() {
        for s in [
            json!({"timeout_s": 1e300}),
            json!({"settle_s": -1}),
            json!({"timeout_s": 86_400.5}),
            json!({"steps": [{"wait": 1e300}]}),
            json!({"steps": [{"wait": -0.5}]}),
            json!({"steps": [{"button": "top", "hold_ms": 1e12}]}),
            json!({"steps": [{"button": "top", "hold_ms": -1}]}),
            json!({"steps": [{"expect_console": "x", "timeout_s": 1e300}]}),
        ] {
            let e = bad(s.clone());
            assert!(e.contains("from 0 to"), "{s}: {e}");
        }
        let s = check_scenario(&json!({"timeout_s": 86_400, "settle_s": 0, "steps": [{"wait": 0},
            {"button": "top", "hold_ms": 60_000}]}))
        .unwrap();
        assert_eq!(s.timeout_s, 86_400.0);
    }

    #[test]
    fn times_too_long_for_a_clock_are_as_long_as_it_goes() {
        assert_eq!(duration(1e300), Duration::MAX);
        assert_eq!(duration(-1.0), Duration::ZERO);
        assert_eq!(duration(1.5), Duration::from_millis(1500));
        assert!(after(1e300) > Instant::now() + Duration::from_secs(86_400 * 365));
        assert!(after(-1.0) <= Instant::now());
    }

    #[test]
    fn a_screenshot_is_named_plainly() {
        for name in ["../evil", "/etc/x", "a/b", "a\\b", "..", ".", "", "a\u{0}b", "x..y", &"x".repeat(101)] {
            let e = bad(json!({"steps": [{"screenshot": name}]}));
            assert!(e.contains("step 1: a screenshot's name"), "{name:?}: {e}");
        }
        let s = check_scenario(&json!({"steps": [{"screenshot": "after-tap_2"}, {"screenshot": 3}]})).unwrap();
        assert_eq!(s.steps, vec![Step::Screenshot("after-tap_2".into()), Step::Screenshot("3".into())]);
    }

    /// Does the scenario's pattern find something in `line`?
    fn finds(p: &str, line: &str) -> bool {
        let s = check_scenario(&json!({"forbid": [p]})).unwrap_or_else(|e| panic!("{p}: {e}"));
        matches(&s.forbid[0].1, line)
    }

    #[test]
    fn patterns_are_python_s() {
        assert!(finds(r#"{"ok":true}"#, r#"reply {"ok":true} sent"#), "a brace that quantifies nothing is a brace");
        assert!(!finds(r#"{"ok":true}"#, r#"{"ok":false}"#));
        assert!(finds("{", "a { b"));
        assert!(finds("x{", "x{"));
        assert!(finds("^x{,2}$", "xx"), "{{,n}} is {{0,n}}");
        assert!(finds("^a{1,2$", "a{1,2"));
        assert!(finds("^x{2}$", "xx") && !finds("^x{2}$", "x"));
        assert!(finds("(?<=temp=)\\d+", "temp=21") && !finds("(?<=temp=)\\d+", "hum=21"), "lookbehind");
        assert!(finds("error(?! 0)", "error 1") && !finds("error(?! 0)", "error 0"), "negative lookahead");
        assert!(finds(r"(\w+) \1", "hola hola") && !finds(r"^(\w+) \1$", "hola adios"), "a backreference");
        assert!(finds(r"(?P<w>\w+)-(?P=w)", "ab-ab"), "a named backreference");
        assert!(finds("(?i)HOLA", "hola"));
        // Not Python's, as the README says: these are written escaped.
        assert!(finds(r"[\[\&\~]", "&") && finds(r"[\[\&\~]", "[") && finds(r"[\[\&\~]", "~"));
    }

    #[test]
    fn a_review_s_temp_dir_goes_with_it() {
        let dir = std::env::temp_dir().join(format!("kode-emu-test-tempdir-{}", std::process::id()));
        let tmp = TempDir::new(dir.clone()).unwrap();
        std::fs::write(tmp.path().join("flash.bin"), b"x").unwrap();
        assert!(dir.exists());
        drop(tmp);
        assert!(!dir.exists());
    }

    #[tokio::test]
    async fn a_hold_lasts_its_time_on_the_firmware_s_clock() {
        // Emulated time running at a quarter of the wall's.
        let t0 = Instant::now();
        let slow = move || Some((t0.elapsed().as_nanos() / 4) as u64);
        let start = Instant::now();
        hold(&slow, Duration::from_millis(100), Duration::from_secs(5)).await;
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(400) && took < Duration::from_millis(2000), "{took:?}");
        // No clock: the wall's.
        let start = Instant::now();
        hold(&|| None, Duration::from_millis(100), Duration::from_secs(5)).await;
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(100) && took < Duration::from_millis(1000), "{took:?}");
        // A clock that stopped: given up on after the slack.
        let start = Instant::now();
        hold(&|| Some(7), Duration::from_millis(50), Duration::from_millis(200)).await;
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(250) && took < Duration::from_millis(1500), "{took:?}");
    }

    #[test]
    fn a_clock_a_moment_back_is_no_reset() {
        use std::sync::atomic::{AtomicU64, Ordering};
        // Two threads of the board tell the time, one a little later.
        let asked = AtomicU64::new(0);
        let clock = move || Some(20_000_000_000 + 3_000 * (asked.fetch_add(1, Ordering::SeqCst) % 2));
        let mut ran = Ran::new(&clock);
        for _ in 0..10 {
            ran.so_far();
        }
        assert_eq!(ran.so_far(), Duration::from_nanos(3_000));
    }

    #[tokio::test]
    async fn a_hold_across_a_chip_reset_keeps_counting() {
        // The firmware's clock restarts at 0 when the chip resets 20 ms in
        // (kodeOS going home reboots): the hold goes on counting from there.
        let t0 = Instant::now();
        let resetting = move || {
            let ns = t0.elapsed().as_nanos() as u64;
            Some(if ns < 20_000_000 { 1_000_000_000 + ns } else { ns - 20_000_000 })
        };
        let start = Instant::now();
        hold(&resetting, Duration::from_millis(100), Duration::from_secs(5)).await;
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(100) && took < Duration::from_millis(1000), "{took:?}");
    }

    #[test]
    fn a_scenario_s_values_are_of_their_kinds() {
        assert!(bad(json!({"timeout_s": "long"})).contains("\"timeout_s\" is a number of seconds"));
        assert!(bad(json!({"steps": {"wait": 1}})).contains("\"steps\" is a list"));
        assert!(bad(json!({"forbid": "x"})).contains("\"forbid\" is a list"));
    }

    #[test]
    fn a_kode_dot_turned_feels_it() {
        let near = |a: [f64; 3], b: [f64; 3]| assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.5), "{a:?} {b:?}");
        near(in_its_axes([0.0, 250.0, -380.0], [0.0, 0.0, 90.0]), [-250.0, 0.0, -380.0]);
        near(in_its_axes([0.0, 0.0, 1000.0], [30.0, 0.0, 200.0]), [0.0, 500.0, 866.0]);
        // Clockwise, seen from above, is the other way round the axis that comes out of the glass.
        near(spin([0.0; 3], [0.0, 0.0, 0.1], 0.001), [0.0, 0.0, -100.0]);
        near(spin([0.0; 3], [0.1, 0.0, 0.0], 0.001), [100.0, 0.0, 0.0]);
        near(spin([0.0; 3], [0.0, 0.1, 0.0], 0.001), [0.0, 100.0, 0.0]);
    }
}
