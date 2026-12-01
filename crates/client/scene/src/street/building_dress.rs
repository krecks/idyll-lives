//! A lot's building closed (`WorldMeta.lotLooks`: a named place's, a flats building's) dressed as the game draws it near
//! (`render/shared/buildingDress.ts`): the box the town view draws it as (`lot_look_building`), dressed by its use: a
//! farmhouse's siding, windows and porch door; shops' shopfronts and awnings (flats over them with their own street door);
//! flats', offices', schools' and halls' render and bands; a church's tower and spire; a workshop's boards and wide door.
//! Built in the building's own frame (x along it, z across) and put in place; its window glass apart, in `PANE_SETS` sets.

use super::town_buildings::{
    EAVE, Finish, MANSARD_BREAK, MANSARD_IN, PARAPET, RoofKind, STOREY, TownBuilding, church_tower,
    h, hex_of, wall_finish,
};
use crate::geometry::{EASE, Geo, V3, facing};
use crate::house::materials as m;
use crate::house::{HousePart, HouseSurface, add_roof};
use client_base::js;
use client_base::protocol_town::BuildingUse;

/// A building's window glass is in this many sets, each lit at night once the share lit passes its turn (`pane_set_lit`).
pub const PANE_SETS: usize = 4;

/// Whether pane set `k` of a building is lit while `share` of its windows are (`lit_at`).
pub fn pane_set_lit(k: usize, share: f64) -> bool {
    share > (k as f64 + 0.5) / PANE_SETS as f64
}

/// A building as dressed: its parts, and its window glass by set (`PANE_SETS`, and as many more for its flats over a place).
pub struct BuildingDress {
    pub parts: Vec<HousePart>,
    pub panes: Vec<Geo>,
}

const TRIM: &str = "#F7F5F0";
const PLINTH: f64 = 0.32;
const ACCENT: [&str; 6] = [
    "#3E5A4A", "#2F4058", "#7A3B34", "#4A4A4A", "#5B6E86", "#6E5A3E",
];
const CURTAINS: [&str; 5] = ["#E8DCC8", "#C9B79C", "#D8C3C3", "#B9C4CC", "#E2D6B8"];
const FASCIA: [&str; 6] = [
    "#2F4058", "#3E5A4A", "#7A3B34", "#1F2A33", "#6B4A3A", "#8C6A2E",
];
const STRIPES: [&str; 4] = ["#B23A3A", "#2F6B5A", "#2F4E7A", "#C27B2A"];
const OVERHANG: f64 = 0.35;
const AWNING_CLEAR: f64 = 0.55;
const AWNING_SHORTEST: f64 = 0.8;
const FLATS_WINDOWS: [f64; 4] = [2.4, 1.2, 0.9, 2.3];

fn is_shop(u: BuildingUse) -> bool {
    matches!(
        u,
        BuildingUse::Shop | BuildingUse::Cafe | BuildingUse::Restaurant
    )
}

fn pick<T: Copy>(list: &[T], t: f64) -> T {
    list[f64::min((list.len() - 1) as f64, (t * list.len() as f64).floor()) as usize]
}

/// `c` (hex) times `k`, clamped.
fn shade(c: &str, k: f64) -> String {
    let v = js::to_int32(js::parse_int(c.get(1..).unwrap_or(""), 16));
    hex_of(&[
        ((v >> 16) & 255) as f64 / 255.0 * k,
        ((v >> 8) & 255) as f64 / 255.0 * k,
        (v & 255) as f64 / 255.0 * k,
    ])
}

/// The sides of a building's box in its own frame: 0 the +z side, 1 the −z one, 2 the +x one, 3 the −x one.
pub type Side = usize;
const SIDES: [Side; 4] = [0, 1, 2, 3];

/// The box's half sides: what the sides are measured on.
#[derive(Clone, Copy)]
struct Frame {
    w: f64,
    d: f64,
}

