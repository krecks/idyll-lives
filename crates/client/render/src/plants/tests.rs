//! The plants laid out from a big world's land (S-07's woods and lawns, as `pc/nature.ts` groups them), placed in a
//! lot on this machine's GPU, and their squares hidden and shown by the camera's target.

// (The ground's fixtures, its test module being private to it: the same file, compiled here too.)
#[path = "../ground/tests/fixtures.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod fixtures;

use super::{Part, Plants, cards};
use crate::frame::Diag;
use crate::gpu::instances::flags;
use crate::gpu::measure::tests::renderer;
use crate::gpu::meshes::Vertex;
use crate::lot::{Camera, Kind, Light, Lot, Part as LotPart, Scene, Surface, test_sun};
use crate::pipelines::{How, Key, Layouts, Set};
use client_base::quality::{GraphicsPreset, QualitySettings, quality};
use client_base::render_types::{Shading, WallMode};
use client_scene::nature::{Growth, LandscapeLayout, LawnMask};
use std::collections::HashMap;

fn medium() -> QualitySettings {
    quality(GraphicsPreset::Medium)
}

fn laid(diag: Diag, mask: Option<&LawnMask>) -> Plants {
    let world = fixtures::plain();
    let mut layout = LandscapeLayout::new(&world, Growth::default());
    Plants::new(&mut layout, &world, mask, &medium(), diag, 0.0)
}

#[test]
fn the_woods_and_flowers_are_laid_out_by_square() {
    let plants = laid(Diag::default(), None);
    let world = fixtures::plain();
    let mut layout = LandscapeLayout::new(&world, Growth::default());
    let woods = layout.woods();
    let lawns = layout.lawns(&world);
    // Every model's copies, near ones at level 0 and far ones at level 1, the lawn's at `lawn_lod`.
    let copies = |part: Part| -> usize {
        plants
            .batches
            .iter()
            .filter(|b| b.part == part)
            .map(|b| b.matrices.len())
            .sum()
    };
    assert_eq!(copies(Part::Woods), woods.near.values().map(Vec::len).sum::<usize>());
    assert_eq!(copies(Part::FarWoods), woods.far.values().map(Vec::len).sum::<usize>());
    assert_eq!(copies(Part::Flowers), lawns.iter().map(|l| l.matrices.len()).sum::<usize>());
    // (The fixture's woods are all further than `SHADOW_RANGE` from its town: none near.)
    assert!(copies(Part::FarWoods) > 0 && copies(Part::Flowers) > 0);
    for b in &plants.batches {
        assert_eq!(b.lod, u8::from(b.part == Part::FarWoods));
    }
    // A big world's woods in 256 m squares: each copy in the square its spot names.
    let mut names: HashMap<u32, String> = HashMap::new();
    for b in plants.batches.iter().filter(|b| b.part != Part::Flowers) {
        for (m, &s) in b.matrices.iter().zip(&b.square) {
            let name = woods.sectors.sector(f64::from(m[12]), f64::from(m[14]));
            assert_eq!(names.entry(s).or_insert_with(|| name.clone()), &name);
            assert_eq!(plants.squares[s as usize].part, b.part);
        }
    }
    // One template a (model, level).
    let models = plants.models();
    let mut seen = models.clone();
    seen.dedup();
    assert_eq!(seen.len(), models.len());
    assert!(models.iter().any(|(_, lod)| *lod == 1));
}

#[test]
fn diag_switches_leave_their_parts_out() {
    let all = laid(Diag::default(), None);
    for (name, part) in [("nowoods", Part::Woods), ("nofarwoods", Part::FarWoods), ("noflowers", Part::Flowers)] {
        let p = laid(Diag::from_names([name]), None);
        assert!(p.batches.iter().all(|b| b.part != part), "{name}");
        assert!(p.batches.len() < all.batches.len() || part == Part::Woods);
    }
    assert!(laid(Diag::from_names(["nonature"]), None).batches.is_empty());
}

