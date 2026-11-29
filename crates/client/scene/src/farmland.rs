//! Fields, crop rows and hedges: a port of web/src/render/shared/farmland.ts (W0-081).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use client_base::js;
use client_base::noise::hash;

// A world's farmland as fields: the patchwork laid out in rows of fields (`Patchwork`: each row its own fields'
// length and shifted along, so no two rows line up), what each field grows and which way its rows run, which fields
// are farmed (`included`), where the farmland's own edge or the dry land's cuts one (`cut`), the hedges and the grass
// margins between them; and how they look from above (`paint_fields`).

/// The patchwork as the landscape gives it (`LandscapeParams.fields`): fields about `size` m, the rows along `angle` (radians).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldGrid {
    pub size: f64,
    pub angle: f64,
}

/// What a field grows: ripe wheat, a green crop in rows, ploughed earth, stubble after the harvest, mown hay, rapeseed in flower, or grazing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crop {
    Wheat,
    Rows,
    Plough,
    Stubble,
    Hay,
    Rape,
    Pasture,
}

impl Crop {
    /// The crop's name as the TS has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Crop::Wheat => "wheat",
            Crop::Rows => "rows",
            Crop::Plough => "plough",
            Crop::Stubble => "stubble",
            Crop::Hay => "hay",
            Crop::Rape => "rape",
            Crop::Pasture => "pasture",
        }
    }
}

/// Each crop's share of the fields.
const CROPS: [(Crop, f64); 7] = [
    (Crop::Wheat, 0.22),
    (Crop::Rows, 0.17),
    (Crop::Plough, 0.15),
    (Crop::Stubble, 0.13),
    (Crop::Hay, 0.11),
    (Crop::Rape, 0.09),
    (Crop::Pasture, 0.13),
];

/// The grass left round a field inside its edge, before its crop (m).
pub const MARGIN: f64 = 1.4;
/// A hedge's width as the map paints it (m), and where its bushes stand either side of its line (m).
pub const HEDGE_WIDTH: f64 = 2.2;
/// How far apart a hedge's bushes stand (m), and a hedgerow tree at most every so many metres along it.
pub const HEDGE_STEP: f64 = 1.9;
pub const HEDGE_TREE_EVERY: f64 = 24.0;
/// A field's rows of hay bales: this far apart across them and along them (m).
const BALE_ROWS: f64 = 11.0;
const BALE_STEP: f64 = 9.0;

/// A field: its row and its place in it, where it starts along and across the rows (m, the patchwork's frame), its size, crop and rows' way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub row: i64,
    pub col: i64,
    pub u0: f64,
    pub v0: f64,
    pub len: f64,
    pub depth: f64,
    pub crop: Crop,
    /// Its crop's rows run across the patchwork's rows (along v) rather than along them.
    pub across: bool,
}

/// A point of the patchwork's frame (u, v).
pub type Pt = [f64; 2];

/// A world box (x0, z0, x1, z1).
pub type WorldBox = [f64; 4];

/// A field boundary's stretch (the patchwork's frame, m), and whether a hedge grows along it. `contour`: a piece of the
/// farmland's own edge through a field it cuts (a hedge, a metre or two long: `cut`), not one of the patchwork's lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldEdge {
    pub a: Pt,
    pub b: Pt,
    pub hedge: bool,
    pub contour: bool,
}

/// Where a point is in the patchwork: its field (farmed or not), how far along and across it, and how far from its nearest edge and nearest hedge (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldPoint {
    pub row: i64,
    pub col: i64,
    pub farmed: bool,
    pub crop: Crop,
    /// How far in from the field's nearest edge (m).
    pub edge: f64,
    /// How far from the nearest hedge's line round the field (m; Infinity: none round it).
    pub hedge: f64,
}

/// What a `FieldTest` says of a point: `In` the farmland, `Out` of it, or `Never` (a mountain past its trees: no field there whatever the rest).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldVerdict {
    In,
    Out,
    Never,
}

/// What decides a field is farmed, asked at points across it (a 4 x 4 grid): `In` the farmland, `Out` of it (the
/// town's apron too: a field may reach a road or a lot, which its map leaves clear; water and the world's edge, which
/// `FieldClip` cuts it at), or `Never` (a mountain past its trees: no field there whatever the rest).
pub type FieldTest<'a> = Box<dyn Fn(f64, f64) -> FieldVerdict + 'a>;

/// Where the fields stop at (x, z), as the landscape asks (`Patchwork`'s clip): metres inside the farmland's own edge
/// (a hedge along it) and metres inside the dry land (past the beach and the world's edge: a grass margin along it),
/// each below 0 outside. The pair is `[edge, dry]`.
pub type FieldClip<'a> = Box<dyn Fn(f64, f64) -> [f64; 2] + 'a>;

/// A field's points asked across it and along it (`included`), and the share of them in the farmland for it to be
/// farmed: half of it or more (cut at the farmland's edge, its crop is all inside it).
const SAMPLES: usize = 4;
const FARMED_SHARE: f64 = 0.5;

/// The grid a cut field is cut along (m, at most): its map's texels are half a metre, its ground's points 2 m apart.
const CUT_STEP: f64 = 2.0;

/// A field the farmland's edge or the dry land's runs through (`Patchwork.cut`), in the patchwork's frame: where its
/// crop is, the cells of its grid inside its margin from those edges (each polygon's u, v flat, all wound the same
/// way: their union is its crop), and the hedge along the farmland's edge through it, in pieces.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldCut {
    pub crop: Vec<Vec<f64>>,
    pub hedge: Vec<(Pt, Pt)>,
    /// Its clip as asked, hashed: the map is made again when it changes.
    pub key: u32,
}

/// A row's fields' length and where its fields start (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowSpec {
    pub len: f64,
    pub shift: f64,
}

