//! The traffic lights drawn (`pc/signals.ts`; the rule is `movers::Signals`): the model (`model.trafficLight`) and
//! its far version as the street has them on the side core, each lens's glow apart (`glowApart`: the lens's faces
//! again in its glow colour, drawn over the dark lens while its lamp is lit) and the pedestrians' head (its housing,
//! its don't-walk and walk figures), all copies in one region of the lot's side core, placed again when the rule
//! writes them. Casts the sun's map as the street's props (the poles and the housings only).

use crate::assets::model::{self, LoadedFile};
use crate::device::Gpu;
use crate::gpu::instances::flags;
use crate::lot::{Kind, Lot, Part, glow_extra, pieces, wound};
use crate::movers::{Mat, Signals};
use client_base::assets_types::MaterialEntry;
use client_scene::model_entry::ModelEntryX;
use client_scene::model_parts_b::{GlowPiece, glow_data};
use client_scene::street::signals::{SIGNAL_LAMPS, pedestrian_head};

/// The model's key in the manifests.
pub const SIGNAL_MODEL: &str = "model.trafficLight";

/// What is drawn of a head, in the order of `SignalDraw`'s lists: the pole near and far, the red, amber and green
/// glows, the pedestrians' housing, the walk and don't-walk figures.
const LISTS: usize = 8;
/// Which of them stand still where the poles are (written only with the poles) and cast.
const POLES: [bool; LISTS] = [true, true, false, false, false, true, false, false];

/// The lenses' glows (red, amber, green) and the pedestrians' head (housing, don't walk, walk) as parts in material
/// slot `slot` (the street's plain finish: roughness and metal in the vertex alpha).
pub fn signal_parts(
    entry: &ModelEntryX,
    file: &LoadedFile,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    slot: u16,
) -> [Option<Part>; 6] {
    let p = pieces(entry, file, finish);
    let glow = |name: &str| -> Option<Part> {
        let lens = format!("lens_{name}");
        let list: Vec<GlowPiece> = p
            .list
            .iter()
            .filter(|x| file.pieces[x.0].material_name == lens)
            .filter_map(|x| {
                Some(GlowPiece {
                    data: &x.2,
                    color: x.1.as_ref()?.glow.as_deref()?,
                })
            })
            .collect();
        if list.is_empty() {
            return None;
        }
        let data = glow_data(&list);
        Some(Part {
            kind: Kind::Glow,
            vertices: model::vertices(&data, slot),
            indices: data.indices,
            cuts: Vec::new(),
        })
    };
    let geo = |g: &client_scene::geometry::Geo, kind: Kind| -> Option<Part> {
        let vertices = crate::street::vertices(g, slot, true, 1.0);
        let mut indices = g.idx().to_vec();
        wound(&vertices, &mut indices);
        (!indices.is_empty()).then_some(Part {
            kind,
            vertices,
            indices,
            cuts: Vec::new(),
        })
    };
    let head = pedestrian_head();
    [
        glow(SIGNAL_LAMPS[0]),
        glow(SIGNAL_LAMPS[1]),
        glow(SIGNAL_LAMPS[2]),
        geo(&head.housing, Kind::Opaque),
        geo(&head.dont_walk, Kind::Glow),
        geo(&head.walk, Kind::Glow),
    ]
}

/// The heads' copies on the lot's side core (see the file's comment).
#[derive(Default)]
pub struct SignalDraw {
    region: Option<u32>,
    /// Each list's meshes on the side core (None: not up yet).
    meshes: Option<[Vec<(u32, Kind)>; LISTS]>,
    ids: [Vec<u32>; LISTS],
    /// The glows' strength as last written.
    glow: f64,
}

impl SignalDraw {
    /// The side core is a new one: everything goes up again.
    pub fn forget(&mut self) {
        *self = SignalDraw::default();
    }

    /// Whether the meshes are up.
    pub fn ready(&self) -> bool {
        self.meshes.is_some()
    }

    /// The meshes up on `lot`'s side core: the model near and far (`street`'s), the glows and the pedestrians' head
    /// (`signal_parts`).
    pub fn set_meshes(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        (near, far): crate::street::ModelMeshes,
        parts: &[Option<Part>; 6],
    ) {
        let side = lot.side(gpu);
        let mut up = |p: &Option<Part>| -> Vec<(u32, Kind)> {
            p.iter()
                .filter_map(|p| {
                    let mesh = side
                        .meshes
                        .add(gpu, None, &p.vertices, &p.indices, false, true)?;
                    Some((mesh, p.kind))
                })
                .collect()
        };
        let [r, a, g, housing, dont_walk, walk] = parts;
        self.meshes = Some([
            near,
            far,
            up(r),
            up(a),
            up(g),
            up(housing),
            up(walk),
            up(dont_walk),
        ]);
    }

    /// The heads as `signals` last wrote them (`written`: its update wrote them this frame) on `lot`'s side core,
    /// standing on `ground` (game space), the world drawn `datum` lower; the poles casting with `shadows`. True when
    /// the picture changed.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        signals: &Signals,
        written: bool,
        ground: &dyn Fn(f64, f64) -> f64,
        datum: f64,
        shadows: bool,
    ) -> bool {
        let Some(meshes) = &self.meshes else {
            return false;
        };
        let strength = glow_extra(0, signals.glow as f32);
        let retint = (signals.glow - self.glow).abs() > 1e-3;
        if !written && !retint {
            return false;
        }
        self.glow = signals.glow;
        let region = *self
            .region
            .get_or_insert_with(|| lot.side(gpu).draws.add_region([0.0, 0.0, 0.0, 1e6]));
        let d = &signals.draws;
        let lists: [&Vec<Mat>; LISTS] = [
            &d.near,
            &d.far,
            &d.glows[0],
            &d.glows[1],
            &d.glows[2],
            &d.housing,
            &d.walk,
            &d.dont_walk,
        ];
        for k in 0..LISTS {
            let glows = meshes[k].iter().any(|m| m.1 == Kind::Glow);
            if written && (signals.poles_written || !POLES[k]) {
                lot.side_unplace(region, &self.ids[k]);
                // (The rule stands the heads at 0: the ground under each here, the world `datum` lower.)
                let copies: Vec<[f32; 16]> = lists[k]
                    .iter()
                    .map(|m| {
                        let mut m = *m;
                        m[13] += (ground(f64::from(m[12]), f64::from(m[14])) - datum) as f32;
                        m
                    })
                    .collect();
                let cast = if shadows && POLES[k] {
                    flags::CASTS_SUN
                } else {
                    0
                };
                self.ids[k] = lot.side_place(
                    gpu,
                    region,
                    &meshes[k],
                    &copies,
                    flags::SHOWN | flags::NO_LAMPS | cast,
                );
            } else if !(retint && glows) {
                continue;
            }
            if glows {
                lot.side_tint(&self.ids[k], u32::MAX, strength);
            }
        }
        true
    }
}
