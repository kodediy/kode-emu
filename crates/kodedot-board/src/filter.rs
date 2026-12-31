//! What a part does to each frequency, as a chain of filters of the second
//! order fitted to the curve in its data sheet (the forms are of Robert
//! Bristow-Johnson's "Audio EQ Cookbook").

use std::f64::consts::TAU;

/// One of them: where, how narrow, and by how many dB.
#[derive(Clone, Copy)]
pub enum Shape {
    /// Under @hz the sound falls 12 dB an octave.
    HighPass { hz: f64, q: f64 },
    /// More (or less) about @hz.
    Peak { hz: f64, q: f64, db: f64 },
    /// More (or less) above @hz.
    Above { hz: f64, q: f64, db: f64 },
}

/// The chain at one sample rate, and what it holds of the sound.
pub struct Curve<const N: usize> {
    shapes: [Shape; N],
    rate: u32,
    by: [[f64; 5]; N],
    held: [[f64; 2]; N],
}

impl<const N: usize> Curve<N> {
    pub fn new(shapes: [Shape; N]) -> Self {
        Curve { shapes, rate: 0, by: [[0.0; 5]; N], held: [[0.0; 2]; N] }
    }

    pub fn pass(&mut self, v: f64, rate: u32) -> f64 {
        if self.rate != rate {
            self.rate = rate;
            self.by = self.shapes.map(|s| at(s, rate));
            self.held = [[0.0; 2]; N];
        }
        let mut v = v;
        for ([b0, b1, b2, a1, a2], [x, y]) in self.by.iter().zip(&mut self.held) {
            let out = b0 * v + *x;
            *x = b1 * v - a1 * out + *y;
            *y = b2 * v - a2 * out;
            v = out;
        }
        v
    }
}

/// b0, b1, b2, a1, a2. One whose place is past what the rate has does nothing.
fn at(shape: Shape, rate: u32) -> [f64; 5] {
    let (Shape::HighPass { hz, q } | Shape::Peak { hz, q, .. } | Shape::Above { hz, q, .. }) = shape;
    if hz > 0.45 * rate as f64 {
        return [1.0, 0.0, 0.0, 0.0, 0.0];
    }
    let (s, c) = (TAU * hz / rate as f64).sin_cos();
    let a = s / (2.0 * q);
    let [b0, b1, b2, a0, a1, a2] = match shape {
        Shape::HighPass { .. } => [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a],
        Shape::Peak { db, .. } => {
            let g = 10f64.powf(db / 40.0);
            [1.0 + a * g, -2.0 * c, 1.0 - a * g, 1.0 + a / g, -2.0 * c, 1.0 - a / g]
        }
        Shape::Above { db, .. } => {
            let g = 10f64.powf(db / 40.0);
            let (up, down, r) = (g + 1.0, g - 1.0, 2.0 * g.sqrt() * a);
            [
                g * (up + down * c + r),
                -2.0 * g * (down + up * c),
                g * (up + down * c - r),
                up - down * c + r,
                2.0 * (down - up * c),
                up - down * c - r,
            ]
        }
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}