/// The patchwork: rows `depth` m deep across the grid's angle, each cut into fields of its own length (1.15 to 2 times
/// the grid's size) from its own shift. A field is farmed when the farmland covers most of it (`included`); its edges
/// are the patchwork's straight lines, but where the farmland's own edge or the dry land's runs through it, which cut
/// it there (`clip`, `cut`).
pub struct Patchwork<'a> {
    pub depth: f64,
    pub grid: FieldGrid,
    pub seed: f64,
    c: f64,
    s: f64,
    test: FieldTest<'a>,
    clip: Option<FieldClip<'a>>,
    rows: RefCell<HashMap<i64, RowSpec>>,
    farmed: RefCell<HashMap<i64, bool>>,
    cuts: RefCell<HashMap<i64, Option<Rc<FieldCut>>>>,
    kept: RefCell<HashMap<String, Vec<[f64; 2]>>>,
}

impl<'a> Patchwork<'a> {
    pub fn new(grid: FieldGrid, seed: f64, test: FieldTest<'a>, clip: Option<FieldClip<'a>>) -> Self {
        Patchwork {
            depth: grid.size * 0.8,
            c: libm::cos(grid.angle),
            s: libm::sin(grid.angle),
            grid,
            seed,
            test,
            clip,
            rows: RefCell::new(HashMap::new()),
            farmed: RefCell::new(HashMap::new()),
            cuts: RefCell::new(HashMap::new()),
            kept: RefCell::new(HashMap::new()),
        }
    }

    /// The patchwork's frame at a point: along the rows (u) and across them (v), m.
    pub fn uv(&self, x: f64, z: f64) -> Pt {
        [x * self.c + z * self.s, -x * self.s + z * self.c]
    }

    /// A point of the patchwork's frame in the world (x, z).
    pub fn xz(&self, u: f64, v: f64) -> Pt {
        [u * self.c - v * self.s, u * self.s + v * self.c]
    }

    /// The canvas transform from the patchwork's frame to the world's (`a, b, c, d` of `transform`).
    pub fn turn(&self) -> [f64; 4] {
        [self.c, self.s, -self.s, self.c]
    }

    /// A row's fields' length and where its fields start (m).
    pub fn row(&self, row: i64) -> RowSpec {
        if let Some(r) = self.rows.borrow().get(&row) {
            return *r;
        }
        let len = self.grid.size * (1.15 + 0.85 * hash(row as f64, 11.0, self.seed + 211.0));
        let r = RowSpec {
            len,
            shift: hash(row as f64, 12.0, self.seed + 211.0) * len,
        };
        self.rows.borrow_mut().insert(row, r);
        r
    }

    /// The field of a row at `u`.
    pub fn col_at(&self, row: i64, u: f64) -> i64 {
        let RowSpec { len, shift } = self.row(row);
        ((u - shift) / len).floor() as i64
    }

    /// A field by its row and place in it.
    pub fn field(&self, row: i64, col: i64) -> Field {
        let RowSpec { len, shift } = self.row(row);
        Field {
            row,
            col,
            u0: shift + col as f64 * len,
            v0: row as f64 * self.depth,
            len,
            depth: self.depth,
            crop: self.crop(row, col),
            across: hash(col as f64, row as f64, self.seed + 78.0) < 0.3,
        }
    }

    /// What a field grows.
    fn crop(&self, row: i64, col: i64) -> Crop {
        crop_of(hash(col as f64, row as f64, self.seed + 77.0))
    }

    /// Whether a field is farmed: the farmland under half of it or more (`FARMED_SHARE` of its points asked), and no mountain top at any of them.
    pub fn included(&self, row: i64, col: i64) -> bool {
        let key = field_key(row, col);
        let cached = self.farmed.borrow().get(&key).copied();
        if let Some(known) = cached {
            return known;
        }
        let f = self.field(row, col);
        let mut inside = 0usize;
        let mut never = false;
        let mut i = 0;
        while i < SAMPLES && !never {
            for j in 0..SAMPLES {
                let [x, z] = self.xz(
                    f.u0 + (f.len * (i as f64 + 0.5)) / SAMPLES as f64,
                    f.v0 + (f.depth * (j as f64 + 0.5)) / SAMPLES as f64,
                );
                match (self.test)(x, z) {
                    FieldVerdict::Never => never = true,
                    FieldVerdict::In => inside += 1,
                    FieldVerdict::Out => {}
                }
            }
            i += 1;
        }
        let known = !never && inside as f64 >= FARMED_SHARE * (SAMPLES * SAMPLES) as f64;
        self.farmed.borrow_mut().insert(key, known);
        known
    }

