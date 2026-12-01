//! The mesh builder: a port of web/src/render/shared/geometry.ts (W0-051).

use client_base::js;
use client_base::pmath;

/// A point or a vector.
pub type V3 = [f64; 3];

/// Vertex-colour alpha for the plain finish: [0, 0.5) dielectric, [0.5, 1] metal; roughness scaled within. The
/// surface shader decodes it (`pc/shaders/surface.ts`).
pub fn encode_finish(roughness: f64, metallic: f64) -> f64 {
    let r = 0.999f64.min(0f64.max(roughness)) * 0.5;
    if metallic >= 0.5 { 0.5 + r } else { r }
}

/// Custom vertex attribute: [mask A, kind, mask B, 0]; see `WallCutPlugin`.
pub const WALL_CUT_KIND: &str = "wallCut";

/// Cutaway behaviour of a vertex when its wall is cut: keep, clamp to stub height, hide.
#[allow(non_upper_case_globals)]
pub struct Cut;
#[allow(non_upper_case_globals)]
impl Cut {
    pub const Keep: u32 = 0;
    pub const Clamp: u32 = 1;
    pub const Hide: u32 = 2;
}

/// Cut mask bits: the wall hides what is behind it when the camera looks along +x, -x, +z, -z.
#[allow(non_upper_case_globals, non_camel_case_types)]
pub struct LOOK;
#[allow(non_upper_case_globals)]
impl LOOK {
    pub const PosX: u32 = 1;
    pub const NegX: u32 = 2;
    pub const PosZ: u32 = 4;
    pub const NegZ: u32 = 8;
    pub const All: u32 = 15;
}

/// A mesh's triangle corners: 16 bits up to 65,535 vertices, else 32.
#[derive(Debug, Clone, PartialEq)]
pub enum Indices {
    U16(Vec<u16>),
    U32(Vec<u32>),
}

/// What `Geo::mesh_data` is asked for (`{ colors?, cut? }`).
#[derive(Debug, Clone, Copy, Default)]
pub struct MeshOptions {
    pub colors: bool,
    pub cut: bool,
}

/// A mesh's vertex arrays as a renderer uploads them (`Geo.meshData`). The colours and the cutaway
/// attribute are a byte a channel (40 bytes a vertex, not 64): the colours come from hex colours (a
/// ridge cap's darkened by a fifth: within half a step of 255), the cutaway's are small whole numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshData {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Indices,
    /// sRGB vertex colours (RGBA, 0..255 for 0..1), if asked for.
    pub colors: Option<Vec<u8>>,
    /// The cutaway attribute (`WALL_CUT_KIND`, 4 per vertex: masks 0..15, kind 0..2), if asked for.
    pub cut: Option<Vec<u8>>,
    /// Whether a vertex colour is translucent (the mesh then blends by vertex alpha).
    pub vertex_alpha: bool,
}

/// A colour channel (0..1, sRGB) as the byte uploaded for it (0..255): rounded, clamped, NaN as 0.
fn byte(v: f64) -> u8 {
    if v <= 0.0 {
        0
    } else if v >= 1.0 {
        255
    } else {
        js::to_int32(v * 255.0 + 0.5) as u8
    }
}

/// A number stored in a `Uint8Array`: modulo 256.
fn to_u8(x: f64) -> u8 {
    js::to_uint32(x) as u8
}

/// Builds vertex arrays (positions, normals and UVs in 64-bit floats, so `mesh_data` rounds them to 32 bits; colours
/// and the cutaway a byte a channel, as uploaded).
#[derive(Clone)]
pub struct Geo {
    p: Vec<f64>,
    n: Vec<f64>,
    t: Vec<f64>,
    c: Vec<u8>,
    k: Vec<u8>,
    i: Vec<u32>,
    /// Some vertex's alpha is under 1 (the mesh then blends by vertex alpha, `MeshData.vertex_alpha`).
    see_through: bool,
    /// sRGB colour applied to added vertices.
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
    pub mask_a: u32,
    pub mask_b: u32,
    pub kind: u32,
    /// The chamfer (m) `box` gives a box's edges (`eased_box`); 0: sharp.
    pub ease: f64,
    /// Vertices below this height (m) sink `sink_by` under the stub where their wall is cut (`sink_under`); None: none.
    sink_top: Option<f64>,
    sink_by: f64,
    /// While set, `poly` writes nothing and keeps each call here instead (the street's `RoutedGeo`: each polygon goes
    /// into the chunk its middle is in, replayed there with `Routed::replay`).
    pub routed: Option<Vec<Routed>>,
}

/// A `poly` call kept by a routing `Geo` (`Geo::routed`): its arguments and the state it was made in.
#[derive(Clone)]
pub struct Routed {
    pub points: Vec<V3>,
    pub n: V3,
    pub uvs: Option<Vec<[f64; 2]>>,
    pub alphas: Option<Vec<f64>>,
    pub tints: Option<Vec<V3>>,
    pub rgba: [f64; 4],
    pub kind: u32,
    pub mask_a: u32,
    pub mask_b: u32,
}

impl Routed {
    /// The polygon's middle (x, z): which chunk it goes into.
    pub fn middle(&self) -> (f64, f64) {
        let (mut x, mut z) = (0.0, 0.0);
        for p in &self.points {
            x += p[0];
            z += p[2];
        }
        let n = self.points.len() as f64;
        (x / n, z / n)
    }

    /// Writes it into `g` in the state it was made in (as the TS's `RoutedGeo.poly` sets the target's).
    pub fn replay(&self, g: &mut Geo) {
        [g.r, g.g, g.b, g.a] = self.rgba;
        g.kind = self.kind;
        g.mask_a = self.mask_a;
        g.mask_b = self.mask_b;
        g.poly(
            &self.points,
            self.n,
            self.uvs.as_deref(),
            self.alphas.as_deref(),
            self.tints.as_deref(),
        );
    }
}

impl Default for Geo {
    fn default() -> Self {
        Geo::new()
    }
}

impl Geo {
    pub fn new() -> Geo {
        Geo {
            p: Vec::new(),
            n: Vec::new(),
            t: Vec::new(),
            c: Vec::new(),
            k: Vec::new(),
            i: Vec::new(),
            see_through: false,
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
            mask_a: LOOK::All,
            mask_b: LOOK::All,
            kind: Cut::Keep,
            ease: 0.0,
            sink_top: None,
            sink_by: 0.0,
            routed: None,
        }
    }

    /// A geometry that keeps its polygons to route them (`Geo::routed`).
    pub fn routing() -> Geo {
        let mut g = Geo::new();
        g.routed = Some(Vec::new());
        g
    }

