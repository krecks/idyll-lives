//! Food and dishes on tables, counters and floors, as logic (S-02): the engine-free half of
//! web/src/render/pc/items.ts (sim-core `items.rs`, `ItemPlacement`).
//!
//! They change far more often than furniture (every serving taken, every plate put down), so they are drawn apart
//! from the world's objects: one instanced draw per mesh of each item model's template (content `items[].model`,
//! `item.*` in the manifest), written again when the simulation sends new items. Food that has gone off gets a
//! grey-green film on top (`molds`: a flattened sphere of 6 segments, colour `MOLD_COLOR` at `MOLD_OPACITY`, no
//! shadows). Items in a fridge aren't drawn. Items are picked by a small box each (the pie menu: eat, clear away).
//! The templates (a 10 cm block for a missing file, `ITEM_STAND_IN`), the generation guard of an async rebuild and the
//! idle build of other lots' generated models are the renderer's.

use std::collections::HashMap;

use client_base::content_index::Content;
use client_base::protocol_build::{ItemPlacement, ItemState};

use crate::math::{compose, quat_yaw_pitch_roll};

/// Pick boxes are at least this wide (m): plates are small at game distance.
pub const MIN_PICK: f64 = 0.3;
/// The mould film's colour (gamma space) and opacity.
pub const MOLD_COLOR: [f64; 3] = [0.42, 0.5, 0.32];
pub const MOLD_OPACITY: f64 = 0.85;

/// Where items show: the storey in view, the storey of a lot row and how high each stands.
pub trait ItemView {
    /// The storey a lot row is on (-1: the basement).
    fn storey_of(&self, z: f64) -> f64;
    /// Whether storey `k` shows with the storey in view.
    fn shown(&self, k: f64) -> bool;
    /// The same row on the ground's rows.
    fn ground_z(&self, z: f64) -> f64;
    fn storey_height(&self) -> f64;
    /// Whether a ground point (tiles) on storey `k` is in the lot being viewed (and in no flat that may not be shown open).
    fn in_view(&self, x: f64, z: f64, k: f64) -> bool;
}

/// A drawn item's pick box (metres; ground rows).
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedItem {
    pub id: f64,
    pub min_x: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_z: f64,
    pub y0: f64,
    pub height: f64,
}

/// An item's model key: its kind's `model`, else `item.<def>`.
pub fn item_model(content: &Content, def: &str) -> String {
    content
        .item(def)
        .and_then(|d| d.model.clone())
        .unwrap_or_else(|| format!("item.{def}"))
}

/// The items to draw, by model in the order first seen (indices into `items`): not stored, on a storey shown, in view.
pub fn shown_items(
    items: &[ItemPlacement],
    content: &Content,
    view: &dyn ItemView,
) -> Vec<(String, Vec<usize>)> {
    let mut by: Vec<(String, Vec<usize>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        let k = view.storey_of(it.z);
        if it.state == ItemState::Stored
            || !view.shown(k)
            || !view.in_view(it.x, view.ground_z(it.z), k)
        {
            continue;
        }
        let model = item_model(content, &it.def);
        let n = *at.entry(model.clone()).or_insert_with(|| {
            by.push((model, Vec::new()));
            by.len() - 1
        });
        by[n].1.push(i);
    }
    by
}

/// The items drawn: per model of `shown_items`, its copies' matrices; the pick boxes; the mould films' matrices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemsBuilt {
    pub models: Vec<(String, Vec<f32>)>,
    pub placed: Vec<PlacedItem>,
    pub molds: Vec<f32>,
}

