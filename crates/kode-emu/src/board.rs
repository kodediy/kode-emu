//! What the window shows of a project's circuit board (ui/board.js), taken from
//! KiCad's own files as they are now: its copper and what each bit of it is
//! joined to, its schematic's sheets and the parts on them, read here; and the
//! drawings, the 3D model and the checks, which Kelvin makes ([`crate::pcb`]) and
//! are kept until the files change. Nothing here changes a file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::pcb::{kelvin, original};

// ---- KiCad's files: lists in brackets ----------------------------------------

#[derive(Debug)]
enum Is {
    Word(String),
    List(Vec<Is>),
}

/// The one list that @text is.
fn read(text: &str) -> Result<Is, String> {
    let mut open: Vec<Vec<Is>> = vec![];
    let mut rest = text.char_indices().peekable();
    while let Some((at, c)) = rest.next() {
        let is = match c {
            '(' => {
                open.push(vec![]);
                continue;
            }
            ')' => Is::List(open.pop().ok_or("a bracket too many")?),
            '"' => {
                let mut word = String::new();
                loop {
                    match rest.next().ok_or("a text with no end")?.1 {
                        '"' => break,
                        '\\' => match rest.next().ok_or("a text with no end")?.1 {
                            'n' => word.push('\n'),
                            't' => word.push('\t'),
                            c => word.push(c),
                        },
                        c => word.push(c),
                    }
                }
                Is::Word(word)
            }
            c if c.is_whitespace() => continue,
            _ => {
                let mut end = at + c.len_utf8();
                while let Some((i, c)) = rest.next_if(|(_, c)| !c.is_whitespace() && !"()".contains(*c)) {
                    end = i + c.len_utf8();
                }
                Is::Word(text[at..end].into())
            }
        };
        match open.last_mut() {
            Some(l) => l.push(is),
            None => return Ok(is),
        }
    }
    Err("it is not whole".into())
}