    /// Where the farmland's edge or the dry land's cuts a field (`FieldCut`), asked on a grid of at most `CUT_STEP` m
    /// over it; None where neither comes within its margin (its crop the whole of it inside that), as every field without
    /// a clip.
    pub fn cut(&self, f: &Field) -> Option<Rc<FieldCut>> {
        let clip = self.clip.as_ref()?;
        let key = field_key(f.row, f.col);
        let known = self.cuts.borrow().get(&key).cloned();
        if let Some(known) = known {
            return known;
        }
        let nu = (f.len / CUT_STEP).ceil() as usize;
        let nv = (f.depth / CUT_STEP).ceil() as usize;
        let (su, sv) = (f.len / nu as f64, f.depth / nv as f64);
        let mut edge = vec![0f32; (nu + 1) * (nv + 1)];
        let mut dry = vec![0f32; edge.len()];
        let mut whole = true;
        let mut h: i32 = 0x811c9dc5u32 as i32;
        for j in 0..=nv {
            for i in 0..=nu {
                let k = j * (nu + 1) + i;
                let [x, z] = self.xz(f.u0 + i as f64 * su, f.v0 + j as f64 * sv);
                let [e, d] = clip(x, z);
                edge[k] = e as f32;
                dry[k] = d as f32;
                if f64::from(edge[k]).min(f64::from(dry[k])) < MARGIN {
                    whole = false;
                }
                h = js::imul(
                    js::imul(
                        h ^ js::to_int32(js::round(f64::from(edge[k]) * 4.0)),
                        16_777_619,
                    ) ^ js::to_int32(js::round(f64::from(dry[k]) * 4.0)),
                    16_777_619,
                );
            }
        }
        let mut cut: Option<FieldCut> = None;
        if !whole {
            let mut made = FieldCut {
                crop: Vec::new(),
                hedge: Vec::new(),
                key: h as u32,
            };
            let at = |i: usize, j: usize| j * (nu + 1) + i;
            for j in 0..nv {
                for i in 0..nu {
                    // (The cell's corners in turn round it: its u, v and the node's index.)
                    let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    let u = [i, i + 1, i + 1, i].map(|n| f.u0 + n as f64 * su);
                    let v = [j, j, j + 1, j + 1].map(|n| f.v0 + n as f64 * sv);
                    let crop = cell_inside(
                        &u,
                        &v,
                        &corners.map(|c| f64::from(edge[c]).min(f64::from(dry[c])) - MARGIN),
                    );
                    if let Some(crop) = crop {
                        made.crop.push(crop);
                    }
                    // (The hedge along the farmland's own edge, not along the dry land's: where the cell is dry; and not beside one
                    // of the field's own hedges, a second one along it.)
                    if corners.iter().fold(0.0, |sum, &c| sum + f64::from(dry[c])) / 4.0 > 0.5 {
                        for piece in cell_edges(&u, &v, &corners.map(|c| f64::from(edge[c]))) {
                            if !self.beside_hedge(
                                f,
                                (piece.0[0] + piece.1[0]) / 2.0,
                                (piece.0[1] + piece.1[1]) / 2.0,
                            ) {
                                made.hedge.push(piece);
                            }
                        }
                    }
                }
            }
            cut = Some(made);
        }
        let cut = cut.map(Rc::new);
        self.cuts.borrow_mut().insert(key, cut.clone());
        cut
    }

    /// Whether (u, v) in field `f` is within a hedge's width of one of its sides that has a hedge, and the hedge runs there (`reaches`).
    fn beside_hedge(&self, f: &Field, u: f64, v: f64) -> bool {
        let (lu, lv) = (u - f.u0, v - f.v0);
        let near = HEDGE_WIDTH;
        if lu < near && self.hedge_before(f.row, f.col) && self.reaches(f.u0, v) {
            return true;
        }
        if f.len - lu < near && self.hedge_before(f.row, f.col + 1) && self.reaches(f.u0 + f.len, v)
        {
            return true;
        }
        if lv < near
            && self.hedge_under(f.row, self.col_at(f.row - 1, u), f.col)
            && self.reaches(u, f.v0)
        {
            return true;
        }
        f.depth - lv < near
            && self.hedge_under(f.row + 1, f.col, self.col_at(f.row + 1, u))
            && self.reaches(u, f.v0 + f.depth)
    }

    /// `cut` of field (row, col), the `Field` made only the first time.
    fn cut_of(&self, row: i64, col: i64) -> Option<Rc<FieldCut>> {
        let known = self.cuts.borrow().get(&field_key(row, col)).cloned();
        match known {
            Some(k) => k,
            None => self.cut(&self.field(row, col)),
        }
    }

    /// Whether the clip lets a field's boundary run on at (u, v): up to a metre past the farmland's edge (its hedge meets the one along that), short of the dry land's by half the margin.
    fn reaches(&self, u: f64, v: f64) -> bool {
        let Some(clip) = &self.clip else { return true };
        let [x, z] = self.xz(u, v);
        let [e, d] = clip(x, z);
        e > -1.0 && d > MARGIN / 2.0
    }

    /// The pieces of a straight boundary from `a` to `b` (the patchwork's frame) the clip lets run (`reaches`), asked every metre or so along it.
    fn along(&self, a: Pt, b: Pt) -> Vec<(Pt, Pt)> {
        if self.clip.is_none() {
            return vec![(a, b)];
        }
        let id = format!(
            "{},{},{},{}",
            js::number_to_string(a[0]),
            js::number_to_string(a[1]),
            js::number_to_string(b[0]),
            js::number_to_string(b[1])
        );
        let cached = self.kept.borrow().get(&id).cloned();
        let runs = match cached {
            Some(r) => r,
            None => {
                let mut runs: Vec<[f64; 2]> = Vec::new();
                let n = 1.0_f64.max((b[0] - a[0]).hypot(b[1] - a[1]).ceil());
                let mut from: f64 = -1.0;
                let mut k = 0.0;
                while k <= n {
                    let ok = self.reaches(
                        a[0] + ((b[0] - a[0]) * k) / n,
                        a[1] + ((b[1] - a[1]) * k) / n,
                    );
                    if ok && from < 0.0 {
                        from = k;
                    }
                    if (!ok || k == n) && from >= 0.0 {
                        let to = if ok { k } else { k - 1.0 };
                        if to > from {
                            runs.push([from / n, to / n]);
                        }
                        from = -1.0;
                    }
                    k += 1.0;
                }
                self.kept.borrow_mut().insert(id, runs.clone());
                runs
            }
        };
        let p = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        runs.iter().map(|&[t0, t1]| (p(t0), p(t1))).collect()
    }

    /// The hedge along the start of field (row, col), between it and the one before it in its row.
    pub fn hedge_before(&self, row: i64, col: i64) -> bool {
        let (a, b) = (self.included(row, col - 1), self.included(row, col));
        if !a && !b {
            return false;
        }
        hash(col as f64, row as f64, self.seed + 307.0) < if a && b { 0.45 } else { 0.85 }
    }

    /// The hedge along the stretch of row `row`'s near edge between field `below` of the row before and field `above` of this one.
    pub fn hedge_under(&self, row: i64, below: i64, above: i64) -> bool {
        let (a, b) = (self.included(row - 1, below), self.included(row, above));
        if !a && !b {
            return false;
        }
        hash((below * 31 + above) as f64, row as f64, self.seed + 401.0)
            < if a && b { 0.45 } else { 0.85 }
    }

