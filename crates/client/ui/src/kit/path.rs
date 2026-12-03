//! Paths (RUST-PLAN.md 4.2 "Drawing"): 2D drawings made of SVG path data, filled (non-zero or even-odd) or stroked
//! (round or butt ends, dashes), rasterised with full antialiasing by zeno (the glyphs' rasteriser, linked
//! already). Two ways onto the screen:
//!
//! - one colour: `Drawing::mask`, kept in the glyph atlas by size and tinted by the element (`Paint::Mask`): the
//!   134 icons (`Drawing::svg` reads their files), the look picker's drawings, a ghost's outline;
//! - many colours: `Drawing::pixels`, an image for the painter (`Painter::set_pixels`, `Paint::Image`): the town
//!   map.
//!
//! Not tessellated: a drawing is rasterised again when its size changes (an icon once a size; a map when its view
//! settles). Each shape is rasterised in its own bounds, so the cost follows what is drawn, not the picture's size.

use crate::paint::Color;
use std::collections::HashMap;
use zeno::{Cap, Fill, Join, Mask, Origin, Stroke, Transform};

/// How a shape is inked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Fill {
        even_odd: bool,
    },
    /// `dash`: on and off lengths (0: a solid line). `round`: round ends and corners (else butt and mitre).
    Stroke {
        width: f32,
        dash: [f32; 2],
        round: bool,
    },
}

/// One path of a drawing: SVG path data in the drawing's units.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub d: String,
    pub ink: Ink,
    /// Its colour in `pixels` (a mask has the element's).
    pub color: Color,
}

/// A drawing: shapes in paint order inside the box `view` (left, top, width, height in its own units).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub view: [f32; 4],
    pub shapes: Vec<Shape>,
    /// Drawn turned about its upright middle (CSS's `scaleX(-1)`: Redo's icon is Undo's).
    pub mirrored: bool,
}

/// A circle as path data.
pub fn circle(cx: f32, cy: f32, r: f32) -> String {
    format!(
        "M{} {cy}a{r} {r} 0 1 0 {} 0a{r} {r} 0 1 0 {} 0Z",
        cx - r,
        2.0 * r,
        -2.0 * r
    )
}

/// A rectangle with corners of radius `r` as path data.
pub fn rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> String {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r == 0.0 {
        return format!("M{x} {y}h{w}v{h}h{}Z", -w);
    }
    let (iw, ih) = (w - 2.0 * r, h - 2.0 * r);
    format!(
        "M{} {y}h{iw}a{r} {r} 0 0 1 {r} {r}v{ih}a{r} {r} 0 0 1 {} {r}h{}a{r} {r} 0 0 1 {} {}v{}a{r} {r} 0 0 1 {r} {}Z",
        x + r,
        -r,
        -iw,
        -r,
        -r,
        -ih,
        -r
    )
}

/// The value of attribute `name` in a tag's text.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let (before, after) = rest.split_at(at);
        let after = &after[name.len()..];
        if before.ends_with(char::is_whitespace)
            && let Some(value) = after.strip_prefix("=\"")
        {
            return value.split('"').next();
        }
        rest = after;
    }
    None
}

impl Drawing {
    pub fn new(view: [f32; 4]) -> Drawing {
        Drawing {
            view,
            shapes: Vec::new(),
            mirrored: false,
        }
    }

    pub fn fill(&mut self, d: impl Into<String>, color: Color, even_odd: bool) -> &mut Drawing {
        self.shapes.push(Shape {
            d: d.into(),
            ink: Ink::Fill { even_odd },
            color,
        });
        self
    }

    /// A round-ended solid line.
    pub fn stroke(&mut self, d: impl Into<String>, color: Color, width: f32) -> &mut Drawing {
        self.shapes.push(Shape {
            d: d.into(),
            ink: Ink::Stroke {
                width,
                dash: [0.0; 2],
                round: true,
            },
            color,
        });
        self
    }

