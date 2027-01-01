//! The pieces as the printer's screen shows them: a small picture, drawn here, with nothing behind.
use crate::mesh::Tri;
use geo::Coord;

const COLOUR: [f64; 3] = [242., 242., 240.];

/// Seen from the front, the right and above.
pub fn png(pieces: &[Vec<Tri>], places: &[Coord], side: usize) -> Result<Vec<u8>, String> {
    let (c, s) = (0.5f64.sqrt(), 0.5f64);
    let up = (1. - s * s).sqrt();
    let see = |p: [f64; 3]| {
        let (x, y) = ((p[0] + p[1]) * c, (p[1] - p[0]) * c);
        [x, y * s + p[2] * up, p[2] * s - y * up] // right, up, near
    };
    let mut all: Vec<Tri> = vec![];
    for (t, at) in pieces.iter().zip(places) {
        let lo = crate::mesh::bounds(t).0;
        let put = |p: [f64; 3]| [p[0] - lo[0] + at.x, p[1] - lo[1] + at.y, p[2] - lo[2]];
        all.extend(t.iter().map(|t| t.map(|p| see(put(p)))));
    }
    let edge = |k: usize, f: fn(f64, f64) -> f64, from: f64| all.iter().flatten().map(|p| p[k]).fold(from, f);
    let (x0, x1) = (edge(0, f64::min, f64::MAX), edge(0, f64::max, f64::MIN));
    let (y0, y1) = (edge(1, f64::min, f64::MAX), edge(1, f64::max, f64::MIN));
    // Three times as big, and then each dot is the middle of nine.
    let n = side * 3;
    let scale = n as f64 * 0.88 / (x1 - x0).max(y1 - y0);
    let mid = n as f64 / 2.;
    let mut dots = vec![(f64::MIN, 0f64); n * n];
    for t in &all {
        let p = t.map(|p| [mid + (p[0] - (x0 + x1) / 2.) * scale, mid - (p[1] - (y0 + y1) / 2.) * scale, p[2] * scale]);
        let [a, b, c] = p;
        let whole = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if whole.abs() < 1e-9 {
            continue;
        }
        let light = shade(t);
        let range = |k: usize| {
            let (lo, hi) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
            lo.max(0.) as usize..=(hi as usize).min(n - 1)
        };
        for y in range(1) {
            for x in range(0) {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let u = ((px - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (py - a[1])) / whole;
                let v = ((b[0] - a[0]) * (py - a[1]) - (px - a[0]) * (b[1] - a[1])) / whole;
                let near = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]);
                let dot = &mut dots[y * n + x];
                if u >= 0. && v >= 0. && u + v <= 1. && near > dot.0 {
                    *dot = (near, light);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let nine = (0..9).map(|k| dots[(y * 3 + k / 3) * n + x * 3 + k % 3]).filter(|d| d.0 > f64::MIN);
            let (count, light) = nine.fold((0., 0.), |(c, l), d| (c + 1., l + d.1));
            out.extend(COLOUR.map(|c| (c * light / f64::max(count, 1.)) as u8));
            out.push((count / 9. * 255.) as u8);
        }
    }
    let mut file = vec![];
    let mut e = png::Encoder::new(&mut file, side as u32, side as u32);
    e.set_color(png::ColorType::Rgba);
    e.write_header().and_then(|mut w| w.write_image_data(&out)).map_err(|e| e.to_string())?;
    Ok(file)
}

/// How much light a face gets, already turned to whoever looks: from above and a little from the left.
fn shade(t: &Tri) -> f64 {
    let d = |k: usize| [0, 1, 2].map(|i| t[k][i] - t[0][i]);
    let (a, b) = (d(1), d(2));
    let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
    let turn = if n[2] < 0. { -1. } else { 1. };
    0.45 + 0.55 * f64::max(0., (n[0] * -0.35 + n[1] * 0.8 + n[2] * 0.49) / long * turn)
}