impl Frame {
    fn half(self, s: Side) -> f64 {
        if s < 2 { self.w } else { self.d }
    }
    fn normal(self, s: Side) -> (f64, f64) {
        match s {
            0 => (0.0, 1.0),
            1 => (0.0, -1.0),
            2 => (1.0, 0.0),
            _ => (-1.0, 0.0),
        }
    }
    /// A box on side `s`: `a0`..`a1` along it, `y0`..`y1` up, `o0`..`o1` out from its outer face (four faces).
    #[allow(clippy::too_many_arguments)]
    fn r#box(
        self,
        g: &mut Geo,
        s: Side,
        a0: f64,
        a1: f64,
        y0: f64,
        y1: f64,
        o0: f64,
        o1: f64,
        more: &str,
    ) {
        let Frame { w, d } = self;
        let skip = format!("ny {} {more}", ["nz", "pz", "nx", "px"][s]);
        match s {
            0 => g.r#box(a0, y0, d + o0, a1, y1, d + o1, &skip, false),
            1 => g.r#box(a0, y0, -d - o1, a1, y1, -d - o0, &skip, false),
            2 => g.r#box(w + o0, y0, a0, w + o1, y1, a1, &skip, false),
            _ => g.r#box(-w - o1, y0, a0, -w - o0, y1, a1, &skip, false),
        };
    }
    /// A quad on side `s`, `out` from its face, facing out.
    fn point(self, s: Side, a: f64, y: f64, out: f64) -> V3 {
        let (nx, nz) = self.normal(s);
        if s < 2 {
            [a, y, nz * (self.d + out)]
        } else {
            [nx * (self.w + out), y, a]
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn quad(self, g: &mut Geo, s: Side, a0: f64, a1: f64, y0: f64, y1: f64, out: f64) {
        let (nx, nz) = self.normal(s);
        let p = |a, y| self.point(s, a, y, out);
        g.poly(
            &[p(a0, y0), p(a1, y0), p(a1, y1), p(a0, y1)],
            [nx, 0.0, nz],
            None,
            None,
            None,
        );
    }
    /// Centres along side `s` of as many bays `apart` m apart as fit, `margin` m clear of its ends.
    fn bays(self, s: Side, apart: f64, margin: f64) -> Vec<f64> {
        let l = self.half(s) * 2.0 - 2.0 * margin;
        let n = (l / apart).floor() + 1.0;
        if l < 0.0 || n < 1.0 {
            return Vec::new();
        }
        let first = -((n - 1.0) * apart) / 2.0;
        (0..n as usize).map(|i| first + i as f64 * apart).collect()
    }
}

struct Dresser {
    f: Frame,
    seed: f64,
    /// Siding, brick, render, stone: the walls by finish (`wall`).
    walls: [Geo; 4],
    plinth: Geo,
    roof: Geo,
    trim: Geo,
    panes: Vec<Geo>,
    pane_count: f64,
    upstairs: bool,
}

const SIDING: usize = 0;
const BRICK: usize = 1;
const RENDER: usize = 2;
const STONE: usize = 3;

impl Dresser {
    fn new(w: f64, d: f64, seed: f64, flats: bool) -> Dresser {
        let eased = || {
            let mut g = Geo::new();
            g.easing(EASE);
            g
        };
        let mut plinth = eased();
        plinth.color("#D8D2C8", 1.0);
        let mut trim = eased();
        trim.color(TRIM, 1.0);
        Dresser {
            f: Frame { w, d },
            seed,
            walls: [eased(), eased(), eased(), eased()],
            plinth,
            roof: Geo::new(),
            trim,
            panes: (0..if flats { 2 * PANE_SETS } else { PANE_SETS })
                .map(|_| Geo::new())
                .collect(),
            pane_count: 0.0,
            upstairs: false,
        }
    }

    /// A pane of glass on side `s`, in one of the building's pane sets.
    fn pane(&mut self, s: Side, a0: f64, a1: f64, y0: f64, y1: f64) {
        let k = (h(self.seed, self.pane_count, 31.0) * PANE_SETS as f64).floor() as usize;
        self.pane_count += 1.0;
        let i = k + if self.upstairs { PANE_SETS } else { 0 };
        self.f.quad(&mut self.panes[i], s, a0, a1, y0, y1, 0.006);
    }

    /// A house's window: framed, a sill, muntins, curtains, shutters if `shutters`.
    #[allow(clippy::too_many_arguments)]
    fn house_window(
        &mut self,
        s: Side,
        a: f64,
        sill: f64,
        head: f64,
        curtain: &str,
        shutters: Option<&str>,
        wide: f64,
    ) {
        let (g0, g1) = (a - wide / 2.0, a + wide / 2.0);
        let f = 0.07;
        self.pane(s, g0, g1, sill, head);
        let fr = self.f;
        let t = &mut self.trim;
        t.color(curtain, 1.0);
        fr.quad(t, s, g0, g0 + 0.17, sill + 0.04, head, 0.012);
        fr.quad(t, s, g1 - 0.17, g1, sill + 0.04, head, 0.012);
        fr.quad(t, s, g0, g1, head - 0.16, head, 0.014);
        t.color(TRIM, 1.0);
        fr.r#box(t, s, g0 - f, g0, sill, head, 0.0, 0.04, "py");
        fr.r#box(t, s, g1, g1 + f, sill, head, 0.0, 0.04, "py");
        fr.r#box(t, s, g0 - f, g1 + f, head, head + f, 0.0, 0.04, "");
        fr.r#box(
            t,
            s,
            g0 - f - 0.04,
            g1 + f + 0.04,
            sill - 0.06,
            sill,
            0.0,
            0.07,
            "",
        );
        let mid = (g0 + g1) / 2.0;
        fr.quad(t, s, mid - 0.016, mid + 0.016, sill, head - 0.16, 0.024);
        fr.quad(
            t,
            s,
            g0,
            g1,
            (sill + head) / 2.0 + 0.1,
            (sill + head) / 2.0 + 0.13,
            0.024,
        );
        if let Some(sh) = shutters {
            t.color(sh, 1.0);
            fr.quad(
                t,
                s,
                g0 - f - 0.36,
                g0 - f - 0.02,
                sill - 0.02,
                head + 0.04,
                0.035,
            );
            fr.quad(
                t,
                s,
                g1 + f + 0.02,
                g1 + f + 0.36,
                sill - 0.02,
                head + 0.04,
                0.035,
            );
            t.color(TRIM, 1.0);
        }
    }

    /// A town building's window: a plain frame, a mullion, a stone sill.
    fn plain_window(&mut self, s: Side, a: f64, sill: f64, head: f64, wide: f64) {
        let (g0, g1) = (a - wide / 2.0, a + wide / 2.0);
        let f = 0.06;
        self.pane(s, g0, g1, sill, head);
        let fr = self.f;
        let t = &mut self.trim;
        t.color(TRIM, 1.0);
        fr.r#box(t, s, g0 - f, g0, sill, head, 0.0, 0.035, "py");
        fr.r#box(t, s, g1, g1 + f, sill, head, 0.0, 0.035, "py");
        fr.r#box(t, s, g0 - f, g1 + f, head, head + f, 0.0, 0.035, "");
        fr.quad(t, s, a - 0.025, a + 0.025, sill, head, 0.025);
        fr.r#box(
            &mut self.plinth,
            s,
            g0 - f - 0.05,
            g1 + f + 0.05,
            sill - 0.08,
            sill,
            0.0,
            0.08,
            "",
        );
    }

    /// A panelled door (`colour`) `wide` m wide from `floor`, framed, a step under it and a little canopy over it.
    #[allow(clippy::too_many_arguments)]
    fn door(
        &mut self,
        s: Side,
        a: f64,
        floor: f64,
        base: f64,
        colour: &str,
        wide: f64,
        canopy: bool,
    ) {
        let fr = self.f;
        let t = &mut self.trim;
        let top = floor + 2.1;
        let (d0, d1) = (a - wide / 2.0, a + wide / 2.0);
        t.color(TRIM, 1.0);
        fr.r#box(t, s, d0 - 0.08, d0, floor, top + 0.1, 0.0, 0.06, "py");
        fr.r#box(t, s, d1, d1 + 0.08, floor, top + 0.1, 0.0, 0.06, "py");
        fr.r#box(t, s, d0 - 0.1, d1 + 0.1, top, top + 0.14, 0.0, 0.07, "");
        t.color(colour, 1.0);
        fr.r#box(t, s, d0, d1, floor, top, 0.0, 0.045, "");
        t.color(&shade(colour, 1.12), 1.0);
        let leaves = if wide > 1.3 { 2 } else { 1 };
        let lw = wide / leaves as f64;
        for i in 0..leaves {
            let l0 = d0 + i as f64 * lw;
            fr.quad(
                t,
                s,
                l0 + 0.1,
                l0 + lw / 2.0 - 0.04,
                floor + 1.15,
                floor + 1.95,
                0.055,
            );
            fr.quad(
                t,
                s,
                l0 + lw / 2.0 + 0.04,
                l0 + lw - 0.1,
                floor + 1.15,
                floor + 1.95,
                0.055,
            );
            fr.quad(
                t,
                s,
                l0 + 0.1,
                l0 + lw / 2.0 - 0.04,
                floor + 0.15,
                floor + 0.95,
                0.055,
            );
            fr.quad(
                t,
                s,
                l0 + lw / 2.0 + 0.04,
                l0 + lw - 0.1,
                floor + 0.15,
                floor + 0.95,
                0.055,
            );
        }
        t.color("#C8A64A", 1.0);
        fr.r#box(
            t,
            s,
            d1 - 0.16,
            d1 - 0.1,
            floor + 1.0,
            floor + 1.06,
            0.0,
            0.07,
            "",
        );
        t.color(TRIM, 1.0);
        fr.r#box(
            &mut self.plinth,
            s,
            d0 - 0.25,
            d1 + 0.25,
            base,
            floor + 0.02,
            0.0,
            0.45,
            "",
        );
        if !canopy {
            return;
        }
        let t = &mut self.trim;
        fr.r#box(
            t,
            s,
            d0 - 0.35,
            d1 + 0.35,
            top + 0.3,
            top + 0.42,
            0.0,
            0.75,
            "",
        );
        fr.r#box(
            t,
            s,
            d0 - 0.3,
            d0 - 0.22,
            top - 0.1,
            top + 0.3,
            0.0,
            0.6,
            "",
        );
        fr.r#box(
            t,
            s,
            d1 + 0.22,
            d1 + 0.3,
            top - 0.1,
            top + 0.3,
            0.0,
            0.6,
            "",
        );
    }

    fn parts(self) -> (Vec<HousePart>, Vec<Geo>) {
        let [siding, brick, render, stone] = self.walls;
        let list = [
            (siding, "silhouetteWalls", m::SIDING, true),
            (brick, "silhouetteBrick", m::BRICK, true),
            (render, "buildingRender", m::PLASTER, true),
            (stone, "buildingStone", m::STONE, true),
            (self.plinth, "silhouettePlinth", m::STONE, false),
            (self.roof, "silhouetteRoofs", m::ROOF, true),
            (self.trim, "silhouetteTrim", m::TRIM, true),
        ];
        let parts = list
            .into_iter()
            .filter(|(g, ..)| !g.empty())
            .map(|(geo, name, key, cast)| HousePart {
                geo,
                name: name.into(),
                surface: HouseSurface::Surface {
                    key: key.into(),
                    pattern: None,
                },
                cut: true,
                cast,
                roof: false,
                shadow_only: false,
                glass: false,
            })
            .collect();
        (parts, self.panes)
    }

    /// Everything put in place: x along (`ux`, `uz`), round (`cx`, `cz`).
    fn place(&mut self, ux: f64, uz: f64, cx: f64, cz: f64) {
        for g in self
            .walls
            .iter_mut()
            .chain([&mut self.plinth, &mut self.roof, &mut self.trim])
            .chain(self.panes.iter_mut())
        {
            g.place(ux, uz, cx, 0.0, cz);
        }
    }
}