    /// `d` with each arc of a run that repeats `a`/`A` without its letter given its own letter: the rasteriser stops
    /// at an arc that follows another without one (the settings icon's gear lost all but its first teeth).
    fn arcs_apart(d: &str) -> String {
        let bytes = d.as_bytes();
        let mut out = String::with_capacity(d.len() + 16);
        let mut i = 0;
        // One number at `i` (an arc's flag is a single digit), after spaces and commas: its text, and where it ends.
        let number = |mut i: usize, flag: bool| -> Option<(usize, usize)> {
            while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
                i += 1;
            }
            let start = i;
            if flag {
                return matches!(bytes.get(i), Some(b'0' | b'1')).then_some((start, i + 1));
            }
            if matches!(bytes.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            let (mut digits, mut dot) = (false, false);
            while let Some(&c) = bytes.get(i) {
                match c {
                    b'0'..=b'9' => digits = true,
                    b'.' if !dot => dot = true,
                    b'e' | b'E' if digits => {
                        i += 1;
                        if matches!(bytes.get(i), Some(b'+' | b'-')) {
                            i += 1;
                        }
                        continue;
                    }
                    _ => break,
                }
                i += 1;
            }
            digits.then_some((start, i))
        };
        while i < bytes.len() {
            let c = bytes[i];
            if c != b'a' && c != b'A' {
                out.push(c as char);
                i += 1;
                continue;
            }
            i += 1;
            // Arcs of seven numbers each, as long as they come.
            loop {
                let mut at = i;
                let mut parts = Vec::with_capacity(7);
                for k in 0..7 {
                    match number(at, k == 3 || k == 4) {
                        Some((from, to)) => {
                            parts.push(&d[from..to]);
                            at = to;
                        }
                        None => break,
                    }
                }
                if parts.len() < 7 {
                    break;
                }
                out.push(c as char);
                out.push_str(&parts.join(" "));
                i = at;
            }
        }
        out
    }

    /// An SVG file of the icons' kind: `<path d>`, `<circle cx cy r>` and `<rect x y width height rx>` elements,
    /// each filled or stroked as its own or the root's `fill`, `stroke` and `stroke-width` say (round ends as the
    /// root says). None when there is no `viewBox`.
    pub fn svg(source: &str) -> Option<Drawing> {
        let mut tags = source
            .split('<')
            .filter_map(|t| t.split('>').next())
            .filter(|t| !t.starts_with('/') && !t.is_empty());
        let root = tags.find(|t| t.starts_with("svg"))?;
        let mut view = attr(root, "viewBox")?
            .split([' ', ','])
            .filter_map(|v| v.parse::<f32>().ok());
        let view = [view.next()?, view.next()?, view.next()?, view.next()?];
        let round = attr(root, "stroke-linecap") == Some("round");
        let number = |tag: &str, name: &str| attr(tag, name).and_then(|v| v.parse::<f32>().ok());
        let mut drawing = Drawing::new(view);
        for tag in tags {
            let name = tag.split(char::is_whitespace).next().unwrap_or("");
            let n = |name: &str| number(tag, name).unwrap_or(0.0);
            let d = match name.trim_end_matches('/') {
                "path" => Self::arcs_apart(attr(tag, "d").unwrap_or("")),
                "circle" => circle(n("cx"), n("cy"), n("r")),
                "rect" => rect(n("x"), n("y"), n("width"), n("height"), n("rx")),
                _ => continue,
            };
            let own = |name: &str| attr(tag, name).or_else(|| attr(root, name));
            const INK: Color = [0.0, 0.0, 0.0, 1.0];
            // (SVG's own defaults: filled black, not stroked.)
            if own("fill").unwrap_or("#000") != "none" {
                drawing.fill(d.clone(), INK, attr(tag, "fill-rule") == Some("evenodd"));
            }
            if own("stroke").unwrap_or("none") != "none" {
                let width = number(tag, "stroke-width")
                    .or_else(|| number(root, "stroke-width"))
                    .unwrap_or(1.0);
                drawing.shapes.push(Shape {
                    d,
                    ink: Ink::Stroke {
                        width,
                        dash: [0.0; 2],
                        round,
                    },
                    color: INK,
                });
            }
        }
        Some(drawing)
    }

