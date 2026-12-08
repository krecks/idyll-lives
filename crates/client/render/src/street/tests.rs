//! The street drawn: the `neighbourGlass` counterpart (the panes a set at a time are the mesh one geometry of them all
//! gives), and through the renderer on the machine's GPU: a town of the street tests (`streetChunks.test.ts`'s) planned
//! and attached to a lot, lit by day and by night (pane sets written a bit at a time, nothing recorded again),
//! streamed (groups up hidden within the byte budget, shown together), and what it costs a frame.

use super::*;
use crate::frame::Diag;
use crate::gpu::measure::tests::renderer;
use crate::lot::{Camera, Light};
use crate::pipelines::{How, Key, Layouts, Set};
use client_base::render_types::{Shading, WallMode};
use client_scene::street::panes::{concat_mesh_data, pane_data};
use serde_json::{Value, json};

// ---- neighbourGlass.test.ts's counterpart ----

/// The TS test's sets: three sets of panes, coloured and cut their own ways, one empty.
fn sets() -> Vec<Geo> {
    let mut sets: Vec<Geo> = (0..3)
        .map(|k| {
            let mut g = Geo::new();
            g.color(if k > 0 { "#336699" } else { "#ffffff" }, 1.0);
            for i in 0..=k {
                let (i, k) = (i as f64, k as f64);
                g.poly(
                    &[
                        [i, 0.0, k],
                        [i + 1.0, 0.0, k],
                        [i + 1.0, 1.0, k],
                        [i, 1.0, k],
                    ],
                    [0.0, 0.0, 1.0],
                    None,
                    None,
                    None,
                );
            }
            g
        })
        .collect();
    sets.push(Geo::new());
    sets
}

#[test]
fn the_neighbours_glass_a_set_at_a_time_is_one_geometrys_mesh_of_them() {
    let sets = sets();
    let panes: Vec<Panes> = sets.iter().map(|g| panes_of(g, 7)).collect();
    let (placed, indices) = pane_mesh(panes.iter());
    let ours: Vec<Vertex> = placed
        .iter()
        .flat_map(|s| s.vertices.iter().copied())
        .collect();
    // One geometry of them all, as the street would draw it whole.
    let mut all = Geo::new();
    for g in &sets {
        all.append(g);
    }
    let whole = panes_of(&all, 7);
    assert_eq!(ours, whole.0);
    assert_eq!(indices, whole.1);
    // The very arrays the TS's mesh has (`concatMeshData` of each set's `paneData`): positions, normals, uvs, the
    // glass's one colour, its triangles (wound as every mesh here is).
    let joined = concat_mesh_data(&sets.iter().map(pane_data).collect::<Vec<_>>()).unwrap();
    assert_eq!(ours.len(), joined.positions.len() / 3);
    for (i, v) in ours.iter().enumerate() {
        assert_eq!(v.position, [0, 1, 2].map(|k| joined.positions[i * 3 + k]));
        assert_eq!(v.uv, [0, 1].map(|k| joined.uvs[i * 2 + k]));
        assert_eq!(
            v.colour,
            [0, 1, 2, 3].map(|k| joined.colors.as_ref().unwrap()[i * 4 + k])
        );
        assert_eq!(
            v.normal,
            [0, 1, 2].map(|k| snorm(f64::from(joined.normals[i * 3 + k])))
        );
        assert_eq!(v.slot, 7);
    }
    let mut theirs: Vec<u32> = match &joined.indices {
        client_scene::geometry::Indices::U16(i) => i.iter().map(|&x| u32::from(x)).collect(),
        client_scene::geometry::Indices::U32(i) => i.clone(),
    };
    crate::lot::wound(&ours, &mut theirs);
    assert_eq!(indices, theirs);
    // Each set's range is where its own vertices are: a set lit is its range written again, nothing else.
    for (s, p) in placed.iter().zip(&panes) {
        assert_eq!(&ours[s.first as usize..][..p.0.len()], &p.0[..]);
    }
    assert!(placed[3].vertices.is_empty());
}

// ---- the town through the renderer ----

const LOTS: usize = 12;
const LOT_W: f64 = 20.0;

