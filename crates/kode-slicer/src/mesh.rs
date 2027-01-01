//! The piece as triangles: reading it, laying it down and cutting it in layers.
use geo::{BooleanOps, Coord, LineString, MultiPolygon, Polygon, Simplify};
use rayon::prelude::*;
use std::{collections::HashMap, io::Read};

pub type V = [f64; 3];
pub type Tri = [V; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    a.map(|x| x / l)
}

/// A binary STL, in millimetres.
pub fn read_stl(bytes: &[u8]) -> Result<Vec<Tri>, String> {
    let count = bytes.get(80..84).ok_or("too short for an STL")?;
    let n = u32::from_le_bytes(count.try_into().unwrap()) as usize;
    if bytes.len() < 84 + 50 * n {
        return Err("not a binary STL".into());
    }
    let float = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as f64;
    let at = |i: usize, v: usize, k: usize| float(84 + 50 * i + 12 + 12 * v + 4 * k);
    Ok((0..n).map(|i| std::array::from_fn(|v| std::array::from_fn(|k| at(i, v, k)))).collect())
}

/// What a 3MF puts on its plate, in millimetres.
pub fn read_3mf(bytes: &[u8]) -> Result<Vec<Tri>, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a 3MF: {e}"))?;
    let name = zip.file_names().find(|n| n.to_lowercase().ends_with(".model")).map(str::to_string);
    let mut text = String::new();
    let model = zip.by_name(&name.ok_or("a 3MF with no model")?).map_err(|e| e.to_string())?;
    model.take(MOST).read_to_string(&mut text).map_err(|e| e.to_string())?;
    let doc = roxmltree::Document::parse(&text).map_err(|e| e.to_string())?;
    let scale = match doc.root_element().attribute("unit").unwrap_or("millimeter") {
        "micron" => 1e-3,
        "millimeter" => 1.,
        "centimeter" => 10.,
        "meter" => 1e3,
        "inch" => 25.4,
        "foot" => 304.8,
        unit => return Err(format!("a 3MF in {unit}")),
    };
    let objects = doc.descendants().filter(|n| n.has_tag_name("object"));
    let objects: HashMap<&str, roxmltree::Node> = objects.filter_map(|n| Some((n.attribute("id")?, n))).collect();
    let mut out = vec![];
    for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
        put(item, &objects, 0, &|p| p.map(|x| x * scale), &mut out)?;
    }
    if out.is_empty() {
        return Err("a 3MF with nothing on its plate".into());
    }
    Ok(out)
}

/// A model's text is no longer than this: a zip can hold far more than it says.
const MOST: u64 = 400 << 20;

/// The object that @item names, and those it is made of, where @place leaves them.
fn put(
    item: roxmltree::Node,
    objects: &HashMap<&str, roxmltree::Node>,
    deep: usize,
    place: &dyn Fn(V) -> V,
    out: &mut Vec<Tri>,
) -> Result<(), String> {
    let id = item.attribute("objectid").unwrap_or_default();
    let object = objects.get(id).filter(|_| deep < 8).ok_or_else(|| format!("a 3MF without its object {id}"))?;
    let num = |t: &str| t.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or("a number that is none in a 3MF");
    let m = match item.attribute("transform") {
        None => vec![1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.],
        Some(t) => t.split_whitespace().map(num).collect::<Result<Vec<_>, _>>()?,
    };
    if m.len() != 12 {
        return Err("a 3MF with a transform that is none".into());
    }
    let here = |p: V| place(std::array::from_fn(|k| p[0] * m[k] + p[1] * m[3 + k] + p[2] * m[6 + k] + m[9 + k]));
    let mut points: Vec<V> = vec![];
    for n in object.descendants() {
        let of = |names: [&str; 3]| -> Result<[f64; 3], String> {
            let mut v = [0.; 3];
            for (to, name) in v.iter_mut().zip(names) {
                *to = num(n.attribute(name).unwrap_or_default())?;
            }
            Ok(v)
        };
        match n.tag_name().name() {
            "vertex" => points.push(here(of(["x", "y", "z"])?)),
            "triangle" => {
                let corner = |i: f64| points.get(i as usize).copied().ok_or("a 3MF with a corner that is not there");
                let [a, b, c] = of(["v1", "v2", "v3"])?;
                out.push([corner(a)?, corner(b)?, corner(c)?]);
            }
            "component" => put(n, objects, deep + 1, &here, out)?,
            _ => {}
        }
    }
    Ok(())
}

pub fn volume(t: &[Tri]) -> f64 {
    (t.iter().map(|q| dot(q[0], cross(q[1], q[2]))).sum::<f64>() / 6.).abs()
}

