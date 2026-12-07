//! web/tests/streetChunks.test.ts, the same cases and values: the street planned chunk by chunk (`TownStreet`), a focus
//! moving plans only the chunks round it again, a thing moved only its lot's chunk, a street that planned many focus lots
//! gives what a fresh one gives; the taxi ranks; land the town follows; a lot removed; a road added; a street handed on.

use super::fixtures::*;
use super::golden::{bench_look, drawn, fnv, no_vary, yes};
use super::world;
use crate::house::HousePlanner;
use crate::house::as_drawn;
use crate::roads::land_surface::surface_of;
use crate::roads::overview_keys::{road_key, town_key};
use crate::roads::paving::STREET_LOOK;
use crate::roads::road_meshes::ROAD_Y;
use crate::street::plan::{
    Mode, NO_FOCUS, RANK_APART, RANK_GAP, RANK_HALF, StreetBase, TownStreet,
};
use crate::street::{ChunkPlan, Inst, StreetSource, batch_of};
use client_base::chunks::{chunk_at, chunk_rect};
use client_base::protocol_world::WorldStructure;
use client_worldgen::land::LandRect;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const FLAT_STREET: u32 = 3133566462;
const FLAT_STREET_FOCUS: u32 = 1627353880;

fn opts(ground: bool) -> StreetSource<'static> {
    StreetSource {
        has: &yes,
        vary: &no_vary,
        lived: true,
        look: Some(&bench_look),
        ground,
        fence_styles: &[],
    }
}

/// A street of `w` (its base made for it), for `f`.
macro_rules! street {
    ($planner:ident, $w:expr, $base:ident, $opts:ident, $mode:expr) => {
        TownStreet::new(&$planner, $w, &$base, &$opts, $mode, None)
    };
}

fn plot_chunk(w: &WorldStructure, i: usize) -> f64 {
    chunk_at(w.plots[i].x + 10.0, w.plots[i].z + 10.0)
}

fn count(c: &ChunkPlan) -> usize {
    c.props.pos().len()
        + c.walk.pos().len()
        + c.ground.len()
        + c.batches.iter().map(|(_, l)| l.len()).sum::<usize>()
}

#[test]
fn the_town_spans_chunks_and_every_one_has_its_share() {
    let w = town(&objects());
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let ids = street.chunk_ids();
    assert!(ids.len() >= 4);
    for &id in &ids {
        assert!(count(&street.chunk(id, NO_FOCUS)) > 0);
    }
    assert!(
        ids.iter()
            .filter(|&&id| !street.chunk(id, NO_FOCUS).specs.is_empty())
            .count()
            >= 4
    );
}

#[test]
fn a_focus_moving_to_the_next_lot_plans_only_the_chunks_round_the_two_lots_again() {
    let w = town(&objects());
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let ids = street.chunk_ids();
    let mut keys: Vec<String> = ids.iter().map(|&id| street.chunk_key(id, 0.0)).collect();
    let mut f = 2;
    while f < w.plots.len() {
        let now: Vec<String> = ids
            .iter()
            .map(|&id| street.chunk_key(id, f as f64))
            .collect();
        let changed: Vec<f64> = ids
            .iter()
            .enumerate()
            .filter(|(i, _)| keys[*i] != now[*i])
            .map(|(_, id)| *id)
            .collect();
        let mut near: HashSet<i64> = [f - 2, f]
            .iter()
            .map(|&p| plot_chunk(&w, p) as i64)
            .collect();
        for p in [f as i64 - 3, f as i64 - 1, f as i64 + 1, f as i64 + 2] {
            if p >= 0 && (p as usize) < w.plots.len() {
                near.insert(plot_chunk(&w, p as usize) as i64);
            }
        }
        for id in &changed {
            assert!(near.contains(&(*id as i64)));
        }
        assert!(changed.len() <= 3);
        keys = now;
        f += 2;
    }
}

#[test]
fn the_focus_lot_is_the_games_own_no_house_of_its_own_in_its_chunk_its_garden_left_out() {
    let w = town(&objects());
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let id = chunk_at(w.plots[4].x + 10.0, 10.0);
    let without = street.chunk(id, 4.0);
    let with_it = street.chunk(id, NO_FOCUS);
    assert_eq!(
        without.specs.iter().filter(|s| !s.dressing_only).count(),
        with_it.specs.len() - 1
    );
    assert_eq!(
        without
            .specs
            .iter()
            .filter(|s| s.dressing_only)
            .map(|s| s.lot[0])
            .collect::<Vec<_>>(),
        vec![w.plots[4].x]
    );
    assert!(without.props.pos().len() < with_it.props.pos().len());
}

