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
    assert_eq!(
        copies(Part::Woods),
        woods.near.values().map(Vec::len).sum::<usize>()
    );
    assert_eq!(
        copies(Part::FarWoods),
        woods.far.values().map(Vec::len).sum::<usize>()
    );
    assert_eq!(
        copies(Part::Flowers),
        lawns.iter().map(|l| l.matrices.len()).sum::<usize>()
    );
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
    for (name, part) in [
        ("nowoods", Part::Woods),
        ("nofarwoods", Part::FarWoods),
        ("noflowers", Part::Flowers),
    ] {
        let p = laid(Diag::from_names([name]), None);
        assert!(p.batches.iter().all(|b| b.part != part), "{name}");
        assert!(p.batches.len() < all.batches.len() || part == Part::Woods);
    }
    assert!(
        laid(Diag::from_names(["nonature"]), None)
            .batches
            .is_empty()
    );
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
    let flowers: Vec<_> = plants
        .batches
        .iter()
        .filter(|b| b.part == Part::Flowers)
        .collect();
    assert_eq!(flowers.len(), lawns.len());
    let mut hidden = 0;
    for (b, l) in flowers.iter().zip(&lawns) {
        for (h, &t) in b.hidden.iter().zip(&l.tiles) {
            assert_eq!(*h, t >= 0);
            hidden += usize::from(*h);
        }
    }
    assert!(hidden > 0);
    assert!(
        laid(Diag::default(), None)
            .batches
            .iter()
            .all(|b| b.hidden.iter().all(|h| !h))
    );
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
        let t = stand_in(
            &mut scene,
            if lod == 0 { Kind::Foliage } else { Kind::Trunk },
        );
        let leaves = scene.templates[t][0].clone();
        scene.templates[t].push(leaves);
        scene.templates[t][1].kind = Kind::Leaves;
        plants.set_template(&key, lod, t, &scene);
    }
    // (The stand-ins are a few triangles: counted as heavy as a tree, so the models in several squares have cards.)
    for b in &mut plants.batches {
        b.triangles = 36_000;
    }
    // A card a tree model (the rocks none): a material slot of its own each, and its place among the lot's cards.
    let keys = plants.card_keys();
    assert!(!keys.is_empty() && keys.iter().all(|k| k != super::ROCK));
    plants.reserve_cards(&mut scene);
    assert_eq!(scene.cards.len(), keys.len());
    let mut slots: Vec<u16> = plants.cards.iter().map(|c| c.slot).collect();
    slots.dedup();
    assert_eq!(slots.len(), keys.len());
    assert_ne!(
        scene.surface(Surface::plain(0.9, 0.0)),
        plants.cards[0].slot,
        "a card's slot is its own"
    );
    let sun = test_sun(&mut renderer, [256.0, 0.0, 256.0], 30.0);
    let Ok(mut lot) = Lot::new(
        &renderer.gpu,
        &layouts,
        &set,
        &scene,
        &[],
        [256.0, 0.0, 256.0],
        30.0,
        sun,
    ) else {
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
    assert_eq!(
        lot.core.instances.table.rows.len() - before,
        all * 2 + trees
    );
    assert_eq!(plants.instances, all * 2 + trees);
    // A model's copies a square are a cell: its trees shown, its cards hidden, the box round it.
    assert_eq!(
        plants.cells.iter().map(|c| c.cards.len()).sum::<usize>(),
        trees
    );
    let is_hidden = |lot: &Lot, ids: &[u32]| {
        ids.iter()
            .filter(|&&id| lot.core.instances.get(id).flags & flags::HIDDEN != 0)
            .count()
    };
    for c in &plants.cells {
        assert_eq!(
            (is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)),
            (0, c.cards.len())
        );
        assert!(
            c.reach.is_finite() && c.centre.iter().all(|v| v.is_finite()),
            "{c:?}"
        );
    }
    // The near woods cast, the far ones and the flowers do not.
    for sq in &plants.squares {
        for &id in &sq.ids {
            let f = lot.core.instances.get(id).flags;
            assert_eq!(
                f & flags::CASTS_SUN != 0,
                sq.part == Part::Woods,
                "{:?}",
                sq.part
            );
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
    assert!(
        hidden(&plants, &lot, Part::FarWoods) > 0
            && hidden(&plants, &lot, Part::Flowers) + hidden(&plants, &lot, Part::Woods) > 0
    );
    for c in &plants.cells {
        assert_eq!(
            (is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)),
            (c.trees.len(), c.cards.len()),
            "past its reach: neither"
        );
    }
    assert!(
        !plants.frame(&mut lot, (5000.2, 5000.0), up, false),
        "half a metre: not chosen again"
    );
    // In the town view every square is drawn: as its trees while its model's card is not baked, then from far off as
    // its cards, the cell the eye is in as its trees (`frameImpostors`: the cell's middle less its reach `SWITCH` m
    // from the eye).
    assert!(plants.frame(&mut lot, (5000.0, 5000.0), up, true));
    for c in &plants.cells {
        assert_eq!(
            (is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)),
            (0, c.cards.len()),
            "not baked: its trees"
        );
    }
    for c in &mut plants.cards {
        c.baked = true;
    }
    assert!(plants.frame(&mut lot, (5000.0, 5000.0), up, true));
    assert_eq!(
        hidden(&plants, &lot, Part::Woods) + hidden(&plants, &lot, Part::FarWoods),
        0
    );
    for c in &plants.cells {
        assert_eq!(
            (is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)),
            (c.trees.len(), 0)
        );
    }
    let inside = plants.cells[0].centre;
    assert!(plants.frame(&mut lot, (5000.0, 5000.0), inside, true));
    let c = &plants.cells[0];
    assert_eq!(
        (is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)),
        (0, c.cards.len())
    );
    for c in &plants.cells {
        let d = (0..3)
            .map(|k| (c.centre[k] - inside[k]).powi(2))
            .sum::<f64>()
            .sqrt()
            - c.reach;
        assert_eq!(is_hidden(&lot, &c.cards) == 0, d > super::SWITCH, "{d}");
    }
    // The menus' town: every square as its trees, from however far.
    plants.whole = true;
    assert!(plants.frame(&mut lot, (5000.0, 5000.0), up, true));
    for c in &plants.cells {
        assert_eq!(
            (is_hidden(&lot, &c.trees), is_hidden(&lot, &c.cards)),
            (0, c.cards.len()),
            "whole"
        );
    }
    plants.whole = false;
    // Back over the town: the squares within reach shown again, no cards.
    plants.frame(&mut lot, (256.0, 256.0), inside, false);
    assert!(
        plants
            .cells
            .iter()
            .all(|c| is_hidden(&lot, &c.cards) == c.cards.len())
    );
    for sq in &plants.squares {
        let d = (sq.x - 256.0).hypot(sq.z - 256.0);
        let reach = if sq.part == Part::Flowers {
            plants.far[1]
        } else {
            plants.far[0]
        };
        assert_eq!(sq.shown, sq.always || d < reach);
    }
    // Dug away over a basement in view: the copies inside the rectangle out of sight whatever the squares say, and
    // as the squares had them once it is filled in again.
    let all_ids: Vec<u32> = plants.squares.iter().flat_map(|s| s.ids.clone()).collect();
    let was: Vec<u32> = all_ids
        .iter()
        .map(|&id| lot.core.instances.get(id).flags & flags::HIDDEN)
        .collect();
    let rect = [200.0, 200.0, 320.0, 320.0];
    plants.dig(&mut lot, Some(rect));
    let inside = |id: u32| {
        let [x, _, z] = lot.core.instances.get(id).point([0.0; 3]);
        x > rect[0] && x < rect[2] && z > rect[1] && z < rect[3]
    };
    let dug: Vec<u32> = all_ids.iter().copied().filter(|&id| inside(id)).collect();
    assert!(!dug.is_empty() && dug.len() < all_ids.len());
    assert_eq!(is_hidden(&lot, &dug), dug.len());
    plants.frame(&mut lot, (256.2, 256.0), [256.0, 160.0, 60.0], false);
    assert_eq!(
        is_hidden(&lot, &dug),
        dug.len(),
        "shown by its square: still dug"
    );
    plants.dig(&mut lot, None);
    let now: Vec<u32> = all_ids
        .iter()
        .map(|&id| lot.core.instances.get(id).flags & flags::HIDDEN)
        .collect();
    assert_eq!(now, was);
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
    renderer.frame(0.0, 0.0, |frame| {
        lot.draw(frame, &camera, &light, (320, 180))
    });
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
    // Taken off and placed again (the woods grown again): every instance freed and made again, in the same region.
    let (rows, region) = (lot.core.instances.table.rows.len(), plants.region);
    let kept = plants.take_off(&mut lot);
    assert_eq!(kept, region);
    plants.instances = 0;
    plants.attach_in(&mut lot, &renderer.gpu, kept);
    assert_eq!(plants.region, region);
    assert_eq!(plants.instances, all * 2 + trees);
    assert_eq!(
        lot.core.instances.table.rows.len(),
        rows,
        "the freed rows used again"
    );
}

