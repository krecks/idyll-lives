//! Text (RUST-PLAN.md 4.2, U-01): the one shipped face (`web/public/assets/fonts/Inter.ttf`: Inter Variable, the
//! weight and optical-size axes, cut to today's coverage) shaped and measured by cosmic-text, with no system fonts
//! and no font scanning. Sizes are CSS pixels (half-pixel sizes as they come); the weight is the variable axis
//! (550, 650 and 750 are in use). Shaping is kept by (text, style, width). Glyphs are rasterised one by one for the
//! atlas (`paint::Atlas`) at the device's pixels, at a quarter-pixel place along the line, unhinted as Chrome draws
//! them on a Mac, and a line's baseline is where Chrome puts it there.
//!
//! Not here: the optical-size axis above 14 px (cosmic-text sets the weight axis only; at 14 px and under the
//! face's default is the right cut), an italic cut (italic is the upright face slanted 14°, as Chrome slants a face
//! with none), a monospaced face (`mono` sets the face's glyphs evenly apart in a line as wide as SF Mono's cells).

use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Ellipsize, EllipsizeHeightLimit, Family, FeatureTag,
    FontFeatures, FontSystem, LayoutGlyph, Metrics, Shaping, SwashCache, SwashContent, Weight,
    Wrap, fontdb,
};
use std::collections::HashMap;
use std::rc::Rc;

/// How a run of text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// CSS pixels.
    pub size: f32,
    /// The variable weight (100 to 900).
    pub weight: u16,
    /// Tabular numerals (`font-variant-numeric: tabular-nums`).
    pub tabular: bool,
    /// The line's height as a multiple of the size; 0 is CSS's `normal` (the face's ascent and descent, rounded as
    /// Chrome lays lines out on a Mac), which is what the TS's text has unless a rule says otherwise.
    pub line: f32,
    /// `font-style: italic`.
    pub italic: bool,
    /// `font-family: ui-monospace`: the line as wide as cells `MONO_CELL` of the size wide, its glyphs evenly apart.
    pub mono: bool,
    /// `letter-spacing`, in em (after each glyph).
    pub spacing: f32,
}

/// A monospaced cell's width as a share of the size (SF Mono's advance).
pub const MONO_CELL: f32 = 0.6;

/// How far "≈"'s two tildes stand above and below the one "~", as a share of the size.
const APPROX: f32 = 0.11;

impl Style {
    pub const fn new(size: f32, weight: u16) -> Style {
        Style {
            size,
            weight,
            tabular: false,
            line: 0.0,
            italic: false,
            mono: false,
            spacing: 0.0,
        }
    }

    /// `letter-spacing: <em>em`.
    pub const fn spaced(mut self, em: f32) -> Style {
        self.spacing = em;
        self
    }

    pub const fn italic(mut self) -> Style {
        self.italic = true;
        self
    }

    pub const fn mono(mut self) -> Style {
        self.mono = true;
        self
    }

    pub const fn tabular(mut self) -> Style {
        self.tabular = true;
        self
    }
}

/// How words are set in a width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Flow {
    /// One line, as long as the words.
    #[default]
    Line,
    /// Wrapped at the width.
    Wrap,
    /// One line, cut with an ellipsis at the width.
    Cut,
}

/// A shaped text: its size in CSS pixels and its glyphs, each with its line's baseline.
#[derive(Debug, Default)]
pub struct Shaped {
    pub width: f32,
    pub height: f32,
    pub glyphs: Vec<(LayoutGlyph, f32)>,
}