#[test]
fn far_off_a_chunks_houses_are_boxes_with_roofs_the_focus_lots_left_out() {
    let w = town(&objects());
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let id = chunk_at(w.plots[4].x + 10.0, 10.0);
    let (all_key, all_len, all_idx) = street
        .far_chunk(id, NO_FOCUS)
        .map(|(k, g)| (k, g.pos().len(), g.idx().len()))
        .unwrap();
    let without = street
        .far_chunk(id, 4.0)
        .map(|(_, g)| g.pos().len())
        .unwrap();
    assert!(all_len > 0);
    assert!(without < all_len);
    assert_eq!(street.far_chunk(id, NO_FOCUS).unwrap().0, all_key);
    let houses = w
        .plots
        .iter()
        .filter(|p| p.house.is_some() && chunk_at(p.x + 10.0, p.z + 10.0) == id)
        .count();
    assert!((all_idx / 3) as f64 / (houses as f64) < 40.0);
}

#[test]
fn far_off_a_chunk_kept_between_builds_follows_a_house_re_roofed_or_grown_a_wall_painted_and_the_focus_lot_moving_in_it()
 {
    let tj = town_json(&objects());
    let w = world(&tj);
    let id = chunk_at(w.plots[4].x + 10.0, 10.0);
    let fresh_key = |w: &WorldStructure, f: f64| {
        let (planner, base, o) = (HousePlanner::new(), StreetBase::new(w), opts(true));
        let mut s = TownStreet::new(&planner, w, &base, &o, Mode::Game, None);
        s.far_chunk(id, f).unwrap().0
    };
    // A house's outside painted all round.
    let [x0, z0, x1, z1] = w.plots[4].house.unwrap();
    let mut walls = Vec::new();
    let mut x = x0;
    while x < x1 {
        walls.push(json!({ "axis": "h", "x": x, "z": z0, "faces": [3, 0] }));
        walls.push(json!({ "axis": "h", "x": x, "z": z1, "faces": [0, 3] }));
        x += 1.0;
    }
    let mut z = z0;
    while z < z1 {
        walls.push(json!({ "axis": "v", "x": x0, "z": z, "faces": [3, 0] }));
        walls.push(json!({ "axis": "v", "x": x1, "z": z, "faces": [0, 3] }));
        z += 1.0;
    }
    let mut pj = tj.clone();
    pj["walls"] = json!(walls);
    let painted = world(&pj);
    let mut nj = pj.clone();
    for p in nj["plots"].as_array_mut().unwrap() {
        if p["id"] == 4 {
            p["roof"] = json!([1, 2]);
        } else if p["id"] == 2 {
            p["storeys"] = json!(2);
        }
    }
    let next = world(&nj);
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let first = street.far_chunk(id, NO_FOCUS).unwrap().0;
    assert_eq!(street.far_chunk(id, NO_FOCUS).unwrap().0, first);
    assert_eq!(first, fresh_key(&w, NO_FOCUS));
    assert_eq!(street.far_chunk(id, 4.0).unwrap().0, fresh_key(&w, 4.0));
    assert_eq!(street.far_chunk(id, 2.0).unwrap().0, fresh_key(&w, 2.0));
    street.set_world(&painted);
    let after = street.far_chunk(id, NO_FOCUS).unwrap().0;
    assert_ne!(after, first);
    assert_eq!(after, fresh_key(&painted, NO_FOCUS));
    street.set_world(&next);
    let last = street.far_chunk(id, NO_FOCUS).unwrap().0;
    assert_ne!(last, after);
    assert_eq!(last, fresh_key(&next, NO_FOCUS));
    assert_eq!(street.far_chunk(id, 4.0).unwrap().0, fresh_key(&next, 4.0));
}

#[test]
fn a_chunk_planned_again_never_hands_back_the_lists_of_its_instances_it_gave_before() {
    // (Each plan owns its lists here; the TS case guards against handing the same array out twice.)
    let w = town(&objects());
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    for id in street.chunk_ids() {
        let before = street.chunk(id, NO_FOCUS).batches;
        for (k, list) in street.chunk(id, NO_FOCUS).batches {
            if !list.is_empty() {
                assert!(!std::ptr::eq(
                    list.as_ptr(),
                    batch_of(&before, &k).unwrap().as_ptr()
                ));
            }
        }
    }
}

#[test]
fn a_thing_moved_in_a_garden_plans_only_its_lots_chunk_again() {
    let w = town(&objects());
    let o = objects();
    let moved = town(&[thing(1.0, 46.0, 3.0), o[1].clone(), o[2].clone()]);
    let (planner, base, op) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, op, Mode::Game);
    let ids = street.chunk_ids();
    let before: Vec<String> = ids.iter().map(|&id| street.chunk_key(id, 0.0)).collect();
    street.set_world(&moved);
    let changed: Vec<f64> = ids
        .iter()
        .zip(&before)
        .filter(|(id, k)| street.chunk_key(**id, 0.0) != **k)
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(changed, vec![chunk_at(50.0, 10.0)]);
}

fn drawn_of(street: &mut TownStreet, id: f64, focus: f64) -> String {
    drawn(&street.chunk(id, focus))
}