impl Is {
    fn list(&self) -> &[Is] {
        if let Is::List(l) = self {
            l
        } else {
            &[]
        }
    }
    fn word(&self) -> &str {
        if let Is::Word(w) = self {
            w
        } else {
            ""
        }
    }
    /// The @i-th word of it, its name being the first.
    fn at(&self, i: usize) -> &str {
        self.list().get(i).map_or("", Is::word)
    }
    fn num(&self, i: usize) -> f64 {
        self.at(i).parse().unwrap_or(0.0)
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Is> {
        self.list().iter().filter(move |x| x.at(0) == name)
    }
    fn one(&self, name: &str) -> Option<&Is> {
        self.list().iter().find(|x| x.at(0) == name)
    }
    /// The first word of its @name.
    fn say(&self, name: &str) -> &str {
        self.one(name).map_or("", |x| x.at(1))
    }
    fn xy(&self, name: &str) -> [f64; 2] {
        self.one(name).map_or([0.0; 2], |x| [x.num(1), x.num(2)])
    }
    fn property(&self, name: &str) -> &str {
        self.all("property").find(|p| p.at(1) == name).map_or("", |p| p.at(2))
    }
    fn points(&self) -> Vec<[f64; 2]> {
        self.one("pts").map(|p| p.all("xy").map(|x| [x.num(1), x.num(2)]).collect()).unwrap_or_default()
    }
}

/// To a thousandth of a millimetre: a third of the page's bytes.
fn short(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}
fn shorts(v: &[[f64; 2]]) -> Value {
    json!(v.iter().map(|p| [short(p[0]), short(p[1])]).collect::<Vec<_>>())
}

/// @p turned @degrees as KiCad does, anticlockwise with y down.
fn turned(p: [f64; 2], degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [p[0] * c + p[1] * s, -p[0] * s + p[1] * c]
}

// ---- The board ---------------------------------------------------------------

/// Its layers of copper from the front to the back, and what is on them, each
/// with the number of its net in `nets`, 0 for none.
fn copper(board: &Is) -> Value {
    let mut layers: Vec<(&str, &str)> = board
        .one("layers")
        .map(|l| l.list().iter().filter(|x| x.at(1).ends_with(".Cu")).map(|x| (x.at(1), x.at(3))).collect())
        .unwrap_or_default();
    layers.sort_by_key(|(id, _)| match *id {
        "F.Cu" => 0,
        "B.Cu" => 1000,
        id => id.trim_start_matches("In").trim_end_matches(".Cu").parse().unwrap_or(999),
    });
    let layer = |id: &str| layers.iter().position(|(l, _)| *l == id);
    let mut nets = vec![String::new()];
    let mut known = HashMap::new();
    // Up to KiCad 9 a net is a number and, beside it or in a list, its name.
    let named: HashMap<&str, &str> = board.all("net").map(|n| (n.at(1), n.at(2))).collect();
    let mut net = |of: &Is| {
        let Some(n) = of.one("net") else { return 0 };
        let name = if n.list().len() > 2 { n.at(2) } else { named.get(n.at(1)).copied().unwrap_or(n.at(1)) };
        if name.is_empty() {
            return 0;
        }
        *known.entry(name.to_string()).or_insert_with(|| {
            nets.push(name.into());
            nets.len() - 1
        })
    };
    let (mut tracks, mut vias, mut pads, mut zones) = (vec![], vec![], vec![], vec![]);
    for t in board.list().iter().filter(|x| ["segment", "arc"].contains(&x.at(0))) {
        let Some(l) = layer(t.say("layer")) else { continue };
        let mut pts = vec![t.xy("start"), t.xy("end")];
        if t.at(0) == "arc" {
            pts.insert(1, t.xy("mid"));
        }
        tracks.push(json!({"pts": shorts(&pts), "w": t.xy("width")[0], "layer": l, "net": net(t)}));
    }
    for v in board.all("via") {
        let [x, y] = v.xy("at");
        vias.push(json!({"at": [short(x), short(y)], "d": v.xy("size")[0], "hole": v.xy("drill")[0], "net": net(v)}));
    }
    for z in board.all("zone").filter(|z| z.one("keepout").is_none()) {
        let n = net(z);
        for f in z.all("filled_polygon") {
            if let Some(l) = layer(f.say("layer")) {
                zones.push(json!({"pts": shorts(&f.points()), "layer": l, "net": n}));
            }
        }
    }
    for f in board.all("footprint") {
        let (at, turn) = (f.xy("at"), f.one("at").map_or(0.0, |a| a.num(3)));
        for p in f.all("pad") {
            let on = |l: &str| {
                p.one("layers").is_some_and(|on| {
                    let mut on = on.list().iter().skip(1).map(Is::word);
                    on.any(|x| x == l || x == "*.Cu" || (x == "F&B.Cu" && ["F.Cu", "B.Cu"].contains(&l)))
                })
            };
            let on: Vec<usize> = (0..layers.len()).filter(|i| on(layers[*i].0)).collect();
            let hole = p.one("drill").map_or([0.0; 2], |d| {
                let i = 1 + usize::from(d.at(1) == "oval");
                [d.num(i), if d.num(i + 1) > 0.0 { d.num(i + 1) } else { d.num(i) }]
            });
            if on.is_empty() && hole[0] == 0.0 {
                continue;
            }
            let by = turned(p.xy("at"), turn);
            let mut is = json!({
                "at": [short(at[0] + by[0]), short(at[1] + by[1])], "turn": p.one("at").map_or(0.0, |a| a.num(3)),
                "size": p.xy("size"), "shape": p.at(3), "layers": on, "net": net(p), "ref": f.property("Reference"), "pad": p.at(1),
            });
            if hole[0] > 0.0 {
                is["hole"] = json!(hole);
            }
            if p.at(3) == "roundrect" {
                is["round"] = json!(p.xy("roundrect_rratio")[0]);
            }
            let polys: Vec<Value> = p
                .one("primitives")
                .map(|x| x.all("gr_poly").map(|g| shorts(&g.points())).collect())
                .unwrap_or_default();
            if !polys.is_empty() {
                is["polys"] = json!(polys);
            }
            pads.push(is);
        }
    }
    let layers: Vec<Value> =
        layers.iter().map(|(id, name)| json!({"id": id, "name": if name.is_empty() { id } else { name }})).collect();
    // The colour that each side is painted, by its name or as #rrggbb; "" is KiCad's own, green.
    let paint = |side: &str| {
        let stack = board.one("setup").and_then(|s| s.one("stackup"));
        stack.and_then(|s| s.all("layer").find(|l| l.at(1) == side)).map_or("", |l| l.say("color")).to_string()
    };
    // What is only copper, as an antenna: it is not bought nor put in its place, and has no model.
    let bare: Vec<&str> = board
        .all("footprint")
        .filter(|f| {
            let not = |what: &str| f.one("attr").is_some_and(|a| a.list().iter().any(|w| w.word() == what));
            f.one("model").is_none() && not("exclude_from_bom") && not("exclude_from_pos_files")
        })
        .map(|f| f.property("Reference"))
        .collect();
    json!({"outline": outline(board), "mask": [paint("F.Mask"), paint("B.Mask")], "bare": bare, "layers": layers, "nets": nets, "tracks": tracks, "vias": vias, "pads": pads, "zones": zones})
}

/// The box around the board's outline, [x, y, w, h]; nothing, if it has none.
fn outline(board: &Is) -> Option<[f64; 4]> {
    let (mut least, mut most) = ([f64::MAX; 2], [f64::MIN; 2]);
    let mut take = |p: [f64; 2]| {
        for i in 0..2 {
            least[i] = least[i].min(p[i]);
            most[i] = most[i].max(p[i]);
        }
    };
    let whole = |p: [f64; 2]| p;
    let mut line = |x: &Is, to: &dyn Fn([f64; 2]) -> [f64; 2]| {
        if x.say("layer") != "Edge.Cuts" {
            return;
        }
        let (from, end) = (x.xy("start"), x.xy("end"));
        match x.at(0).split_once('_').map_or("", |(_, kind)| kind) {
            "line" => [from, end].into_iter().for_each(|p| take(to(p))),
            "rect" => [from, [end[0], from[1]], end, [from[0], end[1]]].into_iter().for_each(|p| take(to(p))),
            "circle" => {
                let (c, r) = (x.xy("center"), (end[0] - x.xy("center")[0]).hypot(end[1] - x.xy("center")[1]));
                let c = to(c);
                take([c[0] - r, c[1] - r]);
                take([c[0] + r, c[1] + r]);
            }
            "arc" => arc([to(from), to(x.xy("mid")), to(end)]).into_iter().for_each(&mut take),
            _ => x.points().into_iter().for_each(|p| take(to(p))),
        }
    };
    board.list().iter().filter(|x| x.at(0).starts_with("gr_")).for_each(|x| line(x, &whole));
    for f in board.all("footprint") {
        let (at, turn) = (f.xy("at"), f.one("at").map_or(0.0, |a| a.num(3)));
        let its = |p: [f64; 2]| {
            let by = turned(p, turn);
            [at[0] + by[0], at[1] + by[1]]
        };
        f.list().iter().filter(|x| x.at(0).starts_with("fp_")).for_each(|x| line(x, &its));
    }
    (least[0] <= most[0]).then(|| [least[0], least[1], most[0] - least[0], most[1] - least[1]].map(short))
}

/// The ends of an arc through three points, and what of its circle's four sides is on it.
fn arc([a, b, c]: [[f64; 2]; 3]) -> Vec<[f64; 2]> {
    let mut all = vec![a, b, c];
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-9 {
        return all;
    }
    let far = |p: [f64; 2]| p[0] * p[0] + p[1] * p[1];
    let x = (far(a) * (b[1] - c[1]) + far(b) * (c[1] - a[1]) + far(c) * (a[1] - b[1])) / d;
    let y = (far(a) * (c[0] - b[0]) + far(b) * (a[0] - c[0]) + far(c) * (b[0] - a[0])) / d;
    let (r, side) = ((a[0] - x).hypot(a[1] - y), |p: [f64; 2]| {
        ((c[0] - a[0]) * (p[1] - a[1]) - (c[1] - a[1]) * (p[0] - a[0])).signum()
    });
    // On the arc is what is on its middle's side of the line between its ends.
    let sides = [[x + r, y], [x - r, y], [x, y + r], [x, y - r]];
    all.extend(sides.into_iter().filter(|p| side(*p) == side(b)));
    all
}

// ---- The schematic -----------------------------------------------------------

/// A sheet: its number as KiCad prints it, its name, and the parts on it.
struct Sheet {
    page: String,
    /// Its name after those it is in, as the file it is drawn in is called.
    file: String,
    said: Value,
}

/// The sheet of @file, which is @path of the project's, and those in it; @names are those it is in, and its own.
fn sheets(
    file: &Path,
    names: &[String],
    page: &str,
    path: &str,
    deep: usize,
    all: &mut Vec<Sheet>,
) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let is = read(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let path = if path.is_empty() { format!("/{}", is.say("uuid")) } else { path.into() };
    let kinds: HashMap<&str, &Is> =
        is.one("lib_symbols").map(|l| l.all("symbol").map(|s| (s.at(1), s)).collect()).unwrap_or_default();
    let mut parts = vec![];
    for s in is.all("symbol") {
        let named = |n: &str| s.property(n).to_string();
        // One sheet's file may be in the project more than once, each time with other names.
        let here = s
            .one("instances")
            .into_iter()
            .flat_map(|i| i.all("project"))
            .flat_map(|p| p.all("path"))
            .find(|p| p.at(1) == path);
        let reference = here.map_or_else(|| named("Reference"), |p| p.say("reference").into());
        // A name for a power's net, and a flag, are no parts.
        if reference.starts_with('#') || reference.is_empty() {
            continue;
        }
        let unit = here.map_or("", |p| p.say("unit"));
        let unit = if unit.is_empty() { s.say("unit") } else { unit };
        let kind = kinds.get(if s.say("lib_name").is_empty() { s.say("lib_id") } else { s.say("lib_name") });
        let Some([x0, y0, x1, y1]) = kind.and_then(|k| around(k, unit, s)) else { continue };
        const OWN: [&str; 5] = ["Reference", "Value", "Footprint", "Datasheet", "Description"];
        let more: Vec<[&str; 2]> = s
            .all("property")
            .map(|p| [p.at(1), p.at(2)])
            .filter(|[n, v]| !OWN.contains(n) && !n.starts_with("ki_") && !v.is_empty() && *v != "~")
            .collect();
        parts.push(json!({
            "ref": reference, "value": named("Value"), "about": named("Description"), "footprint": named("Footprint"),
            "datasheet": named("Datasheet"), "more": more, "box": [short(x0), short(y0), short(x1 - x0), short(y1 - y0)],
        }));
    }
    let number = is.one("sheet_instances").and_then(|i| i.one("path")).map_or("", |p| p.say("page"));
    let page = if !page.is_empty() {
        page
    } else if number.is_empty() {
        "1"
    } else {
        number
    };
    all.push(Sheet { page: page.into(), file: names.join("-"), said: json!({"name": names.last(), "parts": parts}) });
    if deep > 20 || all.len() > 200 {
        return Err("its sheets go round".into());
    }
    for s in is.all("sheet") {
        // The names had a space up to KiCad 6.
        let named =
            |a: &str, b: &str| Some(s.property(a)).filter(|v| !v.is_empty()).unwrap_or(s.property(b)).to_string();
        let (name, inside) = (named("Sheetname", "Sheet name"), named("Sheetfile", "Sheet file"));
        let page = s
            .one("instances")
            .into_iter()
            .flat_map(|i| i.all("project"))
            .flat_map(|p| p.all("path"))
            .find(|p| p.at(1) == path)
            .map_or("", |p| p.say("page"));
        let under = file.parent().expect("a file is in a folder").join(inside);
        sheets(&under, &[names, &[name]].concat(), page, &format!("{path}/{}", s.say("uuid")), deep + 1, all)?;
    }
    Ok(())
}

/// Where symbol @s, of @kind, is on its sheet: x0, y0, x1, y1, its pins too.
fn around(kind: &Is, unit: &str, s: &Is) -> Option<[f64; 4]> {
    let mut pts: Vec<[f64; 2]> = vec![];
    for part in kind.all("symbol") {
        // NAME_UNIT_BODY; unit 0 is in all of them.
        let mut of = part.at(1).rsplitn(3, '_');
        let (body, u) = (of.next().unwrap_or(""), of.next().unwrap_or(""));
        if (u != "0" && u != unit) || body == "2" {
            continue;
        }
        for d in part.list() {
            match d.at(0) {
                "rectangle" => pts.extend([d.xy("start"), d.xy("end")]),
                "polyline" | "bezier" => pts.extend(d.points()),
                "arc" => pts.extend([d.xy("start"), d.xy("mid"), d.xy("end")]),
                "circle" => {
                    let ([x, y], r) = (d.xy("center"), d.xy("radius")[0]);
                    pts.extend([[x - r, y - r], [x + r, y + r]]);
                }
                "pin" => pts.push(d.xy("at")),
                _ => {}
            }
        }
    }
    let at = s.one("at")?;
    let mirror = s.say("mirror");
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in &pts {
        // In the library y goes up.
        let mut q = turned([p[0], -p[1]], at.num(3));
        match mirror {
            "x" => q[1] = -q[1],
            "y" => q[0] = -q[0],
            _ => {}
        }
        let q = [q[0] + at.num(1), q[1] + at.num(2)];
        b = [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])];
    }
    (!pts.is_empty()).then_some(b)
}

