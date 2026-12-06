//! Porch pieces and fit: a port of web/src/game/porch.ts (W0-044).
//!
//! Build mode's Porch tool, as far as it can be worked out without the simulation (which checks
//! everything again, and that nobody is shut in: sim-core `porches.rs`): the porch over a door, the
//! porch pieces under the pointer, whether they fit, and the boxes their previews are drawn as.
//!
//! A porch stands outdoors in front of a door on the ground storey, three tiles across (the door's
//! and one either side) and two out (`porch_tiles`). A piece covers whole tiles: a post one, a canopy
//! or a step platform `across` x `deep` (`piece_most`), turned to face `rot` (as a thing's: 0 towards
//! +z, 1 +x, 2 -z, 3 -x). Nothing of either may stand across a wall or a fence; pieces of a kind don't
//! overlap; a post or a platform doesn't go where the car parks, a post not on a thing.

use client_base::protocol_build::Axis;
use client_base::protocol_world::{PorchPieceInfo, PorchPieceKind};
use std::collections::HashSet;

/// Tiles across and deep a piece may be at most (sim-core `CANOPY_MOST`, `STEP_MOST`): `PIECE_MOST[kind]`.
pub fn piece_most(kind: PorchPieceKind) -> [f64; 2] {
    match kind {
        PorchPieceKind::Post => [1.0, 1.0],
        PorchPieceKind::Canopy => [3.0, 6.0],
        PorchPieceKind::Step => [4.0, 4.0],
    }
}

/// What each piece is called (as the simulation names them): `PIECE_NAME[kind]`.
pub fn piece_name(kind: PorchPieceKind) -> &'static str {
    match kind {
        PorchPieceKind::Post => "porch post",
        PorchPieceKind::Canopy => "porch canopy",
        PorchPieceKind::Step => "step platform",
    }
}

/// A box to draw a preview with: `[x0, y0, z0, x1, y1, z1]`.
pub type PreviewBox = [f64; 6];

/// A rectangle of tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A porch without its plot (`Omit<PorchInfo, 'plot'>`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Porch {
    pub axis: Axis,
    pub x: f64,
    pub z: f64,
    pub out: f64,
}

/// A porch piece without its plot (`Omit<PorchPieceInfo, 'plot'>`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PorchPiece {
    pub kind: PorchPieceKind,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub rot: f64,
}

/// The axis `PorchSite::walled` is asked about: `h` along x at line z; `v` along z at line x; `d` a diagonal across tile (x, z).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallAxis {
    H,
    V,
    D,
}

/// What a porch or a piece on the home lot has to keep clear of (the lot as the view has it).
pub struct PorchSite<'a> {
    /// The home plot (its ground rows).
    pub plot: Rect,
    /// Whether a tile is indoors (in a room).
    pub indoors: Box<dyn Fn(f64, f64) -> bool + 'a>,
    /// Whether a wall or a fence stands on an edge (`h`: along x at line z; `v`: along z at line x), or a diagonal (`d`) across tile (x, z).
    pub walled: Box<dyn Fn(WallAxis, f64, f64) -> bool + 'a>,
    /// The name (lower case) of what stands on a tile, if anything does.
    pub thing_at: Box<dyn Fn(f64, f64) -> Option<String> + 'a>,
    /// Whether the garage stands on a tile.
    pub garage: Box<dyn Fn(f64, f64) -> bool + 'a>,
    /// The home's porch pieces.
    pub pieces: Vec<PorchPieceInfo>,
    /// The driveway, where the car parks (None: none).
    pub drive: Option<Rect>,
    /// Whether the household can pay for it.
    pub affords: Box<dyn Fn(f64) -> bool + 'a>,
}

/// The tile `k` across (-1, 0, 1) and `row` out (0, 1) of a porch.
fn porch_tile(p: &Porch, k: f64, row: f64) -> [f64; 2] {
    let out = p.out > 0.0;
    if p.axis == Axis::V {
        return [if out { p.x + row } else { p.x - 1.0 - row }, p.z + k];
    }
    [p.x + k, if out { p.z + row } else { p.z - 1.0 - row }]
}

/// The tiles a porch's landing, step and canopy are over: three across, two out.
pub fn porch_tiles(p: &Porch) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for row in [0.0, 1.0] {
        for k in [-1.0, 0.0, 1.0] {
            out.push(porch_tile(p, k, row));
        }
    }
    out
}

