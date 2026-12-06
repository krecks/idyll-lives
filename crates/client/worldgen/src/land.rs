//! The height field: a port of web/src/game/land.ts (W0-032).

use crate::land_masks::rle;
use client_base::js;
use client_base::pmath;
use client_base::protocol_town::LandFile;
use std::collections::{BTreeMap, HashSet};

/// The height field's grain (m): the renderer's (its built cells, its finest ground quads).
pub const LAND_CELL: f64 = 2.0;
/// The cover's grain (m): woods, meadow and fields.
pub const COVER_CELL: f64 = 4.0;
/// A water level where there is no water (dry land).
pub const NONE: i16 = -32768;
/// The sea's level (cm): the water sheet the renderer draws (`WATER_Y`); water at this level is drawn by it.
pub const SEA_CM: i16 = -35;
/// Samples a side of a tile of `LandFile`.
pub const TILE: usize = 64;

/// What covers the ground in a cover cell (`Land.cover`).
pub struct Cover {
    pub open: u8,
    pub woods: u8,
    pub meadow: u8,
    pub fields: u8,
}

/// What covers the ground in a cover cell (`Land.cover`).
pub const COVER: Cover = Cover {
    open: 0,
    woods: 1,
    meadow: 2,
    fields: 3,
};

/// The land of a world (see the file's comment). Every array is row-major from the world's corner.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Land {
    /// Samples across (x) and down (z).
    pub cols: f64,
    pub rows: f64,
    /// The heights (cm).
    pub h: Vec<i16>,
    /// The water levels (cm), `NONE` where dry: a sample is wet where its water stands over its ground (`wet_at`).
    pub wl: Vec<i16>,
    /// What covers the ground (`COVER`), `cover_span(cols)` x `cover_span(rows)` cells of `COVER_CELL` m.
    pub cover: Vec<u8>,
    /// Which way the water runs where a river was drawn: 0 none (still, or not said), else the way as an angle
    /// (`flow_code`, `flow_of`). Missing: none anywhere (a land no river was drawn on, a generated one).
    pub flow: Option<Vec<u8>>,
    /// How it was first filled (`LandFile.seeded`): `drawn` or `follow`.
    pub seeded: String,
    /// Shaped since it was made or read.
    pub edited: bool,
}

/// A rectangle of samples (or of cover cells): `i0 <= i < i1` across, `j0 <= j < j1` down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandRect {
    pub i0: f64,
    pub j0: f64,
    pub i1: f64,
    pub j1: f64,
}

/// The cover part of a `LandPatch`.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverPatch {
    pub rect: LandRect,
    pub data: Vec<u8>,
}

/// What a rectangle of the land held before a stroke (row-major over `rect`): its undo.
#[derive(Clone, Debug, PartialEq)]
pub struct LandPatch {
    pub rect: LandRect,
    pub h: Option<Vec<i16>>,
    pub wl: Option<Vec<i16>>,
    pub flow: Option<Vec<u8>>,
    pub cover: Option<CoverPatch>,
}

/// How many ways `Land.flow` tells apart: codes 1 to `FLOW_WAYS`, a full turn.
pub const FLOW_WAYS: f64 = 255.0;

/// The code (`Land.flow`) of the way (`dx`, `dz`) (game space; any length but 0: 0, no way).
pub fn flow_code(dx: f64, dz: f64) -> u8 {
    if (dx == 0.0 || dx.is_nan()) && (dz == 0.0 || dz.is_nan()) {
        return 0;
    }
    let turn = pmath::atan2(dz, dx) / (2.0 * std::f64::consts::PI);
    (1.0 + (js::round((turn - turn.floor()) * FLOW_WAYS) % FLOW_WAYS)) as u8
}

/// The way (a unit vector, game space) `code` says, or None for 0.
pub fn flow_of(code: u8) -> Option<[f64; 2]> {
    if code == 0 {
        return None;
    }
    let a = ((code as f64 - 1.0) / FLOW_WAYS) * 2.0 * std::f64::consts::PI;
    Some([pmath::cos(a), pmath::sin(a)])
}

/// `land.flow`, made (all still) if it had none.
pub fn flows_of(land: &mut Land) -> &mut Vec<u8> {
    let n = (land.cols * land.rows) as usize;
    land.flow.get_or_insert_with(|| vec![0; n])
}

