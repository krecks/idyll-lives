//! Land brushes: one stamp of each tool: a port of web/src/game/landBrush.ts (W0-033).

use crate::land::{
    COVER, COVER_CELL, LAND_CELL, Land, LandRect, NONE, SEA_CM, cover_span, flow_code, flow_of,
};
use client_base::js;
use client_base::noise::{clamp01, ridged, smoothstep};
use client_base::pmath;

/// A land tool. Shape: `raise`, `lower`, `smooth`, `flatten`. Water: `lake` (or the sea pushed
/// inland, started on it), `river`, `dry`. Cover: `woods`, `meadow`, `fields`, `clear`. Mountains:
/// `peak`, `range`, `level`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LandTool {
    Raise,
    Lower,
    Smooth,
    Flatten,
    Lake,
    River,
    Dry,
    Woods,
    Meadow,
    Fields,
    Clear,
    Peak,
    Range,
    Level,
}

impl LandTool {
    /// The tool's name as the TypeScript spells it.
    pub fn name(self) -> &'static str {
        match self {
            LandTool::Raise => "raise",
            LandTool::Lower => "lower",
            LandTool::Smooth => "smooth",
            LandTool::Flatten => "flatten",
            LandTool::Lake => "lake",
            LandTool::River => "river",
            LandTool::Dry => "dry",
            LandTool::Woods => "woods",
            LandTool::Meadow => "meadow",
            LandTool::Fields => "fields",
            LandTool::Clear => "clear",
            LandTool::Peak => "peak",
            LandTool::Range => "range",
            LandTool::Level => "level",
        }
    }
}

/// A tool as the palette set it: its radius (m), its strength (0..1) and, for `peak` and `range`, its height (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub tool: LandTool,
    pub radius: f64,
    pub strength: f64,
    pub height: Option<f64>,
}

/// A brush this wide (m across, twice its radius) or narrower is a point brush.
pub const POINT: f64 = 4.0;

/// Whether a brush of this `radius` is a point brush (`POINT`).
pub fn is_point(radius: f64) -> bool {
    radius * 2.0 <= POINT
}

/// What `point_grid` says: a grid's spacing and where it starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointGrid {
    pub unit: f64,
    pub offset: f64,
}

/// The grid a point brush of `tool` snaps to: the samples (every `LAND_CELL` m from 0) for most
/// tools, the cover cells' middles (every `COVER_CELL` m from half a cell in) for the cover tools.
pub fn point_grid(tool: LandTool) -> PointGrid {
    if tool_kind(tool) == ToolKind::Cover {
        PointGrid {
            unit: COVER_CELL,
            offset: COVER_CELL / 2.0,
        }
    } else {
        PointGrid {
            unit: LAND_CELL,
            offset: 0.0,
        }
    }
}

/// Where `brush` works with the pointer at (`x`, `z`): a point brush's grid point nearest it, else the pointer itself.
pub fn aim_of(brush: &Brush, x: f64, z: f64) -> [f64; 2] {
    if !is_point(brush.radius) {
        return [x, z];
    }
    let PointGrid { unit, offset } = point_grid(brush.tool);
    [
        offset + js::round((x - offset) / unit) * unit,
        offset + js::round((z - offset) / unit) * unit,
    ]
}

/// One stamp along a stroke: where (world m) and the seconds since the last one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    pub x: f64,
    pub z: f64,
    pub dt: f64,
}

/// How far sample (i, j) may change: 0 on built land, 1 well clear of it.
pub type Free<'a> = dyn Fn(f64, f64) -> f64 + 'a;
/// Whether sample (i, j) may be under water.
pub type Wettable<'a> = dyn Fn(f64, f64) -> bool + 'a;

/// What a tool changes, and what it is charged at (`landEdit.ts` `cost`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Earth,
    Water,
    Cover,
    Mountain,
}

/// The tools' groups: what they change, and what they are charged at (`landEdit.ts` `cost`).
pub fn tool_kind(tool: LandTool) -> ToolKind {
    match tool {
        LandTool::Raise | LandTool::Lower | LandTool::Smooth | LandTool::Flatten => ToolKind::Earth,
        LandTool::Lake | LandTool::River | LandTool::Dry => ToolKind::Water,
        LandTool::Woods | LandTool::Meadow | LandTool::Fields | LandTool::Clear => ToolKind::Cover,
        LandTool::Peak | LandTool::Range | LandTool::Level => ToolKind::Mountain,
    }
}

/// The cover each cover tool paints (None for the other tools).
pub fn cover_of(tool: LandTool) -> Option<u8> {
    match tool {
        LandTool::Woods => Some(COVER.woods),
        LandTool::Meadow => Some(COVER.meadow),
        LandTool::Fields => Some(COVER.fields),
        LandTool::Clear => Some(COVER.open),
        _ => None,
    }
}

/// Raise and lower move the land this fast (m/s) at the brush's middle, at strength 0 and 1.
pub const RATE: [f64; 2] = [0.5, 8.0];
/// A lake's level, started on dry land: the ground at the press less this (m).
pub const LAKE_BELOW: f64 = 0.1;
/// A river's level: never above the ground under it less this (m).
pub const RIVER_BELOW: f64 = 0.4;
/// A river dragged uphill keeps its level through this much of a rise (m); past it, it steps up with the land.
pub const RIVER_CLIMB: f64 = 1.0;
/// A river dragged into a ridge keeps its level through it, a gorge this deep at most (m), if the land past it falls
/// back to the water within `RIDGE_REACH` m along the drag; higher ground, or ground that goes on rising, it climbs.
pub const RIVER_CUT: f64 = 6.0;
/// How far ahead along the drag (m) a river looks for the far side of a ridge (`RIVER_CUT`).
pub const RIDGE_REACH: f64 = 40.0;
/// A lake's or a river's bank: dry ground round its water is raised this far over its level (m), in a ring this wide (m, at least; a quarter of the radius on wide ones).
pub const BANK: f64 = 0.25;
pub const BANK_RING: f64 = 2.5;
/// The deepest a lake or a river is dug, at strength 0 and 1 (m; the sea sheet's own bed goes no deeper than 4).
pub const DEPTH: [f64; 2] = [0.5, 4.0];
/// `dry` fills a bed this far over its old water's level (m).
pub const DRY_OVER: f64 = 0.05;
/// A river's way along the drag: from the stamp this many back to the one now (a curve reads smoothly).
pub const RIVER_WAY_STAMPS: usize = 4;

