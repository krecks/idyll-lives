//! The widgets in place: each a method of `Build` that says its elements and gives back what happened. Looks are
//! the theme's. Every widget has its side in the mirror: the element, role, name and states, so the tools'
//! selectors and a screen reader find the same things.
//!
//! | Widget | Mirror | Keys |
//! |---|---|---|
//! | `button`, `icon_button`, `menu_item` | `<button>` (its words, or `aria-label`; `aria-pressed`, `disabled`) | Enter, Space |
//! | `toggle` | `<button role="switch" aria-checked>` | Enter, Space |
//! | `checkbox` | `<button role="checkbox" aria-checked>` | Enter, Space |
//! | `segmented` | `role="radiogroup"` of `<button role="radio" aria-checked>`, one tab stop | arrows, Home, End pick |
//! | `tabs` | `role="tablist"` of `<button role="tab" aria-selected>`, one tab stop | arrows, Home, End pick |
//! | `slider` | `<input type="range">` | arrows, Home, End, PgUp, PgDn (the browser's) |
//! | `field` | `<input>` (text, search, number): the real field while focused | typing, Enter, Escape |
//! | `select` | `<select>`; its open list `role="listbox"` of `role="option"` | Enter, Space open; arrows, Home, End step; Escape |
//! | `meter` | `role="progressbar"` with value and `aria-valuetext` | - |
//! | `busy` | `role="status"` with a `progressbar` | - |
//! | `label`, `badge`, `icon`, `image`, `divider` | text of their box, `role="img"` with a name | - |

use super::build::{Build, Response};
use super::el::El;
use super::theme::{self, *};
use super::{Id, key};
use crate::a11y::Kind;
use crate::layout::taffy::prelude::*;
use crate::layout::{Look, Motion, Paint, sense};
use crate::paint::{Color, faded};
use crate::text::Style;

/// A button's kind (`.btn` and its variants).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    /// White with a hairline.
    #[default]
    Plain,
    /// The accent: the one to press.
    Primary,
    /// No box until the pointer is over it.
    Ghost,
    /// Red words.
    Danger,
    /// Red, white words.
    DangerSolid,
}

/// A button as a screen asks for it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Button<'a> {
    pub label: &'a str,
    /// A drawing before the words (`Drawings::named`).
    pub icon: Option<u32>,
    pub tone: Tone,
    /// 52 pixels high with 16 pixel words (else 40 and 14).
    pub large: bool,
    /// 36 pixels high with 13 pixel words and a 16 pixel icon (a panel's row of buttons, `.row .btn`).
    pub compact: bool,
    /// 30 pixels high with 12.5 pixel words, 11 either side (`.btn.small`).
    pub small: bool,
    /// Shown as on (`.btn.on`: its words and border in the accent).
    pub on: bool,
    /// A round button of this size with the icon alone.
    pub round: Option<f32>,
    pub disabled: bool,
    /// A spinner before the words: working on it.
    pub busy: bool,
    /// The accessible name when the words are not it (an icon button).
    pub name: &'a str,
    /// The mirror element's classes.
    pub class: &'a str,
    /// A button that stays down: `aria-pressed`.
    pub pressed: Option<bool>,
    pub tip: &'a str,
    /// As wide as its parent.
    pub wide: bool,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str) -> Button<'a> {
        Button {
            label,
            ..Button::default()
        }
    }

    /// A round button showing drawing `icon`, named `name`.
    pub fn icon(icon: u32, name: &'a str) -> Button<'a> {
        Button {
            icon: Some(icon),
            name,
            round: Some(34.0),
            tone: Tone::Ghost,
            ..Button::default()
        }
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn primary(self) -> Self {
        self.tone(Tone::Primary)
    }

    pub fn with_icon(mut self, icon: Option<u32>) -> Self {
        self.icon = icon;
        self
    }

    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn class(mut self, class: &'a str) -> Self {
        self.class = class;
        self
    }

    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = Some(pressed);
        self
    }

    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }

    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }
}

/// A text field as a screen asks for it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Field<'a> {
    /// Its accessible name.
    pub name: &'a str,
    pub placeholder: &'a str,
    /// The `<input>`'s type: `text` (the default), `search`, `number`.
    pub kind: &'a str,
    /// The most characters it takes (0: any).
    pub max: u32,
    pub class: &'a str,
    /// Takes the focus when it appears (a rename, a save's name).
    pub autofocus: bool,
    /// Its words' style (None: the body's).
    pub style: Option<Style>,
    /// No box of its own (the screen's is round it).
    pub bare: bool,
    /// A heading one can type in (Creation's household name, `.family`): 22 px bold, 44 high, its surface shown only
    /// under the pointer or while typed in.
    pub heading: bool,
}

impl<'a> Field<'a> {
    pub fn new(name: &'a str) -> Field<'a> {
        Field {
            name,
            ..Field::default()
        }
    }

    pub fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.placeholder = placeholder;
        self
    }

    pub fn kind(mut self, kind: &'a str) -> Self {
        self.kind = kind;
        self
    }