/// The cover cells over `samples` samples of the height field.
pub fn cover_span(samples: f64) -> f64 {
    ((samples * LAND_CELL) / COVER_CELL).ceil()
}

/// A flat, dry, open land for a `width` x `depth` m world (`LAND_CELL` samples over it, the edge held past the last). `seeded` is `drawn` or `follow` (the TS default: `drawn`).
pub fn blank_land(width: f64, depth: f64, seeded: &str) -> Land {
    let cols = 1.0_f64.max((width / LAND_CELL).ceil());
    let rows = 1.0_f64.max((depth / LAND_CELL).ceil());
    let n = (cols * rows) as usize;
    Land {
        cols,
        rows,
        h: vec![0; n],
        wl: vec![NONE; n],
        cover: vec![0; (cover_span(cols) * cover_span(rows)) as usize],
        flow: None,
        seeded: seeded.to_string(),
        edited: false,
    }
}

/// The land's height (m) at world point (`x`, `z`): between the four samples round it (bilinear), the edge's past the edge.
pub fn height_at(land: &Land, x: f64, z: f64) -> f64 {
    let (cols, rows) = (land.cols, land.rows);
    let h = &land.h;
    let fx = (cols - 1.0).min(0.0_f64.max(x / LAND_CELL));
    let fz = (rows - 1.0).min(0.0_f64.max(z / LAND_CELL));
    let i = fx.floor().min(0.0_f64.max(cols - 2.0));
    let j = fz.floor().min(0.0_f64.max(rows - 2.0));
    let (tx, tz) = (fx - i, fz - j);
    let (i1, j1) = ((i + 1.0).min(cols - 1.0), (j + 1.0).min(rows - 1.0));
    let at = |j: f64, i: f64| h[(j * cols + i) as usize] as f64;
    let top = at(j, i) * (1.0 - tx) + at(j, i1) * tx;
    let bottom = at(j1, i) * (1.0 - tx) + at(j1, i1) * tx;
    (top * (1.0 - tz) + bottom * tz) / 100.0
}

/// A short fingerprint of the land's contents (FNV-1a over its heights, water and cover): two
/// lands with the same one are, as near as matters, the same (the setup screens tell a shaped world
/// from the world as it was by it). '' for none.
pub fn land_hash(land: Option<&Land>) -> String {
    let Some(land) = land else {
        return String::new();
    };
    let mut a: i32 = 0x811c9dc5_u32 as i32;
    let mut b: i32 = 0x1b873593;
    let mut mix = |v: i32| {
        a = js::imul(a ^ (v & 0xffff), 0x01000193);
        b = js::imul(b ^ (v & 0xffff), 0x85ebca6b_u32 as i32) ^ (((b as u32) >> 13) as i32);
    };
    for &v in &land.h {
        mix(v as i32);
    }
    for &v in &land.wl {
        mix(v as i32);
    }
    for &v in &land.cover {
        mix(v as i32);
    }
    // (Only where a river says which way it runs: a land with none hashes as it did before there was flow.)
    if let Some(flow) = &land.flow {
        for (k, &v) in flow.iter().enumerate() {
            if v == 0 {
                continue;
            }
            mix(k as i32);
            mix(v as i32);
        }
    }
    format!(
        "{}x{}:{}{}",
        js::number_to_string(land.cols),
        js::number_to_string(land.rows),
        js::to_radix(a as u32 as u64, 36),
        js::to_radix(b as u32 as u64, 36)
    )
}

/// Whether sample (`i`, `j`) is under water (its level over its ground); false off the land.
pub fn wet_at(land: &Land, i: f64, j: f64) -> bool {
    if i < 0.0 || j < 0.0 || i >= land.cols || j >= land.rows {
        return false;
    }
    let k = (j * land.cols + i) as usize;
    land.wl[k] != NONE && land.wl[k] > land.h[k]
}

