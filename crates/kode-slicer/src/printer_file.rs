//! A printer that somebody else describes: a small JSON file that a person's own AI fills in.
//! It is never taken as it comes: what is missing or does not add up is said in words, all of it at once.
use crate::gcode::{Beside, Plastic, Printer, Reels, Talk};
use serde_json::{Map, Value};

/// What a file may say, and what each thing is, for whoever writes one.
pub const GUIDE: &str = include_str!("printer_file.md");

pub struct PrinterFile {
    name: String,
    talk: Talk,
    bed: [f64; 3],
    corner_out: [f64; 2],
    /// accel, travel, corner, retract, retract_speed, melts, ready
    moves: [f64; 7],
    start: String,
    end: String,
    /// nozzle, bed, density, fan, layer
    plastics: Vec<(String, [f64; 5])>,
    reels: Option<(usize, String, f64, f64)>,
    beside: Option<Beside>,
}

impl PrinterFile {
    pub fn printer(&self) -> Printer<'_> {
        let [accel, travel, corner, retract, retract_speed, melts, ready] = self.moves;
        Printer {
            name: &self.name,
            talk: self.talk,
            bed: self.bed,
            corner_out: self.corner_out,
            accel,
            travel,
            corner,
            retract,
            retract_speed,
            melts,
            ready,
            start: &self.start,
            end: &self.end,
            spots: &[],
            reels: self.reels.as_ref().map(|(count, change, seconds, purge)| Reels {
                count: *count,
                change,
                seconds: *seconds,
                purge: *purge,
            }),
            beside: self.beside,
        }
    }

    pub fn plastics(&self) -> Vec<Plastic<'_>> {
        self.plastics
            .iter()
            .map(|(name, v)| Plastic {
                name,
                nozzle: v[0] as u32,
                bed: v[1] as u32,
                density: v[2] / 1e3,
                fan: v[3] / 100.,
                layer: v[4],
            })
            .collect()
    }
}

/// Reads what the file says, and keeps what is wrong.
struct Reader {
    wrong: Vec<String>,
}

impl Reader {
    fn part<'v>(&mut self, all: &'v Map<String, Value>, name: &str, knows: &[&str]) -> Option<&'v Map<String, Value>> {
        let part = all.get(name)?.as_object();
        match part {
            Some(p) => self.only(p, name, knows),
            None => self.wrong.push(format!("{name}: it has to be a group, between braces")),
        }
        part
    }

    fn only(&mut self, part: &Map<String, Value>, name: &str, knows: &[&str]) {
        for k in part.keys().filter(|k| !knows.contains(&k.as_str())) {
            self.wrong.push(format!("{name}: nobody knows what \"{k}\" is; it can have {}", knows.join(", ")));
        }
    }

    fn number(&mut self, part: Option<&Map<String, Value>>, name: &str, key: &str, lo: f64, hi: f64) -> f64 {
        let found = part.and_then(|p| p.get(key));
        match found.and_then(Value::as_f64) {
            Some(v) if (lo..=hi).contains(&v) => return v,
            Some(v) => self.wrong.push(format!("{name}.{key}: {v} is not between {lo} and {hi}")),
            None if found.is_some() => self.wrong.push(format!("{name}.{key}: it has to be a number")),
            None => self.wrong.push(format!("{name}.{key}: it is missing")),
        }
        lo
    }

    /// Orders for the printer, one in each line. @knows are the words between braces that get filled in.
    fn orders(&mut self, all: &Map<String, Value>, name: &str, key: &str, knows: &[&str]) -> String {
        let lines = all.get(key).and_then(Value::as_array);
        let lines: Option<Vec<&str>> = lines.and_then(|l| l.iter().map(Value::as_str).collect());
        let Some(lines) = lines.filter(|l| !l.is_empty()) else {
            self.wrong.push(format!("{name}: it is missing, as a list of lines"));
            return String::new();
        };
        for line in &lines {
            if line.contains(['\n', '\r']) {
                self.wrong.push(format!("{name}: one order in each line of the list"));
            }
            let plain = knows.iter().fold(line.to_string(), |l, k| l.replace(k, "0"));
            if plain.contains(['{', '}', '[', ']']) {
                self.wrong
                    .push(format!("{name}: \"{line}\" has something to fill in that is not {}", knows.join(", ")));
            }
        }
        lines.join("\n")
    }
}

const FILLED: [&str; 11] =
    ["{nozzle}", "{cool}", "{bed}", "{feed}", "{x}", "{y}", "{wide}", "{deep}", "{clear}", "{low}", "{plastic}"];

