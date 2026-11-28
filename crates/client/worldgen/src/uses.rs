//! Zone cells of step 2: a port of web/src/game/uses.ts (W0-041).
//!
//! What the land is to be used for, as the player paints it in step 2 (the UI calls these "zones";
//! in code they are uses, since `WorldZone`, the places' zones (`places.ts` `ZONE`) and
//! `render/shared/zones.ts` have the word already). A grid of `USE_CELL` m cells over the world from its corner, row-major, each
//! holding one use's code (0: none), kept run-length as `[count, code, count, code, ...]`.
//!
//! The layer rides on the draft as `OpenWorldDraft.uses` while the new game is set up. It never goes
//! into the town file nor the world's code: Build turns it into lots, and then it is done with.

pub use crate::open_draft::UseLayer;
pub use client_base::render_types::{USE_KINDS, UseKind};

use crate::roads_basics::Pt;
use crate::town_types::NeighbourhoodDraft;
use client_base::js;

/// A use cell's side (m).
pub const USE_CELL: f64 = 4.0;

/// A cell with no use.
pub const NO_USE: f64 = 0.0;

/// The uses as `USE_KINDS` lists them (the enum's variants in their codes' order).
const KINDS: [UseKind; 5] = [
    UseKind::Homes,
    UseKind::Rows,
    UseKind::Shops,
    UseKind::Green,
    UseKind::Public,
];

/// Each use's code in a layer's cells.
pub fn use_code(kind: UseKind) -> f64 {
    match kind {
        UseKind::Homes => 1.0,
        UseKind::Rows => 2.0,
        UseKind::Shops => 3.0,
        UseKind::Green => 4.0,
        UseKind::Public => 5.0,
    }
}

/// `USE_CODE` as a table: each use's code, in `USE_KINDS` order.
pub const USE_CODE: [f64; 5] = [1.0, 2.0, 3.0, 4.0, 5.0];

/// The use a cell's code stands for; None for none, or a code no use has.
pub fn use_of_code(code: f64) -> Option<UseKind> {
    let k = code - 1.0;
    if (0.0..5.0).contains(&k) && k.fract() == 0.0 {
        Some(KINDS[k as usize])
    } else {
        None
    }
}

/// Each use's colour (sRGB), on the overlay, the brush and the card's chips.
pub fn use_color(kind: UseKind) -> &'static str {
    match kind {
        UseKind::Homes => "#F2C94C",
        UseKind::Rows => "#F2994A",
        UseKind::Shops => "#9B6BDF",
        UseKind::Green => "#5DBB63",
        UseKind::Public => "#E05C9A",
    }
}

/// `USE_COLORS` as a table, in `USE_KINDS` order.
pub const USE_COLORS: [&str; 5] = ["#F2C94C", "#F2994A", "#9B6BDF", "#5DBB63", "#E05C9A"];

/// Each use's name for the player.
pub fn use_label(kind: UseKind) -> &'static str {
    match kind {
        UseKind::Homes => "Homes",
        UseKind::Rows => "Terraces & flats",
        UseKind::Shops => "Shops & work",
        UseKind::Green => "Parks & green",
        UseKind::Public => "Public places",
    }
}

/// `USE_LABELS` as a table, in `USE_KINDS` order.
pub const USE_LABELS: [&str; 5] = [
    "Homes",
    "Terraces & flats",
    "Shops & work",
    "Parks & green",
    "Public places",
];

/// How many cells across and down a world `width` x `depth` m takes (the last ones may hang over its edge).
pub fn use_grid(width: f64, depth: f64) -> (f64, f64) {
    (
        (width / USE_CELL).ceil().max(0.0),
        (depth / USE_CELL).ceil().max(0.0),
    )
}

/// A layer of `cols` x `rows` cells with no use anywhere.
pub fn uses_empty(cols: f64, rows: f64) -> UseLayer {
    let n = cols * rows;
    UseLayer {
        v: 1,
        cols,
        rows,
        cells: if n > 0.0 { vec![n, NO_USE] } else { vec![] },
    }
}