/// `streetChunks.test.ts`'s town: lots along both sides of a road along x at z = 23, a public lot, benches.
fn town() -> WorldStructure {
    let (mut plots, mut paths, mut facing, mut openings) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for i in 0..LOTS {
        for north in [true, false] {
            let x = i as f64 * LOT_W;
            let z = if north { 0.0 } else { 26.0 };
            let id = plots.len();
            let house = if north {
                json!([x + 3.0, 5, x + 13.0, 14])
            } else {
                json!([x + 4.0, 31, x + 14.0, 40])
            };
            let door = x + 8.0;
            let public = i == 5 && north;
            let mut p = json!({ "id": id, "name": id.to_string(), "x": x, "z": z, "w": LOT_W, "d": 20,
                "public": public, "entry": [door + 0.5, if north { 18 } else { 28 }] });
            if !public {
                p["house"] = house;
                // A window in the house's front wall, so its glass glows at night.
                let wz = if north { 14 } else { 31 };
                openings.push(json!({ "axis": "h", "x": x + 6.0, "z": wz, "kind": "window" }));
            }
            plots.push(p);
            paths.push(if north {
                json!({ "x": door, "z": 14, "w": 1, "d": 6 })
            } else {
                json!({ "x": door, "z": 26, "w": 1, "d": 5 })
            });
            paths.push(if north {
                json!({ "x": x + 14.6, "z": 9.6, "w": 3, "d": 10.4 })
            } else {
                json!({ "x": x + 15.6, "z": 26, "w": 3, "d": 10.4 })
            });
            facing.push(if north { 2 } else { 0 });
        }
    }
    let (w, d) = (LOTS as f64 * LOT_W, 46.0);
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    let objects: Vec<Value> = [(1.0, 44.0, 2.0), (2.0, 61.0, 30.0), (3.0, 141.0, 3.0)]
        .iter()
        .map(|(id, x, z)| {
            json!({ "id": id, "def": "gardenBench", "x": x, "z": z, "w": 2, "d": 1, "rot": 0, "quality": 0,
                "sellValue": null })
        })
        .collect();
    serde_json::from_value(json!({ "version": 0, "lotVersion": 0, "mode": "living", "exits": [], "sims": [],
        "households": [], "walls": [], "openings": openings, "objects": objects,
        "meshes": { "walls": m, "wallsLow": m, "floors": m },
        "width": w, "depth": d, "plots": plots, "rooms": vec![0; (w * d) as usize],
        "meta": { "kind": "town", "name": "Test", "streets": [], "paths": paths, "facing": facing, "seed": 1,
            "roads": [{ "points": [[-10, 23], [w + 10.0, 23]], "width": 6, "ends": ["out", "out"] }] } }))
    .expect("a world")
}

fn source() -> Source {
    Source {
        has: Box::new(|_| true),
        vary: Box::new(|_| 0.0),
        look: Box::new(|_| {
            Some(ObjectLook {
                model: "model.gardenBench".into(),
                footprint: [2.0, 1.0],
                stand_in: client_scene::model_entry::StandIn {
                    layer: None,
                    radius: 0.0,
                },
            })
        }),
        fence_styles: Vec::new(),
        planner: HousePlanner::new(),
    }
}

/// The street planned whole for `focus`.
fn planned(street: &mut Street, world: &Rc<WorldStructure>, focus: f64) {
    street.set_world(world.clone(), focus, source);
    while street.plan(&|_| None, &|| 0.0, &mut || true) {}
    assert!(street.is_planned());
}

struct Shot {
    renderer: crate::frame::Renderer,
    layouts: Layouts,
    set: Set,
}

fn shot() -> Option<Shot> {
    let renderer = renderer(480, 270)?;
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    Some(Shot {
        renderer,
        layouts,
        set,
    })
}

const CENTRE: [f32; 3] = [120.0, 0.0, 23.0];

fn lot_with(s: &mut Shot, street: &mut Street) -> Lot {
    let mut scene = Scene::default();
    street.register(&mut scene);
    let sun = crate::lot::test_sun(&mut s.renderer, CENTRE, 60.0);
    let mut lot = Lot::new(
        &s.renderer.gpu,
        &s.layouts,
        &s.set,
        &scene,
        &[],
        CENTRE,
        10.0,
        sun,
    )
    .expect("made");
    street.attach(&mut lot, &s.renderer.gpu);
    lot
}

const CAMERA: Camera = Camera {
    eye: [60.0, 30.0, -30.0],
    target: CENTRE,
    fov: 0.8,
    near: 0.3,
    far: 800.0,
};

fn draw(s: &mut Shot, lot: &mut Lot, minute: f64, now: f64) {
    draw_from(s, lot, &CAMERA, minute, now);
}

fn draw_from(s: &mut Shot, lot: &mut Lot, camera: &Camera, minute: f64, now: f64) {
    let light = Light {
        minute,
        shading: Shading::Soft,
        diag: Diag::default(),
        fog: None,
        walls: WallMode::Cutaway,
        page: false,
    };
    s.renderer.gate.scene_changed();
    lot.plan(&mut s.renderer.budget, &light);
    s.renderer
        .frame(now, 0.0, |f| lot.draw(f, camera, &light, (480, 270)));
}

fn lamps_at(minute: f64) -> f64 {
    let mut lit = client_scene::environment::Lighting::default();
    client_scene::environment::lighting_at(minute, &client_scene::look::LOOK, &mut lit);
    lit.lamps
}