    /// Each shape's coverage in a picture of `width` × `height` pixels the view is fitted into (whole, in the
    /// middle): `put(shape, left, top, mask width, mask)` for the part of each mask that may lie outside too.
    fn raster(&self, width: u32, height: u32, mut put: impl FnMut(&Shape, i32, i32, u32, &[u8])) {
        let [vx, vy, vw, vh] = self.view;
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        let scale = (width as f32 / vw).min(height as f32 / vh);
        let x = (width as f32 - vw * scale) / 2.0 - vx * scale;
        let transform = if self.mirrored {
            Transform::scale(-scale, scale).then_translate(
                width as f32 - x,
                (height as f32 - vh * scale) / 2.0 - vy * scale,
            )
        } else {
            Transform::scale(scale, scale)
                .then_translate(x, (height as f32 - vh * scale) / 2.0 - vy * scale)
        };
        for shape in &self.shapes {
            let mut mask = Mask::new(shape.d.as_str());
            mask.transform(Some(transform)).origin(Origin::TopLeft);
            let dashes;
            match shape.ink {
                Ink::Fill { even_odd } => {
                    mask.style(if even_odd {
                        Fill::EvenOdd
                    } else {
                        Fill::NonZero
                    });
                }
                Ink::Stroke { width, dash, round } => {
                    let mut stroke = Stroke::new(width);
                    if round {
                        stroke.cap(Cap::Round).join(Join::Round);
                    }
                    if dash[0] > 0.0 {
                        dashes = dash;
                        stroke.dash(&dashes, 0.0);
                    }
                    mask.style(stroke);
                }
            }
            let (data, placed) = mask.render();
            if placed.width > 0 {
                put(shape, placed.left, placed.top, placed.width, &data);
            }
        }
    }

    /// Where a mask of `mask_width` at (`left`, `top`) lies in a picture of `width` × `height`: for each of its
    /// pixels inside, `at(index in the picture, coverage)`.
    fn each(
        (width, height): (u32, u32),
        (left, top, mask_width): (i32, i32, u32),
        data: &[u8],
        mut at: impl FnMut(usize, u8),
    ) {
        for (row, line) in data.chunks_exact(mask_width as usize).enumerate() {
            let y = top + row as i32;
            if y < 0 || y >= height as i32 {
                continue;
            }
            for (column, cover) in line.iter().enumerate() {
                let x = left + column as i32;
                if *cover > 0 && x >= 0 && x < width as i32 {
                    at((y as u32 * width + x as u32) as usize, *cover);
                }
            }
        }
    }

    /// The drawing's coverage a pixel, a row after another: every shape, whatever its colour.
    pub fn mask(&self, width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![0u8; (width * height) as usize];
        self.raster(width, height, |_, left, top, mask_width, data| {
            Drawing::each(
                (width, height),
                (left, top, mask_width),
                data,
                |i, cover| {
                    // (Shapes unite: a over b.)
                    let (a, b) = (u32::from(cover), u32::from(out[i]));
                    out[i] = (a + b - a * b / 255) as u8;
                },
            );
        });
        out
    }

    /// The drawing as RGBA pixels (colour times alpha, as the painter's images are), a shape over another.
    pub fn pixels(&self, width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![0u8; (width * height * 4) as usize];
        self.raster(width, height, |shape, left, top, mask_width, data| {
            let [r, g, b, a] = shape.color;
            Drawing::each(
                (width, height),
                (left, top, mask_width),
                data,
                |i, cover| {
                    let alpha = a * f32::from(cover) / 255.0;
                    let px = &mut out[i * 4..i * 4 + 4];
                    for (channel, value) in px.iter_mut().zip([r, g, b, 1.0]) {
                        let under = f32::from(*channel) * (1.0 - alpha);
                        *channel = (value * alpha * 255.0 + under).round() as u8;
                    }
                },
            );
        });
        out
    }
}

