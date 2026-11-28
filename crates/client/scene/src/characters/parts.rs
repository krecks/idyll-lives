//! A resident's part meshes (`residents`): which parts every resident has and which their clothes show, the shells'
//! categories, the surface each part is drawn with, and which parts are drawn by size on screen (the low-detail body
//! far away, the small face parts and the hair's wisps close up): a port of characters/parts.ts (S-03).

use super::data::{BodyData, CLOSE_UP};
use super::outfit::SHELL_BITS;
use std::collections::HashMap;

/// Life stages without facial hair.
pub const YOUNG_STAGES: [&str; 3] = ["baby", "child", "teen"];
/// Parts every Sim has (besides the body's skin, hair and clothes).
pub const FACE_PARTS: [&str; 5] = ["eyes", "brows", "lashes", "teeth", "tongue"];
/// A part's shell category as a `SHELL_BITS` bit (`top.jacket`, `lod.bottom.skirt`, `shoes.boots` ...); 0 for anything else.
pub fn shell_bit(part: &str) -> u32 {
    let p = part.strip_prefix("lod.").unwrap_or(part);
    if p.starts_with("top.") {
        SHELL_BITS.top
    } else if p.starts_with("bottom.") {
        SHELL_BITS.bottom
    } else if p.starts_with("shoes.") {
        SHELL_BITS.shoes
    } else {
        0
    }
}
/// The body's skin chunks a Sim wearing `parts` shows (those no worn garment hides completely).
pub fn skin_chunks(body: &BodyData, parts: &[String]) -> Vec<String> {
    body.body_chunks
        .iter()
        .filter(|(_, hiders)| !hiders.iter().any(|h| parts.contains(h)))
        .map(|(chunk, _)| chunk.clone())
        .collect()
}
/// A held part's name and its colours from the end of its prop key (`<part>@<colorsKey>`, see `PlacedObject.held`).
pub fn part_colors(r: &str) -> (&str, Option<HashMap<String, String>>) {
    let Some(at) = r.find('@') else {
        return (r, None);
    };
    let colors = r[at + 1..]
        .split(',')
        .map(|p| match p.find(':') {
            Some(c) => (p[..c].to_string(), p[c + 1..].to_string()),
            None => (p[..p.len().saturating_sub(1)].to_string(), p.to_string()),
        })
        .collect();
    (&r[..at], Some(colors))
}
/// Drawn on Sims near the camera, far from it (the low-detail body and clothes), or always.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Always,
    Near,
    Far,
}

/// The part of a hair part's wisps (`hair.long` -> `hair.long.wisps`: its soft edges, drawn only close up).
pub fn wisps_of(hair: &str) -> String {
    format!("{hair}.wisps")
}
/// Whether a part is a hair part's wisps.
pub fn is_wisps(part: &str) -> bool {
    part.starts_with("hair.") && part.ends_with(".wisps")
}

/// The surface a part is drawn with (the engine's resident material).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterSurface {
    Body,
    Cloth,
    Cut,
    Hair,
    Wisp,
    Brow,
    Lash,
    Mouth,
    Eye,
}

/// The shells the shader cuts to the resident's own garment (`cut`: cloth, with the cut as its opacity): the trousers,
/// one mesh for every bottom with legs, and the long top, one mesh for every regular top. They have no `lod.` copy: far
/// off the low-detail body is painted.
pub const CUT_SHELLS: [&str; 2] = ["bottom.trousers", "top.long"];

/// The surface part `part` is drawn with.
pub fn surface_of(part: &str) -> CharacterSurface {
    use CharacterSurface::*;
    if part == "body" || part == "lod.body" || part == CLOSE_UP || part.starts_with("body.") {
        Body
    } else if part == "eyes" {
        Eye
    } else if part == "brows" {
        Brow
    } else if part == "lashes" {
        Lash
    } else if part == "teeth" || part == "tongue" {
        Mouth
    } else if CUT_SHELLS.contains(&part) {
        Cut
    } else if shell_bit(part) != 0 {
        Cloth
    } else if is_wisps(part) {
        Wisp
    } else {
        Hair
    }
}
/// Sims switch to the low-detail body and clothes below this projected size (px per 5 cm of face, at `LOD_HEIGHT_PX`
/// tall) and back above the second: the gap keeps a Sim at the threshold from flickering between them.
pub const LOD_FAR_PX: f64 = 1.8;
pub const LOD_NEAR_PX: f64 = 2.4;
/// The drawing's height (px) `LOD_FAR_PX` and `LOD_NEAR_PX` are measured at.
pub const LOD_HEIGHT_PX: f64 = 1080.0;
/// Far enough off to be posed in full only every few frames, the fingers left in the clips' fists, below this projected
/// size (px per 5 cm of face, as drawn) and back above the second.
pub const POSE_FAR_PX: f64 = 6.0;
pub const POSE_NEAR_PX: f64 = 7.0;
/// Small face parts are skipped on faces too small on screen to show them: the projected size (px) of a 5 cm feature
/// (a mouth, an eye with its brow) below which each isn't drawn.
pub fn detail_px(part: &str) -> Option<f64> {
    match part {
        "teeth" | "tongue" => Some(8.0),
        "lashes" => Some(3.0),
        "brows" => Some(2.0),
        _ => None,
    }
}
/// The hair's wisps (same measure): not drawn below the first, and thinned out by their shader from the second down to
/// it, so they come and go without a step.
pub const WISPS_PX: [f64; 2] = [4.0, 7.0];
/// The projected size (px per 5 cm of face) below which part `part` isn't drawn (0: always drawn).
pub fn detail_of(part: &str) -> f64 {
    detail_px(part).unwrap_or(if is_wisps(part) { WISPS_PX[0] } else { 0.0 })
}
/// Below this (same measure), a face doesn't run its morphs at all (expressions can't be seen).
pub const MORPH_PX: f64 = 3.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_told_apart() {
        assert_eq!(shell_bit("top.jacket"), SHELL_BITS.top);
        assert_eq!(shell_bit("lod.bottom.skirt"), SHELL_BITS.bottom);
        assert_eq!(shell_bit("shoes.boots"), SHELL_BITS.shoes);
        assert_eq!(shell_bit("hair.long"), 0);
        assert_eq!(shell_bit("topless"), 0);
        assert_eq!(surface_of("hd.body"), CharacterSurface::Body);
        assert_eq!(surface_of("top.long"), CharacterSurface::Cut);
        assert_eq!(surface_of("lod.top.tee"), CharacterSurface::Cloth);
        assert_eq!(surface_of("hair.long.wisps"), CharacterSurface::Wisp);
        assert_eq!(surface_of("hair.long"), CharacterSurface::Hair);
        assert_eq!(surface_of("teeth"), CharacterSurface::Mouth);
        assert_eq!(detail_of("hair.long.wisps"), 4.0);
        assert_eq!(detail_of("body"), 0.0);
        let (part, colors) = part_colors("lid@a:#fff,b:#000");
        assert_eq!(part, "lid");
        assert_eq!(colors.unwrap()["b"], "#000");
        assert_eq!(part_colors("lid").1, None);
    }
}