/// A mountain's height (m) when the brush gives none.
pub const MOUNTAIN_HEIGHT: f64 = 40.0;

/// The texts of `HINTS`.
pub struct Hints {
    pub water: &'static str,
}

/// Why a stroke couldn't do something, for the palette's hint line.
pub const HINTS: Hints = Hints {
    water: "Water keeps 3 m off lots and clear of roads.",
};

/// The heights, water levels and ways before a stroke (`StrokeState.base`).
#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub h: Vec<i16>,
    pub wl: Vec<i16>,
    pub flow: Option<Vec<u8>>,
}

/// What a stroke keeps from one stamp to the next (`stroke_of` makes one; `stamp` fills it in).
/// `touched` is the samples changed so far; `level` the water's level (cm) for `lake` and
/// `river`; `target` the height at the press (cm) for `flatten`; `path` the stamps' points (the
/// dragged line of `range`); `hint` says why it left something out.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeState {
    pub brush: Brush,
    /// Everything the stroke has touched so far (samples), or None before its first stamp.
    pub touched: Option<LandRect>,
    /// Stamps so far.
    pub stamps: u32,
    /// The heights, water levels and ways before the stroke: a river reads the ground it cuts into from them, and meets
    /// the water there was (a river's way there kept). None: the land itself (as it is while the stroke runs).
    pub base: Option<Base>,
    /// `flatten`: the height at the press (cm).
    pub target: Option<f64>,
    /// `lake`, `river`: the water's level (cm); a river's at its last stamp (down with the land, up where it climbs).
    pub level: Option<f64>,
    /// `river`: its way has been laid (from its second stamp on; the first stamps' water given it then).
    pub flowing: bool,
    /// `river`: its level last rose along the drag (it was dragged uphill), so it runs back against the drag; None while
    /// its level hasn't changed.
    pub against: Option<bool>,
    /// `river`: it first rose at this stamp, so the water it laid before runs back too.
    pub turn: bool,
    /// `lake`, `river`: begun in water there was (a river: the ways laid there before are kept, `river_flow`).
    pub in_water: bool,
    /// `lake`: started on the sea, so it pushes the sea inland.
    pub sea: bool,
    /// The points stamped (m): a range's line, a peak's last point.
    pub path: Vec<[f64; 2]>,
    /// Something the stroke refused (water by a lot or a road), with why.
    pub hint: Option<String>,
    /// The mountains' ridged noise seed, from where the stroke began.
    pub seed: f64,
}

/// A new stroke of `brush`. `base`: the land before it (the editor passes its copy, kept anyway
/// for undo); a river with none copies `land`'s heights and water itself.
pub fn stroke_of(brush: Brush, land: Option<&Land>, base: Option<Base>) -> StrokeState {
    let own = match (&base, land) {
        (None, Some(land)) if brush.tool == LandTool::River => Some(Base {
            h: land.h.clone(),
            wl: land.wl.clone(),
            flow: land.flow.clone(),
        }),
        _ => None,
    };
    StrokeState {
        brush,
        touched: None,
        stamps: 0,
        base: base.or(own),
        target: None,
        level: None,
        flowing: false,
        against: None,
        turn: false,
        in_water: false,
        sea: false,
        path: Vec::new(),
        hint: None,
        seed: 0.0,
    }
}

/// A height or level (cm) kept within an Int16 and off `NONE`.
fn cm_of(v: f64) -> f64 {
    js::round(v).clamp(-32767.0, 32767.0)
}

/// A number stored into an Int16Array (it wraps).
fn wrap16(v: f64) -> i16 {
    js::to_int32(v) as i16
}

/// The brush's falloff at `r` of radius `R`.
pub fn falloff(r: f64, big_r: f64) -> f64 {
    if r >= big_r {
        0.0
    } else {
        pmath::pow(1.0 - pmath::pow(r / big_r, 2.0), 2.0)
    }
}

/// The union of two rectangles (either may be None).
pub fn union_rect(a: Option<LandRect>, b: Option<LandRect>) -> Option<LandRect> {
    let Some(a) = a else {
        return b;
    };
    let Some(b) = b else {
        return Some(a);
    };
    Some(LandRect {
        i0: a.i0.min(b.i0),
        j0: a.j0.min(b.j0),
        i1: a.i1.max(b.i1),
        j1: a.j1.max(b.j1),
    })
}

fn rect_around_dims(cols: f64, rows: f64, x: f64, z: f64, reach: f64) -> Option<LandRect> {
    let i0 = 0.0_f64.max(((x - reach) / LAND_CELL).ceil());
    let j0 = 0.0_f64.max(((z - reach) / LAND_CELL).ceil());
    let i1 = cols.min(((x + reach) / LAND_CELL).floor() + 1.0);
    let j1 = rows.min(((z + reach) / LAND_CELL).floor() + 1.0);
    if i0 < i1 && j0 < j1 {
        Some(LandRect { i0, j0, i1, j1 })
    } else {
        None
    }
}

/// The samples within `reach` m of (`x`, `z`), as a rectangle cut to the land; None if none.
pub fn rect_around(land: &Land, x: f64, z: f64, reach: f64) -> Option<LandRect> {
    rect_around_dims(land.cols, land.rows, x, z, reach)
}

/// A sample's index, the nearest to world point (`x`, `z`).
fn nearest_sample(land: &Land, x: f64, z: f64) -> usize {
    let i = (land.cols - 1.0).min(0.0_f64.max(js::round(x / LAND_CELL)));
    let j = (land.rows - 1.0).min(0.0_f64.max(js::round(z / LAND_CELL)));
    (j * land.cols + i) as usize
}

/// A height (m) between the samples of `h` (bilinear, as `height_at`); None: the land's own.
fn height_in(land: &Land, h: Option<&[i16]>, x: f64, z: f64) -> f64 {
    let (cols, rows) = (land.cols, land.rows);
    let h = h.unwrap_or(&land.h);
    let fx = (cols - 1.0).min(0.0_f64.max(x / LAND_CELL));
    let fz = (rows - 1.0).min(0.0_f64.max(z / LAND_CELL));
    let i = fx.floor().min(0.0_f64.max(cols - 2.0));
    let j = fz.floor().min(0.0_f64.max(rows - 2.0));
    let (tx, tz) = (fx - i, fz - j);
    let (i1, j1) = ((i + 1.0).min(cols - 1.0), (j + 1.0).min(rows - 1.0));
    let at = |j: f64, i: f64| h[(j * cols + i) as usize] as f64;
    let top = at(j, i) * (1.0 - tx) + at(j, i1) * tx;
    let bottom = at(j1, i) * (1.0 - tx) + at(j1, i1) * tx;
    (top * (1.0 - tz) + bottom * tz) / 100.0
}

