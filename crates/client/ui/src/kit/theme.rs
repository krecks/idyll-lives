//! The theme: colours, radii, shadows, times and the type the kit's widgets are
//! set in. Change the look of the whole interface here.

use crate::layout::{Look, Paint, Shadow};
use crate::paint::{Color, rgb};
use crate::text::Style;

pub const TEXT: Color = rgb(0x1d2230, 1.0);
pub const TEXT_STRONG: Color = rgb(0x121826, 1.0);
/// Secondary text; dark enough to read on glass over a busy scene (at least 4.5:1 on `GLASS`).
pub const TEXT_MUTED: Color = rgb(0x5a6274, 1.0);
pub const TEXT_INVERSE: Color = [1.0; 4];
pub const ACCENT: Color = rgb(0x5b7cfa, 1.0);
pub const ACCENT_SOFT: Color = rgb(0x5b7cfa, 0.14);
/// Build / Construct mode accent.
pub const BUILD: Color = rgb(0xc9772b, 1.0);
pub const BUILD_SOFT: Color = rgb(0xc9772b, 0.14);
/// Land shaping accent.
pub const LAND: Color = rgb(0x3f8f5a, 1.0);
pub const GOOD: Color = rgb(0x4fbf85, 1.0);
pub const WARN: Color = rgb(0xf0b54a, 1.0);
pub const BAD: Color = rgb(0xec6a5c, 1.0);

pub const GLASS: Color = [1.0, 1.0, 1.0, 0.72];
pub const GLASS_STRONG: Color = [1.0, 1.0, 1.0, 0.88];
pub const GLASS_BORDER: Color = [1.0, 1.0, 1.0, 0.78];
/// Panels that sit directly on the scene: denser than HUD glass so text stays readable.
pub const GLASS_MENU: Color = rgb(0xfafbfd, 0.8);
pub const GLASS_MENU_BORDER: Color = [1.0, 1.0, 1.0, 0.85];
/// The title screen's panel (dark, cinematic).
pub const GLASS_DARK: Color = rgb(0x0e121a, 0.5);
pub const GLASS_DARK_BORDER: Color = [1.0, 1.0, 1.0, 0.14];
pub const HAIRLINE: Color = rgb(0x1d2230, 0.08);
pub const SURFACE: Color = [1.0; 4];
pub const SURFACE_MUTED: Color = rgb(0xf4f5f8, 1.0);
/// The scrim under a dialog.
pub const BACKDROP: Color = rgb(0x141824, 0.38);
/// A switch that is off.
pub const TRACK: Color = rgb(0x1d2230, 0.16);
pub const CLEAR: Color = [0.0; 4];

pub const RADIUS_SM: f32 = 10.0;
pub const RADIUS_MD: f32 = 14.0;
pub const RADIUS_LG: f32 = 20.0;
pub const RADIUS_PILL: f32 = 999.0;

/// CSS `0 2px 8px` at 8 %, `0 10px 30px` at 14 %, the menus' `0 18px 50px` at 24 % and a dialog's `0 30px 80px`
/// at 30 % (a CSS blur is the whole soft edge; ours is half of it).
pub const SHADOW_SM: Shadow = Shadow {
    blur: 4.0,
    drop: 2.0,
    alpha: 0.08,
};
pub const SHADOW_MD: Shadow = Shadow {
    blur: 15.0,
    drop: 10.0,
    alpha: 0.14,
};
pub const SHADOW_MENU: Shadow = Shadow {
    blur: 25.0,
    drop: 18.0,
    alpha: 0.24,
};
pub const SHADOW_DIALOG: Shadow = Shadow {
    blur: 40.0,
    drop: 30.0,
    alpha: 0.3,
};

pub const GAP: f32 = 12.0;
pub const EDGE: f32 = 16.0;

/// Transitions: hover and press, panels, a screen's leaving (ms). The curve is `ease`.
pub const FAST: f32 = 140.0;
pub const SLOW: f32 = 320.0;
pub const LEAVE: f32 = 420.0;

/// The theme's curve, `cubic-bezier(0.22, 1, 0.36, 1)`: `t` in 0..1 to how far along.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = (0.22, 1.0, 0.36, 1.0);
    let bezier = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    // (The curve's parameter at this time, by halving: 14 steps are finer than a frame.)
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..14 {
        let mid = (low + high) / 2.0;
        if bezier(x1, x2, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    bezier(y1, y2, (low + high) / 2.0)
}

/// `a` to `b` by `t`.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// Body text (14 px, 400), small text, the eyebrow over a group, a panel's title, a dialog's.
pub const BODY: Style = Style::new(14.0, 400);
pub const STRONG: Style = Style::new(14.0, 600);
pub const SMALL: Style = Style::new(12.0, 400);
pub const EYEBROW: Style = Style::new(11.0, 650);
pub const TITLE: Style = Style::new(16.0, 650);
pub const HEADING: Style = Style::new(20.0, 700);

/// A frosted panel as `.glass`: the HUD's surfaces.
pub const fn glass() -> Look {
    Look {
        paint: Paint::Glass,
        color: GLASS,
        radius: RADIUS_LG,
        border: 1.0,
        border_color: GLASS_BORDER,
        shadow: SHADOW_MD,
    }
}

/// A panel that floats on the scene, as `.menu-glass`.
pub const fn glass_menu() -> Look {
    Look {
        paint: Paint::Glass,
        color: GLASS_MENU,
        radius: RADIUS_LG,
        border: 1.0,
        border_color: GLASS_MENU_BORDER,
        shadow: SHADOW_MENU,
    }
}

/// The title screen's dark panel.
pub const fn glass_dark() -> Look {
    Look {
        paint: Paint::Glass,
        color: GLASS_DARK,
        radius: RADIUS_LG,
        border: 1.0,
        border_color: GLASS_DARK_BORDER,
        shadow: SHADOW_MENU,
    }
}

/// A white card with a hairline.
pub const fn surface() -> Look {
    Look::fill(SURFACE, RADIUS_MD)
        .border(1.0, HAIRLINE)
        .shadow(SHADOW_SM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_the_themes() {
        // Values of cubic-bezier(0.22, 1, 0.36, 1) (the same curve solved by Newton's method to 1e-9).
        for (t, y) in [
            (0.0, 0.0),
            (0.1, 0.401_097),
            (0.25, 0.764_865),
            (0.5, 0.961_383),
            (1.0, 1.0),
        ] {
            assert!((ease(t) - y).abs() < 2e-3, "{t}: {} {y}", ease(t));
        }
        assert_eq!(
            mix([0.0; 4], [1.0, 0.5, 0.0, 1.0], 0.5),
            [0.5, 0.25, 0.0, 0.5]
        );
    }
}