/// Which side of `t`'s box faces `to` (a point out in front of it, on its street), in the box's own frame; none: +z.
pub fn front_side(t: &TownBuilding, to: Option<[f64; 2]>) -> Side {
    let Some(to) = to else { return 0 };
    let (dx, dz) = (to[0] - t.cx, to[1] - t.cz);
    let lx = dx * t.ux + dz * t.uz;
    let lz = -dx * t.uz + dz * t.ux;
    if lz.abs() / (t.d / 2.0) >= lx.abs() / (t.w / 2.0) {
        return if lz >= 0.0 { 0 } else { 1 };
    }
    if lx >= 0.0 { 2 } else { 3 }
}

struct Door {
    s: Side,
    a: f64,
    wide: f64,
    flats: bool,
}

/// Building `t` (a lot's closed, `lot_look_building`; its `use_`) dressed, in place. `to`: a point out in front of it, on
/// its street; `door`: where its lot's own front door is; `flats_door`: a place with flats over it, the flats' street door.
pub fn dress_building(
    t: &TownBuilding,
    use_: BuildingUse,
    to: Option<[f64; 2]>,
    door: Option<[f64; 2]>,
    flats_door: Option<[f64; 2]>,
) -> BuildingDress {
    let (w, dd) = (t.w / 2.0, t.d / 2.0);
    let seed = t.seed;
    let flats = t.flats && is_shop(use_);
    let mut d = Dresser::new(w, dd, seed, flats);
    let fr = d.f;
    let (floor, base, top) = (t.floor, t.base, t.top);
    let storeys = f64::max(1.0, js::round((top - floor) / STOREY));
    let front = front_side(t, to);
    let (wall, roof_paint) = t.paint.unwrap_or((t.wall, t.roof_color));
    let home = use_ == BuildingUse::Farm;
    let shop = is_shop(use_);
    let boarded = use_ == BuildingUse::Workshop;
    let (finish, colour) = wall_finish(use_, &wall);
    let wi = match finish {
        Finish::Stone => STONE,
        Finish::Brick => BRICK,
        Finish::Siding => SIDING,
        Finish::Plaster => RENDER,
    };
    let accent = pick(&ACCENT, h(seed, 7.0, 0.0));
    let curtain = pick(&CURTAINS, h(seed, 3.0, 0.0));
    let shutters = if home && h(seed, 6.0, 0.0) < 0.6 {
        Some(accent)
    } else {
        None
    };
    let roof_hex = hex_of(&roof_paint);
    let flat = t.roof == RoofKind::Flat;
    let wall_top = if flat { top + PARAPET } else { top };

    // ---- plinth and walls ----
    d.plinth.r#box(
        -w - 0.03,
        base,
        -dd - 0.03,
        w + 0.03,
        floor + PLINTH,
        dd + 0.03,
        "ny",
        false,
    );
    d.walls[wi]
        .color(&colour, 1.0)
        .r#box(-w, floor + PLINTH, -dd, w, wall_top, dd, "ny py", false);
    d.walls[wi].color(&colour, 1.0);

    // ---- trim ----
    d.trim.color(TRIM, 1.0);
    if wi == SIDING {
        let trim = &mut d.trim;
        for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let (x, z) = (sx * w, sz * dd);
            trim.r#box(
                f64::min(x, x - sx * 0.13),
                floor + PLINTH,
                f64::min(z, z + sz * 0.025),
                f64::max(x, x - sx * 0.13),
                top - 0.2,
                f64::max(z, z + sz * 0.025),
                "ny",
                false,
            );
            trim.r#box(
                f64::min(x, x + sx * 0.025),
                floor + PLINTH,
                f64::min(z, z - sz * 0.13),
                f64::max(x, x + sx * 0.025),
                top - 0.2,
                f64::max(z, z - sz * 0.13),
                "ny",
                false,
            );
        }
        if !flat {
            trim.r#box(
                -w - 0.02,
                top - 0.2,
                -dd - 0.02,
                w + 0.02,
                top,
                dd + 0.02,
                "ny",
                false,
            );
        }
    } else {
        let trim = &mut d.trim;
        let mut k = 1.0;
        while k < storeys {
            let y = floor + k * STOREY;
            trim.r#box(
                -w - 0.04,
                y - 0.07,
                -dd - 0.04,
                w + 0.04,
                y + 0.07,
                dd + 0.04,
                "ny",
                false,
            );
            k += 1.0;
        }
        if !flat {
            trim.r#box(
                -w - 0.05,
                top - 0.22,
                -dd - 0.05,
                w + 0.05,
                top,
                dd + 0.05,
                "ny",
                false,
            );
        }
    }

    // ---- doors: where, then the windows round them ----
    let mut doors: Vec<Door> = Vec::new();
    let l = fr.half(front);
    let along = |p: [f64; 2]| {
        let (dx, dz) = (p[0] - t.cx, p[1] - t.cz);
        if front < 2 {
            dx * t.ux + dz * t.uz
        } else {
            -dx * t.uz + dz * t.ux
        }
    };
    let own = door.map(along);
    let at = |wide: f64, fallback: f64, a: Option<f64>| match a {
        None => fallback,
        Some(a) => f64::max(-l + wide / 2.0 + 0.3, f64::min(l - wide / 2.0 - 0.3, a)),
    };
    if shop {
        let a = at(
            1.1,
            (h(seed, 13.0, 0.0) - 0.5) * f64::max(0.0, l - 2.2),
            own,
        );
        doors.push(Door {
            s: front,
            a,
            wide: 1.1,
            flats: false,
        });
        if flats {
            doors.push(Door {
                s: front,
                a: at(
                    1.1,
                    if a > 0.0 { -l + 1.2 } else { l - 1.2 },
                    flats_door.map(along),
                ),
                wide: 1.1,
                flats: true,
            });
        }
    } else if boarded {
        let wide = f64::min(3.2, l * 2.0 - 1.4);
        doors.push(Door {
            s: front,
            a: at(
                wide,
                (h(seed, 13.0, 0.0) - 0.5) * f64::max(0.0, l - 3.0),
                own,
            ),
            wide,
            flats: false,
        });
    } else {
        let wide = match use_ {
            BuildingUse::Church | BuildingUse::School | BuildingUse::Hall => 1.7,
            BuildingUse::Flats | BuildingUse::Office => 1.4,
            _ => 1.0,
        };
        let off = if home {
            (h(seed, 13.0, 0.0) - 0.5) * f64::max(0.0, l * 0.6 - wide)
        } else {
            0.0
        };
        doors.push(Door {
            s: front,
            a: at(wide, off, own),
            wide,
            flats: false,
        });
    }
    let near_door = |doors: &[Door], s: Side, a: f64, k: f64, half: f64| {
        k == 0.0
            && doors
                .iter()
                .any(|o| o.s == s && (o.a - a).abs() < o.wide / 2.0 + half + 0.25)
    };

    // ---- windows ----
    let windows: [f64; 4] = if home {
        [2.6, 0.76, 0.9, 2.1]
    } else {
        match use_ {
            BuildingUse::Office => [2.0, 1.5, 0.8, 2.4],
            BuildingUse::School => [2.4, 1.8, 0.9, 2.6],
            BuildingUse::Flats | BuildingUse::Hall => FLATS_WINDOWS,
            _ => [2.6, 0.9, 1.0, 2.2],
        }
    };
    if use_ == BuildingUse::Church {
        let tall = f64::min(storeys * STOREY - 0.9, 5.2);
        for s in [0, 1] {
            for a in fr.bays(s, 3.0, 2.2) {
                if !near_door(&doors, s, a, 0.0, 0.5) {
                    d.plain_window(s, a, floor + 1.4, floor + f64::max(2.6, tall), 0.9);
                }
            }
        }
    } else if boarded {
        for s in SIDES {
            for a in fr.bays(s, 4.0, 1.5) {
                if !near_door(&doors, s, a, 0.0, 0.5) {
                    d.plain_window(s, a, floor + 1.4, floor + 2.3, 0.8);
                }
            }
        }
    } else {
        for s in SIDES {
            if s >= 2 && fr.half(s) * 2.0 < 3.2 {
                continue;
            }
            let mut k = 0.0;
            while k < storeys {
                if shop && k == 0.0 && s == front {
                    k += 1.0;
                    continue;
                }
                let y = floor + k * STOREY;
                let [apart, wide, sill, head] = if flats && k > 0.0 {
                    FLATS_WINDOWS
                } else {
                    windows
                };
                d.upstairs = flats && k > 0.0;
                for a in fr.bays(s, apart, 0.9) {
                    if near_door(&doors, s, a, k, wide / 2.0) {
                        continue;
                    }
                    if home {
                        d.house_window(s, a, y + sill, y + head, curtain, shutters, wide);
                    } else {
                        d.plain_window(s, a, y + sill, y + head, wide);
                    }
                }
                k += 1.0;
            }
        }
    }

    // ---- doors ----
    for o in &doors {
        if boarded {
            let tr = &mut d.trim;
            tr.color(&shade(&hex_of(&wall), 0.7), 1.0);
            let (d0, d1) = (o.a - o.wide / 2.0, o.a + o.wide / 2.0);
            fr.r#box(tr, o.s, d0, d1, floor, floor + 2.8, 0.0, 0.05, "");
            tr.color(&shade(&hex_of(&wall), 0.55), 1.0);
            let mut x = d0 + 0.3;
            while x < d1 - 0.1 {
                fr.quad(tr, o.s, x - 0.015, x + 0.015, floor, floor + 2.8, 0.06);
                x += 0.3;
            }
            fr.r#box(tr, o.s, d0, d1, floor + 1.3, floor + 1.45, 0.0, 0.065, "");
            tr.color(TRIM, 1.0);
            fr.r#box(
                tr,
                o.s,
                d0 - 0.1,
                d1 + 0.1,
                floor + 2.8,
                floor + 2.95,
                0.0,
                0.07,
                "",
            );
            fr.r#box(
                &mut d.plinth,
                o.s,
                d0 - 0.2,
                d1 + 0.2,
                base,
                floor + 0.02,
                0.0,
                0.5,
                "",
            );
        } else {
            d.door(
                o.s,
                o.a,
                floor,
                base,
                if use_ == BuildingUse::Church {
                    "#5A3F2A"
                } else {
                    accent
                },
                o.wide,
                !shop || o.flats,
            );
        }
    }
    d.upstairs = false;

    // ---- a shopfront on the ground floor of the front ----
    if shop {
        let s = front;
        let span = l - 0.45;
        let sign = pick(&FASCIA, t.accent);
        let (g0, g1) = (floor + 0.5, floor + 2.55);
        let mut mine: Vec<&Door> = doors.iter().filter(|o| o.s == s).collect();
        mine.sort_by(|p, q| p.a.partial_cmp(&q.a).unwrap_or(std::cmp::Ordering::Equal));
        let mut cuts = vec![-span];
        for o in mine {
            cuts.push(o.a - o.wide / 2.0 - 0.08);
            cuts.push(o.a + o.wide / 2.0 + 0.08);
        }
        cuts.push(span);
        let mut i = 0;
        while i < cuts.len() {
            let (a0, a1) = (cuts[i], cuts[i + 1]);
            i += 2;
            if a1 - a0 < 0.4 {
                continue;
            }
            d.pane(s, a0, a1, g0, g1);
            let tr = &mut d.trim;
            tr.color(sign, 1.0);
            fr.r#box(tr, s, a0, a1, floor, g0, 0.0, 0.06, "");
            tr.color(TRIM, 1.0);
            fr.r#box(tr, s, a0 - 0.05, a1 + 0.05, g0 - 0.06, g0, 0.0, 0.09, "");
            let n = f64::max(1.0, js::round((a1 - a0) / 1.6));
            let mut j = 0.0;
            while j <= n {
                let a = a0 + ((a1 - a0) * j) / n;
                fr.r#box(tr, s, a - 0.04, a + 0.04, g0, g1, 0.0, 0.05, "");
                j += 1.0;
            }
            fr.r#box(tr, s, a0, a1, g1, g1 + 0.06, 0.0, 0.05, "");
        }
        let tr = &mut d.trim;
        tr.color(TRIM, 1.0);
        for a in [-span - 0.2, span + 0.2] {
            fr.r#box(tr, s, a - 0.2, a + 0.2, floor, floor + 2.95, 0.0, 0.08, "");
        }
        tr.color(sign, 1.0);
        fr.r#box(
            tr,
            s,
            -span - 0.4,
            span + 0.4,
            floor + 2.6,
            floor + 2.95,
            0.0,
            0.12,
            "",
        );
        tr.color(TRIM, 1.0);
        fr.r#box(
            tr,
            s,
            -span - 0.45,
            span + 0.45,
            floor + 2.95,
            floor + 3.02,
            0.0,
            0.16,
            "",
        );
        if use_ != BuildingUse::Shop || h(seed, 19.0, 0.0) < 0.6 {
            let stripe = pick(&STRIPES, h(seed, 23.0, 0.0));
            let (y0, y1, out) = (floor + 2.55, floor + 2.1, 1.3);
            let (nx, nz) = fr.normal(s);
            let p = |a: f64, y: f64, o: f64| fr.point(s, a, y, o);
            let mut spans: Vec<(f64, f64)> = vec![(-span, span)];
            for o in &doors {
                if !o.flats || o.s != s {
                    continue;
                }
                let (c0, c1) = (
                    o.a - o.wide / 2.0 - AWNING_CLEAR,
                    o.a + o.wide / 2.0 + AWNING_CLEAR,
                );
                spans = spans
                    .iter()
                    .flat_map(|&(a0, a1)| [(a0, f64::min(a1, c0)), (f64::max(a0, c1), a1)])
                    .filter(|(a0, a1)| a1 - a0 >= AWNING_SHORTEST)
                    .collect();
            }
            for (b0, b1) in spans {
                let n = f64::max(2.0, js::round((b1 - b0) / 0.5));
                let mut j = 0.0;
                while j < n {
                    let (a0, a1) = (b0 + ((b1 - b0) * j) / n, b0 + ((b1 - b0) * (j + 1.0)) / n);
                    tr.color(if j % 2.0 != 0.0 { "#F2EEE6" } else { stripe }, 1.0);
                    let q = [
                        p(a0, y0, 0.02),
                        p(a1, y0, 0.02),
                        p(a1, y1, out),
                        p(a0, y1, out),
                    ];
                    let up = facing(q[0], q[1], q[2], [nx, 1.0, nz]);
                    tr.poly(&q, up, None, None, None);
                    tr.poly(&q, [-up[0], -up[1], -up[2]], None, None, None);
                    let v = [
                        p(a0, y1, out),
                        p(a1, y1, out),
                        p(a1, y1 - 0.22, out),
                        p(a0, y1 - 0.22, out),
                    ];
                    tr.poly(&v, [nx, 0.0, nz], None, None, None);
                    j += 1.0;
                }
            }
            tr.color(TRIM, 1.0);
        }
    }

    // ---- the roof ----
    d.roof.color(&roof_hex, 1.0);
    d.walls[wi].color(&colour, 1.0);
    if flat {
        let i = 0.25;
        let deck = top + 0.12;
        d.roof.poly(
            &[
                [-w + i, deck, -dd + i],
                [w - i, deck, -dd + i],
                [w - i, deck, dd - i],
                [-w + i, deck, dd - i],
            ],
            [0.0, 1.0, 0.0],
            None,
            None,
            None,
        );
        let y1 = wall_top;
        let walls = &mut d.walls[wi];
        walls.poly(
            &[
                [-w + i, deck, -dd + i],
                [w - i, deck, -dd + i],
                [w - i, y1, -dd + i],
                [-w + i, y1, -dd + i],
            ],
            [0.0, 0.0, 1.0],
            None,
            None,
            None,
        );
        walls.poly(
            &[
                [-w + i, deck, dd - i],
                [w - i, deck, dd - i],
                [w - i, y1, dd - i],
                [-w + i, y1, dd - i],
            ],
            [0.0, 0.0, -1.0],
            None,
            None,
            None,
        );
        walls.poly(
            &[
                [-w + i, deck, -dd + i],
                [-w + i, deck, dd - i],
                [-w + i, y1, dd - i],
                [-w + i, y1, -dd + i],
            ],
            [1.0, 0.0, 0.0],
            None,
            None,
            None,
        );
        walls.poly(
            &[
                [w - i, deck, -dd + i],
                [w - i, deck, dd - i],
                [w - i, y1, dd - i],
                [w - i, y1, -dd + i],
            ],
            [-1.0, 0.0, 0.0],
            None,
            None,
            None,
        );
        let c = &mut d.trim;
        c.color(&shade(TRIM, 0.92), 1.0);
        let (o, k) = (0.06, i + 0.04);
        c.r#box(-w - o, y1, -dd - o, w + o, y1 + 0.1, -dd + k, "ny", false);
        c.r#box(-w - o, y1, dd - k, w + o, y1 + 0.1, dd + o, "ny", false);
        c.r#box(-w - o, y1, -dd + k, -w + k, y1 + 0.1, dd - k, "ny", false);
        c.r#box(w - k, y1, -dd + k, w + o, y1 + 0.1, dd - k, "ny", false);
        c.color(TRIM, 1.0);
    } else if t.roof == RoofKind::Mansard {
        mansard(&mut d.roof, &mut d.trim, w, dd, top, t.rise);
    } else {
        d.trim.color(TRIM, 1.0);
        let Dresser {
            roof, trim, walls, ..
        } = &mut d;
        add_roof(
            [-w + WALL_T, -dd + WALL_T, w - WALL_T, dd - WALL_T],
            t.roof == RoofKind::Hip,
            roof,
            trim,
            &mut walls[wi],
            top,
            OVERHANG,
            t.rise / dd,
            Some(true),
            None,
        );
    }

    // ---- a chimney on some farmhouses' roofs ----
    if !flat && home && h(seed, 8.0, 0.0) < 0.6 {
        let x = (if h(seed, 9.0, 0.0) < 0.5 { -1.0 } else { 1.0 }) * f64::max(0.0, w - 1.1);
        chimney(&mut d, x, dd * 0.3, top, top + t.rise * 0.7 + 0.8);
    }

    // ---- a church's tower and spire at one end ----
    if use_ == BuildingUse::Church {
        let end = if door.is_some() && front == 3 {
            Some(-1.0)
        } else if door.is_some() && front == 2 {
            Some(1.0)
        } else {
            None
        };
        let tower = church_tower(t, end);
        let (x0, tw, tower_top, tip) = (tower.x0, tower.tw, tower.top, tower.tip);
        d.walls[STONE].color(&colour, 1.0).r#box(
            x0,
            floor + PLINTH,
            -tw / 2.0,
            x0 + tw,
            tower_top,
            tw / 2.0,
            "ny py",
            false,
        );
        d.trim.color(TRIM, 1.0).r#box(
            x0 - 0.06,
            tower_top - 0.25,
            -tw / 2.0 - 0.06,
            x0 + tw + 0.06,
            tower_top,
            tw / 2.0 + 0.06,
            "ny",
            false,
        );
        let cx = x0 + tw / 2.0;
        d.trim.color("#3A3632", 1.0);
        for (nx, nz) in [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0)] {
            let (px, pz) = (cx + nx * (tw / 2.0 + 0.01), nz * (tw / 2.0 + 0.01));
            let y0 = tower_top - 2.4;
            if nz != 0.0 {
                d.trim.poly(
                    &[
                        [cx - 0.45, y0, pz],
                        [cx + 0.45, y0, pz],
                        [cx + 0.45, y0 + 1.6, pz],
                        [cx - 0.45, y0 + 1.6, pz],
                    ],
                    [0.0, 0.0, nz],
                    None,
                    None,
                    None,
                );
            } else {
                d.trim.poly(
                    &[
                        [px, y0, -0.45],
                        [px, y0, 0.45],
                        [px, y0 + 1.6, 0.45],
                        [px, y0 + 1.6, -0.45],
                    ],
                    [nx, 0.0, 0.0],
                    None,
                    None,
                    None,
                );
            }
        }
        d.trim.color(TRIM, 1.0);
        spire(&mut d.roof, cx, 0.0, tw / 2.0 + 0.1, tower_top, tip);
    }

    d.place(t.ux, t.uz, t.cx, t.cz);
    let (parts, panes) = d.parts();
    BuildingDress { parts, panes }
}