#[test]
fn a_porch_or_a_porch_piece_built_or_taken_down_plans_only_its_lots_chunk_again_and_draws_it() {
    let tj = town_json(&objects());
    let w = world(&tj);
    let mut bj = tj.clone();
    bj["porches"] = json!([{ "plot": 2, "axis": "h", "x": 28, "z": 14, "out": 1 }]);
    bj["porchPieces"] =
        json!([{ "plot": 2, "kind": "post", "x": 22, "z": 16, "w": 1, "d": 1, "rot": 0 }]);
    let built = world(&bj);
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    street.set_world(&w);
    let ids = street.chunk_ids();
    let before: Vec<String> = ids.iter().map(|&id| street.chunk_key(id, 0.0)).collect();
    let focus = drawn_of(&mut street, chunk_at(30.0, 10.0), 0.0);
    street.set_world(&built);
    let changed: Vec<f64> = ids
        .iter()
        .zip(&before)
        .filter(|(id, k)| street.chunk_key(**id, 0.0) != **k)
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(changed, vec![chunk_at(30.0, 10.0)]);
    let now = drawn_of(&mut street, chunk_at(30.0, 10.0), 0.0);
    assert_ne!(now, focus);
    let (planner2, base2) = (HousePlanner::new(), StreetBase::new(&built));
    let mut fresh = TownStreet::new(&planner2, &built, &base2, &o, Mode::Game, None);
    assert_eq!(now, drawn_of(&mut fresh, chunk_at(30.0, 10.0), 0.0));
    street.set_world(&w);
    assert!(
        ids.iter()
            .zip(&before)
            .all(|(id, k)| street.chunk_key(*id, 0.0) == *k)
    );
    assert_eq!(drawn_of(&mut street, chunk_at(30.0, 10.0), 0.0), focus);
}

#[test]
fn planned_after_many_focus_lots_and_edits_a_chunk_is_what_a_fresh_street_plans() {
    let w = town(&objects());
    let edited = town(&[
        thing(1.0, 44.0, 2.0),
        thing(2.0, 63.0, 31.0),
        thing(3.0, 141.0, 3.0),
        thing(4.0, 100.0, 17.0),
    ]);
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let mut now = &w;
    for (i, f) in [0.0, 9.0, 10.0, 11.0, 23.0, 4.0, NO_FOCUS, 10.0, 5.0]
        .into_iter()
        .enumerate()
    {
        if i == 4 {
            now = &edited;
            street.set_world(now);
        }
        for id in street.chunk_ids() {
            street.chunk(id, f);
        }
        let (p2, b2) = (HousePlanner::new(), StreetBase::new(now));
        let mut fresh = TownStreet::new(&p2, now, &b2, &o, Mode::Game, None);
        for id in street.chunk_ids() {
            assert_eq!(drawn_of(&mut street, id, f), drawn_of(&mut fresh, id, f));
        }
    }
}

#[test]
fn a_street_that_lets_go_of_the_parts_of_chunks_not_drawn_keeps_their_keys_and_plans_them_again_as_a_fresh_street_does()
 {
    let w = town(&objects());
    let o = objects();
    let moved = town(&[thing(1.0, 46.0, 3.0), o[1].clone(), o[2].clone()]);
    let (planner, base, op) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, op, Mode::Game);
    let ids = street.chunk_ids();
    for &id in &ids {
        street.chunk(id, 0.0);
    }
    let keys: Vec<String> = ids.iter().map(|&id| street.chunk_key(id, 0.0)).collect();
    let before = street.plot_units_kept();
    street.keep_units(Some(&HashSet::from([ids[0] as i64])), 0.0);
    assert!(street.plot_units_kept() < before);
    for (id, k) in ids.iter().zip(&keys) {
        assert_eq!(&street.chunk_key(*id, 0.0), k);
    }
    street.set_world(&moved);
    for (kept, f) in [(vec![ids[0]], 9.0), (vec![], 10.0), (ids.clone(), NO_FOCUS)] {
        for &id in &ids {
            street.chunk(id, f);
        }
        street.keep_units(Some(&kept.iter().map(|k| *k as i64).collect()), f);
        let (p2, b2) = (HousePlanner::new(), StreetBase::new(&moved));
        let mut fresh = TownStreet::new(&p2, &moved, &b2, &op, Mode::Game, None);
        for &id in &ids {
            assert_eq!(drawn_of(&mut street, id, f), drawn_of(&mut fresh, id, f));
        }
    }
}

/// The ranks' shelters a street draws (every chunk's), its signs, and its own account of them.
fn ranks_of(street: &mut TownStreet) -> (Vec<[f64; 2]>, Vec<Inst>, Vec<[f64; 2]>) {
    let mut drawn = Vec::new();
    let mut signs = Vec::new();
    for id in street.chunk_ids() {
        let c = street.chunk(id, NO_FOCUS);
        drawn.extend(
            batch_of(&c.batches, "model.busStop")
                .into_iter()
                .flatten()
                .map(|i| [i.x, i.z]),
        );
        signs.extend(
            batch_of(&c.batches, "model.street.taxiSign")
                .into_iter()
                .flatten()
                .copied(),
        );
    }
    (drawn, signs, street.rank_spots())
}