/// The committed oak's far version (`web/public/assets/models/trees/oak.far.glb`) as the woods' template, with its
/// finishes as the manifest has them.
fn oak() -> Option<Scene> {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/assets/models/trees/oak.far.glb"
    );
    let bytes = std::fs::read(root).ok()?;
    let finish = |key: &str| -> Option<client_base::assets_types::MaterialEntry> {
        let v = match key {
            "material.finish.foliage" => {
                serde_json::json!({"type": "material", "color": "#FFFFFF", "texture": "textures/foliage/albedo.jpg", "uvScale": 0.8, "roughness": 0.9, "metallic": 0})
            }
            "material.finish.bark" => {
                serde_json::json!({"type": "material", "color": "#FFFFFF", "texture": "textures/bark/albedo.jpg", "metallic": 0})
            }
            _ => return None,
        };
        serde_json::from_value(v).ok()
    };
    let materials: serde_json::Map<String, serde_json::Value> =
        ["bark", "leaf", "leaf2", "leaf3", "leaf4", "leaf5"]
            .iter()
            .map(|m| {
                let f = if *m == "bark" {
                    "material.finish.bark"
                } else {
                    "material.finish.foliage"
                };
                (m.to_string(), serde_json::json!({ "finish": f }))
            })
            .collect();
    let entry: client_scene::model_entry::ModelEntryX = serde_json::from_value(
        serde_json::json!({ "type": "model", "url": "oak.glb", "materials": materials }),
    )
    .ok()?;
    let file = crate::assets::model::read(&bytes).ok()?;
    let mut scene = Scene::default();
    scene.template(&entry, &file, &finish);
    Some(scene)
}

