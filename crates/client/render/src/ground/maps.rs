//! The ground's two colour maps, painted as `groundTiles.ts` paints them (`paintPaving`, `TownGroundMap.bake`,
//! `paintFarmland`, `FieldMap.bake`) onto the path renderer's canvas (`paths`), not a Canvas2D:
//!
//! - the farmland's map: a big world's fields over the box they reach (`MAP_PER_M` texels a metre, at most `MAP_MAX` a
//!   side), each field's crop in its rows inside its margin and its hedges (`client_scene::farmland::paint_fields`),
//!   none on the roads and their verges, the lots or the greens; laid over the tiles' colour near and far;
//! - the town's ground map at altitude: what the town lays on its land (its paving, farm lots' soil, paths, the
//!   streets and their pavements, bridges' decks, trails, junctions' pads, avenues' medians, motorways' barriers and
//!   overpasses) over the whole world, laid over the ground by the town view's blend.
//!
//! Both premultiplied (drawn so: the mips stay true at an edge). Painted once a town (the TS's keys: another town or
//! other fields farmed make them again; the land editor's strokes are R-13's open point, `notes/R-13.md`).

use super::paths::{Canvas, Cap, Composite, Gradient, Painter, Rule};
use crate::device::{Gpu, wgpu};
use client_base::protocol_town::{RoadKind, RoadPlan};
use client_base::road_kinds::kind_info;
use client_scene::farmland::FieldPainter;
use client_scene::nature::LandscapeLayout;
use client_scene::roads::markings::junction_stretches;
use client_scene::roads::motorway::{OVERPASS, all_barriers, without};
use client_scene::roads::paving::{path_look, path_look_of};
use client_scene::roads::town_paving::{
    COURSE, Edge, JOINT, LINE, PAVING_LOOK, PavingSurface, Tile, TownPaving, box_of, clip_rect,
    course_cells, town_paving,
};
use client_scene::roads::{
    bridge_spans, carriageway, has_sidewalks, lengths, plan_junctions, raised_spans, stretch_of,
};

/// Texels a metre at most, and a map's side at most (half a metre a texel over a Big world).
const MAP_PER_M: f64 = 2.0;
const MAP_MAX: f64 = 2048.0;
/// The map's colours (sRGB): the street's asphalt and pavements, soil, furrows, a median's grass, concrete.
const ASPHALT: &str = "#55544F";
const PAVEMENT: &str = "#C4C0B6";
const SOIL: &str = "#6B4E37";
const FURROW: &str = "#5A412E";
const MEDIAN: &str = "#66783F";
const CONCRETE: &str = "#AFACA4";
/// A bridge's stone deck reaches this far past its road either side (`street.ts` `BRIDGE.apron`).
const BRIDGE_APRON: f64 = 2.0;
/// How far either side of a road (past its width) and round a lot (m) the farmland stops: the verge, the lot's edge.
const FIELD_VERGE: f64 = 2.5;
const FIELD_LOT: f64 = 1.0;

impl FieldPainter for Canvas {
    type Gradient = Gradient;
    fn set_fill_style(&mut self, colour: &str) {
        self.fill_style(colour);
    }
    fn set_fill_gradient(&mut self, gradient: &Gradient) {
        self.fill_gradient(gradient);
    }
    fn set_stroke_style(&mut self, colour: &str) {
        self.stroke_style(colour);
    }
    fn set_line_width(&mut self, width: f64) {
        self.line_width(width);
    }
    fn set_line_cap(&mut self, cap: &str) {
        self.line_cap(match cap {
            "round" => Cap::Round,
            "square" => Cap::Square,
            _ => Cap::Butt,
        });
    }
    fn set_global_alpha(&mut self, alpha: f64) {
        self.global_alpha(alpha);
    }
    fn save(&mut self) {
        Canvas::save(self);
    }
    fn restore(&mut self) {
        Canvas::restore(self);
    }
    fn transform(&mut self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) {
        Canvas::transform(self, a, b, c, d, e, f);
    }
    fn begin_path(&mut self) {
        Canvas::begin_path(self);
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        Canvas::rect(self, x, y, w, h);
    }
    fn clip(&mut self) {
        Canvas::clip(self);
    }
    fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        Canvas::fill_rect(self, x, y, w, h);
    }
    fn move_to(&mut self, x: f64, y: f64) {
        Canvas::move_to(self, x, y);
    }
    fn line_to(&mut self, x: f64, y: f64) {
        Canvas::line_to(self, x, y);
    }
    fn stroke(&mut self) {
        Canvas::stroke(self);
    }
    fn fill(&mut self) {
        Canvas::fill(self);
    }
    fn arc(&mut self, x: f64, y: f64, r: f64, start: f64, end: f64) {
        Canvas::arc(self, x, y, r, start, end);
    }
    fn create_radial_gradient(
        &mut self,
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    ) -> Gradient {
        Gradient {
            from: [x0, y0, r0],
            to: [x1, y1, r1],
            stops: Vec::new(),
        }
    }
    fn add_color_stop(&mut self, gradient: &mut Gradient, offset: f64, colour: &str) {
        gradient.stops.push((offset, super::paths::css(colour)));
    }
}