// ---- What the window asks for ------------------------------------------------

/// The project's board, if it has one.
pub fn of(root: &Path) -> Option<PathBuf> {
    original(root).ok().filter(|f| f.is_file())
}

/// Another when any of its files changes; None, there is no board.
pub fn version(root: &Path) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let file = of(root)?;
    let mut all: Vec<_> = std::fs::read_dir(file.parent()?)
        .ok()?
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            [".kicad_pro", ".kicad_sch", ".kicad_pcb", ".kicad_dru"].iter().any(|x| name.ends_with(x))
        })
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?, e.metadata().ok()?.len())))
        .collect();
    all.sort();
    let mut h = std::hash::DefaultHasher::new();
    (all, env!("CARGO_PKG_VERSION")).hash(&mut h);
    Some(format!("{:016x}", h.finish()))
}

/// All that is read here of the board of the project in @root.
pub fn about(root: &Path) -> Result<Value, String> {
    let version = version(root).ok_or("the project has no board")?;
    let file = of(root).ok_or("the project has no board")?;
    let mut said = json!({"version": version, "name": file.file_stem().map(|n| n.to_string_lossy()), "sheets": []});
    let schematic = file.with_extension("kicad_sch");
    if schematic.is_file() {
        said["sheets"] = json!(pages(&schematic)?.into_iter().map(|s| s.said).collect::<Vec<_>>());
    }
    let board = file.with_extension("kicad_pcb");
    if board.is_file() {
        let text = std::fs::read_to_string(&board).map_err(|e| format!("{}: {e}", board.display()))?;
        said["copper"] = copper(&read(&text).map_err(|e| format!("{}: {e}", board.display()))?);
    }
    Ok(said)
}