fn get(street: &mut TownStreet, key: &str) -> Vec<Inst> {
    let mut out = Vec::new();
    for id in street.chunk_ids() {
        out.extend(
            batch_of(&street.chunk(id, NO_FOCUS).batches, key)
                .into_iter()
                .flatten()
                .copied(),
        );
    }
    out
}

#[test]
fn a_street_gets_one_taxi_rank_at_most_past_the_end_of_its_row_behind_the_pavement_its_sign_at_the_kerb()
 {
    let w = town(&[]);
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let (drawn, signs, spots) = ranks_of(&mut street);
    assert_eq!(drawn.len(), 1);
    assert_eq!(signs.len(), 1);
    assert_eq!(spots, drawn);
    let [x, z] = drawn[0];
    assert!(x < 0.0 || x > LOTS as f64 * LOT_W);
    assert!(!(20.0..=26.0).contains(&z));
}

fn apart(list: &[[f64; 2]]) {
    for i in 0..list.len() {
        for j in i + 1..list.len() {
            assert!(
                client_base::pmath::hypot(list[i][0] - list[j][0], list[i][1] - list[j][1]) >= 60.0
            );
        }
    }
}

#[test]
fn no_two_taxi_ranks_within_60_m_the_towns_own_on_a_lot_among_them_chosen_the_same_each_time() {
    assert_eq!(RANK_APART, 60.0);
    let wj = streets_json(&[23.0, 69.0, 115.0]);
    let w = world(&wj);
    let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
    let mut a = street!(planner, &w, base, o, Mode::Game);
    let (a_drawn, _, a_spots) = ranks_of(&mut a);
    assert!(a_drawn.len() >= 2 && a_drawn.len() <= 3);
    apart(&a_drawn);
    let road_of = |[_, z]: [f64; 2]| {
        [23.0, 69.0, 115.0]
            .iter()
            .copied()
            .fold(
                23.0,
                |b: f64, r: f64| if (r - z).abs() < (b - z).abs() { r } else { b },
            ) as i64
    };
    assert_eq!(
        a_drawn
            .iter()
            .map(|p| road_of(*p))
            .collect::<HashSet<_>>()
            .len(),
        a_drawn.len()
    );
    let mut b = street!(planner, &w, base, o, Mode::Game);
    assert_eq!(b.rank_spots(), a_spots);
    let mut viewed = Vec::new();
    for id in b.chunk_ids() {
        viewed.extend(
            batch_of(&b.chunk(id, 7.0).batches, "model.busStop")
                .into_iter()
                .flatten()
                .map(|i| [i.x, i.z]),
        );
    }
    assert_eq!(viewed, a_drawn);
    for [x, z] in a_drawn {
        let mut oj = wj.clone();
        oj["objects"] = json!([{ "id": 99, "def": "busStop", "x": x + 10.0, "z": if z > 50.0 { z + 2.0 } else { z - 2.0 }, "w": 3, "d": 1, "rot": 0 }]);
        let own = world(&oj);
        let (p2, b2) = (HousePlanner::new(), StreetBase::new(&own));
        let mut c = TownStreet::new(&p2, &own, &b2, &o, Mode::Game, None);
        let (c_drawn, ..) = ranks_of(&mut c);
        for [rx, rz] in &c_drawn {
            assert!(
                client_base::pmath::hypot(
                    rx - (x + 11.5),
                    rz - if z > 50.0 { z + 2.5 } else { z - 1.5 }
                ) >= 60.0
            );
        }
        apart(&c_drawn);
    }
}

#[test]
fn round_a_taxi_rank_every_kerbside_thing_keeps_a_clear_gap_from_its_shelter_its_sign_and_each_other()
 {
    for (w, roads) in [(town(&[]), 1), (streets(&[23.0, 69.0, 115.0]), 3)] {
        let (planner, base, o) = (HousePlanner::new(), StreetBase::new(&w), opts(true));
        let mut street = street!(planner, &w, base, o, Mode::Game);
        let mut seen = 0;
        for r in 0..roads {
            for side in [1i8, -1] {
                let Some(rank) = street.rank_kerb(r, side) else {
                    continue;
                };
                seen += 1;
                let gap = |s: f64| (s - rank.shelter).abs() - RANK_HALF;
                if let Some(sign) = rank.sign {
                    assert!(gap(sign) >= RANK_GAP);
                }
                for &o in &rank.others {
                    assert!(gap(o) >= RANK_GAP);
                    if let Some(sign) = rank.sign {
                        assert!((o - sign).abs() >= RANK_GAP);
                    }
                }
                let mut close: Vec<f64> = rank
                    .others
                    .iter()
                    .copied()
                    .filter(|o| gap(*o) < 3.0 * RANK_GAP)
                    .collect();
                close.sort_by(|a, b| a.partial_cmp(b).unwrap());
                for i in 1..close.len() {
                    assert!(close[i] - close[i - 1] >= RANK_GAP);
                }
            }
        }
        assert_eq!(seen, street.rank_spots().len());
        assert!(seen > 0);
        let names = get(&mut street, "model.street.sign");
        let signs = get(&mut street, "model.street.taxiSign");
        for s in get(&mut street, "model.busStop") {
            if s.x > 0.0 {
                continue;
            }
            let name = names
                .iter()
                .find(|n| client_base::pmath::hypot(n.x - s.x, n.z - s.z) < 6.0)
                .expect("a street-name sign by the rank");
            for t in &signs {
                assert!(
                    client_base::pmath::hypot(t.x - name.x, t.z - name.z)
                        >= RANK_HALF + 2.0 * RANK_GAP
                );
            }
        }
    }
}

