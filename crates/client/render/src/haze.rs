//! The land's haze at its edge (RUST-PLAN.md 8.3 R-16; render-plan/inventory/lighting.md 7; today's pc/landHaze.ts and
//! `PlayCanvasRenderer.hazeWorld`): the veil laid over the landscape's last `VEIL_FADE` m (the frame block's
//! `Outdoor::veil`, read by every lit surface: `wgsl/fog.wgsl` `veiled`) and the curtain closing the landscape's cut
//! edge in the dome's colour behind it (`wgsl/sky.wgsl` `land_haze`, drawn after the dome: `sky::Outdoor`).
//!
//! The menus' town shows both by the camera's distance (`show`, `hold` with the curtain always; P4's menus call them);
//! the game's view only while the cut edge is in the picture from an eye past the landscape (`world`): from over the
//! landscape, as the play camera always is, nothing is worked out, drawn or told.

use crate::device::{Gpu, wgpu};
use crate::gpu::meshes::Vertex;
use crate::lot::Lot;
use crate::pipelines::{self, Pass, Set};
use crate::units::OutdoorBlock;
use client_base::noise::smoothstep;
use client_scene::land_veil::{
    VEIL_EDGE, VEIL_NEAR, VeilBox, VeilRect, curtain, cut_in_view, veil_at, veil_rect,
};
use client_scene::nature::WATER_Y;

/// The camera's distance (m) the menus' veil fades in over.
const SHOW_FROM: f64 = 650.0;
const SHOW_FULL: f64 = 1050.0;

/// The veil and the curtain round one landscape (see the file's comment).
#[derive(Default)]
pub struct LandHaze {
    key: String,
    box_: Option<VeilBox>,
    rect: Option<VeilRect>,
    /// The veil's strength as shown (`show`, `hold`; None: none), and whether the curtain is drawn with it at 0 too.
    shown: Option<f64>,
    always: bool,
    /// The curtain's samples' tops, then their feet (game space), and its triangles.
    pub positions: Vec<f32>,
    indices: Vec<u32>,
    /// The curtain to upload (`upload`), and the lot's datum it was last uploaded under (a datum moved uploads it again).
    made: bool,
    datum: Option<f64>,
    /// `world`: the haze is shown round the game's land now.
    world_shown: bool,
}

impl LandHaze {
    /// The veil and the curtain round the landscape `b` (m, its ring included) over the land `height` has; made again
    /// only for another box or another land (`key`). Whether they were.
    pub fn set(&mut self, b: VeilBox, height: &dyn Fn(f64, f64) -> f64, key: &str) -> bool {
        let full = format!("{},{},{},{}|{key}", b.x0, b.z0, b.x1, b.z1);
        if full == self.key {
            return false;
        }
        self.key = full;
        self.box_ = Some(b);
        self.rect = Some(veil_rect(&b));
        (self.positions, self.indices) = curtain(&b, height, WATER_Y);
        self.made = true;
        true
    }

    /// The curtain drawn now.
    pub fn curtain_on(&self) -> bool {
        !self.indices.is_empty()
            && match self.shown {
                Some(k) => k > 0.0 || self.always,
                None => false,
            }
    }

    /// The menus' land seen from `radius` m out (None: the game's view, neither), the eye at (`ex`, `ez`): the veil
    /// fades in from `SHOW_FROM`, and as the eye goes out over the veil, as thick as it is under it; the curtain drawn.
    pub fn show(&mut self, radius: Option<f64>, ex: f64, ez: f64, b: &mut OutdoorBlock) {
        let Some(radius) = radius else {
            return self.hold(None, false, b);
        };
        let under = match &self.rect {
            Some(r) if ex.is_finite() && ez.is_finite() => veil_at(r, ex, ez, f64::INFINITY),
            _ => 0.0,
        };
        self.hold(
            Some(smoothstep(SHOW_FROM, SHOW_FULL, radius).max(under)),
            true,
            b,
        );
    }

    /// The veil at `k` (0..1) and the curtain drawn with it (`curtain`: always, as the menus' town has it; else while
    /// `k` is over 0, as the game's has it), or neither (None), told to the frame block.
    pub fn hold(&mut self, k: Option<f64>, curtain: bool, b: &mut OutdoorBlock) {
        self.shown = k;
        self.always = curtain;
        let strength = if self.rect.is_some() {
            k.unwrap_or(0.0).max(0.0)
        } else {
            0.0
        };
        let r = self.rect.unwrap_or(VeilRect {
            cx: 0.0,
            cz: 0.0,
            hx: 0.0,
            hz: 0.0,
            fade: 1.0,
        });
        // (While the curtain is drawn, the land's last metres before it whole in the veil at any strength.)
        let edge = if self.curtain_on() {
            VEIL_EDGE.min(r.fade)
        } else {
            0.0
        };
        let f = |v: f64| v as f32;
        b.set_veil(
            [f(r.cx), f(r.cz)],
            [f(r.hx), f(r.hz)],
            f(r.fade),
            f(strength),
            f(VEIL_NEAR),
            f(edge),
        );
    }

