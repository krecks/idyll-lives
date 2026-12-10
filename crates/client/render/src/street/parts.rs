//! A plan's geometry turned into parts: vertices, merged and cut meshes, flags, colours and the town's parts.

use super::*;

pub(super) fn snorm(v: f64) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// `geo`'s vertices in slot `slot`: its vertex colours (or white with `colors` off), their alpha times `alpha`.
pub fn vertices(geo: &Geo, slot: u16, colors: bool, alpha: f64) -> Vec<Vertex> {
    let (p, n, t, c) = (geo.pos(), geo.nor(), geo.uv(), geo.col());
    (0..geo.vertex_count())
        .map(|i| Vertex {
            position: [p[i * 3] as f32, p[i * 3 + 1] as f32, p[i * 3 + 2] as f32],
            normal: [snorm(n[i * 3]), snorm(n[i * 3 + 1]), snorm(n[i * 3 + 2])],
            slot,
            colour: if colors {
                [
                    c[i * 4],
                    c[i * 4 + 1],
                    c[i * 4 + 2],
                    (f64::from(c[i * 4 + 3]) * alpha).round().clamp(0.0, 255.0) as u8,
                ]
            } else {
                [255; 4]
            },
            uv: [t[i * 2] as f32, t[i * 2 + 1] as f32],
        })
        .collect()
}

/// A part of `geo` drawn by `kind` (with its wall-cut stream for the house kinds); None when empty.
pub(super) fn part_of(geo: &Geo, kind: Kind, slot: u16, colors: bool, alpha: f64) -> Option<Part> {
    if geo.empty() {
        return None;
    }
    let vertices = vertices(geo, slot, colors, alpha);
    let mut indices = geo.idx().to_vec();
    crate::lot::wound(&vertices, &mut indices);
    let house = matches!(kind, Kind::House | Kind::HouseGlass | Kind::HouseContact);
    let cuts = if house {
        geo.cut()
            .chunks(4)
            .map(|k| [k[0], k[1], k[2], k[3]])
            .collect()
    } else {
        Vec::new()
    };
    Some(Part {
        kind,
        cuts,
        vertices,
        indices,
    })
}

pub(super) fn part_bytes(p: &Part) -> usize {
    p.vertices.len() * size_of::<Vertex>() + p.indices.len() * 4 + p.cuts.len() * 4
}

/// Parts of one draw name, one after another as one (None: none).
pub(super) fn merge(parts: &[&Part]) -> Option<Part> {
    let first = parts.first()?;
    let mut out = Part {
        kind: first.kind,
        vertices: Vec::with_capacity(parts.iter().map(|p| p.vertices.len()).sum()),
        indices: Vec::with_capacity(parts.iter().map(|p| p.indices.len()).sum()),
        cuts: Vec::new(),
    };
    let cut = parts.iter().any(|p| !p.cuts.is_empty());
    for p in parts {
        let base = out.vertices.len() as u32;
        out.vertices.extend_from_slice(&p.vertices);
        out.indices.extend(p.indices.iter().map(|i| base + i));
        if cut {
            if p.cuts.is_empty() {
                out.cuts
                    .extend(std::iter::repeat_n([0; 4], p.vertices.len()));
            } else {
                out.cuts.extend_from_slice(&p.cuts);
            }
        }
    }
    Some(out)
}