/// A polygon as the canvas's path (`moveTo`, `lineTo`s, `closePath`).
fn poly(g: &mut Canvas, p: &[[f64; 2]]) {
    for (i, &[x, z]) in p.iter().enumerate() {
        if i == 0 {
            g.move_to(x, z);
        } else {
            g.line_to(x, z);
        }
    }
    g.close_path();
}

/// The town's paving into the map (`g`, in town metres over a `w` × `d` ground): the tiles it lays whole a row's run
/// at a time, the stone's joints over them (`COURSE` m apart, `JOINT` wide), the tiles laid in part along a piece's
/// edge as far as it, cut at their joints, then the pieces laid by their own outlines (a car park's apron) less the
/// lots in them, and the bays' lines (`paintPaving`).
pub fn paint_paving(g: &mut Canvas, paving: &TownPaving, w: usize, d: usize) {
    let laid = paving.laid(w, d);
    let whole = |i: usize| {
        if laid.parts.contains_key(&i) {
            0
        } else {
            laid.codes[i]
        }
    };
    let mut runs: Vec<(u8, usize, usize, usize)> = Vec::new();
    for z in 0..d {
        let mut x = 0;
        while x < w {
            let c = whole(z * w + x);
            let mut e = x + 1;
            while e < w && whole(z * w + e) == c {
                e += 1;
            }
            if c != 0 {
                runs.push((c, x, z, e - x));
            }
            x = e;
        }
    }
    for &(c, x, z, n) in &runs {
        g.fill_style(if c == Tile::YARD {
            PAVING_LOOK.yard
        } else {
            PAVING_LOOK.stone
        });
        g.fill_rect(x as f64, z as f64, n as f64, 1.0);
    }
    // The joints: across a run where one runs along x through its row, and along its row where one runs along z.
    g.fill_style(PAVING_LOOK.joint);
    let h = JOINT / 2.0;
    for &(c, x, z, n) in &runs {
        if c != Tile::STONE {
            continue;
        }
        let (x, z, n) = (x as f64, z as f64, n as f64);
        let mut k = ((x - h) / COURSE).ceil();
        while k * COURSE - h < x + n {
            let (a, b) = (x.max(k * COURSE - h), (x + n).min(k * COURSE + h));
            if b > a {
                g.fill_rect(a, z, b - a, 1.0);
            }
            k += 1.0;
        }
        let mut k = ((z - h) / COURSE).ceil();
        while k * COURSE - h < z + 1.0 {
            let (a, b) = (z.max(k * COURSE - h), (z + 1.0).min(k * COURSE + h));
            if b > a {
                g.fill_rect(x, a, n, b - a);
            }
            k += 1.0;
        }
    }
    // (Each cell of a part on its own: two pieces' parts in one tile may overlap. In tile order: the TS's insertion
    // order is the generator's.)
    let mut parts: Vec<_> = laid.parts.iter().collect();
    parts.sort_by_key(|(i, _)| **i);
    for (&i, polys) in parts {
        let (x, z, c) = ((i % w) as f64, (i / w) as f64, laid.codes[i]);
        for cell in course_cells(
            x,
            z,
            x + 1.0,
            z + 1.0,
            if c == Tile::STONE { COURSE } else { 0.0 },
        ) {
            g.fill_style(if cell.joint {
                PAVING_LOOK.joint
            } else if c == Tile::YARD {
                PAVING_LOOK.yard
            } else {
                PAVING_LOOK.stone
            });
            let [c0, c1, c2, c3] = cell.cell;
            for q in polys {
                let part = clip_rect(q, c0, c1, c2, c3);
                if part.len() < 3 {
                    continue;
                }
                g.begin_path();
                poly(g, &part);
                g.fill();
            }
        }
    }
    for p in &paving.pieces {
        if p.edge != Edge::Exact {
            continue;
        }
        g.fill_style(match p.surface {
            PavingSurface::Asphalt => PAVING_LOOK.asphalt,
            PavingSurface::Stone => PAVING_LOOK.stone,
            _ => PAVING_LOOK.yard,
        });
        g.begin_path();
        poly(g, &p.poly);
        // (Its lots cut out of it: each a rectangle inside it, filled even-odd.)
        let [x0, z0, x1, z1] = box_of(&p.poly);
        for r in &p.holes {
            if r.x < x1 && r.x + r.w > x0 && r.z < z1 && r.z + r.d > z0 {
                g.rect(r.x, r.z, r.w, r.d);
            }
        }
        g.fill_rule(Rule::EvenOdd);
    }
    g.stroke_style(PAVING_LOOK.line);
    g.line_width(LINE);
    g.line_cap(Cap::Butt);
    g.begin_path();
    for b in &paving.bays {
        for [p, q] in &b.lines {
            g.move_to(p[0], p[1]);
            g.line_to(q[0], q[1]);
        }
    }
    g.stroke();
}