#[test]
fn flowers_the_lawn_hides_are_hidden() {
    let world = fixtures::plain();
    let n = (world.width * world.depth) as usize;
    // Every tile of the town indoors: every flower on a tile hidden, those outside the town not.
    let mask = LawnMask {
        width: world.width as usize,
        hidden: vec![1; n],
        split_axis: HashMap::new(),
    };
    let plants = laid(Diag::default(), Some(&mask));
    let mut layout = LandscapeLayout::new(&world, Growth::default());
    let lawns = layout.lawns(&world);
    let flowers: Vec<_> = plants.batches.iter().filter(|b| b.part == Part::Flowers).collect();
    assert_eq!(flowers.len(), lawns.len());
    let mut hidden = 0;
    for (b, l) in flowers.iter().zip(&lawns) {
        for (h, &t) in b.hidden.iter().zip(&l.tiles) {
            assert_eq!(*h, t >= 0);
            hidden += usize::from(*h);
        }
    }
    assert!(hidden > 0);
    assert!(laid(Diag::default(), None).batches.iter().all(|b| b.hidden.iter().all(|h| !h)));
}

/// A small stand-in model: one triangle of `kind`.
fn stand_in(scene: &mut Scene, kind: Kind) -> usize {
    let slot = scene.surface(Surface::plain(0.8, 0.0));
    let v = |position: [f32; 3]| Vertex {
        position,
        normal: [0, 0, i16::MAX],
        slot,
        colour: [60, 120, 40, 255],
        uv: [0.0, 0.0],
    };
    scene.templates.push(vec![LotPart {
        kind,
        vertices: vec![v([-1.0, 0.0, 0.0]), v([1.0, 0.0, 0.0]), v([0.0, 3.0, 0.0])],
        indices: vec![0, 1, 2],
        cuts: Vec::new(),
    }]);
    scene.templates.len() - 1
}