/// The tiles a porch's posts stand on (the outer row's sides): nobody walks through them, nothing goes on them (sim-core `Porch::post_tiles`).
pub fn porch_post_tiles(p: &Porch) -> Vec<[f64; 2]> {
    vec![porch_tile(p, -1.0, 1.0), porch_tile(p, 1.0, 1.0)]
}

/// The edges inside a block of tiles (between each and the next across and down), as `(h | v, x, z)`.
pub fn inner_edges(tiles: &[[f64; 2]]) -> Vec<(Axis, f64, f64)> {
    // Coordinates are whole tile numbers; the bit pattern is the key (the TS used `${x}:${z}`).
    let key = |x: f64, z: f64| (x.to_bits(), z.to_bits());
    let has: HashSet<(u64, u64)> = tiles.iter().map(|t| key(t[0], t[1])).collect();
    let mut out = Vec::new();
    for &[x, z] in tiles {
        if has.contains(&key(x + 1.0, z)) {
            out.push((Axis::V, x + 1.0, z));
        }
        if has.contains(&key(x, z + 1.0)) {
            out.push((Axis::H, x, z + 1.0));
        }
    }
    out
}

/// The tiles a piece covers (`x`, `z`, `w`, `d` of a piece).
pub fn piece_tiles(p: &PorchPiece) -> Vec<[f64; 2]> {
    tiles_of(p.x, p.z, p.w, p.d)
}

fn tiles_of(px: f64, pz: f64, w: f64, d: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let mut z = pz;
    while z < pz + d {
        let mut x = px;
        while x < px + w {
            out.push([x, z]);
            x += 1.0;
        }
        z += 1.0;
    }
    out
}

/// Whether a piece (its `x`, `z`, `w`, `d`) covers tile (x, z).
pub fn covers(p: [f64; 4], x: f64, z: f64) -> bool {
    let [px, pz, w, d] = p;
    x >= px && z >= pz && x < px + w && z < pz + d
}

/// The piece of `kind`, `across` x `deep` tiles facing `rot`, whose tiles' middle is nearest the pointer at (cx, cz).
pub fn piece_plan(
    kind: PorchPieceKind,
    cx: f64,
    cz: f64,
    across: f64,
    deep: f64,
    rot: f64,
) -> PorchPiece {
    let (a, b) = if kind == PorchPieceKind::Post {
        (1.0, 1.0)
    } else {
        let m = piece_most(kind);
        (1f64.max(across.min(m[0])), 1f64.max(deep.min(m[1])))
    };
    let (w, d) = if rot % 2.0 == 0.0 { (a, b) } else { (b, a) };
    PorchPiece {
        kind,
        x: (cx - w / 2.0 + 0.5).floor(),
        z: (cz - d / 2.0 + 0.5).floor(),
        w,
        d,
        rot: ((rot % 4.0) + 4.0) % 4.0,
    }
}

/// The catalog's build prices for the porch pieces.
#[derive(Clone, Copy, Debug, Default)]
pub struct PorchPrices {
    pub porch_post: Option<f64>,
    pub porch_canopy: Option<f64>,
    pub porch_step: Option<f64>,
}

/// What a piece costs (`prices`: the catalog's build prices).
pub fn piece_price(kind: PorchPieceKind, tiles: f64, prices: Option<&PorchPrices>) -> f64 {
    let pr = prices.copied().unwrap_or_default();
    if kind == PorchPieceKind::Post {
        return pr.porch_post.unwrap_or(0.0);
    }
    (if kind == PorchPieceKind::Canopy {
        pr.porch_canopy.unwrap_or(0.0)
    } else {
        pr.porch_step.unwrap_or(0.0)
    }) * tiles
}

/// Whether tile (x, z) is open ground on the home lot (on it, outdoors, no diagonal across it).
fn open(site: &PorchSite, x: f64, z: f64) -> bool {
    let p = site.plot;
    x >= p.x
        && z >= p.z
        && x < p.x + p.w
        && z < p.z + p.d
        && !(site.indoors)(x, z)
        && !(site.walled)(WallAxis::D, x, z)
}