/// The bake's pixels as `tools`' golden run made them (`/tmp`-run `bun` on `impostors.ts`'s own functions): a disc a
/// tile, the same in every band, its texels from a hash.
fn golden_pixels() -> Vec<u8> {
    let (w, t) = (cards::WIDTH, cards::TILE);
    let mut px = vec![0u8; w * cards::HEIGHT * cards::BANDS * 4];
    for y in 0..cards::HEIGHT * cards::BANDS {
        for x in 0..w {
            let tile = (y % cards::HEIGHT) / t * 8 + x / t;
            let (cx, cy, r) = (
                40 + (tile * 7) % 48,
                50 + (tile * 13) % 30,
                20 + (tile * 5) % 25,
            );
            let (dx, dy) = ((x % t) as i64 - cx as i64, (y % t) as i64 - cy as i64);
            if dx * dx + dy * dy > (r * r) as i64 {
                continue;
            }
            for c in 0..4u32 {
                let h = (x as u32).wrapping_mul(73_856_093)
                    ^ (y as u32).wrapping_mul(19_349_663)
                    ^ (c + 1).wrapping_mul(83_492_791);
                let k = h >> 13;
                px[(y * w + x) * 4 + c as usize] = if c == 3 {
                    1 + (k % 255) as u8
                } else {
                    (k % 256) as u8
                };
            }
        }
    }
    px
}