#[test]
fn placed_in_a_lot_and_hidden_by_square() {
    let Some(mut renderer) = renderer(320, 180) else {
        eprintln!("no adapter: skipped");
        return;
    };
    let mut plants = laid(Diag::default(), None);
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut scene = Scene::default();
    // Bark and leaves for each model's two levels: two meshes a copy.
    for (key, lod) in plants.models() {
        let t = stand_in(&mut scene, if lod == 0 { Kind::Foliage } else { Kind::Trunk });
        let leaves = scene.templates[t][0].clone();
        scene.templates[t].push(leaves);
        scene.templates[t][1].kind = Kind::Leaves;
        plants.set_template(&key, lod, t, &scene);
    }
    // (The stand-ins are a few triangles: counted as heavy as a tree, so the models in several squares have cards.)
    for b in &mut plants.batches {
        b.triangles = 36_000;
    }
    // A card a tree model (the rocks none), its picture a map of the lot's.
    let finishes = Plants::finishes(&scene, &[]);
    let keys = plants.card_keys();
    assert!(!keys.is_empty() && keys.iter().all(|k| k != super::ROCK));
    let maps: Vec<_> = keys.iter().filter_map(|k| plants.bake_card(&mut scene, &finishes, k)).collect();
    assert_eq!(maps.len(), keys.len());
    assert_eq!(scene.cards.len(), keys.len());
    let sun = test_sun(&mut renderer, [256.0, 0.0, 256.0], 30.0);
    let Ok(mut lot) = Lot::new(&renderer.gpu, &layouts, &set, &scene, &maps, [256.0, 0.0, 256.0], 30.0, sun) else {
        panic!("a lot");
    };
    assert!(lot.missing.is_empty(), "{:?}", lot.missing);
    let before = lot.core.instances.table.rows.len();
    plants.attach(&mut lot, &renderer.gpu);
    let (all, drawn) = plants.counts();
    assert_eq!(all, drawn);
    // Two meshes a copy, and a card a tree of a model that stands in more than one square.
    let trees: usize = plants
        .batches
        .iter()
        .filter(|b| keys.contains(&b.key) && b.square.iter().any(|s| *s != b.square[0]))
        .map(|b| b.matrices.len())
        .sum();
    assert!(trees > 0);
    assert_eq!(lot.core.instances.table.rows.len() - before, all * 2 + trees);
    assert_eq!(plants.instances, all * 2 + trees);
    // A model's copies a square are a cell: its trees shown, its cards hidden, the box round it.
    assert_eq!(plants.cells.iter().map(|c| c.cards.len()).sum::<usize>(), trees);
    let is_hidden = |lot: &Lot, ids: &[u32]| ids.iter().filter(|&&id| lot.core.instances.get(id).flags & flags::HIDDEN != 0).count();
    for c in &plants.cells {
        assert_eq!((is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)), (0, c.cards.len()));
        assert!(c.reach.is_finite() && c.centre.iter().all(|v| v.is_finite()), "{c:?}");
    }
    // The near woods cast, the far ones and the flowers do not.
    for sq in &plants.squares {
        for &id in &sq.ids {
            let f = lot.core.instances.get(id).flags;
            assert_eq!(f & flags::CASTS_SUN != 0, sq.part == Part::Woods, "{:?}", sq.part);
            assert_eq!(f & flags::HIDDEN, 0);
        }
    }
    let hidden = |plants: &Plants, lot: &Lot, part: Part| {
        plants
            .squares
            .iter()
            .filter(|s| s.part == part)
            .flat_map(|s| &s.ids)
            .filter(|&&id| lot.core.instances.get(id).flags & flags::HIDDEN != 0)
            .count()
    };
    // From far off every woods square is past its reach, but the town view draws them all; flowers past theirs.
    let up = [5000.0, 4000.0, 5000.0];
    assert!(plants.frame(&mut lot, (5000.0, 5000.0), up, false));
    assert!(hidden(&plants, &lot, Part::FarWoods) > 0 && hidden(&plants, &lot, Part::Flowers) + hidden(&plants, &lot, Part::Woods) > 0);
    for c in &plants.cells {
        assert_eq!((is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)), (c.trees.len(), c.cards.len()), "past its reach: neither");
    }
    assert!(!plants.frame(&mut lot, (5000.2, 5000.0), up, false), "half a metre: not chosen again");
    // In the town view every square is drawn: from far off as its cards, the cell the eye is in as its trees
    // (`frameImpostors`: the cell's middle less its reach `SWITCH` m from the eye).
    assert!(plants.frame(&mut lot, (5000.0, 5000.0), up, true));
    assert_eq!(hidden(&plants, &lot, Part::Woods) + hidden(&plants, &lot, Part::FarWoods), 0);
    for c in &plants.cells {
        assert_eq!((is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)), (c.trees.len(), 0));
    }
    let inside = plants.cells[0].centre;
    assert!(plants.frame(&mut lot, (5000.0, 5000.0), inside, true));
    let c = &plants.cells[0];
    assert_eq!((is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)), (0, c.cards.len()));
    for c in &plants.cells {
        let d = (0..3).map(|k| (c.centre[k] - inside[k]).powi(2)).sum::<f64>().sqrt() - c.reach;
        assert_eq!(is_hidden(&lot, &c.cards) == 0, d > super::SWITCH, "{d}");
    }
    // Back over the town: the squares within reach shown again, no cards.
    plants.frame(&mut lot, (256.0, 256.0), inside, false);
    assert!(plants.cells.iter().all(|c| is_hidden(&lot, &c.cards) == c.cards.len()));
    for sq in &plants.squares {
        let d = (sq.x - 256.0).hypot(sq.z - 256.0);
        let reach = if sq.part == Part::Flowers { plants.far[1] } else { plants.far[0] };
        assert_eq!(sq.shown, sq.always || d < reach);
    }
    // And drawn.
    let camera = Camera {
        eye: [256.0, 160.0, 60.0],
        target: [256.0, 0.0, 256.0],
        fov: 0.8,
        near: 0.3,
        far: 2000.0,
    };
    let light = Light {
        minute: 600.0,
        shading: Shading::Soft,
        diag: Diag::default(),
        fog: None,
        walls: WallMode::Cutaway,
        page: false,
    };
    lot.plan(&mut renderer.budget, &light);
    renderer.gate.scene_changed();
    renderer.frame(0.0, 0.0, |frame| lot.draw(frame, &camera, &light, (320, 180)));
    assert!(lot.draws.0 > 0);
    // In the town view from far up: the far trees as their cards (the impostor's pipeline in the main view).
    plants.frame(&mut lot, (256.0, 256.0), [256.0, 700.0, -300.0], true);
    let far = Camera {
        eye: [256.0, 700.0, -300.0],
        ..camera
    };
    renderer.gate.scene_changed();
    renderer.frame(16.0, 0.0, |frame| lot.draw(frame, &far, &light, (320, 180)));
    assert!(lot.draws.0 > 0);
}

