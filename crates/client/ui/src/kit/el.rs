//! What a screen says of one element when it builds: its place among its siblings (`key`), its layout (a taffy
//! style, set through the short methods here), what is drawn, its side in the mirror, what the pointer does on it,
//! and how it comes and goes. `Build::open` turns it into a kept node, or brings the kept node up to date.

use super::theme;
use crate::a11y::Kind;
use crate::layout::taffy::prelude::*;
use crate::layout::taffy::{Overflow, Point};
use crate::layout::{Access, Flow, Label, Look, Motion, Paint, Shadow, sense};
use crate::paint::Color;
use crate::text;
use std::hash::{Hash, Hasher};

/// A key's number: anything hashable names an element among its siblings.
pub fn key(of: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// Where an element comes from when it appears, or goes to when it leaves: at `opacity`, `shift` pixels off its
/// place, over `ms` milliseconds after `delay` (a list's entries one after another).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub opacity: f32,
    pub shift: [f32; 2],
    pub ms: f32,
    pub delay: f32,
}

impl Move {
    /// Fades over the theme's slow time.
    pub const FADE: Move = Move {
        opacity: 0.0,
        shift: [0.0; 2],
        ms: theme::SLOW,
        delay: 0.0,
    };
    /// Rises 12 pixels into place while it fades in (a dialog, a popup).
    pub const RISE: Move = Move {
        opacity: 0.0,
        shift: [0.0, 12.0],
        ms: theme::SLOW,
        delay: 0.0,
    };

    pub const fn over(mut self, ms: f32) -> Move {
        self.ms = ms;
        self
    }

    pub const fn after(mut self, delay: f32) -> Move {
        self.delay = delay;
        self
    }
}

/// One element as a screen describes it.
#[derive(Clone, Debug, Default)]
pub struct El {
    pub key: Option<u64>,
    pub style: Style,
    pub look: Look,
    pub label: Option<Label>,
    pub access: Option<Access>,
    pub sense: u8,
    pub clip: bool,
    pub motion: Motion,
    /// Shown in a small label when the pointer rests on the element (the mirror's `aria-description`: a `title`
    /// there would show the browser's own tooltip too).
    pub tip: Option<String>,
    pub enter: Option<Move>,
    pub exit: Option<Move>,
    /// Takes the keyboard's focus when it appears.
    pub autofocus: bool,
    /// Drawn at this opacity, moved by this many pixels, with everything inside (None: as its transition has it).
    pub opacity: Option<f32>,
    pub shift: Option<[f32; 2]>,
}

