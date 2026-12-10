//! The layout as it paints the terrain, with the farmland's patchwork.

use super::*;

/// The layout as it paints the terrain and grows its plants, with the farmland's patchwork (see the file's comment).
pub struct Painter<'l, 'w> {
    pub(super) l: &'l LandscapeLayout<'w>,
    pub(super) pw: Option<Patchwork<'l>>,
}

/// A big world's farmland for the ground's colour maps: the box its fields reach (m), its key (which fields are farmed
/// and where they are cut, hashed), and how to paint them (`paint`).
pub struct Farmland<'p> {
    pub bx: [f64; 4],
    pub key: String,
    pw: &'p Patchwork<'p>,
}

impl Farmland<'_> {
    /// The fields painted onto a canvas in world metres (`paint_fields`).
    pub fn paint<G: FieldPainter>(&self, g: &mut G) {
        paint_fields(g, self.pw, &self.bx);
    }
}

impl<'l, 'w> Painter<'l, 'w> {
    /// The layout painted.
    pub fn layout(&self) -> &'l LandscapeLayout<'w> {
        self.l
    }

    /// The same layout painted with no farmland at all (the tests' "bare" land).
    pub fn without_fields(&self) -> Painter<'l, 'w> {
        Painter {
            l: self.l,
            pw: None,
        }
    }

