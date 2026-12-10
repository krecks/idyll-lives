//! The CPU side of a lot: surfaces deduplicated into material slots, templates and their placements.

use super::*;

/// A material slot: its maps (by name: what `Lot::new` is given the files of) and scalars.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub albedo: Option<String>,
    pub normal: Option<String>,
    /// The packed AO (R), roughness (G) and metalness (B) map: its channels times the scalars.
    pub arm: Option<String>,
    /// Repeats a unit of UV (the manifest's `uvScale`).
    pub uv_scale: f32,
    pub roughness: f32,
    pub metal: f32,
    pub normal_strength: f32,
    /// The entry's colour (linear), times the maps and the vertex colour.
    pub colour: [f32; 3],
    /// The alpha a cut-out is cut at (0: not a cut-out finish).
    pub cutout: f32,
    /// A finish's layers: the sheen's colour (linear; black: none) and roughness; the clear coat and its roughness.
    pub sheen: [f32; 4],
    pub coat: [f32; 2],
    /// `mat::*`.
    pub flags: u32,
}

/// sRGB (a manifest colour) to linear, as the look decodes it.
fn linear(hex: &str) -> [f32; 3] {
    hex_color(hex).map(|c| c.max(0.0).powf(2.2) as f32)
}

impl Surface {
    /// A surface without maps (a model file's own material: its colour in the vertex colours).
    pub fn plain(roughness: f64, metal: f64) -> Surface {
        Surface {
            albedo: None,
            normal: None,
            arm: None,
            uv_scale: 1.0,
            roughness: roughness as f32,
            metal: metal as f32,
            normal_strength: 0.0,
            colour: [1.0; 3],
            cutout: 0.0,
            sheen: [0.0; 4],
            coat: [0.0; 2],
            flags: 0,
        }
    }

    /// A manifest material: its colour, albedo, normal and ARM maps, tiling, roughness and
    /// metalness (the entry's, else 1 and 1 over an ARM map, 0.8 and 0 without), cut-out, planar UVs; an untextured
    /// opaque one is a plain finish; its layers (sheen, clear coat: `layer`) where `layers` (the preset's
    /// `finishLayers`), else it is the surface under them. Map names are the entry's texture URLs as given (make them
    /// absolute first).
    pub fn of(entry: &MaterialEntry, layers: bool) -> Surface {
        let textures = client_base::assets_registry::material_textures(entry);
        let arm = textures
            .as_ref()
            .and_then(|t| t.arm.clone())
            .filter(|a| !a.is_empty());
        let packed = arm.is_some();
        let plain = textures.is_none() && entry.alpha.unwrap_or(1.0) >= 1.0;
        let planar = entry.projection == Some(client_base::assets_types::Projection::Xz);
        let sheen = match (&entry.sheen_color, entry.sheen_roughness) {
            (Some(c), Some(r)) if layers => {
                let [r0, g, b] = linear(c);
                [r0, g, b, r as f32]
            }
            _ => [0.0; 4],
        };
        let coat = match entry.clearcoat {
            Some(c) if layers && c > 0.0 => {
                [c as f32, entry.clearcoat_roughness.unwrap_or(0.0) as f32]
            }
            _ => [0.0; 2],
        };
        Surface {
            albedo: textures.as_ref().map(|t| t.texture.clone()),
            normal: textures.and_then(|t| t.normal).filter(|n| !n.is_empty()),
            arm,
            uv_scale: entry.uv_scale.unwrap_or(1.0) as f32,
            roughness: entry.roughness.unwrap_or(if packed { 1.0 } else { 0.8 }) as f32,
            metal: entry.metallic.unwrap_or(if packed { 1.0 } else { 0.0 }) as f32,
            normal_strength: entry.normal_strength.unwrap_or(1.0) as f32,
            colour: linear(&entry.color),
            cutout: entry
                .cutout
                .filter(|_| entry.texture.is_some())
                .unwrap_or(0.0) as f32,
            sheen,
            coat,
            flags: if plain { mat::PLAIN } else { 0 } | if planar { mat::PLANAR_UV } else { 0 },
        }
    }
}