#[test]
fn the_town_is_drawn_by_group_and_lit_a_pane_set_at_a_time() {
    let world = Rc::new(town());
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, 0.0);
    let Some(mut s) = shot() else {
        return;
    };
    let mut lot = lot_with(&mut s, &mut street);
    let st = street.stats();
    // 240 m of town in 64 m chunks (and the road's end past x = 0): a group a 128 m, every chunk drawn.
    assert!(st.chunks >= 4, "{st:?}");
    assert!(st.groups >= 2 && st.groups < st.chunks, "{st:?}");
    assert!(st.upload_last > 0);
    draw(&mut s, &mut lot, 13.0 * 60.0, 16.0);
    let day = lot.draws.0;
    assert!(day > 4, "the street's batches are drawn: {day}");
    // Night: the lamps' glass glows, pools come, the panes go into the lit glass a set at a time.
    let night = 22.0 * 60.0;
    let glow = [1.0, 0.8, 0.5];
    assert!(street.set_light(
        &mut lot,
        &s.renderer.gpu,
        lamps_at(night),
        glow,
        night,
        2.0,
        2000.0
    ));
    let written = street.stats().panes_written;
    assert!(
        written > 0,
        "some panes are lit at 22:00: {} houses, lamps {}",
        street.houses(),
        lamps_at(night)
    );
    draw(&mut s, &mut lot, night, 2016.0);
    let recorded = side_rerecorded(&lot);
    // Later that night nobody is up in the homes: their sets written again; no bundle is recorded again.
    street.set_up(&vec![false; street.houses()]);
    assert!(street.set_light(
        &mut lot,
        &s.renderer.gpu,
        lamps_at(night),
        glow,
        night,
        2.0,
        3100.0
    ));
    assert!(street.stats().panes_written > written);
    draw(&mut s, &mut lot, night, 3116.0);
    assert_eq!(
        side_rerecorded(&lot),
        recorded,
        "a pane set's bit records nothing"
    );
    // (Within the second: nothing is written again.)
    street.set_up(&vec![true; street.houses()]);
    let now = street.stats().panes_written;
    street.set_light(
        &mut lot,
        &s.renderer.gpu,
        lamps_at(night),
        glow,
        night,
        2.0,
        3500.0,
    );
    assert_eq!(street.stats().panes_written, now);
    assert_eq!(crate::pipelines::made_in_play(), 0);
}

/// Bundles of the side core recorded again so far.
fn side_rerecorded(lot: &Lot) -> u64 {
    lot.side.as_ref().map_or(0, |s| s.draws.rerecorded)
}

#[test]
fn a_lot_built_again_takes_the_street_as_it_is() {
    let world = Rc::new(town());
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, 0.0);
    let Some(mut s) = shot() else {
        return;
    };
    let lot = lot_with(&mut s, &mut street);
    let first = street.stats().upload_last;
    assert!(first > 0);
    // The focus next door: a new lot takes the last one's side core; only the groups planned again go up.
    street.new_build();
    planned(&mut street, &world, 2.0);
    let (sun, lamp, picture) = lot.into_parts();
    assert!(lamp.is_none());
    let mut scene = Scene::default();
    street.register(&mut scene);
    let mut lot = Lot::new(
        &s.renderer.gpu,
        &s.layouts,
        &s.set,
        &scene,
        &[],
        CENTRE,
        10.0,
        sun,
    )
    .expect("made");
    lot.set_picture(&s.renderer.gpu, picture);
    let swaps = street.stats().swaps;
    street.attach(&mut lot, &s.renderer.gpu);
    let st = street.stats();
    assert!(
        st.swaps > swaps && (st.swaps - swaps) as usize <= 2,
        "{st:?}"
    );
    assert!(
        st.upload_last < first,
        "{} of {first} bytes up again",
        st.upload_last
    );
    draw(&mut s, &mut lot, 13.0 * 60.0, 16.0);
    assert!(lot.draws.0 > 4);
    assert_eq!(crate::pipelines::made_in_play(), 0);
}

#[test]
fn a_focus_moving_next_door_plans_only_its_chunks_and_streaming_swaps_groups_whole() {
    let world = Rc::new(town());
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, 0.0);
    let all = street.stats().chunks;
    // The focus next door: only the chunks round the two lots planned again.
    street.new_build();
    planned(&mut street, &world, 2.0);
    let again = street.stats().planned;
    assert!((1..=3).contains(&again), "{again} of {all} planned again");
    // Back on the first lot: its plans are kept.
    street.new_build();
    planned(&mut street, &world, 0.0);
    assert_eq!(street.stats().planned, 0, "the last plans are kept");
    let Some(mut s) = shot() else {
        return;
    };
    // Streaming: only the west chunks in full, the rest as the far LOD.
    let west = [
        client_base::chunks::chunk_at(10.0, 10.0),
        client_base::chunks::chunk_at(10.0, 40.0),
    ];
    street.set_chunks(Some(&west));
    while street.plan(&|_| None, &|| 0.0, &mut || true) {}
    let mut lot = lot_with(&mut s, &mut street);
    let first = street.stats();
    assert!(
        first.streamed && first.groups == 1 && first.far >= 1,
        "{first:?}"
    );
    draw(&mut s, &mut lot, 13.0 * 60.0, 16.0);
    // The camera goes east: every chunk asked for, planned, uploaded hidden a group a frame, shown together.
    street.set_chunks(None);
    while street.plan(&|_| None, &|| 0.0, &mut || true) {}
    let mut frames = 0;
    while !street.stream(&mut lot, &s.renderer.gpu, 1) {
        frames += 1;
        assert!(frames < 10);
        // (Meanwhile the old groups are what is shown.)
        assert_eq!(street.stats().groups, 1);
        // The hour turns while they wait: the new plans' pane sets go into the meshes made of them, never into the
        // old group's, which is smaller (`Lot::side_rewrite` holds a set within its mesh).
        let minute = if frames % 2 == 1 {
            22.0 * 60.0
        } else {
            13.0 * 60.0
        };
        street.set_light(
            &mut lot,
            &s.renderer.gpu,
            lamps_at(minute),
            [1.0, 0.8, 0.5],
            minute,
            2.0,
            f64::from(frames) * 2000.0,
        );
        draw(
            &mut s,
            &mut lot,
            13.0 * 60.0,
            32.0 + f64::from(frames) * 16.0,
        );
    }
    let after = street.stats();
    assert!(
        frames >= 1,
        "the new groups took more than one frame's budget"
    );
    assert!(after.groups >= 2 && after.far == 0, "{after:?}");
    assert_eq!(
        (after.swaps - first.swaps) as usize,
        after.groups,
        "every group came in one swap"
    );
    draw(&mut s, &mut lot, 13.0 * 60.0, 400.0);
    assert_eq!(crate::pipelines::made_in_play(), 0);
}