/// Every one that is wrong, one in each line.
pub fn read(text: &str) -> Result<PrinterFile, String> {
    let all: Value = serde_json::from_str(text).map_err(|e| format!("it is not JSON: {e}"))?;
    let all = all.as_object().ok_or("it has to be a group, between braces")?;
    let mut r = Reader { wrong: vec![] };
    let parts = [
        "format", "name", "talks", "bed", "nozzle", "moves", "most", "plastics", "start", "end", "reels", "beside",
        "from",
    ];
    r.only(all, "the file", &parts);
    if all.get("format").and_then(Value::as_u64) != Some(1) {
        r.wrong.push("format: it has to be 1".into());
    }
    let name = all.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    if name.is_empty() || name.contains(['\n', '\r']) {
        r.wrong.push("name: it is missing, in one line".into());
    }
    let talk = match all.get("talks").and_then(Value::as_str) {
        Some("anycubic") => Talk::Anycubic,
        Some("klipper") => Talk::Klipper,
        _ => {
            r.wrong.push("talks: it has to be klipper or anycubic; a Bambu Lab comes with Kode Emu".into());
            Talk::Klipper
        }
    };

    let p = r.part(all, "bed", &["wide", "deep", "high", "corner_out"]);
    let bed = ["wide", "deep", "high"].map(|k| r.number(p, "bed", k, 50., 1000.));
    let corner = p.and_then(|p| p.get("corner_out")).map(|c| {
        let c: Option<Vec<f64>> = c.as_array().and_then(|c| c.iter().map(Value::as_f64).collect());
        c.and_then(|c| <[f64; 2]>::try_from(c).ok()).filter(|c| (0..2).all(|k| (0. ..bed[k] / 2.).contains(&c[k])))
    });
    if corner == Some(None) {
        r.wrong.push("bed.corner_out: two numbers, what is not free from the front left corner".into());
    }
    // The widths and heights of the lines are for this one.
    if all.get("nozzle").and_then(Value::as_f64) != Some(0.4) {
        r.wrong.push("nozzle: only 0.4 is known for now".into());
    }

    let knows = ["accel", "travel", "corner", "retract", "retract_speed", "melts", "ready"];
    let p = r.part(all, "moves", &knows);
    let range = [(500., 30000.), (50., 1000.), (1., 30.), (0., 8.), (5., 120.), (3., 15.), (0., 1800.)];
    let moves = std::array::from_fn(|k| r.number(p, "moves", knows[k], range[k].0, range[k].1));

    let p = r.part(all, "most", &["nozzle", "bed"]);
    let most = [r.number(p, "most", "nozzle", 180., 350.), r.number(p, "most", "bed", 40., 130.)];
    let mut plastics = vec![];
    for (name, p) in all.get("plastics").and_then(Value::as_object).into_iter().flatten() {
        let (at, p) = (format!("plastics.{name}"), p.as_object());
        let knows = ["nozzle", "bed", "density", "fan", "layer"];
        if let Some(p) = p {
            r.only(p, &at, &knows);
        }
        let range = [(150., most[0]), (0., most[1]), (0.8, 2.), (0., 100.), (0., 60.)];
        plastics.push((name.clone(), std::array::from_fn(|k| r.number(p, &at, knows[k], range[k].0, range[k].1))));
    }
    if plastics.is_empty() {
        r.wrong.push("plastics: at least one is needed".into());
    }

    let (start, end) = (r.orders(all, "start", "start", &FILLED), r.orders(all, "end", "end", &FILLED));
    for k in ["{nozzle}", "{bed}"].iter().filter(|k| !start.contains(*k)) {
        r.wrong.push(format!("start: it does not heat with {k}"));
    }
    // Klipper's is a macro that does it all. The others have to say it.
    let says = |order: &str| end.lines().any(|l| l.split(';').next().is_some_and(|l| l.trim() == order));
    if talk == Talk::Anycubic && !(says("M104 S0") && says("M140 S0")) {
        r.wrong.push("end: it does not turn off the heat, with M104 S0 and M140 S0".into());
    }
    for (name, text) in [("start", &start), ("end", &end)] {
        for line in text.lines().filter(|l| l.starts_with("G0 ") || l.starts_with("G1 ")) {
            for (k, axis) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                let to = line.split(' ').find_map(|w| w.strip_prefix(axis)?.parse::<f64>().ok());
                if to.is_some_and(|v| !(0. ..=bed[k]).contains(&v)) {
                    r.wrong.push(format!("{name}: \"{line}\" goes off the bed"));
                }
            }
        }
    }

    let reels = r.part(all, "reels", &["count", "change", "seconds", "purge"]).map(|p| {
        let change = r.orders(p, "reels.change", "change", &["{reel}"]);
        if !change.contains("{reel}") {
            r.wrong.push("reels.change: it does not say which one comes, with {reel}".into());
        }
        let n = r.number(Some(p), "reels", "count", 2., 16.);
        (
            n as usize,
            change,
            r.number(Some(p), "reels", "seconds", 0., 900.),
            r.number(Some(p), "reels", "purge", 0., 2000.),
        )
    });
    let beside = r.part(all, "beside", &["around", "under"]).map(|p| Beside {
        around: r.number(Some(p), "beside", "around", 10., 300.),
        under: r.number(Some(p), "beside", "under", 1., 500.),
    });

    // So that a person can look at where each figure comes from, and nobody makes one up without saying it.
    let from = all.get("from").and_then(Value::as_object);
    for part in ["bed", "moves", "most", "plastics", "start", "end", "reels", "beside"] {
        let told = from.and_then(|f| f.get(part)).and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty());
        if all.contains_key(part) && !told {
            r.wrong.push(format!("from.{part}: where it comes from is missing; if it is a guess, say so"));
        }
    }

    if !r.wrong.is_empty() {
        return Err(r.wrong.join("\n"));
    }
    Ok(PrinterFile {
        name,
        talk,
        bed,
        corner_out: corner.flatten().unwrap_or_default(),
        moves,
        start,
        end,
        plastics,
        reels,
        beside,
    })
}