/// `part`'s triangles put in the order of the `CULL_CELL` squares they stand in (a triangle goes where its first
/// corner stands), and each square's run of its indices: none when it is small or all in one square. The cull takes
/// an instance by its mesh's sphere: a group's sidewalks, fences and props as one mesh were drawn whole from anywhere
/// near (P2-PARITY: 0.5 ms of the play view's frame), so a run is a mesh too (`Lot::side_runs`), drawn in the whole
/// one's place from near.
pub(super) fn cut(part: &mut Part) -> Vec<(i32, std::ops::Range<u32>)> {
    if part.vertices.len() < SPLIT_FROM {
        return Vec::new();
    }
    let cell = |v: &Vertex| {
        let at = |c: f32| (c / CULL_CELL).floor() as i32;
        (at(v.position[0]), at(v.position[2]))
    };
    let mut cells: std::collections::BTreeMap<(i32, i32), Vec<u32>> =
        std::collections::BTreeMap::new();
    for t in part.indices.as_chunks::<3>().0 {
        cells
            .entry(cell(&part.vertices[t[0] as usize]))
            .or_default()
            .extend(t);
    }
    if cells.len() < 2 {
        return Vec::new();
    }
    part.indices.clear();
    cells
        .into_iter()
        .map(|((x, _), list)| {
            let first = part.indices.len() as u32;
            part.indices.extend(list);
            (x, first..part.indices.len() as u32)
        })
        .collect()
}

/// The instance flags a draw name asks for.
pub(super) fn name_flags(name: &str) -> u32 {
    let mut f = flags::NO_LAMPS;
    if !name.contains("|shadow") {
        f |= flags::SHOWN;
    }
    if name.contains("|cast") {
        f |= flags::CASTS_SUN;
    }
    if name.starts_with("ground|") {
        // (The ground layers as the lot's own: in its lamps' light.)
        f &= !flags::NO_LAMPS;
    }
    if name.ends_with("|menus") {
        f |= flags::MENUS;
    } else if name.ends_with("|game") {
        f |= flags::GAME;
    }
    f
}

/// An sRGB colour (0..1 a channel, clamped) as an instance's RGBA8.
pub(super) fn rgba8([r, g, b]: [f64; 3]) -> u32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    byte(r) | (byte(g) << 8) | (byte(b) << 16) | (255 << 24)
}

/// What `add_parts` put up: all of it, its glows' and pools' instances, and the cut meshes' (`Cut`).
#[derive(Default)]
pub(super) struct Up {
    pub(super) added: Added,
    pub(super) glows: Vec<u32>,
    pub(super) pools: Vec<u32>,
    pub(super) cut: Cut,
    pub(super) kept: Vec<Kept>,
}

/// A group's opaque mesh as the town's parts take it (`Street::town_parts`): its kind and flags, the mesh and its
/// instances (whole, columns and squares).
pub(super) struct Kept {
    pub(super) kind: Kind,
    pub(super) flags: u32,
    pub(super) mesh: u32,
    pub(super) instances: Vec<u32>,
}

/// The kept meshes' indices on their way back from the GPU, for the town's parts (no copy kept on the CPU): one
/// buffer, each mesh's indices one after another as (kind, flags, base vertex, count, sphere); the instances they
/// stand in for.
pub(super) struct Fetch {
    pub(super) buffer: crate::device::wgpu::Buffer,
    pub(super) ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(super) runs: Vec<(Kind, u32, u32, u32, [f32; 4])>,
    pub(super) covered: Vec<u32>,
}

/// The town's parts on the side core (`Street::town_parts`): a mesh a kind and set of flags over every shown group's
/// opaque meshes' indices (each moved by its mesh's base vertex), their instances (casting nothing), and the groups'
/// instances they stand in for: while they are drawn those only cast (`flags::IN_TOWN`), so the sun's map stands.
pub(super) struct TownParts {
    pub(super) added: Added,
    pub(super) covered: Vec<u32>,
    pub(super) drawn: bool,
}