/// The drawings that are shown as masks, by number (`Paint::Mask`) and by name (the icons' asset keys).
#[derive(Default)]
pub struct Drawings {
    list: Vec<Drawing>,
    names: HashMap<String, u32>,
    /// A mountain's ghost's lines while one is shown (`kit::ghost`, `Paint::Ghost`).
    pub ghost: crate::kit::ghost::Lines,
}

impl Drawings {
    /// The drawing kept; its number.
    pub fn add(&mut self, drawing: Drawing) -> u32 {
        self.list.push(drawing);
        self.list.len() as u32 - 1
    }

    /// The drawing kept under `name` (an icon's key, as `icon.ui.close`): the same name again replaces it.
    pub fn name(&mut self, name: &str, drawing: Drawing) -> u32 {
        if let Some(&id) = self.names.get(name) {
            self.list[id as usize] = drawing;
            return id;
        }
        let id = self.add(drawing);
        self.names.insert(name.to_string(), id);
        id
    }

    pub fn named(&self, name: &str) -> Option<u32> {
        self.names.get(name).copied()
    }

    pub fn get(&self, id: u32) -> Option<&Drawing> {
        self.list.get(id as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirrored_drawing_is_the_drawing_turned_about_its_middle() {
        let mut d = Drawing::new([0.0, 0.0, 24.0, 24.0]);
        d.stroke("M4 6l12 6-6 8", [0.0, 0.0, 0.0, 1.0], 2.0);
        let (w, h) = (20, 16);
        let plain = d.mask(w, h);
        let turned = Drawing {
            mirrored: true,
            ..d
        }
        .mask(w, h);
        for y in 0..h as usize {
            let row = |m: &[u8]| m[y * w as usize..(y + 1) * w as usize].to_vec();
            let mut back = row(&turned);
            back.reverse();
            // (The rasteriser's coverage may round a step apart.)
            let near = row(&plain)
                .iter()
                .zip(&back)
                .all(|(a, b)| a.abs_diff(*b) <= 2);
            assert!(near, "row {y}: {:?} {back:?}", row(&plain));
        }
        assert!(plain.iter().any(|&c| c > 0));
    }

    const ICONS: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/assets/icons"
    );

    fn ink(mask: &[u8]) -> u32 {
        mask.iter().map(|&v| u32::from(v)).sum()
    }

    #[test]
    fn every_icon_file_is_read_and_has_ink() {
        let mut count = 0;
        for entry in std::fs::read_dir(ICONS).expect("the icons") {
            let path = entry.expect("an entry").path();
            if path.extension().is_none_or(|e| e != "svg") {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("an icon");
            let drawing = Drawing::svg(&source).unwrap_or_else(|| panic!("{path:?}"));
            assert_eq!(drawing.view, [0.0, 0.0, 24.0, 24.0], "{path:?}");
            // Every element of the file became a shape or two (filled and stroked).
            let elements = source.matches("<path").count()
                + source.matches("<circle").count()
                + source.matches("<rect").count();
            assert!(drawing.shapes.len() >= elements, "{path:?}");
            let mask = drawing.mask(36, 36);
            assert!(ink(&mask) > 255 * 10, "{path:?} has no ink");
            count += 1;
        }
        assert_eq!(count, 134);
    }

    #[test]
    fn a_stroked_icon_is_its_lines_and_a_circle_is_round() {
        // calendar.svg: a stroked rounded box, lines and dots, nothing filled.
        let source = std::fs::read_to_string(format!("{ICONS}/calendar.svg")).expect("the icon");
        let drawing = Drawing::svg(&source).expect("a drawing");
        assert!(
            drawing
                .shapes
                .iter()
                .all(|s| matches!(s.ink, Ink::Stroke { width, round: true, .. } if width == 1.8))
        );
        let mask = drawing.mask(24, 24);
        // The box's top edge runs through (12, 5); its inside at (12, 12.5) is empty; outside the box nothing.
        assert!(mask[5 * 24 + 12] > 200, "{}", mask[5 * 24 + 12]);
        assert_eq!(mask[12 * 24 + 6], 0);
        assert_eq!(mask[24 + 1], 0);

        // A filled circle of radius 8 in a 20 box at 2 pixels a unit: about pi * 16^2 pixels of ink.
        let mut dot = Drawing::new([0.0, 0.0, 20.0, 20.0]);
        dot.fill(circle(10.0, 10.0, 8.0), [1.0; 4], false);
        let area = ink(&dot.mask(40, 40)) as f32 / 255.0;
        assert!((area - std::f32::consts::PI * 256.0).abs() < 8.0, "{area}");
        // Fitted whole into a wider picture, in the middle.
        let wide = dot.mask(80, 40);
        assert!(wide[20 * 80 + 40] == 255 && wide[20 * 80 + 5] == 0);
    }

    #[test]
    fn even_odd_leaves_the_hole_dashes_leave_gaps_and_colours_lie_over_each_other() {
        // Two squares, one inside the other: even-odd leaves the inner one empty, non-zero fills it.
        let d = format!(
            "{}{}",
            rect(0.0, 0.0, 10.0, 10.0, 0.0),
            rect(3.0, 3.0, 4.0, 4.0, 0.0)
        );
        let mut ring = Drawing::new([0.0, 0.0, 10.0, 10.0]);
        ring.fill(d.clone(), [1.0; 4], true);
        let mut full = Drawing::new([0.0, 0.0, 10.0, 10.0]);
        full.fill(d, [1.0; 4], false);
        assert_eq!(ink(&ring.mask(10, 10)), 255 * (100 - 16));
        assert_eq!(ink(&full.mask(10, 10)), 255 * 100);

        // A dashed line 20 long, 5 on and 5 off: half of it is inked.
        let mut dashed = Drawing::new([0.0, 0.0, 20.0, 4.0]);
        dashed.shapes.push(Shape {
            d: "M0 2H20".into(),
            ink: Ink::Stroke {
                width: 2.0,
                dash: [5.0, 5.0],
                round: false,
            },
            color: [1.0; 4],
        });
        assert_eq!(ink(&dashed.mask(20, 4)), 255 * 20);

        // Red, then half-clear blue over its right half.
        let mut map = Drawing::new([0.0, 0.0, 4.0, 2.0]);
        map.fill(rect(0.0, 0.0, 4.0, 2.0, 0.0), [1.0, 0.0, 0.0, 1.0], false);
        map.fill(rect(2.0, 0.0, 2.0, 2.0, 0.0), [0.0, 0.0, 1.0, 0.5], false);
        let px = map.pixels(4, 2);
        assert_eq!(px[0..4], [255, 0, 0, 255]);
        assert_eq!(px[12..16], [128, 0, 128, 255]);
    }

    #[test]
    fn a_rounded_rectangle_and_a_named_drawing() {
        let mut card = Drawing::new([0.0, 0.0, 20.0, 10.0]);
        card.fill(rect(0.0, 0.0, 20.0, 10.0, 5.0), [1.0; 4], false);
        let mask = card.mask(20, 10);
        // The corner is cut, the middle is full.
        assert!(mask[0] < 64 && mask[5 * 20 + 10] == 255);
        let mut all = Drawings::default();
        let id = all.name("icon.ui.card", card.clone());
        assert_eq!(all.named("icon.ui.card"), Some(id));
        assert_eq!(all.name("icon.ui.card", Drawing::default()), id);
        assert_eq!(all.get(id), Some(&Drawing::default()));
        assert_eq!(all.named("icon.none"), None);
    }
}