    pub fn max(mut self, max: u32) -> Self {
        self.max = max;
        self
    }

    pub fn class(mut self, class: &'a str) -> Self {
        self.class = class;
        self
    }

    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    pub fn style(mut self, style: Style) -> Self {
        self.style = Some(style);
        self
    }

    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn heading(mut self) -> Self {
        self.heading = true;
        self
    }
}

/// What a text field says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// Its value changed (typed, pasted, filled).
    pub changed: bool,
    /// Enter was pressed in it.
    pub submitted: bool,
    /// Escape was.
    pub cancelled: bool,
    pub focused: bool,
}

/// One entry of a menu over the scene.
#[derive(Clone, Copy, Debug, Default)]
pub struct MenuItem<'a> {
    pub label: &'a str,
    pub icon: Option<u32>,
    /// 0 an entry, 1 the one to press (white), 2 a smaller, lighter one, 3 red.
    pub variant: u8,
    /// An arrow at the end: the way forward.
    pub arrow: bool,
    pub badge: &'a str,
    pub disabled: bool,
    /// Its place in the list: each comes in a little after the one before.
    pub index: u32,
}

/// A number as the browser's form elements write it: no trailing zeros.
pub fn number(value: f64) -> String {
    format!("{value}")
}

/// Which entry an arrow key goes to from `at` among `enabled` entries:
/// → and ↓ to the next one that is enabled, ← and ↑ to the one before, round the ends; Home and End to the first
/// and the last.
pub fn rove(key: &str, at: usize, enabled: &[bool]) -> Option<usize> {
    let n = enabled.len();
    let step = match key {
        "ArrowRight" | "ArrowDown" => 1,
        "ArrowLeft" | "ArrowUp" => n.checked_sub(1)?,
        "Home" => return enabled.iter().position(|e| *e),
        "End" => return enabled.iter().rposition(|e| *e),
        _ => return None,
    };
    (1..=n)
        .map(|k| (at + step * k) % n)
        .find(|i| enabled[*i])
        .filter(|i| *i != at)
}

/// What a row of choices looks like.
#[derive(Clone, Copy)]
struct Choice {
    group: &'static str,
    item: &'static str,
    /// The attribute that says which one is chosen.
    chosen: &'static str,
    vertical: bool,
    /// The buttons share the parent's width.
    fill: bool,
    /// The words' size (px).
    size: f32,
}

pub(crate) const FOCUSABLE: u8 = sense::CLICK | sense::HOVER | sense::FOCUS;

