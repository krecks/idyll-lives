//! The path renderer on this machine's GPU (no TS counterpart: the TS painted with a Canvas2D, which Bun has none
//! of): each canvas call's coverage, rule, clip, composite and paint read back from the map.

use crate::device::{Gpu, Hooks};
use crate::ground::paths::{Canvas, Cap, Composite, Gradient, Painter, Rule, read};

fn gpu() -> Option<Gpu> {
    let hooks = Hooks {
        lost: |why| panic!("{why}"),
        error: |error| panic!("{error}"),
        now: || 0.0,
    };
    pollster::block_on(Gpu::new(None, 1, 1, hooks))
        .map_err(|why| eprintln!("skipped: {why}"))
        .ok()
}

/// `paint` drawn into a `w` × `h` map: its RGBA bytes (mip 0) and its mip count.
fn drawn(w: u32, h: u32, paint: impl FnOnce(&mut Canvas)) -> Option<(Vec<u8>, u32)> {
    let gpu = gpu()?;
    let (painter, fill) = Painter::start(&gpu);
    pollster::block_on(fill);
    let mut c = Canvas::new(w, h);
    paint(&mut c);
    let map = painter.draw(&gpu, &c, "test map").expect("ready");
    Some((read(&gpu, &map), map.mip_level_count()))
}

fn px(map: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [map[i], map[i + 1], map[i + 2], map[i + 3]]
}

#[test]
fn fills_by_their_rule_inside_their_clip_less_what_is_taken_out() {
    let Some((m, levels)) = drawn(64, 48, |g| {
        // A red square with a hole (even-odd), its hole's corner a concave "L" that the non-zero rule fills.
        g.fill_style("#FF0000");
        g.begin_path();
        g.rect(4.0, 4.0, 24.0, 24.0);
        g.rect(10.0, 10.0, 12.0, 12.0);
        g.fill_rule(Rule::EvenOdd);
        g.fill_style("#00FF0080");
        g.begin_path();
        for [x, y] in [
            [34.0, 4.0],
            [60.0, 4.0],
            [60.0, 12.0],
            [42.0, 12.0],
            [42.0, 28.0],
            [34.0, 28.0],
        ] {
            g.line_to(x, y);
        }
        g.close_path();
        g.fill();
        // Blue inside a clip only, then a hole taken out of it.
        g.save();
        g.begin_path();
        g.rect(4.0, 32.0, 10.0, 12.0);
        g.clip();
        g.fill_style("#0000FF");
        g.fill_rect(0.0, 30.0, 30.0, 18.0);
        g.restore();
        g.composite(Composite::Out);
        g.fill_style("#000");
        g.fill_rect(6.0, 36.0, 4.0, 4.0);
    }) else {
        return;
    };
    let at = |x, y| px(&m, 64, x, y);
    assert_eq!(levels, 7);
    assert_eq!(at(6, 6), [255, 0, 0, 255]);
    assert_eq!(at(16, 16), [0, 0, 0, 0], "the hole");
    assert_eq!(at(2, 2), [0, 0, 0, 0]);
    // (Premultiplied: half of green, alpha half.)
    assert_eq!(at(38, 20), [0, 128, 0, 128]);
    assert_eq!(at(50, 8), [0, 128, 0, 128]);
    assert_eq!(at(50, 20), [0, 0, 0, 0], "outside the L");
    assert_eq!(at(12, 34), [0, 0, 255, 255]);
    assert_eq!(at(20, 34), [0, 0, 0, 0], "outside the clip");
    assert_eq!(at(7, 37), [0, 0, 0, 0], "taken out");
    // An edge half covered: a level between (four samples).
    let edge = at(28, 16)[3];
    assert!(
        edge == 0 || edge == 255 || (60..200).contains(&edge),
        "{edge}"
    );
}

#[test]
fn strokes_take_their_width_caps_and_the_transform() {
    let Some((m, _)) = drawn(64, 64, |g| {
        // Scaled 2 × 1: the pen is twice as wide across x as across y.
        g.set_transform(2.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        g.stroke_style("#FFFFFF");
        g.line_width(4.0);
        g.line_cap(Cap::Round);
        g.begin_path();
        g.move_to(8.0, 10.0);
        g.line_to(8.0, 40.0);
        g.stroke();
        g.line_cap(Cap::Butt);
        g.begin_path();
        g.move_to(20.0, 10.0);
        g.line_to(20.0, 40.0);
        g.stroke();
    }) else {
        return;
    };
    let a = |x, y| px(&m, 64, x, y)[3];
    // The round-capped line: 8 px wide (x 12..20), its cap 2 px past its end at y 40.
    assert_eq!(a(16, 25), 255);
    assert_eq!(a(13, 25), 255);
    assert_eq!(a(21, 25), 0);
    assert_eq!(a(16, 41), 255);
    assert_eq!(a(16, 43), 0);
    // The butt line stops at its end.
    assert_eq!(a(40, 39), 255);
    assert_eq!(a(40, 41), 0);
}

#[test]
fn a_radial_gradient_fades_from_its_middle_by_the_global_alpha() {
    let Some((m, _)) = drawn(64, 64, |g| {
        let mut blot = Gradient {
            from: [32.0, 32.0, 0.0],
            to: [32.0, 32.0, 20.0],
            stops: Vec::new(),
        };
        use client_scene::farmland::FieldPainter;
        g.add_color_stop(&mut blot, 0.0, "#FF8000");
        g.add_color_stop(&mut blot, 1.0, "#FF800000");
        g.global_alpha(0.5);
        g.fill_gradient(&blot);
        g.fill_rect(12.0, 12.0, 40.0, 40.0);
    }) else {
        return;
    };
    // (Pixel (32, 32)'s middle is 0.7 px from the gradient's: 3.5 % of the way out, alpha 0.5 × 0.965.)
    let mid = px(&m, 64, 32, 32);
    assert!((mid[3] as i32 - 123).abs() <= 2, "{mid:?}");
    assert!(
        (mid[0] as i32 - 123).abs() <= 2 && (mid[1] as i32 - 62).abs() <= 2,
        "{mid:?}"
    );
    // (10.5 px out: alpha 0.5 × 0.474.)
    let half = px(&m, 64, 42, 32)[3];
    assert!((half as i32 - 60).abs() <= 3, "{half}");
    assert_eq!(px(&m, 64, 52, 32)[3], 0);
    assert_eq!(px(&m, 64, 5, 5)[3], 0);
}
