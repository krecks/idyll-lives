//! The renderer's policies as CPU rules (S-11, RUST-PLAN.md 8.3): when a held thing is drawn again and what it
//! holds, with no GPU and no engine, so each is tested by driving it. The passes that draw (R-07 lamps, R-08 sun,
//! R-09 lamp shadows, R-12 mirrors, R-18 cars, R-21 gates) ask these and act on the answer.
//!
//! Clocks are passed in (`now`, ms, the renderer's frame clock), never read: a fixed-step run draws the same frames.

pub mod cars;
pub mod gates;
pub mod held;
pub mod instances;
pub mod lamp_shadows;
pub mod lamps;
pub mod mirrors;
pub mod sun;

/// An axis-aligned box (game space, m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    /// Nothing: grows to the first point added.
    pub const EMPTY: Aabb = Aabb {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };

    pub fn add(&mut self, p: [f64; 3]) {
        for k in 0..3 {
            self.min[k] = self.min[k].min(p[k]);
            self.max[k] = self.max[k].max(p[k]);
        }
    }

    pub fn contains(&self, p: [f64; 3]) -> bool {
        (0..3).all(|k| p[k] >= self.min[k] && p[k] <= self.max[k])
    }

    /// Its eight corners.
    pub fn corners(&self) -> [[f64; 3]; 8] {
        std::array::from_fn(|i| {
            std::array::from_fn(|k| {
                if i >> k & 1 == 1 {
                    self.max[k]
                } else {
                    self.min[k]
                }
            })
        })
    }
}

/// A point through an instance row's 3×4 transform (`InstanceRow::rows`).
pub fn transform(rows: &[[f32; 4]; 3], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| {
        let r = rows[k].map(f64::from);
        r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]
    })
}