/// A layer of the empty use for `draft`'s world.
pub fn uses_for(draft: &NeighbourhoodDraft) -> UseLayer {
    let (cols, rows) = use_grid(draft.width, draft.depth);
    uses_empty(cols, rows)
}

/// `codes` (a code a cell, row-major, `cols` x `rows` of them) as a layer; a code no use has is taken as none.
pub fn pack_uses(codes: &[f64], cols: f64, rows: f64) -> UseLayer {
    let n = cols * rows;
    let mut cells: Vec<f64> = Vec::new();
    let mut run = 0.0;
    let mut code = -1.0;
    let mut k = 0.0;
    while k < n {
        let raw = codes.get(k as usize).copied().unwrap_or(NO_USE);
        let c = if use_of_code(raw).is_some() {
            raw
        } else {
            NO_USE
        };
        if c == code {
            run += 1.0;
            k += 1.0;
            continue;
        }
        if run != 0.0 {
            cells.push(run);
            cells.push(code);
        }
        run = 1.0;
        code = c;
        k += 1.0;
    }
    if run != 0.0 {
        cells.push(run);
        cells.push(code);
    }
    UseLayer {
        v: 1,
        cols,
        rows,
        cells,
    }
}

/// `layer`'s cells, a code each, row-major (cell (`i`, `j`) at `j * cols + i`). (The TS keeps the result with the layer; here it is made each time.)
pub fn unpack_uses(layer: &UseLayer) -> Vec<u8> {
    let n = (layer.cols * layer.rows).max(0.0) as usize;
    let mut out = vec![0u8; n];
    let mut k = 0usize;
    let mut r = 0usize;
    while r + 1 < layer.cells.len() && k < n {
        let (count, code) = (layer.cells[r], layer.cells[r + 1]);
        let end = (k as f64 + count).min(n as f64).max(0.0) as usize;
        if use_of_code(code).is_some() {
            // `fill(code, k, end)` on a Uint8Array: the code taken mod 256.
            let v = js::to_uint32(code) as u8;
            if end > k {
                out[k..end].fill(v);
            }
        }
        k = end;
        r += 2;
    }
    out
}

/// The use at a town point (`x`, `z`, m); None where there is none, or off the layer.
pub fn use_at(layer: &UseLayer, x: f64, z: f64) -> Option<UseKind> {
    let (i, j) = ((x / USE_CELL).floor(), (z / USE_CELL).floor());
    if i < 0.0 || j < 0.0 || i >= layer.cols || j >= layer.rows {
        return None;
    }
    let cells = unpack_uses(layer);
    use_of_code(
        cells
            .get((j * layer.cols + i) as usize)
            .copied()
            .unwrap_or(0) as f64,
    )
}

/// A fingerprint of `layer`'s cells (none: ''): the same uses give the same hash however their runs
/// were split, and a cell changed gives another.
pub fn uses_hash(layer: Option<&UseLayer>) -> String {
    let Some(layer) = layer else {
        return String::new();
    };
    let mut h = TextHash::new();
    // (The runs as `pack_uses` would write them: next runs of one code joined, empty ones left out.)
    let mut run = 0.0;
    let mut code = -1.0;
    let mut r = 0;
    while r + 1 < layer.cells.len() {
        let count = layer.cells[r];
        let c = if use_of_code(layer.cells[r + 1]).is_some() {
            layer.cells[r + 1]
        } else {
            NO_USE
        };
        r += 2;
        if count <= 0.0 {
            continue;
        }
        if c == code {
            run += count;
            continue;
        }
        if run != 0.0 {
            h.number(run).number(code);
        }
        run = count;
        code = c;
    }
    if run != 0.0 {
        h.number(run).number(code);
    }
    format!(
        "{}x{}:{}",
        js::number_to_string(layer.cols),
        js::number_to_string(layer.rows),
        h.value()
    )
}

