//! The rows drawn: the seated share and the sway texels of a row, quilts, part meshes and their instance rows
//! (residents.ts `writeSit`, `writeSway`, `writeBlanket`, `addQuilt`, `partMesh`, `setInstances`, `faceDetail`).

use super::frame::LIE;
use super::*;
use crate::char_layout::SWAY_TEXEL;
use crate::char_sway::{SWAY, sway_reset, sway_step};
use crate::characters::actions::is_lying;
use crate::characters::blanket::{BLANKET_WIDTH, quilt_geometry, quilt_tint};
use crate::characters::measure::Lying;
use crate::characters::parts::{
    LOD_FAR_PX, LOD_HEIGHT_PX, LOD_NEAR_PX, POSE_FAR_PX, POSE_NEAR_PX, detail_of, shell_bit,
};
use crate::characters::pose::rotate;
use crate::characters::rig::lie_centre;
use crate::characters::seats::{
    self as S, BLANKET_MEET, LIE_CENTRE, QUILT_COLOUR, SIT_FLEX, SIT_FROM,
};
use crate::characters::view::RowChange;
use client_base::noise::{clamp, smooth};

impl<V: ResidentView> Characters<V> {
    /// How far Sim `i`'s thighs are turned forward from its hips, from its skinning matrices just written: appearance
    /// texel 4 b, how much of the shells' seated corrective it wears.
    pub(crate) fn write_sit(&mut self, set: &CharacterSet, rig: &SimRig, i: usize) {
        let d = &mut self.data;
        let row = i * self.width * 4;
        let p = row + self.b.pelvis * BONE_FLOATS;
        let g = |k: usize| f64::from(d[k]);
        let mut flex = 0.0;
        for thigh in [self.b.thigh_l, self.b.thigh_r] {
            let o = row + thigh * BONE_FLOATS;
            let y = -(g(p + 1) * g(o + 1) + g(p + 5) * g(o + 5) + g(p + 9) * g(o + 9));
            let z = -(g(p + 2) * g(o + 1) + g(p + 6) * g(o + 5) + g(p + 10) * g(o + 9));
            flex += z.atan2(-y).max(0.0);
        }
        d[row + set.bones.len() * BONE_FLOATS + 18] =
            (clamp((flex / 2.0 - SIT_FROM) / (SIT_FLEX - SIT_FROM), 0.0, 1.0) * rig.size) as f32;
    }

    /// Sim `i`'s hair and hems lagging behind its head and hips as just posed: the two lag texels of its row, stepped
    /// by `dt`; none far off, lying or (the hems) seated; `fresh` starts both at rest.
    pub(crate) fn write_sway(
        &mut self,
        set: &CharacterSet,
        rig: &SimRig,
        i: usize,
        dt: f64,
        fresh: bool,
    ) {
        let at = i * self.width * 4 + set.bones.len() * BONE_FLOATS;
        let hair = at + SWAY_TEXEL.hair * 4;
        let hem = at + SWAY_TEXEL.hem * 4;
        let o = i * 2 * SWAY_FLOATS;
        let pelvis = self.b.pelvis;
        let mut shoulders = 0.0;
        let mut hips = SWAY.hem_below * rig.size;
        let mut b = self.b.neck_01 as i32;
        while b >= 0 {
            shoulders += f64::from(rig.body.rest_t[b as usize * 3 + 1]);
            b = set.parents[b as usize];
        }
        let mut b = pelvis as i32;
        while b >= 0 {
            hips += f64::from(rig.body.rest_t[b as usize * 3 + 1]);
            b = set.parents[b as usize];
        }
        self.data[hair + 3] = shoulders as f32;
        self.data[hem + 3] = hips as f32;
        let none = !self.swaying || (self.pose_far[i] == 1 && !self.every_frame);
        if fresh || none {
            sway_reset(&mut self.sway, o);
            sway_reset(&mut self.sway, o + SWAY_FLOATS);
            if none {
                self.data[hair..hair + 3].fill(0.0);
                self.data[hem..hem + 3].fill(0.0);
                return;
            }
        }
        let size = rig.scale * rig.size;
        let sat = clamp(f64::from(self.data[at + 18]) / rig.size.max(1e-3), 0.0, 1.0);
        for n in 0..2 {
            let b = if n == 0 { set.head } else { pelvis };
            let from = if n == 0 { SWAY.hair_at } else { SWAY.hem_at };
            let q = &self.scratch.world_q;
            let t = &self.scratch.world_t;
            let (qx, qy, qz, qw) = (
                f64::from(q[b * 4]),
                f64::from(q[b * 4 + 1]),
                f64::from(q[b * 4 + 2]),
                f64::from(q[b * 4 + 3]),
            );
            rotate(
                qx,
                qy,
                qz,
                qw,
                from[0] * size,
                from[1] * size,
                from[2] * size,
                &mut self.sway_at,
                0,
            );
            let up = clamp(
                (1.0 - 2.0 * (qx * qx + qz * qz) - SWAY.upright[0])
                    / (SWAY.upright[1] - SWAY.upright[0]),
                0.0,
                1.0,
            );
            let k = smooth(up) * size * if n == 0 { 1.0 } else { 1.0 - sat };
            let (ax, ay, az) = (
                f64::from(t[b * 3]) + f64::from(self.sway_at[0]),
                f64::from(t[b * 3 + 1]) + f64::from(self.sway_at[1]),
                f64::from(t[b * 3 + 2]) + f64::from(self.sway_at[2]),
            );
            sway_step(
                &mut self.sway,
                o + n * SWAY_FLOATS,
                ax,
                ay,
                az,
                dt,
                if n == 0 { &SWAY.hair } else { &SWAY.hem },
                k,
                &mut self.data,
                if n == 0 { hair } else { hem },
            );
        }
    }