/// The schematic's sheets, as KiCad numbers them.
fn pages(schematic: &Path) -> Result<Vec<Sheet>, String> {
    let name = schematic.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut all = vec![];
    sheets(schematic, &[name], "", "", 0, &mut all)?;
    all.sort_by_key(|s| s.page.parse::<u32>().unwrap_or(u32::MAX));
    Ok(all)
}

/// How each is asked for, what it is, and how Kelvin makes it.
fn how(part: &str, file: &Path) -> Option<(&'static str, Vec<String>, PathBuf)> {
    let board = file.with_extension("kicad_pcb");
    let line = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
    let drawn = |layer: &str| {
        // On its whole page, so that it is in the board's own millimetres.
        line(&format!("pcb export svg --mode-single --page-size-mode 1 --exclude-drawing-sheet --layers {layer} -o"))
    };
    Some(match part {
        "front.svg" => ("image/svg+xml", drawn("F.Silkscreen"), board),
        "back.svg" => ("image/svg+xml", drawn("B.Silkscreen"), board),
        "edge.svg" => ("image/svg+xml", drawn("Edge.Cuts"), board),
        "board.glb" => ("model/gltf-binary", line("pcb export glb --studio -f --px-per-mm 40 -o"), board),
        "drc.json" => ("application/json", line("pcb drc --format json --schematic-parity -o"), board),
        "erc.json" => ("application/json", line("sch erc --format json -o"), file.with_extension("kicad_sch")),
        sheet if sheet.starts_with("sheet-") && sheet.ends_with(".svg") => {
            ("image/svg+xml", line("sch export svg -o"), file.with_extension("kicad_sch"))
        }
        _ => return None,
    })
}