/// The tiles (`LandFile` indices: row-major, `ceil(cols / TILE)` a row) a rectangle of samples reaches.
pub fn tiles_of(rect: &LandRect, cols: f64) -> Vec<usize> {
    let tile = TILE as f64;
    let across = (cols / tile).ceil();
    let (ti0, tj0) = (
        (0.0_f64.max(rect.i0) / tile).floor(),
        (0.0_f64.max(rect.j0) / tile).floor(),
    );
    let (ti1, tj1) = ((cols.min(rect.i1) / tile).ceil(), (rect.j1 / tile).ceil());
    let mut out = Vec::new();
    let mut tj = tj0;
    while tj < tj1 {
        let mut ti = ti0;
        while ti < ti1 {
            out.push((tj * across + ti) as usize);
            ti += 1.0;
        }
        tj += 1.0;
    }
    out
}

/// Sets `list[t]`, growing the list as a JavaScript array grows (the holes left are '').
fn put(list: &mut Vec<String>, t: usize, text: String) {
    if list.len() <= t {
        list.resize(t + 1, String::new());
    }
    list[t] = text;
}

/// The land as the town file carries it. With `only`, `h`, `wl` and `flow` hold just those tiles (the rest of each
/// array left holes, here ''); the cover is always whole. `flow` only when some sample of the land has a way (none: the file
/// as it was before rivers ran).
pub fn encode_land(land: &Land, only: Option<&HashSet<usize>>) -> LandFile {
    let count =
        (land.cols / TILE as f64).ceil() as usize * (land.rows / TILE as f64).ceil() as usize;
    let mut h: Vec<String> = Vec::new();
    let mut wl: Vec<String> = Vec::new();
    let flows = land
        .flow
        .as_ref()
        .is_some_and(|f| f.iter().any(|&v| v != 0));
    let mut flow: Vec<String> = Vec::new();
    for t in 0..count {
        if let Some(only) = only
            && !only.contains(&t)
        {
            continue;
        }
        put(&mut h, t, code_tile(&land.h, land.cols, land.rows, t));
        put(
            &mut wl,
            t,
            if has_water(land, t) {
                code_tile(&land.wl, land.cols, land.rows, t)
            } else {
                String::new()
            },
        );
        if flows {
            put(&mut flow, t, flow_tile(land, t));
        }
    }
    LandFile {
        v: 1.0,
        cell: LAND_CELL,
        cols: land.cols,
        rows: land.rows,
        tile: TILE as f64,
        h,
        wl,
        flow: if flows { Some(flow) } else { None },
        cover: rle(&land.cover),
        seeded: land.seeded.clone(),
    }
}

/// What `encode_tiles` gives: tile index to coded tile.
#[derive(Clone, Debug, PartialEq)]
pub struct CodedTiles {
    pub h: BTreeMap<usize, String>,
    pub wl: BTreeMap<usize, String>,
    pub flow: Option<BTreeMap<usize, String>>,
}

/// `tiles` of the land, coded as `encode_land` codes them, by tile index: what a `shapeLand` command
/// sends (`ShapeLandMeta.land`). `flow` only on a land that has one (`Land.flow`): a tile with no way
/// anywhere in it '' (the way it had taken away).
pub fn encode_tiles(land: &Land, tiles: impl IntoIterator<Item = usize>) -> CodedTiles {
    let mut h = BTreeMap::new();
    let mut wl = BTreeMap::new();
    let mut flow = land.flow.as_ref().map(|_| BTreeMap::new());
    for t in tiles {
        h.insert(t, code_tile(&land.h, land.cols, land.rows, t));
        wl.insert(
            t,
            if has_water(land, t) {
                code_tile(&land.wl, land.cols, land.rows, t)
            } else {
                String::new()
            },
        );
        if let Some(flow) = &mut flow {
            flow.insert(t, flow_tile(land, t));
        }
    }
    CodedTiles { h, wl, flow }
}