impl Build<'_> {
    /// A line of text.
    pub fn label(&mut self, words: &str, style: Style, color: Color) -> Response {
        self.add(El::text(words, style, color))
    }

    /// Text that wraps at its parent's width.
    pub fn paragraph(&mut self, words: &str, style: Style, color: Color) -> Response {
        self.add(El::text(words, style, color).wrapped())
    }

    /// The small capitals over a group (`.eyebrow`). (Written in capitals: the face is not transformed.)
    pub fn eyebrow(&mut self, words: &str) -> Response {
        self.add(El::text(&words.to_uppercase(), EYEBROW, TEXT_MUTED))
    }

    /// The drawing named `name` (an icon's asset key) at `size` pixels; nothing where there is none by that name.
    pub fn icon(&mut self, name: &str, size: f32, color: Color) {
        if let Some(id) = self.ui.drawings.named(name) {
            self.add(El::icon(id, size, color));
        }
    }

    /// A ring that turns: working on it (`.spinner`).
    pub fn spinner(&mut self, size: f32) {
        let ring = El::new()
            .size(size, size)
            .fixed()
            .radius(size / 2.0)
            .border(2.0, ACCENT_SOFT);
        self.with(ring, |b| {
            let mut arc = El::new().cover().motion(Motion::Spin { period: 800.0 });
            arc.look = Look {
                paint: Paint::Arc {
                    start: 0.0,
                    sweep: 0.25,
                    width: 2.0,
                },
                color: ACCENT,
                ..Look::NONE
            };
            b.add(arc);
        });
    }

    /// A button (`.btn`).
    pub fn button(&mut self, button: Button) -> Response {
        let own = key((button.label, button.name));
        let id = self.id_of(own);
        let (hovered, held) = self.held(id);
        let live = !button.disabled;
        let over = self.tween_of(id, "over", f32::from(u8::from(hovered && live)), FAST);
        let (mut ink, mut look) = match button.tone {
            Tone::Plain => (TEXT, theme::surface()),
            Tone::Primary => (
                TEXT_INVERSE,
                Look::fill(ACCENT, RADIUS_MD).shadow(SHADOW_SM),
            ),
            Tone::Ghost => (TEXT, Look::fill(faded(HAIRLINE, over), RADIUS_MD)),
            Tone::Danger => (BAD, theme::surface()),
            Tone::DangerSolid => (TEXT_INVERSE, Look::fill(BAD, RADIUS_MD).shadow(SHADOW_SM)),
        };
        if button.tone != Tone::Ghost {
            // (Under the pointer it lifts a pixel and its shadow grows; held, it sits again.)
            let s = |a: f32, b: f32| a + (b - a) * over;
            look.shadow = crate::layout::Shadow {
                blur: s(SHADOW_SM.blur, SHADOW_MD.blur),
                drop: s(SHADOW_SM.drop, SHADOW_MD.drop),
                alpha: s(SHADOW_SM.alpha, SHADOW_MD.alpha),
            };
        } else if button.pressed == Some(true) {
            (ink, look.color) = (ACCENT, ACCENT_SOFT);
        }
        // (`.btn.on`: its words and border in the accent.)
        if button.on {
            ink = ACCENT;
            look = look.border(1.0, [ACCENT[0], ACCENT[1], ACCENT[2], 0.55]);
        }
        let lift = if held { 0.0 } else { -over };
        let (height, style) = if button.large {
            (52.0, Style::new(16.0, 600))
        } else if button.compact {
            (36.0, Style::new(13.0, STRONG.weight))
        } else if button.small {
            (30.0, Style::new(12.5, STRONG.weight))
        } else {
            (40.0, STRONG)
        };
        let mut el = El::row()
            .key(own)
            .gap(8.0)
            .justify(JustifyContent::CENTER)
            .fixed()
            .look(look)
            .shift(0.0, lift)
            .access(Kind::Button, button.label);
        el = match button.round {
            Some(size) => el.size(size, size).radius(size / 2.0),
            None => el
                .h(height)
                .pad_xy(if button.small { 11.0 } else { 18.0 }, 0.0),
        };
        if button.large {
            el = el.radius(RADIUS_LG);
        }
        if button.wide {
            el = el.w_full();
        }
        if !button.name.is_empty() {
            el = el.named(button.name);
        }
        if !button.class.is_empty() {
            el = el.class(button.class);
        }
        if let Some(pressed) = button.pressed {
            el = el.attr("aria-pressed", pressed.to_string());
        }
        if !button.tip.is_empty() {
            el = el.tip(button.tip);
        }
        el = if live {
            el.sense(FOCUSABLE)
        } else {
            el.attr("disabled", "").opacity(0.45)
        };
        self.with(el, |b| {
            // (The icon and the words keep their own nodes as the spinner comes and goes: a label on the node the
            // spinner's ring had keeps the ring's hidden child, `Tree::fill`, and is no longer measured.)
            if button.busy {
                b.spinner(14.0);
            }
            if let Some(icon) = button.icon {
                b.add(
                    El::icon(
                        icon,
                        if button.round.is_some() || button.compact {
                            16.0
                        } else {
                            18.0
                        },
                        ink,
                    )
                    .key("icon"),
                );
            }
            if !button.label.is_empty() {
                b.add(El::text(button.label, style, ink).key("label"));
            }
        })
    }

    /// One entry of a menu over the scene: dark glass, light words.
    pub fn menu_item(&mut self, item: MenuItem) -> Response {
        const LIGHT: Color = crate::paint::rgb(0xf6f2ea, 1.0);
        const MARK: Color = crate::paint::rgb(0x8fe07a, 1.0);
        const RED: Color = crate::paint::rgb(0xff9d8f, 1.0);
        let own = key(item.label);
        let id = self.id_of(own);
        let (hovered, _) = self.held(id);
        let lit = (hovered || (self.ui.focus == Some(id) && self.ui.keyboard)) && !item.disabled;
        let over = self.tween_of(id, "over", f32::from(u8::from(lit)), FAST);
        let primary = item.variant == 1;
        let (height, style, ink) = match item.variant {
            1 => (60.0, Style::new(17.0, 600), TEXT_STRONG),
            2 => (46.0, Style::new(15.0, 550), faded(LIGHT, 0.8)),
            3 => (54.0, Style::new(17.0, 600), RED),
            _ => (54.0, Style::new(17.0, 600), LIGHT),
        };
        let look = if primary {
            Look {
                paint: Paint::Linear {
                    to: crate::paint::rgb(0xeef1f6, 1.0),
                    angle: 180.0,
                },
                color: [1.0; 4],
                radius: 16.0,
                ..Look::NONE
            }
        } else {
            Look::fill([1.0, 1.0, 1.0, 0.12 * over], 16.0)
        };
        let mut el = El::row()
            .key(own)
            .gap(14.0)
            .h(height)
            .pad_xy(18.0, 0.0)
            .fixed()
            .look(look)
            .shift(4.0 * over, 0.0)
            .access(Kind::Button, item.label)
            .enter(super::Move {
                opacity: 0.0,
                shift: [0.0, 14.0],
                ms: 600.0,
                delay: 50.0 * item.index.min(4) as f32,
            });
        el = if item.disabled {
            el.attr("disabled", "").opacity(0.4)
        } else {
            el.sense(FOCUSABLE | sense::KEYS)
        };
        if primary {
            el = el.margin(0.0, 0.0, 0.0, 6.0);
        }
        self.with(el, |b| {
            if !primary {
                // The mark at the entry's start while the pointer or the focus is on it.
                let mark = El::new()
                    .absolute(Some(0.0), Some(14.0), None, Some(14.0))
                    .w(3.0)
                    .bg(faded(if item.variant == 3 { RED } else { MARK }, over), 2.0);
                b.add(mark);
            }
            if let Some(icon) = item.icon {
                b.add(El::icon(icon, 18.0, ink));
            }
            b.add(El::text(item.label, style, ink));
            if !item.badge.is_empty() {
                b.add(El::spacer());
                let badge = El::text(item.badge, Style::new(12.0, 700), ink)
                    .pad_xy(7.0, 2.0)
                    .min_w(24.0)
                    .centered()
                    .bg([1.0, 1.0, 1.0, 0.16], RADIUS_PILL);
                b.add(badge);
            }
            if item.arrow {
                if item.badge.is_empty() {
                    b.add(El::spacer());
                }
                if let Some(arrow) = b.ui.drawings.named("kit.arrow") {
                    b.add(El::icon(arrow, 20.0, ink).shift(3.0 * over, 0.0));
                }
            }
        })
    }

    /// ↑ and ↓ move the focus through a menu's entries: `entries` are the entries' responses
    /// and whether each can be chosen, in order.
    pub fn menu_keys(&mut self, entries: &[(Response, bool)]) {
        let enabled: Vec<bool> = entries.iter().map(|e| e.1).collect();
        for (at, (response, _)) in entries.iter().enumerate() {
            let to = response.key.as_deref().and_then(|key| {
                // (A menu is a column: ← and → are not its keys.)
                matches!(key, "ArrowUp" | "ArrowDown" | "Home" | "End")
                    .then(|| rove(key, at, &enabled))?
            });
            if let Some(to) = to {
                self.focus(Some(entries[to].0.id));
            }
        }
    }

    /// A switch. Whether it was flipped.
    pub fn toggle(&mut self, label: &str, checked: &mut bool) -> bool {
        let own = key(("toggle", label));
        let id = self.id_of(own);
        let on = self.tween_of(id, "on", f32::from(u8::from(*checked)), FAST);
        let el = El::new()
            .key(own)
            .size(42.0, 24.0)
            .fixed()
            .bg(mix(TRACK, ACCENT, on), RADIUS_PILL)
            .access(Kind::Button, "")
            .role("switch")
            .named(label)
            .class("toggle")
            .attr("aria-checked", checked.to_string())
            .sense(FOCUSABLE);
        let response = self.with(el, |b| {
            let knob = El::new()
                .absolute(Some(3.0), Some(3.0), None, None)
                .size(18.0, 18.0)
                .shift(18.0 * on, 0.0)
                .look(Look::fill(SURFACE, 9.0).shadow(SHADOW_SM));
            b.add(knob);
        });
        // (Two flips within a frame are none.)
        let flipped = response.clicks % 2 == 1;
        *checked ^= flipped;
        flipped
    }

    /// A check box with its words. Whether it was flipped.
    pub fn checkbox(&mut self, label: &str, checked: &mut bool) -> bool {
        let own = key(("check", label));
        let el = El::row()
            .key(own)
            .gap(8.0)
            .fixed()
            .access(Kind::Button, label)
            .role("checkbox")
            .attr("aria-checked", checked.to_string())
            .sense(FOCUSABLE);
        let on = *checked;
        let response = self.with(el, |b| {
            let tick = b.ui.drawings.named("kit.check");
            let frame = El::new()
                .size(18.0, 18.0)
                .fixed()
                .center()
                .bg(if on { ACCENT } else { SURFACE }, 5.0)
                .border(if on { 0.0 } else { 1.5 }, TRACK);
            b.with(frame, |b| {
                if let (true, Some(tick)) = (on, tick) {
                    b.add(El::icon(tick, 14.0, TEXT_INVERSE));
                }
            });
            b.add(El::text(label, BODY, TEXT));
        });
        // (Two flips within a frame are none.)
        let flipped = response.clicks % 2 == 1;
        *checked ^= flipped;
        flipped
    }

    /// A row of buttons of which one is chosen; arrow keys step through them (one tab stop, on the chosen one).
    /// The entry picked, if one was.
    fn choice(
        &mut self,
        label: &str,
        options: &[(&str, bool)],
        chosen: usize,
        how: Choice,
    ) -> Option<usize> {
        let mut el = if how.vertical {
            El::column()
        } else {
            El::row()
        };
        el = el
            .key(("choice", label))
            .gap(2.0)
            .pad(3.0)
            .bg(HAIRLINE, RADIUS_MD)
            .role(how.group)
            .named(label)
            .class(if how.group == "radiogroup" {
                "segmented"
            } else {
                "tabs"
            });
        el = if how.fill { el.w_full() } else { el.fixed() };
        if how.vertical {
            el = el.attr("aria-orientation", "vertical");
        }
        let enabled: Vec<bool> = options.iter().map(|o| !o.1).collect();
        // (The tab stop: the chosen one, or the first when none is.)
        let stop = if chosen < options.len() { chosen } else { 0 };
        let mut picked = None;
        // (The words' line in the middle of the 30 px button, as a button's content is.)
        let line = self.ui.text.line_height(Style::new(how.size, 600));
        let top = ((30.0 - line) / 2.0).max(0.0);
        self.with(el, |b| {
            for (i, (words, disabled)) in options.iter().enumerate() {
                let active = i == chosen;
                let id = b.id_of(i);
                let on = b.tween_of(id, "on", f32::from(u8::from(active)), FAST);
                let mut look = Look::fill(faded(SURFACE, on), RADIUS_SM);
                look.shadow = crate::layout::Shadow {
                    alpha: SHADOW_SM.alpha * on,
                    ..SHADOW_SM
                };
                // (Sharing the width, `padding: 0 8px`; else `0 12px`.)
                let side = if how.fill { 8.0 } else { 12.0 };
                let mut item = El::text(
                    words,
                    Style::new(how.size, 600),
                    mix(TEXT_MUTED, ACCENT, on),
                )
                .key(i)
                .h(30.0)
                .pad_ltrb(side, top, side, 0.0)
                .look(look)
                .access(Kind::Button, words)
                .role(how.item)
                .attr(how.chosen, active.to_string())
                .attr("tabindex", if i == stop { "0" } else { "-1" });
                if !how.vertical {
                    item = item.centered();
                }
                if how.fill {
                    item = item.grow();
                }
                item = if *disabled {
                    item.attr("disabled", "").opacity(0.4)
                } else {
                    item.sense(FOCUSABLE | sense::KEYS)
                };
                let response = b.add(item);
                if response.clicked {
                    picked = Some(i);
                }
                if let Some(to) = response.key.as_deref().and_then(|k| rove(k, i, &enabled)) {
                    picked = Some(to);
                    let to = b.id_of(to);
                    b.focus(Some(to));
                }
            }
        });
        picked.filter(|i| *i != chosen)
    }

    /// A segmented control: a radio group. `options`: each one's words and whether it
    /// is disabled (shown, not to be picked: arrow keys pass over it). Whether another was picked.
    pub fn segmented(
        &mut self,
        label: &str,
        options: &[(&str, bool)],
        chosen: &mut usize,
        fill: bool,
    ) -> bool {
        self.segmented_at(label, options, chosen, fill, 14.0)
    }

    /// `segmented` with its words `size` px (New game's groups set theirs at 13).
    pub fn segmented_at(
        &mut self,
        label: &str,
        options: &[(&str, bool)],
        chosen: &mut usize,
        fill: bool,
        size: f32,
    ) -> bool {
        let how = Choice {
            group: "radiogroup",
            item: "radio",
            chosen: "aria-checked",
            vertical: false,
            fill,
            size,
        };
        self.choice(label, options, *chosen, how)
            .map(|i| *chosen = i)
            .is_some()
    }

    /// A row (or with `vertical` a column) of tabs. Whether another was picked.
    pub fn tabs(&mut self, label: &str, tabs: &[&str], chosen: &mut usize, vertical: bool) -> bool {
        let options: Vec<(&str, bool)> = tabs.iter().map(|t| (*t, false)).collect();
        let how = Choice {
            group: "tablist",
            item: "tab",
            chosen: "aria-selected",
            vertical,
            fill: false,
            size: 14.0,
        };
        self.choice(label, &options, *chosen, how)
            .map(|i| *chosen = i)
            .is_some()
    }

    /// A slider from `min` to `max` in steps of `step`: a real range in the mirror. Whether the value changed.
    pub fn slider(&mut self, label: &str, value: &mut f64, min: f64, max: f64, step: f64) -> bool {
        self.slider_in(label, value, [min, max, step], ACCENT)
    }

    /// `slider` filled in `fill` (`accent-color`).
    pub fn slider_in(
        &mut self,
        label: &str,
        value: &mut f64,
        [min, max, step]: [f64; 3],
        fill: Color,
    ) -> bool {
        const THUMB: f32 = 16.0;
        let own = key(("slider", label));
        let mut el = self
            .across(
                // (Chrome's range: a box as high as its thumb, 2 px of margin over and under it.)
                El::new()
                    .key(own)
                    .h(THUMB)
                    .margin(0.0, 2.0, 0.0, 2.0)
                    .min_w(60.0)
                    .fixed(),
            )
            .access(Kind::Range { min, max, step }, label)
            .class("slider")
            .sense(sense::CLICK | sense::HOVER | sense::FOCUS);
        if let Some(access) = &mut el.access {
            access.value = number(*value);
        }
        let share = (((*value - min) / (max - min).max(f64::MIN_POSITIVE)) as f32).clamp(0.0, 1.0);
        // (Placed by shares of the track, so nothing waits for a layout to say the slider's width: the thumb's
        // middle travels inside a box half a thumb in from each end.)
        let response = self.with(el, |b| {
            let line = |color| El::new().h(6.0).bg(color, 3.0);
            b.add(line(TRACK).absolute(Some(0.0), Some(5.0), Some(0.0), None));
            let travel =
                El::new().absolute(Some(THUMB / 2.0), Some(0.0), Some(THUMB / 2.0), Some(0.0));
            b.with(travel, |b| {
                b.add(
                    line(fill)
                        .absolute(Some(-THUMB / 2.0), Some(5.0), None, None)
                        .w(THUMB / 2.0 + 3.0),
                );
                let along = |el: El| el.style(|s| s.size.width = Dimension::percent(share));
                b.add(along(line(fill).absolute(Some(0.0), Some(5.0), None, None)));
                let thumb = El::new()
                    .absolute(None, Some(0.0), None, None)
                    .style(|s| s.inset.left = LengthPercentageAuto::percent(share))
                    .margin(-THUMB / 2.0, 0.0, 0.0, 0.0)
                    .size(THUMB, THUMB)
                    .look(
                        Look::fill(SURFACE, THUMB / 2.0)
                            .border(1.0, HAIRLINE)
                            .shadow(SHADOW_SM),
                    );
                b.add(thumb);
            });
        });
        let mut next = None;
        if let Some(told) = response
            .value
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
        {
            next = Some(told);
        } else if let (true, Some([left, _, width, _])) =
            (response.pressed || response.clicked, response.rect)
        {
            // (Held, or pressed and let go within a frame: where the pointer is.)
            let along = (self.pointer()[0] - left - THUMB / 2.0) / (width - THUMB).max(1.0);
            next = Some(min + f64::from(along.clamp(0.0, 1.0)) * (max - min));
        }
        let Some(mut next) = next else {
            return false;
        };
        if step > 0.0 {
            next = min + ((next - min) / step).round() * step;
        }
        let next = next.clamp(min, max);
        let changed = next != *value;
        if changed {
            *value = next;
            self.ui.acted = true;
        }
        changed
    }

    /// A one-line text field (`.input`): a real `<input>` in the mirror, which is the field while it has the
    /// focus (caret, selection, composition, paste). `value` follows what is typed.
    pub fn field(&mut self, field: Field, value: &mut String) -> Typed {
        let body = field.style.unwrap_or(if field.heading {
            Style::new(22.0, 700)
        } else {
            BODY
        });
        let height = if field.heading {
            44.0
        } else if field.bare {
            42.0
        } else {
            40.0
        };
        let own = key(("field", field.name));
        let id = self.id_of(own);
        let live = self.ui.focus == Some(id);
        // (A bare field is the text alone, in a box of the screen's own; a heading's surface and padding show only
        // under the pointer or while typed in.)
        let bare = field.bare || (field.heading && !live && !self.held(id).0);
        let pad = if bare { 0.0 } else { 12.0 };
        let (ascent, descent) = self.ui.text.ascent_descent(body.size);
        // (Where the browser puts the line of a field this high, so the text does not move at the hand-over.)
        let top = ((height - ascent - descent) / 2.0).round()
            - ((self.ui.text.line_height(body) - ascent - descent) / 2.0).floor();
        let (words, ink) = if value.is_empty() {
            (field.placeholder, TEXT_MUTED)
        } else {
            (value.as_str(), TEXT)
        };
        let mut el = self
            .across(El::text(words, body, ink).key(own).h(height).min_w(80.0))
            .pad_ltrb(pad, top, if field.bare { pad } else { 12.0 }, 0.0)
            .clip()
            .look(if bare {
                Look::NONE
            } else {
                Look::fill(SURFACE, RADIUS_MD).border(
                    if live { 2.0 } else { 1.0 },
                    if live { ACCENT } else { HAIRLINE },
                )
            })
            .access(
                Kind::Text {
                    size: body.size,
                    weight: body.weight,
                    color: 0x1d2230,
                    pad,
                    live,
                },
                field.name,
            )
            .sense(sense::FOCUS | if field.heading { sense::HOVER } else { 0 });
        if let Some(label) = &mut el.label {
            label.hidden = live;
        }
        if let Some(access) = &mut el.access {
            access.value.clone_from(value);
        }
        if !field.kind.is_empty() {
            el = el.attr("type", field.kind);
        }
        if !field.placeholder.is_empty() {
            el = el.attr("placeholder", field.placeholder);
        }
        if field.max > 0 {
            el = el.attr("maxlength", field.max.to_string());
        }
        if !field.class.is_empty() {
            el = el.class(field.class);
        }
        if field.autofocus {
            el = el.autofocus();
        }
        let response = self.add(el);
        let changed = response.value.is_some_and(|told| {
            let differs = told != *value;
            *value = told;
            differs
        });
        if response.cancelled {
            self.focus(None);
        }
        Typed {
            changed,
            submitted: response.submitted,
            cancelled: response.cancelled,
            focused: response.focused,
        }
    }

    /// A select: the chosen option and, open, the list of them under it; a real `<select>` in the mirror (the
    /// tools set it, the arrow keys step it). Whether another option was chosen.
    pub fn select(&mut self, label: &str, options: &[&str], chosen: &mut usize) -> bool {
        let own = key(("select", label));
        let id = self.id_of(own);
        let open = self.is_open(id);
        let mut el = El::row()
            .key(own)
            .gap(8.0)
            .h(40.0)
            .pad_xy(12.0, 0.0)
            .fixed()
            .look(theme::surface())
            .access(Kind::Select, label)
            .attr("options", options.join("\n"))
            .class("select")
            .sense(FOCUSABLE | sense::KEYS);
        if let Some(access) = &mut el.access {
            access.value = chosen.to_string();
        }
        let response = self.with(el, |b| {
            b.add(El::text(
                options.get(*chosen).copied().unwrap_or(""),
                BODY,
                TEXT,
            ));
            b.add(El::spacer());
            if let Some(chevron) = b.ui.drawings.named("kit.chevron") {
                b.add(El::icon(chevron, 16.0, TEXT_MUTED));
            }
        });
        let mut picked: Option<usize> = response.value.as_deref().and_then(|v| v.parse().ok());
        // ↑ and ↓ step the choice, Home and End go to its ends (the list need not be open).
        let last = options.len().saturating_sub(1);
        picked = picked.or(match response.key.as_deref() {
            Some("ArrowDown" | "ArrowRight") => Some((*chosen + 1).min(last)),
            Some("ArrowUp" | "ArrowLeft") => Some(chosen.saturating_sub(1)),
            Some("Home") => Some(0),
            Some("End") => Some(last),
            _ => None,
        });
        if response.clicked {
            self.set_open(id, !open);
        }
        if let (true, Some(anchor)) = (open, response.rect) {
            let list = El::column()
                .key(("list", own))
                .pad(4.0)
                .min_w(anchor[2])
                .max_h(280.0)
                .role("listbox")
                .named(label);
            let closed = self.popup(list, anchor, super::Side::Below, Some(id), |b| {
                b.scroll(El::column().key("options").max_h(272.0).w_full(), |b| {
                    for (i, words) in options.iter().enumerate() {
                        let id = b.id_of(i);
                        let (hovered, _) = b.held(id);
                        let item = El::text(words, BODY, if i == *chosen { ACCENT } else { TEXT })
                            .key(i)
                            .h(34.0)
                            .pad_ltrb(10.0, 7.0, 10.0, 0.0)
                            .bg(if hovered { HAIRLINE } else { CLEAR }, 8.0)
                            .access(Kind::Button, words)
                            .role("option")
                            .attr("aria-selected", (i == *chosen).to_string())
                            .sense(FOCUSABLE);
                        if b.add(item).clicked {
                            picked = Some(i);
                        }
                    }
                });
            });
            if closed || picked.is_some() {
                self.set_open(id, false);
            }
        }
        match picked.filter(|i| *i != *chosen && *i < options.len()) {
            Some(i) => {
                *chosen = i;
                self.ui.acted = true;
                true
            }
            None => false,
        }
    }

    /// A meter: how far along (0..1), in `color`; `text` says it in words (`aria-valuetext`). The fill follows
    /// its value over the theme's slow time.
    pub fn meter(&mut self, label: &str, value: f32, color: Color, text: &str) {
        let own = key(("meter", label));
        let percent = (value.clamp(0.0, 1.0) * 100.0).round();
        let el = self
            .across(El::new().key(own).h(8.0).min_w(40.0).fixed())
            .clip()
            .bg(HAIRLINE, RADIUS_PILL)
            .role("progressbar")
            .named(label)
            .attr("aria-valuemin", "0")
            .attr("aria-valuemax", "100")
            .attr("aria-valuenow", number(f64::from(percent)))
            .attr("aria-valuetext", text);
        self.with(el, |b| {
            let shown = b.tween("fill", value.clamp(0.0, 1.0), SLOW);
            let fill = El::new()
                .h_full()
                .style(|s| s.size.width = Dimension::percent(shown))
                .bg(color, RADIUS_PILL);
            b.add(fill);
        });
    }

    /// Something is being worked on: a spinner, what it is, and a bar: how far it got when
    /// that is known (`progress` 0..1), else a sweep.
    pub fn busy(&mut self, label: &str, progress: Option<f32>) {
        let percent = progress.map(|p| (p.clamp(0.0, 1.0) * 100.0).round());
        let reduced = self.ui.reduced_motion;
        let el = El::column()
            .key(("busy", label))
            .gap(6.0)
            .w(220.0)
            .fixed()
            .role("status")
            .attr("aria-live", "polite");
        self.with(el, |b| {
            b.with(El::row().gap(8.0), |b| {
                b.spinner(14.0);
                if !label.is_empty() {
                    b.add(El::text(label, SMALL, TEXT_MUTED).cut().grow());
                }
                if let Some(percent) = percent {
                    b.add(El::text(&format!("{percent} %"), Style::new(12.0, 600), TEXT).tabular());
                }
            });
            let mut bar = El::new()
                .h(4.0)
                .w_full()
                .clip()
                .bg(HAIRLINE, RADIUS_PILL)
                .role("progressbar")
                .named(if label.is_empty() { "Working" } else { label })
                .attr("aria-valuemin", "0")
                .attr("aria-valuemax", "100");
            if let Some(percent) = percent {
                bar = bar.attr("aria-valuenow", number(f64::from(percent)));
            }
            b.with(bar, |b| {
                let fill = El::new().h_full().bg(ACCENT, RADIUS_PILL);
                b.add(match percent {
                    Some(percent) => {
                        fill.style(|s| s.size.width = Dimension::percent(percent / 100.0))
                    }
                    // Reduced motion: no sweep (stopped, it would read as a bar part way along): the bar breathes.
                    None if reduced => fill.w_full().motion(Motion::Pulse {
                        period: 3200.0,
                        from: 0.25,
                        to: 0.7,
                    }),
                    None => fill
                        .style(|s| s.size.width = Dimension::percent(0.35))
                        .motion(Motion::Slide {
                            period: 1100.0,
                            from: -1.0,
                            to: 2.9,
                        }),
                });
            });
        });
    }

    /// A small pill of text (a count, "Next load").
    pub fn badge(&mut self, words: &str, ink: Color, fill: Color) -> Response {
        let badge = El::text(words, Style::new(11.0, 650), ink)
            .pad_xy(8.0, 3.0)
            .bg(fill, RADIUS_PILL);
        self.add(badge)
    }

    /// A small chip of words (`.chip`) with an icon before them.
    pub fn chip(&mut self, words: &str, icon: Option<&str>, ink: Color, fill: Color) {
        let el = El::row()
            .gap(4.0)
            .pad_xy(7.0, 2.0)
            .fixed()
            .align(AlignItems::CENTER)
            .bg(fill, RADIUS_PILL);
        self.with(el, |b| {
            if let Some(icon) = icon.filter(|i| !i.is_empty()) {
                b.icon(icon, 11.0, ink);
            }
            b.add(El::text(words, Style::new(11.0, 600), ink));
        });
    }

    /// A key of the keyboard, named on its cap ("Esc", "W").
    pub fn keycap(&mut self, cap: &str) -> Response {
        self.add(
            El::text(cap, Style::new(10.5, 700), TEXT_STRONG)
                .pad_xy(6.0, 2.0)
                .look(Look::fill(SURFACE, 6.0).border(1.0, HAIRLINE)),
        )
    }

    /// A hairline across.
    pub fn divider(&mut self) {
        self.add(El::new().h(1.0).w_full().fixed().bg(HAIRLINE, 0.0));
    }

    /// A hairline up, `height` tall, between the groups of a row; `margin` left, top, right, bottom.
    pub fn vdivider(&mut self, key: impl std::hash::Hash, height: f32, margin: [f32; 4]) {
        let [left, top, right, bottom] = margin;
        self.add(
            El::new()
                .key(key)
                .size(1.0, height)
                .fixed()
                .bg(HAIRLINE, 0.0)
                .margin(left, top, right, bottom),
        );
    }

    /// The painter's image `id` at `width` × `height` with corners of `radius` (a portrait: half its size);
    /// `alt` names it (empty: decoration).
    pub fn image(&mut self, id: u32, width: f32, height: f32, radius: f32, alt: &str) -> Response {
        let mut el = El::new().size(width, height).fixed();
        el.look = Look {
            paint: Paint::Image {
                id,
                uv: [0.0, 0.0, 1.0, 1.0],
            },
            color: [1.0; 4],
            radius,
            ..Look::NONE
        };
        if !alt.is_empty() {
            el = el.role("img").named(alt);
        }
        self.add(el)
    }

    /// The id of the element a widget of this module makes for `label` (to anchor a popup to it, to focus it).
    pub fn widget_id(&self, kind: &str, label: &str) -> Id {
        self.id_of(key((kind, label)))
    }
}

#[cfg(test)]
mod tests {
    use super::rove;

    #[test]
    fn arrow_keys_step_round_and_pass_over_what_is_disabled() {
        let all = [true; 4];
        assert_eq!(rove("ArrowRight", 0, &all), Some(1));
        assert_eq!(rove("ArrowDown", 3, &all), Some(0));
        assert_eq!(rove("ArrowLeft", 0, &all), Some(3));
        assert_eq!(rove("ArrowUp", 2, &all), Some(1));
        assert_eq!(rove("Home", 2, &all), Some(0));
        assert_eq!(rove("End", 2, &all), Some(3));
        assert_eq!(rove("a", 2, &all), None);
        // The second and the last are disabled.
        let some = [true, false, true, false];
        assert_eq!(rove("ArrowRight", 0, &some), Some(2));
        assert_eq!(rove("ArrowRight", 2, &some), Some(0));
        assert_eq!(rove("ArrowLeft", 0, &some), Some(2));
        assert_eq!(rove("End", 0, &some), Some(2));
        // Nowhere else to go: stays.
        assert_eq!(rove("ArrowRight", 0, &[true, false]), None);
        assert_eq!(rove("ArrowRight", 0, &[]), None);
    }
}