fn edge_axis(a: Axis) -> WallAxis {
    if a == Axis::H {
        WallAxis::H
    } else {
        WallAxis::V
    }
}

/// What `porch_at` answers: the porch (None while it has no side to stand on) and why it can't stand there (a short hint; None: it can).
#[derive(Clone, Debug, PartialEq)]
pub struct PorchAtResult {
    pub porch: Option<Porch>,
    pub reason: Option<String>,
}

/// The porch over door (`axis`, x, z) of the home, on its outdoor side (`door`: whether a door stands
/// on that edge): the porch (None while it has no side to stand on) and why it can't stand there
/// (a short hint; None: it can).
pub fn porch_at(
    axis: Axis,
    x: f64,
    z: f64,
    door: bool,
    site: &PorchSite,
    price: f64,
) -> PorchAtResult {
    let res = |porch: Option<Porch>, reason: Option<&str>| PorchAtResult {
        porch,
        reason: reason.map(String::from),
    };
    if !door {
        return res(None, Some("Goes over a door"));
    }
    let front = |out: f64| {
        let [tx, tz] = porch_tile(&Porch { axis, x, z, out }, 0.0, 0.0);
        !(site.indoors)(tx, tz)
    };
    let (a, b) = (front(1.0), front(-1.0));
    if a && b {
        return res(None, Some("Goes on a door into the house"));
    }
    if !a && !b {
        return res(None, Some("That door is indoors"));
    }
    let porch = Porch {
        axis,
        x,
        z,
        out: if a { 1.0 } else { -1.0 },
    };
    let no = |reason: String| PorchAtResult {
        porch: Some(porch),
        reason: Some(reason),
    };
    let tiles = porch_tiles(&porch);
    if !tiles.iter().all(|t| open(site, t[0], t[1])) {
        return no("Needs open ground on your lot in front of the door".into());
    }
    if inner_edges(&tiles)
        .iter()
        .any(|&(ax, ex, ez)| (site.walled)(edge_axis(ax), ex, ez))
    {
        return no("A wall or a fence is in the way".into());
    }
    if tiles.iter().any(|t| (site.garage)(t[0], t[1])) {
        return no("The garage is in the way".into());
    }
    for [tx, tz] in porch_post_tiles(&porch) {
        if let Some(thing) = (site.thing_at)(tx, tz) {
            return no(format!("The {thing} is in the way"));
        }
    }
    if !(site.affords)(price) {
        return no("Not enough money".into());
    }
    PorchAtResult {
        porch: Some(porch),
        reason: None,
    }
}

/// Whether piece `p` can go on the home lot (`site`): Ok, or why not (a short hint).
pub fn piece_fits(p: &PorchPiece, site: &PorchSite, price: f64) -> Result<(), String> {
    let tiles = piece_tiles(p);
    let pl = site.plot;
    if !tiles
        .iter()
        .all(|t| t[0] >= pl.x && t[1] >= pl.z && t[0] < pl.x + pl.w && t[1] < pl.z + pl.d)
    {
        return Err("Has to go on your lot".into());
    }
    if !tiles.iter().all(|t| open(site, t[0], t[1])) {
        return Err("Goes outdoors, not in a room".into());
    }
    if inner_edges(&tiles)
        .iter()
        .any(|&(ax, ex, ez)| (site.walled)(edge_axis(ax), ex, ez))
    {
        return Err("A wall or a fence is in the way".into());
    }
    if tiles.iter().any(|t| (site.garage)(t[0], t[1])) {
        return Err("The garage is in the way".into());
    }
    if site.pieces.iter().any(|q| {
        q.kind == p.kind
            && tiles
                .iter()
                .any(|t| covers([q.x, q.z, q.w, q.d], t[0], t[1]))
    }) {
        return Err(format!("There's a {} there already", piece_name(p.kind)));
    }
    if let Some(d) = site.drive
        && p.kind != PorchPieceKind::Canopy
        && tiles
            .iter()
            .any(|t| t[0] + 1.0 > d.x && t[0] < d.x + d.w && t[1] + 1.0 > d.z && t[1] < d.z + d.d)
    {
        return Err("That's where the car parks".into());
    }
    if p.kind == PorchPieceKind::Post
        && let Some(thing) = (site.thing_at)(p.x, p.z)
    {
        return Err(format!("The {thing} is in the way"));
    }
    if !(site.affords)(price) {
        return Err("Not enough money".into());
    }
    Ok(())
}