    /// The game's landscape `b` round its land: shown, as the menus' are, while its cut edge is in the picture of
    /// an eye at (`ex`, `ey`, `ez`; game space, its height the land's) looking along `alpha`, `beta` (`fov`, `aspect`)
    /// past the landscape (`cut_in_view`); made for the land `height` has (`key`). With the eye over the landscape
    /// nothing is worked out. Whether the frame block changed.
    #[allow(clippy::too_many_arguments)]
    pub fn world(
        &mut self,
        bx: VeilBox,
        height: &dyn Fn(f64, f64) -> f64,
        key: &str,
        [ex, ey, ez]: [f64; 3],
        (alpha, beta): (f64, f64),
        (fov, aspect): (f64, f64),
        b: &mut OutdoorBlock,
    ) -> bool {
        if ex >= bx.x0 && ex <= bx.x1 && ez >= bx.z0 && ez <= bx.z1 {
            let was = std::mem::take(&mut self.world_shown);
            if was {
                self.hold(Some(0.0), false, b);
            }
            return was;
        }
        self.set(bx, height, key);
        let k = cut_in_view(&bx, &self.positions, ex, ey, ez, alpha, beta, fov, aspect);
        let told = k > 0.0 || self.world_shown;
        if told {
            self.hold(Some(k), false, b);
        }
        self.world_shown = k > 0.0;
        told
    }

    /// The curtain as made (`set`) put on `lot`'s GPU (its heights lowered by the lot's `datum`), and whether it is
    /// drawn now.
    pub fn upload(&mut self, lot: &mut Lot, gpu: &Gpu, set: &Set, datum: f64) {
        let moved = self.datum.is_some_and(|d| d != datum);
        if std::mem::take(&mut self.made) || moved {
            self.datum = Some(datum);
            lot.outdoor_draws.curtain = None;
            let pipeline = pipelines::find("land_haze", Pass::Main).map(|r| set.render(r));
            if let (Some(p), false) = (pipeline, self.indices.is_empty()) {
                let vertices: Vec<Vertex> = self
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|p| Vertex {
                        position: [p[0], p[1] - datum as f32, p[2]],
                        ..Vertex::default()
                    })
                    .collect();
                let buffer = |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| {
                    let b = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size: bytes.len() as u64,
                        usage: usage | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    gpu.queue.write_buffer(&b, 0, bytes);
                    b
                };
                let v = buffer(
                    "curtain vertices",
                    bytemuck::cast_slice(&vertices),
                    wgpu::BufferUsages::VERTEX,
                );
                let i = buffer(
                    "curtain indices",
                    bytemuck::cast_slice(&self.indices),
                    wgpu::BufferUsages::INDEX,
                );
                lot.outdoor_draws.curtain = Some((p, v, i, self.indices.len() as u32));
            }
        }
        let on = self.curtain_on();
        if lot.outdoor_draws.curtain_on != on {
            lot.outdoor_draws.curtain_on = on;
            lot.touch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_() -> VeilBox {
        VeilBox {
            x0: -200.0,
            z0: -200.0,
            x1: 1000.0,
            z1: 800.0,
        }
    }

    /// The menus' haze: none close in, whole far out, the curtain always drawn; the game's view: neither.
    #[test]
    fn the_menus_veil_fades_in_with_distance() {
        let mut h = LandHaze::default();
        let mut b = OutdoorBlock::default();
        assert!(h.set(box_(), &|_, _| 3.0, "a"));
        assert!(!h.set(box_(), &|_, _| 3.0, "a"), "the same land: kept");
        assert_eq!(h.positions.len() % 6, 0);
        h.show(Some(300.0), 400.0, 300.0, &mut b);
        assert_eq!(b.veil_fade[1], 0.0);
        assert!(h.curtain_on(), "the menus' curtain is always drawn");
        assert_eq!(b.veil_fade[3], VEIL_EDGE as f32);
        assert_eq!(b.veil, [400.0, 300.0, 360.0, 260.0]);
        h.show(Some(2000.0), 400.0, 300.0, &mut b);
        assert_eq!(b.veil_fade[1], 1.0);
        // The eye out over the band: as thick as the veil under it.
        h.show(Some(300.0), 990.0, 300.0, &mut b);
        assert!(b.veil_fade[1] > 0.9, "{}", b.veil_fade[1]);
        h.show(None, 0.0, 0.0, &mut b);
        assert!(!h.curtain_on());
        assert_eq!((b.veil_fade[1], b.veil_fade[3]), (0.0, 0.0));
    }

    /// The game's land: from over it nothing; from past its corner looking back at it, shown, and gone again.
    #[test]
    fn the_games_haze_only_with_its_cut_edge_in_view() {
        let mut h = LandHaze::default();
        let mut b = OutdoorBlock::default();
        let fov = (0.8, 16.0 / 9.0);
        assert!(!h.world(
            box_(),
            &|_, _| 3.0,
            "a",
            [400.0, 30.0, 300.0],
            (0.5, 0.9),
            fov,
            &mut b
        ));
        assert!(h.positions.is_empty(), "nothing made from over the land");
        // Past the corner (1000, 800) looking back at the land (towards -(cos α sin β, cos β, sin α sin β)).
        let at = [1400.0, 600.0, 1200.0];
        let told = h.world(box_(), &|_, _| 3.0, "a", at, (0.785, 1.2), fov, &mut b);
        assert!(
            told && b.veil_fade[1] > 0.0 && h.curtain_on(),
            "{:?}",
            b.veil_fade
        );
        assert!(h.world(
            box_(),
            &|_, _| 3.0,
            "a",
            [400.0, 30.0, 300.0],
            (0.5, 0.9),
            fov,
            &mut b
        ));
        assert!(!h.curtain_on() && b.veil_fade[1] == 0.0);
    }
}