    /// Blanket over a Sim asleep in a bed: fitted to the slot and to the bed's foot end, pulled up from the foot end
    /// once they lie flat (and pushed back down as they get up); packed afresh each frame into its quilt's rows.
    pub(crate) fn write_blanket(
        &mut self,
        rig: &mut SimRig,
        i: usize,
        pose: f64,
        dt: f64,
        fresh: bool,
    ) {
        let curl = if rig.cur.key == "lieCurl" { CURL } else { "" };
        let find = |bl: &Vec<(String, Blanket<V::Quilt>)>, name: &str| {
            bl.iter().position(|(k, _)| {
                k.len() == name.len() + curl.len() && k.starts_with(name) && k.ends_with(curl)
            })
        };
        let own = find(&self.blankets, &rig.body.name);
        let Some(at) = own.or_else(|| find(&self.blankets, &rig.body.family)) else {
            return;
        };
        let Some(bed) = rig.bed.clone() else {
            rig.cover = if fresh {
                0.0
            } else {
                clamp(rig.cover - dt * 3.0, 0.0, 1.0)
            };
            return;
        };
        let flat = rig.w > 0.97 || rig.cover > 0.0;
        let under = pose == LIE
            && is_lying(&rig.cur.key)
            && flat
            && self.blanket_beds.contains(&bed.def.as_str())
            && (if rig.tag_known {
                rig.tag == "sleep" || rig.tag == "nap"
            } else {
                true
            });
        rig.cover = if fresh {
            if under { 1.0 } else { 0.0 }
        } else {
            clamp(
                rig.cover + if under { dt * 2.0 } else { -dt * 3.0 },
                0.0,
                1.0,
            )
        };
        if rig.cover <= 0.0 {
            return;
        }
        let tint_hex: &str = match &bed.quilt {
            Some(q) => q
                .colour
                .as_deref()
                .or_else(|| self.bedding_colours.get(&q.key).and_then(|c| c.as_deref()))
                .unwrap_or(QUILT_COLOUR),
            None => QUILT_COLOUR,
        };
        let blanket = &mut self.blankets[at].1;
        let d = blanket.drawn;
        blanket.drawn += 1;
        let o = d * 16;
        let s = rig.scale;
        let fx = rig.yaw.sin();
        let fz = rig.yaw.cos();
        let x = if rig.from_bed { rig.lie_x } else { rig.x };
        let z = if rig.from_bed { rig.lie_z } else { rig.z };
        let across = fz.abs() * (bed.max_x - bed.min_x) + fx.abs() * (bed.max_z - bed.min_z);
        let wide = across >= 1.8;
        let bdef = S::beds().get(&bed.def);
        let tuck = bdef.and_then(|b| b.tuck.as_ref());
        let slot = match tuck {
            Some(t) => t[0],
            None if wide => across / 2.0 + BLANKET_MEET * 2.0,
            None => (across - 0.08).min(1.0),
        };
        let sgn = |v: f64| {
            if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        };
        let side = if wide {
            sgn((x - bed.cx) * fz - (z - bed.cz) * fx) * BLANKET_MEET
        } else {
            0.0
        };
        let tx = if fx > 1e-3 {
            (bed.max_x - x) / fx
        } else if fx < -1e-3 {
            (bed.min_x - x) / fx
        } else {
            f64::INFINITY
        };
        let tz = if fz > 1e-3 {
            (bed.max_z - z) / fz
        } else if fz < -1e-3 {
            (bed.min_z - z) / fz
        } else {
            f64::INFINITY
        };
        let foot = tx.min(tz) - bdef.and_then(|b| b.foot).unwrap_or(0.05);
        let zs = if own.is_some() { s } else { s * rig.size };
        let z0 = lie_centre(rig) - LIE_CENTRE * zs + rig.bed_fwd;
        blanket.ext[d * 2] = clamp(
            (foot - z0) / zs - blanket.foot_z,
            if tuck.is_some() { -0.3 } else { -0.22 },
            1.2,
        ) as f32;
        let c = smooth(rig.cover);
        blanket.ext[d * 2 + 1] = (if c >= 1.0 {
            -9.0
        } else {
            blanket.foot_z - (blanket.foot_z - blanket.top_z + 0.02) * c
        }) as f32;
        let sx = (slot / BLANKET_WIDTH) * (0.9 + 0.1 * c);
        quilt_tint(tint_hex, &mut blanket.tint, d * 3);
        let lift = (i % 2) as f64 * 0.004;
        let m = &mut blanket.matrices;
        let vals = [
            fz * sx,
            0.0,
            -fx * sx,
            0.0,
            0.0,
            zs,
            0.0,
            0.0,
            fx * zs,
            0.0,
            fz * zs,
            0.0,
        ];
        for (k, v) in vals.into_iter().enumerate() {
            m[o + k] = v as f32;
        }
        let r = (f64::from(bed.rot) * std::f64::consts::PI) / 2.0;
        let right = tuck.map_or(0.0, |t| t[1]);
        m[o + 12] = (x - fz * side + fx * z0 + r.cos() * right) as f32;
        m[o + 13] = (rig.floor_y + rig.bed_h + lift) as f32;
        m[o + 14] = (z + fx * side + fz * z0 - r.sin() * right) as f32;
        m[o + 15] = 1.0;
    }