/// The height before the stroke at sample `k` (the land's own while the stroke has no base).
fn base_h(land: &Land, stroke: &StrokeState, k: usize) -> i16 {
    match &stroke.base {
        Some(b) => b.h[k],
        None => land.h[k],
    }
}

/// The water level before the stroke at sample `k` (the land's own while the stroke has no base).
fn base_wl(land: &Land, stroke: &StrokeState, k: usize) -> i16 {
    match &stroke.base {
        Some(b) => b.wl[k],
        None => land.wl[k],
    }
}

/// One stamp of `brush` at `at` on `land`: changes the land in place and returns the rectangle of
/// samples it changed (None: none). `free(i, j)` is how far sample (i, j) may change (0 on built
/// land, 1 well clear of it); `wettable(i, j)` whether it may be under water (every sample if not
/// given). `peak` and `range` only note the point here: they are raised once, on release
/// (`place_mountain`), with `mountain_ghost` to draw while dragging. A point brush works at its grid
/// point nearest `at` (`aim_of`), on that one sample or cover cell at full strength.
pub fn stamp(
    land: &mut Land,
    brush: &Brush,
    at: &Stamp,
    stroke: &mut StrokeState,
    free: &Free,
    wettable: Option<&Wettable>,
) -> Option<LandRect> {
    let [x, z] = aim_of(brush, at.x, at.z);
    if stroke.stamps == 0 {
        stroke.seed = (js::imul(js::to_int32(js::round(x)), 73856093)
            ^ js::imul(js::to_int32(js::round(z)), 19349663)) as u32 as f64;
    }
    stroke.stamps += 1;
    stroke.path.push([x, z]);
    let tool = brush.tool;
    // (A point brush's reach is half a sample, so the one sample at its middle is all it finds, at
    // a falloff of 1; a cover tool's paints the cell under it alone.)
    let point = is_point(brush.radius);
    let big_r = if point {
        LAND_CELL / 2.0
    } else {
        LAND_CELL.max(brush.radius)
    };
    let s = clamp01(brush.strength);
    let changed = match tool {
        LandTool::Raise | LandTool::Lower | LandTool::Flatten => {
            shift(land, x, z, big_r, s, at.dt.max(0.0), tool, stroke, free)
        }
        LandTool::Smooth | LandTool::Level => blend(
            land,
            x,
            z,
            big_r,
            s,
            at.dt.max(0.0),
            tool == LandTool::Level,
            free,
        ),
        LandTool::Lake | LandTool::River => {
            water(land, x, z, big_r, s, tool, stroke, free, wettable)
        }
        LandTool::Dry => dry(land, x, z, big_r, free),
        LandTool::Peak | LandTool::Range => return None,
        _ => {
            return paint(
                land,
                x,
                z,
                if point { 0.0 } else { big_r },
                cover_of(tool).unwrap_or(COVER.open),
                stroke,
                free,
            );
        }
    };
    let changed = changed?;
    settle_water(land, &changed, wettable);
    stroke.touched = union_rect(stroke.touched, Some(changed));
    Some(changed)
}

/// `raise`, `lower` and `flatten` (towards the height at the press), at the strength's rate.
#[allow(clippy::too_many_arguments)]
fn shift(
    land: &mut Land,
    x: f64,
    z: f64,
    big_r: f64,
    s: f64,
    dt: f64,
    tool: LandTool,
    stroke: &mut StrokeState,
    free: &Free,
) -> Option<LandRect> {
    let rect = rect_around(land, x, z, big_r)?;
    if dt <= 0.0 {
        return None;
    }
    let rate = (RATE[0] + (RATE[1] - RATE[0]) * s) * dt * 100.0;
    if tool == LandTool::Flatten && stroke.target.is_none() {
        stroke.target = Some(js::round(crate::land::height_at(land, x, z) * 100.0));
    }
    let cols = land.cols;
    let mut any = false;
    let mut j = rect.j0;
    while j < rect.j1 {
        let mut i = rect.i0;
        while i < rect.i1 {
            let f = falloff(pmath::hypot(i * LAND_CELL - x, j * LAND_CELL - z), big_r);
            if f > 0.0 {
                let fr = free(i, j);
                if fr > 0.0 {
                    let k = (j * cols + i) as usize;
                    let hk = land.h[k] as f64;
                    let step = rate * f * fr;
                    let next = match tool {
                        LandTool::Raise => hk + step,
                        LandTool::Lower => hk - step,
                        _ => hk + (-step).max(step.min(stroke.target.unwrap_or(0.0) - hk)),
                    };
                    let v = cm_of(next);
                    if v != hk {
                        land.h[k] = wrap16(v);
                        any = true;
                    }
                }
            }
            i += 1.0;
        }
        j += 1.0;
    }
    if any { Some(rect) } else { None }
}

