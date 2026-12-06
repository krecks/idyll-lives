//! What changed between two world structures of the same lot, as effects and a sound (`editFeedback`): feedback only
//! follows edits the simulation accepted.

use crate::bridge::World;
use client_base::protocol_build::{Axis, DiagonalAxis, EdgeAxis, ObjectPlacement, colors_key};
use client_base::protocol_world::{GarageInfo, PorchInfo, PorchPieceInfo};
use client_base::render_types::{BuildEffect, BuildEffectKind};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// More changed things than this at once is a different view, not an edit.
const MAX_EDIT_OBJECTS: usize = 8;
/// Dust is shown on at most this many changed wall edges.
const MAX_EDIT_EDGES: usize = 40;
/// More new things than this at once in Live mode is a house furnished, not something set up.
const MAX_LIVE_OBJECTS: usize = 3;

/// Things in `next` that weren't in `prev` (a thing keeps its id for life).
pub fn added_objects(prev: &World, next: &World) -> Vec<Rc<ObjectPlacement>> {
    let before: HashSet<u64> = prev.objects.iter().map(|o| o.id.to_bits()).collect();
    next.objects
        .iter()
        .filter(|o| !before.contains(&o.id.to_bits()))
        .cloned()
        .collect()
}

/// In Live mode, things that appeared on the lot in view (set up at home, `setup.rs`): a few at most.
pub fn live_added(prev: &World, next: &World) -> Vec<Rc<ObjectPlacement>> {
    let added = added_objects(prev, next);
    if added.len() <= MAX_LIVE_OBJECTS {
        added
    } else {
        Vec::new()
    }
}

fn effect(kind: BuildEffectKind, [x, z, w, d]: [f64; 4], object_id: Option<f64>) -> BuildEffect {
    BuildEffect {
        kind,
        x,
        z,
        w,
        d,
        object_id,
        y: None,
    }
}

/// Around where a thing stands (off the middle of its footprint, for things that stand anywhere on their tile).
fn rect(o: &ObjectPlacement) -> [f64; 4] {
    let [ox, oz] = o.offset.unwrap_or([0.0, 0.0]);
    [o.x + ox / 100.0, o.z + oz / 100.0, o.w, o.d]
}

/// The effect of a thing popping into place where it stands.
pub fn place_effect(o: &ObjectPlacement) -> BuildEffect {
    effect(BuildEffectKind::Place, rect(o), Some(o.id))
}

fn axis_name(a: EdgeAxis) -> &'static str {
    match a {
        EdgeAxis::H => "h",
        EdgeAxis::V => "v",
        EdgeAxis::Dp => "dp",
        EdgeAxis::Dn => "dn",
    }
}

fn wall(a: Axis) -> EdgeAxis {
    if a == Axis::H {
        EdgeAxis::H
    } else {
        EdgeAxis::V
    }
}

fn diag(a: DiagonalAxis) -> EdgeAxis {
    if a == DiagonalAxis::Dp {
        EdgeAxis::Dp
    } else {
        EdgeAxis::Dn
    }
}

fn n(v: f64) -> String {
    client_base::js::number_to_string(v)
}

fn edge_key(a: EdgeAxis, x: f64, z: f64) -> String {
    format!("{}:{}:{}", axis_name(a), n(x), n(z))
}