/// The committed oak's far version (`web/public/assets/models/trees/oak.far.glb`) as the woods' template, with its
/// finishes as the manifest has them.
fn oak() -> Option<Scene> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../web/public/assets/models/trees/oak.far.glb");
    let bytes = std::fs::read(root).ok()?;
    let finish = |key: &str| -> Option<client_base::assets_types::MaterialEntry> {
        let v = match key {
            "material.finish.foliage" => serde_json::json!({"type": "material", "color": "#FFFFFF", "texture": "textures/foliage/albedo.jpg", "uvScale": 0.8, "roughness": 0.9, "metallic": 0}),
            "material.finish.bark" => serde_json::json!({"type": "material", "color": "#FFFFFF", "texture": "textures/bark/albedo.jpg", "metallic": 0}),
            _ => return None,
        };
        serde_json::from_value(v).ok()
    };
    let materials: serde_json::Map<String, serde_json::Value> = ["bark", "leaf", "leaf2", "leaf3", "leaf4", "leaf5"]
        .iter()
        .map(|m| {
            let f = if *m == "bark" { "material.finish.bark" } else { "material.finish.foliage" };
            (m.to_string(), serde_json::json!({ "finish": f }))
        })
        .collect();
    let entry: client_scene::model_entry::ModelEntryX =
        serde_json::from_value(serde_json::json!({ "type": "model", "url": "oak.glb", "materials": materials })).ok()?;
    let file = crate::assets::model::read(&bytes).ok()?;
    let mut scene = Scene::default();
    scene.template(&entry, &file, &finish);
    Some(scene)
}

#[test]
fn an_oaks_card_is_framed_drawn_and_encoded() {
    let scene = oak().expect("the oak's far version");
    let finishes: Vec<_> = scene.surfaces.iter().map(|s| cards::Finish::of(s, &|_| Some([0.78, 0.78, 0.78, 1.0]))).collect();
    let started = std::time::Instant::now();
    let (texels, middle, half) = cards::pictures(&scene.templates[0], &finishes).expect("drawn");
    eprintln!("the oak's pictures: {:.0} ms; middle {middle:.2} m, half {half:.2} m", started.elapsed().as_secs_f64() * 1e3);
    // Framed round the crown: the middle between the foot and the top, the card larger than the crown is wide.
    let (lo, hi) = scene.bounds(0);
    assert!(middle > lo[1] && middle < hi[1], "{middle}");
    assert!(half > (hi[0] - lo[0]) / 2.0 * 0.9 && half < (hi[1] - lo[1]) * 1.5, "{half}");
    // Every tile of every band drawn, a crown in the middle of it, clear at its corners; the bands agree.
    let at = |x: usize, y: usize| &texels[(y * cards::SIDE + x) * 4..][..4];
    let rows = cards::TILE * cards::ROWS;
    for band in 0..cards::BANDS {
        for row in 0..cards::ROWS {
            for k in 0..cards::COLUMNS {
                let (x0, y0) = (k * cards::TILE, band * rows + row * cards::TILE);
                let covered = (0..cards::TILE * cards::TILE)
                    .filter(|i| at(x0 + i % cards::TILE, y0 + i / cards::TILE)[3] > 0)
                    .count();
                assert!(covered > cards::TILE * cards::TILE / 8, "band {band} row {row} side {k}: {covered}");
                assert_eq!(at(x0, y0)[3], 0);
                assert_eq!(at(x0 + cards::TILE / 2, y0 + cards::TILE / 2)[3], 255);
            }
        }
    }
    // The leaves: green by day, darker or greyer by night; normals facing the eye; the leaves take their tint.
    let middle_of = |band: usize| at(cards::TILE / 2, band * rows + cards::TILE / 3);
    let (day, night, normal, surface) = (middle_of(0), middle_of(1), middle_of(2), middle_of(3));
    assert!(day[1] > day[0] && day[1] > day[2], "{day:?}");
    assert!(night != day, "{night:?}");
    assert!(normal[2] > 128, "{normal:?}");
    assert!(surface[2] > 100 && surface[0] == 255, "{surface:?}");
    // Encoded: each level's blocks, the largest 1024², down to one texel; a block read back near its texels.
    let levels = cards::mipmaps(texels.clone(), cards::SIDE);
    assert_eq!(levels.len(), 11);
    let blocks = cards::bc7_levels(&levels);
    assert_eq!(blocks[0].len(), (cards::SIDE / 4).pow(2) * 16);
    assert_eq!(blocks[10].len(), 16);
    let (x, y) = (cards::TILE / 2 / 4 * 4, cards::TILE / 3 / 4 * 4);
    let block = &blocks[0][((y / 4) * (cards::SIDE / 4) + x / 4) * 16..][..16];
    let read = cards::bc7_texel(block).expect("mode 6");
    let want = at(x, y);
    for c in 0..4 {
        assert!((i32::from(read[c]) - i32::from(want[c])).abs() <= 12, "{read:?} {want:?}");
    }
}