fn lp(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

fn lpa(v: Option<f32>) -> LengthPercentageAuto {
    v.map_or(LengthPercentageAuto::auto(), LengthPercentageAuto::length)
}

impl El {
    /// A box in the flow. What is placed `absolute` inside it is placed against it (taffy's own default is CSS's:
    /// against the nearest box that says so).
    pub fn new() -> El {
        let mut el = El::default();
        el.style.position = Position::Relative;
        el
    }

    /// Children side by side, centred across.
    pub fn row() -> El {
        El::new().align(AlignItems::CENTER)
    }

    /// Children under each other.
    pub fn column() -> El {
        let mut el = El::new();
        el.style.flex_direction = FlexDirection::Column;
        el
    }

    /// A line of text.
    pub fn text(words: &str, style: text::Style, color: Color) -> El {
        let mut el = El::new();
        el.label = Some(Label::new(words, style, color));
        el.style.flex_shrink = 0.0;
        el
    }

    /// Drawing `id` (an icon) at `size` pixels in `color`.
    pub fn icon(id: u32, size: f32, color: Color) -> El {
        let mut el = El::new().size(size, size).fixed();
        el.look = Look {
            paint: Paint::Mask(id),
            color,
            ..Look::NONE
        };
        el
    }

    /// Takes the room that is left between its siblings.
    pub fn spacer() -> El {
        El::new().grow()
    }

    /// The element's name among its siblings: kept apart from the others whatever their order. (Without one an
    /// element is known by its place.)
    pub fn key(mut self, of: impl Hash) -> El {
        self.key = Some(key(of));
        self
    }

    /// Any other change to the taffy style.
    pub fn style(mut self, change: impl FnOnce(&mut Style)) -> El {
        change(&mut self.style);
        self
    }

    pub fn gap(mut self, gap: f32) -> El {
        self.style.gap = Size {
            width: lp(gap),
            height: lp(gap),
        };
        self
    }

    pub fn pad(self, pad: f32) -> El {
        self.pad_xy(pad, pad)
    }

    /// Padding left and right, top and bottom.
    pub fn pad_xy(self, x: f32, y: f32) -> El {
        self.pad_ltrb(x, y, x, y)
    }

    pub fn pad_ltrb(mut self, left: f32, top: f32, right: f32, bottom: f32) -> El {
        self.style.padding = Rect {
            left: lp(left),
            right: lp(right),
            top: lp(top),
            bottom: lp(bottom),
        };
        self
    }

    pub fn margin(mut self, left: f32, top: f32, right: f32, bottom: f32) -> El {
        self.style.margin = Rect {
            left: lpa(Some(left)),
            right: lpa(Some(right)),
            top: lpa(Some(top)),
            bottom: lpa(Some(bottom)),
        };
        self
    }

    pub fn w(mut self, width: f32) -> El {
        self.style.size.width = Dimension::length(width);
        self
    }

    pub fn h(mut self, height: f32) -> El {
        self.style.size.height = Dimension::length(height);
        self
    }

    pub fn size(self, width: f32, height: f32) -> El {
        self.w(width).h(height)
    }

    /// As wide as its parent.
    pub fn w_full(mut self) -> El {
        self.style.size.width = Dimension::percent(1.0);
        self
    }

    pub fn h_full(mut self) -> El {
        self.style.size.height = Dimension::percent(1.0);
        self
    }

    pub fn min_w(mut self, width: f32) -> El {
        self.style.min_size.width = lpa(Some(width));
        self
    }

    pub fn max_w(mut self, width: f32) -> El {
        self.style.max_size.width = lpa(Some(width));
        self
    }

    pub fn min_h(mut self, height: f32) -> El {
        self.style.min_size.height = lpa(Some(height));
        self
    }

    pub fn max_h(mut self, height: f32) -> El {
        self.style.max_size.height = lpa(Some(height));
        self
    }

    /// Takes a share of the room that is left along its parent's direction, and may shrink below its content.
    pub fn grow(mut self) -> El {
        self.style.flex_grow = 1.0;
        self.style.flex_shrink = 1.0;
        self.style.min_size = Size {
            width: lpa(Some(0.0)),
            height: lpa(Some(0.0)),
        };
        self
    }

    /// Never squeezed by its siblings.
    pub fn fixed(mut self) -> El {
        self.style.flex_shrink = 0.0;
        self
    }

    /// Children in the middle, both ways.
    pub fn center(mut self) -> El {
        self.style.align_items = AlignItems::CENTER;
        self.style.justify_content = JustifyContent::CENTER;
        self
    }

    /// Children across the direction they run in.
    pub fn align(mut self, items: AlignItems) -> El {
        self.style.align_items = items;
        self
    }

    /// Children along the direction they run in.
    pub fn justify(mut self, content: JustifyContent) -> El {
        self.style.justify_content = content;
        self
    }

    pub fn align_self(mut self, own: AlignSelf) -> El {
        self.style.align_self = Some(own);
        self
    }

    /// Children that do not fit go on to the next line.
    pub fn wrap(mut self) -> El {
        self.style.flex_wrap = FlexWrap::Wrap;
        self
    }

    /// Out of the flow, at the given distances from its parent's edges (None: not held there).
    pub fn absolute(
        mut self,
        left: Option<f32>,
        top: Option<f32>,
        right: Option<f32>,
        bottom: Option<f32>,
    ) -> El {
        self.style.position = Position::Absolute;
        self.style.inset = Rect {
            left: lpa(left),
            right: lpa(right),
            top: lpa(top),
            bottom: lpa(bottom),
        };
        self
    }

    /// Out of the flow, over its whole parent.
    pub fn cover(self) -> El {
        self.absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
    }

    /// A grid of `columns` equal columns.
    pub fn grid(mut self, columns: u16) -> El {
        self.style.display = Display::Grid;
        self.style.grid_template_columns = (0..columns).map(|_| fr(1.0)).collect();
        self
    }

    /// Not laid out and not shown.
    pub fn hidden(mut self, hidden: bool) -> El {
        if hidden {
            self.style.display = Display::None;
        }
        self
    }

    pub fn look(mut self, look: Look) -> El {
        self.look = look;
        self
    }

    /// Filled with `color`, corners of `radius`.
    pub fn bg(mut self, color: Color, radius: f32) -> El {
        self.look.paint = Paint::Solid;
        self.look.color = color;
        self.look.radius = radius;
        self
    }

    pub fn border(mut self, width: f32, color: Color) -> El {
        self.look.border = width;
        self.look.border_color = color;
        self
    }

    pub fn shadow(mut self, shadow: Shadow) -> El {
        self.look.shadow = shadow;
        self
    }

    pub fn radius(mut self, radius: f32) -> El {
        self.look.radius = radius;
        self
    }

    fn label(mut self, change: impl FnOnce(&mut Label)) -> El {
        if let Some(label) = &mut self.label {
            change(label);
        }
        self
    }

    /// Tabular numerals: a changing number keeps its width.
    pub fn tabular(self) -> El {
        self.label(|l| l.style = l.style.tabular())
    }

    /// The line's height as a multiple of the text's size (CSS `line-height`; without it CSS's `normal`).
    pub fn leading(self, line: f32) -> El {
        self.label(|l| l.style.line = line)
    }

    /// The text wraps at the element's width.
    pub fn wrapped(mut self) -> El {
        self.style.flex_shrink = 1.0;
        self.label(|l| l.flow = Flow::Wrap)
    }

    /// One line, cut with an ellipsis where the element ends (it may shrink below its words).
    pub fn cut(mut self) -> El {
        self.style.flex_shrink = 1.0;
        self.style.min_size.width = lpa(Some(0.0));
        self.label(|l| l.flow = Flow::Cut)
    }

    /// The text in the middle of the element's width.
    pub fn centered(self) -> El {
        self.label(|l| l.align = 0.5)
    }

    /// The element's side in the mirror: `kind` with the text or name `name`.
    pub fn access(mut self, kind: Kind, name: &str) -> El {
        self.access = Some(Access {
            kind,
            name: name.into(),
            value: String::new(),
            attrs: Vec::new(),
        });
        self
    }

    /// An attribute of the mirror's element (`role`, `aria-*`, `class`, `data-*`). A box without a mirror side
    /// gets one.
    pub fn attr(mut self, name: &'static str, value: impl Into<String>) -> El {
        let access = self.access.get_or_insert_with(|| Access {
            kind: Kind::Box,
            name: String::new(),
            value: String::new(),
            attrs: Vec::new(),
        });
        let value = value.into();
        match access.attrs.iter_mut().find(|(n, _)| *n == name) {
            Some(kept) => kept.1 = value,
            None => access.attrs.push((name, value)),
        }
        self
    }

    pub fn role(self, role: &'static str) -> El {
        self.attr("role", role)
    }

    /// The accessible name where the element's own text is not it (an icon button, a group).
    pub fn named(self, name: &str) -> El {
        self.attr("aria-label", name)
    }

    /// The mirror element's classes (the tools' selectors: `.speeds button`).
    pub fn class(self, class: &str) -> El {
        self.attr("class", class)
    }

    pub fn sense(mut self, bits: u8) -> El {
        self.sense |= bits;
        self
    }

    /// Takes presses and shows the pointer over it.
    pub fn clickable(self) -> El {
        self.sense(sense::CLICK | sense::HOVER)
    }

    /// Nothing of it or inside it takes the pointer.
    pub fn through(self) -> El {
        self.sense(sense::THROUGH)
    }

    /// What is inside is cut at the box.
    pub fn clip(mut self) -> El {
        self.clip = true;
        self.style.overflow = Point {
            x: Overflow::Hidden,
            y: Overflow::Hidden,
        };
        self
    }

    pub fn motion(mut self, motion: Motion) -> El {
        self.motion = motion;
        self
    }

    pub fn tip(mut self, tip: &str) -> El {
        self.tip = Some(tip.into());
        self.attr("aria-description", tip)
    }

    pub fn enter(mut self, from: Move) -> El {
        self.enter = Some(from);
        self
    }

    pub fn exit(mut self, to: Move) -> El {
        self.exit = Some(to);
        self
    }

    pub fn autofocus(mut self) -> El {
        self.autofocus = true;
        self
    }

    pub fn opacity(mut self, opacity: f32) -> El {
        self.opacity = Some(opacity);
        self
    }

    /// Moved by this many pixels without a new layout (a dragged row).
    pub fn shift(mut self, x: f32, y: f32) -> El {
        self.shift = Some([x, y]);
        self
    }
}