/// Another layout of the same land taken on with its plans kept (New game's stage's edited town, U-07H): a lot gone
/// plans only the chunks round it again; without keeping, every chunk.
#[test]
fn an_edited_town_taken_on_keeping_plans_plans_only_what_the_edit_changed() {
    let world = Rc::new(town());
    let mut edited = town();
    // (The last lot gone, its id with it: another layout.)
    edited.plots.pop();
    let edited = Rc::new(edited);
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, NO_FOCUS);
    let all = street.stats().chunks;
    street.new_build();
    street.set_world_keeping(edited.clone(), NO_FOCUS, source, true, None);
    while street.plan(&|_| None, &|| 0.0, &mut || true) {}
    let kept = street.stats().planned;
    assert!((1..all).contains(&kept), "{kept} of {all} planned again");
    street.new_build();
    planned(&mut street, &world, NO_FOCUS);
    street.new_build();
    planned(&mut street, &edited, NO_FOCUS);
    assert_eq!(
        street.stats().planned,
        street.stats().chunks,
        "not kept: all of them"
    );
}

/// What the street adds to a frame on this GPU (`--ignored --nocapture`): the town drawn with and without it, frames
/// back to back at the full clock (as `gpu-budget.md` asks), median of 5 runs of 200.
#[test]
#[ignore]
fn what_the_street_costs_a_frame() {
    let world = Rc::new(town());
    let Some(mut s) = shot() else {
        return;
    };
    let time = |street: &mut Street, s: &mut Shot| -> f64 {
        let mut lot = lot_with(s, street);
        let mut runs = Vec::new();
        for r in 0..5 {
            let t0 = std::time::Instant::now();
            for i in 0..200 {
                draw(s, &mut lot, 13.0 * 60.0, f64::from(r * 200 + i) * 16.0);
            }
            let _ = s
                .renderer
                .gpu
                .device
                .poll(wgpu::PollType::wait_indefinitely());
            runs.push(t0.elapsed().as_secs_f64() * 1000.0 / 200.0);
        }
        runs.sort_by(f64::total_cmp);
        runs[2]
    };
    let without = time(&mut Street::new(Options::default()), &mut s);
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, 0.0);
    let with = time(&mut street, &mut s);
    println!(
        "street: {:.3} ms a frame ({with:.3} with, {without:.3} without)",
        with - without
    );
}

/// The lamps' pools, hidden through the day a street is first lit in, are drawn once night comes (a page opened by
/// day and stepped to the night had none).
#[test]
fn pools_hidden_by_day_are_drawn_by_night() {
    let world = Rc::new(town());
    let night = 22.0 * 60.0;
    let glow = [1.0, 0.8, 0.5];
    let mut drawn = Vec::new();
    for day_first in [false, true] {
        let mut street = Street::new(Options::default());
        planned(&mut street, &world, 0.0);
        let Some(mut s) = shot() else {
            return;
        };
        let mut lot = lot_with(&mut s, &mut street);
        if day_first {
            street.set_light(&mut lot, &s.renderer.gpu, 0.0, glow, 780.0, 2.0, 0.0);
            draw(&mut s, &mut lot, 780.0, 16.0);
        }
        street.set_light(
            &mut lot,
            &s.renderer.gpu,
            lamps_at(night),
            glow,
            night,
            2.0,
            2000.0,
        );
        draw(&mut s, &mut lot, night, 2016.0);
        draw(&mut s, &mut lot, night, 2032.0);
        let pools: Vec<u32> = street.on.values().flat_map(|o| o.pools.clone()).collect();
        assert!(!pools.is_empty());
        let side = lot.side.as_ref().expect("the street's core");
        let hidden = pools
            .iter()
            .filter(|&&i| side.instances.get(i).flags & flags::HIDDEN != 0)
            .count();
        assert_eq!(
            hidden, 0,
            "every pool is shown at night (day first: {day_first})"
        );
        drawn.push(lot.draws.0);
    }
    assert_eq!(
        drawn[0], drawn[1],
        "as many draws at night whether the day came first or not"
    );
}