#[test]
fn bc7_blocks_read_back_as_written() {
    // A gradient, a flat colour, a block with clear texels: the first texel within a step of its value.
    let cases: [[[u8; 4]; 16]; 3] = [
        std::array::from_fn(|k| [k as u8 * 16, 255 - k as u8 * 16, 40, 255]),
        [[200, 120, 30, 255]; 16],
        std::array::from_fn(|k| if k % 2 == 0 { [10, 200, 10, 255] } else { [10, 200, 10, 0] }),
    ];
    for px in cases {
        let t = cards::bc7_texel(&cards::bc7_block(&px)).expect("mode 6");
        for c in 0..4 {
            assert!((i32::from(t[c]) - i32::from(px[0][c])).abs() <= 6, "{t:?} {:?}", px[0]);
        }
    }
    // The maps `cargo assets` writes end in mode 5: the foliage's smallest level is its mean grey.
    let five = [0x60, 0x90, 0x21, 0x86, 0x04, 0x61, 0x1c, 0x0c, 0xfe, 0xff, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00];
    assert!(cards::bc7_texel(&five).is_some());
}

#[test]
fn the_leaves_tint_is_the_shaders() {
    // A leaf facing up by day is lighter and warmer than one facing down; by night its top goes grey; a petal keeps
    // its colour by day.
    let green = [0.3, 0.5, 0.15];
    let (top, leaf) = cards::leaf_tinted(green, 1.0, 1.0);
    let (under, _) = cards::leaf_tinted(green, -1.0, 1.0);
    let (night, _) = cards::leaf_tinted(green, 1.0, 0.0);
    assert!(leaf > 0.99);
    assert!(top[0] > under[0] && top[1] > under[1]);
    assert!(night[0] / night[1] > top[0] / top[1] * 0.9);
    let (petal, share) = cards::leaf_tinted([1.0, 0.95, 0.2], 1.0, 1.0);
    assert!(share < 0.01);
    assert!((petal[0] - 1.0).abs() < 1e-3);
}