/// The wall's half thickness the house's roof adds round its rectangle (`add_roof`'s `T`).
const WALL_T: f64 = 0.07;

/// A mansard over `w` × `d` (half sides) from `top`, `rise` high, as the town view's: steep lower slopes, then a low hip.
fn mansard(roof: &mut Geo, trim: &mut Geo, w: f64, d: f64, top: f64, rise: f64) {
    let (ex, ez) = (w + EAVE * 2.0 * w, d + EAVE * 2.0 * d);
    let (bx, bz) = (w - MANSARD_IN * 2.0 * w, d - MANSARD_IN * 2.0 * d);
    let yb = top + MANSARD_BREAK * rise;
    let yt = top + rise;
    let r = 0.2 * 0.6 * 2.0 * w;
    let k = EASE;
    let put = |roof: &mut Geo, q: &[V3], towards: V3| {
        roof.poly(q, facing(q[0], q[1], q[2], towards), None, None, None);
    };
    for s in [-1.0, 1.0] {
        put(
            roof,
            &[
                [-ex + k, top, s * ez],
                [ex - k, top, s * ez],
                [bx - k, yb, s * bz],
                [-bx + k, yb, s * bz],
            ],
            [0.0, 0.4, s],
        );
        put(
            roof,
            &[
                [s * ex, top, -ez + k],
                [s * ex, top, ez - k],
                [s * bx, yb, bz - k],
                [s * bx, yb, -bz + k],
            ],
            [s, 0.4, 0.0],
        );
        for t in [-1.0, 1.0] {
            put(
                roof,
                &[
                    [s * (ex - k), top, t * ez],
                    [s * ex, top, t * (ez - k)],
                    [s * bx, yb, t * (bz - k)],
                    [s * (bx - k), yb, t * bz],
                ],
                [s, 0.4, t],
            );
        }
        put(
            roof,
            &[
                [-bx, yb, s * bz],
                [bx, yb, s * bz],
                [r, yt, 0.0],
                [-r, yt, 0.0],
            ],
            [0.0, 1.0, s],
        );
        put(
            roof,
            &[[s * bx, yb, -bz], [s * bx, yb, bz], [s * r, yt, 0.0]],
            [s, 1.0, 0.0],
        );
    }
    trim.color(TRIM, 1.0);
    trim.poly(
        &[
            [-ex, top, -ez],
            [ex, top, -ez],
            [ex, top, ez],
            [-ex, top, ez],
        ],
        [0.0, -1.0, 0.0],
        None,
        None,
        None,
    );
    trim.r#box(
        -bx - 0.05,
        yb - 0.04,
        -bz - 0.05,
        bx + 0.05,
        yb + 0.06,
        bz + 0.05,
        "ny",
        false,
    );
}