/// A rasterised glyph: coverage a pixel, a row after another, and where its box sits from the pen (`top` upwards).
pub struct Mask {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

type Key = (
    String,
    u32,
    u16,
    bool,
    u32,
    (bool, bool, u32),
    Option<u32>,
    Flow,
);

/// More kept shapings than this and all are let go (a screen holds a few hundred).
const KEPT: usize = 4096;

/// The face, the shaper and what was shaped.
pub struct Text {
    fonts: FontSystem,
    swash: SwashCache,
    family: String,
    /// The face's ascent and descent, in ems.
    ascent: f32,
    descent: f32,
    shaped: HashMap<Key, Rc<Shaped>>,
    /// Shapings made (not found kept), for the frame's numbers.
    pub shapings: u64,
}

impl Text {
    /// From the font file's bytes; None when they are not a font.
    pub fn new(font: Vec<u8>) -> Option<Text> {
        let mut db = fontdb::Database::new();
        db.load_font_data(font);
        let face = db.faces().next()?;
        let (id, family) = (face.id, face.families.first()?.0.clone());
        db.set_sans_serif_family(family.clone());
        let mut fonts = FontSystem::new_with_locale_and_db("en".into(), db);
        let metrics = *fonts.get_font(id, Weight::NORMAL)?.metrics();
        let em = f32::from(metrics.units_per_em);
        Some(Text {
            fonts,
            swash: SwashCache::new(),
            family,
            ascent: metrics.ascent / em,
            descent: metrics.descent.abs() / em,
            shaped: HashMap::new(),
            shapings: 0,
        })
    }

    /// The face's family name, as the shell's `@font-face` names it.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// The face's ascent and descent at `size` pixels, whole pixels as Chrome lays lines out on a Mac.
    pub fn ascent_descent(&self, size: f32) -> (f32, f32) {
        ((self.ascent * size).round(), (self.descent * size).round())
    }

    /// The height of a line of `style`, in pixels.
    pub fn line_height(&self, style: Style) -> f32 {
        if style.line > 0.0 {
            return style.size * style.line;
        }
        let (ascent, descent) = self.ascent_descent(style.size);
        ascent + descent
    }