/// A fingerprint of a town's layout (the plan step 2 edits): its size, its roads, its areas and the main
/// town's centre, and its uses. What Build makes the town from, so a layout whose hash is the proposal's
/// builds the proposal's town as it is. Lots, places and parking don't count.
pub fn layout_hash(plan: &NeighbourhoodDraft) -> String {
    let open = plan.open.as_ref();
    let tuple: (
        &f64,
        &f64,
        &Vec<client_base::protocol_town::RoadPlan>,
        &Vec<Vec<Pt>>,
        Option<&Vec<client_base::protocol_town::TownArea>>,
        Option<&Vec<crate::open_draft::CentreOutline>>,
    ) = (
        &plan.width,
        &plan.depth,
        &plan.roads,
        &plan.greens,
        open.map(|o| &o.areas),
        open.and_then(|o| o.centre.as_ref()),
    );
    let text = js::stringify(&tuple);
    format!(
        "{}:{}",
        TextHash::new().text(&text).value(),
        uses_hash(open.and_then(|o| o.uses.as_ref()))
    )
}

/// Two 32-bit FNV-style hashes run side by side over what is fed in (as `land.ts` `landHash`).
struct TextHash {
    a: u32,
    b: u32,
}

impl TextHash {
    fn new() -> Self {
        TextHash {
            a: 0x811c9dc5,
            b: 0x1b873593,
        }
    }

    fn mix(&mut self, v: f64) {
        let v = js::to_int32(v) & 0xffff;
        self.a = js::imul((self.a as i32) ^ v, 0x01000193) as u32;
        self.b = (js::imul((self.b as i32) ^ v, 0x85ebca6bu32 as i32) as u32) ^ (self.b >> 13);
    }

    fn number(&mut self, v: f64) -> &mut Self {
        self.mix(v);
        self.mix((js::to_uint32(v) >> 16) as f64);
        self
    }

    fn text(&mut self, s: &str) -> &mut Self {
        for u in s.encode_utf16() {
            self.mix(u as f64);
        }
        self
    }