pub fn bounds(t: &[Tri]) -> (V, V) {
    let end = |k: usize, from: f64, f: fn(f64, f64) -> f64| t.iter().flatten().map(|p| p[k]).fold(from, f);
    (std::array::from_fn(|k| end(k, f64::MAX, f64::min)), std::array::from_fn(|k| end(k, f64::MIN, f64::max)))
}

/// The same piece with its corner at the origin.
fn settle(t: &mut [Tri]) {
    let (lo, _) = bounds(t);
    t.iter_mut().flatten().for_each(|p| *p = sub(*p, lo));
}

/// The piece lying on each of the faces that look best for it.
pub fn ways(t: &[Tri]) -> Vec<Vec<Tri>> {
    let mut faces: HashMap<[i32; 3], f64> = HashMap::new();
    for q in t {
        let n = cross(sub(q[1], q[0]), sub(q[2], q[0]));
        let area = dot(n, n).sqrt();
        if area > 1e-9 {
            *faces.entry(n.map(|x| (x / area * 100.).round() as i32)).or_default() += area / 2.;
        }
    }
    let mut faces: Vec<_> = faces.into_iter().collect();
    faces.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut tries: Vec<(f64, Vec<Tri>)> = faces
        .par_iter()
        .take(40)
        .map(|(n, _)| {
            let z = unit(n.map(|x| -x as f64));
            let x = unit(cross(if z[0].abs() < 0.9 { [1., 0., 0.] } else { [0., 1., 0.] }, z));
            let turn = [x, cross(z, x), z];
            let mut m: Vec<Tri> = t.iter().map(|q| q.map(|p| turn.map(|r| dot(r, p)))).collect();
            settle(&mut m);
            (burden(&m), m)
        })
        .collect();
    tries.sort_by(|a, b| a.0.total_cmp(&b.0));
    tries.into_iter().take(8).map(|t| t.1).collect()
}

/// At a glance, how bad it is to print it as it lies: what is in the air, a small foot, height.
fn burden(t: &[Tri]) -> f64 {
    let (mut foot, mut air, mut high) = (0., 0., 0f64);
    for q in t {
        let c = cross(sub(q[1], q[0]), sub(q[2], q[0]));
        let area = dot(c, c).sqrt();
        if area < 1e-9 {
            continue;
        }
        let top = q.iter().map(|p| p[2]).fold(0., f64::max);
        high = high.max(top);
        let down = -c[2] / area;
        if down > 0.99 && top < 0.05 {
            foot += area / 2.;
        } else if down > 0.72 {
            air += area / 2. * down * (2. + (q[0][2] + q[1][2] + q[2][2]) / 3.);
        }
    }
    air * 0.3 + high * 10. + 2e5 / (foot + 20.)
}

/// What there is of the piece at each of @heights.
pub fn cut(t: &[Tri], heights: &[f64]) -> Vec<MultiPolygon> {
    heights.par_iter().map(|z| cut_one(t, *z)).collect()
}

fn cut_one(t: &[Tri], z: f64) -> MultiPolygon {
    type Key = (i64, i64);
    let key = |p: Coord| -> Key { ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64) };
    let mut next: HashMap<Key, Vec<(Key, Coord)>> = HashMap::new();
    for q in t {
        let up = q.map(|p| p[2] >= z);
        if up[0] == up[1] && up[1] == up[2] {
            continue;
        }
        // Always from the same end, so that the two triangles of an edge agree.
        let at = |a: V, b: V| {
            let (a, b) = if (a[2], a[0], a[1]) < (b[2], b[0], b[1]) { (a, b) } else { (b, a) };
            let k = (z - a[2]) / (b[2] - a[2]);
            Coord { x: a[0] + k * (b[0] - a[0]), y: a[1] + k * (b[1] - a[1]) }
        };
        let (mut from, mut to) = (Coord::zero(), Coord::zero());
        for i in 0..3 {
            let j = (i + 1) % 3;
            match (up[i], up[j]) {
                (true, false) => from = at(q[i], q[j]),
                (false, true) => to = at(q[i], q[j]),
                _ => {}
            }
        }
        if key(from) != key(to) {
            next.entry(key(from)).or_default().push((key(to), to));
        }
    }
    let mut starts: Vec<Key> = next.keys().copied().collect();
    starts.sort();
    let mut all = MultiPolygon(vec![]);
    for start in starts {
        loop {
            let (mut at, mut ring) = (start, vec![]);
            while let Some((k, p)) = next.get_mut(&at).and_then(Vec::pop) {
                ring.push(p);
                at = k;
                if at == start {
                    break;
                }
            }
            if ring.is_empty() {
                break;
            }
            if at == start && ring.len() > 2 {
                all = all.xor(&Polygon::new(LineString(ring), vec![]));
            }
        }
    }
    all.simplify(0.005)
}