    /// `text` shaped in `style`: wrapped or cut at `width` pixels as `flow` says (no width, or `Flow::Line`: one
    /// line a paragraph).
    pub fn shape(
        &mut self,
        text: &str,
        style: Style,
        width: Option<f32>,
        flow: Flow,
    ) -> Rc<Shaped> {
        let (width, flow) = match (width, flow) {
            (Some(width), Flow::Wrap | Flow::Cut) => (Some(width), flow),
            _ => (None, Flow::Line),
        };
        let key = (
            text.to_string(),
            style.size.to_bits(),
            style.weight,
            style.tabular,
            style.line.to_bits(),
            (style.italic, style.mono, style.spacing.to_bits()),
            width.map(f32::to_bits),
            flow,
        );
        if let Some(kept) = self.shaped.get(&key) {
            return kept.clone();
        }
        self.shapings += 1;
        let mut features = FontFeatures::new();
        if style.tabular {
            features.enable(FeatureTag::new(b"tnum"));
        }
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(Weight(style.weight))
            .style(if style.italic {
                cosmic_text::Style::Italic
            } else {
                cosmic_text::Style::Normal
            })
            .cache_key_flags(CacheKeyFlags::DISABLE_HINTING)
            .font_features(features);
        let attrs = if style.spacing != 0.0 {
            attrs.letter_spacing(style.spacing)
        } else {
            attrs
        };
        let line = self.line_height(style);
        let mut buffer = Buffer::new_empty(Metrics::new(style.size, line));
        buffer.set_wrap(if flow == Flow::Wrap {
            Wrap::WordOrGlyph
        } else {
            Wrap::None
        });
        if flow == Flow::Cut {
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        }
        buffer.set_size(width, None);
        // "≈" (step 2's figures) is outside the face (the TS's comes from the system's): two of its "~", one over
        // the other (`APPROX`), where the text has it.
        let drawn = text.replace('≈', "~");
        let approx: Vec<usize> = drawn
            .char_indices()
            .zip(text.chars())
            .filter(|(_, c)| *c == '≈')
            .map(|((at, _), _)| at)
            .collect();
        buffer.set_text(&drawn, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        // The baseline in its line as Chrome places it (on a Mac, where it lays out in CSS pixels): the ascent and
        // the descent rounded to whole pixels, the lower half of what is left of the line's height above them.
        let (ascent, descent) = self.ascent_descent(style.size);
        let baseline = ascent + ((line - ascent - descent) / 2.0).floor();
        let mut shaped = Shaped::default();
        for run in buffer.layout_runs() {
            shaped.width = shaped.width.max(run.line_w);
            shaped.height = shaped.height.max(run.line_top + run.line_height);
            shaped.glyphs.extend(
                run.glyphs
                    .iter()
                    .map(|g| (g.clone(), run.line_top + baseline)),
            );
        }
        if !approx.is_empty() {
            let lift = APPROX * style.size;
            let mut glyphs = Vec::with_capacity(shaped.glyphs.len() + approx.len());
            for (g, base) in shaped.glyphs.drain(..) {
                if approx.contains(&g.start) {
                    let (mut up, mut down) = (g.clone(), g);
                    (up.y, down.y) = (up.y - lift, down.y + lift);
                    glyphs.extend([(up, base), (down, base)]);
                } else {
                    glyphs.push((g, base));
                }
            }
            shaped.glyphs = glyphs;
        }
        if style.mono {
            // The line as wide as cells of `MONO_CELL` would make it, the face's own glyphs evenly apart in it (a
            // narrow glyph centred in a wide cell would stand apart from its neighbours: "count ry").
            let n = shaped.glyphs.len() as f32;
            let inked: f32 = shaped.glyphs.iter().map(|(g, _)| g.w).sum();
            let gap = (MONO_CELL * style.size * n - inked) / n.max(1.0);
            let mut x = gap / 2.0;
            for (g, _) in &mut shaped.glyphs {
                g.x = x;
                x += g.w + gap;
            }
            shaped.width = MONO_CELL * style.size * n;
        }
        if text.is_empty() {
            shaped.height = line;
        }
        if self.shaped.len() >= KEPT {
            self.shaped.clear();
        }
        let shaped = Rc::new(shaped);
        self.shaped.insert(key, shaped.clone());
        shaped
    }

    /// The glyph of `key` rasterised (None: it has no ink, a space).
    pub fn raster(&mut self, key: CacheKey) -> Option<Mask> {
        let image = self.swash.get_image_uncached(&mut self.fonts, key)?;
        if image.content != SwashContent::Mask || image.placement.width == 0 {
            return None;
        }
        Some(Mask {
            left: image.placement.left,
            top: image.placement.top,
            width: image.placement.width,
            height: image.placement.height,
            data: image.data,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The shipped face.
    pub fn text() -> Text {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/assets/fonts/Inter.ttf"
        );
        Text::new(std::fs::read(path).expect("the font file")).expect("a font")
    }

    #[test]
    fn the_face_is_inter_variable_with_todays_coverage() {
        let mut t = text();
        assert_eq!(t.family(), "Inter Variable");
        // Latin, Latin Extended, Vietnamese, Cyrillic, Greek: every letter has a glyph (glyph 0 is the missing one).
        let s = t.shape(
            "Aa éß Łő Ễ Жд Ωλ €",
            Style::new(12.0, 400),
            None,
            Flow::Line,
        );
        assert!(s.glyphs.iter().all(|(g, _)| g.glyph_id != 0), "{s:?}");
        // "≈" is drawn as two of the face's "~", one over the other.
        let about = t.shape("≈ 271", Style::new(12.0, 400), None, Flow::Line);
        assert!(
            about.glyphs.iter().all(|(g, _)| g.glyph_id != 0),
            "{about:?}"
        );
        let (a, b) = (&about.glyphs[0].0, &about.glyphs[1].0);
        assert_eq!((a.glyph_id, a.x), (b.glyph_id, b.x));
        assert!(
            (b.y - a.y - 2.0 * APPROX * 12.0).abs() < 1e-4,
            "{a:?} {b:?}"
        );
        // Outside the coverage (CJK) there is no glyph: the text field shows it, the drawn text cannot.
        let cjk = t.shape("日本", Style::new(12.0, 400), None, Flow::Line);
        assert!(cjk.glyphs.iter().all(|(g, _)| g.glyph_id == 0));
    }

    #[test]
    fn weights_between_the_named_ones_are_their_own_cut() {
        let mut t = text();
        let width = |t: &mut Text, weight| {
            t.shape("Household", Style::new(13.0, weight), None, Flow::Line)
                .width
        };
        let (w500, w550, w600) = (width(&mut t, 500), width(&mut t, 550), width(&mut t, 600));
        assert!(w500 < w550 && w550 < w600, "{w500} {w550} {w600}");
        // And the ink follows: the 750 cut covers more than the 550 one.
        let ink = |t: &mut Text, weight| {
            let s = t.shape("m", Style::new(13.0, weight), None, Flow::Line);
            let key = s.glyphs[0].0.physical((0.0, 0.0), 2.0).cache_key;
            let mask = t.raster(key).expect("ink");
            mask.data.iter().map(|&a| u32::from(a)).sum::<u32>()
        };
        assert!(ink(&mut t, 550) < ink(&mut t, 750));
    }

    #[test]
    fn italic_is_the_face_slanted_and_mono_sets_glyphs_evenly_in_cells_width() {
        let mut t = text();
        let upright = t.shape("fountain", Style::new(13.0, 550), None, Flow::Line);
        let slanted = t.shape("fountain", Style::new(13.0, 550).italic(), None, Flow::Line);
        // (The same advances; the glyphs rasterised slanted: their own cache keys.)
        assert_eq!(upright.width, slanted.width);
        let key = |s: &Shaped| s.glyphs[0].0.physical((0.0, 0.0), 1.0).cache_key;
        assert_ne!(key(&upright), key(&slanted));
        // Monospaced: as wide as cells 0.6 of the size wide, whatever the glyphs' own widths.
        let mono = t.shape("il-mw", Style::new(16.0, 650).mono(), None, Flow::Line);
        assert!((mono.width - 5.0 * MONO_CELL * 16.0).abs() < 1e-3);
        // (The glyphs evenly apart: the same gap after each, half of it at either end.)
        let g: Vec<&LayoutGlyph> = mono.glyphs.iter().map(|(g, _)| g).collect();
        let gaps: Vec<f32> = g.windows(2).map(|p| p[1].x - p[0].x - p[0].w).collect();
        assert!(gaps.iter().all(|d| (d - gaps[0]).abs() < 1e-3), "{gaps:?}");
        assert!((g[0].x - gaps[0] / 2.0).abs() < 1e-3);
        assert!((mono.width - g[4].x - g[4].w - gaps[0] / 2.0).abs() < 1e-3);
    }

    #[test]
    fn half_pixel_sizes_tabular_numerals_and_wrapping() {
        let mut t = text();
        let (a, b, c) = (
            t.shape("Sample", Style::new(11.0, 500), None, Flow::Line)
                .width,
            t.shape("Sample", Style::new(11.5, 500), None, Flow::Line)
                .width,
            t.shape("Sample", Style::new(12.0, 500), None, Flow::Line)
                .width,
        );
        assert!(a < b && b < c);
        // Tabular: 1 is as wide as 0; proportional: narrower.
        let tab = Style::new(12.0, 500).tabular();
        assert_eq!(
            t.shape("1111", tab, None, Flow::Line).width,
            t.shape("0000", tab, None, Flow::Line).width
        );
        assert!(
            t.shape("1111", Style::new(12.0, 500), None, Flow::Line)
                .width
                < t.shape("0000", Style::new(12.0, 500), None, Flow::Line)
                    .width
        );
        // Wrapped at a width: more lines, no line wider.
        let long = "The household moved in on a quiet street";
        let one = t.shape(long, Style::new(12.0, 400), None, Flow::Line);
        let wrapped = t.shape(long, Style::new(12.0, 400), Some(100.0), Flow::Wrap);
        assert!(wrapped.width <= 100.0 && wrapped.height > one.height * 2.0);
        // Kept: the same question is not shaped again.
        let before = t.shapings;
        t.shape(long, Style::new(12.0, 400), Some(100.0), Flow::Wrap);
        assert_eq!(t.shapings, before);
        // Cut at a width: one line, no wider, ending in the ellipsis.
        let cut = t.shape(long, Style::new(12.0, 400), Some(100.0), Flow::Cut);
        assert!(cut.width <= 100.0 && cut.height == one.height, "{cut:?}");
        assert!(cut.glyphs.len() < one.glyphs.len());
        let dots = t.shape("…", Style::new(12.0, 400), None, Flow::Line);
        assert_eq!(
            cut.glyphs.last().map(|g| g.0.glyph_id),
            dots.glyphs.last().map(|g| g.0.glyph_id)
        );
    }
}