/// `r` stroked along `points` (`width`, `colour`).
fn stroke(g: &mut Canvas, points: &[[f64; 2]], width: f64, colour: &str) {
    g.stroke_style(colour);
    g.line_width(width);
    g.begin_path();
    for (i, &[x, z]) in points.iter().enumerate() {
        if i == 0 {
            g.move_to(x, z);
        } else {
            g.line_to(x, z);
        }
    }
    g.stroke();
}

/// The town's ground map's canvas for `layout`'s world (None without a meta): `TownGroundMap.bake`'s painting.
pub fn town_map(layout: &LandscapeLayout) -> Option<(Canvas, [f32; 4])> {
    let world = layout.laid_out();
    let meta = world.meta.as_ref()?;
    let (w, d) = super::tiles::world_size(layout);
    let size = MAP_MAX.min(2f64.powf((w.max(d) * MAP_PER_M).log2().ceil()));
    let (sx, sz) = (size / w, size / d);
    let mut g = Canvas::new(size as u32, size as u32);
    g.set_transform(sx, 0.0, 0.0, sz, 0.0, 0.0);
    g.line_cap(Cap::Round);
    let none = Vec::new();
    let roads: &[RoadPlan] = meta.roads.as_ref().unwrap_or(&none);
    // (No water: the water's sheet over the ground draws it.) The town's paving, as the street lays it near.
    paint_paving(&mut g, &town_paving(&world.into()), w as usize, d as usize);
    g.line_cap(Cap::Round);
    // Farm fields on farm lots: soil in furrows.
    for f in meta
        .world
        .as_ref()
        .and_then(|l| l.fields.as_ref())
        .into_iter()
        .flatten()
    {
        g.fill_style(SOIL);
        g.fill_rect(f.x, f.z, f.w, f.d);
        g.fill_style(FURROW);
        let along = f.w >= f.d;
        let mut k = 0.5;
        while k < if along { f.d } else { f.w } {
            if along {
                g.fill_rect(f.x, f.z + k, f.w, 0.45);
            } else {
                g.fill_rect(f.x + k, f.z, 0.45, f.d);
            }
            k += 1.2;
        }
    }
    // Paths, then the roads: their pavements, a bridge's deck, trails as paths, then their carriageways.
    for p in meta.paths.iter().flatten() {
        g.fill_style(path_look_of(path_look(p.look.as_deref())).1);
        g.fill_rect(p.x, p.z, p.w, p.d);
    }
    for r in roads {
        if has_sidewalks(Some(r)) {
            stroke(&mut g, &r.points, r.width, PAVEMENT);
        }
    }
    // (Square at its ends: the banks are where its stone stops.)
    g.line_cap(Cap::Butt);
    for r in roads {
        for [s0, s1] in bridge_spans(r) {
            stroke(
                &mut g,
                &stretch_of(r, s0, s1),
                r.width + 2.0 * BRIDGE_APRON,
                PAVEMENT,
            );
        }
    }
    g.line_cap(Cap::Round);
    let trail = path_look_of(path_look(None)).1;
    for r in roads {
        if r.kind == Some(RoadKind::Trail) {
            stroke(&mut g, &r.points, r.width, trail);
        }
    }
    for r in roads {
        if r.kind != Some(RoadKind::Trail) {
            stroke(&mut g, &r.points, carriageway(r), ASPHALT);
        }
    }
    // The junctions' pads: where the roads' ends meet, asphalt as wide as the widest carriageway there.
    g.fill_style(ASPHALT);
    let junctions = world.junctions.as_deref().unwrap_or(&[]);
    for j in junctions {
        let mut half = 0.0f64;
        for r in roads {
            for p in [r.points.first(), r.points.last()].into_iter().flatten() {
                if client_base::pmath::hypot(p[0] - j.x, p[1] - j.z) < 2.0 {
                    half = half.max(carriageway(r) / 2.0);
                }
            }
        }
        if half == 0.0 {
            continue;
        }
        g.begin_path();
        g.arc(j.x, j.z, half + 1.0, 0.0, std::f64::consts::TAU);
        g.fill();
    }
    // The avenues' medians, green, cut at their junctions; the motorways' barriers.
    g.line_cap(Cap::Butt);
    let plans = plan_junctions(junctions, roads);
    let cut = |r: &RoadPlan, list: &[[f64; 2]]| -> Vec<Vec<[f64; 2]>> {
        list.iter().map(|[a, b]| stretch_of(r, *a, *b)).collect()
    };
    for r in roads {
        let m = kind_info(r.kind).median;
        if m == 0.0 || r.points.len() < 2 {
            continue;
        }
        let total = *lengths(&r.points).last().expect("two points");
        for piece in cut(
            r,
            &without(&[[0.0, total]], &junction_stretches(r, &plans, None), 0.05),
        ) {
            stroke(&mut g, &piece, m, MEDIAN);
        }
    }
    let barriers = all_barriers(roads);
    let draw_barriers = |g: &mut Canvas, only: &dyn Fn(&RoadPlan, f64) -> bool| {
        for pair in &barriers {
            for run in &pair.runs {
                g.stroke_style(CONCRETE);
                g.line_width(0.6);
                g.begin_path();
                let mut on = false;
                for p in run {
                    if !only(&roads[pair.a], p.sa) {
                        on = false;
                        continue;
                    }
                    if on {
                        g.line_to(p.x, p.z);
                    } else {
                        g.move_to(p.x, p.z);
                    }
                    on = true;
                }
                g.stroke();
            }
        }
    };
    draw_barriers(&mut g, &|_, _| true);
    // The overpasses last, over what they pass over: their concrete wider than their road, its asphalt, the barrier
    // on them.
    let decks: Vec<(usize, Vec<[f64; 2]>)> = roads
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let spans = raised_spans(r);
            (!spans.is_empty()).then_some((i, spans))
        })
        .collect();
    for (i, spans) in &decks {
        for piece in cut(&roads[*i], spans) {
            stroke(
                &mut g,
                &piece,
                roads[*i].width + 2.0 * OVERPASS.apron,
                CONCRETE,
            );
        }
    }
    for (i, spans) in &decks {
        for piece in cut(&roads[*i], spans) {
            stroke(&mut g, &piece, carriageway(&roads[*i]), ASPHALT);
        }
    }
    if !decks.is_empty() {
        draw_barriers(&mut g, &|r: &RoadPlan, s: f64| {
            decks.iter().any(|(i, spans)| {
                std::ptr::eq(&roads[*i], r) && spans.iter().any(|[a, b]| s >= *a && s <= *b)
            })
        });
    }
    Some((g, [0.0, 0.0, (1.0 / w) as f32, (1.0 / d) as f32]))
}