/// `smooth` (towards the mean of each sample's 3 x 3) and `level` (towards the mean of the land
/// within the radius round each sample: its low-passed surroundings, from a summed-area table).
#[allow(clippy::too_many_arguments)]
fn blend(
    land: &mut Land,
    x: f64,
    z: f64,
    big_r: f64,
    s: f64,
    dt: f64,
    wide: bool,
    free: &Free,
) -> Option<LandRect> {
    let rect = rect_around(land, x, z, big_r)?;
    if dt <= 0.0 {
        return None;
    }
    let (cols, rows) = (land.cols, land.rows);
    let reach = if wide {
        1.0_f64.max(js::round(big_r / LAND_CELL))
    } else {
        1.0
    };
    // The heights round the rectangle (as far as the window reaches), summed from its corner.
    let (a0, b0) = (0.0_f64.max(rect.i0 - reach), 0.0_f64.max(rect.j0 - reach));
    let (a1, b1) = (cols.min(rect.i1 + reach), rows.min(rect.j1 + reach));
    let w = a1 - a0 + 1.0;
    let mut sat = vec![0.0_f64; (w * (b1 - b0 + 1.0)) as usize];
    let mut j = b0;
    while j < b1 {
        let mut row = 0.0;
        let mut i = a0;
        while i < a1 {
            row += land.h[(j * cols + i) as usize] as f64;
            sat[((j - b0 + 1.0) * w + (i - a0 + 1.0)) as usize] =
                sat[((j - b0) * w + (i - a0 + 1.0)) as usize] + row;
            i += 1.0;
        }
        j += 1.0;
    }
    let mean = |i: f64, j: f64| {
        let (l, t) = ((a0.max(i - reach)) - a0, (b0.max(j - reach)) - b0);
        let (r, b) = (
            (a1.min(i + reach + 1.0)) - a0,
            (b1.min(j + reach + 1.0)) - b0,
        );
        (sat[(b * w + r) as usize] - sat[(t * w + r) as usize] - sat[(b * w + l) as usize]
            + sat[(t * w + l) as usize])
            / ((r - l) * (b - t))
    };
    let pull = 1.0_f64.min((if wide { 0.5 + 2.5 * s } else { 2.0 + 18.0 * s }) * dt);
    let mut any = false;
    let mut j = rect.j0;
    while j < rect.j1 {
        let mut i = rect.i0;
        while i < rect.i1 {
            let f = falloff(pmath::hypot(i * LAND_CELL - x, j * LAND_CELL - z), big_r);
            if f > 0.0 {
                let fr = free(i, j);
                if fr > 0.0 {
                    let k = (j * cols + i) as usize;
                    let hk = land.h[k] as f64;
                    let v = cm_of(hk + (mean(i, j) - hk) * pull * f * fr);
                    if v != hk {
                        land.h[k] = wrap16(v);
                        any = true;
                    }
                }
            }
            i += 1.0;
        }
        j += 1.0;
    }
    if any { Some(rect) } else { None }
}

/// `lake` and `river`: water at the stroke's level within the radius, its bed dug as the sea
/// sheet's is (deeper the further from the shore: `0.22e + 0.004e^2` m, `e` m in, down to the
/// strength's depth), and a low bank raised round it where the ground falls away below its level.
/// A lake's level is the water's it began on (the sea's: the sea pushed inland), else the ground
/// at the press less `LAKE_BELOW`. A river's follows the land (`river_level`): down with it at once,
/// up with it only past a rise of `RIVER_CLIMB` (a gorge through a ridge, `RIVER_CUT`), so it
/// steps down the land in rapids whichever way it was dragged; meeting lower water it takes that
/// water's level, and it never raises water already there (its own laid lower up a slope it
/// climbs). A river runs along the drag, or back against it where it climbs (`river_flow`); a lake
/// is still.
#[allow(clippy::too_many_arguments)]
fn water(
    land: &mut Land,
    x: f64,
    z: f64,
    big_r: f64,
    s: f64,
    tool: LandTool,
    stroke: &mut StrokeState,
    free: &Free,
    wettable: Option<&Wettable>,
) -> Option<LandRect> {
    let cols = land.cols;
    let press = nearest_sample(land, x, z);
    let wet_before = |land: &Land, stroke: &StrokeState, k: usize| {
        let (bw, bh) = (base_wl(land, stroke, k), base_h(land, stroke, k));
        bw != NONE && bw > bh
    };
    if stroke.level.is_none() {
        stroke.in_water = wet_before(land, stroke, press);
        if stroke.in_water {
            let bw = base_wl(land, stroke, press);
            stroke.level = Some(bw as f64);
            stroke.sea = tool == LandTool::Lake && bw == SEA_CM;
        } else {
            let below = if tool == LandTool::Lake {
                LAKE_BELOW
            } else {
                RIVER_BELOW
            };
            let bh = stroke.base.as_ref().map(|b| b.h.as_slice());
            stroke.level = Some(cm_of(height_in(land, bh, x, z) * 100.0 - below * 100.0));
        }
    }
    let ring = BANK_RING.max(big_r / 4.0);
    let rect = rect_around(land, x, z, big_r + ring)?;
    if tool == LandTool::River {
        let wet = if wet_before(land, stroke, press) {
            Some(base_wl(land, stroke, press) as f64)
        } else {
            None
        };
        let mut level = river_level(
            land,
            stroke.base.as_ref().map(|b| b.h.as_slice()),
            x,
            z,
            stroke,
            wet,
        );
        // (Water there was, lower than the river, within it: the river runs into it at its level.)
        let mut j = rect.j0;
        while j < rect.j1 {
            let mut i = rect.i0;
            while i < rect.i1 {
                let k = (j * cols + i) as usize;
                if wet_before(land, stroke, k)
                    && (base_wl(land, stroke, k) as f64) < level
                    && pmath::hypot(i * LAND_CELL - x, j * LAND_CELL - z) <= big_r
                {
                    level = base_wl(land, stroke, k) as f64;
                }
                i += 1.0;
            }
            j += 1.0;
        }
        let was = stroke.level.unwrap_or(f64::NAN);
        if level != was {
            stroke.turn = stroke.against.is_none() && level > was;
            stroke.against = Some(level > was);
        }
        stroke.level = Some(level);
    }
    let big_l = stroke.level.unwrap_or(f64::NAN);
    let deepest = DEPTH[0] + (DEPTH[1] - DEPTH[0]) * s;
    let mut any = false;
    let mut j = rect.j0;
    while j < rect.j1 {
        let mut i = rect.i0;
        while i < rect.i1 {
            let r = pmath::hypot(i * LAND_CELL - x, j * LAND_CELL - z);
            if r > big_r + ring {
                i += 1.0;
                continue;
            }
            let fr = free(i, j);
            if fr <= 0.0 {
                i += 1.0;
                continue;
            }
            let k = (j * cols + i) as usize;
            let (h0, w0) = (land.h[k], land.wl[k]);
            if r <= big_r {
                if let Some(w) = wettable
                    && !w(i, j)
                {
                    stroke.hint = Some(HINTS.water.to_string());
                    i += 1.0;
                    continue;
                }
                let e = big_r - r;
                let bed = big_l - js::round(deepest.min(0.22 * e + 0.004 * e * e) * 100.0);
                let hk = land.h[k] as f64;
                if hk > bed {
                    land.h[k] = wrap16(cm_of(hk + (bed - hk) * fr));
                }
                // (A river leaves lower water as it is: up a slope, what it laid a stamp ago stays under its ground.)
                let (hk, wk) = (land.h[k], land.wl[k]);
                if (hk as f64) < big_l
                    && !(tool == LandTool::River && wk != NONE && wk > hk && (wk as f64) < big_l)
                {
                    land.wl[k] = wrap16(big_l);
                }
                // (A lake, and the sea pushed inland, are still.)
                if tool == LandTool::Lake
                    && let Some(flow) = land.flow.as_mut()
                    && flow[k] != 0
                    && land.wl[k] != NONE
                {
                    flow[k] = 0;
                    any = true;
                }
            } else {
                let (hk, wk) = (land.h[k], land.wl[k]);
                let wet = wk != NONE && wk > hk;
                let top = big_l + BANK * 100.0;
                if !wet && (hk as f64) < top {
                    land.h[k] = wrap16(cm_of(hk as f64 + (top - hk as f64) * fr));
                }
            }
            if land.h[k] != h0 || land.wl[k] != w0 {
                any = true;
            }
            i += 1.0;
        }
        j += 1.0;
    }
    let ran = if tool == LandTool::River {
        river_flow(land, x, z, big_r, stroke, free)
    } else {
        None
    };
    if any {
        union_rect(Some(rect), ran)
    } else {
        ran
    }
}