/// One mesh of a template, drawn by one kind.
#[derive(Clone)]
pub struct Part {
    pub kind: Kind,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// A house mesh's wall-cut stream, one a vertex (`Kind::House`; empty for the others).
    pub cuts: Vec<[u8; 4]>,
}

/// The triangles of `parts`' heaviest material.
pub fn mesh_triangles(parts: &[Part]) -> usize {
    let mut by_slot: HashMap<u16, usize> = HashMap::new();
    for p in parts {
        for t in p.indices.as_chunks::<3>().0 {
            *by_slot.entry(p.vertices[t[0] as usize].slot).or_default() += 1;
        }
    }
    by_slot.into_values().max().unwrap_or(0)
}

/// A copy of a template.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub template: usize,
    /// The transform's rows (`InstanceRow::rows_of`).
    pub rows: [[f32; 4]; 3],
    pub flags: u32,
    /// The instance's colour (sRGB, RGBA8 little-endian) and `extra` (`glow_extra`).
    pub colour: u32,
    pub extra: u32,
}

/// What the lot is made of, before the GPU: material slots, templates, placements.
#[derive(Clone, Default)]
pub struct Scene {
    /// The finishes' layers are drawn (the preset's `finishLayers`, not `?diag=nolayers`): what `template` makes its
    /// finishes with.
    pub layers: bool,
    pub surfaces: Vec<Surface>,
    pub templates: Vec<Vec<Part>>,
    pub placed: Vec<Placed>,
    /// The rooms of the lot in view and its windowless tiles (`rooms.rs`; None: no mask, every room lit as the garden).
    pub rooms: Option<RoomMask>,
    pub dark: Option<DarkTiles>,
    /// The templates' mirror glass (template, face in its space; `mirrors.rs`), and how the reflections are drawn
    /// (the preset's; count 0: none).
    pub mirrors: Vec<(usize, MirrorFace)>,
    pub mirror_quality: crate::mirrors::Quality,
    /// The trees' impostor cards (`plants`): a slot's material row takes these for its `uv` (half the card, its
    /// middle's height, the pictures' two heights: `wgsl/impostor.wgsl`).
    pub cards: Vec<(u16, [f32; 4])>,
}