/// How high a porch's posts reach and its canopy's eaves (house.ts `PORCH_TOP`), and how deep the canopy's preview is.
const TOP: f64 = 2.34;
const ROOF: f64 = 0.5;
/// Half a wall (house.ts `T`).
const T: f64 = 0.07;

/// A porch's preview: its landing, its posts and its canopy (as `HouseBuilder.porch` lays them out).
pub fn porch_boxes(p: &Porch) -> Vec<PreviewBox> {
    let s = if p.out > 0.0 { 1.0 } else { -1.0 };
    let (line, mid) = if p.axis == Axis::H {
        (p.z, p.x + 0.5)
    } else {
        (p.x, p.z + 0.5)
    };
    let plane = line + s * T;
    let half = 0.95;
    let depth = 1.3;
    let (v0, v1) = (plane.min(plane + s * depth), plane.max(plane + s * depth));
    let axis = p.axis;
    let bx = |u0: f64, y0: f64, a: f64, u1: f64, y1: f64, b: f64| -> PreviewBox {
        let (va, vb) = (a.min(b), a.max(b));
        if axis == Axis::H {
            [u0, y0, va, u1, y1, vb]
        } else {
            [va, y0, u0, vb, y1, u1]
        }
    };
    let post = plane + s * (depth - 0.08);
    vec![
        bx(mid - half, 0.0, v0, mid + half, 0.06, v1),
        bx(
            mid - half + 0.03,
            0.06,
            post - 0.055,
            mid - half + 0.14,
            TOP,
            post + 0.055,
        ),
        bx(
            mid + half - 0.14,
            0.06,
            post - 0.055,
            mid + half - 0.03,
            TOP,
            post + 0.055,
        ),
        bx(mid - half - 0.1, TOP, v0, mid + half + 0.1, TOP + ROOF, v1),
    ]
}