    /// Where (x, z) is in the patchwork (its field, farmed or not, and how far from its edges and hedges): farmed only
    /// inside the clip, its edge the nearer of its field's and the clip's, the hedge along the farmland's edge through
    /// its field one of its hedges.
    pub fn at(&self, x: f64, z: f64) -> FieldPoint {
        let [u, v] = self.uv(x, z);
        let row = (v / self.depth).floor() as i64;
        // (Asked at every ground point: no `Field` made for it.)
        let RowSpec { len, shift } = self.row(row);
        let col = ((u - shift) / len).floor() as i64;
        let (lu, lv) = (u - shift - col as f64 * len, v - row as f64 * self.depth);
        let mut edge = lu.min(len - lu).min(lv).min(self.depth - lv);
        let mut farmed = self.included(row, col);
        let mut hedge = f64::INFINITY;
        let [e, d] = match &self.clip {
            Some(clip) => clip(x, z),
            None => [f64::INFINITY, f64::INFINITY],
        };
        if e > -1.0 && d > MARGIN / 2.0 {
            if self.hedge_before(row, col) {
                hedge = hedge.min(lu);
            }
            if self.hedge_before(row, col + 1) {
                hedge = hedge.min(len - lu);
            }
            if self.hedge_under(row, self.col_at(row - 1, u), col) {
                hedge = hedge.min(lv);
            }
            if self.hedge_under(row + 1, col, self.col_at(row + 1, u)) {
                hedge = hedge.min(self.depth - lv);
            }
        }
        if farmed && self.clip.is_some() {
            edge = edge.min(e).min(d);
            if self.cut_of(row, col).is_some_and(|c| !c.hedge.is_empty()) && d > 0.5 {
                hedge = hedge.min(e.abs());
            }
            farmed = e.min(d) > 0.0;
        }
        FieldPoint {
            row,
            col,
            farmed,
            crop: self.crop(row, col),
            edge,
            hedge,
        }
    }

