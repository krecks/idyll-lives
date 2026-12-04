//! Text (RUST-PLAN.md 4.2, U-01): the one shipped face (`web/public/assets/fonts/Inter.ttf`: Inter Variable, the
//! weight and optical-size axes, cut to today's coverage) shaped and measured by cosmic-text, with no system fonts
//! and no font scanning. Sizes are CSS pixels (half-pixel sizes as they come); the weight is the variable axis
//! (550, 650 and 750 are in use). Shaping is kept by (text, style, width). Glyphs are rasterised one by one for the
//! atlas (`paint::Atlas`) at the device's pixels, at a quarter-pixel place along the line, unhinted as Chrome draws
//! them on a Mac, and a line's baseline is where Chrome puts it there.
//!
//! The faces the TS takes from the system (`system-ui`, `ui-monospace`) and the letters Inter lacks ("≈", which the
//! TS's `system-ui` fallback draws) come from the browser where it is given (`Browser`: an `OffscreenCanvas`, in a
//! worker too): measured and rasterised by Chrome into the same atlas, a letter a glyph, kept as Inter's are.
//!
//! Not here: the optical-size axis above 14 px (cosmic-text sets the weight axis only; at 14 px and under the
//! face's default is the right cut), an italic cut (italic is the upright face slanted 14°, as Chrome slants a face
//! with none). Without a browser (the native tests) `mono` sets Inter's glyphs evenly apart in a line as wide as SF
//! Mono's cells, `system` is Inter, and "≈" two of Inter's tildes.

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
    /// `font-family: ui-monospace` (without a browser: the line as wide as cells `MONO_CELL` of the size wide, its
    /// glyphs evenly apart).
    pub mono: bool,
    /// `font-family: system-ui`.
    pub system: bool,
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
            system: false,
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

    pub const fn system(mut self) -> Style {
        self.system = true;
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

/// The browser's own text: the CSS `font` (`[italic ]<weight> <size>px <family>`) measured and drawn as Chrome draws it.
pub trait Browser {
    /// The advance of `text`.
    fn width(&mut self, font: &str, text: &str) -> f32;
    /// The face's ascent and descent (`fontBoundingBoxAscent`, `…Descent`).
    fn metrics(&mut self, font: &str) -> (f32, f32);
    /// `text` (one letter) with its pen `x` (0 to 1) of a pixel along the baseline: its coverage, None without ink.
    fn raster(&mut self, font: &str, text: &str, x: f32) -> Option<Mask>;
}

/// The TS's families the browser draws.
const SYSTEM: &str = "system-ui";
const MONO: &str = "ui-monospace, SFMono-Regular, Menlo, monospace";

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
    (bool, bool, bool, u32),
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
    browser: Option<Box<dyn Browser>>,
    /// The browser's letters a glyph id stands for (its font `ID::dummy()`): (italic, family, letter).
    letters: Vec<(bool, &'static str, String)>,
    letter_ids: HashMap<(bool, &'static str, String), u16>,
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
            browser: None,
            letters: Vec::new(),
            letter_ids: HashMap::new(),
        })
    }

    /// The browser draws the system's faces and the letters the face lacks from now on (what was shaped is let go).
    pub fn set_browser(&mut self, browser: Box<dyn Browser>) {
        self.browser = Some(browser);
        self.shaped.clear();
    }

    /// The glyph id of `letter` in the browser's `family`.
    fn letter(&mut self, italic: bool, family: &'static str, letter: &str) -> u16 {
        let key = (italic, family, letter.to_string());
        if let Some(&id) = self.letter_ids.get(&key) {
            return id;
        }
        // shortcut: past 65,535 letters they share the last id (wrong ink), never met by today's text.
        let id = self.letters.len().min(usize::from(u16::MAX)) as u16;
        self.letters.push(key.clone());
        self.letter_ids.insert(key, id);
        id
    }

    /// A glyph of the browser's (`template`'s other fields kept): `letter` at `x`, `w` wide.
    #[allow(clippy::too_many_arguments)]
    fn browser_glyph(
        &mut self,
        template: &LayoutGlyph,
        style: Style,
        family: &'static str,
        letter: &str,
        start: usize,
        x: f32,
        w: f32,
    ) -> LayoutGlyph {
        let mut g = template.clone();
        g.glyph_id = self.letter(style.italic, family, letter);
        g.font_id = fontdb::ID::dummy();
        g.font_size = style.size;
        g.font_weight = Weight(style.weight);
        g.cache_key_flags = CacheKeyFlags::empty();
        (g.start, g.end) = (start, start + letter.len());
        (g.x, g.y, g.w, g.x_offset, g.y_offset) = (x, 0.0, w, 0.0, 0.0);
        g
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
            (
                style.italic,
                style.mono,
                style.system,
                style.spacing.to_bits(),
            ),
            width.map(f32::to_bits),
            flow,
        );
        if let Some(kept) = self.shaped.get(&key) {
            return kept.clone();
        }
        self.shapings += 1;
        let mut shaped = match (style.mono, style.system) {
            _ if self.browser.is_none() => self.shape_face(text, style, width, flow),
            (true, _) => self.shape_browser(text, style, MONO),
            (_, true) => self.shape_browser(text, style, SYSTEM),
            _ => self.shape_face(text, style, width, flow),
        };
        if text.is_empty() {
            shaped.height = self.line_height(style);
        }
        if self.shaped.len() >= KEPT {
            self.shaped.clear();
        }
        let shaped = Rc::new(shaped);
        self.shaped.insert(key, shaped.clone());
        shaped
    }

    /// `text` in the browser's `family`, one line (shortcut: no wrapping or cutting; today's are single words and
    /// codes): each letter where the browser's advance of the text before it ends.
    fn shape_browser(&mut self, text: &str, style: Style, family: &'static str) -> Shaped {
        let template = self.template();
        let italic = if style.italic { "italic " } else { "" };
        let font = format!("{italic}{} {}px {family}", style.weight, style.size);
        let browser = self.browser.as_mut().expect("a browser");
        let (ascent, descent) = browser.metrics(&font);
        let (ascent, descent) = (ascent.round(), descent.round());
        let line = if style.line > 0.0 {
            style.size * style.line
        } else {
            ascent + descent
        };
        let baseline = ascent + ((line - ascent - descent) / 2.0).floor();
        let spacing = style.spacing * style.size;
        let mut ends = Vec::new();
        for (n, (at, c)) in text.char_indices().enumerate() {
            let end = at + c.len_utf8();
            let x = browser.width(&font, &text[..end]) + spacing * (n + 1) as f32;
            ends.push((at, end, x));
        }
        let mut shaped = Shaped {
            width: ends.last().map_or(0.0, |e| e.2),
            height: line,
            glyphs: Vec::with_capacity(ends.len()),
        };
        let mut x = 0.0;
        for (at, end, next) in ends {
            let g = self.browser_glyph(&template, style, family, &text[at..end], at, x, next - x);
            shaped.glyphs.push((g, baseline));
            x = next;
        }
        shaped
    }

    /// A glyph of the face to copy the browser's from.
    fn template(&mut self) -> LayoutGlyph {
        let mut buffer = Buffer::new_empty(Metrics::new(12.0, 16.0));
        let attrs = Attrs::new().family(Family::Name(&self.family));
        buffer.set_text("x", &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let run = buffer.layout_runs().next().expect("a line");
        run.glyphs[0].clone()
    }

    /// `text` in the face, shaped by cosmic-text.
    fn shape_face(&mut self, text: &str, style: Style, width: Option<f32>, flow: Flow) -> Shaped {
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
        // "≈" (step 2's figures) is outside the face (the TS's comes from the system's): the browser's, or without
        // one two of the face's "~", one over the other (`APPROX`), where the text has it.
        let browser = self.browser.is_some();
        let drawn = if browser {
            text.to_string()
        } else {
            text.replace('≈', "~")
        };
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
        if browser {
            self.fall_back(&mut shaped, text, style);
        }
        if style.mono && !browser {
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
        shaped
    }

    /// The letters the face has no glyph for drawn by the browser in `system-ui` (the TS's fallback), the rest of
    /// their line moved by the difference of the advances (shortcut: a wrapped line is not wrapped again for it).
    fn fall_back(&mut self, shaped: &mut Shaped, text: &str, style: Style) {
        if shaped.glyphs.iter().all(|(g, _)| g.glyph_id != 0) {
            return;
        }
        let template = self.template();
        let italic = if style.italic { "italic " } else { "" };
        let font = format!("{italic}{} {}px {SYSTEM}", style.weight, style.size);
        // (The shift of what follows: the browser's advance less the face's for the letter, which may come as several
        // missing glyphs: one of the browser's for them all, the face's advance theirs together.)
        let (mut shift, mut line) = (0.0, f32::NAN);
        let mut cluster: Option<(usize, f32, f32, f32, f32)> = None; // start, base, x, end (the face's), shift before
        let mut glyphs = Vec::with_capacity(shaped.glyphs.len());
        shaped.width = 0.0;
        for (mut g, base) in std::mem::take(&mut shaped.glyphs) {
            if let Some((start, b, x0, end, before)) = cluster {
                if g.glyph_id == 0 && g.start == start && base == b {
                    let end = end.max(g.x + g.w);
                    cluster = Some((start, b, x0, end, before));
                    continue;
                }
                let w = glyphs.last().map_or(0.0, |(l, _): &(LayoutGlyph, f32)| l.w);
                shift = before + w - (end - x0);
                cluster = None;
            }
            if base != line {
                (shift, line) = (0.0, base);
            }
            if g.glyph_id == 0
                && let Some(letter) = text.get(g.start..g.end)
            {
                let w = (self.browser.as_mut().expect("a browser")).width(&font, letter);
                cluster = Some((g.start, base, g.x, g.x + g.w, shift));
                let x = g.x + shift;
                g = self.browser_glyph(&template, style, SYSTEM, letter, g.start, x, w);
            } else {
                g.x += shift;
            }
            shaped.width = shaped.width.max(g.x + g.w);
            glyphs.push((g, base));
        }
        shaped.glyphs = glyphs;
    }

    /// The glyph of `key` rasterised (None: it has no ink, a space).
    pub fn raster(&mut self, key: CacheKey) -> Option<Mask> {
        if key.font_id == fontdb::ID::dummy() {
            let (italic, family, letter) = self.letters.get(usize::from(key.glyph_id))?;
            let italic = if *italic { "italic " } else { "" };
            let size = f32::from_bits(key.font_size_bits);
            let font = format!("{italic}{} {size}px {family}", key.font_weight.0);
            return self
                .browser
                .as_mut()?
                .raster(&font, letter, key.x_bin.as_float());
        }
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

    /// A browser whose letters are each 7 px wide (10 up, 3 down), drawn as a 2 × 2 block.
    struct Fake;
    impl Browser for Fake {
        fn width(&mut self, _: &str, text: &str) -> f32 {
            7.0 * text.chars().count() as f32
        }
        fn metrics(&mut self, _: &str) -> (f32, f32) {
            (10.0, 3.0)
        }
        fn raster(&mut self, font: &str, _: &str, _: f32) -> Option<Mask> {
            assert!(font.ends_with(SYSTEM) || font.ends_with(MONO), "{font}");
            Some(Mask {
                left: 0,
                top: 2,
                width: 2,
                height: 2,
                data: vec![255; 4],
            })
        }
    }

    #[test]
    fn the_browser_draws_the_system_faces_and_the_letters_the_face_lacks() {
        let mut t = text();
        t.set_browser(Box::new(Fake));
        // Monospaced: every letter the browser's, where its advance of the text before it ends.
        let mono = t.shape("ab-c", Style::new(16.0, 650).mono(), None, Flow::Line);
        assert_eq!(mono.width, 28.0);
        let xs: Vec<f32> = mono.glyphs.iter().map(|(g, _)| g.x).collect();
        assert_eq!(xs, [0.0, 7.0, 14.0, 21.0]);
        assert!(
            mono.glyphs
                .iter()
                .all(|(g, b)| g.font_id == fontdb::ID::dummy() && *b == 10.0)
        );
        let key = mono.glyphs[0].0.physical((0.0, 0.0), 2.0).cache_key;
        assert_eq!(t.raster(key).map(|m| m.width), Some(2));
        // The same letter in the same family is the same glyph.
        assert_eq!(
            mono.glyphs[1].0.glyph_id,
            t.shape("b", Style::new(9.0, 650).mono(), None, Flow::Line)
                .glyphs[0]
                .0
                .glyph_id
        );
        // "≈" in the face's text: the browser's (system-ui), one glyph, the rest moved by its advance.
        let about = t.shape("≈ 397", Style::new(13.0, 400), None, Flow::Line);
        assert_eq!(
            about.glyphs.len(),
            5,
            "{:?}",
            about
                .glyphs
                .iter()
                .map(|(g, _)| (g.start, g.end, g.glyph_id, g.x, g.w))
                .collect::<Vec<_>>()
        );
        let (a, b) = (&about.glyphs[0].0, &about.glyphs[1].0);
        assert_eq!((a.font_id, a.w), (fontdb::ID::dummy(), 7.0));
        assert!(
            b.font_id != fontdb::ID::dummy() && (b.x - 7.0).abs() < 1e-4,
            "{b:?}"
        );
        let rest = t
            .shape(" 397", Style::new(13.0, 400), None, Flow::Line)
            .width;
        assert!(
            (about.width - (7.0 + rest)).abs() < 1e-3,
            "{} {rest}",
            about.width
        );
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