/// Two oaks 265 m off, a square each: in the town view their cards are drawn where the trees were (about as many
/// pixels covered), out of it the trees themselves. (The card's pipeline key once fell among the residents' and
/// nothing was drawn.)
#[test]
fn a_far_oak_is_drawn_as_its_card() {
    let Some(mut renderer) = renderer(320, 180) else {
        eprintln!("no adapter: skipped");
        return;
    };
    let Some(mut scene) = oak() else {
        eprintln!("no oak: skipped");
        return;
    };
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut m = [0.0f32; 16];
    (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
    let mut beside = m;
    beside[12] = 9.0;
    let square = super::Square { x: 0.0, z: 0.0, part: Part::FarWoods, shown: true, ids: Vec::new(), casts: false, always: false };
    let mut plants = Plants {
        batches: vec![super::Batch {
            key: "model.tree.oak".into(),
            lod: 1,
            part: Part::FarWoods,
            matrices: vec![m, beside],
            square: vec![0, 1],
            hidden: vec![false; 2],
            template: Some(0),
            bounds: scene.bounds(0),
            triangles: 36_000,
        }],
        squares: vec![square.clone(), square],
        far: [10_000.0; 2],
        casts: false,
        datum: 0.0,
        region: None,
        framed: None,
        cards: Vec::new(),
        cells: Vec::new(),
        instances: 0,
    };
    let finishes: Vec<_> = scene.surfaces.iter().map(|s| cards::Finish::of(s, &|_| Some([0.6, 0.6, 0.6, 1.0]))).collect();
    let maps: Vec<_> = plants.bake_card(&mut scene, &finishes, "model.tree.oak").into_iter().collect();
    assert_eq!(maps.len(), 1);
    let sun = test_sun(&mut renderer, [0.0; 3], 30.0);
    let Ok(mut lot) = Lot::new(&renderer.gpu, &layouts, &set, &scene, &maps, [0.0; 3], 600.0, sun) else {
        panic!("a lot");
    };
    assert!(!lot.missing.iter().any(|m| m.starts_with("card:")), "{:?}", lot.missing);
    plants.attach(&mut lot, &renderer.gpu);
    let camera = Camera { eye: [0.0, 130.0, -230.0], target: [0.0, 4.0, 0.0], fov: 0.12, near: 1.0, far: 2000.0 };
    let light = Light {
        minute: 600.0,
        shading: Shading::Soft,
        diag: Diag::default(),
        fog: None,
        walls: WallMode::Cutaway,
        page: false,
    };
    let mut shot = |plants: &mut Plants, lot: &mut Lot, town: bool, t: f64| {
        plants.framed = None;
        plants.frame(lot, (0.0, 0.0), camera.eye.map(f64::from), town);
        lot.plan(&mut renderer.budget, &light);
        renderer.gate.scene_changed();
        renderer.frame(t, 0.0, |frame| lot.draw(frame, &camera, &light, (320, 180)));
        renderer.gate.scene_changed();
        renderer.frame(t + 16.0, 0.0, |frame| lot.draw(frame, &camera, &light, (320, 180)));
        crate::gpu::measure::tests::picture(&renderer)
    };
    // (Nothing: the square past its reach.)
    plants.far = [-1.0; 2];
    let empty = shot(&mut plants, &mut lot, false, 0.0);
    plants.far = [10_000.0; 2];
    let covered = |p: &[u8]| {
        p.as_chunks::<4>().0.iter().zip(empty.as_chunks::<4>().0).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 8)).count()
    };
    let tree = shot(&mut plants, &mut lot, false, 100.0);
    let card = shot(&mut plants, &mut lot, true, 200.0);
    let (t, c) = (covered(&tree), covered(&card));
    eprintln!("tree {t} px, card {c} px");
    assert!(t > 300, "the tree drawn: {t}");
    assert!(c > t / 2 && c < t * 2, "the card covers about the tree: {c} against {t}");
}

/// A template's heaviest mesh is counted a material (the TS's meshes), whatever part its kind merged it into.
#[test]
fn a_templates_heaviest_mesh_is_a_materials_triangles() {
    let v = |slot: u16| Vertex { position: [0.0; 3], normal: [0, 32767, 0], slot, colour: [255; 4], uv: [0.0; 2] };
    let part = |slots: &[u16]| LotPart {
        kind: Kind::Leaves,
        vertices: slots.iter().flat_map(|&s| [v(s); 3]).collect(),
        indices: (0..slots.len() as u32 * 3).collect(),
        cuts: Vec::new(),
    };
    // Slot 4: two triangles in one part and one in another; slot 7: two.
    assert_eq!(crate::lot::mesh_triangles(&[part(&[4, 7, 4, 7]), part(&[4])]), 3);
    assert_eq!(crate::lot::mesh_triangles(&[]), 0);
}