/// The farmland's map's canvas for `layout` (None: no farmland): `FieldMap.bake`'s painting (`paintFarmland`).
pub fn field_map(layout: &LandscapeLayout) -> Option<(Canvas, [f32; 4])> {
    let painter = layout.painter();
    let farmland = painter.farmland()?;
    let world = layout.laid_out();
    let [x0, z0, x1, z1] = farmland.bx;
    let w = MAP_MAX.min(((x1 - x0) * MAP_PER_M).ceil()).max(1.0);
    let h = MAP_MAX.min(((z1 - z0) * MAP_PER_M).ceil()).max(1.0);
    let mut g = Canvas::new(w as u32, h as u32);
    let (sx, sz) = (w / (x1 - x0), h / (z1 - z0));
    g.set_transform(sx, 0.0, 0.0, sz, -x0 * sx, -z0 * sz);
    // Its fields, then none of them on the roads and their verges, on the lots (their gardens stay theirs) or on the
    // greens.
    g.save();
    farmland.paint(&mut g);
    g.composite(Composite::Out);
    g.fill_style("#000");
    g.stroke_style("#000");
    g.line_cap(Cap::Round);
    for p in &world.plots {
        g.fill_rect(
            p.x - FIELD_LOT,
            p.z - FIELD_LOT,
            p.w + 2.0 * FIELD_LOT,
            p.d + 2.0 * FIELD_LOT,
        );
    }
    let meta = world.meta.as_ref();
    for green in meta.and_then(|m| m.greens.as_ref()).into_iter().flatten() {
        g.begin_path();
        poly(&mut g, green);
        g.fill();
    }
    for r in meta.and_then(|m| m.roads.as_ref()).into_iter().flatten() {
        g.line_width(r.width + 2.0 * FIELD_VERGE);
        g.begin_path();
        for (i, &[x, z]) in r.points.iter().enumerate() {
            if i == 0 {
                g.move_to(x, z);
            } else {
                g.line_to(x, z);
            }
        }
        g.stroke();
    }
    g.restore();
    let area = [
        x0 as f32,
        z0 as f32,
        (1.0 / (x1 - x0)) as f32,
        (1.0 / (z1 - z0)) as f32,
    ];
    Some((g, area))
}

