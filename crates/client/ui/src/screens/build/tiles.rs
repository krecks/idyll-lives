//! The dock's tiles and chips, shared by Furnish and Construct: the grid's tiles, their pictures and price tags, and
//! the row of category chips above them.

use super::*;
use crate::kit::Id;
use client_base::content_types_a::ObjectDef;

/// A tile and the gap between tiles.
pub(super) const TILE: f32 = 96.0;
pub(super) const GAP: f32 = 8.0;

/// A chip of the dock's row of categories (Furnish's categories, Construct's tools): its icon and words, the chosen
/// one a filled pill. `el` gives it its role, state and sense.
pub(super) fn category_chip(
    b: &mut Build,
    key: &str,
    icon: &str,
    label: &str,
    active: bool,
    el: impl FnOnce(El) -> El,
) -> Response {
    let (hovered, _) = b.held(b.id_of(key));
    let fill = if active {
        ACCENT
    } else if hovered {
        HAIRLINE
    } else {
        CLEAR
    };
    let ink = if active {
        TEXT_INVERSE
    } else if hovered {
        TEXT_STRONG
    } else {
        TEXT_MUTED
    };
    let shell = El::row()
        .key(key)
        .gap(5.0)
        .h(28.0)
        .pad_xy(10.0, 0.0)
        .fixed()
        .align(AlignItems::CENTER)
        .bg(fill, RADIUS_PILL)
        .access(Kind::Button, label);
    b.with(el(shell), |b| {
        b.icon(icon, 13.5, ink);
        b.add(El::text(label, Style::new(11.5, 650), ink));
    })
}

/// How many tiles a row of the grid `id` (as last laid out, its padding 2 + 4 across) holds, and how wide each is
/// to fill it.
pub(super) fn columns(b: &Build, id: Id) -> (usize, f32) {
    let width = b
        .rect(id)
        .map_or(b.canvas()[0] - 2.0 * EDGE - 20.0, |r| r[2] - 6.0);
    let cols = (((width + GAP) / (TILE + GAP)).floor() as usize).max(1);
    (cols, (width - GAP * (cols - 1) as f32) / cols as f32)
}

/// A tile of the dock's grid (Furnish's items, Construct's looks), `width` wide: white and rounded, lifted under the
/// pointer, ringed in the accent while `active`. `id` is `b.id_of(key)`, hashed once by the caller, who needs it too. Its
/// name, role and sense are the caller's.
pub(super) fn tile_el(b: &mut Build, key: &str, id: Id, width: f32, active: bool) -> El {
    let (over, held) = b.held(id);
    let lift = b.tween_of(id, "lift", f32::from(u8::from(over && !held)), FAST);
    let mut look = Look {
        paint: crate::layout::Paint::Radial { to: SURFACE_MUTED },
        color: SURFACE,
        radius: 12.0,
        ..Look::NONE
    }
    .border(
        1.0,
        if over {
            crate::paint::faded(ACCENT, 0.35)
        } else {
            HAIRLINE
        },
    )
    .shadow(if over { SHADOW_MD } else { SHADOW_SM });
    if active {
        look = look.border(2.0, ACCENT);
    }
    El::new()
        .key(key)
        .size(width, TILE)
        .fixed()
        .look(look)
        .shift(0.0, -3.0 * lift)
}

/// Item `def`'s catalog picture filling a tile `width` wide, greyed when `dim`, fading in when the tile was already
/// `shown`. False while the app has yet to draw it (asked for here): the caller puts something in its place.
pub(super) fn picture(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    def: &ObjectDef,
    width: f32,
    dim: bool,
    shown: bool,
) -> bool {
    let footprint = def.footprint.map_or([1.0, 1.0], |f| [f.0, f.1]);
    picture_of(b, ui, v, &def.model, footprint, width, dim, shown)
}

/// `picture` of the model `model` (an item's, or a floor covering's `floor_key`) on `footprint`.
#[allow(clippy::too_many_arguments)]
pub(super) fn picture_of(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    model: &str,
    footprint: [f64; 2],
    width: f32,
    dim: bool,
    shown: bool,
) -> bool {
    let Some(uv) = (v.picture)(model) else {
        ui.pictures.push((model.to_string(), footprint));
        return false;
    };
    let side = (width - 8.0).min(TILE - 8.0);
    let mut img = El::new().size(side, side).fixed();
    img.look = Look {
        paint: crate::layout::Paint::Image {
            id: PICTURES_IMAGE,
            uv,
        },
        color: if dim { [0.6, 0.6, 0.6, 1.0] } else { [1.0; 4] },
        // (A floor covering's picture fills its square: rounded as its swatch was.)
        radius: 8.0,
        ..Look::NONE
    };
    b.add(if shown {
        img.enter(Move::FADE.over(SLOW))
    } else {
        img
    });
    true
}

/// What a price reads: "Free" in Creative or at nothing, else the cash and its `unit` (as "/m").
pub(super) fn price_words(v: &View, price: f64, unit: &str) -> String {
    if v.game.place.creative || price == 0.0 {
        "Free".into()
    } else {
        format!("{}{unit}", cash(v, price))
    }
}

/// A tile's price (`price_words`), small in its bottom-right corner, red where the funds don't reach.
pub(super) fn price_tag(b: &mut Build, v: &View, price: f64, unit: &str) {
    let ink = if v.game.affords(price) { GOOD } else { BAD };
    let el = El::text(&price_words(v, price, unit), Style::new(10.0, 700), ink)
        .absolute(None, None, Some(4.0), Some(4.0))
        .h(16.0)
        .pad_xy(5.0, 0.0)
        .look(Look::fill(GLASS_STRONG, RADIUS_PILL))
        .tabular()
        .leading(1.6);
    b.add(el);
}