/// The edges of a world by `axis:x:z:kind`, in the order the TS `Map` had them.
fn edges(w: &World) -> Vec<(String, (EdgeAxis, f64, f64))> {
    let mut map: Vec<(String, (EdgeAxis, f64, f64))> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut set = |k: String, v: (EdgeAxis, f64, f64)| match at.get(&k) {
        Some(&i) => map[i].1 = v,
        None => {
            at.insert(k.clone(), map.len());
            map.push((k, v));
        }
    };
    for e in w.walls.iter() {
        set(
            format!("{}:wall", edge_key(wall(e.axis), e.x, e.z)),
            (wall(e.axis), e.x, e.z),
        );
    }
    for o in w.openings.iter() {
        let kind = match o.kind {
            client_base::protocol_build::DoorOrWindow::Door => "door",
            client_base::protocol_build::DoorOrWindow::Window => "window",
        };
        let a = wall(o.edge.axis);
        set(
            format!("{}:{kind}", edge_key(a, o.edge.x, o.edge.z)),
            (a, o.edge.x, o.edge.z),
        );
    }
    for d in w.diagonals.iter().flat_map(|d| d.iter()) {
        let kind = match d.kind {
            client_base::protocol_build::OpeningKind::Wall => "wall",
            client_base::protocol_build::OpeningKind::Door => "door",
            client_base::protocol_build::OpeningKind::Window => "window",
        };
        let a = diag(d.axis);
        set(format!("{}:{kind}", edge_key(a, d.x, d.z)), (a, d.x, d.z));
    }
    for f in w.fences.iter().flat_map(|f| f.iter()) {
        let kind = match f.kind {
            client_base::protocol_build::FenceKind::Fence => "fence",
            client_base::protocol_build::FenceKind::Gate => "gate",
        };
        let a = wall(f.axis);
        set(format!("{}:{kind}", edge_key(a, f.x, f.z)), (a, f.x, f.z));
    }
    map
}

/// Looks by edge: coverings (painting), and form and style (rebuilt or replaced in place).
fn looks(w: &World) -> (HashMap<String, String>, Vec<(String, String)>) {
    let mut faces = HashMap::new();
    let mut shape: Vec<(String, String)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut set = |k: String, v: String| match at.get(&k) {
        Some(&i) => shape[i].1 = v,
        None => {
            at.insert(k.clone(), shape.len());
            shape.push((k, v));
        }
    };
    let faces_of =
        |f: Option<[f64; 2]>| f.map_or(String::new(), |[a, b]| format!("{},{}", n(a), n(b)));
    for e in w.walls.iter() {
        let k = edge_key(wall(e.axis), e.x, e.z);
        faces.insert(k.clone(), faces_of(e.faces));
        set(k, format!("{}:", n(e.form.unwrap_or(0.0))));
    }
    for d in w.diagonals.iter().flat_map(|d| d.iter()) {
        let k = edge_key(diag(d.axis), d.x, d.z);
        faces.insert(k.clone(), faces_of(d.faces));
        set(
            k,
            format!(
                "{}:{}",
                n(d.form.unwrap_or(0.0)),
                d.style.map_or(String::new(), n)
            ),
        );
    }
    for o in w.openings.iter() {
        set(
            edge_key(wall(o.edge.axis), o.edge.x, o.edge.z),
            format!("0:{}", n(o.style.unwrap_or(0.0))),
        );
    }
    for f in w.fences.iter().flat_map(|f| f.iter()) {
        let kind = match f.kind {
            client_base::protocol_build::FenceKind::Fence => "fence",
            client_base::protocol_build::FenceKind::Gate => "gate",
        };
        set(
            edge_key(wall(f.axis), f.x, f.z),
            format!("{kind}:{}", n(f.style.unwrap_or(0.0))),
        );
    }
    (faces, shape)
}

fn edge_rect((a, x, z): (EdgeAxis, f64, f64)) -> [f64; 4] {
    match a {
        EdgeAxis::H => [x, z - 0.1, 1.0, 0.2],
        EdgeAxis::V => [x - 0.1, z, 0.2, 1.0],
        _ => [x + 0.3, z + 0.3, 0.4, 0.4],
    }
}

fn same<T>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn garage_key(g: &GarageInfo) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        n(g.plot),
        n(g.x0),
        n(g.z0),
        n(g.x1),
        n(g.z1),
        g.rot.map_or(String::new(), n)
    )
}

fn porch_key(p: &PorchInfo) -> String {
    let a = if p.axis == Axis::H { "h" } else { "v" };
    format!("{}:{a}:{}:{}:{}", n(p.plot), n(p.x), n(p.z), n(p.out))
}

fn piece_key(p: &PorchPieceInfo) -> String {
    format!(
        "{}:{:?}:{}:{}:{}:{}:{}",
        n(p.plot),
        p.kind,
        n(p.x),
        n(p.z),
        n(p.w),
        n(p.d),
        n(p.rot)
    )
}