/// A river's level at its stamp at (`x`, `z`) (cm), from the stroke's last (`stroke.level`) and the land before the
/// stroke (`h`; None: the land's own): over water there was (`wet`, its level) or dry ground (the ground less
/// `RIVER_BELOW`), down to it at once; up to it past a rise of `RIVER_CLIMB`, or past a ridge's `RIVER_CUT` where the
/// land along the drag falls back to the water within `RIDGE_REACH` m (`ridge_ahead`); else the level kept, cut into
/// the land.
fn river_level(
    land: &Land,
    h: Option<&[i16]>,
    x: f64,
    z: f64,
    stroke: &StrokeState,
    wet: Option<f64>,
) -> f64 {
    let was = stroke.level.unwrap_or(f64::NAN);
    let refl = match wet {
        Some(w) => w,
        None => js::round(height_in(land, h, x, z) * 100.0) - RIVER_BELOW * 100.0,
    };
    if refl <= was {
        return refl;
    }
    let rise = refl - was;
    if rise <= RIVER_CLIMB * 100.0 {
        return was;
    }
    if wet.is_none() && rise <= RIVER_CUT * 100.0 && ridge_ahead(land, h, x, z, stroke) {
        return was;
    }
    refl
}

/// Whether the land before the stroke (`h`) ahead of a river's stamp at (`x`, `z`), along the drag, falls back to
/// within `RIVER_CLIMB` of its level within `RIDGE_REACH` m, rising no more than `RIVER_CUT` over it before then: a
/// ridge the river cuts through.
fn ridge_ahead(land: &Land, h: Option<&[i16]>, x: f64, z: f64, stroke: &StrokeState) -> bool {
    let Some(way) = drag_of(&stroke.path, x, z) else {
        return false;
    };
    let level = stroke.level.unwrap_or(f64::NAN);
    let mut t = LAND_CELL;
    while t <= RIDGE_REACH {
        let (px, pz) = (x + way[0] * t, z + way[1] * t);
        if px < 0.0
            || pz < 0.0
            || px > (land.cols - 1.0) * LAND_CELL
            || pz > (land.rows - 1.0) * LAND_CELL
        {
            return false;
        }
        let over = height_in(land, h, px, pz) * 100.0 - RIVER_BELOW * 100.0 - level;
        if over > RIVER_CUT * 100.0 {
            return false;
        }
        if over <= RIVER_CLIMB * 100.0 {
            return true;
        }
        t += LAND_CELL;
    }
    false
}

/// Which way a stroke is dragged at (`x`, `z`) (a unit vector): from the stamp `RIVER_WAY_STAMPS` back; None before it has gone half a sample.
fn drag_of(path: &[[f64; 2]], x: f64, z: f64) -> Option<[f64; 2]> {
    let [bx, bz] = path[(path.len() - 1).saturating_sub(RIVER_WAY_STAMPS)];
    let (dx, dz) = (x - bx, z - bz);
    let length = pmath::hypot(dx, dz);
    if length < LAND_CELL / 2.0 {
        None
    } else {
        Some([dx / length, dz / length])
    }
}