/// The land a town file carried (a tile missing from `h` reads as flat at 0, from `wl` as dry, from `flow` as still).
pub fn decode_land(file: &LandFile) -> Land {
    let (cols, rows) = (file.cols, file.rows);
    let n = (cols * rows) as usize;
    let mut land = Land {
        cols,
        rows,
        h: vec![0; n],
        wl: vec![NONE; n],
        cover: vec![0; (cover_span(cols) * cover_span(rows)) as usize],
        flow: None,
        seeded: file.seeded.clone(),
        edited: false,
    };
    let count = (cols / TILE as f64).ceil() as usize * (rows / TILE as f64).ceil() as usize;
    let given = |list: &[String], t: usize| list.get(t).filter(|s| !s.is_empty()).cloned();
    for t in 0..count {
        if let Some(code) = given(&file.h, t) {
            read_tile(&code, &mut land.h, cols, rows, t);
        }
        if let Some(code) = given(&file.wl, t) {
            read_tile(&code, &mut land.wl, cols, rows, t);
        }
        if let Some(code) = file.flow.as_deref().and_then(|f| given(f, t)) {
            read_tile(&code, flows_of(&mut land), cols, rows, t);
        }
    }
    let mut at = 0.0_f64;
    let len = land.cover.len() as f64;
    let mut k = 0;
    while k + 1 < file.cover.len() {
        let end = len.min(at + file.cover[k]);
        let value = file.cover[k + 1];
        if value != 0.0 && !value.is_nan() {
            let v = js::to_int32(value) as u8;
            let mut x = at.max(0.0);
            while x < end {
                land.cover[x as usize] = v;
                x += 1.0;
            }
        }
        at += file.cover[k];
        k += 2;
    }
    land
}

// --- The tiles' coding -------------------------------------------------------------------------

/// Tile `t`'s samples: the first column and row, and how many across and down (cut short at the land's edge).
fn tile_box(cols: f64, rows: f64, t: usize) -> [usize; 4] {
    let across = (cols / TILE as f64).ceil() as usize;
    let (i0, j0) = ((t % across) * TILE, (t / across) * TILE);
    let (cols, rows) = (cols as usize, rows as usize);
    [
        i0,
        j0,
        TILE.min(cols.saturating_sub(i0)),
        TILE.min(rows.saturating_sub(j0)),
    ]
}

/// Tile `t` of `land.flow` coded, or '' with no way anywhere in it.
fn flow_tile(land: &Land, t: usize) -> String {
    let Some(flow) = &land.flow else {
        return String::new();
    };
    let cols = land.cols as usize;
    let [i0, j0, w, d] = tile_box(land.cols, land.rows, t);
    for j in j0..j0 + d {
        for k in j * cols + i0..j * cols + i0 + w {
            if flow[k] != 0 {
                return code_tile(flow, land.cols, land.rows, t);
            }
        }
    }
    String::new()
}

/// Whether any sample in tile `t` has a water level.
fn has_water(land: &Land, t: usize) -> bool {
    let cols = land.cols as usize;
    let [i0, j0, w, d] = tile_box(land.cols, land.rows, t);
    for j in j0..j0 + d {
        if land.wl[j * cols + i0..j * cols + i0 + w]
            .iter()
            .any(|&v| v != NONE)
        {
            return true;
        }
    }
    false
}

/// An element of `Int16Array` or `Uint8Array`: read as a number, stored as the typed array stores (wrapping).
trait Cell: Copy {
    fn get(self) -> i32;
    fn put(v: f64) -> Self;
}

impl Cell for i16 {
    fn get(self) -> i32 {
        self as i32
    }
    fn put(v: f64) -> Self {
        js::to_int32(v) as i16
    }
}

impl Cell for u8 {
    fn get(self) -> i32 {
        self as i32
    }
    fn put(v: f64) -> Self {
        js::to_int32(v) as u8
    }
}