    /// The patchwork's frame's box round a world box (x0, z0, x1, z1).
    fn uv_box(&self, bx: &WorldBox) -> [f64; 4] {
        let pts = [
            self.uv(bx[0], bx[1]),
            self.uv(bx[2], bx[1]),
            self.uv(bx[2], bx[3]),
            self.uv(bx[0], bx[3]),
        ];
        [
            pts.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min),
            pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min),
            pts.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max),
            pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max),
        ]
    }

    /// The farmed fields reaching into a world box.
    pub fn fields(&self, bx: &WorldBox) -> Vec<Field> {
        let [u0, v0, u1, v1] = self.uv_box(bx);
        let mut out = Vec::new();
        let mut row = (v0 / self.depth).floor() as i64;
        while (row as f64) * self.depth < v1 {
            let mut col = self.col_at(row, u0);
            while col <= self.col_at(row, u1) {
                if self.included(row, col) {
                    out.push(self.field(row, col));
                }
                col += 1;
            }
            row += 1;
        }
        out
    }

    /// The edges of the farmed fields reaching into a world box: each field's start in its row, and each row's near
    /// edge in stretches between the fields either side of it (the rows' fields don't line up), with their hedges, as far
    /// as the clip lets them run (`along`); and the farmland's own edge through the fields it cuts (`contour`).
    pub fn edges(&self, bx: &WorldBox) -> Vec<FieldEdge> {
        let [u0, v0, u1, v1] = self.uv_box(bx);
        let mut out = Vec::new();
        let mut row = (v0 / self.depth).floor() as i64;
        while (row as f64) * self.depth < v1 + self.depth {
            let v = row as f64 * self.depth;
            // (Each field's start in its row, if the row is in the box.)
            if v < v1 {
                let mut col = self.col_at(row, u0);
                while col <= self.col_at(row, u1) + 1 {
                    if self.included(row, col - 1) || self.included(row, col) {
                        let u = self.field(row, col).u0;
                        let hedge = self.hedge_before(row, col);
                        for (a, b) in self.along([u, v], [u, v + self.depth]) {
                            out.push(FieldEdge {
                                a,
                                b,
                                hedge,
                                contour: false,
                            });
                        }
                    }
                    col += 1;
                }
            }
            // (The row's near edge, cut wherever a field of either row starts: the same stretches whatever the box.)
            let (lo, hi) = (self.row(row - 1), self.row(row));
            let mut cuts: Vec<f64> = Vec::new();
            for r in [lo, hi] {
                let mut k = ((u0 - r.shift) / r.len).floor();
                while r.shift + k * r.len <= u1 + r.len {
                    let x = r.shift + k * r.len;
                    if !cuts.contains(&x) {
                        cuts.push(x);
                    }
                    k += 1.0;
                }
            }
            let mut at = cuts;
            at.sort_by(|p, q| {
                (p - q)
                    .partial_cmp(&0.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for k in 0..at.len().saturating_sub(1) {
                if at[k + 1] <= u0 || at[k] >= u1 {
                    continue;
                }
                let mid = (at[k] + at[k + 1]) / 2.0;
                let (below, above) = (self.col_at(row - 1, mid), self.col_at(row, mid));
                if !self.included(row - 1, below) && !self.included(row, above) {
                    continue;
                }
                let hedge = self.hedge_under(row, below, above);
                for (a, b) in self.along([at[k], v], [at[k + 1], v]) {
                    out.push(FieldEdge {
                        a,
                        b,
                        hedge,
                        contour: false,
                    });
                }
            }
            row += 1;
        }
        // (The farmland's own edge through the fields it cuts.)
        for f in self.fields(bx) {
            if let Some(cut) = self.cut(&f) {
                for &(a, b) in &cut.hedge {
                    out.push(FieldEdge {
                        a,
                        b,
                        hedge: true,
                        contour: true,
                    });
                }
            }
        }
        out
    }

    /// The hay bales of a stubble field (the patchwork's frame, m; and each one's turn along its rows): in rows, a few missing, none past its crop's edge where the clip cuts it.
    pub fn bales(&self, f: &Field) -> Vec<[f64; 3]> {
        let mut out = Vec::new();
        let inset = MARGIN + 3.0;
        let (along, across) = if f.across {
            (f.depth, f.len)
        } else {
            (f.len, f.depth)
        };
        let mut r = 0.0;
        while inset + r * BALE_ROWS < across - inset {
            let mut k = 0.0;
            while inset + k * BALE_STEP < along - inset {
                let h = hash(
                    k + r * 64.0,
                    f.col as f64 * 97.0 + f.row as f64,
                    self.seed + 503.0,
                );
                if h < 0.3 {
                    k += 1.0;
                    continue;
                }
                let a = inset + k * BALE_STEP + (h - 0.5) * 3.0;
                let b = inset
                    + r * BALE_ROWS
                    + (hash(k, r, self.seed + f.col as f64 + 509.0) - 0.5) * 2.0;
                let (lu, lv) = if f.across { (b, a) } else { (a, b) };
                if let Some(clip) = &self.clip {
                    let [x, z] = self.xz(f.u0 + lu, f.v0 + lv);
                    let [e, d] = clip(x, z);
                    if e.min(d) < inset {
                        k += 1.0;
                        continue;
                    }
                }
                out.push([
                    f.u0 + lu,
                    f.v0 + lv,
                    (if f.across {
                        std::f64::consts::PI / 2.0
                    } else {
                        0.0
                    }) + (h - 0.5) * 0.6,
                ]);
                k += 1.0;
            }
            r += 1.0;
        }
        out
    }
}

/// A field's key among the patchwork's (its row and its place in it).
fn field_key(row: i64, col: i64) -> i64 {
    (row + 50_000) * 100_000 + col + 50_000
}

/// The part of a cell at or above 0 (`w` at its corners `u`, `v` in turn round it; between them as a straight line
/// across each side): a polygon (u, v flat) wound as its corners are, or None with none of it. Two corners across
/// from each other alone above 0: one polygon joining them.
fn cell_inside(u: &[f64], v: &[f64], w: &[f64]) -> Option<Vec<f64>> {
    let mut out = Vec::new();
    for k in 0..4 {
        let n = (k + 1) % 4;
        if w[k] >= 0.0 {
            out.push(u[k]);
            out.push(v[k]);
        }
        if (w[k] >= 0.0) != (w[n] >= 0.0) {
            let t = w[k] / (w[k] - w[n]);
            out.push(u[k] + (u[n] - u[k]) * t);
            out.push(v[k] + (v[n] - v[k]) * t);
        }
    }
    if out.len() >= 6 { Some(out) } else { None }
}

/// Where the line `w` = 0 runs across a cell (as `cell_inside` has it): its pieces, none or one or two.
fn cell_edges(u: &[f64], v: &[f64], w: &[f64]) -> Vec<(Pt, Pt)> {
    let Some(start) = w.iter().position(|&x| x >= 0.0) else {
        return Vec::new();
    };
    let mut cross: Vec<Pt> = Vec::new();
    for s in 0..4 {
        let k = (start + s) % 4;
        let n = (k + 1) % 4;
        if (w[k] >= 0.0) != (w[n] >= 0.0) {
            let t = w[k] / (w[k] - w[n]);
            cross.push([u[k] + (u[n] - u[k]) * t, v[k] + (v[n] - v[k]) * t]);
        }
    }
    let mut out = Vec::new();
    let mut k = 0;
    while k + 1 < cross.len() {
        out.push((cross[k], cross[k + 1]));
        k += 2;
    }
    out
}

/// The crop for a hash 0..1, by `CROPS`' shares.
fn crop_of(h: f64) -> Crop {
    let mut at = 0.0;
    for (crop, share) in CROPS {
        at += share;
        if h < at {
            return crop;
        }
    }
    CROPS[CROPS.len() - 1].0
}

/// A crop's tramlines: the tractor's wheel marks, a pair every `every` m, in `colour`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tram {
    pub every: f64,
    pub colour: &'static str,
}

/// How a crop looks from above (sRGB): its ground (`base`) and the lines across it (`line`, `width` m wide every
/// `period` m, along its rows), its tramlines (the tractor's wheel marks, a pair every `tram.every` m) and a third colour in
/// broad patches (`patch`: the crop thinner or riper there).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropLook {
    pub base: &'static str,
    pub line: &'static str,
    pub width: f64,
    pub period: f64,
    pub tram: Option<Tram>,
    pub patch: &'static str,
}

/// How each crop looks from above (`CROP_LOOK[crop]`). Pasture is grass: the land's own lawn shows (none).
pub fn crop_look(crop: Crop) -> Option<CropLook> {
    Some(match crop {
        Crop::Wheat => CropLook {
            base: "#CFAE55",
            line: "#B4943F",
            width: 0.7,
            period: 2.0,
            tram: Some(Tram {
                every: 20.0,
                colour: "#A88C3E",
            }),
            patch: "#D8BD68",
        },
        Crop::Rows => CropLook {
            base: "#775538",
            line: "#5F8E34",
            width: 1.2,
            period: 2.2,
            tram: None,
            patch: "#6E7F3A",
        },
        Crop::Plough => CropLook {
            base: "#755237",
            line: "#4E3524",
            width: 0.9,
            period: 2.0,
            tram: None,
            patch: "#68472F",
        },
        Crop::Stubble => CropLook {
            base: "#D7C891",
            line: "#BCA86C",
            width: 2.2,
            period: 4.4,
            tram: None,
            patch: "#CDBB7E",
        },
        Crop::Hay => CropLook {
            base: "#8DAA4C",
            line: "#CBC47C",
            width: 1.1,
            period: 5.5,
            tram: None,
            patch: "#9BB55A",
        },
        Crop::Rape => CropLook {
            base: "#DDC638",
            line: "#C8B12C",
            width: 0.6,
            period: 2.2,
            tram: Some(Tram {
                every: 20.0,
                colour: "#B9A42A",
            }),
            patch: "#E6D24A",
        },
        Crop::Pasture => return None,
    })
}

