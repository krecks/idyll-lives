//! The previews bench (`debug/previews.ts`, `/rs/?dev=previews`): eight portraits of looks from fixed seeds and the
//! catalog's pictures of the shop's first `count` things (or those `ids` names), drawn by the game's own preview
//! engine (R-20, `lot_view/previews.rs`) and laid out as the TS page's HTML lays them (`previews.html`'s rules).
//! `Spec` is the flags, `cells` the layout (pure, tested natively).
//!
//! Not here: the headings and captions (no text on a dev page, as the residents' sheets), `renderer=webgl`; the
//! household creator's stage (`stage=`) is not ported (the creator, P4, has none yet): asked for, the page says so.

use super::query::Query;

/// The page's background (`#e8eef3`), a picture's (white).
pub const PAGE: [u8; 3] = [0xe8, 0xee, 0xf3];

/// The page's flags.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub count: usize,
    pub ids: Option<Vec<String>>,
}

impl Spec {
    pub fn of(q: &Query) -> Result<Spec, String> {
        if q.has("stage") {
            return Err("previews: the household creator's stage (stage=) is not ported".into());
        }
        Ok(Spec {
            count: q.num("count").map_or(12, |n| n.max(0.0) as usize),
            ids: q.list("ids"),
        })
    }

    /// The looks' seeds and genders (`lookFromSeed(assets, gender, seed * 7919)`): men and women in turn.
    pub fn looks() -> [(&'static str, f64); 8] {
        std::array::from_fn(|i| {
            let seed = i + 1;
            (if seed % 2 == 1 { "male" } else { "female" }, (seed * 7919) as f64)
        })
    }
}

/// CSS pixels: a section's padding (top, left), its heading's box (14 px bold, its margins 4 and 8), a picture's side,
/// the gap between pictures, a caption's line under a picture (12 px, 2 px over it).
const PAD: [f32; 2] = [8.0, 16.0];
const HEADING: f32 = 4.0 + 17.0 + 8.0;
const SIDE: f32 = 140.0;
const GAP: f32 = 8.0;
const CAPTION: f32 = 2.0 + 15.0;

/// Where each picture's box is (x, y, side, in CSS pixels) on a page `width` wide: the portraits' row, then the
/// thumbnails', each section's pictures wrapping at its width.
pub fn cells(portraits: usize, thumbnails: usize, width: f32) -> Vec<[f32; 3]> {
    let per = (((width - 2.0 * PAD[1] + GAP) / (SIDE + GAP)).floor() as usize).max(1);
    let mut out = Vec::with_capacity(portraits + thumbnails);
    let mut top = 0.0;
    for n in [portraits, thumbnails] {
        let first = top + PAD[0] + HEADING;
        for i in 0..n {
            let (row, col) = ((i / per) as f32, (i % per) as f32);
            out.push([PAD[1] + col * (SIDE + GAP), first + row * (SIDE + CAPTION + GAP), SIDE]);
        }
        let rows = n.div_ceil(per) as f32;
        top = first + rows * (SIDE + CAPTION) + (rows - 1.0).max(0.0) * GAP + PAD[0];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_set_lies_as_the_ts_page_does() {
        let spec = Spec::of(&Query::of("http://x/rs/?dev=previews&ids=sofa,armchairWingback")).expect("flags");
        assert_eq!(spec.ids.as_ref().map(Vec::len), Some(2));
        assert!(Spec::of(&Query::of("http://x/rs/?dev=previews&stage=male")).is_err());
        assert_eq!(Spec::looks()[0], ("male", 7919.0));
        assert_eq!(Spec::looks()[1].0, "female");
        // The TS page at 1920 px (its picture, `render.mjs --pages previews-catalogue`): portraits at y 37, 148 px
        // apart; the thumbnails from y 239, twelve a row, the next row 165 px lower.
        let c = cells(8, 20, 1920.0);
        assert_eq!(c[0], [16.0, 37.0, 140.0]);
        assert_eq!(c[1][0], 164.0);
        assert_eq!(c[8], [16.0, 239.0, 140.0]);
        assert_eq!(c[8 + 11][0], 16.0 + 11.0 * 148.0);
        assert_eq!(c[8 + 12], [16.0, 404.0, 140.0]);
    }
}