/// The two maps: as canvases until drawn, then on the GPU.
#[derive(Clone)]
pub struct Maps {
    pub field: Option<Canvas>,
    pub town: Option<Canvas>,
    pub field_area: [f32; 4],
    pub town_area: [f32; 4],
    /// The textures' bytes once drawn.
    drawn: u64,
    /// The farmland's key and box the field map was laid for (`Farmland::key`): laid again only when they change.
    pub field_key: Option<(String, [f64; 4])>,
}

impl Maps {
    /// The maps' canvases for `layout`'s world and land.
    pub fn lay(layout: &LandscapeLayout) -> Maps {
        let (field, field_area) = field_map(layout).map_or((None, [0.0; 4]), |(c, a)| (Some(c), a));
        let (town, town_area) = town_map(layout).map_or((None, [0.0; 4]), |(c, a)| (Some(c), a));
        Maps {
            field,
            town,
            field_area,
            town_area,
            drawn: 0,
            field_key: layout.painter().farmland().map(|f| (f.key.clone(), f.bx)),
        }
    }

    /// The maps drawn by `painter` (a blank texel for one there is none of, or before its pipelines are made).
    pub fn draw(&mut self, gpu: &Gpu, painter: &Painter) -> [wgpu::Texture; 2] {
        let mut drawn = 0;
        let mut one = |canvas: &Option<Canvas>, label| {
            let made = canvas.as_ref().and_then(|c| painter.draw(gpu, c, label));
            match made {
                Some(t) => {
                    drawn += u64::from(t.width()) * u64::from(t.height()) * 4 * 4 / 3;
                    t
                }
                None => {
                    let t = super::paths::texture(
                        gpu,
                        label,
                        wgpu::TextureFormat::Rgba8Unorm,
                        (1, 1),
                        1,
                    );
                    gpu.queue.write_texture(
                        t.as_image_copy(),
                        &[0; 4],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(4),
                            rows_per_image: None,
                        },
                        t.size(),
                    );
                    t
                }
            }
        };
        let maps = [
            one(&self.field, "field map"),
            one(&self.town, "town ground map"),
        ];
        self.drawn = drawn;
        maps
    }

    /// Whether a map waits for the painter's pipelines.
    pub fn waiting(&self, painter: &Painter) -> bool {
        !painter.ready() && (self.field.is_some() || self.town.is_some())
    }

    pub fn bytes(&self) -> u64 {
        self.drawn
    }
}