/// A river's way laid on its water round its stamp at (`x`, `z`): along the drag (back against it while the river
/// climbs: `StrokeState.against`), from the stamp `RIVER_WAY_STAMPS` back to this one, blended into the way already
/// laid by the falloff (all of it at the middle), so a bend turns smoothly. The first stamps' water, laid before there
/// was a way, is given it once there is one; if the river first climbs once it has a way, the way it laid till then is
/// turned round (it runs down to where it began). The sea and a
/// generated river (at the sea's level) stay as they were. A drawn river's way there before the stroke is laid again
/// where a stroke begun on dry land runs over it (a river drawn back the other way turns it round), and kept by one
/// begun in water (it runs on from there). Says the samples whose way changed (None: none).
fn river_flow(
    land: &mut Land,
    x: f64,
    z: f64,
    big_r: f64,
    stroke: &mut StrokeState,
    free: &Free,
) -> Option<LandRect> {
    let drag = drag_of(&stroke.path, x, z)?;
    let way = if stroke.against == Some(true) {
        [-drag[0], -drag[1]]
    } else {
        drag
    };
    let n = (land.cols * land.rows) as usize;
    land.flow.get_or_insert_with(|| vec![0; n]);
    let Land {
        cols,
        rows,
        h,
        wl,
        flow,
        ..
    } = land;
    let (cols, rows) = (*cols, *rows);
    let Some(flow) = flow.as_mut() else {
        return None;
    };
    let StrokeState {
        path,
        base,
        touched,
        flowing,
        turn,
        in_water,
        ..
    } = stroke;
    let base = base.as_ref();
    let in_water = *in_water;
    let kept = |k: usize| -> bool {
        match base {
            Some(b) => {
                b.wl[k] != NONE
                    && b.wl[k] > b.h[k]
                    && (b.wl[k] == SEA_CM
                        || (in_water && b.flow.as_ref().is_some_and(|f| f[k] != 0)))
            }
            None => false,
        }
    };
    let mut changed: Option<LandRect> = None;
    let lay =
        |flow: &mut Vec<u8>, changed: &mut Option<LandRect>, cx: f64, cz: f64, blend: bool| {
            let Some(rect) = rect_around_dims(cols, rows, cx, cz, big_r) else {
                return;
            };
            let mut j = rect.j0;
            while j < rect.j1 {
                let mut i = rect.i0;
                while i < rect.i1 {
                    let k = (j * cols + i) as usize;
                    let r = pmath::hypot(i * LAND_CELL - cx, j * LAND_CELL - cz);
                    if r > big_r || wl[k] == NONE || wl[k] <= h[k] || free(i, j) <= 0.0 || kept(k) {
                        i += 1.0;
                        continue;
                    }
                    // (A way this stroke hasn't laid yet, the one there before it, is replaced whole: only the stroke's own blend.)
                    let old = match base.and_then(|b| b.flow.as_ref()) {
                        Some(bf) if flow[k] == bf[k] => None,
                        _ => flow_of(flow[k]),
                    };
                    
                    let code: u8 = if !blend {
                        if old.is_some() {
                            i += 1.0;
                            continue;
                        }
                        flow_code(way[0], way[1])
                    } else {
                        // (A point brush's one sample, at its middle, takes the way whole.)
                        let f = if r <= LAND_CELL / 2.0 {
                            1.0
                        } else {
                            falloff(r, big_r)
                        };
                        match old {
                            Some(o) => {
                                let c = flow_code(
                                    o[0] * (1.0 - f) + way[0] * f,
                                    o[1] * (1.0 - f) + way[1] * f,
                                );
                                if c != 0 { c } else { flow_code(way[0], way[1]) }
                            }
                            None => flow_code(way[0], way[1]),
                        }
                    };
                    if code != flow[k] {
                        flow[k] = code;
                        *changed = union_rect(
                            *changed,
                            Some(LandRect {
                                i0: i,
                                j0: j,
                                i1: i + 1.0,
                                j1: j + 1.0,
                            }),
                        );
                    }
                    i += 1.0;
                }
                j += 1.0;
            }
        };
    if !*flowing {
        *flowing = true;
        for p in 0..path.len().saturating_sub(1) {
            lay(flow, &mut changed, path[p][0], path[p][1], false);
        }
    } else if *turn && let Some(t) = *touched {
        let mut j = t.j0;
        while j < t.j1 {
            let mut i = t.i0;
            while i < t.i1 {
                let k = (j * cols + i) as usize;
                let before = base.and_then(|b| b.flow.as_ref()).map_or(0, |f| f[k]);
                if let Some(v) = flow_of(flow[k])
                    && flow[k] != before
                    && wl[k] != NONE
                    && wl[k] > h[k]
                    && !kept(k)
                {
                    flow[k] = flow_code(-v[0], -v[1]);
                    changed = union_rect(
                        changed,
                        Some(LandRect {
                            i0: i,
                            j0: j,
                            i1: i + 1.0,
                            j1: j + 1.0,
                        }),
                    );
                }
                i += 1.0;
            }
            j += 1.0;
        }
    }
    *turn = false;
    lay(flow, &mut changed, x, z, true);
    changed
}

/// `dry`: the water within the radius gone, its bed filled to just over its old level.
fn dry(land: &mut Land, x: f64, z: f64, big_r: f64, free: &Free) -> Option<LandRect> {
    let rect = rect_around(land, x, z, big_r)?;
    let cols = land.cols;
    let mut any = false;
    let mut j = rect.j0;
    while j < rect.j1 {
        let mut i = rect.i0;
        while i < rect.i1 {
            let k = (j * cols + i) as usize;
            if land.wl[k] == NONE || pmath::hypot(i * LAND_CELL - x, j * LAND_CELL - z) > big_r {
                i += 1.0;
                continue;
            }
            let fr = free(i, j);
            if fr <= 0.0 {
                i += 1.0;
                continue;
            }
            let top = land.wl[k] as f64 + DRY_OVER * 100.0;
            let hk = land.h[k] as f64;
            if hk < top {
                land.h[k] = wrap16(cm_of(hk + (top - hk) * fr));
            }
            if land.h[k] >= land.wl[k] {
                land.wl[k] = NONE;
                if let Some(flow) = land.flow.as_mut() {
                    flow[k] = 0;
                }
            }
            any = true;
            i += 1.0;
        }
        j += 1.0;
    }
    if any { Some(rect) } else { None }
}

/// The cover tools: `cover` on every cover cell where the falloff is over a half, and always on the
/// cell under the brush's middle (so a small brush never paints nothing; `R` 0 paints that cell
/// alone), where the land is free to change.
fn paint(
    land: &mut Land,
    x: f64,
    z: f64,
    big_r: f64,
    cover: u8,
    stroke: &mut StrokeState,
    free: &Free,
) -> Option<LandRect> {
    let (cw, cd) = (cover_span(land.cols), cover_span(land.rows));
    let (mc, mr) = ((x / COVER_CELL).floor(), (z / COVER_CELL).floor());
    let c0 = 0.0_f64.max(mc.min(((x - big_r) / COVER_CELL).floor()));
    let r0 = 0.0_f64.max(mr.min(((z - big_r) / COVER_CELL).floor()));
    let c1 = cw.min((mc + 1.0).max(((x + big_r) / COVER_CELL).ceil()));
    let r1 = cd.min((mr + 1.0).max(((z + big_r) / COVER_CELL).ceil()));
    let mut out: Option<LandRect> = None;
    let mut r = r0;
    while r < r1 {
        let mut c = c0;
        while c < c1 {
            let (cx, cz) = ((c + 0.5) * COVER_CELL, (r + 0.5) * COVER_CELL);
            if (c != mc || r != mr) && falloff(pmath::hypot(cx - x, cz - z), big_r) <= 0.5 {
                c += 1.0;
                continue;
            }
            let (i, j) = (
                (land.cols - 1.0).min(js::round(cx / LAND_CELL)),
                (land.rows - 1.0).min(js::round(cz / LAND_CELL)),
            );
            let at = (r * cw + c) as usize;
            if free(i, j) <= 0.5 || land.cover[at] == cover {
                c += 1.0;
                continue;
            }
            land.cover[at] = cover;
            out = union_rect(
                out,
                Some(cover_samples(
                    land,
                    &LandRect {
                        i0: c,
                        j0: r,
                        i1: c + 1.0,
                        j1: r + 1.0,
                    },
                )),
            );
            c += 1.0;
        }
        r += 1.0;
    }
    stroke.touched = union_rect(stroke.touched, out);
    out
}

