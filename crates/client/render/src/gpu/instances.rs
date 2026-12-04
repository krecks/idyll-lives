//! The instances (RUST-PLAN.md 2.2 "Instances"): one storage buffer of 64-byte rows (a 3×4 transform, colour,
//! extra, mesh, flags). The CPU keeps the copy and uploads dirty ranges. A thing not shown has its hidden bit set;
//! its matrix stays.

use super::table::Table;
use bytemuck::{Pod, Zeroable};

/// The flags the cull reads (bits 0 to 7). Bits 8 and up are the shading packages' (dig, no lamps, storey, cut).
pub mod flags {
    /// Not drawn in any view.
    pub const HIDDEN: u32 = 1;
    /// In the sun's shadow maps.
    pub const CASTS_SUN: u32 = 1 << 1;
    /// In the lamps' shadow layers.
    pub const CASTS_LAMP: u32 = 1 << 2;
    /// Moves (the sun's movers pass; left out of the still map).
    pub const MOVER: u32 = 1 << 3;
    /// Drawn by the cameras (a thing that only casts a shadow has it off).
    pub const SHOWN: u32 = 1 << 4;
    /// The transform turns and scales evenly without mirroring: its clusters' normal cones hold (set by
    /// `Instances` from the matrix).
    pub const CONE_OK: u32 = 1 << 5;
    /// Its pipeline draws both faces: its clusters are never left out for facing away.
    pub const BOTH_FACES: u32 = 1 << 6;
    /// Its colour tints only where the vertex colour is white (a parked car's paint; `wgsl/surface.wgsl`).
    pub const TINT_WHITE: u32 = 1 << 7;
    /// Kept out of the lamps (the landscape, the street: `wgsl/lamps.wgsl`; today's `excludeFromLights`).
    pub const NO_LAMPS: u32 = 1 << 10;
    /// Drawn for the cameras by a run of its mesh that holds it (a street column: `street::Cut`), which casts
    /// nothing: the cameras and the lamps leave it out, the sun's map keeps it, so the map and its fit stand.
    pub const IN_RUN: u32 = 1 << 13;
    /// Drawn for the cameras by the town's parts (`street::TownParts`), which cast nothing: likewise.
    pub const IN_TOWN: u32 = 1 << 14;
    /// What the cameras and the lamps leave out.
    pub const CASTS_ONLY: u32 = IN_RUN | IN_TOWN;
    /// Drawn by the main camera only in the menus' town (the street's ground laid flat as the TS's overview lays it).
    pub const MENUS: u32 = 1 << 11;
    /// Drawn by the main camera only out of the menus' town (that ground laid on the land, as the game draws it).
    pub const GAME: u32 = 1 << 15;
}

/// An instance's row (`Instance` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct InstanceRow {
    /// The transform's three rows (model → game space): `rows[r]` is `(m[r][0], m[r][1], m[r][2], t[r])`.
    pub rows: [[f32; 4]; 3],
    pub colour: u32,
    /// What the instance's surface needs: an atlas tile, a resident's row, a pane set, a gate angle.
    pub extra: u32,
    /// The nearest mesh of its LOD chain.
    pub mesh: u32,
    pub flags: u32,
}

impl InstanceRow {
    /// A row at `rows` with `flags` (`CONE_OK` is worked out).
    pub fn new(rows: [[f32; 4]; 3], mesh: u32, flags: u32) -> InstanceRow {
        InstanceRow {
            rows,
            colour: u32::MAX,
            extra: 0,
            mesh,
            flags: cone_flag(&rows, flags),
        }
    }

    /// The rows of a column-major 4×4 matrix (16 floats, translation at 12, 13, 14: the game's layout).
    pub fn rows_of(m: &[f32; 16]) -> [[f32; 4]; 3] {
        [
            [m[0], m[4], m[8], m[12]],
            [m[1], m[5], m[9], m[13]],
            [m[2], m[6], m[10], m[14]],
        ]
    }

    /// The largest scale along an axis (a sphere's radius grows by it), squared.
    pub fn scale2(&self) -> f32 {
        let r = &self.rows;
        let col = |k: usize| r[0][k] * r[0][k] + r[1][k] * r[1][k] + r[2][k] * r[2][k];
        col(0).max(col(1)).max(col(2))
    }

    /// A model-space point in game space.
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        let r = &self.rows;
        std::array::from_fn(|k| r[k][0] * p[0] + r[k][1] * p[1] + r[k][2] * p[2] + r[k][3])
    }

    /// A model-space direction turned and scaled.
    pub fn direction(&self, d: [f32; 3]) -> [f32; 3] {
        let r = &self.rows;
        std::array::from_fn(|k| r[k][0] * d[0] + r[k][1] * d[1] + r[k][2] * d[2])
    }
}