#[test]
fn the_lots_pools_stay_hidden_with_the_basement_in_view_when_night_falls() {
    // (The viewed lot's front door with a porch: its lamp and the pool under it are the lot's share.)
    let mut world = town();
    world.porches = Some(
        serde_json::from_value(json!([{ "plot": 0, "axis": "h", "x": 8, "z": 14, "out": 1 }]))
            .expect("a porch"),
    );
    let world = Rc::new(world);
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, 0.0);
    let Some(mut s) = shot() else {
        return;
    };
    let mut lot = lot_with(&mut s, &mut street);
    let pools = street
        .lot_share
        .as_ref()
        .map(|l| l.pools.clone())
        .unwrap_or_default();
    assert!(
        !pools.is_empty(),
        "the viewed lot's porch has a pool of lamplight"
    );
    let hidden = |lot: &Lot| {
        let side = lot.side.as_ref().expect("the street's core");
        pools
            .iter()
            .filter(|&&i| side.instances.get(i).flags & flags::HIDDEN != 0)
            .count()
    };
    street.set_light(&mut lot, &s.renderer.gpu, 0.0, [1.0; 3], 780.0, 2.0, 0.0);
    street.show_lot(&mut lot, false);
    let night = 22.0 * 60.0;
    street.set_light(
        &mut lot,
        &s.renderer.gpu,
        lamps_at(night),
        [1.0; 3],
        night,
        2.0,
        2000.0,
    );
    assert_eq!(hidden(&lot), pools.len(), "none over the pit at night");
    street.show_lot(&mut lot, true);
    assert_eq!(
        hidden(&lot),
        0,
        "all back with the ground storey (no wall cut)"
    );
}

/// A lot the town gives no street side (a lone plot, the bench states' `review-stage`): it is laid out all the same, so
/// the viewed lot's share — its porch, its dressing — is planned and drawn. The street had left such a plot out, and
/// with it the only thing that draws a porch in game mode.
#[test]
fn a_lone_plot_with_no_street_side_still_gets_its_share_planned() {
    let mut world = town();
    world.plots.truncate(1);
    // (No roads and nothing said of a facing: as the bench states' worlds have it.)
    world.meta = None;
    world.porches = Some(
        serde_json::from_value(json!([{ "plot": 0, "axis": "h", "x": 8, "z": 14, "out": 1 }]))
            .expect("a porch"),
    );
    let world = Rc::new(world);
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, 0.0);
    let id = street
        .layout
        .as_ref()
        .and_then(|l| l.town.focus_chunk(0.0))
        .expect("the lone lot's chunk");
    let plan = street
        .planned
        .get(&(id as i64))
        .and_then(|l| l.first())
        .expect("its chunk planned");
    let lot = plan.lot.as_ref().expect("the viewed lot's share planned");
    assert!(
        !lot.parts.is_empty(),
        "the porch and the dressing are in the share"
    );
}

/// A big mesh is cut into one a 32 m square, every triangle kept with its corners and its wall cuts; a small one
/// stays whole.
#[test]
fn a_groups_big_mesh_is_cut_by_square_and_a_small_one_is_not() {
    let corner = |x: f32, z: f32| Vertex {
        position: [x, 0.0, z],
        normal: [0, 32767, 0],
        slot: 3,
        colour: [255; 4],
        uv: [x, z],
    };
    // Triangles along x from 0 to 96 m: three squares of 32 m.
    let n = SPLIT_FROM as u32;
    let mut part = Part {
        kind: Kind::House,
        vertices: Vec::new(),
        indices: Vec::new(),
        cuts: Vec::new(),
    };
    for t in 0..n {
        let x = 96.0 * t as f32 / n as f32;
        part.vertices
            .extend([corner(x, 1.0), corner(x + 0.01, 1.0), corner(x, 1.01)]);
        part.cuts.extend([[t as u8, 0, 0, 0]; 3]);
        part.indices.extend([t * 3, t * 3 + 1, t * 3 + 2]);
    }
    let whole = part.clone();
    let runs = cut(&mut part);
    assert_eq!(runs.len(), 3);
    // (The same vertices, their cuts with them; the triangles a square after another, each run a square's.)
    assert_eq!((&part.vertices, &part.cuts), (&whole.vertices, &whole.cuts));
    assert_eq!(runs[0].1.start, 0);
    assert_eq!(runs[2].1.end as usize, whole.indices.len());
    // (Each run says its square's x: a column is the runs of one x.)
    assert_eq!(runs.iter().map(|r| r.0).collect::<Vec<_>>(), [0, 1, 2]);
    let mut seen = vec![false; n as usize];
    for (square, (_, run)) in runs.iter().enumerate() {
        for t in part.indices[run.start as usize..run.end as usize]
            .as_chunks::<3>()
            .0
        {
            let first = part.vertices[t[0] as usize];
            assert_eq!((first.position[0] / CULL_CELL).floor() as usize, square);
            assert_eq!(*t, [t[0], t[0] + 1, t[0] + 2]);
            assert!(!std::mem::replace(&mut seen[t[0] as usize / 3], true));
        }
    }
    assert!(seen.iter().all(|s| *s));
    let mut small = Part {
        kind: Kind::Opaque,
        vertices: whole.vertices[..300].to_vec(),
        indices: whole.indices[..300].to_vec(),
        cuts: Vec::new(),
    };
    assert!(cut(&mut small).is_empty());
    assert_eq!(small.indices, whole.indices[..300]);
}