/// The samples a rectangle of cover cells lies over (each cell's corners).
pub fn cover_samples(land: &Land, cells: &LandRect) -> LandRect {
    let k = COVER_CELL / LAND_CELL;
    LandRect {
        i0: cells.i0 * k,
        j0: cells.j0 * k,
        i1: land.cols.min(cells.i1 * k + 1.0),
        j1: land.rows.min(cells.j1 * k + 1.0),
    }
}

/// The cover cells a rectangle of samples reaches.
pub fn cover_cells(land: &Land, rect: &LandRect) -> LandRect {
    let k = COVER_CELL / LAND_CELL;
    LandRect {
        i0: (rect.i0 / k).floor(),
        j0: (rect.j0 / k).floor(),
        i1: cover_span(land.cols).min((rect.i1 / k).ceil()),
        j1: cover_span(land.rows).min((rect.j1 / k).ceil()),
    }
}

/// The water in `rect` (and only there) settled after its ground changed: a level stays only where
/// it stands over its ground (raised sea or lake dries out), and dry ground under the level of the
/// water beside it fills from it (lowered by the sea, it becomes sea), spreading through the
/// rectangle and no further, and never onto ground `wettable` refuses. Water gone takes its way
/// (`Land.flow`) with it. Returns `rect`.
pub fn settle_water(land: &mut Land, rect: &LandRect, wettable: Option<&Wettable>) -> LandRect {
    let (cols, rows) = (land.cols, land.rows);
    let LandRect { i0, j0, i1, j1 } = *rect;
    let mut j = j0;
    while j < j1 {
        let mut k = (j * cols + i0) as usize;
        let end = (j * cols + i1) as usize;
        while k < end {
            if !(land.wl[k] == NONE || land.wl[k] > land.h[k]) {
                land.wl[k] = NONE;
                if let Some(flow) = land.flow.as_mut() {
                    flow[k] = 0;
                }
            }
            k += 1;
        }
        j += 1.0;
    }
    // From the wet samples in it and round it, into the dry ground in it lower than their water.
    let mut queue: Vec<usize> = Vec::new();
    let mut j = 0.0_f64.max(j0 - 1.0);
    while j < rows.min(j1 + 1.0) {
        let mut i = 0.0_f64.max(i0 - 1.0);
        while i < cols.min(i1 + 1.0) {
            if crate::land::wet_at(land, i, j) {
                queue.push((j * cols + i) as usize);
            }
            i += 1.0;
        }
        j += 1.0;
    }
    let mut q = 0;
    while q < queue.len() {
        let k = queue[q];
        let (i, j) = ((k as f64) % cols, ((k as f64) / cols).floor());
        for (ni, nj) in [(i - 1.0, j), (i + 1.0, j), (i, j - 1.0), (i, j + 1.0)] {
            if ni < i0 || nj < j0 || ni >= i1 || nj >= j1 {
                continue;
            }
            let n = (nj * cols + ni) as usize;
            if land.wl[n] != NONE || land.h[n] >= land.wl[k] {
                continue;
            }
            if let Some(w) = wettable
                && !w(ni, nj)
            {
                continue;
            }
            land.wl[n] = land.wl[k];
            queue.push(n);
        }
        q += 1;
    }
    *rect
}

// ---- Mountains -------------------------------------------------------------------------------

/// How a mountain falls away from its crest (`t`: the distance over the radius, 0..1).
fn profile(t: f64) -> f64 {
    if t >= 1.0 {
        0.0
    } else {
        1.0 - smoothstep(0.0, 1.0, t)
    }
}

/// A peak (one point) or a range (along the dragged line): the height it adds (m) at a point, and the samples it reaches.
pub struct Mountain {
    /// The height (m) the mountain adds at (`x`, `z`).
    pub lift: Box<dyn Fn(f64, f64) -> f64>,
    /// World bounds (m): x0, z0, x1, z1.
    pub bounds: [f64; 4],
}

/// The mountain a `peak` or `range` stroke raises: `H x g(d/R) x (0.6 + 0.4 x ridged)`, `d` the
/// distance from the peak (the stroke's last point) or from the range's line, `H` the brush's
/// height, `g` falling from 1 at the crest to 0 at the radius. None before the stroke has a point.
pub fn mountain_of(stroke: &StrokeState) -> Option<Mountain> {
    let StrokeState { brush, path, .. } = stroke;
    if path.is_empty() {
        return None;
    }
    let line: Vec<[f64; 2]> = if brush.tool == LandTool::Range {
        path.clone()
    } else {
        vec![path[path.len() - 1]]
    };
    let big_r = (LAND_CELL * 2.0).max(brush.radius);
    let big_h = brush.height.unwrap_or(MOUNTAIN_HEIGHT);
    let k = 1.6 / big_r;
    let seed = stroke.seed;
    let xmin = line.iter().fold(f64::INFINITY, |a, p| a.min(p[0]));
    let zmin = line.iter().fold(f64::INFINITY, |a, p| a.min(p[1]));
    let xmax = line.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[0]));
    let zmax = line.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[1]));
    let distance = move |x: f64, z: f64, line: &[[f64; 2]]| {
        let mut best = pmath::hypot(x - line[0][0], z - line[0][1]);
        for n in 1..line.len() {
            let ([ax, az], [bx, bz]) = (line[n - 1], line[n]);
            let (dx, dz) = (bx - ax, bz - az);
            let d2 = dx * dx + dz * dz;
            let t = clamp01(
                ((x - ax) * dx + (z - az) * dz) / if d2 == 0.0 || d2.is_nan() { 1.0 } else { d2 },
            );
            best = best.min(pmath::hypot(x - ax - dx * t, z - az - dz * t));
        }
        best
    };
    Some(Mountain {
        lift: Box::new(move |x, z| {
            let g = profile(distance(x, z, &line) / big_r);
            if g > 0.0 {
                big_h * g * (0.6 + 0.4 * ridged(x * k, z * k, seed, 5))
            } else {
                0.0
            }
        }),
        bounds: [xmin - big_r, zmin - big_r, xmax + big_r, zmax + big_r],
    })
}

/// A mountain's ghost to draw while dragging: the height it would add (m) every `step` m over `cols` x `rows` points from (`x0`, `z0`).
#[derive(Clone, Debug, PartialEq)]
pub struct MountainGhost {
    pub x0: f64,
    pub z0: f64,
    pub step: f64,
    pub cols: f64,
    pub rows: f64,
    pub lift: Vec<f32>,
}