fn porch_rect(p: &PorchInfo) -> [f64; 4] {
    let tiles = client_worldgen::porch::porch_tiles(&super::site::porch_of(p));
    let xs = tiles.iter().map(|t| t[0]);
    let zs = tiles.iter().map(|t| t[1]);
    let (x0, x1) = (
        xs.clone().fold(f64::INFINITY, f64::min),
        xs.fold(f64::NEG_INFINITY, f64::max),
    );
    let (z0, z1) = (
        zs.clone().fold(f64::INFINITY, f64::min),
        zs.fold(f64::NEG_INFINITY, f64::max),
    );
    [x0, z0, x1 - x0 + 1.0, z1 - z0 + 1.0]
}

/// What changed between two world structures of the same lot: effects to play and the sound with them.
pub fn edit_feedback(prev: &World, next: &World) -> (Vec<BuildEffect>, Option<&'static str>) {
    let mut effects = Vec::new();
    let mut sounds: HashSet<&'static str> = HashSet::new();
    let before: HashMap<u64, &Rc<ObjectPlacement>> =
        prev.objects.iter().map(|o| (o.id.to_bits(), o)).collect();
    let after: HashSet<u64> = next.objects.iter().map(|o| o.id.to_bits()).collect();
    let added = added_objects(prev, next);
    let removed: Vec<&Rc<ObjectPlacement>> = prev
        .objects
        .iter()
        .filter(|o| !after.contains(&o.id.to_bits()))
        .collect();
    if added.len() + removed.len() <= MAX_EDIT_OBJECTS {
        for o in &added {
            effects.push(place_effect(o));
            sounds.insert("place");
        }
        for o in &removed {
            effects.push(effect(BuildEffectKind::Sell, rect(o), None));
            sounds.insert("sell");
        }
        for o in next.objects.iter() {
            let Some(old) = before.get(&o.id.to_bits()) else {
                continue;
            };
            if o.quality > old.quality {
                effects.push(effect(BuildEffectKind::Upgrade, rect(o), Some(o.id)));
                sounds.insert("upgrade");
            } else {
                let moved = o.x != old.x
                    || o.z != old.z
                    || o.offset.unwrap_or([0.0, 0.0]) != old.offset.unwrap_or([0.0, 0.0]);
                if moved
                    || o.rot != old.rot
                    || o.turn != old.turn
                    || colors_key(o.colors.as_ref()) != colors_key(old.colors.as_ref())
                {
                    effects.push(effect(BuildEffectKind::Place, rect(o), Some(o.id)));
                    sounds.insert(if moved { "place" } else { "rotate" });
                }
            }
        }
    }
    // Only furniture changed: the lot arrived as the same lists.
    let same_lot = Rc::ptr_eq(&prev.walls, &next.walls)
        && Rc::ptr_eq(&prev.openings, &next.openings)
        && same(&prev.diagonals, &next.diagonals)
        && same(&prev.fences, &next.fences);
    let (was, now) = if same_lot {
        (Vec::new(), Vec::new())
    } else {
        (edges(prev), edges(next))
    };
    let was_keys: HashSet<&String> = was.iter().map(|(k, _)| k).collect();
    let now_keys: HashSet<&String> = now.iter().map(|(k, _)| k).collect();
    let built: Vec<&(String, (EdgeAxis, f64, f64))> =
        now.iter().filter(|(k, _)| !was_keys.contains(k)).collect();
    let torn: Vec<&(String, (EdgeAxis, f64, f64))> =
        was.iter().filter(|(k, _)| !now_keys.contains(k)).collect();
    for (_, e) in built.iter().take(MAX_EDIT_EDGES) {
        effects.push(effect(BuildEffectKind::Build, edge_rect(*e), None));
    }
    // A door or window replacing a wall shows up as both; only the new opening needs dust.
    let edge = |k: &str| k[..k.rfind(':').unwrap_or(k.len())].to_string();
    let rebuilt: HashSet<String> = built.iter().map(|(k, _)| edge(k)).collect();
    for (k, e) in torn.iter().take(MAX_EDIT_EDGES) {
        if !rebuilt.contains(&edge(k)) {
            effects.push(effect(BuildEffectKind::Remove, edge_rect(*e), None));
        }
    }
    if !built.is_empty() {
        sounds.insert("build");
    } else if !torn.is_empty() {
        sounds.insert("remove");
    }
    if !same_lot {
        let (faces_was, shape_was) = looks(prev);
        let (faces_now, shape_now) = looks(next);
        let was_shape: HashMap<&String, &String> = shape_was.iter().map(|(k, v)| (k, v)).collect();
        // (Walls that became a door or window already have their dust.)
        let restyled: Vec<&String> = shape_now
            .iter()
            .filter(|(k, v)| !rebuilt.contains(k) && was_shape.get(k).is_some_and(|w| *w != v))
            .map(|(k, _)| k)
            .collect();
        for k in restyled.iter().take(MAX_EDIT_EDGES) {
            let mut parts = k.split(':');
            let a = match parts.next() {
                Some("h") => EdgeAxis::H,
                Some("v") => EdgeAxis::V,
                Some("dp") => EdgeAxis::Dp,
                _ => EdgeAxis::Dn,
            };
            let x: f64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            let z: f64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            effects.push(effect(BuildEffectKind::Build, edge_rect((a, x, z)), None));
        }
        if !restyled.is_empty() {
            sounds.insert("build");
        }
        if faces_now
            .iter()
            .any(|(k, v)| faces_was.get(k).is_some_and(|w| w != v))
        {
            sounds.insert("paint");
        }
    }
    let floor_key = |w: &World| {
        w.floors
            .iter()
            .flat_map(|f| f.iter())
            .map(|f| f.map(n).join(":"))
            .collect::<Vec<_>>()
            .join(",")
    };
    if !same(&prev.floors, &next.floors) && floor_key(prev) != floor_key(next) {
        sounds.insert("paint");
    }
    // A garage built or taken down: dust round it.
    let empty_g: Vec<GarageInfo> = Vec::new();
    let garages = |w: &World| w.garages.as_deref().map_or(empty_g.clone(), |g| g.clone());
    let (g_was, g_now) = (garages(prev), garages(next));
    let g_was_keys: HashSet<String> = g_was.iter().map(garage_key).collect();
    let g_now_keys: HashSet<String> = g_now.iter().map(garage_key).collect();
    let garage_rect = |g: &GarageInfo| [g.x0, g.z0, g.x1 - g.x0, g.z1 - g.z0];
    for g in &g_now {
        if !g_was_keys.contains(&garage_key(g)) {
            effects.push(effect(BuildEffectKind::Build, garage_rect(g), None));
            sounds.insert("build");
        }
    }
    for g in &g_was {
        if !g_now_keys.contains(&garage_key(g)) {
            effects.push(effect(BuildEffectKind::Remove, garage_rect(g), None));
            sounds.insert("remove");
        }
    }
    // A porch or a porch piece built or taken down: dust over it.
    fn changes<T>(
        was: &[T],
        now: &[T],
        key: impl Fn(&T) -> String,
        rect: impl Fn(&T) -> [f64; 4],
        effects: &mut Vec<BuildEffect>,
        sounds: &mut HashSet<&'static str>,
    ) {
        let a: HashSet<String> = was.iter().map(&key).collect();
        let b: HashSet<String> = now.iter().map(&key).collect();
        for t in now {
            if !a.contains(&key(t)) {
                effects.push(effect(BuildEffectKind::Build, rect(t), None));
                sounds.insert("build");
            }
        }
        for t in was {
            if !b.contains(&key(t)) {
                effects.push(effect(BuildEffectKind::Remove, rect(t), None));
                sounds.insert("remove");
            }
        }
    }
    if !same(&prev.porches, &next.porches) {
        let none = Vec::new();
        changes(
            prev.porches.as_deref().unwrap_or(&none),
            next.porches.as_deref().unwrap_or(&none),
            porch_key,
            porch_rect,
            &mut effects,
            &mut sounds,
        );
    }
    if !same(&prev.porch_pieces, &next.porch_pieces) {
        let none = Vec::new();
        changes(
            prev.porch_pieces.as_deref().unwrap_or(&none),
            next.porch_pieces.as_deref().unwrap_or(&none),
            piece_key,
            |p: &PorchPieceInfo| [p.x, p.z, p.w, p.d],
            &mut effects,
            &mut sounds,
        );
    }
    let order = [
        "upgrade", "place", "sell", "build", "remove", "paint", "rotate",
    ];
    (effects, order.into_iter().find(|s| sounds.contains(s)))
}
