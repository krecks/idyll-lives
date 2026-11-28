//! The town map's view box and labels: a port of web/src/ui/mapView.ts (W0-114).
//!
//! The town map's view (`TownPanel.svelte`): an SVG whose `viewBox` is the ground in view (m),
//! drawn into its box as SVG does by default (`xMidYMid meet`): scaled to fit, the same scale both
//! ways, and centred, with bands to spare when the box isn't the view's shape. Clicks, the wheel and
//! label sizes go by the scale it's drawn at, not by the box's width.
//!
//! North up: the map shows the ground as the 3D view does from above (game space is x east, z north,
//! and `render/pc/space.ts` mirrors the world in z for the engine, so there x is to the right and z
//! up the screen). SVG's y runs down the page, so the map's y is -z: the ground is drawn in game
//! coordinates under `GROUND` (a flip in y), and what must read upright (the names) is placed in the
//! SVG's own coordinates (`map_y`) under `UPRIGHT`.

use crate::tag_layout::{Box as TagBox, TagSpot, layout_tags};
use client_base::js::number_to_string;

/// The ground in view (m): the viewBox.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapView {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A box on screen (px), as `getBoundingClientRect` gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// The SVG's y of a ground point's `z` (m): north up the page.
pub fn map_y(z: f64) -> f64 {
    -z
}

/// The transform that draws game coordinates (x, z) north up: on the ground's layer.
pub const GROUND: &str = "scale(1 -1)";

/// The transform that sets a name upright again inside `GROUND`: its x and y are then the SVG's (`map_y`).
pub const UPRIGHT: &str = "scale(1 -1)";

/// The SVG's `viewBox` for the ground in view: x along, -z down (the view's north edge at its top).
pub fn view_box(view: &MapView) -> String {
    format!(
        "{} {} {} {}",
        number_to_string(view.x),
        number_to_string(map_y(view.z + view.d)),
        number_to_string(view.w),
        number_to_string(view.d)
    )
}

/// Pixels a metre the view is drawn at in a box `width` x `height` px.
pub fn map_scale(width: f64, height: f64, view: &MapView) -> f64 {
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // a NaN size counts as empty, as in the TS
    if !(view.w > 0.0) || !(view.d > 0.0) {
        return 1.0;
    }
    let (a, b) = (width / view.w, height / view.d);
    // Math.min gives NaN where Rust's min skips it.
    let s = if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    };
    if s > 0.0 { s } else { 1.0 }
}

/// Where the view is drawn in a box `width` x `height` px: its scale and its top left corner in the box (px).
fn fit(width: f64, height: f64, view: &MapView) -> (f64, f64, f64) {
    let s = map_scale(width, height, view);
    (s, (width - view.w * s) / 2.0, (height - view.d * s) / 2.0)
}

/// The point of the ground (m) at a point on screen (px): its top the view's north edge.
pub fn screen_to_map(client_x: f64, client_y: f64, bx: &Box, view: &MapView) -> [f64; 2] {
    let (s, left, top) = fit(bx.width, bx.height, view);
    [
        view.x + (client_x - bx.left - left) / s,
        view.z + view.d - (client_y - bx.top - top) / s,
    ]
}

/// The point on screen (px) of a point of the ground (m): `screen_to_map` the other way.
pub fn map_to_screen(x: f64, z: f64, bx: &Box, view: &MapView) -> [f64; 2] {
    let (s, left, top) = fit(bx.width, bx.height, view);
    [
        bx.left + left + (x - view.x) * s,
        bx.top + top + (view.z + view.d - z) * s,
    ]
}

/// A name on the map: wanted centred on its point (m), `size` px high (and a smaller line under it,
/// `sub`: a lot's "2 here"). The more important first (`rank`, the lower first); a winner (`wins`, the
/// lower first: the household's own lot) is shown wherever it lands.
#[derive(Clone, Debug, PartialEq)]
pub struct MapLabel<K> {
    pub key: K,
    pub x: f64,
    pub z: f64,
    pub text: String,
    pub size: f64,
    /// Room for a second, smaller line under it (px high), shown or not.
    pub sub: Option<f64>,
    pub rank: f64,
    pub wins: Option<f64>,
}

/// Where a name goes, in the SVG's coordinates (m: x, and y as `map_y` has it): its baseline's middle, and its second line's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedLabel {
    pub x: f64,
    pub y: f64,
    pub sub_y: f64,
}

/// A name's width on screen (px), from its length (the map's labels are Inter, semibold or bolder), its halo in it.
/// (`text.length` in JavaScript counts UTF-16 units.)
pub fn label_width(text: &str, size: f64) -> f64 {
    size * 0.56 * text.encode_utf16().count() as f64 + 4.0
}