/// @board for its 3D model to be made from: a copy of it in @dir with copies of the parts' models whose faces
/// have colours of their own. Kelvin 0.3.2 does not see one that is put over the colour of the whole part, and it
/// does see it as that face's only one. None when it can be made as it is.
fn coloured(board: &Path, dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(board).ok()?;
    let project = board.parent()?.to_string_lossy().into_owned();
    let theirs = crate::pcb::theirs();
    let folder = |name: &str| match name {
        "KIPRJMOD" => Some(project.clone()),
        _ => theirs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).or_else(|| std::env::var(name).ok()),
    };
    let named: std::collections::BTreeSet<&str> =
        text.split("(model \"").skip(1).filter_map(|m| m.split('"').next()).collect();
    let (mut said, mut copies) = (text.clone(), 0);
    for (i, name) in named.iter().enumerate() {
        let is = match name.strip_prefix("${").and_then(|n| n.split_once('}')) {
            Some((var, rest)) => folder(var).map(|f| PathBuf::from(f + rest)),
            None => Some(PathBuf::from(name)).filter(|p| p.is_absolute()),
        };
        let Some(is) = is else { continue };
        let kind = is.extension().map(|e| e.to_string_lossy().to_lowercase());
        let steps = matches!(kind.as_deref(), Some("step" | "stp"));
        let own = steps.then(|| std::fs::read(&is).ok()).flatten().and_then(|m| faces(&String::from_utf8_lossy(&m)));
        let to = match own {
            Some(own) => {
                let to = dir.join(format!("{i}.step"));
                std::fs::write(&to, own).ok()?;
                copies += 1;
                to
            }
            // Beside the project, as it is no longer.
            None if name.starts_with("${KIPRJMOD}") => is,
            None => continue,
        };
        said = said.replace(&format!("(model \"{name}\""), &format!("(model \"{}\"", to.display()));
    }
    if copies == 0 {
        return None;
    }
    let copy = dir.join(board.file_name()?);
    std::fs::write(&copy, said).ok()?;
    // What its texts are filled with.
    let _ = std::fs::copy(board.with_extension("kicad_pro"), copy.with_extension("kicad_pro"));
    Some(copy)
}