/// `parts` added to `region` one by one, each with its flags; with `squares` a big one also square by square (`cut`;
/// the caller shows one or the other: `Cut::set`). None when the buffers are full.
pub(super) fn add_parts(
    lot: &mut Lot,
    gpu: &Gpu,
    region: u32,
    parts: Vec<(Part, u32)>,
    squares: bool,
    hidden: bool,
    m: &[f32; 16],
) -> Option<Up> {
    let mut up = Up::default();
    for (mut part, mut f) in parts {
        if hidden {
            f |= flags::HIDDEN;
        }
        // (The pools are hidden by the hour: never cut.)
        let runs = if squares && part.kind != Kind::Pool {
            cut(&mut part)
        } else {
            Vec::new()
        };
        let Some(a) = lot.side_add(gpu, region, std::slice::from_ref(&part), m, f) else {
            lot.side_remove(region, up.added);
            return None;
        };
        let mut instances = a.instances.clone();
        up.added.meshes.extend(&a.meshes);
        if let (Some(&whole), false) = (a.instances.first(), runs.is_empty()) {
            let ranges: Vec<_> = runs.iter().map(|r| r.1.clone()).collect();
            let r = lot.side_runs(gpu, region, whole, &part, &ranges);
            // The columns: runs of squares of the same x, one after another in the indices.
            let first = up.cut.squares.len();
            let mut columns = Vec::new();
            let mut at = first;
            for col in runs.chunk_by(|a, b| a.0 == b.0) {
                if col.len() > 1 {
                    columns.push((col[0].1.start..col[col.len() - 1].1.end, at..at + col.len()));
                }
                at += col.len();
            }
            let ranges: Vec<_> = columns.iter().map(|c| c.0.clone()).collect();
            let c = lot.side_runs(gpu, region, whole, &part, &ranges);
            let side = lot.side(gpu);
            for (id, (_, squares)) in c.instances.iter().zip(columns) {
                // (A column casts nothing: its squares do, the sun's map as it was.)
                side.instances.set_flag(*id, flags::CASTS_SUN, false);
                up.cut.columns.push((*id, squares));
                up.cut.col_on.push(false);
            }
            instances.extend(&c.instances);
            up.added.meshes.extend(c.meshes);
            up.cut.wholes.extend(&a.instances);
            up.cut.squares.extend(&r.instances);
            // (The squares' spheres as drawn: `m` only moves them.)
            let side = lot.side(gpu);
            up.cut.spheres.extend(r.meshes.iter().map(|id| {
                let [x, y, z, radius] = side.meshes.row(*id).sphere;
                [x + m[12], y + m[13], z + m[14], radius]
            }));
            instances.extend(&r.instances);
            up.added.meshes.extend(r.meshes);
        }
        match part.kind {
            Kind::Glow => up.glows.extend(&instances),
            Kind::Pool => up.pools.extend(&instances),
            // (Drawn in order, unlit or tinted by the hour: kept group by group.)
            k if k.blended() => {}
            kind if squares => up.kept.push(Kept {
                kind,
                flags: f & !flags::HIDDEN,
                mesh: a.meshes[0],
                instances: instances.clone(),
            }),
            _ => {}
        }
        up.added.instances.extend(instances);
    }
    Some(up)
}

/// Sets of panes one after another as one mesh: each set's place in it, and the mesh's triangles.
pub(super) fn pane_mesh<'p>(list: impl Iterator<Item = &'p Panes>) -> (Vec<PaneSet>, Vec<u32>) {
    let (mut sets, mut indices) = (Vec::new(), Vec::new());
    let mut first = 0u32;
    for (v, i) in list {
        indices.extend(i.iter().map(|x| first + x));
        sets.push(PaneSet {
            first,
            vertices: v.clone(),
            lit: false,
        });
        first += v.len() as u32;
    }
    (sets, indices)
}

/// A neighbours' house by its wall box's corner (`set_up`).
pub(super) fn house_key(b: &[f64; 4]) -> (u64, u64) {
    (b[0].to_bits(), b[1].to_bits())
}

/// A set of panes as the street draws it: in the glass's one colour, slot `slot`.
pub(super) fn panes_of(g: &Geo, slot: u16) -> Panes {
    let v = vertices(g, slot, false, 1.0);
    let mut i = g.idx().to_vec();
    crate::lot::wound(&v, &mut i);
    (v, i)
}

/// A drawn chunk's parts (kept while it is drawn: `evict` lets go only of the others).
pub(super) fn parts_of(p: &Planned) -> &[(String, Part)] {
    p.parts.as_deref().expect("a drawn chunk keeps its parts")
}