/// A cut mesh is whole while every square of it (or the share asked) is in the view, and once whole until one is
/// `JOIN_SLACK` out.
#[test]
fn a_cut_mesh_is_whole_while_all_its_squares_are_in_view() {
    // The cube -1..1 in x and y, 0..1 in z, scaled to 100 m: a view of x and y from -100 to 100.
    let mut m = [0f32; 16];
    (m[0], m[5], m[10], m[15]) = (0.01, 0.01, 0.01, 1.0);
    let planes = crate::gpu::cull::View::new(&m, [0.0; 3], 0, 0, 0).planes;
    let cut = |x: f32, joined: bool| Cut {
        spheres: vec![[0.0, 0.0, 50.0, 5.0], [x, 0.0, 50.0, 5.0]],
        joined,
        ..Cut::default()
    };
    assert!(cut(90.0, false).whole(Some(&planes), 1.0));
    assert!(
        cut(104.0, false).whole(Some(&planes), 1.0),
        "a square across the edge is in view"
    );
    assert!(!cut(106.0, false).whole(Some(&planes), 1.0));
    assert!(
        cut(106.0, true).whole(Some(&planes), 1.0),
        "once whole, until it is the slack out"
    );
    assert!(!cut(106.0 + JOIN_SLACK, true).whole(Some(&planes), 1.0));
    // (A share of the squares: one of the two is half.)
    assert!(cut(300.0, false).whole(Some(&planes), 0.5));
    assert!(!cut(300.0, false).whole(Some(&planes), 0.6));
    // (No view yet, or nothing cut: by square.)
    assert!(!cut(0.0, false).whole(None, 1.0));
    assert!(!Cut::default().whole(Some(&planes), 0.0));
}

/// Out of whole, a column whose every square is in view is drawn in their stead, the others square by square.
#[test]
fn a_column_all_in_view_is_drawn_as_one() {
    let mut m = [0f32; 16];
    (m[0], m[5], m[10], m[15]) = (0.01, 0.01, 0.01, 1.0);
    let planes = crate::gpu::cull::View::new(&m, [0.0; 3], 0, 0, 0).planes;
    // Squares 0, 1 (a column, in view), 2, 3 (a column, its second out), 4 (out, alone); wholes 10, columns 20, 21.
    let x = [0.0, 10.0, 50.0, 300.0, 400.0];
    let mut cut = Cut {
        wholes: vec![10],
        squares: vec![0, 1, 2, 3, 4],
        spheres: x.iter().map(|x| [*x, 0.0, 50.0, 5.0]).collect(),
        columns: vec![(20, 0..2), (21, 2..4)],
        col_on: vec![false; 2],
        ..Cut::default()
    };
    assert!(cut.choose(Some(&planes), 1.0));
    assert!(!cut.joined);
    assert_eq!(cut.col_on, [true, false]);
    let (mut hidden, mut shown, runs) = cut.split();
    hidden.sort();
    shown.sort();
    // (Squares 0 and 1 stay shown, for the sun's map: the cameras leave them out by `IN_RUN`.)
    assert_eq!((hidden, shown), (vec![10, 21], vec![0, 1, 2, 3, 4, 20]));
    assert_eq!(
        runs,
        [(0, true), (1, true), (2, false), (3, false), (4, false)]
    );
    assert!(
        !cut.choose(Some(&planes), 1.0),
        "the same view: nothing changed"
    );
    // Whole: the squares and columns hidden.
    assert!(cut.choose(Some(&planes), 0.2));
    let (hidden, shown, runs) = cut.split();
    assert_eq!((hidden, shown), (vec![0, 1, 2, 3, 4, 20, 21], vec![10]));
    assert!(runs.iter().all(|r| !r.1));
}

/// On the GPU: a group's cut meshes are drawn by square from the lot's camera and whole from high over the town,
/// never both, in fewer draws.
#[test]
fn a_group_all_in_view_is_drawn_whole() {
    let Some(mut s) = shot() else {
        return;
    };
    let world = Rc::new(town());
    let mut street = Street::new(Options::default());
    planned(&mut street, &world, 0.0);
    let mut lot = lot_with(&mut s, &mut street);
    let cuts = street.on.values().map(|on| &on.cut);
    type Columns = Vec<(u32, std::ops::Range<usize>)>;
    let cuts: Vec<(Vec<u32>, Vec<u32>, Columns)> = cuts
        .filter(|c| !c.squares.is_empty())
        .map(|c| (c.wholes.clone(), c.squares.clone(), c.columns.clone()))
        .collect();
    assert!(!cuts.is_empty(), "the test town has a mesh to cut");
    let mut now = 0.0;
    // How many groups are whole from `eye`, each one or the other; and the main view's draws.
    let mut seen = |s: &mut Shot, street: &mut Street, lot: &mut Lot, eye: [f32; 3]| {
        // (The street is told by the view last drawn: a frame, the choice, a frame of it.)
        let camera = Camera { eye, ..CAMERA };
        for _ in 0..2 {
            now += 16.0;
            draw_from(s, lot, &camera, 13.0 * 60.0, now);
            street.join(lot);
        }
        let side = lot.side.as_ref().expect("the street's core");
        let hidden = |ids: &[u32]| {
            ids.iter()
                .filter(|&&i| side.instances.get(i).flags & flags::HIDDEN != 0)
                .count()
        };
        let mut whole = 0;
        for (wholes, squares, columns) in &cuts {
            let (w, q) = (hidden(wholes), hidden(squares));
            // (Out of whole, each square drawn by itself or by its column: never both, never neither.)
            let mut by = vec![0; squares.len()];
            // (A square its column draws only casts: `IN_RUN`.)
            let in_run = |i: u32| side.instances.get(i).flags & flags::IN_RUN != 0;
            for (i, id) in squares.iter().enumerate() {
                by[i] += usize::from(hidden(&[*id]) == 0 && !in_run(*id));
            }
            for (id, r) in columns {
                if hidden(&[*id]) == 0 {
                    by[r.clone()].iter_mut().for_each(|b| *b += 1);
                }
            }
            assert!(
                (
                    w,
                    q,
                    hidden(&columns.iter().map(|c| c.0).collect::<Vec<_>>())
                ) == (0, squares.len(), columns.len())
                    || (w == wholes.len() && by.iter().all(|b| *b == 1)),
                "whole or by column and square, not both: {w} of {}, {q} of {}, {by:?}",
                wholes.len(),
                squares.len()
            );
            whole += usize::from(w == 0);
        }
        assert_eq!(street.stats().joined, whole);
        (whole, side.census(0).len())
    };
    let [x, _, z] = CENTRE;
    let near = seen(&mut s, &mut street, &mut lot, [x, 12.0, z - 4.0]);
    assert_eq!(near.0, 0, "12 m over the street no group is all in view");
    let far = seen(&mut s, &mut street, &mut lot, [x, 600.0, z + 1.0]);
    assert_eq!(far.0, cuts.len());
    assert!(
        far.1 < cuts.iter().map(|c| c.1.len()).sum(),
        "{} draws whole",
        far.1
    );
    let back = seen(&mut s, &mut street, &mut lot, [x, 12.0, z - 4.0]);
    assert_eq!(back.0, 0);
}