    /// The farmland's patchwork (None: no farmland).
    pub fn patchwork(&self) -> Option<&Patchwork<'l>> {
        self.pw.as_ref()
    }

    /// Where (x, z) is in the farmland's patchwork; None: no farmland.
    pub fn field_point(&self, x: f64, z: f64) -> Option<FieldPoint> {
        self.pw.as_ref().map(|pw| pw.at(x, z))
    }

    /// The terrain's heights and colours: each vertex of `positions` (x, y, z; in place) lifted to the land, and its
    /// colour (RGBA, sRGB) into `colors`, in alpha how much of it is lawn.
    pub fn shade_terrain(&self, positions: &mut [f32], colors: &mut [f32]) {
        let mut tmp = RGB::default();
        for (p, c) in positions
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(colors.as_chunks_mut::<4>().0.iter_mut())
        {
            let (x, z) = (f64::from(p[0]), f64::from(p[2]));
            let h = self.l.terrain_at(x, z);
            p[1] = h as f32;
            let lawn = self.terrain_colour(x, z, h, &mut tmp);
            c[0] = tmp.r as f32;
            c[1] = tmp.g as f32;
            c[2] = tmp.b as f32;
            c[3] = lawn as f32;
        }
    }

    /// The terrain's colour at (x, z), `h` high, into `out` (sRGB; it multiplies the grass detail texture), and how
    /// much of it is lawn, 0..1.
    pub fn terrain_colour(&self, x: f64, z: f64, h: f64, out: &mut RGB) -> f64 {
        let l = self.l;
        let p = &l.palette;
        let seed = l.seed;
        let road = l.roads.near(x, z);
        let mut lawn = 1.0;
        let patch = fbm(x * 0.06, z * 0.06, seed + 99.0, 3, 0.0);
        let fine = fbm(x * 0.21, z * 0.21, seed + 31.0, 2, 0.0);
        lerp(p.lush, p.grass, smoothstep(0.3, 0.55, fine), out);
        lerp(*out, p.meadow, smoothstep(0.5, 0.75, patch), out);
        lerp(*out, p.hill, smoothstep(1.0, 10.0, h), out);
        // A big world's meadows paler and flowery, its woods' floor the hills' deeper green.
        if let Some(zones) = l.zones() {
            lerp(
                *out,
                p.meadow,
                zones.share(ZoneKind::Meadow, x, z, 8.0) * 0.75,
                out,
            );
            lerp(
                *out,
                p.hill,
                zones.share(ZoneKind::Woods, x, z, 10.0) * 0.6,
                out,
            );
        }
        // Worn, earthy patches: sparse, and more common on the flat ground near the town.
        let bare = smoothstep(
            0.66,
            0.8,
            fbm(x * 0.09 + 13.0, z * 0.09 - 7.0, seed + 5.0, 3, 0.0),
        ) * (1.0 - smoothstep(2.0, 8.0, h));
        lerp(*out, p.dirt, bare * 0.85, out);
        lawn *= 1.0 - bare;
        // Farmland: each field its crop's colour as seen from afar, only well inside a field.
        if let Some(field) = self.field_point(x, z) {
            let clear = smoothstep(FIELD_CLEAR, FIELD_CLEAR + 2.0, l.distance_to_town(x, z))
                * road.map_or(1.0, |r| {
                    smoothstep(
                        r.width / 2.0 + FIELD_CLEAR + 1.0,
                        r.width / 2.0 + FIELD_CLEAR + 3.0,
                        r.dist,
                    )
                });
            let crop = if field.farmed {
                p.crops[crop_index(field.crop)]
            } else {
                None
            };
            if let Some(crop) = crop {
                lerp(
                    *out,
                    crop,
                    smoothstep(MARGIN + 2.0, MARGIN + 4.0, field.edge) * 0.95 * clear,
                    out,
                );
                lawn *= 1.0 - smoothstep(MARGIN - 0.5, MARGIN + 0.5, field.edge) * clear;
            }
            // No lawn in a hedge, its ground the hedge's shade.
            let hedge =
                (1.0 - smoothstep(HEDGE_WIDTH / 2.0, HEDGE_WIDTH / 2.0 + 2.0, field.hedge)) * clear;
            lerp(*out, p.hedge, hedge * 0.5, out);
            lawn *= 1.0 - hedge;
        }
        // Mountains: bare rock above the trees and on steep faces, snow on the tops.
        let top = l.peaks();
        if top != 0.0 {
            let steep = libm::hypot(l.height_at(x + 1.5, z) - h, l.height_at(x, z + 1.5) - h) / 1.5;
            let line = l.tree_top();
            lerp(
                *out,
                p.alpine,
                smoothstep(line * 0.8, line * 1.25, h + fine * 6.0) * 0.8,
                out,
            );
            let [rock, snow] = if l.relief.is_some() {
                RELIEF_ROCK_SNOW
            } else {
                ROCK_SNOW
            };
            let rocky = smoothstep(top * rock[0], top * rock[1], h + fine * 12.0)
                .max(smoothstep(0.7, 1.2, steep) * smoothstep(8.0, 18.0, h))
                * 0.92;
            lerp(*out, p.rock, rocky, out);
            let snowy = smoothstep(top * snow[0], top * snow[1], h + patch * 20.0)
                * (1.0 - smoothstep(1.5, 2.6, steep) * 0.5);
            lerp(*out, p.snow, snowy, out);
            lawn *= (1.0 - rocky) * (1.0 - snowy);
        }
        // A worn verge of dirt and gravel along the roads (no grass on them, nor leaning over their edge).
        if let Some(road) = road {
            let verge = 1.0 - smoothstep(road.width / 2.0, road.width / 2.0 + 2.2, road.dist);
            lerp(*out, p.dirt, 0.45 * verge, out);
            lawn *= 1.0 - verge;
            if road.dist < road.width / 2.0 + LAWN_CLEAR {
                lawn = 0.0;
            }
        }
        // The side roads joining the streets' ends, flat on the apron.
        if l.roads.on_link(x, z, LAWN_CLEAR) {
            lawn = 0.0;
        }
        // Sand along the water, darker where it is wet.
        let e = l.water_edge(x, z);
        let beach = l.beach;
        if e > -beach {
            let sandy = smoothstep(-beach, -beach * 0.45, e);
            lerp(*out, if e > -1.5 { p.wet_sand } else { p.sand }, sandy, out);
            lawn *= 1.0 - sandy;
        }
        lawn
    }

    /// A big world's farmland for the ground's colour maps (see `Farmland`). None: no farmland.
    pub fn farmland(&self) -> Option<Farmland<'_>> {
        let zones = self.l.zones()?;
        if !zones.has(ZoneKind::Fields) {
            return None;
        }
        let pw = self.pw.as_ref()?;
        let bx = zones.extent(ZoneKind::Fields)?;
        // (A field farmed reaches past the zones' edge by up to half of it.)
        let pad = pw.grid.size * 1.2;
        let reach = [bx[0] - pad, bx[1] - pad, bx[2] + pad, bx[3] + pad];
        let fields = pw.fields(&reach);
        let mut h: i32 = 0x811c9dc5u32 as i32;
        for f in &fields {
            let cut = pw.cut(f).map_or(0, |c| c.key);
            h = js::imul(
                js::imul(
                    js::imul(h ^ f.row as i32, 16_777_619) ^ f.col as i32,
                    16_777_619,
                ) ^ cut as i32,
                16_777_619,
            );
        }
        Some(Farmland {
            bx: reach,
            key: format!("{}:{}", fields.len(), h as u32),
            pw,
        })
    }
}
