//! A mountain's ghost while a peak or a range is dragged out (`TownStage`'s and `LandTools`' `svg.ghost path`): the
//! path (SVG data, canvas CSS pixels) drawn by the interface over the render scale and the post chain, at the device's
//! pixels, so its lines are as crisp as the TS's SVG: each segment a quad round it whose pixels take their distance to
//! it (`ui.wgsl` kind 8): a line 1.4 px wide in white at 0.85 over its drop shadow (`drop-shadow(0 0 1.5px rgba(40,
//! 46, 90, 0.7))`, the line blurred across it).

use crate::a11y::Kind;
use crate::kit::{Build, El};
use crate::layout::{Look, Paint};
use crate::paint::Color;

/// The line's width and colour, its shadow's blur (CSS px: a filter's blur radius is its Gaussian's standard
/// deviation) and colour.
pub const WIDTH: f32 = 1.4;
pub const LINE: Color = [1.0, 1.0, 1.0, 0.85];
pub const BLUR: f32 = 1.5;
pub const SHADOW: Color = [40.0 / 255.0, 46.0 / 255.0, 90.0 / 255.0, 0.7];

/// The ghost's lines as the interface draws them (`Paint::Ghost`): each a run of points in interface pixels, and
/// interface pixels a CSS pixel.
#[derive(Default)]
pub struct Lines {
    pub lines: Vec<Vec<[f32; 2]>>,
    pub css: f32,
}

/// The path's lines (`M` starts one, `L` goes on: `ghost_path` writes nothing else), in its own units.
pub fn lines_of(d: &str) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut rest = d;
    while let Some(c) = rest.chars().next() {
        let end = rest[1..].find(['M', 'L']).map_or(rest.len(), |i| i + 1);
        let mut n = rest[1..end]
            .split([' ', ','])
            .filter_map(|s| s.parse::<f32>().ok());
        if let (Some(x), Some(y)) = (n.next(), n.next()) {
            match (c, out.last_mut()) {
                ('L', Some(line)) => line.push([x, y]),
                _ => out.push(vec![[x, y]]),
            }
        }
        rest = &rest[end..];
    }
    out.retain(|l| l.len() > 1);
    out
}

/// The ghost over the canvas (`d`: its path, '' none): a node over the window, its name the path (`Kind::Path`, the
/// page's `svg.ghost path`), drawing its lines (`Paint::Ghost`). Added where `cover` is the canvas.
pub fn ghost(b: &mut Build, d: &str) {
    if d.is_empty() {
        return;
    }
    let to_ui = 1.0 / b.ui.scale();
    b.ui.drawings.ghost = Lines {
        lines: lines_of(d)
            .into_iter()
            .map(|l| l.into_iter().map(|p| p.map(|v| v * to_ui)).collect())
            .collect(),
        css: to_ui,
    };
    let mut el = El::new()
        .key("ghost")
        .cover()
        .through()
        .access(Kind::Path, d)
        .attr("aria-hidden", "true");
    el.look = Look {
        paint: Paint::Ghost,
        color: LINE,
        ..Look::NONE
    };
    b.add(el);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ghosts_path_is_its_lines() {
        assert_eq!(
            lines_of("M10.0 20.0L50.5 20.0L60.0 -3.5M1.0 2.0L3.0 4.0M7.0 7.0"),
            vec![
                vec![[10.0, 20.0], [50.5, 20.0], [60.0, -3.5]],
                vec![[1.0, 2.0], [3.0, 4.0]],
            ]
        );
        assert!(lines_of("").is_empty());
    }
}