/// The town's three benches stand in two groups: a bench light over all its copies is drawn as its full model
/// everywhere, one heavy enough (`SPLIT_TRIANGLES` over them all) as its far version from `FAR_MODELS` off
/// (`pc/street.ts` `instances`' `farWanted`).
#[test]
fn only_a_model_drawn_group_by_group_has_its_far_version_far_off() {
    let Some(mut s) = shot() else {
        return;
    };
    let world = Rc::new(town());
    let bench = |triangles: u32| Part {
        kind: Kind::Opaque,
        vertices: vec![
            Vertex {
                position: [0.0; 3],
                normal: [0, 32767, 0],
                slot: 0,
                colour: [255; 4],
                uv: [0.0; 2]
            };
            3
        ],
        indices: (0..triangles).flat_map(|_| [0, 1, 2]).collect(),
        cuts: Vec::new(),
    };
    for (triangles, grouped) in [(10, false), (12_000, true)] {
        let mut street = Street::new(Options::default());
        planned(&mut street, &world, 0.0);
        street.set_model(
            "model.gardenBench",
            vec![bench(triangles)],
            Some(vec![bench(2)]),
        );
        let mut lot = lot_with(&mut s, &mut street);
        // (From far off every group is past `FAR_MODELS`.)
        street.frame(&mut lot, 5000.0, 5000.0, Some([5000.0, 30.0, 5000.0]));
        let hidden = |lot: &Lot, ids: &[u32]| {
            ids.iter()
                .filter(|&&i| {
                    lot.side
                        .as_ref()
                        .expect("the street's core")
                        .instances
                        .get(i)
                        .flags
                        & flags::HIDDEN
                        != 0
                })
                .count()
        };
        let (mut near, mut far, mut spots) = (Vec::new(), Vec::new(), Vec::<[f32; 3]>::new());
        for on in street.on.values() {
            for ((n, f), at) in on.models.iter().zip(&on.at) {
                near.extend(n);
                far.extend(f);
                spots.extend(at);
            }
        }
        assert_eq!((near.len(), far.len(), spots.len()), (3, 3, 3));
        assert_eq!(
            (hidden(&lot, &near), hidden(&lot, &far)),
            if grouped { (3, 0) } else { (0, 3) },
            "{triangles} triangles"
        );
        // The target on a bench: its group is near. From an eye 10 m over it that bench at least is drawn in full,
        // and each copy as one version; from an eye past `FAR_EYE` over it (the wide view, the town view) every copy
        // of a model drawn group by group is its far version (FIX-P2-D: not the TS's rule, which asks the target only).
        let [x, y, z] = spots[0].map(f64::from);
        street.frame(&mut lot, x, z, Some([x, y + 10.0, z]));
        let (n, f) = (hidden(&lot, &near), hidden(&lot, &far));
        assert!(
            if grouped {
                n < 3 && n + f == 3
            } else {
                (n, f) == (0, 3)
            },
            "{triangles} triangles: {n}, {f}"
        );
        street.frame(&mut lot, x, z, Some([x, y + FAR_EYE + 1.0, z]));
        assert_eq!(
            (hidden(&lot, &near), hidden(&lot, &far)),
            if grouped { (3, 0) } else { (0, 3) },
            "{triangles} triangles"
        );
        // In the town view the eye is not asked: the target's rule alone, as the TS.
        street.frame(&mut lot, x, z, None);
        let (n, f) = (hidden(&lot, &near), hidden(&lot, &far));
        assert!(
            if grouped {
                n < 3 && n + f == 3
            } else {
                (n, f) == (0, 3)
            },
            "{triangles} triangles, town view: {n}, {f}"
        );
        street.frame(&mut lot, x, z, Some([x, y + FAR_EYE + 1.0, z]));
        assert_eq!(
            (hidden(&lot, &near), hidden(&lot, &far)),
            if grouped { (3, 0) } else { (0, 3) },
            "{triangles} triangles"
        );
    }
}