// ---- on a land the town follows, and on one it doesn't ----

fn hash_of(street: &mut TownStreet, focus: f64) -> u32 {
    let mut h: u32 = 2166136261;
    for id in street.chunk_ids() {
        for c in drawn_of(street, id, focus).encode_utf16() {
            h = (h ^ c as u32).wrapping_mul(16777619);
        }
    }
    h
}

#[test]
fn a_world_its_town_doesnt_follow_draws_as_it_always_has() {
    let o = opts(true);
    let w = town(&objects());
    let (planner, base) = (HousePlanner::new(), StreetBase::new(&w));
    let flat = hash_of(&mut street!(planner, &w, base, o, Mode::Game), NO_FOCUS);
    assert_eq!(flat, FLAT_STREET);
    let drawn_land = world(&on_land(&town_json(&objects()), "drawn"));
    let b2 = StreetBase::new(&drawn_land);
    assert_eq!(
        hash_of(
            &mut TownStreet::new(&planner, &drawn_land, &b2, &o, Mode::Game, None),
            NO_FOCUS
        ),
        flat
    );
    assert_eq!(
        hash_of(&mut street!(planner, &w, base, o, Mode::Game), 4.0),
        FLAT_STREET_FOCUS
    );
    let _ = fnv;
}

#[test]
fn on_a_land_the_town_follows_each_lots_share_stands_on_its_pad_the_road_and_its_kerbside_things_on_the_road()
 {
    let o = opts(true);
    let wj = on_land(&town_json(&objects()), "follow");
    let w = world(&wj);
    let surface = surface_of(&w, None).expect("a surface");
    let flat_w = town(&objects());
    let planner = HousePlanner::new();
    let (fb, lb) = (StreetBase::new(&flat_w), StreetBase::new(&w));
    let mut flat = TownStreet::new(&planner, &flat_w, &fb, &o, Mode::Game, None);
    let mut street = TownStreet::new(&planner, &w, &lb, &o, Mode::Game, None);
    let lot = 16;
    let id = chunk_at(w.plots[lot].x + 10.0, w.plots[lot].z + 10.0);
    let pad = surface.pad_y(lot);
    assert!(pad > 5.0);
    let min_y = |c: &ChunkPlan, x0: f64, x1: f64, z0: f64, z1: f64| {
        let mut low = f64::INFINITY;
        for part in &c.silhouettes.parts {
            for p in part.geo.pos().chunks(3) {
                if p[0] >= x0 && p[0] <= x1 && p[2] >= z0 && p[2] <= z1 {
                    low = low.min(p[1]);
                }
            }
        }
        low
    };
    let pl = &w.plots[lot];
    let (a, b) = (flat.chunk(id, NO_FOCUS), street.chunk(id, NO_FOCUS));
    assert!(
        (min_y(&b, pl.x, pl.x + pl.w, pl.z, pl.z + pl.d)
            - min_y(&a, pl.x, pl.x + pl.w, pl.z, pl.z + pl.d)
            - pad)
            .abs()
            < 5e-5
    );
    let bench = |s: &mut TownStreet| {
        *batch_of(
            &s.chunk(chunk_at(44.0, 2.0), NO_FOCUS).batches,
            "model.gardenBench",
        )
        .unwrap()
        .iter()
        .find(|i| i.x > 40.0 && i.x < 50.0)
        .unwrap()
    };
    assert!(
        (bench(&mut street).height() - bench(&mut flat).height() - surface.pad_y(4)).abs() < 5e-5
    );
    let road_end = 240.0 + 10.0;
    for cid in street.chunk_ids() {
        let c = street.chunk(cid, NO_FOCUS);
        let Some(g) = c.ground.iter().find(|l| l.name == "streets") else {
            continue;
        };
        for p in g.geo.pos().chunks(3) {
            let s = p[0] + 10.0;
            if !(0.5..=road_end + 9.5).contains(&s) {
                continue;
            }
            assert!((p[1] - (surface.road_y(0, s) + ROAD_Y)).abs() < 0.01);
        }
    }
    let signs = get(&mut street, "model.street.sign");
    assert!(!signs.is_empty());
    for s in &signs {
        assert!((s.height() - surface.at(s.x, s.z)).abs() < 5e-5);
    }
    let xs = |c: &ChunkPlan| {
        c.silhouettes
            .parts
            .iter()
            .map(|q| {
                q.geo
                    .pos()
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| k % 3 != 1)
                    .map(|(_, v)| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(xs(&b), xs(&a));
    let walk_faces: HashSet<String> = [&STREET_LOOK.kerb, &STREET_LOOK.walk]
        .iter()
        .map(|c| as_drawn(c, "material.sidewalk", None)[1..].to_lowercase())
        .collect();
    let props = |c: &ChunkPlan| {
        c.props
            .col()
            .chunks(4)
            .filter(|k| !walk_faces.contains(&format!("{:02x}{:02x}{:02x}", k[0], k[1], k[2])))
            .count()
    };
    for cid in street.chunk_ids() {
        assert_eq!(
            props(&street.chunk(cid, NO_FOCUS)),
            props(&flat.chunk(cid, NO_FOCUS))
        );
    }
}

#[test]
fn a_chunk_whose_heights_moved_is_planned_again() {
    let o = opts(true);
    let w = world(&on_land(&town_json(&objects()), "follow"));
    let (planner, base) = (HousePlanner::new(), StreetBase::new(&w));
    let mut street = street!(planner, &w, base, o, Mode::Game);
    let id = chunk_at(w.plots[16].x + 10.0, 10.0);
    let key = street.chunk_key(id, NO_FOCUS);
    let surface = street.surface_mut().unwrap();
    let (rows, cols) = (surface.land.rows as usize, surface.land.cols as usize);
    for j in 0..rows {
        for i in 70..95.min(cols) {
            surface.land.h[j * cols + i] -= 300;
        }
    }
    surface.update(&LandRect {
        i0: 70.0,
        j0: 0.0,
        i1: 95.0,
        j1: rows as f64,
    });
    assert!(surface.version(id) > 0);
    assert_ne!(street.chunk_key(id, NO_FOCUS), key);
}

#[test]
fn another_town_with_a_lot_removed_the_chunks_away_from_it_keep_their_keys_and_draw_the_same() {
    let o = opts(true);
    let tj = town_json(&objects());
    let gone = 13;
    let (wa, wb) = (world(&tj), world(&without(&tj, gone)));
    let lot = wa.plots[gone].clone();
    let planner = HousePlanner::new();
    let (ba, bb) = (StreetBase::new(&wa), StreetBase::new(&wb));
    let mut a = TownStreet::new(&planner, &wa, &ba, &o, Mode::Town, None);
    let mut b = TownStreet::new(&planner, &wb, &bb, &o, Mode::Town, None);
    let mut kept = 0;
    for id in a.chunk_ids() {
        let r = chunk_rect(id);
        let near = r.x < lot.x + lot.w + 64.0 && r.x + r.w > lot.x - 64.0;
        let same = a.chunk_key(id, NO_FOCUS) == b.chunk_key(id, NO_FOCUS);
        if !near {
            assert!(same);
        }
        if same {
            assert_eq!(
                drawn_of(&mut b, id, NO_FOCUS),
                drawn_of(&mut a, id, NO_FOCUS)
            );
            kept += 1;
        }
    }
    assert!(kept > 0);
    let own = chunk_at(lot.x + lot.w / 2.0, lot.z + lot.d / 2.0);
    assert_ne!(a.chunk_key(own, NO_FOCUS), b.chunk_key(own, NO_FOCUS));
}

#[test]
fn a_street_handed_on_from_the_town_before_a_lot_was_removed_plans_as_a_fresh_one() {
    let planner = HousePlanner::new();
    let gone = 13;
    let tj = town_json(&objects());
    for (wj, cars, land) in [
        (tj.clone(), false, false),
        (on_land(&tj, "follow"), false, true),
        (parked(&on_land(&tj, "follow"), None), true, true),
    ] {
        for ground in [false, true] {
            let o = opts(ground);
            let before_w = world(&wj);
            let after_j = if cars {
                parked(&without(&wj, gone), Some(gone))
            } else {
                without(&wj, gone)
            };
            let after_w = world(&after_j);
            let (b0, b1, b2) = (
                StreetBase::new(&before_w),
                StreetBase::new(&after_w),
                StreetBase::new(&after_w),
            );
            let mut before = TownStreet::new(&planner, &before_w, &b0, &o, Mode::Town, None);
            for id in before.chunk_ids() {
                before.chunk_key(id, NO_FOCUS);
            }
            let mut fresh = TownStreet::new(&planner, &after_w, &b1, &o, Mode::Town, None);
            let mut handed = TownStreet::new(&planner, &after_w, &b2, &o, Mode::Town, Some(before));
            assert!(handed.handed_on.0);
            // (The TS shares one surface per land file, `surfaceOf`: the town after the edit stood on the surface solved
            // for the one before, and every chunk's heights were the same. Here each town solves its own: the removed
            // lot's pad is gone from the chunks it touched, and both sides of the one road cross them, so on land their
            // kerbs are planned again. On flat land the side the lot was not on is handed on, as in the TS.)
            if !land {
                assert!(handed.handed_on.1 > 0);
            }
            assert_eq!(handed.chunk_ids(), fresh.chunk_ids());
            for id in fresh.chunk_ids() {
                assert_eq!(
                    handed.chunk_key(id, NO_FOCUS),
                    fresh.chunk_key(id, NO_FOCUS)
                );
                assert_eq!(
                    drawn_of(&mut handed, id, NO_FOCUS),
                    drawn_of(&mut fresh, id, NO_FOCUS)
                );
            }
        }
    }
    let (one, two) = (streets(&[23.0]), streets(&[23.0, 120.0]));
    let o = opts(true);
    let (b1, b2) = (StreetBase::new(&one), StreetBase::new(&two));
    let mut a = TownStreet::new(&planner, &one, &b1, &o, Mode::Town, None);
    for id in a.chunk_ids() {
        a.chunk_key(id, NO_FOCUS);
    }
    let b = TownStreet::new(&planner, &two, &b2, &o, Mode::Town, Some(a));
    assert_eq!(b.handed_on, (false, 0));
}

#[test]
fn another_town_with_a_road_added_the_chunks_it_does_not_reach_keep_their_keys() {
    let one = streets_json(&[23.0]);
    let two = streets_json(&[23.0, 120.0]);
    let mut mixed = two.clone();
    mixed["plots"] = one["plots"].clone();
    mixed["meta"]["paths"] = one["meta"]["paths"].clone();
    mixed["meta"]["facing"] = one["meta"]["facing"].clone();
    let (wa, wb) = (world(&one), world(&mixed));
    let o = opts(false);
    let planner = HousePlanner::new();
    let (ba, bb) = (StreetBase::new(&wa), StreetBase::new(&wb));
    let mut a = TownStreet::new(&planner, &wa, &ba, &o, Mode::Town, None);
    let mut b = TownStreet::new(&planner, &wb, &bb, &o, Mode::Town, None);
    for id in a.chunk_ids() {
        let r = chunk_rect(id);
        if r.z + r.d > 64.0 {
            continue;
        }
        assert_eq!(b.chunk_key(id, NO_FOCUS), a.chunk_key(id, NO_FOCUS));
    }
}

/// What the walks and the road pave by 20 m along x.
fn areas(street: &mut TownStreet) -> HashMap<String, f64> {
    let mut out: HashMap<String, f64> = HashMap::new();
    let mut add = |what: &str, pos: &[f64], idx: &[u32]| {
        for t in idx.chunks(3) {
            let (i, j, k) = (t[0] as usize * 3, t[1] as usize * 3, t[2] as usize * 3);
            let area = ((pos[j] - pos[i]) * (pos[k + 2] - pos[i + 2])
                - (pos[k] - pos[i]) * (pos[j + 2] - pos[i + 2]))
                .abs()
                / 2.0;
            let key = format!(
                "{what}|{}",
                ((pos[i] + pos[j] + pos[k]) / 3.0 / 20.0).floor()
            );
            *out.entry(key).or_default() += area;
        }
    };
    for id in street.chunk_ids() {
        let c = street.chunk(id, NO_FOCUS);
        add("walk", c.walk.pos(), c.walk.idx());
        for g in &c.ground {
            if g.name == "streets" {
                add("road", g.geo.pos(), g.geo.idx());
            }
        }
    }
    out
}

#[test]
fn a_country_road_drawn_out_of_town_has_its_own_chunks_the_chunks_away_from_it_as_they_were() {
    let planner = HousePlanner::new();
    for land in [false, true] {
        let [was, now]: [Value; 2] = [with_country(false), with_country(true)]
            .map(|w| if land { on_land(&w, "follow") } else { w });
        let (was, now) = (world(&was), world(&now));
        let (sn, sw) = (surface_of(&now, None), surface_of(&was, None));
        let (rn, rw) = (road_key(&now, sn.as_ref()), road_key(&was, sw.as_ref()));
        assert_ne!(rn, rw);
        assert_ne!(town_key(&now, &rn), town_key(&was, &rw));
        for ground in [false, true] {
            let o = opts(ground);
            let (b0, b1, b2) = (
                StreetBase::new(&was),
                StreetBase::new(&now),
                StreetBase::new(&now),
            );
            let mut before = TownStreet::new(&planner, &was, &b0, &o, Mode::Town, None);
            for id in before.chunk_ids() {
                before.chunk_key(id, NO_FOCUS);
            }
            let had = areas(&mut before);
            let mut fresh = TownStreet::new(&planner, &now, &b1, &o, Mode::Town, None);
            let mut handed = TownStreet::new(&planner, &now, &b2, &o, Mode::Town, Some(before));
            assert!(!handed.handed_on.0);
            assert_eq!(handed.chunk_ids(), fresh.chunk_ids());
            for id in fresh.chunk_ids() {
                assert_eq!(
                    handed.chunk_key(id, NO_FOCUS),
                    fresh.chunk_key(id, NO_FOCUS)
                );
                assert_eq!(
                    drawn_of(&mut handed, id, NO_FOCUS),
                    drawn_of(&mut fresh, id, NO_FOCUS)
                );
            }
            if ground {
                for z in [60.0, 110.0, 170.0] {
                    let id = chunk_at(322.0, z);
                    assert!(fresh.chunk_ids().contains(&id));
                    assert!(
                        fresh
                            .chunk(id, NO_FOCUS)
                            .ground
                            .iter()
                            .any(|g| g.name == "streets" && !g.geo.empty())
                    );
                }
                for x in [100.0, 200.0, 290.0, 360.0] {
                    let id = chunk_at(x, 23.0);
                    assert!(
                        fresh
                            .chunk(id, NO_FOCUS)
                            .ground
                            .iter()
                            .find(|g| g.name == "streets")
                            .map_or(0, |g| g.geo.pos().len())
                            > 0
                    );
                }
            }
            let has = areas(&mut fresh);
            for (key, area) in had {
                let x: f64 = key.split('|').nth(1).unwrap().parse::<f64>().unwrap() * 20.0;
                if x > 280.0 && x < 340.0 {
                    continue;
                }
                let now = has.get(&key).copied().unwrap_or(0.0);
                if key.starts_with("walk") {
                    assert!(now > area / 2.0);
                } else {
                    assert!((now - area).abs() < area * 0.02 + 0.5);
                }
            }
        }
    }
}

/// How long the street takes to plan (`cargo test -p client-scene --release street_plan_time -- --ignored --nocapture`).
#[test]
#[ignore]
fn street_plan_time() {
    for (name, wj) in [
        ("town", town_json(&objects())),
        ("streets3", streets_json(&[23.0, 69.0, 115.0])),
        ("land", on_land(&town_json(&objects()), "follow")),
    ] {
        let w = world(&wj);
        let planner = HousePlanner::new();
        let o = opts(true);
        let t0 = std::time::Instant::now();
        let base = StreetBase::new(&w);
        let mut street = TownStreet::new(&planner, &w, &base, &o, Mode::Game, None);
        let ids = street.chunk_ids();
        let t1 = t0.elapsed();
        let mut verts = 0;
        for &id in &ids {
            let c = street.chunk(id, NO_FOCUS);
            verts += c.props.vertex_count()
                + c.walk.vertex_count()
                + c.silhouettes
                    .parts
                    .iter()
                    .map(|p| p.geo.vertex_count())
                    .sum::<usize>();
        }
        let t2 = t0.elapsed();
        let t3 = std::time::Instant::now();
        for &id in &ids {
            street.chunk_key(id, 4.0);
        }
        eprintln!(
            "PLAN {name}: {} chunks, {verts} vertices; laid out + ids {:.1} ms, all chunks {:.1} ms, keys for another focus {:.1} ms",
            ids.len(),
            t1.as_secs_f64() * 1e3,
            t2.as_secs_f64() * 1e3,
            t3.elapsed().as_secs_f64() * 1e3
        );
    }
}

#[test]
fn the_menus_ground_is_the_paths_and_paving_laid_flat_and_the_trails_in_the_roads_material() {
    let planner = HousePlanner::new();
    let now = world(&on_land(&with_country(true), "follow"));
    let base = StreetBase::new(&now);
    let o = opts(true);
    let mut street = street!(planner, &now, base, o, Mode::Town);
    let (mut flat, mut raised) = (0, 0);
    for id in street.chunk_ids() {
        let c = street.chunk(id, NO_FOCUS);
        for m in &c.menus_ground {
            // (Each in the stead of the chunk's layer of its name.)
            let g = c
                .ground
                .iter()
                .find(|g| g.name == m.name)
                .expect("its layer");
            if m.name == "trails" {
                assert_eq!(
                    (m.material.as_str(), m.geo.pos()),
                    ("material.road", g.geo.pos())
                );
                continue;
            }
            let ys = |geo: &crate::geometry::Geo| {
                geo.pos()
                    .iter()
                    .skip(1)
                    .step_by(3)
                    .copied()
                    .collect::<Vec<f64>>()
            };
            assert!(
                ys(&m.geo).iter().all(|y| (0.0..0.05).contains(y)),
                "{}",
                m.name
            );
            flat += 1;
            raised += usize::from(ys(&g.geo).iter().any(|y| *y > 0.1));
        }
    }
    // (On this land some are under it: those the game draws on the land stand higher.)
    assert!(flat > 0 && raised > 0, "{flat} {raised}");
}