    fn value(&self) -> String {
        format!(
            "{}{}",
            js::to_radix(self.a as u64, 36),
            js::to_radix(self.b as u64, 36)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_draft::OpenWorldDraft;
    use client_base::protocol_town::{RoadEnd, RoadPlan};
    use std::collections::BTreeMap;

    /// A layer's cells, `cols` x `rows`, painted with a few blocks of each use.
    fn painted(cols: usize, rows: usize) -> Vec<f64> {
        let mut codes = vec![0.0; cols * rows];
        for j in 0..rows {
            for i in 0..cols {
                codes[j * cols + i] = (((i >> 2) + (j >> 3)) % 6) as f64;
            }
        }
        codes
    }

    fn as_f64(v: &[u8]) -> Vec<f64> {
        v.iter().map(|&c| c as f64).collect()
    }

    #[test]
    fn each_use_has_its_code_from_1_a_colour_and_a_name_0_is_none() {
        let codes: Vec<f64> = KINDS.iter().map(|&k| use_code(k)).collect();
        assert_eq!(codes, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(codes, USE_CODE.to_vec());
        assert_eq!(USE_KINDS.len(), 5);
        for (n, &k) in KINDS.iter().enumerate() {
            assert_eq!(use_of_code(use_code(k)), Some(k));
            assert_eq!(use_color(k), USE_COLORS[n]);
            assert_eq!(use_label(k), USE_LABELS[n]);
            let c = use_color(k).as_bytes();
            assert!(
                c.len() == 7
                    && c[0] == b'#'
                    && c[1..]
                        .iter()
                        .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(b))
            );
            assert!(!use_label(k).is_empty());
        }
        assert_eq!(use_of_code(NO_USE), None);
        assert_eq!(use_of_code(6.0), None);
        assert_eq!(use_color(UseKind::Homes), "#F2C94C");
    }

    #[test]
    fn packed_and_unpacked_the_cells_are_as_they_were_in_runs_of_one_code() {
        let (cols, rows) = (37, 23);
        let codes = painted(cols, rows);
        let layer = pack_uses(&codes, cols as f64, rows as f64);
        assert_eq!(
            (layer.v, layer.cols, layer.rows),
            (1, cols as f64, rows as f64)
        );
        assert_eq!(layer.cells.len() % 2, 0);
        let total: f64 = layer.cells.iter().step_by(2).sum();
        assert_eq!(total, (cols * rows) as f64);
        let mut k = 3;
        while k < layer.cells.len() {
            assert_ne!(layer.cells[k], layer.cells[k - 2]);
            k += 2;
        }
        // (Painted codes of 0 to 5: every one a use or none.)
        assert_eq!(as_f64(&unpack_uses(&layer)), codes);
        // (Through JSON too, as a draft crosses to the worker.)
        let back: UseLayer = serde_json::from_str(&serde_json::to_string(&layer).unwrap()).unwrap();
        assert_eq!(as_f64(&unpack_uses(&back)), codes);
    }

    #[test]
    fn a_code_no_use_has_is_packed_as_none() {
        let layer = pack_uses(&[1.0, 9.0, 2.0, -1.0], 4.0, 1.0);
        assert_eq!(unpack_uses(&layer), vec![1, 0, 2, 0]);
    }

    #[test]
    fn an_empty_layer_has_no_use_anywhere_and_is_what_packing_no_uses_gives() {
        let layer = uses_empty(10.0, 6.0);
        assert_eq!(
            layer,
            UseLayer {
                v: 1,
                cols: 10.0,
                rows: 6.0,
                cells: vec![60.0, NO_USE]
            }
        );
        assert!(unpack_uses(&layer).iter().all(|&c| c == 0));
        assert_eq!(pack_uses(&[0.0; 60], 10.0, 6.0), layer);
        assert_eq!(uses_empty(0.0, 0.0).cells, Vec::<f64>::new());
        assert_eq!(
            use_grid(1001.0, 400.0),
            ((1001.0 / USE_CELL).ceil(), 400.0 / USE_CELL)
        );
    }

    #[test]
    fn the_use_at_a_town_point_is_its_cells_none_off_the_layer() {
        let mut codes = vec![0.0; 4 * 3];
        codes[4 + 2] = use_code(UseKind::Shops);
        let layer = pack_uses(&codes, 4.0, 3.0);
        assert_eq!(
            use_at(&layer, 2.0 * USE_CELL + 0.5, USE_CELL + 3.9),
            Some(UseKind::Shops)
        );
        assert_eq!(use_at(&layer, 0.5, 0.5), None);
        assert_eq!(use_at(&layer, -0.1, 1.0), None);
        assert_eq!(use_at(&layer, 4.0 * USE_CELL, 1.0), None);
    }

    #[test]
    fn the_hash_the_same_cells_the_same_however_their_runs_were_split_a_cell_changed_another() {
        let (cols, rows) = (40, 30);
        let codes = painted(cols, rows);
        let layer = pack_uses(&codes, cols as f64, rows as f64);
        let hash = uses_hash(Some(&layer));
        assert_eq!(
            uses_hash(Some(&pack_uses(&codes, cols as f64, rows as f64))),
            hash
        );
        let back: UseLayer = serde_json::from_str(&serde_json::to_string(&layer).unwrap()).unwrap();
        assert_eq!(uses_hash(Some(&back)), hash);
        // (The first run split in two, and an empty run put in.)
        let mut cells = vec![
            1.0,
            layer.cells[1],
            layer.cells[0] - 1.0,
            layer.cells[1],
            0.0,
            3.0,
        ];
        cells.extend_from_slice(&layer.cells[2..]);
        let split = UseLayer {
            cells,
            ..layer.clone()
        };
        assert_eq!(uses_hash(Some(&split)), hash);
        let mut changed = codes.clone();
        let last = cols * rows - 1;
        changed[last] = (changed[last] + 1.0) % 6.0;
        assert_ne!(
            uses_hash(Some(&pack_uses(&changed, cols as f64, rows as f64))),
            hash
        );
        assert_ne!(
            uses_hash(Some(&uses_empty(cols as f64, rows as f64))),
            uses_hash(Some(&uses_empty(rows as f64, cols as f64)))
        );
        assert_eq!(uses_hash(None), "");
    }

    fn open_with(uses: UseLayer) -> OpenWorldDraft {
        OpenWorldDraft {
            areas: vec![],
            zones: vec![],
            water: vec![],
            pads: BTreeMap::new(),
            parking: vec![],
            car_parks: None,
            places: None,
            centre: None,
            high_streets: None,
            squares: None,
            relief: None,
            heights: None,
            land: None,
            plan: None,
            site: None,
            gentle: None,
            uses: Some(uses),
        }
    }

    fn plan_with(roads: Vec<RoadPlan>, open: OpenWorldDraft) -> NeighbourhoodDraft {
        NeighbourhoodDraft {
            name: String::new(),
            size: None,
            width: 400.0,
            depth: 400.0,
            slots: vec![],
            roads,
            greens: vec![],
            households: vec![],
            shells: None,
            residents_most: None,
            seed: None,
            world: None,
            open: Some(open),
            diagnostics: None,
        }
    }

    #[test]
    fn a_layouts_hash_follows_its_roads_and_uses_not_its_lots() {
        let road = RoadPlan {
            points: vec![[0.0, 10.0], [200.0, 10.0]],
            width: 8.0,
            ends: [RoadEnd::Out, RoadEnd::Out],
            name: None,
            lots: None,
            island: None,
            kind: None,
            area: None,
            bridge: None,
            bridges: None,
            oneway: None,
            raised: None,
            crosses: None,
        };
        let plan = plan_with(vec![road.clone()], open_with(uses_empty(100.0, 100.0)));
        let hash = layout_hash(&plan);
        assert_eq!(layout_hash(&plan.clone()), hash);
        // (Lots: `slots` are not hashed; the TS adds one empty slot, here the fields are not touched at all.)
        let wider = RoadPlan { width: 6.0, ..road };
        assert_ne!(
            layout_hash(&plan_with(vec![wider], open_with(uses_empty(100.0, 100.0)))),
            hash
        );
        let mut codes = as_f64(&unpack_uses(&uses_empty(100.0, 100.0)));
        codes[5] = use_code(UseKind::Homes);
        let painted_plan = plan_with(
            plan.roads.clone(),
            open_with(pack_uses(&codes, 100.0, 100.0)),
        );
        assert_ne!(layout_hash(&painted_plan), hash);
    }

    // not ported: uses.test.ts "a layout's hash" `slots: [{}]` case needs a PlotSlot value of no fields (the Rust type has required fields; slots are not hashed either way).

    /// Against `goldens/uses.json` (from `bun` on game/uses.ts): two roads, a green, areas, a centre and uses.
    #[test]
    fn bun_goldens() {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct G {
            codes: Vec<f64>,
            uses: String,
            empty: String,
            layout: String,
            no_centre: String,
            no_open: String,
            roads: Vec<RoadPlan>,
            greens: Vec<Vec<Pt>>,
            areas: Vec<client_base::protocol_town::TownArea>,
            centre: Vec<crate::open_draft::CentreOutline>,
        }
        let g: G = serde_json::from_str(include_str!("../goldens/uses.json")).unwrap();
        let uses = pack_uses(&g.codes, 100.0, 80.0);
        assert_eq!(uses_hash(Some(&uses)), g.uses);
        assert_eq!(uses_hash(Some(&uses_empty(13.0, 7.0))), g.empty);
        let mut open = open_with(uses);
        open.areas = g.areas;
        let mut plan = plan_with(g.roads, open);
        plan.depth = 320.0;
        plan.greens = g.greens;
        assert_eq!(layout_hash(&plan), g.no_centre);
        plan.open.as_mut().unwrap().centre = Some(g.centre);
        assert_eq!(layout_hash(&plan), g.layout);
        plan.open = None;
        assert_eq!(layout_hash(&plan), g.no_open);
    }
}