/// Each sample of the tile less the one before it: the one left of it, or for the first of a row,
/// the first of the row above (the tile's first sample less 0). A flat tile is all zeros but one.
fn deltas<T: Cell>(values: &[T], cols: f64, rows: f64, t: usize, mut each: impl FnMut(i32)) {
    let cols_n = cols as usize;
    let [i0, j0, w, d] = tile_box(cols, rows, t);
    let mut first = 0;
    for j in j0..j0 + d {
        let row = j * cols_n + i0;
        each(values[row].get() - first);
        first = values[row].get();
        for k in row + 1..row + w {
            each(values[k].get() - values[k - 1].get());
        }
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `btoa` of bytes read as Latin-1 characters: standard alphabet, `=` padding.
fn btoa(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(BASE64[(n >> 18) as usize & 63] as char);
        out.push(BASE64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            BASE64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// `atob` to bytes: ASCII white space skipped, padding optional; anything else not base64 throws in JavaScript (here: panics).
pub fn atob(text: &str) -> Vec<u8> {
    let mut sextets: Vec<u32> = Vec::new();
    for c in text.bytes() {
        if matches!(c, b' ' | b'\t' | b'\n' | 0x0c | b'\r') {
            continue;
        }
        if c == b'=' {
            break;
        }
        let v = BASE64
            .iter()
            .position(|&x| x == c)
            .expect("atob: the string is not correctly encoded");
        sextets.push(v as u32);
    }
    assert!(
        sextets.len() % 4 != 1,
        "atob: the string is not correctly encoded"
    );
    let mut out = Vec::with_capacity(sextets.len() * 3 / 4);
    for chunk in sextets.chunks(4) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &s)| n | s << (18 - 6 * i));
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    out
}

/// Tile `t` of `values`: zigzag varints of its deltas (`deltas`), a run of zeros as 0x00 then the run's length, in base64.
fn code_tile<T: Cell>(values: &[T], cols: f64, rows: f64, t: usize) -> String {
    // (A tile is at most 3 bytes a sample.)
    let mut scratch: Vec<u8> = Vec::with_capacity(TILE * TILE * 3 + 8);
    let mut zeros: u32 = 0;
    fn varint(scratch: &mut Vec<u8>, mut v: u32) {
        while v >= 0x80 {
            scratch.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        scratch.push(v as u8);
    }
    fn flush(scratch: &mut Vec<u8>, zeros: &mut u32) {
        if *zeros == 0 {
            return;
        }
        scratch.push(0);
        varint(scratch, *zeros);
        *zeros = 0;
    }
    deltas(values, cols, rows, t, |d| {
        if d == 0 {
            zeros += 1;
            return;
        }
        flush(&mut scratch, &mut zeros);
        varint(
            &mut scratch,
            if d < 0 {
                (-2 * d - 1) as u32
            } else {
                (2 * d) as u32
            },
        );
    });
    flush(&mut scratch, &mut zeros);
    btoa(&scratch)
}

/// Tile `t` of `values` read back from `code_tile`'s string.
fn read_tile<T: Cell>(code: &str, values: &mut [T], cols: f64, rows: f64, t: usize) {
    let scratch = atob(code);
    let len = scratch.len();
    let mut at = 0;
    let varint = |at: &mut usize| -> f64 {
        let (mut v, mut shift) = (0.0_f64, 0);
        loop {
            // (Past the end the TS reads `undefined`: stop there.)
            let Some(&b) = scratch.get(*at) else {
                return v;
            };
            *at += 1;
            v += (b & 0x7f) as f64 * 2.0_f64.powi(shift);
            if b < 0x80 {
                return v;
            }
            shift += 7;
        }
    };
    let mut zeros = 0.0_f64;
    let mut next = || -> f64 {
        if zeros != 0.0 {
            zeros -= 1.0;
            return 0.0;
        }
        if at >= len {
            return 0.0;
        }
        let v = varint(&mut at);
        if v == 0.0 {
            zeros = varint(&mut at) - 1.0;
            return 0.0;
        }
        if v % 2.0 == 1.0 {
            -(v + 1.0) / 2.0
        } else {
            v / 2.0
        }
    };
    let cols_n = cols as usize;
    let [i0, j0, w, d] = tile_box(cols, rows, t);
    let mut first = 0.0_f64;
    for j in j0..j0 + d {
        let row = j * cols_n + i0;
        first += next();
        values[row] = T::put(first);
        for k in row + 1..row + w {
            values[k] = T::put(values[k - 1].get() as f64 + next());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::noise::{fbm, mulberry32};

    /// A land of `cols` x `rows` samples, its heights, water levels and cover from `fill`.
    fn land_of(cols: usize, rows: usize, mut fill: impl FnMut(usize) -> [i32; 3]) -> Land {
        let mut land = blank_land(cols as f64 * 2.0, rows as f64 * 2.0, "drawn");
        for k in 0..cols * rows {
            let f = fill(k);
            land.h[k] = f[0] as i16;
            land.wl[k] = f[1] as i16;
        }
        for k in 0..land.cover.len() {
            land.cover[k] = fill(k)[2] as u8;
        }
        land
    }

    fn same(a: &Land, b: &Land) {
        assert_eq!(b.cols, a.cols);
        assert_eq!(b.rows, a.rows);
        assert_eq!(b.seeded, a.seeded);
        assert_eq!(b.h, a.h);
        assert_eq!(b.wl, a.wl);
        assert_eq!(b.cover, a.cover);
    }

    /// Through JSON, as the town file and saves carry it.
    fn round_trip(land: &Land) -> Land {
        let text = serde_json::to_string(&encode_land(land, None)).unwrap();
        decode_land(&serde_json::from_str(&text).unwrap())
    }

    fn none() -> i32 {
        NONE as i32
    }

    #[test]
    fn random_heights_water_and_cover_tiles_cut_short_at_the_edge_read_back_the_same() {
        let mut rand = mulberry32(7.0);
        let mut land = land_of(150, 97, |_| {
            let h = (rand.next() * 65536.0).floor() as i32 - 32768;
            let w = if rand.next() < 0.3 {
                none()
            } else {
                (rand.next() * 65536.0).floor() as i32 - 32768
            };
            [h, w, (rand.next() * 4.0).floor() as i32]
        });
        land.seeded = "follow".to_string();
        let file = encode_land(&land, None);
        assert_eq!(file.h.len(), 3 * 2);
        same(&land, &round_trip(&land));
    }

    #[test]
    fn every_value_there_is_and_runs_of_each_length_read_back_the_same() {
        let land = land_of(256, 256, |k| {
            [k as i32 - 32768, 32767 - k as i32, (k % 4) as i32]
        });
        same(&land, &round_trip(&land));
        let mut rand = mulberry32(11.0);
        let mut v = 0;
        let stepped = land_of(200, 130, |_| {
            if rand.next() < 0.08 {
                v += (rand.next() * 400.0).floor() as i32 - 200;
            }
            let w = if rand.next() < 0.5 {
                none()
            } else {
                SEA_CM as i32
            };
            let c = if rand.next() < 0.95 { 0 } else { 1 };
            [v, w, c]
        });
        same(&stepped, &round_trip(&stepped));
    }

    #[test]
    fn a_rivers_way_codes_by_tile_and_reads_back_the_same_a_land_with_none_carries_no_flow() {
        let mut rand = mulberry32(19.0);
        let mut land = land_of(150, 97, |_| {
            let h = (rand.next() * 2000.0).floor() as i32;
            [h, if rand.next() < 0.5 { none() } else { 1500 }, 0]
        });
        let hash = land_hash(Some(&land));
        assert!(encode_land(&land, None).flow.is_none());
        assert!(encode_tiles(&land, [0, 1]).flow.is_none());
        land.flow = Some(vec![0; (land.cols * land.rows) as usize]);
        assert!(encode_land(&land, None).flow.is_none());
        assert_eq!(land_hash(Some(&land)), hash);
        let cols = land.cols as usize;
        for j in 10..90 {
            for i in 5..60 {
                let way = 1 + (rand.next() * FLOW_WAYS).floor() as u8;
                land.flow.as_mut().unwrap()[j * cols + i] = way;
            }
        }
        let file = encode_land(&land, None);
        let has: Vec<bool> = file
            .flow
            .as_ref()
            .unwrap()
            .iter()
            .map(|t| !t.is_empty())
            .collect();
        assert_eq!(has, [true, false, false, true, false, false]);
        let back = round_trip(&land);
        same(&land, &back);
        assert_eq!(back.flow, land.flow);
        assert_ne!(land_hash(Some(&land)), hash);
        let coded = encode_tiles(&land, [0, 2]).flow.unwrap();
        let want = BTreeMap::from([
            (0, file.flow.as_ref().unwrap()[0].clone()),
            (2, String::new()),
        ]);
        assert_eq!(coded, want);
        let mut still = file.clone();
        still.flow = None;
        assert!(decode_land(&still).flow.is_none());
    }

    #[test]
    fn a_way_codes_to_within_half_a_step_of_itself_all_round() {
        assert_eq!(flow_code(0.0, 0.0), 0);
        assert!(flow_of(0).is_none());
        let mut a = -std::f64::consts::PI;
        while a < std::f64::consts::PI {
            let code = flow_code(libm::cos(a) * 3.0, libm::sin(a) * 3.0);
            assert!(code >= 1 && code as f64 <= FLOW_WAYS);
            let [x, z] = flow_of(code).unwrap();
            let dot = (x * libm::cos(a) + z * libm::sin(a)).min(1.0);
            assert!(libm::acos(dot) <= std::f64::consts::PI / FLOW_WAYS + 1e-9);
            a += 0.013;
        }
    }

    #[test]
    fn no_water_anywhere_codes_every_tile_of_it_as_nothing() {
        let mut rand = mulberry32(3.0);
        let land = land_of(130, 70, |_| {
            [(rand.next() * 2000.0).floor() as i32, none(), 0]
        });
        let file = encode_land(&land, None);
        assert!(file.wl.iter().all(|t| t.is_empty()));
        assert_eq!(file.cover, vec![cover_span(130.0) * cover_span(70.0), 0.0]);
        same(&land, &round_trip(&land));
    }

    #[test]
    fn a_flat_tile_codes_to_under_16_bytes_at_any_height() {
        for h in [0, 1234, -500, 32767, -32768] {
            let land = land_of(TILE, TILE, |_| [h, none(), 0]);
            let file = encode_land(&land, None);
            assert_eq!(file.h.len(), 1);
            assert!(atob(&file.h[0]).len() < 16);
            same(&land, &round_trip(&land));
        }
        let sea = land_of(TILE, TILE, |_| [-200, SEA_CM as i32, 0]);
        assert!(atob(&encode_land(&sea, None).wl[0]).len() < 16);
    }

    #[test]
    fn a_stroke_codes_only_the_tiles_it_touched() {
        let mut rand = mulberry32(5.0);
        let land = land_of(200, 140, |_| {
            let h = (rand.next() * 3000.0).floor() as i32;
            [h, if rand.next() < 0.5 { none() } else { 100 }, 0]
        });
        let all = encode_land(&land, None);
        let only = encode_land(&land, Some(&HashSet::from([1, 5])));
        let present =
            |l: &[String]| -> Vec<usize> { (0..l.len()).filter(|&t| !l[t].is_empty()).collect() };
        assert_eq!(present(&only.h), [1, 5]);
        assert_eq!(present(&only.wl), [1, 5]);
        assert_eq!(
            [&only.h[1], &only.h[5], &only.wl[1], &only.wl[5]],
            [&all.h[1], &all.h[5], &all.wl[1], &all.wl[5]]
        );
        assert_eq!(only.cover, all.cover);
        let tiles = encode_tiles(&land, [5, 1]);
        assert_eq!(
            tiles,
            CodedTiles {
                h: BTreeMap::from([(1, all.h[1].clone()), (5, all.h[5].clone())]),
                wl: BTreeMap::from([(1, all.wl[1].clone()), (5, all.wl[5].clone())]),
                flow: None,
            }
        );
    }

    #[test]
    fn tiles_of_the_tiles_a_rectangle_reaches_clipped_to_the_land_across() {
        let r = |i0, j0, i1, j1| LandRect { i0, j0, i1, j1 };
        assert_eq!(tiles_of(&r(0.0, 0.0, 1.0, 1.0), 200.0), [0]);
        assert_eq!(tiles_of(&r(60.0, 60.0, 70.0, 70.0), 200.0), [0, 1, 4, 5]);
        assert_eq!(tiles_of(&r(190.0, 128.0, 260.0, 129.0), 200.0), [10, 11]);
        assert_eq!(tiles_of(&r(-5.0, 0.0, 64.0, 64.0), 200.0), [0]);
    }

    #[test]
    fn height_at_is_bilinear_between_samples_and_holds_the_edge_past_it() {
        let close = |a: f64, b: f64| assert!((a - b).abs() < 0.5e-9, "{a} vs {b}");
        let land = land_of(3, 2, |k| [k as i32 * 100, none(), 0]);
        assert_eq!(height_at(&land, 0.0, 0.0), 0.0);
        assert_eq!(height_at(&land, 2.0, 0.0), 1.0);
        close(height_at(&land, 1.0, 0.0), 0.5);
        close(height_at(&land, 1.0, 1.0), 2.0);
        close(height_at(&land, 3.0, 0.5), 1.5 + 0.75);
        assert_eq!(height_at(&land, -10.0, -10.0), 0.0);
        assert_eq!(height_at(&land, 50.0, 0.0), 2.0);
        assert_eq!(height_at(&land, 50.0, 50.0), 5.0);
        close(height_at(&land, 1.0, 50.0), 3.5);
        assert_eq!(
            height_at(&land_of(1, 1, |_| [250, none(), 0]), 7.0, -3.0),
            2.5
        );
    }

    #[test]
    fn wet_at_water_standing_over_the_ground_nothing_off_the_land() {
        let hs = [0, 0, 100, 100];
        let ws = [none(), 50, 50, 100];
        let land = land_of(2, 2, |k| [hs[k], ws[k], 0]);
        assert_eq!(
            [
                wet_at(&land, 0.0, 0.0),
                wet_at(&land, 1.0, 0.0),
                wet_at(&land, 0.0, 1.0),
                wet_at(&land, 1.0, 1.0)
            ],
            [false, true, false, false]
        );
        assert!(!(wet_at(&land, -1.0, 0.0) || wet_at(&land, 2.0, 0.0) || wet_at(&land, 0.0, 2.0)));
    }

    #[test]
    fn blank_land_flat_dry_and_open_over_the_world() {
        let land = blank_land(1024.0, 900.0, "drawn");
        assert_eq!([land.cols, land.rows], [512.0, 450.0]);
        assert!(land.h.iter().all(|&v| v == 0) && land.wl.iter().all(|&v| v == NONE));
        assert_eq!(land.cover.len(), 256 * 225);
        assert!(!land.edited);
    }

    #[test]
    fn a_1024_m_land_of_hills_a_town_and_a_lake_its_coded_size() {
        let w = 1024.0;
        let mut land = blank_land(w, w, "drawn");
        let smooth = |a: f64, b: f64, v: f64| {
            let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                let (x, z) = (i as f64 * 2.0, j as f64 * 2.0);
                let town = (x - 420.0).hypot(z - 560.0);
                let rise = smooth(160.0, 320.0, town);
                let mut h = rise
                    * (fbm(x * 0.006, z * 0.006, 9.0, 4, 0.0) * 60.0
                        + fbm(x * 0.03, z * 0.03, 10.0, 3, 0.0) * 4.0)
                    + smooth(380.0, 512.0, (x - 512.0).abs().max((z - 512.0).abs())) * 140.0;
                let lake = (x - 760.0).hypot(z - 260.0)
                    - 90.0 * (1.0 + 0.2 * libm::sin((z - 260.0).atan2(x - 760.0) * 3.0));
                if lake < 0.0 {
                    h = -0.35 - 4.0_f64.min(-lake * 0.22 + lake * lake * 0.004);
                    land.wl[j * cols + i] = SEA_CM;
                } else {
                    h = h.max(0.3 * smooth(0.0, 12.0, lake));
                }
                land.h[j * cols + i] = js::round(h * 100.0) as i16;
            }
        }
        for k in 0..land.cover.len() {
            let (x, z) = ((k % 256) as f64 * 4.0, (k / 256) as f64 * 4.0);
            let n = fbm(x * 0.01, z * 0.01, 21.0, 3, 0.0);
            land.cover[k] = if (x - 420.0).hypot(z - 560.0) < 200.0 {
                COVER.open
            } else if n > 0.62 {
                COVER.woods
            } else if n < 0.38 {
                COVER.meadow
            } else if n < 0.42 {
                COVER.fields
            } else {
                COVER.open
            };
        }
        let file = encode_land(&land, None);
        let json = serde_json::to_string(&file).unwrap().len();
        same(&land, &decode_land(&file));
        assert!(json < 600 * 1024);
    }

    // The base64 helpers against known `btoa` strings.
    #[test]
    fn base64_matches_btoa() {
        assert_eq!(btoa(b""), "");
        assert_eq!(btoa(b"f"), "Zg==");
        assert_eq!(btoa(b"fo"), "Zm8=");
        assert_eq!(btoa(b"foo"), "Zm9v");
        assert_eq!(atob("Zm9vYg"), b"foob");
    }
}
