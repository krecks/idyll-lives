//! The terrain's colours: a world's four greens, a crop's, and the hex and blend helpers they use.

use super::*;

/// An sRGB hex colour (`#rrggbb`) as 0..1 channels.
fn hex(c: &str) -> RGB {
    let p = |a: usize| f64::from(u8::from_str_radix(&c[a..a + 2], 16).unwrap_or(0)) / 255.0;
    RGB {
        r: p(1),
        g: p(3),
        b: p(5),
    }
}

/// The colour `t` of the way from `a` to `b`, per channel, into `out`.
pub(super) fn lerp(a: RGB, b: RGB, t: f64, out: &mut RGB) {
    out.r = a.r + (b.r - a.r) * t;
    out.g = a.g + (b.g - a.g) * t;
    out.b = a.b + (b.b - a.b) * t;
}

/// The terrain's colours: a world's four greens, and the rest.
#[derive(Clone)]
pub(super) struct TerrainPalette {
    pub(super) lush: RGB,
    pub(super) grass: RGB,
    pub(super) meadow: RGB,
    pub(super) hill: RGB,
    pub(super) dirt: RGB,
    pub(super) sand: RGB,
    pub(super) wet_sand: RGB,
    pub(super) rock: RGB,
    pub(super) snow: RGB,
    pub(super) alpine: RGB,
    pub(super) hedge: RGB,
    /// Each crop's colour from afar (`crop_colour`); none for pasture (the lawn shows).
    pub(super) crops: [Option<RGB>; 7],
}

pub(super) fn crop_index(c: Crop) -> usize {
    match c {
        Crop::Wheat => 0,
        Crop::Rows => 1,
        Crop::Plough => 2,
        Crop::Stubble => 3,
        Crop::Hay => 4,
        Crop::Rape => 5,
        Crop::Pasture => 6,
    }
}

pub(super) fn terrain_palette(greens: &[String; 4]) -> TerrainPalette {
    let crops = [
        Crop::Wheat,
        Crop::Rows,
        Crop::Plough,
        Crop::Stubble,
        Crop::Hay,
        Crop::Rape,
        Crop::Pasture,
    ]
    .map(|c| crop_colour(c).map(|[r, g, b]| RGB { r, g, b }));
    TerrainPalette {
        lush: hex(&greens[0]),
        grass: hex(&greens[1]),
        meadow: hex(&greens[2]),
        hill: hex(&greens[3]),
        dirt: hex("#7C6748"),
        sand: hex("#D8C89A"),
        wet_sand: hex("#A99A72"),
        rock: hex("#7A7064"),
        snow: hex("#F1F3F4"),
        alpine: hex("#8FA266"),
        hedge: hex(HEDGE_LOOK.leaf),
        crops,
    }
}