/// A field's average colour from above (sRGB 0..1): its ground and its lines together, as far off it looks. None for pasture.
pub fn crop_colour(crop: Crop) -> Option<[f64; 3]> {
    let look = crop_look(crop)?;
    let (b, l) = (rgb(look.base), rgb(look.line));
    let t = look.width / look.period;
    Some([
        b[0] + (l[0] - b[0]) * t,
        b[1] + (l[1] - b[1]) * t,
        b[2] + (l[2] - b[2]) * t,
    ])
}

/// The hedges' colour from above (sRGB).
pub struct HedgeLook {
    pub leaf: &'static str,
    pub shade: &'static str,
}

/// The hedges' colour from above (sRGB).
pub const HEDGE_LOOK: HedgeLook = HedgeLook {
    leaf: "#3E5A28",
    shade: "#2E4520",
};

fn rgb(hex: &str) -> [f64; 3] {
    let n = u32::from_str_radix(&hex[1..], 16).unwrap_or(0);
    [
        f64::from(n >> 16) / 255.0,
        f64::from((n >> 8) & 255) / 255.0,
        f64::from(n & 255) / 255.0,
    ]
}

/// What `paint_fields` draws with: a 2D canvas's context (or a stand-in that records what is drawn, in the tests).
/// Exactly the canvas calls the TS uses; a style is a CSS colour text, a gradient the canvas's own.
pub trait FieldPainter {
    /// A canvas gradient (`createRadialGradient`'s result).
    type Gradient;
    fn set_fill_style(&mut self, colour: &str);
    fn set_fill_gradient(&mut self, gradient: &Self::Gradient);
    fn set_stroke_style(&mut self, colour: &str);
    fn set_line_width(&mut self, width: f64);
    fn set_line_cap(&mut self, cap: &str);
    fn set_global_alpha(&mut self, alpha: f64);
    fn save(&mut self);
    fn restore(&mut self);
    fn transform(&mut self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64);
    fn begin_path(&mut self);
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64);
    fn clip(&mut self);
    fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64);
    fn move_to(&mut self, x: f64, y: f64);
    fn line_to(&mut self, x: f64, y: f64);
    fn stroke(&mut self);
    fn fill(&mut self);
    fn arc(&mut self, x: f64, y: f64, r: f64, start: f64, end: f64);
    fn create_radial_gradient(
        &mut self,
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    ) -> Self::Gradient;
    /// `gradient.addColorStop(offset, colour)`.
    fn add_color_stop(&mut self, gradient: &mut Self::Gradient, offset: f64, colour: &str);
}