/// A STEP model with each colour that is put over another as the only one there; None if it has none.
fn faces(step: &str) -> Option<String> {
    const OVER: &str = "OVER_RIDING_STYLED_ITEM(";
    step.contains(OVER).then(|| {
        let mut all = step.split(OVER);
        let mut said = all.next().unwrap_or_default().to_string();
        for one in all {
            let (its, rest) = one.split_once(';').unwrap_or((one, ""));
            // Its last word is the colour that it is over.
            let its = its.rsplit_once(',').map_or(its, |(kept, _)| kept);
            said += &format!("STYLED_ITEM({its});{rest}");
        }
        said
    })
}

/// @part of the board, as it is at @version: made the first time, which for a
/// 3D model with many parts is most of a minute. Its kind, and its bytes.
pub fn part(root: &Path, part: &str, version: &str) -> Result<(&'static str, Vec<u8>), String> {
    let file = of(root).ok_or("the project has no board")?;
    if self::version(root).as_deref() != Some(version) {
        return Err("the board has changed".into());
    }
    let (kind, args, from) = how(part, &file).ok_or_else(|| format!("a board has no {part}"))?;
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&file, &mut h);
    let kept = crate::emu::cache_dir().join("pcb/seen").join(format!("{:016x}", std::hash::Hasher::finish(&h)));
    let dir = kept.join(version);
    let at = dir.join(part);
    if let Ok(b) = std::fs::read(&at) {
        return Ok((kind, b));
    }
    // Only what the board is now is kept.
    for old in std::fs::read_dir(&kept).into_iter().flatten().flatten().filter(|d| d.file_name() != *version) {
        let _ = std::fs::remove_dir_all(old.path());
    }
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let made = dir.join(format!(".{}-{n}", std::process::id()));
    std::fs::create_dir_all(&made).map_err(|e| format!("{}: {e}", made.display()))?;
    // A schematic's are made all at once in a folder, each with a name of its own.
    let sheets = part.starts_with("sheet-");
    let to = if sheets { made.clone() } else { made.join(part) };
    let from = if part == "board.glb" { coloured(&from, &made).unwrap_or(from) } else { from };
    let ran = kelvin()?.args(args).arg(&to).arg(&from).current_dir(&made).output().map_err(|e| e.to_string())?;
    if sheets {
        // Of a sheet's name, a file's has what can be in a file's.
        let plain = |n: &str| n.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let drawn: Vec<PathBuf> = std::fs::read_dir(&made).into_iter().flatten().flatten().map(|e| e.path()).collect();
        for (i, s) in pages(&from)?.iter().enumerate() {
            let its =
                drawn.iter().find(|p| p.file_stem().is_some_and(|n| plain(&n.to_string_lossy()) == plain(&s.file)));
            if let Some(p) = its {
                let _ = std::fs::rename(p, dir.join(format!("sheet-{i}.svg")));
            }
        }
    } else {
        let _ = std::fs::rename(&to, &at);
    }
    let done = match std::fs::read(&at) {
        Ok(b) if !b.is_empty() => Ok((kind, b)),
        _ => Err(String::from_utf8_lossy(&ran.stderr).lines().last().unwrap_or("it was not made").to_string()),
    };
    let _ = std::fs::remove_dir_all(&made);
    done
}

