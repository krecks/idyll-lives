//! What grows as placed: plants' matrices, the woods' sectors and blocks, the lawn's flower drifts and patches.

use super::*;

/// A placement's matrix: scaled, turned `yaw` about up, at (x, y, z).
pub(super) fn placed(sx: f64, sy: f64, sz: f64, yaw: f64, x: f64, y: f64, z: f64) -> Matrix {
    let mut m = [0f64; 16];
    compose(
        sx,
        sy,
        sz,
        &quat_axis_angle(0.0, 1.0, 0.0, yaw),
        x,
        y,
        z,
        &mut m,
    );
    m.map(|v| v as f32)
}

/// Placements by model key.
pub type Placements = BTreeMap<String, Vec<Matrix>>;

/// A plant into `near` (`close`: a full model, and its placement in `plants`) or `far`, by its kind.
pub(super) fn put_plant(
    kind: &str,
    x: f64,
    y: f64,
    z: f64,
    scale: f64,
    up: f64,
    yaw: f64,
    close: bool,
    near: &mut Placements,
    far: &mut Placements,
    plants: &mut Vec<PlantPlacement>,
) {
    if close {
        plants.push(PlantPlacement {
            key: kind.to_string(),
            x,
            y,
            z,
            sx: scale,
            sy: up,
            sz: scale,
            yaw,
        });
    }
    let bucket = if close { near } else { far };
    bucket
        .entry(kind.to_string())
        .or_default()
        .push(placed(scale, up, scale, yaw, x, y, z));
}

pub(super) fn scatter(x: f64, z: f64, rand: &mut Mulberry32, scale: f64) -> Matrix {
    // (In this order, as ever: the turn, then the spot within the tile.)
    let yaw = rand.next() * PI * 2.0;
    let px = x + rand.next();
    let pz = z + rand.next();
    placed(scale, scale, scale, yaw, px, 0.0, pz)
}

/// Which group a point of the woods is in (`Woods::sector`): one of the `FOREST_SECTORS` round the town, or a square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sectors {
    Squares(f64),
    Round { cx: f64, cz: f64 },
}

impl Sectors {
    pub fn sector(&self, x: f64, z: f64) -> String {
        match *self {
            Sectors::Squares(cell) => format!(
                "{}:{}",
                js::number_to_string((x / cell).floor()),
                js::number_to_string((z / cell).floor())
            ),
            Sectors::Round { cx, cz } => {
                let s = ((libm::atan2(z - cz, x - cx) / (PI * 2.0) + 1.0) * FOREST_SECTORS).floor()
                    % FOREST_SECTORS;
                js::number_to_string(s)
            }
        }
    }
}

/// The woods as placed: matrices per model key, near the town (full models, casting) and far (their far versions).
#[derive(Clone, Debug)]
pub struct Woods {
    pub near: Placements,
    pub far: Placements,
    pub sectors: Sectors,
}

/// The lawn's flowers as placed: each model's matrices, and the town tile under each (-1 outside it).
#[derive(Clone, Debug, PartialEq)]
pub struct LawnPlacement {
    pub key: String,
    pub matrices: Vec<Matrix>,
    pub tiles: Vec<i32>,
    /// Drawn in squares this wide (m; `cell_of`) the game leaves out past a distance; None: one draw.
    pub cell: Option<f64>,
    /// They keep a tile's distance from what hides the lawn (`LawnLayer.clear`).
    pub clear: bool,
}

impl LawnPlacement {
    /// Which group an instance at (x, z) is drawn in (`cell`).
    pub fn cell_of(&self, x: f64, z: f64) -> Option<String> {
        self.cell.map(|c| {
            format!(
                "{}:{}",
                js::number_to_string((x / c).floor()),
                js::number_to_string((z / c).floor())
            )
        })
    }
}

/// The lawn's flowers in drifts.
pub(super) struct FlowerDrifts {
    pub(super) span: f64,
    pub(super) from: f64,
    pub(super) full: f64,
    pub(super) dense: f64,
    pub(super) single: f64,
}

pub(super) static FLOWER_DRIFTS: LazyLock<FlowerDrifts> = LazyLock::new(|| {
    let base = json!({ "span": 6, "from": 0.6, "full": 0.76, "dense": 0.22, "single": 0.006 });
    let v = tuned("flowers", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    FlowerDrifts {
        span: n("span"),
        from: n("from"),
        full: n("full"),
        dense: n("dense"),
        single: n("single"),
    }
});

/// The patches of small flowers where the lawn's flowers gather.
pub(super) struct FlowerPatches {
    pub(super) from: f64,
    pub(super) full: f64,
    pub(super) dense: f64,
    pub(super) kinds: [String; 3],
    pub(super) kind_span: f64,
    pub(super) split: [f64; 2],
    pub(super) cell: f64,
}

pub(super) static FLOWER_PATCHES: LazyLock<FlowerPatches> = LazyLock::new(|| {
    let base = json!({
        "from": 0.74, "full": 0.92, "dense": 1.6,
        "kinds": ["model.flowers.daisies", "model.flowers.buttercups", "model.flowers.violets"],
        "kindSpan": 17, "split": [0.52, 0.64], "cell": 32,
    });
    let v = tuned("patches", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    let s = |i: usize| v["kinds"][i].as_str().unwrap_or("").to_string();
    FlowerPatches {
        from: n("from"),
        full: n("full"),
        dense: n("dense"),
        kinds: [s(0), s(1), s(2)],
        kind_span: n("kindSpan"),
        split: [
            v["split"][0].as_f64().unwrap_or(f64::NAN),
            v["split"][1].as_f64().unwrap_or(f64::NAN),
        ],
        cell: n("cell"),
    }
});

/// A height field's woods in a square: what grows there.
#[derive(Clone, Debug, Default)]
pub(super) struct WoodBlock {
    pub(super) near: Placements,
    pub(super) far: Placements,
    pub(super) plants: Vec<PlantPlacement>,
}

/// A height field's lawn flowers in a square: each model's matrices and town tiles, in the order they first came.
pub(super) type FlowerBlock = Vec<(String, Vec<Matrix>, Vec<i32>)>;

/// The woods' numbers as the landscape has them.
#[derive(Clone, Copy)]
pub(super) struct WoodsRules {
    pub(super) beach: f64,
    pub(super) treeline: f64,
    pub(super) scatter: f64,
    pub(super) bush_to: f64,
    pub(super) small_to: f64,
    pub(super) top: f64,
}
