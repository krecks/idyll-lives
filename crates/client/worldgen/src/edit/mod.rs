//! Step 2's town edits (`web/src/game/edit/*`, G-08): each a pure function from draft to draft, the land settled under
//! the result later (`land_follow::settle_edit`). `Edited` is `edited.ts`'s: the draft with the edit made and what it
//! cleared out of its way (lots, by their index in the draft it was made on), or why it was refused.
//!
//! The TS keeps identity caches (`WeakMap`s keyed by a draft's roads or slots) for the pointer's checks. A Rust draft is
//! a value with no identity, so the three a pointer move needs (the base ground, the roads' meets, a land's 8 m cells)
//! are kept per thread and told apart by value (G-09: a pointer move on a city, compare and all, measured under 0.1 ms; a stale key is never possible); every
//! other call works its answer out again (measured: `render-plan/notes/G-09.md`).

pub mod buildup;
pub mod checked;
pub mod ground;
pub mod lots;
pub mod streets;
#[cfg(test)]
mod tests;
pub mod uses;
pub mod villages;

use client_base::js;
use client_base::noise::mulberry32;
use client_base::pmath;

use crate::roads::Pt;
use crate::town_types::{NeighbourhoodDraft, Rect};
use crate::world::{WorldSpec, place_of, spec_of};
use crate::world_options::PartialWorldOptions;

/// An edit made: the draft, the lots it cleared out of its way (by their index in the draft it was made on), what the
/// player should know of it (`notes`, as clauses), the roads a street drawn made (`made`), the buildings a build-up
/// left out for the slopes (`left_out`), and whether the land must be settled under it again (`needs_settle`: every
/// edit's but a stroke of the zone brush).
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub draft: NeighbourhoodDraft,
    pub cleared: Vec<usize>,
    pub notes: Option<Vec<String>>,
    pub made: Option<Vec<usize>>,
    pub left_out: Option<usize>,
    pub needs_settle: bool,
}

impl Made {
    /// An edit that cleared `cleared`.
    pub fn of(draft: NeighbourhoodDraft, cleared: Vec<usize>) -> Self {
        Made {
            draft,
            cleared,
            notes: None,
            made: None,
            left_out: None,
            needs_settle: true,
        }
    }
}

/// `edited.ts` `Edited`: an edit made, or why it was refused.
pub type Edited = Result<Made, String>;

/// An edit that cleared nothing.
pub(crate) fn made(draft: NeighbourhoodDraft) -> Edited {
    Ok(Made::of(draft, Vec::new()))
}

/// A stream of numbers 0..1 from `seed` (`noise.ts` `mulberry32`).
pub(crate) fn stream(seed: f64) -> impl FnMut() -> f64 {
    let mut m = mulberry32(seed);
    move || m.next()
}

/// A 32-bit hash's last mixing step (MurmurHash3's).
pub(crate) fn scramble(h: u32) -> u32 {
    let mut h = h ^ (h >> 16);
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// One 32-bit seed from a seed and words (FNV-1a over them, each character's first UTF-16 unit as the TS's
/// `for (const ch of ...) ch.charCodeAt(0)` reads it, scrambled): the streams of `buildup.ts` and `build.ts`.
pub(crate) fn mix(seed: f64, words: &[&str]) -> f64 {
    let mut h = 0x811c_9dc5u32 ^ js::to_uint32(seed);
    for c in words.join("|").chars() {
        let mut b = [0u16; 2];
        h = (h ^ c.encode_utf16(&mut b)[0] as u32).wrapping_mul(0x0100_0193);
    }
    scramble(h) as f64
}

/// Rounded to the hundredth (`Math.round(v * 100) / 100`).
pub(crate) fn r2(v: f64) -> f64 {
    js::round(v * 100.0) / 100.0
}

/// How far a point is from a rectangle (0 inside it).
pub(crate) fn off_rect(r: &Rect, [x, z]: Pt) -> f64 {
    pmath::hypot(
        (r.x - x).max(0.0).max(x - r.x - r.w),
        (r.z - z).max(0.0).max(z - r.z - r.d),
    )
}

/// A rectangle.
pub(crate) fn rect(x: f64, z: f64, w: f64, d: f64) -> Rect {
    Rect {
        x,
        z,
        w,
        d,
        look: None,
    }
}

/// The spec `draft`'s world was laid out from (`world.ts` `specOf`): its lot mix, gaps, main town, hamlets.
pub(crate) fn spec_for(draft: &NeighbourhoodDraft) -> WorldSpec {
    let w = draft.world.as_ref();
    let kind = place_of(w.map_or("country", |w| w.kind.as_str()));
    let options = w
        .and_then(|w| w.options.as_ref())
        .map(PartialWorldOptions::from)
        .unwrap_or_default();
    spec_of(kind, &options)
}

/// A set of names in the order first added (a JS `Set<string>`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names(pub Vec<String>);

impl Names {
    pub fn has(&self, n: &str) -> bool {
        self.0.iter().any(|o| o == n)
    }
    pub fn add(&mut self, n: &str) {
        if !self.has(n) {
            self.0.push(n.to_string());
        }
    }
}

/// Every name in town: its roads', its places', its areas' and its own (none empty).
pub(crate) fn names_in(draft: &NeighbourhoodDraft) -> Names {
    let open = draft.open.as_ref();
    let mut out = Names::default();
    let mut add = |n: &str| {
        if !n.is_empty() {
            out.add(n)
        }
    };
    add(&draft.name);
    for r in &draft.roads {
        add(r.name.as_deref().unwrap_or(""));
    }
    for p in open.and_then(|o| o.places.as_ref()).into_iter().flatten() {
        add(&p.name);
    }
    for a in open.map(|o| o.areas.as_slice()).unwrap_or(&[]) {
        add(&a.name);
    }
    out
}