/// Places the shown items (`shown`, from `shown_items`) with their templates' heights (`height(model)`, the template's
/// box): turned like what they stand on, on their storey, picked by a box at least `MIN_PICK` wide; food gone off
/// with a film of mould at 85 % of its height.
pub fn place_items(
    items: &[ItemPlacement],
    content: &Content,
    view: &dyn ItemView,
    shown: Vec<(String, Vec<usize>)>,
    height: &dyn Fn(&str) -> f64,
) -> ItemsBuilt {
    let mut out = ItemsBuilt::default();
    let mut m = [0.0; 16];
    for (model, list) in shown {
        let h = height(&model);
        let mut matrices = Vec::with_capacity(list.len() * 16);
        for i in list {
            let it = &items[i];
            let (x, y, z) = (
                it.x,
                view.storey_of(it.z) * view.storey_height() + it.y,
                view.ground_z(it.z),
            );
            compose(
                1.0,
                1.0,
                1.0,
                &quat_yaw_pitch_roll(it.yaw, 0.0, 0.0),
                x,
                y,
                z,
                &mut m,
            );
            matrices.extend(m.map(|v| v as f32));
            let half = MIN_PICK.max(content.item(&it.def).and_then(|d| d.radius).unwrap_or(0.12))
                / 2.0
                + 0.05;
            out.placed.push(PlacedItem {
                id: it.id,
                min_x: x - half,
                min_z: z - half,
                max_x: x + half,
                max_z: z + half,
                y0: y,
                height: 0.12f64.max(h),
            });
            if it.state == ItemState::Spoiled {
                let r = half * 1.4;
                compose(
                    r,
                    0.025,
                    r,
                    &[0.0, 0.0, 0.0, 1.0],
                    x,
                    y + h * 0.85 + 0.01,
                    z,
                    &mut m,
                );
                out.molds.extend(m.map(|v| v as f32));
            }
        }
        out.models.push((model, matrices));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ground;
    impl ItemView for Ground {
        fn storey_of(&self, z: f64) -> f64 {
            if z >= 20.0 { 1.0 } else { 0.0 }
        }
        fn shown(&self, k: f64) -> bool {
            k <= 0.0
        }
        fn ground_z(&self, z: f64) -> f64 {
            z % 20.0
        }
        fn storey_height(&self) -> f64 {
            2.8
        }
        fn in_view(&self, x: f64, _: f64, _: f64) -> bool {
            x < 10.0
        }
    }

    fn item(id: f64, def: &str, x: f64, z: f64, state: &str) -> ItemPlacement {
        serde_json::from_value(serde_json::json!({
            "id": id, "def": def, "x": x, "z": z, "y": 0.9, "yaw": std::f64::consts::FRAC_PI_2, "servings": 1, "state": state, "household": 1
        }))
        .unwrap()
    }

    // Goldens from the TS (`ItemLayer.rebuild`'s arithmetic on the same items, `bun -e`, S-02's notes).
    #[test]
    fn items_drawn_where_they_stand_picked_by_a_box_and_spoiled_food_filmed() {
        let content = Content::new(client_base::testing::merged_content()).unwrap();
        let items = vec![
            item(1.0, "stew", 2.5, 3.5, "fresh"),
            item(2.0, "stew", 3.5, 3.5, "spoiled"),
            item(3.0, "plate", 1.0, 21.0, "dirty"),
            item(4.0, "plate", 12.0, 1.0, "dirty"),
            item(5.0, "milk", 1.0, 1.0, "stored"),
        ];
        let shown = shown_items(&items, &content, &Ground);
        assert_eq!(shown, vec![("item.stew".to_string(), vec![0, 1])]);
        let built = place_items(&items, &content, &Ground, shown, &|_| 0.2);
        assert_eq!(built.placed.len(), 2);
        let p = &built.placed[1];
        assert_eq!(
            [p.min_x, p.min_z, p.max_x, p.max_z, p.y0, p.height],
            [3.3, 3.3, 3.7, 3.7, 0.9, 0.2]
        );
        assert_eq!(&built.models[0].1[12..15], &[2.5, 0.9, 3.5]);
        // Turned a quarter: x goes to -z.
        assert!((built.models[0].1[2] - -1.0).abs() < 1e-6);
        assert_eq!(built.molds.len(), 16);
        assert_eq!(
            &built.molds[12..15],
            &[3.5, (0.9 + 0.2 * 0.85 + 0.01) as f32, 3.5]
        );
        assert!((built.molds[0] - 0.28).abs() < 1e-6);
    }
}