/// `flags` with `CONE_OK` set when the transform's axes are square to each other, equally long and not mirrored.
fn cone_flag(r: &[[f32; 4]; 3], flags: u32) -> u32 {
    let col = |k: usize| [r[0][k], r[1][k], r[2][k]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (x, y, z) = (col(0), col(1), col(2));
    let (xx, yy, zz) = (dot(x, x), dot(y, y), dot(z, z));
    let even = (xx - yy).abs() <= 1e-3 * xx && (xx - zz).abs() <= 1e-3 * xx;
    let square = dot(x, y).abs() <= 1e-3 * xx
        && dot(x, z).abs() <= 1e-3 * xx
        && dot(y, z).abs() <= 1e-3 * xx;
    let det = x[0] * (y[1] * z[2] - y[2] * z[1]) - x[1] * (y[0] * z[2] - y[2] * z[0])
        + x[2] * (y[0] * z[1] - y[1] * z[0]);
    if even && square && det > 0.0 {
        flags | flags::CONE_OK
    } else {
        flags & !flags::CONE_OK
    }
}

pub struct Instances {
    pub table: Table<InstanceRow>,
    /// Each instance's flags alone, a word a row (`cull.wgsl` `flag_rows`): the cull looks at an instance's 64-byte
    /// row only once its flags let it into the view (most of a landscape's rows are hidden: woods past the reach,
    /// every tree's card). Kept by `mirror`.
    pub flags: Table<u32>,
    free: Vec<u32>,
    /// The instances hidden or shown since `Core::upload` last took them (`Draws::shown_changed`).
    pub flips: Vec<u32>,
    /// The instances out of sight whatever their owners say (`set_veiled`: a storey above the one in view), each
    /// with what its owner last said (`set_hidden`), kept for when the veil lifts.
    veiled: std::collections::HashMap<u32, bool>,
}

impl Instances {
    pub fn new(device: &wgpu::Device, capacity: u32) -> Instances {
        Instances {
            table: Table::new(device, "instances", capacity, wgpu::BufferUsages::empty()),
            flags: Table::new(
                device,
                "instance flags",
                capacity,
                wgpu::BufferUsages::empty(),
            ),
            free: Vec::new(),
            flips: Vec::new(),
            veiled: Default::default(),
        }
    }

    /// The flags of the rows written since the last upload into `flags` (before `table` is flushed).
    pub fn mirror(&mut self) {
        self.flags.resize(self.table.len());
        for r in self.table.dirty() {
            for i in r.start..r.end.min(self.table.len()) {
                let f = self.table.rows[i as usize].flags;
                if self.flags.rows[i as usize] != f {
                    self.flags.set(i, f);
                }
            }
        }
    }

    /// A new instance; its id (a freed one's id is used again).
    pub fn add(&mut self, row: InstanceRow) -> u32 {
        match self.free.pop() {
            Some(id) => {
                self.table.set(id, row);
                id
            }
            None => self.table.push(row),
        }
    }

    /// The instance is gone (taken out of its region first: `Draws::unplace`).
    pub fn remove(&mut self, id: u32) {
        self.veiled.remove(&id);
        self.table.set(
            id,
            InstanceRow {
                flags: flags::HIDDEN,
                ..InstanceRow::default()
            },
        );
        self.free.push(id);
    }

    pub fn get(&self, id: u32) -> &InstanceRow {
        &self.table.rows[id as usize]
    }

    pub fn set_transform(&mut self, id: u32, rows: [[f32; 4]; 3]) {
        let row = self.table.edit(id);
        row.rows = rows;
        row.flags = cone_flag(&rows, row.flags);
    }

    pub fn set_hidden(&mut self, id: u32, hidden: bool) {
        if let Some(own) = self.veiled.get_mut(&id) {
            *own = hidden;
            return;
        }
        self.hide(id, hidden);
    }

    /// Instance `id` out of sight whatever `set_hidden` says of it (`veiled`), or as it says again.
    pub fn set_veiled(&mut self, id: u32, veiled: bool) {
        if !veiled {
            if let Some(own) = self.veiled.remove(&id) {
                self.hide(id, own);
            }
        } else if !self.veiled.contains_key(&id) {
            self.veiled
                .insert(id, self.get(id).flags & flags::HIDDEN != 0);
            self.hide(id, true);
        }
    }

    /// Flag `bit` of instance `id` set or cleared. Whether it changed.
    pub fn set_flag(&mut self, id: u32, bit: u32, on: bool) -> bool {
        let was = self.get(id).flags;
        let flags = if on { was | bit } else { was & !bit };
        if flags != was {
            self.table.edit(id).flags = flags;
        }
        flags != was
    }

    fn hide(&mut self, id: u32, hidden: bool) {
        let was = self.get(id).flags;
        let flags = if hidden {
            was | flags::HIDDEN
        } else {
            was & !flags::HIDDEN
        };
        if flags != was {
            self.table.edit(id).flags = flags;
            self.flips.push(id);
        }
    }

    pub fn set_colour(&mut self, id: u32, colour: u32) {
        self.table.edit(id).colour = colour;
    }

    pub fn set_extra(&mut self, id: u32, extra: u32) {
        self.table.edit(id).extra = extra;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_64_bytes_and_cones_hold_only_for_even_unmirrored_transforms() {
        assert_eq!(std::mem::size_of::<InstanceRow>(), 64);
        let turn = [
            [0.0, 0.0, 2.0, 5.0],
            [0.0, 2.0, 0.0, 1.0],
            [-2.0, 0.0, 0.0, 3.0],
        ];
        let row = InstanceRow::new(turn, 7, flags::SHOWN);
        assert_eq!(row.flags, flags::SHOWN | flags::CONE_OK);
        assert_eq!(row.scale2(), 4.0);
        assert_eq!(row.point([1.0, 1.0, 1.0]), [7.0, 3.0, 1.0]);
        let mut stretched = turn;
        stretched[1][1] = 3.0;
        assert_eq!(InstanceRow::new(stretched, 7, 0).flags, 0);
        let mut mirrored = turn;
        mirrored[1][1] = -2.0;
        assert_eq!(InstanceRow::new(mirrored, 7, flags::CONE_OK).flags, 0);
    }
}