/// A broach spire: an eight-sided pyramid on the square `half` m to a side's half round (`cx`, `cz`), `y0` up to `y1`.
fn spire(roof: &mut Geo, cx: f64, cz: f64, half: f64, y0: f64, y1: f64) {
    // (`Math.cos`/`Math.sin` as V8 has them: `libm`. `pmath::sin(PI / 8 + 3 PI / 4)` is an ulp off, which turned a
    // face's normal and flipped its planar UVs to the other axis.)
    let pi = std::f64::consts::PI;
    let tip: V3 = [cx, y1, cz];
    let r = half / libm::cos(pi / 8.0);
    let c: Vec<V3> = (0..8)
        .map(|i| {
            let t = pi / 8.0 + (i as f64 * pi) / 4.0;
            [cx + libm::cos(t) * r, y0, cz + libm::sin(t) * r]
        })
        .collect();
    for i in 0..8 {
        let (a, b) = (c[i], c[(i + 1) % 8]);
        let mid: V3 = [(a[0] + b[0]) / 2.0 - cx, 0.5, (a[2] + b[2]) / 2.0 - cz];
        roof.poly(&[a, b, tip], facing(a, b, tip, mid), None, None, None);
    }
}

/// A brick chimney at (`x`, `z`) from `y0` up to `y1`, 0.6 m along x, capped.
fn chimney(d: &mut Dresser, x: f64, z: f64, y0: f64, y1: f64) {
    let half = 0.3;
    d.walls[BRICK].color("#E8DCD4", 1.0).r#box(
        x - half,
        y0,
        z - 0.25,
        x + half,
        y1,
        z + 0.25,
        "ny",
        false,
    );
    d.plinth.r#box(
        x - half - 0.06,
        y1,
        z - 0.31,
        x + half + 0.06,
        y1 + 0.1,
        z + 0.31,
        "ny",
        false,
    );
}