fn fnv(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// `fit`, `compose` and `bleed` against `pc/impostors.ts`'s own (goldens: its functions run by `bun` on
/// `golden_pixels`: every output's FNV-1a hash and five texels).
#[test]
fn the_pictures_are_made_as_the_ts_makes_them() {
    let px = golden_pixels();
    assert_eq!(fnv(&px), 2_697_777_737, "the input");
    let (drop, half) = cards::fit(&px, 7.5).expect("drawn");
    assert!(
        (f64::from(drop) - 0.313_712_936_294_235_86).abs() < 1e-6,
        "{drop}"
    );
    assert!((f64::from(half) - 7.639_453_125).abs() < 1e-6, "{half}");
    assert!(cards::fit(&vec![0; px.len()], 7.5).is_none());
    type Texels = [[u8; 4]; 5];
    let cases: [(&str, usize, bool, u32, Texels); 4] = [
        (
            "day",
            0,
            false,
            3_941_454_170,
            [
                [162, 151, 103, 0],
                [64, 64, 192, 0],
                [0, 0, 0, 0],
                [217, 137, 121, 255],
                [238, 190, 78, 0],
            ],
        ),
        (
            "night",
            1,
            false,
            1_535_773_493,
            [
                [169, 139, 110, 0],
                [53, 37, 213, 0],
                [0, 0, 0, 0],
                [212, 132, 116, 255],
                [233, 185, 73, 0],
            ],
        ),
        (
            "normals",
            0,
            true,
            494_249_663,
            [
                [118, 119, 155, 0],
                [241, 176, 91, 0],
                [0, 0, 0, 0],
                [115, 83, 198, 255],
                [68, 114, 240, 0],
            ],
        ),
        (
            "surface",
            3,
            false,
            2_911_066_447,
            [
                [151, 134, 118, 0],
                [47, 47, 207, 0],
                [0, 0, 0, 0],
                [238, 190, 78, 255],
                [224, 176, 64, 0],
            ],
        ),
    ];
    for (name, band, normals, hash, texels) in cases {
        let out = cards::compose(&px, band, normals);
        for ((x, y), want) in [(60, 64), (200, 70), (900, 200), (38, 50), (17, 60)]
            .into_iter()
            .zip(texels)
        {
            assert_eq!(
                out[(y * cards::WIDTH + x) * 4..][..4],
                want,
                "{name} at {x}, {y}"
            );
        }
        assert_eq!(fnv(&out), hash, "{name}");
    }
}

/// The levels as the GPU makes today's pictures': each texel the mean of four, a colour's decoded first; down to one.
#[test]
fn the_mipmaps_are_averaged_as_the_gpu_averages_them() {
    let srgb = cards::Srgb::default();
    for b in 0..=255u8 {
        assert_eq!(srgb.encode(srgb.linear[usize::from(b)]), b);
    }
    // Two black texels and two white of four: half the light is 188 encoded, half the bytes 128; the opacity plain.
    let mut level = vec![0u8; cards::WIDTH * cards::HEIGHT * 4];
    for (i, t) in level.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let v = if i % 2 == 0 { 255 } else { 0 };
        *t = [v, v, v, v];
    }
    let colour = cards::mipmaps(level.clone(), true, &srgb);
    let plain = cards::mipmaps(level, false, &srgb);
    assert_eq!(colour.len(), 11);
    assert_eq!(
        (colour[1].len(), colour[8].len(), colour[10].len()),
        (512 * 128 * 4, 4 * 4, 4)
    );
    assert_eq!(colour[1][..4], [188, 188, 188, 128]);
    assert_eq!(plain[1][..4], [128, 128, 128, 128]);
    assert_eq!(colour[10][..4], [188, 188, 188, 128]);
    // A picture's data layers are stored encoded: read back decoded, a value is itself.
    let px = golden_pixels();
    let surface = cards::picture(&px, 3, &srgb);
    let plain = cards::compose(&px, 3, false);
    let at = (50 * cards::WIDTH + 38) * 4;
    for c in 0..3 {
        let read = srgb.linear[usize::from(surface[0][at + c])] * 255.0;
        assert!(
            (read - f32::from(plain[at + c])).abs() < 1.6,
            "{read} {}",
            plain[at + c]
        );
    }
    assert_eq!(
        cards::picture(&px, 0, &srgb)[0],
        cards::compose(&px, 0, false),
        "a colour as drawn"
    );
}

/// A lot of `scene` and `plants`, its cards reserved, the plants attached.
fn lot_of(
    renderer: &mut crate::frame::Renderer,
    layouts: &Layouts,
    set: &Set,
    scene: &mut Scene,
    plants: &mut Plants,
) -> Lot {
    plants.reserve_cards(scene);
    let sun = test_sun(renderer, [0.0; 3], 30.0);
    let Ok(mut lot) = Lot::new(
        &renderer.gpu,
        layouts,
        set,
        scene,
        &[],
        [0.0; 3],
        600.0,
        sun,
    ) else {
        panic!("a lot");
    };
    plants.attach(&mut lot, &renderer.gpu);
    lot
}