/// What is about this computer's libraries, and not about the board: a board is
/// whole without them.
const OURS: [&str; 5] = [
    "lib_footprint_issues",
    "lib_footprint_mismatch",
    "lib_symbol_issues",
    "lib_symbol_mismatch",
    "footprint_link_issues",
];

/// What KiCad's checks find wrong at @version: `errors`, each with `what` and `where`, and how many `warnings`.
pub fn check(root: &Path, version: &str) -> Result<Value, String> {
    let file = of(root).ok_or("the project has no board")?;
    let (mut errors, mut warnings) = (vec![], 0);
    for (name, ext) in [("erc.json", "kicad_sch"), ("drc.json", "kicad_pcb")] {
        if !file.with_extension(ext).is_file() {
            continue;
        }
        let said: Value = serde_json::from_slice(&part(root, name, version)?.1).map_err(|e| e.to_string())?;
        let mut all: Vec<&Value> = vec![];
        for list in ["violations", "unconnected_items", "schematic_parity"] {
            all.extend(said[list].as_array().into_iter().flatten());
        }
        for sheet in said["sheets"].as_array().into_iter().flatten() {
            all.extend(sheet["violations"].as_array().into_iter().flatten());
        }
        for v in all {
            if OURS.contains(&v["type"].as_str().unwrap_or("")) || v["excluded"] == json!(true) {
                continue;
            }
            if v["severity"] == "error" {
                let of: Vec<&str> =
                    v["items"].as_array().into_iter().flatten().filter_map(|i| i["description"].as_str()).collect();
                errors.push(json!({"what": v["description"], "where": of}));
            } else {
                warnings += 1;
            }
        }
    }
    Ok(json!({"errors": errors, "warnings": warnings}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_as_lists_and_words() {
        let is = read("(a \"b (c) \\\"d\\\"\" (e -1.5 é)\n (f))").unwrap();
        assert_eq!((is.at(1), is.xy("e")[0], is.one("e").unwrap().at(2)), ("b (c) \"d\"", -1.5, "é"));
        assert!(read("(a (b)").is_err() && read(")").is_err() && read("(a \"").is_err());
    }

    #[test]
    fn a_boards_box_is_that_of_its_outline() {
        // 20 x 10, with its right end round, and something on another layer that does not count.
        let is = read(
            "(kicad_pcb (gr_line (start 10 10) (end 25 10) (layer \"Edge.Cuts\")) (gr_arc (start 25 10) (mid 30 15) (end 25 20) (layer \"Edge.Cuts\")) (gr_line (start 25 20) (end 10 20) (layer \"Edge.Cuts\")) (gr_line (start 0 0) (end 90 90) (layer \"F.SilkS\")))",
        );
        assert_eq!(outline(&is.unwrap()), Some([10.0, 10.0, 20.0, 10.0]));
        assert_eq!(outline(&read("(kicad_pcb)").unwrap()), None);
    }

    #[test]
    fn a_faces_colour_is_its_only_one() {
        let step = "#1=STYLED_ITEM('',(#2),#9);\n#3=OVER_RIDING_STYLED_ITEM('',(#4),\n  #11,#1);\n#5=X;";
        assert_eq!(faces(step).unwrap(), "#1=STYLED_ITEM('',(#2),#9);\n#3=STYLED_ITEM('',(#4),\n  #11);\n#5=X;");
        assert!(faces("#1=STYLED_ITEM('',(#2),#9);").is_none());
    }

    #[test]
    fn copper_is_where_it_is_and_knows_its_net() {
        let is = read(
            r#"(kicad_pcb (layers (0 "F.Cu" signal "Top") (2 "B.Cu" signal) (4 "In1.Cu" power) (25 "Edge.Cuts" user))
            (net 0 "") (net 1 "GND")
            (footprint "x" (layer "F.Cu") (at 10 20 90) (property "Reference" "U1")
              (pad "3" smd roundrect (at 1 0 90) (size 2 1) (layers "F.Cu" "F.Mask") (roundrect_rratio 0.25) (net "SDA"))
              (pad "4" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu") (net 1 "GND"))
              (pad "" smd rect (at 0 0) (size 1 1) (layers "F.Paste")))
            (segment (start 0 0) (end 1 0) (width 0.2) (layer "B.Cu") (net 1))
            (via (at 1 0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "SDA"))
            (zone (net "GND") (layer "In1.Cu") (filled_polygon (layer "In1.Cu") (pts (xy 0 0) (xy 1 0) (xy 1 1)))))"#,
        )
        .unwrap();
        let c = copper(&is);
        let ids: Vec<&str> = c["layers"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["F.Cu", "In1.Cu", "B.Cu"]);
        assert_eq!(c["layers"][0]["name"], "Top");
        // One to its right, in a part turned a quarter to the left, is above.
        assert_eq!(c["pads"][0]["at"], json!([10.0, 19.0]));
        assert_eq!(c["pads"].as_array().unwrap().len(), 2);
        assert_eq!(c["pads"][1]["layers"], json!([0, 1, 2]));
        let net = |v: &Value| c["nets"][v["net"].as_u64().unwrap() as usize].as_str().unwrap().to_string();
        assert_eq!([net(&c["tracks"][0]), net(&c["zones"][0]), net(&c["pads"][1])], ["GND"; 3]);
        assert_eq!([net(&c["vias"][0]), net(&c["pads"][0])], ["SDA"; 2]);
    }
}