/// The names on the map laid out as the town view's tags are (`game/tagLayout.ts`): each takes the
/// free spot nearest its point inside the map's box, clear of `blocks` (px in the box: the zoom
/// buttons) and of the names placed before it; one with no room near its point isn't drawn (its lot
/// is still there to click; zoomed in, it has room). Names whose point is out of view aren't drawn;
/// one whose point is by the edge is drawn in from it.
/// Laid out in the box's pixels (`width` x `height`, the map drawn in it as `map_scale` says), so the
/// names stay apart at any zoom.
///
/// The JS `Map` is a `Vec` in insertion order (a repeated key keeps its first place, the last value).
pub fn layout_labels<K: Clone + PartialEq>(
    labels: &[MapLabel<K>],
    width: f64,
    height: f64,
    view: &MapView,
    blocks: &[TagBox],
) -> Vec<(K, PlacedLabel)> {
    let bx = Box {
        left: 0.0,
        top: 0.0,
        width,
        height,
    };
    let (s, left, top) = fit(width, height, view);
    let mut spots: Vec<TagSpot> = Vec::new();
    let mut of: Vec<&MapLabel<K>> = Vec::new();
    for label in labels {
        let [px, py] = map_to_screen(label.x, label.z, &bx, view);
        if px < 0.0 || px > width || py < 0.0 || py > height {
            continue;
        }
        // The box: the name's line (and the second's), centred on the point; its anchor is its foot.
        let sub = label.sub.unwrap_or(0.0);
        let h = label.size * 1.25
            + if sub != 0.0 && !sub.is_nan() {
                sub * 1.25
            } else {
                0.0
            };
        let w = label_width(&label.text, label.size);
        // A place by the edge wants its name in from the edge as far as it needs, not moved there (which would count
        // against how far a name may move, and hide it).
        let sx = (width - w / 2.0).min((w / 2.0).max(px));
        let sy = height.min(h.max(py + h / 2.0));
        spots.push(TagSpot {
            sx,
            sy,
            w,
            h,
            rank: label.rank,
            capped: false,
            wins: label.wins,
            held: false,
            x: 0.0,
            y: 0.0,
            crowded: false,
        });
        of.push(label);
    }
    layout_tags(
        &mut spots,
        &TagBox {
            l: 0.0,
            t: 0.0,
            r: width,
            b: height,
        },
        blocks,
    );
    let mut out: Vec<(K, PlacedLabel)> = Vec::new();
    for (t, label) in spots.iter().zip(of) {
        if t.crowded {
            continue;
        }
        let size = label.size;
        let sub = label.sub.unwrap_or(0.0);
        let box_top = t.y - t.h;
        // (Inter's ascent is about 0.97 of its size: the baseline sits that far below the line's top.)
        let baseline = box_top + size * 0.97;
        let sub_baseline = box_top + size * 1.25 + sub * 0.97;
        let north = map_y(view.z + view.d);
        let placed = PlacedLabel {
            x: view.x + (t.x - left) / s,
            y: north + (baseline - top) / s,
            sub_y: north + (sub_baseline - top) / s,
        };
        match out.iter_mut().find(|(k, _)| *k == label.key) {
            Some(e) => e.1 = placed,
            None => out.push((label.key.clone(), placed)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, x: f64, d: i32) {
        assert!((a - x).abs() < 0.5 * 10f64.powi(-d), "{a} vs {x}");
    }

    fn get<'a>(v: &'a [(String, PlacedLabel)], k: &str) -> Option<&'a PlacedLabel> {
        v.iter().find(|(key, _)| key == k).map(|(_, p)| p)
    }

    mod town_map_view {
        use super::*;

        const VIEW: MapView = MapView {
            x: -6.0,
            z: -6.0,
            w: 412.0,
            d: 212.0,
        };

        fn bx(left: f64, top: f64, width: f64, height: f64) -> Box {
            Box {
                left,
                top,
                width,
                height,
            }
        }

        #[test]
        fn a_box_the_maps_shape() {
            let b = bx(100.0, 50.0, 824.0, 424.0);
            assert_eq!(map_scale(b.width, b.height, &VIEW), 2.0);
            assert_eq!(screen_to_map(100.0, 50.0, &b, &VIEW), [-6.0, 206.0]);
            assert_eq!(screen_to_map(924.0, 474.0, &b, &VIEW), [406.0, -6.0]);
            assert_eq!(screen_to_map(512.0, 262.0, &b, &VIEW), [200.0, 100.0]);
        }

        #[test]
        fn a_box_taller_than_the_map() {
            let b = bx(0.0, 0.0, 824.0, 700.0);
            assert_eq!(map_scale(b.width, b.height, &VIEW), 2.0);
            assert_eq!(screen_to_map(0.0, 138.0, &b, &VIEW), [-6.0, 206.0]);
            assert_eq!(screen_to_map(412.0, 350.0, &b, &VIEW), [200.0, 100.0]);
            assert_eq!(screen_to_map(824.0, 562.0, &b, &VIEW), [406.0, -6.0]);
        }

        #[test]
        fn a_box_wider_than_the_map() {
            let b = bx(0.0, 0.0, 1200.0, 424.0);
            assert_eq!(map_scale(b.width, b.height, &VIEW), 2.0);
            let band = (1200.0 - 824.0) / 2.0;
            assert_eq!(screen_to_map(band, 0.0, &b, &VIEW), [-6.0, 206.0]);
            assert_eq!(screen_to_map(600.0, 212.0, &b, &VIEW), [200.0, 100.0]);
        }

        #[test]
        fn north_up_east_to_the_right() {
            let b = bx(0.0, 0.0, 824.0, 424.0);
            let y_north = map_to_screen(200.0, 150.0, &b, &VIEW)[1];
            let y_south = map_to_screen(200.0, 50.0, &b, &VIEW)[1];
            let x_west = map_to_screen(50.0, 100.0, &b, &VIEW)[0];
            let x_east = map_to_screen(150.0, 100.0, &b, &VIEW)[0];
            assert!(y_north < y_south);
            assert!(x_west < x_east);
        }

        #[test]
        fn picking() {
            assert_eq!(GROUND, "scale(1 -1)");
            assert_eq!(UPRIGHT, "scale(1 -1)");
            let nums: Vec<f64> = view_box(&VIEW)
                .split(' ')
                .map(|n| n.parse().unwrap())
                .collect();
            assert_eq!(nums, vec![-6.0, -206.0, 412.0, 212.0]);
            let (vx, vy, vw, vd) = (nums[0], nums[1], nums[2], nums[3]);
            let boxes = [
                bx(100.0, 50.0, 824.0, 424.0),
                bx(0.0, 0.0, 824.0, 700.0),
                bx(30.0, 10.0, 1200.0, 424.0),
            ];
            for b in &boxes {
                let s = (b.width / vw).min(b.height / vd);
                let drawn = |x: f64, z: f64| {
                    [
                        b.left + (b.width - vw * s) / 2.0 + (x - vx) * s,
                        b.top + (b.height - vd * s) / 2.0 + (-z - vy) * s,
                    ]
                };
                for (x, z) in [(0.0, 0.0), (400.0, 200.0), (123.5, 17.25), (-6.0, 206.0)] {
                    let [sx, sy] = drawn(x, z);
                    let [mx, my] = map_to_screen(x, z, b, &VIEW);
                    close(mx, sx, 9);
                    close(my, sy, 9);
                    let [px, pz] = screen_to_map(sx, sy, b, &VIEW);
                    close(px, x, 9);
                    close(pz, z, 9);
                }
            }
        }

        #[test]
        fn an_empty_box_or_view_doesnt_divide_by_zero() {
            assert_eq!(map_scale(0.0, 0.0, &VIEW), 1.0);
            assert_eq!(
                map_scale(
                    100.0,
                    100.0,
                    &MapView {
                        x: 0.0,
                        z: 0.0,
                        w: 0.0,
                        d: 0.0
                    }
                ),
                1.0
            );
        }
    }

    mod town_map_names {
        use super::*;

        const VIEW: MapView = MapView {
            x: 0.0,
            z: 0.0,
            w: 400.0,
            d: 400.0,
        };

        fn label(key: &str, x: f64, z: f64, text: &str, rank: f64) -> MapLabel<String> {
            MapLabel {
                key: key.into(),
                x,
                z,
                text: text.into(),
                size: 11.0,
                sub: None,
                rank,
                wins: None,
            }
        }
        fn sized(mut l: MapLabel<String>, size: f64) -> MapLabel<String> {
            l.size = size;
            l
        }
        fn bbox(l: &MapLabel<String>, at: &PlacedLabel) -> TagBox {
            let w = label_width(&l.text, l.size);
            TagBox {
                l: at.x - w / 2.0,
                r: at.x + w / 2.0,
                t: at.y - l.size,
                b: at.y,
            }
        }
        fn apart(a: &TagBox, b: &TagBox) -> bool {
            a.r <= b.l || b.r <= a.l || a.b <= b.t || b.b <= a.t
        }
        fn lay(
            labels: &[MapLabel<String>],
            view: &MapView,
            blocks: &[TagBox],
        ) -> Vec<(String, PlacedLabel)> {
            layout_labels(labels, 400.0, 400.0, view, blocks)
        }

        #[test]
        fn a_hamlet_and_its_orchard() {
            let hamlet = sized(label("hamlet", 200.0, 200.0, "Maple Heights", 0.0), 14.0);
            let orchard = label("orchard", 230.0, 202.0, "Maple Heights Orchard", 1.0);
            let placed = lay(&[orchard.clone(), hamlet.clone()], &VIEW, &[]);
            let h = get(&placed, "hamlet").unwrap();
            close(h.x, 200.0, 2);
            if let Some(o) = get(&placed, "orchard") {
                assert!(apart(&bbox(&hamlet, h), &bbox(&orchard, o)));
            }
        }

        #[test]
        fn names_with_room_each_stay_over_their_point() {
            let a = sized(label("a", 100.0, 100.0, "Oakton", 0.0), 14.0);
            let b = label("b", 300.0, 300.0, "Picnic Meadow", 1.0);
            let placed = lay(&[a, b], &VIEW, &[]);
            close(get(&placed, "a").unwrap().x, 100.0, 2);
            close(get(&placed, "b").unwrap().x, 300.0, 2);
            close(
                get(&placed, "b").unwrap().y,
                map_y(300.0) - 11.0 * 0.625 + 11.0 * 0.97,
                2,
            );
        }

        #[test]
        fn a_northern_name_above_a_southern_one() {
            let placed = lay(
                &[
                    label("north", 100.0, 350.0, "Northby", 0.0),
                    label("south", 300.0, 50.0, "Southby", 0.0),
                ],
                &VIEW,
                &[],
            );
            assert!(get(&placed, "north").unwrap().y < get(&placed, "south").unwrap().y);
            close(
                get(&placed, "north").unwrap().y,
                map_y(350.0) - 11.0 * 0.625 + 11.0 * 0.97,
                2,
            );
        }

        #[test]
        fn a_pile_of_names() {
            let pile: Vec<MapLabel<String>> = (0..12)
                .map(|i| {
                    label(
                        &format!("p{i}"),
                        200.0 + (i % 3) as f64 * 4.0,
                        200.0 + i as f64 * 2.0,
                        &format!("Place number {i}"),
                        2.0,
                    )
                })
                .collect();
            let mut home = label("home", 202.0, 205.0, "The Smiths", 2.0);
            home.wins = Some(0.0);
            let mut all = pile.clone();
            all.push(home);
            let placed = lay(&all, &VIEW, &[]);
            assert!(get(&placed, "home").is_some());
            let shown: Vec<TagBox> = all
                .iter()
                .filter_map(|l| get(&placed, &l.key).map(|p| bbox(l, p)))
                .collect();
            assert!(shown.len() < 13);
            for i in 0..shown.len() {
                for j in i + 1..shown.len() {
                    assert!(apart(&shown[i], &shown[j]));
                }
            }
        }

        #[test]
        fn a_name_out_of_view_isnt_drawn() {
            let zoomed = MapView {
                x: 100.0,
                z: 100.0,
                w: 200.0,
                d: 200.0,
            };
            let placed = lay(
                &[
                    label("out", 50.0, 150.0, "Far away", 0.0),
                    label("edge", 102.0, 150.0, "Cedarbury Lookout", 1.0),
                ],
                &zoomed,
                &[],
            );
            assert!(get(&placed, "out").is_none());
            close(
                get(&placed, "edge").unwrap().x,
                100.0 + label_width("Cedarbury Lookout", 11.0) / 4.0,
                2,
            );
        }

        #[test]
        fn clear_of_the_zoom_buttons() {
            let buttons = TagBox {
                l: 326.0,
                t: 360.0,
                r: 400.0,
                b: 400.0,
            };
            let placed = lay(
                &[label("lookout", 360.0, 15.0, "Lookout", 1.0)],
                &VIEW,
                &[buttons],
            );
            if let Some(at) = get(&placed, "lookout") {
                let l = label("lookout", 0.0, 0.0, "Lookout", 1.0);
                let at = PlacedLabel {
                    x: at.x,
                    y: at.y - map_y(400.0),
                    sub_y: 0.0,
                };
                assert!(apart(&bbox(&l, &at), &buttons));
            }
        }
    }

    // not ported: townMap.test.ts "place names" cases need ui/place (not this unit)
}