/// Two oaks, a square each (so the model has cards).
fn two_oaks(scene: &Scene) -> Plants {
    let mut m = [0.0f32; 16];
    (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
    let mut beside = m;
    beside[12] = 9.0;
    let square = super::Square {
        x: 0.0,
        z: 0.0,
        part: Part::FarWoods,
        shown: true,
        ids: Vec::new(),
        casts: false,
        always: false,
    };
    Plants {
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
        baker: None,
        instances: 0,
        dug: Vec::new(),
        lawn_hidden: Vec::new(),
        whole: false,
    }
}

/// The oak's card baked on this machine's GPU by the plants' own rows: drawn loosely, then framed to the tree; every
/// tile of every band a crown in its middle, clear at its corners; the leaves green by day, another colour by night,
/// their normals towards the eye, their share of the tint whole; then its four pictures in, its row written.
#[test]
fn an_oaks_card_is_baked_on_the_gpu() {
    let Some(mut renderer) = renderer(320, 180) else {
        eprintln!("no adapter: skipped");
        return;
    };
    let mut scene = oak().expect("the oak's far version");
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut plants = two_oaks(&scene);
    let mut lot = lot_of(&mut renderer, &layouts, &set, &mut scene, &mut plants);
    assert_eq!((plants.cards.len(), plants.baking()), (1, 0));
    plants.start_bake(&renderer.gpu, &layouts, &set, &lot);
    assert_eq!(plants.baking(), 1);
    let started = std::time::Instant::now();
    let mut steps = 0;
    let kept = loop {
        let baker = plants.baker.as_mut().expect("baking");
        let done = baker.step(&renderer.gpu, &mut lot, false);
        steps += 1;
        let _ = renderer
            .gpu
            .device
            .poll(crate::device::wgpu::PollType::wait_indefinitely());
        if done == Some(0) {
            break std::mem::take(&mut baker.kept);
        }
        assert!(steps < 20, "the bake ends");
    };
    let busy = plants.baker.as_ref().expect("baking").busy_ms;
    eprintln!(
        "the oak's card: {steps} steps, {:.0} ms ({:.1} ms of steps, {:.1} the longest)",
        started.elapsed().as_secs_f64() * 1e3,
        busy.0,
        busy.1
    );
    // Two drawings: the second framed to the crown, within the first.
    assert_eq!(kept.len(), 2);
    let ((m0, h0, _), (middle, half, px)) = (&kept[0], &kept[1]);
    let (lo, hi) = scene.bounds(0);
    assert_eq!((*m0, *h0), cards::loose(lo, hi));
    assert!(
        *half < *h0 * cards::FRAMED && *middle > lo[1] && *middle < hi[1],
        "{middle} {half}"
    );
    let fitted = cards::fit(px, *half).expect("drawn");
    assert!(
        fitted.0.abs() < 0.05 && (fitted.1 / half - 1.0).abs() < 0.02,
        "framed: {fitted:?}"
    );
    let at = |x: usize, y: usize| &px[(y * cards::WIDTH + x) * 4..][..4];
    for band in 0..cards::BANDS {
        for row in 0..cards::ROWS {
            for k in 0..cards::COLUMNS {
                let (x0, y0) = (k * cards::TILE, band * cards::HEIGHT + row * cards::TILE);
                let covered = (0..cards::TILE * cards::TILE)
                    .filter(|i| at(x0 + i % cards::TILE, y0 + i / cards::TILE)[3] > 0)
                    .count();
                assert!(
                    covered > cards::TILE * cards::TILE / 8,
                    "band {band} row {row} side {k}: {covered}"
                );
                assert_eq!(at(x0, y0)[3], 0);
                assert_eq!(at(x0 + cards::TILE / 2, y0 + cards::TILE / 2)[3], 255);
            }
        }
    }
    let middle_of = |band: usize| at(cards::TILE / 2, band * cards::HEIGHT + cards::TILE / 3);
    let (day, night, normal, surface) = (middle_of(0), middle_of(1), middle_of(2), middle_of(3));
    assert!(day[1] > day[0] && day[1] > day[2], "{day:?}");
    assert!(night != day, "{night:?}");
    // (No occlusion map on the far version, the foliage's roughness 0.9, most of the tint taken.)
    assert!(
        surface[2] > 100 && surface[0] == 255 && surface[1].abs_diff(26) <= 1,
        "{surface:?}"
    );
    // (The normal as drawn is in game space: from the first side, x towards the eye.)
    assert!(normal[0] > 128 || normal[1] > 128, "{normal:?}");
    let composed = cards::compose(px, 0, true);
    assert!(
        composed[(cards::TILE / 3 * cards::WIDTH + cards::TILE / 2) * 4 + 2] > 128,
        "towards the eye"
    );
    // (`a_far_oak_is_drawn_as_its_card` has the pictures in their layers and the cards shown.)
    assert_eq!(plants.baking(), 0);
}

/// Baked wide (several cards drawn at once, a town made behind a panel: U-07T), the oak's drawings and its card are the
/// ones baked a card at a time.
#[test]
fn a_card_baked_wide_is_the_one_baked_a_card_at_a_time() {
    let Some(mut renderer) = renderer(320, 180) else {
        eprintln!("no adapter: skipped");
        return;
    };
    let mut scene = oak().expect("the oak's far version");
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut plants = two_oaks(&scene);
    let mut lot = lot_of(&mut renderer, &layouts, &set, &mut scene, &mut plants);
    let mut bake = |wide: bool| {
        plants.start_bake(&renderer.gpu, &layouts, &set, &lot);
        for _ in 0..20 {
            let baker = plants.baker.as_mut().expect("baking");
            let done = baker.step(&renderer.gpu, &mut lot, wide);
            let _ = renderer
                .gpu
                .device
                .poll(crate::device::wgpu::PollType::wait_indefinitely());
            if done == Some(0) {
                return std::mem::take(&mut baker.kept);
            }
        }
        panic!("the bake ends");
    };
    let one = bake(false);
    let wide = bake(true);
    assert_eq!(one.len(), 2);
    assert!(one == wide, "the same drawings");
}

/// Two oaks 265 m off, a square each:/// Two oaks 265 m off, a square each: in the town view their cards are drawn where the trees were (about as many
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
    let mut plants = two_oaks(&scene);
    let mut lot = lot_of(&mut renderer, &layouts, &set, &mut scene, &mut plants);
    plants.start_bake(&renderer.gpu, &layouts, &set, &lot);
    for _ in 0..20 {
        if plants
            .bake(&renderer.gpu, &mut lot, &mut || false)
            .is_some()
        {
            break;
        }
        let _ = renderer
            .gpu
            .device
            .poll(crate::device::wgpu::PollType::wait_indefinitely());
    }
    assert!(plants.cards[0].baked);
    let camera = Camera {
        eye: [0.0, 130.0, -230.0],
        target: [0.0, 4.0, 0.0],
        fov: 0.12,
        near: 1.0,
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
    let mut shot = |plants: &mut Plants, lot: &mut Lot, town: bool, t: f64| {
        plants.framed = None;
        plants.frame(lot, (0.0, 0.0), camera.eye.map(f64::from), town);
        lot.plan(&mut renderer.budget, &light);
        renderer.gate.scene_changed();
        renderer.frame(t, 0.0, |frame| lot.draw(frame, &camera, &light, (320, 180)));
        renderer.gate.scene_changed();
        renderer.frame(t + 16.0, 0.0, |frame| {
            lot.draw(frame, &camera, &light, (320, 180))
        });
        crate::gpu::measure::tests::picture(&renderer)
    };
    // (Nothing: the square past its reach.)
    plants.far = [-1.0; 2];
    let empty = shot(&mut plants, &mut lot, false, 0.0);
    plants.far = [10_000.0; 2];
    let covered = |p: &[u8]| {
        p.as_chunks::<4>()
            .0
            .iter()
            .zip(empty.as_chunks::<4>().0)
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 8))
            .count()
    };
    let tree = shot(&mut plants, &mut lot, false, 100.0);
    let card = shot(&mut plants, &mut lot, true, 200.0);
    let (t, c) = (covered(&tree), covered(&card));
    eprintln!("tree {t} px, card {c} px");
    assert!(t > 300, "the tree drawn: {t}");
    assert!(
        c > t / 2 && c < t * 2,
        "the card covers about the tree: {c} against {t}"
    );
}

/// A template's heaviest mesh is counted a material (the TS's meshes), whatever part its kind merged it into.
#[test]
fn a_templates_heaviest_mesh_is_a_materials_triangles() {
    let v = |slot: u16| Vertex {
        position: [0.0; 3],
        normal: [0, 32767, 0],
        slot,
        colour: [255; 4],
        uv: [0.0; 2],
    };
    let part = |slots: &[u16]| LotPart {
        kind: Kind::Leaves,
        vertices: slots.iter().flat_map(|&s| [v(s); 3]).collect(),
        indices: (0..slots.len() as u32 * 3).collect(),
        cuts: Vec::new(),
    };
    // Slot 4: two triangles in one part and one in another; slot 7: two.
    assert_eq!(
        crate::lot::mesh_triangles(&[part(&[4, 7, 4, 7]), part(&[4])]),
        3
    );
    assert_eq!(crate::lot::mesh_triangles(&[]), 0);
}