    /// Positions (3 a vertex), as written.
    pub fn pos(&self) -> &[f64] {
        &self.p
    }
    /// Normals (3 a vertex), as `pos`.
    pub fn nor(&self) -> &[f64] {
        &self.n
    }
    /// UVs (2 a vertex), as `pos`.
    pub fn uv(&self) -> &[f64] {
        &self.t
    }
    /// Colours (RGBA, a byte a channel), as `pos`.
    pub fn col(&self) -> &[u8] {
        &self.c
    }
    /// The cutaway attribute (4 a vertex), as `pos`.
    pub fn cut(&self) -> &[u8] {
        &self.k
    }
    /// Triangles (3 corners each), as `pos`.
    pub fn idx(&self) -> &[u32] {
        &self.i
    }
    pub fn vertex_count(&self) -> usize {
        self.p.len() / 3
    }
    pub fn empty(&self) -> bool {
        self.i.is_empty()
    }

    pub fn color(&mut self, hex: &str, alpha: f64) -> &mut Self {
        let text: String = hex.chars().skip(1).collect();
        let v = js::to_int32(js::parse_int(&text, 16));
        self.r = ((v >> 16) & 255) as f64 / 255.0;
        self.g = ((v >> 8) & 255) as f64 / 255.0;
        self.b = (v & 255) as f64 / 255.0;
        self.a = alpha;
        self
    }

    /// Vertices after this lower than `top` (m) clamp `by` m under the stub where their wall is cut (the cutaway
    /// attribute's fourth byte, in millimetres: `shaders/cutaway.ts`), those at `top` to the stub itself: so a wall's
    /// eased top (its faces stopping `by` short of it, a chamfer up to its cap) keeps its chamfer cut. None: none.
    pub fn sink_under(&mut self, top: Option<f64>, by: f64) -> &mut Self {
        self.sink_top = top;
        self.sink_by = by;
        self
    }

    /// Boxes after this chamfered `c` m on their edges (`eased_box`; 0: sharp), as a model's are.
    pub fn easing(&mut self, c: f64) -> &mut Self {
        self.ease = c;
        self
    }

    /// Cutaway data for following vertices.
    pub fn cutting(&mut self, kind: u32, mask_a: u32, mask_b: u32) -> &mut Self {
        self.kind = kind;
        self.mask_a = mask_a;
        self.mask_b = mask_b;
        self
    }

    /// A vertex in the colour and cutaway set now; its index.
    pub fn point(&mut self, p: V3, n: V3, u: f64, v: f64) -> usize {
        let a = self.a;
        self.vertex(p, n, u, v, a, None)
    }

    /// A triangle of vertices already added, as given (`poly` winds its own by their normal).
    pub fn face(&mut self, a: usize, b: usize, c: usize) -> &mut Self {
        self.i.extend([a as u32, b as u32, c as u32]);
        self
    }

    fn vertex(&mut self, p: V3, n: V3, u: f64, v: f64, alpha: f64, tint: Option<V3>) -> usize {
        let at = self.p.len() / 3;
        self.p.extend(p);
        self.n.extend(n);
        self.t.extend([u, v]);
        let [tr, tg, tb] = tint.unwrap_or([1.0, 1.0, 1.0]);
        let (r, g, b) = if tint.is_some() {
            (self.r * tr, self.g * tg, self.b * tb)
        } else {
            (self.r, self.g, self.b)
        };
        self.c.extend([byte(r), byte(g), byte(b), byte(alpha)]);
        if alpha < 1.0 {
            self.see_through = true;
        }
        let sunk = match self.sink_top {
            Some(top) if p[1] < top - 1e-6 => to_u8(js::round(self.sink_by * 1000.0)),
            _ => 0,
        };
        self.k.extend([
            to_u8(self.mask_a as f64),
            to_u8(self.kind as f64),
            to_u8(self.mask_b as f64),
            sunk,
        ]);
        at
    }

    /// Convex polygon (3 or 4 points, any order around the perimeter) facing `n`, with explicit
    /// UVs or planar UVs projected along the dominant normal axis. `alphas` sets per-vertex alpha;
    /// `tints` multiplies the colour per vertex (sRGB, as the colour is: a floor's tone over a room).
    pub fn poly(
        &mut self,
        points: &[V3],
        n: V3,
        uvs: Option<&[[f64; 2]]>,
        alphas: Option<&[f64]>,
        tints: Option<&[V3]>,
    ) -> &mut Self {
        if let Some(list) = &mut self.routed {
            list.push(Routed {
                points: points.to_vec(),
                n,
                uvs: uvs.map(<[_]>::to_vec),
                alphas: alphas.map(<[_]>::to_vec),
                tints: tints.map(<[_]>::to_vec),
                rgba: [self.r, self.g, self.b, self.a],
                kind: self.kind,
                mask_a: self.mask_a,
                mask_b: self.mask_b,
            });
            return self;
        }
        let mut ids = Vec::with_capacity(points.len());
        for (i, p) in points.iter().enumerate() {
            let [u, v] = uvs
                .and_then(|l| l.get(i))
                .copied()
                .unwrap_or_else(|| planar_uv(*p, n));
            let alpha = alphas.and_then(|l| l.get(i)).copied().unwrap_or(self.a);
            ids.push(self.vertex(*p, n, u, v, alpha, tints.and_then(|l| l.get(i)).copied()));
        }
        for i in 1..ids.len().saturating_sub(1) {
            self.tri(ids[0], ids[i], ids[i + 1], n);
        }
        self
    }

    /// A convex polygon as `poly` has it, but cut into the triangles `cut` (its points by index) instead of fanned from its first.
    pub fn poly_cut(&mut self, points: &[V3], n: V3, cut: &[[usize; 3]]) -> &mut Self {
        let mut ids = Vec::with_capacity(points.len());
        for p in points {
            let [u, v] = planar_uv(*p, n);
            let a = self.a;
            ids.push(self.vertex(*p, n, u, v, a, None));
        }
        for [a, b, c] in cut {
            self.tri(ids[*a], ids[*b], ids[*c], n);
        }
        self
    }

    /// Adds `other`'s geometry (with its cutaway data) in this geometry's colour.
    pub fn append(&mut self, other: &Geo) -> &mut Self {
        let paint = [byte(self.r), byte(self.g), byte(self.b), byte(self.a)];
        self.take(other, 0.0, Some(paint));
        if other.vertex_count() > 0 && self.a < 1.0 {
            self.see_through = true;
        }
        self
    }

    /// Adds `other`'s geometry as it is, its own colours and cutaway data (`append` paints it in this one's colour), `dy` m higher.
    pub fn merge(&mut self, other: &Geo, dy: f64) -> &mut Self {
        self.take(other, dy, None);
        if other.see_through {
            self.see_through = true;
        }
        self
    }