/// A triangle list wound so each front's edges cross against its normal (fronts counter-clockwise on screen in the
/// game's left-handed space, as the pipelines take them), whatever the source's winding.
pub(crate) fn wound(vertices: &[Vertex], indices: &mut [u32]) {
    for t in indices.as_chunks_mut::<3>().0 {
        let p = |i: u32| vertices[i as usize].position;
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let edge = cross(
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let n: [f32; 3] = std::array::from_fn(|k| {
            t.iter()
                .map(|&i| f32::from(vertices[i as usize].normal[k]))
                .sum()
        });
        if dot(edge, n) > 0.0 {
            t.swap(1, 2);
        }
    }
}

/// sRGB from linear 0..1 (glTF base colours and the files' baked shading are linear; vertex colours are sRGB).
fn srgb(linear: f64) -> f64 {
    linear.max(0.0).powf(1.0 / 2.2)
}

/// A model file's shown pieces as a build has them: each (its index in the file, its override, its data and its
/// grown-in full data) in the build's model space, and that space (the file's vertices times it: the entry's
/// `scale`, `rotationY` and `offset`, then `fit`).
pub struct Pieces {
    pub list: Vec<(usize, Option<MaterialOverride>, VData, Option<VData>)>,
    pub space: [f64; 16],
}

/// The shown pieces of `file` for `entry` (`buildFromFile`'s first steps): hidden ones left out, moved into the
/// entry's space, fitted.
pub fn pieces(
    entry: &ModelEntryX,
    file: &LoadedFile,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
) -> Pieces {
    let overrides = entry.extras.materials.as_ref();
    let has = |key: &str| finish(key).is_some();
    let override_for = |name: &str| -> Option<MaterialOverride> {
        overrides
            .and_then(|o| o.get(name).cloned())
            .or_else(|| named_finish(name, Some(&has)))
            .or_else(|| overrides.and_then(|o| o.get("*").cloned()))
    };
    let mut space = [0.0; 16];
    entry_space(entry, &mut space);
    let moved = |data: &VData| {
        let mut data = copy_data(data);
        transform_data(&mut data, &space);
        data
    };
    let mut list: Vec<(usize, Option<MaterialOverride>, VData, Option<VData>)> = Vec::new();
    for (i, p) in file.pieces.iter().enumerate() {
        let ov = override_for(&p.material_name);
        if ov.as_ref().is_none_or(|o| o.hide != Some(true)) {
            list.push((i, ov, moved(&p.data), p.full.as_ref().map(moved)));
        }
    }
    if let (Some(fit), false) = (entry.extras.fit, list.is_empty()) {
        let mut datas: Vec<VData> = list.iter().map(|p| p.2.clone()).collect();
        let align = entry.extras.align.unwrap_or(Align::Centre);
        let fitted = fit_into(
            &mut datas,
            fit,
            align,
            entry.entry.offset.unwrap_or([0.0; 3]),
        );
        for (p, d) in list.iter_mut().zip(datas) {
            p.2 = d;
            if let Some(full) = &mut p.3 {
                transform_data(full, &fitted);
            }
        }
        let before = space;
        client_scene::math::multiply(&before, &fitted, &mut space);
    }
    Pieces { list, space }
}

impl Scene {
    /// The slot of `surface` (one slot for equal surfaces).
    pub fn surface(&mut self, surface: Surface) -> u16 {
        let at = self
            .surfaces
            .iter()
            .position(|s| *s == surface)
            .unwrap_or_else(|| {
                self.surfaces.push(surface);
                self.surfaces.len() - 1
            });
        at as u16
    }

    /// Every map the slots name, each once.
    pub fn maps(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in self
            .surfaces
            .iter()
            .flat_map(|s| [&s.albedo, &s.normal, &s.arm])
            .flatten()
        {
            if !out.contains(m) {
                out.push(m.clone());
            }
        }
        out
    }

    /// A template of one mesh drawn by `kind` (the house's parts: `client_scene::house`); None if empty.
    pub fn mesh(&mut self, kind: Kind, vertices: Vec<Vertex>, indices: Vec<u32>) -> Option<usize> {
        (!indices.is_empty()).then(|| self.single(kind, vertices, indices))
    }

    /// `mesh` of the house's wall parts drawn as a house mesh with `cuts` (one a vertex): cut by the wall mode in view.
    /// `kind`: `House`, or its panes (`HouseGlass`) or contact shadows (`HouseContact`).
    pub fn house_part(
        &mut self,
        kind: Kind,
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
        cuts: Vec<[u8; 4]>,
    ) -> Option<usize> {
        assert_eq!(cuts.len(), vertices.len(), "a cut a vertex");
        let t = self.mesh(kind, vertices, indices)?;
        self.templates[t][0].cuts = cuts;
        Some(t)
    }

    pub(super) fn single(
        &mut self,
        kind: Kind,
        vertices: Vec<Vertex>,
        mut indices: Vec<u32>,
    ) -> usize {
        wound(&vertices, &mut indices);
        self.templates.push(vec![Part {
            kind,
            vertices,
            indices,
            cuts: Vec::new(),
        }]);
        self.templates.len() - 1
    }

    /// A flat rectangle `[hx, hz]` metres either side of (x, z) at height `y`, its UVs in metres.
    pub fn ground(
        &mut self,
        [x, y, z]: [f32; 3],
        [hx, hz]: [f32; 2],
        surface: u16,
        colour: [u8; 4],
    ) -> usize {
        let corner = |dx: f32, dz: f32| Vertex {
            position: [x + dx, y, z + dz],
            normal: [0, 32767, 0],
            slot: surface,
            colour,
            uv: [x + dx, z + dz],
        };
        let vertices = vec![
            corner(-hx, -hz),
            corner(hx, -hz),
            corner(hx, hz),
            corner(-hx, hz),
        ];
        self.single(Kind::Opaque, vertices, vec![0, 1, 2, 0, 2, 3])
    }

    /// A template of a whole model file as `buildFromFile` builds it at rest (`pieces`, then `template_of`); its mirror glass (`mirrors`: the pieces of a `mirror` override and the mirror parts, as `buildModel` finds them) is found here.
    pub fn template(
        &mut self,
        entry: &ModelEntryX,
        file: &LoadedFile,
        finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    ) -> usize {
        let p = pieces(entry, file, finish);
        let at = self.templates.len();
        self.add_mirrors(at, entry, &p);
        self.template_of(file, &p, None, finish)
    }

    /// Template `at`'s mirror glass: the pieces of a `mirror` override and the mirror parts, as `buildModel` finds them.
    pub fn add_mirrors(&mut self, at: usize, entry: &ModelEntryX, p: &Pieces) {
        let faces = p.list.iter().filter_map(|(_, ov, data, _)| {
            let side = ov.as_ref()?.mirror?;
            Some(file_mirror(data, &data_box(&data.positions), side))
        });
        let parts = entry
            .extras
            .parts
            .iter()
            .flatten()
            .filter(|p| p.mirror.is_some());
        let faces: Vec<_> = faces.chain(parts.map(mirror_surface)).collect();
        self.mirrors.extend(faces.into_iter().map(|f| (at, f)));
    }

    /// A template of a model file's `pieces` at rest (only those of
    /// moving part `part` with `Some`; -1: the still body): each piece in its override's finish (`finish(key)`, a
    /// manifest material) or in its file material (base colour, roughness, metalness; blended or cut out as the file
    /// says), merged into one mesh a kind. Not here yet: the entry's primitive `parts`, a player's resizing and
    /// colours, glows, mirrors, far versions.
    pub fn template_of(
        &mut self,
        file: &LoadedFile,
        pieces: &Pieces,
        part: Option<i32>,
        finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    ) -> usize {
        let pieces = pieces
            .list
            .iter()
            .filter(|p| part.is_none_or(|k| file.pieces[p.0].part == k))
            .cloned();
        let mut by_kind: Vec<Part> = Vec::new();
        for (i, ov, data, full) in pieces {
            let source = &file.pieces[i];
            let material = source.material.and_then(|m| file.materials.get(m));
            let pbr = material.and_then(|m| m.pbr_metallic_roughness.as_ref());
            let factor = pbr.and_then(|p| p.base_color_factor).unwrap_or([1.0; 4]);
            let base = [0, 1, 2].map(|k| srgb(factor[k]));
            let finished = ov
                .as_ref()
                .and_then(|o| Some((o, finish(o.finish.as_deref()?)?)));
            let (surface, kind, data) = match finished {
                Some((ov, entry)) => {
                    let mut surface = Surface::of(&entry, self.layers);
                    let textured = surface.albedo.is_some();
                    surface.roughness = ov.roughness.map_or(surface.roughness, |r| r as f32);
                    surface.metal = ov.metallic.map_or(surface.metal, |m| m as f32);
                    let alpha = entry.alpha.unwrap_or(1.0);
                    let data = restyled_data(&data, base, ov, alpha, full.as_ref(), textured);
                    let kind = if alpha < 1.0 {
                        Kind::Glass
                    } else if surface.cutout > 0.0 {
                        Kind::Cutout
                    } else {
                        Kind::Opaque
                    }
                    .of_finish(ov.finish.as_deref().unwrap_or_default());
                    (surface, kind, data)
                }
                None => {
                    let ov = ov.unwrap_or_default();
                    // (glTF's defaults: fully rough and metal.)
                    let roughness = ov
                        .roughness
                        .or(pbr.and_then(|p| p.roughness_factor))
                        .unwrap_or(1.0);
                    let metal = ov
                        .metallic
                        .or(pbr.and_then(|p| p.metallic_factor))
                        .unwrap_or(1.0);
                    let tint = ov.color.as_deref().map_or([1.0; 3], hex_color);
                    let kind = match material.and_then(|m| m.alpha_mode.as_deref()) {
                        Some("BLEND") => Kind::Glass,
                        Some("MASK") => Kind::Cutout,
                        _ => Kind::Opaque,
                    };
                    // The file's vertex colour is its baked shading, linear: as sRGB, times the base colour.
                    let count = data.positions.len() / 3;
                    let shade = data.colors.as_ref().filter(|c| c.len() >= count * 4);
                    let colours = (0..count * 4)
                        .map(|j| {
                            let (k, baked) = (j % 4, shade.map_or(1.0, |c| c.get(j)));
                            (if k == 3 {
                                baked * factor[3]
                            } else {
                                srgb(baked) * base[k] * tint[k]
                            }) as f32
                        })
                        .collect();
                    let mut own = data;
                    own.colors = Some(Floats::F32(colours));
                    // (The triangles turned back after the bake turned them.)
                    flip_faces(&mut own.indices);
                    (Surface::plain(roughness, metal), kind, own)
                }
            };
            let slot = self.surface(surface);
            let at = by_kind
                .iter()
                .position(|p| p.kind == kind)
                .unwrap_or_else(|| {
                    by_kind.push(Part {
                        kind,
                        vertices: Vec::new(),
                        indices: Vec::new(),
                        cuts: Vec::new(),
                    });
                    by_kind.len() - 1
                });
            let part = &mut by_kind[at];
            let first = part.vertices.len() as u32;
            part.vertices.extend(model::vertices(&data, slot));
            part.indices.extend(data.indices.iter().map(|i| first + i));
        }
        self.templates.push(by_kind);
        self.templates.len() - 1
    }

    /// The box `template`'s vertices take up, in its own space (low corner, high corner).
    pub fn bounds(&self, template: usize) -> ([f32; 3], [f32; 3]) {
        let mut b = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for v in self.templates[template].iter().flat_map(|p| &p.vertices) {
            for k in 0..3 {
                b.0[k] = b.0[k].min(v.position[k]);
                b.1[k] = b.1[k].max(v.position[k]);
            }
        }
        b
    }

    /// A copy of `template` at `m` (column-major, `client_scene::math`'s layout).
    pub fn place(&mut self, template: usize, m: &[f64; 16], flags: u32) {
        self.place_tinted(template, m, flags, u32::MAX, 0);
    }

    /// A copy with its instance colour (an instance-coloured thing, a car's paint with `flags::TINT_WHITE`, a glow's
    /// strength) and `extra` (`glow_extra`).
    pub fn place_tinted(
        &mut self,
        template: usize,
        m: &[f64; 16],
        flags: u32,
        colour: u32,
        extra: u32,
    ) {
        self.placed.push(Placed {
            template,
            rows: InstanceRow::rows_of(&m.map(|x| x as f32)),
            flags,
            colour,
            extra,
        });
    }
}

/// An instance row's `extra` for a glow `strength` times its colour (past 1: a lamp's glass at `LAMP_GLASS`), over the
/// slot offset in `extra`'s low bits (`wgsl/surface.wgsl` `glow_strength`).
pub fn glow_extra(extra: u32, strength: f32) -> u32 {
    (extra & 0xffff) | (((strength.max(1.0) * 256.0).round() as u32).min(0xffff) << 16)
}