/// A piece's preview: a post's column, a canopy's slab at the porch's height, a platform's slab.
pub fn piece_boxes(p: &PorchPiece) -> Vec<PreviewBox> {
    let (x0, z0, x1, z1) = (p.x, p.z, p.x + p.w, p.z + p.d);
    match p.kind {
        PorchPieceKind::Post => vec![[p.x + 0.42, 0.0, p.z + 0.42, p.x + 0.58, TOP, p.z + 0.58]],
        PorchPieceKind::Canopy => {
            vec![[x0 - 0.05, TOP, z0 - 0.05, x1 + 0.05, TOP + ROOF, z1 + 0.05]]
        }
        PorchPieceKind::Step => vec![[x0, 0.0, z0, x1, 0.08, z1]],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type B<'a> = Box<dyn Fn(f64, f64) -> bool + 'a>;

    /// A lot 0..20 x 0..20 with a house 4..10 x 4..8 (indoors), a fence along x = 14 for z 10..11, a chair at (13, 9).
    fn site() -> PorchSite<'static> {
        PorchSite {
            plot: Rect {
                x: 0.0,
                z: 0.0,
                w: 20.0,
                d: 20.0,
            },
            indoors: Box::new(|x, z| (4.0..10.0).contains(&x) && (4.0..8.0).contains(&z)),
            walled: Box::new(|axis, x, z| {
                axis == WallAxis::V && x == 14.0 && (10.0..12.0).contains(&z)
            }),
            thing_at: Box::new(|x, z| {
                if x == 13.0 && z == 9.0 {
                    Some("chair".into())
                } else {
                    None
                }
            }),
            garage: Box::new(|_, _| false),
            pieces: vec![],
            drive: Some(Rect {
                x: 16.0,
                z: 0.0,
                w: 3.0,
                d: 8.0,
            }),
            affords: Box::new(|_| true),
        }
    }

    fn pc(kind: PorchPieceKind, x: f64, z: f64, w: f64, d: f64) -> PorchPiece {
        PorchPiece {
            kind,
            x,
            z,
            w,
            d,
            rot: 0.0,
        }
    }

    fn reason(r: PorchAtResult) -> String {
        r.reason.unwrap()
    }

    #[test]
    fn a_porch_stands_on_the_outdoor_side_of_a_door_three_tiles_across_and_two_out() {
        let r = porch_at(Axis::H, 6.0, 8.0, true, &site(), 600.0);
        assert_eq!(r.reason, None);
        let porch = r.porch.unwrap();
        assert_eq!(
            porch,
            Porch {
                axis: Axis::H,
                x: 6.0,
                z: 8.0,
                out: 1.0
            }
        );
        assert_eq!(
            porch_tiles(&porch),
            vec![
                [5.0, 8.0],
                [6.0, 8.0],
                [7.0, 8.0],
                [5.0, 9.0],
                [6.0, 9.0],
                [7.0, 9.0]
            ]
        );
        assert_eq!(porch_post_tiles(&porch), vec![[5.0, 9.0], [7.0, 9.0]]);
        assert_eq!(
            porch_at(Axis::H, 6.0, 4.0, true, &site(), 600.0).porch,
            Some(Porch {
                axis: Axis::H,
                x: 6.0,
                z: 4.0,
                out: -1.0
            })
        );
        assert_eq!(
            porch_at(Axis::V, 10.0, 5.0, true, &site(), 600.0).porch,
            Some(Porch {
                axis: Axis::V,
                x: 10.0,
                z: 5.0,
                out: 1.0
            })
        );
    }

    #[test]
    fn a_porch_needs_a_door_open_ground_nothing_at_its_posts_and_the_money() {
        assert_eq!(
            reason(porch_at(Axis::H, 6.0, 8.0, false, &site(), 600.0)),
            "Goes over a door"
        );
        assert_eq!(
            reason(porch_at(Axis::H, 6.0, 6.0, true, &site(), 600.0)),
            "That door is indoors"
        );
        assert_eq!(
            reason(porch_at(Axis::H, 6.0, 14.0, true, &site(), 600.0)),
            "Goes on a door into the house"
        );
        let mut s = site();
        s.plot = Rect {
            x: 0.0,
            z: 3.0,
            w: 20.0,
            d: 17.0,
        };
        assert_eq!(
            reason(porch_at(Axis::H, 6.0, 4.0, true, &s, 600.0)),
            "Needs open ground on your lot in front of the door"
        );
        let mut s = site();
        s.indoors = Box::new(|x, z| (4.0..14.0).contains(&x) && (4.0..8.0).contains(&z));
        assert_eq!(
            reason(porch_at(Axis::H, 12.0, 8.0, true, &s, 600.0)),
            "The chair is in the way"
        );
        let mut s = site();
        s.indoors = Box::new(|x, z| (12.0..16.0).contains(&x) && z < 10.0);
        assert_eq!(
            reason(porch_at(Axis::H, 13.0, 10.0, true, &s, 600.0)),
            "A wall or a fence is in the way"
        );
        let mut s = site();
        s.affords = Box::new(|_| false);
        assert_eq!(
            reason(porch_at(Axis::H, 6.0, 8.0, true, &s, 600.0)),
            "Not enough money"
        );
    }

    #[test]
    fn a_piece_goes_on_whole_tiles_round_the_pointer_turned_with_r() {
        use PorchPieceKind::*;
        let eq = |a: PorchPiece, k, x, z, w, d, rot| {
            assert_eq!(
                a,
                PorchPiece {
                    kind: k,
                    x,
                    z,
                    w,
                    d,
                    rot
                }
            )
        };
        eq(
            piece_plan(Post, 3.4, 12.8, 2.0, 2.0, 0.0),
            Post,
            3.0,
            12.0,
            1.0,
            1.0,
            0.0,
        );
        eq(
            piece_plan(Canopy, 3.0, 12.0, 2.0, 3.0, 0.0),
            Canopy,
            2.0,
            11.0,
            2.0,
            3.0,
            0.0,
        );
        eq(
            piece_plan(Canopy, 3.0, 12.0, 2.0, 3.0, 1.0),
            Canopy,
            2.0,
            11.0,
            3.0,
            2.0,
            1.0,
        );
        let c = piece_plan(Canopy, 3.0, 12.0, 9.0, 9.0, 0.0);
        assert_eq!((c.w, c.d), (3.0, 6.0));
        let s = piece_plan(Step, 3.0, 12.0, 9.0, 9.0, 2.0);
        assert_eq!((s.w, s.d, s.rot), (4.0, 4.0, 2.0));
        let prices = PorchPrices {
            porch_post: Some(60.0),
            porch_canopy: Some(90.0),
            porch_step: Some(30.0),
        };
        assert_eq!(piece_price(Post, 1.0, Some(&prices)), 60.0);
        assert_eq!(piece_price(Canopy, 6.0, Some(&prices)), 540.0);
        assert_eq!(piece_price(Step, 4.0, Some(&prices)), 120.0);
    }

    #[test]
    fn pieces_keep_to_the_rules() {
        use PorchPieceKind::*;
        let fits = |p: PorchPiece, s: &PorchSite| piece_fits(&p, s, 0.0);
        let s = site();
        assert_eq!(fits(pc(Step, 1.0, 12.0, 2.0, 2.0), &s), Ok(()));
        assert_eq!(
            fits(pc(Step, 19.0, 12.0, 2.0, 2.0), &s),
            Err("Has to go on your lot".into())
        );
        assert_eq!(
            fits(pc(Step, 5.0, 6.0, 2.0, 2.0), &s),
            Err("Goes outdoors, not in a room".into())
        );
        assert_eq!(
            fits(pc(Canopy, 13.0, 10.0, 2.0, 1.0), &s),
            Err("A wall or a fence is in the way".into())
        );
        assert_eq!(fits(pc(Canopy, 14.0, 10.0, 2.0, 2.0), &s), Ok(()));
        let mut s2 = site();
        s2.pieces = vec![PorchPieceInfo {
            plot: 0.0,
            kind: Step,
            x: 1.0,
            z: 12.0,
            w: 2.0,
            d: 2.0,
            rot: 0.0,
        }];
        assert_eq!(
            fits(pc(Step, 2.0, 13.0, 1.0, 1.0), &s2),
            Err("There's a step platform there already".into())
        );
        assert_eq!(fits(pc(Post, 2.0, 13.0, 1.0, 1.0), &s2), Ok(()));
        assert_eq!(fits(pc(Canopy, 1.0, 12.0, 2.0, 2.0), &s2), Ok(()));
        assert_eq!(
            fits(pc(Post, 17.0, 3.0, 1.0, 1.0), &s),
            Err("That's where the car parks".into())
        );
        assert_eq!(
            fits(pc(Step, 17.0, 3.0, 1.0, 1.0), &s),
            Err("That's where the car parks".into())
        );
        assert_eq!(fits(pc(Canopy, 16.0, 2.0, 3.0, 3.0), &s), Ok(()));
        assert_eq!(
            fits(pc(Post, 13.0, 9.0, 1.0, 1.0), &s),
            Err("The chair is in the way".into())
        );
        let mut s3 = site();
        let g: B = Box::new(|x, z| x == 1.0 && z == 1.0);
        s3.garage = g;
        assert_eq!(
            fits(pc(Post, 1.0, 1.0, 1.0, 1.0), &s3),
            Err("The garage is in the way".into())
        );
    }

    #[test]
    fn previews_a_porch_as_its_landing_posts_and_canopy_a_piece_as_its_slab_or_column() {
        use PorchPieceKind::*;
        let boxes = porch_boxes(&Porch {
            axis: Axis::H,
            x: 6.0,
            z: 8.0,
            out: 1.0,
        });
        assert_eq!(boxes.len(), 4);
        for b in &boxes {
            assert!(b[2].min(b[5]) >= 8.07 - 1e-9);
        }
        assert!((boxes[0][0] + boxes[0][3] - 13.0).abs() < 0.5e-6);
        assert!((piece_boxes(&pc(Post, 3.0, 4.0, 1.0, 1.0))[0][4] - 2.34).abs() < 0.5e-6);
        assert_eq!(
            piece_boxes(&pc(Step, 3.0, 4.0, 2.0, 1.0)),
            vec![[3.0, 0.0, 4.0, 5.0, 0.08, 5.0]]
        );
        let mut e: Vec<String> = inner_edges(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]])
            .iter()
            .map(|(a, x, z)| format!("{}:{}:{}", if *a == Axis::H { "h" } else { "v" }, x, z))
            .collect();
        e.sort();
        assert_eq!(e, vec!["h:0:1", "h:1:1", "v:1:0", "v:1:1"]);
    }
}