/// A gate's leaf (`swing_gates`): it opens away from someone walking through its gateway, not for someone walking by
/// along the fence, and shuts again once they are through.
#[test]
fn a_gate_swings_open_for_one_going_through_and_shuts_after() {
    let leaf = GateLeaf {
        axis: Axis::H,
        centre: [10.5, 20.0],
        hinge: [10.0, 20.0],
        along: [1.0, 0.0],
        first: 0,
        rest: vec![10.0, 0.0, 20.0, 11.0, 0.0, 20.0, 11.0, 1.0, 20.0],
        rest_normals: vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
        y: 0.0,
        posts: Vec::new(),
    };
    let mut s = Swing {
        leaf,
        mesh: 0,
        made: Vec::new(),
        open: 0.0,
        towards: 1.0,
    };
    let lead = client_scene::doors::door_lead(1.0);
    let (mut hand, mut heard) = ([0f32; 1], Vec::new());
    // Walking by along the fence, a metre off it: shut.
    let by = [8.0, 19.0, 13.0, 19.0, 0.0];
    assert!(!s.step(&by, lead, 0.25, &mut hand, &mut heard));
    assert_eq!(s.open, 0.0);
    // Coming up to it from the -z side, their way through: it opens, towards +z, a step a frame.
    let through = [10.5, 19.5, 10.5, 22.0, 0.0];
    assert!(s.step(&through, lead, 0.25, &mut hand, &mut heard));
    assert_eq!((s.open, s.towards), (0.25, 1.0));
    // (Their hand out to it, and the gate heard opening.)
    assert!(hand[0] > 0.0, "{hand:?}");
    while s.step(&through, lead, 0.25, &mut hand, &mut heard) {}
    assert_eq!(s.open, 1.0);
    // Through and gone: it shuts, the way it opened, heard falling shut.
    while s.step(&[], lead, 0.25, &mut hand, &mut heard) {}
    assert_eq!((s.open, s.towards), (0.0, 1.0));
    let heard: Vec<_> = heard.iter().map(|d| (d.shut, d.gate)).collect();
    assert_eq!(heard, [(false, true), (true, true)]);
    let (pos, _) = swung_gate(&s.leaf, smooth(0.0), s.towards);
    assert_eq!(pos, s.leaf.rest);
}

#[test]
fn a_porch_on_the_viewed_lot_brings_its_landing_posts_and_canopy() {
    let with = |porch: Option<Value>| {
        let mut world = town();
        if let Some(p) = porch {
            world.porches = Some(serde_json::from_value(json!([p])).expect("a porch"));
        }
        let world = Rc::new(world);
        let mut street = Street::new(Options::default());
        planned(&mut street, &world, 0.0);
        let Some(mut s) = shot() else { return None };
        let mut lot = lot_with(&mut s, &mut street);
        let share = street.lot_share.as_ref()?;
        Some((
            share.added.meshes.len(),
            share.added.instances.len(),
            lot.draws.0,
            share.porches.len(),
        ))
    };
    let none = with(None);
    // The test town's north house is [3, 5, 13, 14]: its front wall at z 14 (out 1) and its back at z 5 (out -1).
    for (what, p) in [
        (
            "front",
            json!({ "plot": 0, "axis": "h", "x": 8, "z": 14, "out": 1 }),
        ),
        (
            "back",
            json!({ "plot": 0, "axis": "h", "x": 8, "z": 5, "out": -1 }),
        ),
        (
            "side",
            json!({ "plot": 0, "axis": "v", "x": 3, "z": 9, "out": -1 }),
        ),
    ] {
        let some = with(Some(p));
        println!("{what:6} no porch: {none:?}   porch: {some:?}");
    }
}

#[test]
fn a_porch_built_after_the_lot_is_up_is_drawn_too() {
    // The client's case: the street is up without a porch, then the world comes again with one on the viewed lot.
    let first = Rc::new(town());
    let mut street = Street::new(Options::default());
    planned(&mut street, &first, 0.0);
    let count = |street: &mut Street| {
        let Some(mut s) = shot() else { return None };
        let mut lot = lot_with(&mut s, street);
        let share = street.lot_share.as_ref()?;
        Some((share.added.meshes.len(), lot.draws.0))
    };
    let before = count(&mut street);
    let mut world = town();
    world.porches = Some(
        serde_json::from_value(json!([{ "plot": 0, "axis": "h", "x": 8, "z": 14, "out": 1 }]))
            .expect("a porch"),
    );
    let second = Rc::new(world);
    planned(&mut street, &second, 0.0);
    let after = count(&mut street);
    println!("before {before:?}   after {after:?}");
    assert!(
        after.is_some() && before.is_some() && after.unwrap().0 > before.unwrap().0,
        "the porch built later is drawn: {before:?} then {after:?}"
    );
}