/// The ghost of the mountain a `peak` or `range` stroke would raise (`mountain_of`), every `step` m (the TS default: 4); None before it has a point.
pub fn mountain_ghost(stroke: &StrokeState, step: Option<f64>) -> Option<MountainGhost> {
    let step = step.unwrap_or(4.0);
    let m = mountain_of(stroke)?;
    let [x0, z0, x1, z1] = m.bounds;
    let cols = ((x1 - x0) / step).ceil() + 1.0;
    let rows = ((z1 - z0) / step).ceil() + 1.0;
    let mut lift = vec![0.0_f32; (cols * rows) as usize];
    for r in 0..rows as usize {
        for c in 0..cols as usize {
            lift[r * cols as usize + c] =
                (m.lift)(x0 + c as f64 * step, z0 + r as f64 * step) as f32;
        }
    }
    Some(MountainGhost {
        x0,
        z0,
        step,
        cols,
        rows,
        lift,
    })
}

/// Raises the mountain of a `peak` or `range` stroke on `land` (scaled by `free`), on release; the samples it changed, or None.
pub fn place_mountain(
    land: &mut Land,
    stroke: &mut StrokeState,
    free: &Free,
    wettable: Option<&Wettable>,
) -> Option<LandRect> {
    let m = mountain_of(stroke)?;
    let [x0, z0, x1, z1] = m.bounds;
    let i0 = 0.0_f64.max((x0 / LAND_CELL).ceil());
    let j0 = 0.0_f64.max((z0 / LAND_CELL).ceil());
    let i1 = land.cols.min((x1 / LAND_CELL).floor() + 1.0);
    let j1 = land.rows.min((z1 / LAND_CELL).floor() + 1.0);
    if i0 >= i1 || j0 >= j1 {
        return None;
    }
    let mut any = false;
    let mut j = j0;
    while j < j1 {
        let mut i = i0;
        while i < i1 {
            let fr = free(i, j);
            if fr > 0.0 {
                let lift = (m.lift)(i * LAND_CELL, j * LAND_CELL) * fr;
                if lift > 0.0 {
                    let k = (j * land.cols + i) as usize;
                    let v = cm_of(land.h[k] as f64 + lift * 100.0);
                    if v != land.h[k] as f64 {
                        land.h[k] = wrap16(v);
                        any = true;
                    }
                }
            }
            i += 1.0;
        }
        j += 1.0;
    }
    if !any {
        return None;
    }
    let rect = settle_water(land, &LandRect { i0, j0, i1, j1 }, wettable);
    stroke.touched = union_rect(stroke.touched, Some(rect));
    Some(rect)
}

// not ported: landBrush.test.ts "raise lifts the middle most ...", "smooth evens rough land ...", every case of
// 'water tools', "dry takes the water away ...", "a river runs along the drag ...", "a river drawn into another ...",
// "a river drawn back over another ...", "the water settles ...", "the cover tools paint 4 m cells ...",
// "a peak and a range go up on release ..." (the editor part; its bare-stroke ghost is ported below), every case of
// 'undo', 'the built land' and 'cost', the point-brush cases that stroke through the editor, and 'time'
// need `landEdit` (`LandEditor`, `applyLand`, `landZones`) or `townCheck`.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::land::blank_land;

    fn free(_: f64, _: f64) -> f64 {
        1.0
    }

    fn brush(tool: LandTool, radius: f64, strength: f64) -> Brush {
        Brush {
            tool,
            radius,
            strength,
            height: None,
        }
    }

    #[test]
    fn four_m_and_under_is_a_point_brush_it_aims_at_the_nearest_sample_a_cover_tool_at_the_cell_under_the_pointer()
     {
        assert!(is_point(POINT / 2.0));
        assert!(!is_point(POINT / 2.0 + 0.01));
        assert_eq!(
            aim_of(&brush(LandTool::Raise, 0.5, 1.0), 101.0, 98.9),
            [102.0, 98.0]
        );
        assert_eq!(
            aim_of(&brush(LandTool::Woods, 2.0, 1.0), 101.0, 99.9),
            [102.0, 98.0]
        );
        assert_eq!(
            aim_of(&brush(LandTool::Woods, 2.0, 1.0), 100.1, 100.1),
            [102.0, 102.0]
        );
        assert_eq!(
            aim_of(&brush(LandTool::Raise, 3.0, 1.0), 101.0, 98.9),
            [101.0, 98.9]
        );
    }

    #[test]
    fn a_bare_stroke_has_a_ghost_too() {
        let mut ridge = blank_land(512.0, 512.0, "drawn");
        let mut s = stroke_of(brush(LandTool::Range, 40.0, 1.0), None, None);
        let b = s.brush;
        stamp(
            &mut ridge,
            &b,
            &Stamp {
                x: 10.0,
                z: 10.0,
                dt: 0.0,
            },
            &mut s,
            &free,
            None,
        );
        assert!(mountain_ghost(&s, None).unwrap().cols > 10.0);
    }

    #[test]
    fn a_peak_goes_up_on_release() {
        let mut land = blank_land(512.0, 512.0, "drawn");
        let mut s = stroke_of(
            Brush {
                tool: LandTool::Peak,
                radius: 60.0,
                strength: 1.0,
                height: Some(50.0),
            },
            None,
            None,
        );
        let b = s.brush;
        stamp(
            &mut land,
            &b,
            &Stamp {
                x: 200.0,
                z: 200.0,
                dt: 0.0,
            },
            &mut s,
            &free,
            None,
        );
        stamp(
            &mut land,
            &b,
            &Stamp {
                x: 256.0,
                z: 256.0,
                dt: 0.1,
            },
            &mut s,
            &free,
            None,
        );
        let ghost = mountain_ghost(&s, None).unwrap();
        assert!(ghost.lift.iter().cloned().fold(0.0_f32, f32::max) > 25.0);
        assert!(land.h.iter().all(|&h| h == 0));
        assert!(place_mountain(&mut land, &mut s, &free, None).is_some());
        let at = |x: f64, z: f64| {
            (js::round(z / LAND_CELL) * land.cols + js::round(x / LAND_CELL)) as usize
        };
        assert!(land.h[at(256.0, 256.0)] >= 2990);
        assert!(land.h[at(256.0, 256.0)] <= 5000);
        assert_eq!(land.h[at(256.0 + 62.0, 256.0)], 0);
    }
}