/// The farmed fields reaching into a world box onto `g` (its transform the world's metres; the patchwork's turn is
/// added here): each field's crop inside its grass margin (from the farmland's edge and the dry land's too, where they
/// cut it), its rows, tramlines and broad patches, then the hedges along the edges that have them. The margins and
/// pasture are left clear: the land's lawn shows there.
pub fn paint_fields<G: FieldPainter>(g: &mut G, pw: &Patchwork, bx: &WorldBox) {
    g.save();
    let [ta, tb, tc, td] = pw.turn();
    g.transform(ta, tb, tc, td, 0.0, 0.0);
    for f in pw.fields(bx) {
        let Some(look) = crop_look(f.crop) else {
            continue;
        };
        let (x0, z0, w, d) = (
            f.u0 + MARGIN,
            f.v0 + MARGIN,
            f.len - 2.0 * MARGIN,
            f.depth - 2.0 * MARGIN,
        );
        if w <= 0.0 || d <= 0.0 {
            continue;
        }
        g.save();
        g.begin_path();
        g.rect(x0, z0, w, d);
        g.clip();
        // (Where the farmland's edge or the dry land's cuts it: its crop inside its margin from them.)
        if let Some(cut) = pw.cut(&f) {
            if cut.crop.is_empty() {
                g.restore();
                continue;
            }
            g.begin_path();
            for p in &cut.crop {
                g.move_to(p[0], p[1]);
                let mut k = 2;
                while k < p.len() {
                    g.line_to(p[k], p[k + 1]);
                    k += 2;
                }
            }
            g.clip();
        }
        g.set_fill_style(look.base);
        g.fill_rect(x0, z0, w, d);
        // Broad patches, a little riper or thinner: a few soft blots.
        for k in 0..3 {
            let kf = f64::from(k);
            let h = hash(f.col as f64 * 7.0 + kf, f.row as f64, pw.seed + 613.0);
            let (px, pz, r) = (
                x0 + w * hash(kf, f.col as f64, pw.seed + f.row as f64 + 617.0),
                z0 + d * hash(f.row as f64, kf, pw.seed + f.col as f64 + 619.0),
                6.0 + 10.0 * h,
            );
            let mut blot = g.create_radial_gradient(px, pz, 0.0, px, pz, r);
            g.add_color_stop(&mut blot, 0.0, look.patch);
            g.add_color_stop(&mut blot, 1.0, &format!("{}00", look.patch));
            g.set_global_alpha(0.55);
            g.set_fill_gradient(&blot);
            g.fill_rect(px - r, pz - r, 2.0 * r, 2.0 * r);
        }
        g.set_global_alpha(1.0);
        // Its rows (along or across the patchwork's), then its tramlines.
        g.set_fill_style(look.line);
        let (span, reach) = if f.across { (w, d) } else { (d, w) };
        let mut k = look.period / 2.0;
        while k < span {
            if f.across {
                g.fill_rect(x0 + k - look.width / 2.0, z0, look.width, d);
            } else {
                g.fill_rect(x0, z0 + k - look.width / 2.0, w, look.width);
            }
            k += look.period;
        }
        if let Some(tram) = look.tram {
            g.set_fill_style(tram.colour);
            let mut k = tram.every / 2.0;
            while k < span {
                for o in [-0.95, 0.95] {
                    if f.across {
                        g.fill_rect(x0 + k + o - 0.2, z0, 0.4, reach);
                    } else {
                        g.fill_rect(x0, z0 + k + o - 0.2, reach, 0.4);
                    }
                }
                k += tram.every;
            }
        }
        g.restore();
    }
    // The hedges: a dark band, its shaded side darker.
    g.set_line_cap("round");
    let hedges: Vec<FieldEdge> = pw.edges(bx).into_iter().filter(|e| e.hedge).collect();
    for (colour, width) in [
        (HEDGE_LOOK.shade, HEDGE_WIDTH),
        (HEDGE_LOOK.leaf, HEDGE_WIDTH * 0.62),
    ] {
        g.set_stroke_style(colour);
        g.set_line_width(width);
        g.begin_path();
        for e in &hedges {
            g.move_to(e.a[0], e.a[1]);
            g.line_to(e.b[0], e.b[1]);
        }
        g.stroke();
    }
    g.restore();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Farmland in a disc of radius 150 m round (300, 300), a pond at (420, 300).
    fn disc() -> FieldTest<'static> {
        Box::new(|x, z| {
            if (x - 420.0).hypot(z - 300.0) < 30.0 {
                return FieldVerdict::Never;
            }
            if (x - 300.0).hypot(z - 300.0) < 150.0 {
                FieldVerdict::In
            } else {
                FieldVerdict::Out
            }
        })
    }
    const BOX: WorldBox = [0.0, 0.0, 600.0, 600.0];
    const QUARTERS: [WorldBox; 4] = [
        [0.0, 0.0, 300.0, 300.0],
        [300.0, 0.0, 600.0, 300.0],
        [0.0, 300.0, 300.0, 600.0],
        [300.0, 300.0, 600.0, 600.0],
    ];

    fn grid() -> FieldGrid {
        FieldGrid {
            size: 34.0,
            angle: 0.4,
        }
    }

    fn key(e: &FieldEdge) -> String {
        let s = |p: Pt| {
            format!(
                "{},{}",
                js::number_to_string(p[0]),
                js::number_to_string(p[1])
            )
        };
        format!("{} {}", s(e.a), s(e.b))
    }

    #[test]
    fn a_field_is_farmed_with_half_of_it_or_more_in_the_farmland_nothing_of_it_asked_in_the_water()
    {
        let pw = Patchwork::new(grid(), 7.0, disc(), None);
        let fields = pw.fields(&BOX);
        assert!(fields.len() > 20);
        for f in &fields {
            let mut inside = 0;
            for a in [0.125, 0.375, 0.625, 0.875] {
                for b in [0.125, 0.375, 0.625, 0.875] {
                    let [cx, cz] = pw.xz(f.u0 + f.len * a, f.v0 + f.depth * b);
                    assert!((cx - 420.0).hypot(cz - 300.0) >= 30.0);
                    if (cx - 300.0).hypot(cz - 300.0) < 150.0 {
                        inside += 1;
                    }
                }
            }
            assert!(inside >= 8);
            // (Every point of it says it is in it, farmed: nothing clips it.)
            let [x, z] = pw.xz(f.u0 + f.len / 2.0, f.v0 + f.depth / 2.0);
            let at = pw.at(x, z);
            assert_eq!(
                (at.row, at.col, at.farmed, at.crop),
                (f.row, f.col, true, f.crop)
            );
            assert!(pw.cut(f).is_none());
        }
    }

    #[test]
    fn every_boundary_of_a_farmed_field_once_a_hedge_only_beside_one() {
        let pw = Patchwork::new(grid(), 7.0, disc(), None);
        let edges = pw.edges(&BOX);
        let keys: Vec<String> = edges
            .iter()
            .map(|e| {
                let s = |p: Pt| format!("{},{}", js::to_fixed(p[0], 3), js::to_fixed(p[1], 3));
                format!("{} {}", s(e.a), s(e.b))
            })
            .collect();
        assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
        assert!(edges.iter().any(|e| e.hedge));
        assert!(edges.iter().any(|e| !e.hedge));
        // (A hedge's middle is on the edge of a farmed field: a step either side of it finds one.)
        for e in edges.iter().filter(|q| q.hedge) {
            let (mu, mv) = ((e.a[0] + e.b[0]) / 2.0, (e.a[1] + e.b[1]) / 2.0);
            let (nu, nv) = if e.a[0] == e.b[0] {
                (0.5, 0.0)
            } else {
                (0.0, 0.5)
            };
            let [x0, z0] = pw.xz(mu - nu, mv - nv);
            let [x1, z1] = pw.xz(mu + nu, mv + nv);
            let sides = [pw.at(x0, z0), pw.at(x1, z1)];
            assert!(sides.iter().any(|s| s.farmed));
            assert!(sides.iter().map(|s| s.hedge).fold(f64::INFINITY, f64::min) < 0.6);
        }
    }

    #[test]
    fn the_same_hedges_whichever_box_asks_a_square_in_four_gives_the_wholes() {
        let pw = Patchwork::new(grid(), 7.0, disc(), None);
        let whole: Vec<FieldEdge> = Patchwork::new(grid(), 7.0, disc(), None)
            .edges(&BOX)
            .into_iter()
            .filter(|e| e.hedge)
            .collect();
        assert_eq!(
            pw.edges(&BOX).iter().filter(|e| e.hedge).count(),
            whole.len()
        );
        // (Each stretch found by the quarters it runs through, and by no other.)
        let mut seen = HashSet::new();
        for q in &QUARTERS {
            for e in pw.edges(q) {
                if e.hedge {
                    seen.insert(key(&e));
                }
            }
        }
        assert_eq!(seen.len(), whole.len());
    }

    #[test]
    fn bales_stand_in_rows_on_the_stubble_inside_their_fields_margin() {
        let pw = Patchwork::new(grid(), 7.0, disc(), None);
        let stubble: Vec<Field> = pw
            .fields(&BOX)
            .into_iter()
            .filter(|f| f.crop == Crop::Stubble)
            .collect();
        assert!(!stubble.is_empty());
        let mut n = 0;
        for f in &stubble {
            for [u, v, _] in pw.bales(f) {
                n += 1;
                assert!(u > f.u0 + 2.0);
                assert!(u < f.u0 + f.len - 2.0);
                assert!(v > f.v0 + 2.0);
                assert!(v < f.v0 + f.depth - 2.0);
            }
        }
        assert!(n > 0);
    }

    #[test]
    fn the_same_patchwork_from_the_same_seed_another_from_another() {
        let list = |seed: f64| -> Vec<String> {
            Patchwork::new(grid(), seed, disc(), None)
                .fields(&BOX)
                .iter()
                .map(|f| format!("{},{},{}", f.row, f.col, f.crop.as_str()))
                .collect()
        };
        let again = list(7.0);
        assert_eq!(again, list(7.0));
        assert_ne!(list(8.0), again);
    }

    /// The farmland a disc of radius 150 m round (300, 300), a river 40 m wide along z = 300 through it with a 6 m beach either side.
    fn edge(x: f64, z: f64) -> f64 {
        150.0 - (x - 300.0).hypot(z - 300.0)
    }
    fn dry(_x: f64, z: f64) -> f64 {
        (z - 300.0).abs() - 26.0
    }
    fn clip() -> Option<FieldClip<'static>> {
        Some(Box::new(|x, z| [edge(x, z), dry(x, z)]))
    }
    fn clipped() -> FieldTest<'static> {
        Box::new(|x, z| {
            if edge(x, z) > 0.0 && dry(x, z) > 0.0 {
                FieldVerdict::In
            } else {
                FieldVerdict::Out
            }
        })
    }

    #[test]
    fn fields_half_in_are_farmed_and_cut_a_whole_one_where_neither_edge_comes_near() {
        let pw = Patchwork::new(grid(), 7.0, clipped(), clip());
        let fields = pw.fields(&BOX);
        let cut: Vec<&Field> = fields.iter().filter(|f| pw.cut(f).is_some()).collect();
        assert!(cut.len() > 8);
        assert!(fields.len() - cut.len() > 5);
        // (Their crop: cells inside the margin from both edges, their corners as far in as the line between the grid's points has it.)
        for f in cut {
            for poly in &pw.cut(f).unwrap().crop {
                let mut k = 0;
                while k < poly.len() {
                    let [x, z] = pw.xz(poly[k], poly[k + 1]);
                    assert!(edge(x, z).min(dry(x, z)) > MARGIN - 0.05);
                    k += 2;
                }
            }
        }
    }

    #[test]
    fn no_point_farmed_past_either_edge_and_its_crop_a_margin_in_from_them() {
        let pw = Patchwork::new(grid(), 7.0, clipped(), clip());
        let mut farmed = 0;
        let mut x = 140.0;
        while x < 460.0 {
            let mut z = 140.0;
            while z < 460.0 {
                let at = pw.at(x, z);
                if at.farmed {
                    farmed += 1;
                    assert!(edge(x, z) > 0.0);
                    assert!(dry(x, z) > 0.0);
                    assert!(at.edge <= edge(x, z).min(dry(x, z)) + 1e-6);
                }
                z += 1.3;
            }
            x += 1.3;
        }
        assert!(farmed > 10_000);
    }

    #[test]
    fn a_hedge_along_the_farmlands_edge_none_along_the_water_or_on_the_beach() {
        let pw = Patchwork::new(grid(), 7.0, clipped(), clip());
        let edges = pw.edges(&BOX);
        let contour: Vec<&FieldEdge> = edges.iter().filter(|e| e.contour).collect();
        assert!(contour.len() > 50);
        for e in &contour {
            assert!(e.hedge);
            for p in [e.a, e.b] {
                let [x, z] = pw.xz(p[0], p[1]);
                // (The disc's edge as the grid's points have it: a line between them, a few centimetres inside its curve.)
                assert!(edge(x, z).abs() < 0.1);
                assert!(dry(x, z) > -1.0);
            }
        }
        // (The patchwork's own lines run on no more than a metre past the farmland's edge, and stop short of the beach.)
        for e in edges.iter().filter(|q| !q.contour) {
            for t in [0.0, 0.5, 1.0] {
                let [x, z] = pw.xz(
                    e.a[0] + (e.b[0] - e.a[0]) * t,
                    e.a[1] + (e.b[1] - e.a[1]) * t,
                );
                assert!(edge(x, z) > -2.0);
                assert!(dry(x, z) > 0.0);
            }
        }
        // (And the ground's hedge shade beside the farmland's edge where a field is cut by it.)
        let [cx, cz] = pw.xz(contour[0].a[0], contour[0].a[1]);
        assert!(pw.at(cx, cz).hedge < 0.2);
    }

    #[test]
    fn bales_only_on_a_stubble_fields_crop_where_it_is_cut_too() {
        let pw = Patchwork::new(grid(), 7.0, clipped(), clip());
        let mut n = 0;
        for f in pw.fields(&BOX).iter().filter(|q| q.crop == Crop::Stubble) {
            for [u, v, _] in pw.bales(f) {
                n += 1;
                let [x, z] = pw.xz(u, v);
                assert!(edge(x, z).min(dry(x, z)) >= MARGIN + 3.0);
            }
        }
        assert!(n > 0);
    }

    #[test]
    fn the_same_hedges_whichever_box_asks_cut() {
        let pw = Patchwork::new(grid(), 7.0, clipped(), clip());
        let whole: HashSet<String> = Patchwork::new(grid(), 7.0, clipped(), clip())
            .edges(&BOX)
            .iter()
            .filter(|e| e.hedge)
            .map(key)
            .collect();
        let mut seen = HashSet::new();
        for q in &QUARTERS {
            for e in pw.edges(q) {
                if e.hedge {
                    seen.insert(key(&e));
                }
            }
        }
        let (mut a, mut b): (Vec<_>, Vec<_>) =
            (seen.into_iter().collect(), whole.into_iter().collect());
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }

    // not ported: farmland.test.ts "the ground's own colour" "no crop or hedge shade on what is built or a road's verge" needs nature (LandscapeLayout) and countryRoads
}