    /// `other`'s vertices (`dy` m higher) and triangles after this one's, with their own colours or painted `paint`
    /// (`append`, `merge`).
    fn take(&mut self, other: &Geo, dy: f64, paint: Option<[u8; 4]>) {
        let base = self.vertex_count() as u32;
        let n = other.vertex_count();
        let at = self.p.len();
        self.p.extend_from_slice(&other.p);
        if dy != 0.0 && !dy.is_nan() {
            let mut j = at + 1;
            while j < self.p.len() {
                self.p[j] += dy;
                j += 3;
            }
        }
        self.n.extend_from_slice(&other.n);
        self.t.extend_from_slice(&other.t);
        self.k.extend_from_slice(&other.k);
        match paint {
            Some(rgba) => {
                for _ in 0..n {
                    self.c.extend(rgba);
                }
            }
            None => self.c.extend_from_slice(&other.c),
        }
        self.i.extend(other.i.iter().map(|v| base + v));
    }

    /// Axis-aligned box; `skip` lists faces to omit ('px', 'nx', 'py', 'ny', 'pz', 'nz'). Chamfered by `ease`: the edges the
    /// gate counts, or with `every`, all of them (a small piece that would be sharp, rounded as it is made).
    #[allow(clippy::too_many_arguments)]
    pub fn r#box(
        &mut self,
        x0: f64,
        y0: f64,
        z0: f64,
        x1: f64,
        y1: f64,
        z1: f64,
        skip: &str,
        every: bool,
    ) -> &mut Self {
        let ease = self.ease;
        let mut f = |pts: &[V3], n: V3, cut: Option<&[[usize; 3]]>| match cut {
            Some(c) => {
                self.poly_cut(pts, n, c);
            }
            None => {
                self.poly(pts, n, None, None, None);
            }
        };
        if eased_box(x0, y0, z0, x1, y1, z1, skip, ease, &mut f, !every) {
            return self;
        }
        if !skip.contains("py") {
            self.poly(
                &[[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                [0.0, 1.0, 0.0],
                None,
                None,
                None,
            );
        }
        if !skip.contains("ny") {
            self.poly(
                &[[x0, y0, z0], [x0, y0, z1], [x1, y0, z1], [x1, y0, z0]],
                [0.0, -1.0, 0.0],
                None,
                None,
                None,
            );
        }
        if !skip.contains("nz") {
            self.poly(
                &[[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                [0.0, 0.0, -1.0],
                None,
                None,
                None,
            );
        }
        if !skip.contains("pz") {
            self.poly(
                &[[x0, y0, z1], [x0, y1, z1], [x1, y1, z1], [x1, y0, z1]],
                [0.0, 0.0, 1.0],
                None,
                None,
                None,
            );
        }
        if !skip.contains("nx") {
            self.poly(
                &[[x0, y0, z0], [x0, y1, z0], [x0, y1, z1], [x0, y0, z1]],
                [-1.0, 0.0, 0.0],
                None,
                None,
                None,
            );
        }
        if !skip.contains("px") {
            self.poly(
                &[[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                [1.0, 0.0, 0.0],
                None,
                None,
                None,
            );
        }
        self
    }

    /// Front faces follow the convention used by `models.ts`: (a - b) x (c - b) points along
    /// the normal.
    fn tri(&mut self, a: usize, b: usize, c: usize, n: V3) {
        let p = &self.p;
        let ax = p[a * 3] - p[b * 3];
        let ay = p[a * 3 + 1] - p[b * 3 + 1];
        let az = p[a * 3 + 2] - p[b * 3 + 2];
        let cx = p[c * 3] - p[b * 3];
        let cy = p[c * 3 + 1] - p[b * 3 + 1];
        let cz = p[c * 3 + 2] - p[b * 3 + 2];
        let fx = ay * cz - az * cy;
        let fy = az * cx - ax * cz;
        let fz = ax * cy - ay * cx;
        if fx * n[0] + fy * n[1] + fz * n[2] >= 0.0 {
            self.face(a, b, c);
        } else {
            self.face(a, c, b);
        }
    }

    /// Every vertex (and normal) turned so +x runs along (`ux`, `uz`) and +z along (-`uz`, `ux`) (a turn about +y: the
    /// winding stays), then moved by (`dx`, `dy`, `dz`): geometry built in a frame of its own put in place.
    pub fn place(&mut self, ux: f64, uz: f64, dx: f64, dy: f64, dz: f64) -> &mut Self {
        let mut i = 0;
        while i < self.p.len() {
            let (x, z) = (self.p[i], self.p[i + 2]);
            self.p[i] = x * ux - z * uz + dx;
            self.p[i + 1] += dy;
            self.p[i + 2] = x * uz + z * ux + dz;
            let (nx, nz) = (self.n[i], self.n[i + 2]);
            self.n[i] = nx * ux - nz * uz;
            self.n[i + 2] = nx * uz + nz * ux;
            i += 3;
        }
        self
    }

    /// Every vertex lifted onto the ground: `ground(x, z)` m added to its height (a decal laid flat at 0, draped over a land that slopes).
    pub fn drape(&mut self, ground: &dyn Fn(f64, f64) -> f64) -> &mut Self {
        let mut i = 0;
        while i < self.p.len() {
            self.p[i + 1] += ground(self.p[i], self.p[i + 2]);
            i += 3;
        }
        self
    }

    /// The geometry's arrays, with its colours and its cutaway attribute if asked for.
    pub fn mesh_data(&self, options: MeshOptions) -> MeshData {
        MeshData {
            positions: self.p.iter().map(|v| *v as f32).collect(),
            normals: self.n.iter().map(|v| *v as f32).collect(),
            uvs: self.t.iter().map(|v| *v as f32).collect(),
            indices: if self.vertex_count() > 65535 {
                Indices::U32(self.i.clone())
            } else {
                Indices::U16(self.i.iter().map(|v| *v as u16).collect())
            },
            colors: options.colors.then(|| self.c.clone()),
            cut: options.cut.then(|| self.k.clone()),
            vertex_alpha: options.colors && self.see_through,
        }
    }
}

/// The chamfer built boxes take where they show at the play camera (m): a pixel there, as a model's boxes have.
pub const EASE: f64 = 0.004;

/// A box's faces: name, axis, side.
const BOX_FACES: [(&str, usize, i32); 6] = [
    ("nx", 0, -1),
    ("px", 0, 1),
    ("ny", 1, -1),
    ("py", 1, 1),
    ("nz", 2, -1),
    ("pz", 2, 1),
];

/// A face's corners in the order they are gone round (u, w), and the two sides of an axis.
const CORNERS: [[i32; 2]; 4] = [[-1, -1], [1, -1], [1, 1], [-1, 1]];
const SIDES: [i32; 2] = [-1, 1];

/// What the gate counts of a box's edges (`cargo check-glb`'s `edges`): none between faces narrower than this (m)...
const EASED_LEAST: f64 = 0.012;
/// ...none shorter than this (m)...
const EASED_EDGE: f64 = 0.05;
/// ...and none on a piece shorter than this (m).
const EASED_PIECE: f64 = 0.1;

type PolyFn<'a> = dyn FnMut(&[V3], V3, Option<&[[usize; 3]]>) + 'a;

/// Whether three points lie in a line (a triangle of no area).
fn flat(a: V3, b: V3, c: V3) -> bool {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let [cx, cy, cz] = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    cx * cx + cy * cy + cz * cz < 1e-24
}

/// A convex polygon: as a fan from the first point it can be fanned from without a triangle of no area (points in
/// a line along a side), else cut ear by ear, never across such a line.
fn emit(poly: &mut PolyFn, pts: &[V3], n: V3) {
    let len = pts.len();
    for r in 0..len {
        let turned: Vec<V3> = pts[r..].iter().chain(pts[..r].iter()).copied().collect();
        if (0..len.saturating_sub(2)).all(|i| !flat(turned[0], turned[i + 1], turned[i + 2])) {
            return poly(&turned, n, None);
        }
    }
    // (By index, so the polygon's points are written once each whichever way the box lies.)
    let mut rest: Vec<usize> = (0..len).collect();
    let mut cut: Vec<[usize; 3]> = Vec::new();
    // (An ear whose cut would run through another point, along a side, would leave a T-junction there.)
    let through = |rest: &[usize], a: usize, b: usize| {
        rest.iter().any(|&q| {
            if q == a || q == b {
                return false;
            }
            let (pa, pb, pq) = (pts[a], pts[b], pts[q]);
            flat(pa, pb, pq)
                && (pq[0] - pa[0]) * (pq[0] - pb[0])
                    + (pq[1] - pa[1]) * (pq[1] - pb[1])
                    + (pq[2] - pa[2]) * (pq[2] - pb[2])
                    < 0.0
        })
    };
    while rest.len() > 3 {
        let m = rest.len();
        let found = (0..m).find(|&j| {
            let (a, b) = (rest[(j + m - 1) % m], rest[(j + 1) % m]);
            !flat(pts[a], pts[rest[j]], pts[b]) && !through(&rest, a, b)
        });
        let Some(i) = found else { break };
        cut.push([rest[(i + m - 1) % m], rest[i], rest[(i + 1) % m]]);
        rest.remove(i);
    }
    if rest.len() == 3 && !flat(pts[rest[0]], pts[rest[1]], pts[rest[2]]) {
        cut.push([rest[0], rest[1], rest[2]]);
    }
    poly(pts, n, Some(&cut));
}

/// An axis-aligned box with its edges chamfered `ease` m (at most 0.45 of its thinnest side), as a model's boxes are
/// (`cube!`'s `AUTO_BEVEL`), but only the edges the gate would find showing hard (`EASED_*`): 5 cm long or more, between
/// two faces each 12 mm wide or more, on a piece 10 cm long or more, both faces drawn (an edge to a face in `skip`, on
/// the ground or against a wall, stays sharp and its faces run to it). False where no edge is chamfered (nothing
/// written: a plain box then). Each drawn face is drawn back from its chamfered edges; each chamfer is a flat strip at
/// 45° with a normal of its own; where two or three chamfers meet at a corner, a patch closes it (a triangle, or two),
/// and where one ends at a face, that face's corner is cut. Written through `poly`.
///
/// `counted` false: every edge between two drawn faces, whether the gate would count it or not (a wall's top,
/// `house.ts` `easedTop`).
#[allow(clippy::too_many_arguments)]
pub fn eased_box(
    x0: f64,
    y0: f64,
    z0: f64,
    x1: f64,
    y1: f64,
    z1: f64,
    skip: &str,
    ease: f64,
    poly: &mut PolyFn,
    counted: bool,
) -> bool {
    if ease <= 0.0 {
        return false;
    }
    let lo = [x0.min(x1), y0.min(y1), z0.min(z1)];
    let hi = [x0.max(x1), y0.max(y1), z0.max(z1)];
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    if counted && size[0] < EASED_PIECE && size[1] < EASED_PIECE && size[2] < EASED_PIECE {
        return false;
    }
    // (Which faces are drawn, by `BOX_FACES`' order.)
    let shown: Vec<bool> = BOX_FACES
        .iter()
        .map(|(name, _, _)| !skip.contains(name))
        .collect();
    let drawn = |axis: usize, side: i32| shown[axis * 2 + usize::from(side > 0)];
    // The edges along each axis are chamfered (where both their faces are drawn) if they would count.
    let along: Vec<bool> = (0..3)
        .map(|t| {
            !counted
                || (size[t] >= EASED_EDGE
                    && size[(t + 1) % 3] >= EASED_LEAST
                    && size[(t + 2) % 3] >= EASED_LEAST)
        })
        .collect();
    if !along[0] && !along[1] && !along[2] {
        return false;
    }
    let c = ease.min(size[0].min(size[1]).min(size[2]) * 0.45);
    let plane = |axis: usize, side: i32| if side > 0 { hi[axis] } else { lo[axis] };
    // Whether the edge between the faces (a, sa) and (b, sb) is chamfered.
    let cut =
        |a: usize, sa: i32, b: usize, sb: i32| along[3 - a - b] && drawn(a, sa) && drawn(b, sb);
    // A point by its value on each of three axes, given in any order.
    let point = |a: usize, va: f64, b: usize, vb: f64, t: usize, vt: f64| -> V3 {
        let mut v = [0.0; 3];
        v[a] = va;
        v[b] = vb;
        v[t] = vt;
        v
    };
    for f in 0..6usize {
        if !shown[f] {
            continue;
        }
        let (axis, side) = (f >> 1, if f & 1 == 1 { 1 } else { -1 });
        let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
        let n = point(axis, side as f64, u, 0.0, w, 0.0);
        let at = plane(axis, side);
        let mut pts: Vec<V3> = Vec::new();
        // (Points on its sides besides its corners: then it may not be fanned from its first.)
        let mut between = false;
        // Round its corners in order; a corner is come to along its side across u (w at -1, then u at +1, ...).
        for [su, sw] in CORNERS {
            let by_u = cut(axis, side, u, su);
            let by_w = cut(axis, side, w, sw);
            let pu = plane(u, su) - if by_u { su as f64 * c } else { 0.0 };
            let pw = plane(w, sw) - if by_w { sw as f64 * c } else { 0.0 };
            let across = cut(u, su, w, sw);
            if !by_u && !by_w && across {
                // (The chamfer along this face's normal ends here: the corner cut, in the order it is come to.)
                if su == sw {
                    pts.push(point(axis, at, u, pu, w, pw - sw as f64 * c));
                    pts.push(point(axis, at, u, pu - su as f64 * c, w, pw));
                } else {
                    pts.push(point(axis, at, u, pu - su as f64 * c, w, pw));
                    pts.push(point(axis, at, u, pu, w, pw - sw as f64 * c));
                }
                continue;
            }
            // Where a chamfer along one of its edges stops short of the corner (the one along its normal there meets it
            // in a patch), that edge has a point there too: no T-junction.
            let on_u = (by_u && !by_w && across)
                .then(|| point(axis, at, u, pu, w, plane(w, sw) - sw as f64 * c));
            let on_w = (by_w && !by_u && across)
                .then(|| point(axis, at, u, plane(u, su) - su as f64 * c, w, pw));
            let (first, last) = if su == sw { (on_u, on_w) } else { (on_w, on_u) };
            if let Some(p) = first {
                pts.push(p);
            }
            pts.push(point(axis, at, u, pu, w, pw));
            if let Some(p) = last {
                pts.push(p);
            }
            between = between || on_u.is_some() || on_w.is_some();
        }
        // (With only its corners, cut or not, it is convex with no three points in a line: a fan from its first.)
        if between {
            emit(poly, &pts, n);
        } else {
            poly(&pts, n, None);
        }
    }
    let k = std::f64::consts::FRAC_1_SQRT_2;
    for a in 0..3usize {
        for b in (a + 1)..3 {
            let t = 3 - a - b;
            for sa in SIDES {
                for sb in SIDES {
                    if !cut(a, sa, b, sb) {
                        continue;
                    }
                    // From end to end, short of an end where the chamfers there meet it.
                    let t0 = plane(t, -1)
                        + if cut(t, -1, a, sa) || cut(t, -1, b, sb) {
                            c
                        } else {
                            0.0
                        };
                    let t1 = plane(t, 1)
                        - if cut(t, 1, a, sa) || cut(t, 1, b, sb) {
                            c
                        } else {
                            0.0
                        };
                    let (on_a, off_a) = (plane(a, sa), plane(a, sa) - sa as f64 * c);
                    let (on_b, off_b) = (plane(b, sb), plane(b, sb) - sb as f64 * c);
                    let n = point(a, sa as f64 * k, b, sb as f64 * k, t, 0.0);
                    poly(
                        &[
                            point(a, on_a, b, off_b, t, t0),
                            point(a, on_a, b, off_b, t, t1),
                            point(a, off_a, b, on_b, t, t1),
                            point(a, off_a, b, on_b, t, t0),
                        ],
                        n,
                        None,
                    );
                }
            }
        }
    }
    // The corners where two or three chamfers meet: the points round them, in order about the corner's diagonal.
    let r = 1.0 / 3f64.sqrt();
    for sx in SIDES {
        for sy in SIDES {
            for sz in SIDES {
                if !drawn(0, sx) || !drawn(1, sy) || !drawn(2, sz) {
                    continue;
                }
                let s = [sx, sy, sz];
                let mut cuts: Vec<usize> = Vec::new();
                for t in 0..3usize {
                    if cut((t + 1) % 3, s[(t + 1) % 3], (t + 2) % 3, s[(t + 2) % 3]) {
                        cuts.push(t);
                    }
                }
                if cuts.len() < 2 {
                    continue;
                }
                let n: V3 = [sx as f64 * r, sy as f64 * r, sz as f64 * r];
                // On each face, its corner: drawn back from each of its chamfered edges there.
                let mut pts: Vec<V3> = (0..3usize)
                    .map(|axis| {
                        let mut v = [0.0; 3];
                        for j in 0..3usize {
                            v[j] = if j == axis {
                                plane(j, s[j])
                            } else {
                                plane(j, s[j])
                                    - if cut(axis, s[axis], j, s[j]) {
                                        s[j] as f64 * c
                                    } else {
                                        0.0
                                    }
                            };
                        }
                        v
                    })
                    .collect();
                // (Three chamfers: those three, a triangle.)
                if cuts.len() == 3 {
                    poly(&pts, n, None);
                    continue;
                }
                // And where two chamfers meet off the faces: the strips' ends there.
                for &t in &cuts {
                    let (a, b) = ((t + 1) % 3, (t + 2) % 3);
                    let end = plane(t, s[t]) - s[t] as f64 * c;
                    pts.push(point(
                        a,
                        plane(a, s[a]),
                        b,
                        plane(b, s[b]) - s[b] as f64 * c,
                        t,
                        end,
                    ));
                    pts.push(point(
                        a,
                        plane(a, s[a]) - s[a] as f64 * c,
                        b,
                        plane(b, s[b]),
                        t,
                        end,
                    ));
                }
                let unique: Vec<V3> = pts
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| {
                        pts.iter()
                            .position(|q| q[0] == p[0] && q[1] == p[1] && q[2] == p[2])
                            == Some(*i)
                    })
                    .map(|(_, p)| *p)
                    .collect();
                if unique.len() < 3 {
                    continue;
                }
                let sum = unique.iter().fold([0.0; 3], |acc, p| {
                    [acc[0] + p[0], acc[1] + p[1], acc[2] + p[2]]
                });
                let m = [
                    sum[0] / unique.len() as f64,
                    sum[1] / unique.len() as f64,
                    sum[2] / unique.len() as f64,
                ];
                // (Two directions square to the diagonal, to sort the points round it.)
                let e1 = [sy as f64, -(sx as f64), 0.0];
                let e2 = [
                    n[1] * e1[2] - n[2] * e1[1],
                    n[2] * e1[0] - n[0] * e1[2],
                    n[0] * e1[1] - n[1] * e1[0],
                ];
                let angle = |p: &V3| {
                    let d = [p[0] - m[0], p[1] - m[1], p[2] - m[2]];
                    pmath::atan2(
                        d[0] * e2[0] + d[1] * e2[1] + d[2] * e2[2],
                        d[0] * e1[0] + d[1] * e1[1] + d[2] * e1[2],
                    )
                };
                let mut sorted = unique;
                sorted.sort_by(|p, q| {
                    (angle(p) - angle(q))
                        .partial_cmp(&0.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                emit(poly, &sorted, n);
            }
        }
    }
    true
}

/// Planar UVs in metres along the dominant normal axis (v points up on walls).
pub fn planar_uv(p: V3, n: V3) -> [f64; 2] {
    let ax = n[0].abs();
    let ay = n[1].abs();
    let az = n[2].abs();
    if ay >= ax && ay >= az {
        return [p[0], p[2]];
    }
    if ax >= az {
        return [p[2], p[1]];
    }
    [p[0], p[1]]
}

pub fn normal_of(a: V3, b: V3, c: V3) -> V3 {
    let ux = b[0] - a[0];
    let uy = b[1] - a[1];
    let uz = b[2] - a[2];
    let vx = c[0] - a[0];
    let vy = c[1] - a[1];
    let vz = c[2] - a[2];
    let x = uy * vz - uz * vy;
    let y = uz * vx - ux * vz;
    let z = ux * vy - uy * vx;
    let h = pmath::hypot3(x, y, z);
    let len = if h == 0.0 || h.is_nan() { 1.0 } else { h };
    [x / len, y / len, z / len]
}

/// Normal of a polygon, flipped (if needed) to point towards `towards` (e.g. up or outwards).
pub fn facing(a: V3, b: V3, c: V3, towards: V3) -> V3 {
    let n = normal_of(a, b, c);
    if n[0] * towards[0] + n[1] * towards[1] + n[2] * towards[2] >= 0.0 {
        n
    } else {
        [-n[0], -n[1], -n[2]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    // ---- easedBox.test.ts ----

    const SIZES: [f64; 7] = [0.005, 0.02, 0.04, 0.07, 0.09, 0.3, 1.2];
    const SKIPS: [&str; 8] = [
        "", "ny", "nx px", "ny py", "ny pz", "nx px ny", "ny nz", "py",
    ];

    fn key(p: V3) -> [i64; 3] {
        [
            js::round(p[0] * 1e6) as i64,
            js::round(p[1] * 1e6) as i64,
            js::round(p[2] * 1e6) as i64,
        ]
    }

    #[test]
    fn eased_boxes_are_closed_solids_wound_outwards() {
        for sx in SIZES {
            for sy in SIZES {
                for sz in SIZES {
                    for skip in SKIPS {
                        let mut g = Geo::new();
                        g.easing(EASE).r#box(0.0, 0.0, 0.0, sx, sy, sz, skip, false);
                        let (p, nor, idx) = (g.pos(), g.nor(), g.idx());
                        assert!(!idx.is_empty(), "a {sx} x {sy} x {sz} box, skip {skip:?}");
                        let v = |i: u32| {
                            [
                                p[i as usize * 3],
                                p[i as usize * 3 + 1],
                                p[i as usize * 3 + 2],
                            ]
                        };
                        let centre = [sx / 2.0, sy / 2.0, sz / 2.0];
                        let size = [sx, sy, sz];
                        let mut directed: HashMap<([i64; 3], [i64; 3]), i32> = HashMap::new();
                        for t in idx.chunks(3) {
                            let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
                            let ni = t[0] as usize * 3;
                            let n = [nor[ni], nor[ni + 1], nor[ni + 2]];
                            let e1 = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
                            let e2 = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
                            let f = [
                                e1[1] * e2[2] - e1[2] * e2[1],
                                e1[2] * e2[0] - e1[0] * e2[2],
                                e1[0] * e2[1] - e1[1] * e2[0],
                            ];
                            let area = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
                            assert!(area > 1e-12);
                            assert!(f[0] * n[0] + f[1] * n[1] + f[2] * n[2] > 0.0);
                            let m = [
                                (a[0] + b[0] + c[0]) / 3.0 - centre[0],
                                (a[1] + b[1] + c[1]) / 3.0 - centre[1],
                                (a[2] + b[2] + c[2]) / 3.0 - centre[2],
                            ];
                            assert!(m[0] * n[0] + m[1] * n[1] + m[2] * n[2] > 0.0);
                            for q in [a, b, c] {
                                for i in 0..3 {
                                    assert!(q[i] >= -1e-9);
                                    assert!(q[i] <= size[i] + 1e-9);
                                }
                            }
                            for (q, r) in [(a, b), (b, c), (c, a)] {
                                *directed.entry((key(q), key(r))).or_insert(0) += 1;
                            }
                        }
                        // (A plain box's faces are whole quads: its edges are met the same way. Only a skipped face's rim is open.)
                        for (p, q) in directed.keys() {
                            if directed.contains_key(&(*q, *p)) {
                                continue;
                            }
                            let on_skipped = ["nx", "px", "ny", "py", "nz", "pz"]
                                .iter()
                                .enumerate()
                                .any(|(f, face)| {
                                    if !skip.contains(face) {
                                        return false;
                                    }
                                    let axis = f >> 1;
                                    let plane = if f & 1 == 1 { size[axis] } else { 0.0 };
                                    (p[axis] as f64 / 1e6 - plane).abs() < 1e-6
                                        && (q[axis] as f64 / 1e6 - plane).abs() < 1e-6
                                });
                            assert!(
                                on_skipped,
                                "open edge {p:?} {q:?} of a {sx} x {sy} x {sz} box, skip {skip:?}"
                            );
                        }
                        for n in directed.values() {
                            assert_eq!(*n, 1);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_edges_the_gate_counts_are_chamfered() {
        let count = |g: &Geo| g.idx().len() / 3;
        let eased = |x: f64, y: f64, z: f64| {
            let mut g = Geo::new();
            g.easing(EASE).r#box(0.0, 0.0, 0.0, x, y, z, "", false);
            g
        };
        // A small piece (under 10 cm), and a thin board's: sharp, a plain box's twelve triangles.
        assert_eq!(count(&eased(0.04, 0.04, 0.04)), 12);
        assert_eq!(count(&eased(1.0, 0.3, 0.008)), 12);
        // A bar 2 cm square: its four long edges, its ends cut at the corners (8 sides + 8 chamfers + 2 x 6 ends).
        assert_eq!(count(&eased(0.02, 1.0, 0.02)), 28);
        // A big box: every edge, a triangle at each corner (12 + 24 + 8).
        assert_eq!(count(&eased(0.3, 0.3, 0.3)), 44);
        // Sharp with no easing.
        let mut plain = Geo::new();
        plain.r#box(0.0, 0.0, 0.0, 0.3, 0.3, 0.3, "", false);
        assert_eq!(count(&plain), 12);
    }

    // ---- geoMerge.test.ts ----

    /// The builder as it was before it built in typed arrays (the reference).
    struct Before {
        pos: Vec<f64>,
        nor: Vec<f64>,
        uv: Vec<f64>,
        col: Vec<f64>,
        cut: Vec<f64>,
        idx: Vec<u32>,
        r: f64,
        g: f64,
        b: f64,
        a: f64,
        mask_a: u32,
        mask_b: u32,
        kind: u32,
    }

    impl Before {
        fn vertex(&mut self, p: V3, n: V3, u: f64, v: f64, alpha: f64, tint: Option<V3>) -> usize {
            self.pos.extend(p);
            self.nor.extend(n);
            self.uv.extend([u, v]);
            match tint {
                Some(t) => self
                    .col
                    .extend([self.r * t[0], self.g * t[1], self.b * t[2], alpha]),
                None => self.col.extend([self.r, self.g, self.b, alpha]),
            }
            self.cut.extend([
                self.mask_a as f64,
                self.kind as f64,
                self.mask_b as f64,
                0.0,
            ]);
            self.pos.len() / 3 - 1
        }

        fn tri(&mut self, a: usize, b: usize, c: usize, n: V3) {
            let p = &self.pos;
            let (ax, ay, az) = (
                p[a * 3] - p[b * 3],
                p[a * 3 + 1] - p[b * 3 + 1],
                p[a * 3 + 2] - p[b * 3 + 2],
            );
            let (cx, cy, cz) = (
                p[c * 3] - p[b * 3],
                p[c * 3 + 1] - p[b * 3 + 1],
                p[c * 3 + 2] - p[b * 3 + 2],
            );
            let (fx, fy, fz) = (ay * cz - az * cy, az * cx - ax * cz, ax * cy - ay * cx);
            let (a, b, c) = (a as u32, b as u32, c as u32);
            if fx * n[0] + fy * n[1] + fz * n[2] >= 0.0 {
                self.idx.extend([a, b, c]);
            } else {
                self.idx.extend([a, c, b]);
            }
        }

        fn copy_in(&mut self, other: &Before, dy: f64, paint: bool) {
            let base = (self.pos.len() / 3) as u32;
            for (i, v) in other.pos.iter().enumerate() {
                self.pos
                    .push(if dy != 0.0 && i % 3 == 1 { v + dy } else { *v });
            }
            self.nor.extend(&other.nor);
            self.uv.extend(&other.uv);
            self.cut.extend(&other.cut);
            if paint {
                for _ in 0..other.pos.len() / 3 {
                    self.col.extend([self.r, self.g, self.b, self.a]);
                }
            } else {
                self.col.extend(&other.col);
            }
            self.idx.extend(other.idx.iter().map(|v| base + v));
        }
    }

    /// What `build` drives: a `Geo` and the reference `Before`.
    trait Build: Sized {
        fn new() -> Self;
        fn color(&mut self, hex: &str, alpha: f64);
        fn cutting(&mut self, kind: u32, a: u32, b: u32);
        fn poly(&mut self, points: &[V3], n: V3, uvs: &[[f64; 2]], alphas: &[f64], tints: &[V3]);
        fn cube(&mut self, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64, skip: &str);
        fn append(&mut self, other: &Self);
        fn merge(&mut self, other: &Self, dy: f64);
        fn drape(&mut self, ground: &dyn Fn(f64, f64) -> f64);
        fn mesh_data(&self, options: MeshOptions) -> MeshData;
    }

    impl Build for Geo {
        fn new() -> Self {
            Geo::new()
        }
        fn color(&mut self, hex: &str, alpha: f64) {
            Geo::color(self, hex, alpha);
        }
        fn cutting(&mut self, kind: u32, a: u32, b: u32) {
            Geo::cutting(self, kind, a, b);
        }
        fn poly(&mut self, points: &[V3], n: V3, uvs: &[[f64; 2]], alphas: &[f64], tints: &[V3]) {
            Geo::poly(self, points, n, Some(uvs), Some(alphas), Some(tints));
        }
        fn cube(&mut self, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64, skip: &str) {
            self.r#box(x0, y0, z0, x1, y1, z1, skip, false);
        }
        fn append(&mut self, other: &Self) {
            Geo::append(self, other);
        }
        fn merge(&mut self, other: &Self, dy: f64) {
            Geo::merge(self, other, dy);
        }
        fn drape(&mut self, ground: &dyn Fn(f64, f64) -> f64) {
            Geo::drape(self, ground);
        }
        fn mesh_data(&self, options: MeshOptions) -> MeshData {
            Geo::mesh_data(self, options)
        }
    }

    impl Build for Before {
        fn new() -> Self {
            Before {
                pos: vec![],
                nor: vec![],
                uv: vec![],
                col: vec![],
                cut: vec![],
                idx: vec![],
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
                mask_a: LOOK::All,
                mask_b: LOOK::All,
                kind: Cut::Keep,
            }
        }
        fn color(&mut self, hex: &str, alpha: f64) {
            let v = js::to_int32(js::parse_int(&hex[1..], 16));
            self.r = ((v >> 16) & 255) as f64 / 255.0;
            self.g = ((v >> 8) & 255) as f64 / 255.0;
            self.b = (v & 255) as f64 / 255.0;
            self.a = alpha;
        }
        fn cutting(&mut self, kind: u32, a: u32, b: u32) {
            self.kind = kind;
            self.mask_a = a;
            self.mask_b = b;
        }
        fn poly(&mut self, points: &[V3], n: V3, uvs: &[[f64; 2]], alphas: &[f64], tints: &[V3]) {
            let mut ids = Vec::new();
            for (i, p) in points.iter().enumerate() {
                let [u, v] = uvs.get(i).copied().unwrap_or_else(|| planar_uv(*p, n));
                let alpha = alphas.get(i).copied().unwrap_or(self.a);
                ids.push(self.vertex(*p, n, u, v, alpha, tints.get(i).copied()));
            }
            for i in 1..ids.len() - 1 {
                self.tri(ids[0], ids[i], ids[i + 1], n);
            }
        }
        fn cube(&mut self, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64, skip: &str) {
            let mut face = |pts: [V3; 4], n: V3| self.poly(&pts, n, &[], &[], &[]);
            if !skip.contains("py") {
                face(
                    [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                    [0.0, 1.0, 0.0],
                );
            }
            if !skip.contains("ny") {
                face(
                    [[x0, y0, z0], [x0, y0, z1], [x1, y0, z1], [x1, y0, z0]],
                    [0.0, -1.0, 0.0],
                );
            }
            if !skip.contains("nz") {
                face(
                    [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                    [0.0, 0.0, -1.0],
                );
            }
            if !skip.contains("pz") {
                face(
                    [[x0, y0, z1], [x0, y1, z1], [x1, y1, z1], [x1, y0, z1]],
                    [0.0, 0.0, 1.0],
                );
            }
            if !skip.contains("nx") {
                face(
                    [[x0, y0, z0], [x0, y1, z0], [x0, y1, z1], [x0, y0, z1]],
                    [-1.0, 0.0, 0.0],
                );
            }
            if !skip.contains("px") {
                face(
                    [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                    [1.0, 0.0, 0.0],
                );
            }
        }
        fn append(&mut self, other: &Self) {
            self.copy_in(other, 0.0, true);
        }
        fn merge(&mut self, other: &Self, dy: f64) {
            self.copy_in(other, dy, false);
        }
        fn drape(&mut self, ground: &dyn Fn(f64, f64) -> f64) {
            let mut i = 0;
            while i < self.pos.len() {
                self.pos[i + 1] += ground(self.pos[i], self.pos[i + 2]);
                i += 3;
            }
        }
        fn mesh_data(&self, options: MeshOptions) -> MeshData {
            let mut colors = None;
            let mut vertex_alpha = false;
            if options.colors {
                let mut out = Vec::new();
                for (i, v) in self.col.iter().enumerate() {
                    out.push(byte(*v));
                    if i & 3 == 3 && *v < 1.0 {
                        vertex_alpha = true;
                    }
                }
                colors = Some(out);
            }
            MeshData {
                positions: self.pos.iter().map(|v| *v as f32).collect(),
                normals: self.nor.iter().map(|v| *v as f32).collect(),
                uvs: self.uv.iter().map(|v| *v as f32).collect(),
                indices: if self.pos.len() / 3 > 65535 {
                    Indices::U32(self.idx.clone())
                } else {
                    Indices::U16(self.idx.iter().map(|v| *v as u16).collect())
                },
                colors,
                cut: options
                    .cut
                    .then(|| self.cut.iter().map(|v| to_u8(*v)).collect()),
                vertex_alpha,
            }
        }
    }

    /// The same steps on either builder: boxes and polygons in several colours, see-through, tinted, cut, with explicit UVs.
    fn build<G: Build>(g: &mut G, seed: f64) {
        for k in 0..6u32 {
            let x = seed + k as f64 * 1.5;
            g.color(
                &format!("#{:06x}", 0x102030 * (k + 1)),
                if k == 3 { 0.4 } else { 1.0 },
            );
            g.cube(
                x,
                0.0,
                0.0,
                x + 1.0,
                1.0 + k as f64 * 0.25,
                1.0,
                if k % 2 == 1 { "py" } else { "" },
            );
        }
        g.cutting(Cut::Clamp, LOOK::PosX | LOOK::NegZ, LOOK::NegX);
        g.color("#7a5c3e", 1.0);
        let quad = [
            [seed, 0.0, 2.0],
            [seed + 1.3, 0.1, 2.0],
            [seed + 1.2, 0.9, 2.2],
            [seed, 1.0, 2.1],
        ];
        g.poly(
            &quad,
            [0.0, 0.0, 1.0],
            &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            &[1.0, 0.5, 0.999, 1.0],
            &[
                [0.9, 0.8, 1.0],
                [1.0, 1.0, 1.0],
                [1.3, -0.2, 0.5],
                [0.5, 0.5, 0.5],
            ],
        );
        g.cutting(Cut::Hide, LOOK::All, LOOK::All);
        g.poly(
            &[
                [seed, 2.0, 0.0],
                [seed + 2.0, 2.0, 0.0],
                [seed + 1.0, 3.0, 0.5],
            ],
            [0.0, 0.5, 1.0],
            &[],
            &[],
            &[],
        );
        g.cutting(Cut::Keep, LOOK::All, LOOK::All);
    }

    fn built<G: Build>(seed: f64) -> G {
        let mut g = G::new();
        build(&mut g, seed);
        g
    }

    /// `body` on a `Geo` and on a `Before` (the same steps), and what each hands over compared.
    macro_rules! both {
        ([$($seed:expr),*], |$g:ident, $o:ident| $body:expr) => {{
            fn run<G: Build>($g: &mut G, $o: &[G]) {
                $body;
            }
            fn on<G: Build>(seeds: &[f64]) -> G {
                let others: Vec<G> = seeds.iter().map(|s| built::<G>(*s)).collect();
                let mut g = G::new();
                run(&mut g, &others);
                g
            }
            let seeds = [$($seed as f64),*];
            let now = on::<Geo>(&seeds);
            let was = on::<Before>(&seeds);
            for options in [MeshOptions::default(), MeshOptions { colors: true, cut: false }, MeshOptions { colors: true, cut: true }] {
                assert_eq!(Build::mesh_data(&now, options), Build::mesh_data(&was, options));
            }
            (now, was)
        }};
    }

    #[test]
    fn polygons_and_boxes() {
        let (now, was) = both!([], |g, _o| build(g, 0.0));
        assert_eq!(now.pos(), was.pos.as_slice());
        assert_eq!(now.idx(), was.idx.as_slice());
        assert_eq!(now.vertex_count(), was.pos.len() / 3);
        assert!(!now.empty());
        assert!(Geo::new().empty());
    }

    #[test]
    fn append_paints_the_other_geometry_in_this_ones_colour() {
        both!([20, 40], |g, o| {
            build(g, 5.0);
            g.color("#abcdef", 0.5);
            g.append(&o[0]);
            g.color("#123456", 1.0);
            g.append(&o[1]);
        });
    }

    #[test]
    fn merge_keeps_the_other_geometrys_colours_and_lifts_it_by_dy() {
        both!([30, 60], |g, o| {
            build(g, 0.0);
            g.merge(&o[0], 0.0);
            g.merge(&o[1], 0.0);
        });
        both!([30, 60], |g, o| {
            build(g, 0.0);
            g.merge(&o[0], 2.5);
            g.merge(&o[1], 0.0);
        });
        // (Into an empty one too: made its size at once.)
        both!([7], |g, o| g.merge(&o[0], 0.0));
    }

    #[test]
    fn drape_lifts_every_vertex_onto_the_ground() {
        both!([3], |g, o| {
            g.merge(&o[0], 0.0);
            g.drape(&|x, z| libm::sin(x) * 0.3 + z * 0.01);
        });
    }

    #[test]
    fn see_through_only_where_a_vertex_is() {
        let colors = MeshOptions {
            colors: true,
            cut: false,
        };
        let mut opaque = Geo::new();
        opaque
            .color("#808080", 1.0)
            .r#box(0.0, 0.0, 0.0, 1.0, 1.0, 1.0, "", false);
        assert!(!opaque.mesh_data(colors).vertex_alpha);
        assert!(!opaque.mesh_data(MeshOptions::default()).vertex_alpha);
        let mut plain = Geo::new();
        plain.r#box(0.0, 0.0, 0.0, 1.0, 1.0, 1.0, "", false);
        let mut a = Geo::new();
        a.merge(&opaque, 0.0).append(&plain);
        assert!(!a.mesh_data(colors).vertex_alpha);
        let mut b = Geo::new();
        b.color("#808080", 0.5).append(&opaque);
        assert!(b.mesh_data(colors).vertex_alpha);
        let mut glass = Geo::new();
        glass
            .color("#808080", 0.2)
            .r#box(0.0, 0.0, 0.0, 1.0, 1.0, 1.0, "", false);
        let mut c = Geo::new();
        c.merge(&glass, 0.0);
        assert!(c.mesh_data(colors).vertex_alpha);
    }

    #[test]
    fn a_big_geometry_has_32_bit_triangles_as_before() {
        let (now, _) = both!([], |g, _o| {
            for i in 0..2800 {
                g.cube(i as f64, 0.0, 0.0, i as f64 + 1.0, 1.0, 1.0, "");
            }
        });
        assert!(matches!(
            now.mesh_data(MeshOptions::default()).indices,
            Indices::U32(_)
        ));
    }

    #[test]
    fn vertices_added_one_by_one_and_triangles_as_given() {
        let mut g = Geo::new();
        g.color("#FFFFFF", 0.45);
        let a = g.point([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0, 0.0);
        let b = g.point([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0, 0.0);
        let c = g.point([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.0, 0.0);
        g.face(a, c, b);
        let d = g.mesh_data(MeshOptions {
            colors: true,
            cut: true,
        });
        assert_eq!(d.indices, Indices::U16(vec![0, 2, 1]));
        assert_eq!(
            d.colors.unwrap(),
            vec![255, 255, 255, 115, 255, 255, 255, 115, 255, 255, 255, 115]
        );
        assert_eq!(
            d.cut.unwrap(),
            vec![15, 0, 15, 0, 15, 0, 15, 0, 15, 0, 15, 0]
        );
        assert!(d.vertex_alpha);
    }
}