    /// A body's quilt (`blankets`), draped over its lying pose (`curl`: its curled-up one), every row's instance hidden.
    pub(crate) fn add_quilt(&mut self, body: &BodyData, lying: &Lying, curl: &str) {
        let geometry = if curl.is_empty() {
            quilt_geometry(
                &lying.positions,
                lying.chest_z,
                lying.feet_z,
                crate::characters::blanket::STRETCH,
                crate::characters::blanket::DROP,
                true,
            )
        } else {
            quilt_geometry(
                &lying.positions,
                lying.neck_z + CURL_QUILT.neck,
                lying.feet_z,
                CURL_QUILT.past,
                CURL_QUILT.drop,
                false,
            )
        };
        let matrices = vec![0f32; MAX_CHARACTERS * 16];
        let ext = vec![0f32; MAX_CHARACTERS * 2];
        let tint = vec![0f32; MAX_CHARACTERS * 3];
        let quilt = self.view.create_quilt(
            &format!("simBlanket:{}{curl}", body.name),
            &geometry,
            &matrices,
            &ext,
            &tint,
        );
        let b = Blanket {
            quilt,
            foot_z: geometry.foot_z,
            top_z: geometry.top_z,
            matrices,
            ext,
            tint,
            drawn: 0,
            shown: 0,
            base: body.name == body.family,
            body: body.name.clone(),
        };
        let key = format!("{}{curl}", body.name);
        match self.blankets.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 = b,
            None => self.blankets.push((key, b)),
        }
    }

    /// A bed's bedding: the part `QUILT_PART` names or its "Bedding", in the colour the player gave it, else the file's
    /// own (looked up once per model, `bedding_colours`); None without one.
    pub(crate) fn bedding_of(
        &mut self,
        id: &str,
        model: Option<&str>,
        colors: Option<&client_base::protocol_build::PartColors>,
    ) -> Option<S::Quilt> {
        let entry = match model.and_then(|m| {
            self.assets
                .get(m, client_base::assets_types::AssetType::Model)
        }) {
            Some(client_base::assets_types::AssetEntry::Model(m)) => Some(m.clone()),
            _ => None,
        };
        let part = S::quilt_part(id).map(str::to_string).or_else(|| {
            client_base::assets_types::paint_slots(entry.as_ref())
                .into_iter()
                .find(|s| s.label == "Bedding")
                .map(|s| s.material)
        })?;
        let key = format!("{}#{part}", model.unwrap_or("undefined"));
        let colour = colors.and_then(|c| c.get(&part)).cloned();
        if colour.is_none() && !self.bedding_colours.contains_key(&key) {
            self.bedding_colours.insert(key.clone(), None);
            self.bedding_wanted
                .push((key.clone(), model.map(str::to_string), part.clone()));
        }
        Some(S::Quilt { key, colour })
    }

    /// The index of the mesh of a part of a body in `meshes` (`shadow`: in `shadow_meshes`, its shadow-only copy).
    pub(crate) fn part_mesh(&mut self, body: &BodyData, part: &str, shadow: bool) -> Option<usize> {
        let key = format!("{}:{part}", body.name);
        let list = if shadow {
            &self.shadow_meshes
        } else {
            &self.meshes
        };
        if let Some(at) = list.iter().position(|(k, _)| *k == key) {
            return Some(at);
        }
        if !body.parts.contains(part) {
            return None;
        }
        let mesh = self.view.create_part(body, part, shadow);
        let near = part == "body"
            || part == CLOSE_UP
            || ["body.", "top.", "bottom.", "shoes."]
                .iter()
                .any(|p| part.starts_with(p));
        let range = if shadow {
            Range::Always
        } else if part.starts_with("lod.") {
            Range::Far
        } else if near {
            Range::Near
        } else {
            Range::Always
        };
        let pm = PartMesh {
            mesh,
            enabled: true,
            settings: Vec::new(),
            count: 0,
            all: Vec::new(),
            detail: if shadow { 0.0 } else { detail_of(part) },
            range,
            shell: shell_bit(part),
        };
        let list = if shadow {
            &mut self.shadow_meshes
        } else {
            &mut self.meshes
        };
        list.push((key, pm));
        Some(list.len() - 1)
    }
    pub(crate) fn pm(&self, at: usize, shadow: bool) -> &PartMesh<V::Mesh> {
        if shadow {
            &self.shadow_meshes[at].1
        } else {
            &self.meshes[at].1
        }
    }
    pub(crate) fn pm_mut(&mut self, at: usize, shadow: bool) -> &mut PartMesh<V::Mesh> {
        if shadow {
            &mut self.shadow_meshes[at].1
        } else {
            &mut self.meshes[at].1
        }
    }

    /// Enables or disables a part mesh.
    pub(crate) fn enable_part(&mut self, at: usize, shadow: bool, on: bool) {
        let pm = if shadow {
            &mut self.shadow_meshes[at].1
        } else {
            &mut self.meshes[at].1
        };
        pm.enabled = on;
        self.view.part_enabled(&mut pm.mesh, on);
    }

    /// The Sim rows a part mesh draws now (its key, `<body>:<part>`): one each four numbers of the rows, `count` of
    /// them; None for any other. (The mirrors draw only the residents they show.)
    pub fn rows_of(&self, key: &str) -> Option<(&[f32], usize)> {
        self.meshes
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, pm)| (&pm.settings[..], pm.count))
    }

    /// Draws a part mesh for Sim rows `ids` (instances).
    pub(crate) fn set_instances(&mut self, at: usize, shadow: bool, ids: &[f64]) {
        let mut settings = vec![0f32; ids.len() * 4];
        for (j, &id) in ids.iter().enumerate() {
            settings[j * 4] = id as f32;
            settings[j * 4 + 1] = id as f32;
        }
        self.lists_stale = true;
        let pm = if shadow {
            &mut self.shadow_meshes[at].1
        } else {
            &mut self.meshes[at].1
        };
        pm.all = settings.clone();
        pm.settings = settings;
        pm.count = ids.len();
        // Parts drawn by distance rewrite their rows each frame.
        let per_frame = !(pm.detail == 0.0 && pm.range == Range::Always);
        self.view
            .set_part_rows(&mut pm.mesh, &pm.settings, per_frame);
    }

    /// How big each Sim's face is on screen, and the rows each part draws: only those drawn now, the small face parts
    /// on the faces big enough to show them, the low-detail body or the full one by distance, and not the shells
    /// clothes leave out.
    pub(crate) fn face_detail(&mut self, count: usize) {
        let c = self.cam.map(f64::from);
        // (No camera, or one without perspective: full detail.)
        if !self.has_cam || c[4].is_nan() {
            self.face_px.fill(1e6);
        } else {
            let k = (0.05 * c[3]) / (2.0 * (c[4] / 2.0).tan());
            for i in 0..count {
                let rig = self.sims.get(i).and_then(|r| r.as_deref());
                let Some(rig) = rig.filter(|_| self.visible[i] != 0) else {
                    self.face_px[i] = 0.0;
                    continue;
                };
                if rig.dir.is_some() {
                    self.face_px[i] = 1e6;
                    continue;
                }
                let h = |k: usize| f64::from(self.heads[k]);
                let d = (h(i * 3) - c[0])
                    .hypot(h(i * 3 + 1) - c[1])
                    .hypot(h(i * 3 + 2) - c[2]);
                self.face_px[i] = ((k * rig.scale * rig.head) / d.max(0.05)) as f32;
            }
        }
        let at_lod = if self.has_cam && c[3] > 0.0 {
            LOD_HEIGHT_PX / c[3]
        } else {
            1.0
        };
        let mut cast = false;
        for i in 0..count {
            let mut casts = 0u8;
            if self.visible[i] != 0 {
                let px = f64::from(self.face_px[i]);
                let lod_px = px * at_lod;
                if self.far[i] != 0 && lod_px > LOD_NEAR_PX {
                    self.far[i] = 0;
                } else if self.far[i] == 0 && lod_px < LOD_FAR_PX && self.has_lod {
                    self.far[i] = 1;
                }
                if self.pose_far[i] != 0 && px > POSE_NEAR_PX {
                    self.pose_far[i] = 0;
                } else if self.pose_far[i] == 0 && px < POSE_FAR_PX {
                    self.pose_far[i] = 1;
                }
                casts = u8::from(self.casts_at.as_ref().is_none_or(|t| {
                    t(
                        f64::from(self.posed_at[i * 2]),
                        f64::from(self.posed_at[i * 2 + 1]),
                    )
                }));
            }
            if casts == self.casting[i] {
                continue;
            }
            if casts != 0 {
                self.cast_gained = true;
            }
            self.casting[i] = casts;
            cast = true;
        }
        // Who is drawn changed (or every part's rows were set again): the parts drawn whatever the distance too.
        let mut all = self.lists_stale;
        self.lists_stale = false;
        for i in 0..MAX_CHARACTERS {
            if self.visible[i] == self.listed[i] {
                continue;
            }
            self.listed[i] = self.visible[i];
            all = true;
        }
        for at in 0..self.meshes.len() {
            let pm = &self.meshes[at].1;
            if !pm.enabled || (!all && pm.detail == 0.0 && pm.range == Range::Always) {
                continue;
            }
            let per_frame = pm.detail != 0.0 || pm.range != Range::Always;
            self.list_rows(
                at,
                false,
                if per_frame {
                    RowChange::Rows
                } else {
                    RowChange::New
                },
                true,
                false,
            );
        }
        // The shadow-only copies: who is drawn and may cast, wearing the shells (they keep their rows till any changes).
        if !all && !self.shadows_bare && !cast {
            return;
        }
        self.shadows_bare = false;
        for at in 0..self.shadow_meshes.len() {
            if self.shadow_meshes[at].1.enabled {
                self.list_rows(at, true, RowChange::New, false, true);
            }
        }
    }

    /// The rows of a part's Sims drawn now, written where they changed: those shown, not wearing clothes that leave the
    /// part out, (`by_distance`) with a face big enough for its detail, at its range, and (`cast`) where they may cast.
    fn list_rows(
        &mut self,
        at: usize,
        shadow: bool,
        change: RowChange,
        by_distance: bool,
        cast: bool,
    ) {
        let pm = if shadow {
            &mut self.shadow_meshes[at].1
        } else {
            &mut self.meshes[at].1
        };
        let any_range = pm.range == Range::Always;
        let near = pm.range == Range::Near;
        let mut n = 0;
        let mut changed = false;
        let mut j = 0;
        while j < pm.all.len() {
            let id = pm.all[j] as usize;
            j += 4;
            if self.visible[id] != 1
                || pm.shell & self.bare[id] != 0
                || (cast && self.casting[id] == 0)
            {
                continue;
            }
            if by_distance
                && (!(f64::from(self.face_px[id]) >= pm.detail)
                    || (!any_range && (self.far[id] == 1) == near))
            {
                continue;
            }
            if pm.settings[n * 4] != id as f32 {
                pm.settings[n * 4] = id as f32;
                pm.settings[n * 4 + 1] = id as f32;
                changed = true;
            }
            n += 1;
        }
        if !changed && pm.count == n {
            return;
        }
        pm.count = n;
        self.view.part_rows(&mut pm.mesh, &pm.settings, n, change);
    }
}
