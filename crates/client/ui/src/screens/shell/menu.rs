//! The main menu (`MainMenu.svelte`) over its backdrop (`MenuBackdrop.svelte`): a golden-hour landscape, and over
//! it the picture of the last world made where there is one.

use super::{Ask, Overlay, Shell};
use crate::a11y::Kind;
use crate::kit::path::Drawing;
use crate::kit::theme::*;
use crate::kit::{Build, El, MenuItem, Move};
use crate::layout::taffy::{AlignItems, JustifyContent};
use crate::layout::{Look, Paint, Shadow};
use crate::paint::{Color, rgb};
use crate::text::Style;
use client_logic::format::clock;

/// The painter's images of the backdrop: the sky (with its sun and clouds), the hills, the haze and vignette over
/// them.
pub const BACKDROP: [u32; 3] = [2, 3, 4];
const LIGHT: Color = rgb(0xf6f2ea, 1.0);
/// The hills' share of the canvas' height, from the bottom.
const LAND: f32 = 0.62;

/// `stops` (place 0 to 1, colour) at `t`.
fn at(stops: &[(f32, [f32; 4])], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    for pair in stops.windows(2) {
        let ((a, ca), (b, cb)) = (pair[0], pair[1]);
        if t <= b {
            let k = if b > a { (t - a) / (b - a) } else { 0.0 };
            return std::array::from_fn(|i| ca[i] + (cb[i] - ca[i]) * k);
        }
    }
    stops[stops.len() - 1].1
}

/// `c` over `under` (straight alpha, the result's alpha too).
fn over(under: [f32; 4], c: [f32; 4]) -> [f32; 4] {
    let a = c[3] + under[3] * (1.0 - c[3]);
    if a <= 0.0 {
        return [0.0; 4];
    }
    let mix = |i: usize| (c[i] * c[3] + under[i] * under[3] * (1.0 - c[3])) / a;
    [mix(0), mix(1), mix(2), a]
}

/// Pixels as the painter takes them: RGBA, colour times alpha.
fn rgba(px: &[[f32; 4]]) -> Vec<u8> {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    px.iter()
        .flat_map(|c| {
            [
                byte(c[0] * c[3]),
                byte(c[1] * c[3]),
                byte(c[2] * c[3]),
                byte(c[3]),
            ]
        })
        .collect()
}

/// The backdrop (`MenuBackdrop.svelte`) for a canvas of `width` × `height`, drawn once: the sky, its sun and clouds
/// and the haze with the vignette are soft gradients, so small pictures stretched over the canvas show them; the
/// hills' edges are drawn at the canvas' own width. Each: its image id, size and pixels.
pub fn backdrop_images(width: u32, height: u32) -> Vec<(u32, u32, u32, Vec<u8>)> {
    let (cw, ch) = (width.max(1) as f32, height.max(1) as f32);
    // The soft layers: 320 pixels across, the canvas' shape.
    let (w, h) = (320u32, ((320.0 * ch / cw).round() as u32).clamp(32, 640));
    let (fw, fh) = (w as f32, h as f32);
    let scale = fw / cw;
    let vmax = cw.max(ch) * scale;
    let hex = |c: u32, a: f32| rgb(c, a);
    let sky: Vec<(f32, [f32; 4])> = [
        (0.0, 0x3e5f8e),
        (0.28, 0x6f92bf),
        (0.52, 0xb4c2cf),
        (0.66, 0xe9cfae),
        (0.74, 0xf1c39a),
        (1.0, 0xc9b8a0),
    ]
    .iter()
    .map(|(t, c)| (*t, hex(*c, 1.0)))
    .collect();
    let sun: [(f32, [f32; 4]); 4] = [
        (0.0, [1.0, 244.0 / 255.0, 220.0 / 255.0, 0.95]),
        (0.06, [1.0, 220.0 / 255.0, 170.0 / 255.0, 0.55]),
        (0.22, [1.0, 205.0 / 255.0, 150.0 / 255.0, 0.22]),
        (0.6, [1.0, 200.0 / 255.0, 150.0 / 255.0, 0.0]),
    ];
    // The clouds (`.c1` to `.c3` in a box 140 % wide from -20 %, 60 % high): middle, half size, colour; blurred by
    // 28 CSS pixels.
    let blur = 28.0 * scale;
    let cloud = |left: f32, top: f32, vw: f32, vh: f32, c: [f32; 4]| {
        let (bw, bh) = (1.4 * fw, 0.6 * fh);
        let (cw2, ch2) = (vw * fw / 2.0, vh * fh / 2.0);
        ([-0.2 * fw + left * bw + cw2, top * bh + ch2], [cw2, ch2], c)
    };
    let clouds = [
        cloud(
            0.10,
            0.18,
            0.42,
            0.07,
            [1.0, 246.0 / 255.0, 236.0 / 255.0, 0.5],
        ),
        cloud(
            0.52,
            0.30,
            0.30,
            0.05,
            [1.0, 236.0 / 255.0, 214.0 / 255.0, 0.45],
        ),
        cloud(
            0.70,
            0.10,
            0.24,
            0.04,
            [240.0 / 255.0, 244.0 / 255.0, 250.0 / 255.0, 0.4],
        ),
    ];
    let mut sky_px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut c = at(&sky, py / fh);
            let d = ((px - 0.66 * fw).powi(2) + (py - 0.58 * fh).powi(2)).sqrt() / (0.35 * vmax);
            c = over(c, at(&sun, d));
            for (middle, half, colour) in &clouds {
                // (An ellipse blurred: full inside, fading over the blur past its edge.)
                let dx = (px - middle[0]) / half[0];
                let dy = (py - middle[1]) / half[1];
                let r = (dx * dx + dy * dy).sqrt();
                let edge = blur / half[0].min(half[1]).max(1.0);
                let a = (1.0 - ((r - 1.0 + edge) / (2.0 * edge)).clamp(0.0, 1.0)) * colour[3];
                c = over(c, [colour[0], colour[1], colour[2], a]);
            }
            sky_px.push(c);
        }
    }
    // The haze over the lower 60 %, the vignette (an ellipse at 60 %, 45 % to the farthest corner: clear to 55 %,
    // 35 % black at its edge).
    let haze_c = [241.0 / 255.0, 214.0 / 255.0, 180.0 / 255.0];
    let haze = [
        (0.0, [haze_c[0], haze_c[1], haze_c[2], 0.0]),
        (0.3, [haze_c[0], haze_c[1], haze_c[2], 0.28]),
        (0.6, [haze_c[0], haze_c[1], haze_c[2], 0.0]),
        (1.0, [haze_c[0], haze_c[1], haze_c[2], 0.0]),
    ];
    let (rx, ry) = (
        0.6 * fw * std::f32::consts::SQRT_2,
        0.55 * fh * std::f32::consts::SQRT_2,
    );
    let mut veil = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut c = [0.0; 4];
            if py > 0.4 * fh {
                c = over(c, at(&haze, (py - 0.4 * fh) / (0.6 * fh)));
            }
            let r = (((px - 0.6 * fw) / rx).powi(2) + ((py - 0.45 * fh) / ry).powi(2)).sqrt();
            c = over(
                c,
                [0.0, 0.0, 0.0, ((r - 0.55) / 0.45).clamp(0.0, 1.0) * 0.35],
            );
            veil.push(c);
        }
    }
    // The hills: the SVG (1600 × 600, stretched) at the canvas' width, far to near, each a gradient down its box.
    let lw = width.clamp(1, 2560);
    let lh = ((ch * LAND) * lw as f32 / cw).round().max(1.0) as u32;
    let natural = (lw as f32 * 600.0 / 1600.0).round().max(1.0) as u32;
    let hills: [(&str, u32, u32); 3] = [
        (
            "M0 300 C120 270 220 250 340 262 C470 276 560 228 690 236 C820 244 900 282 1030 270 C1170 256 1260 222 1390 236 C1480 246 1550 262 1600 258 L1600 600 L0 600 Z",
            0x9aa6b4,
            0xb9b6ae,
        ),
        (
            "M0 372 C160 340 280 330 420 350 C560 370 640 336 780 330 C920 324 1020 360 1160 352 C1300 344 1420 318 1600 330 L1600 600 L0 600 Z",
            0x6c7f5e,
            0x7d8862,
        ),
        (
            "M0 452 C180 420 340 432 500 448 C660 464 780 430 960 424 C1140 418 1260 446 1420 440 C1500 437 1560 430 1600 428 L1600 600 L0 600 Z",
            0x4b6236,
            0x2c3b22,
        ),
    ];
    let mut land = vec![[0.0f32; 4]; (lw * lh) as usize];
    for (d, from, to) in hills {
        let mut drawing = Drawing::new([0.0, 0.0, 1600.0, 600.0]);
        drawing.fill(d, [1.0; 4], false);
        let mask = drawing.mask(lw, natural);
        // (`objectBoundingBox`: the gradient from the path's top to the bottom.)
        let first = (0..natural)
            .find(|y| (0..lw).any(|x| mask[(y * lw + x) as usize] > 0))
            .unwrap_or(0);
        let (a, b) = (hex(from, 1.0), hex(to, 1.0));
        for y in 0..lh {
            // (Stretched: the row of the natural picture this one shows, between two rows.)
            let sy = (y as f32 + 0.5) * natural as f32 / lh as f32 - 0.5;
            let (r0, k) = (sy.floor().max(0.0) as u32, sy - sy.floor());
            let r1 = (r0 + 1).min(natural - 1);
            let t = ((sy - first as f32) / (natural - first).max(1) as f32).clamp(0.0, 1.0);
            let colour: [f32; 3] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
            for x in 0..lw {
                let m = |r: u32| f32::from(mask[(r * lw + x) as usize]) / 255.0;
                let cover = m(r0) * (1.0 - k) + m(r1) * k;
                let p = &mut land[(y * lw + x) as usize];
                *p = over(*p, [colour[0], colour[1], colour[2], cover]);
            }
        }
    }
    vec![
        (BACKDROP[0], w, h, rgba(&sky_px)),
        (BACKDROP[1], lw, lh, rgba(&land)),
        (BACKDROP[2], w, h, rgba(&veil)),
    ]
}

/// The backdrop: the landscape, the picture of the last world made over it (as the town looked: the left is cut
/// first on a narrower screen), the left darkened behind the panel.
pub fn backdrop(b: &mut Build, s: &Shell) {
    let canvas = b.canvas();
    let image = |id: u32| Look {
        paint: Paint::Image {
            id,
            uv: [0.0, 0.0, 1.0, 1.0],
        },
        color: [1.0; 4],
        ..Look::NONE
    };
    let mut el = El::new().key("backdrop").cover().class("backdrop");
    el = if s.backdrop {
        el.look(image(BACKDROP[0]))
    } else {
        el.bg(rgb(0xc9b8a0, 1.0), 0.0)
    };
    b.with(el, |b| {
        if s.backdrop {
            let land = El::new()
                .key("land")
                .absolute(Some(0.0), None, Some(0.0), Some(0.0))
                .h(canvas[1] * LAND)
                .look(image(BACKDROP[1]));
            b.add(land);
            b.add(El::new().key("veil").cover().look(image(BACKDROP[2])));
        }
        if let Some((id, w, h)) = s.still {
            // `object-fit: cover` at 70 % across, 50 % down.
            let (cw, ch) = (canvas[0].max(1.0), canvas[1].max(1.0));
            let scale = (cw / w).max(ch / h);
            let (sw, sh) = (cw / scale / w, ch / scale / h);
            let (u0, v0) = ((1.0 - sw) * 0.7, (1.0 - sh) * 0.5);
            let mut still = El::new()
                .key("still")
                .cover()
                .class("still loaded")
                .enter(Move::FADE.over(400.0));
            still.look = Look {
                paint: Paint::Image {
                    id,
                    uv: [u0, v0, u0 + sw, v0 + sh],
                },
                color: [1.0; 4],
                ..Look::NONE
            };
            b.add(still);
        }
    });
}

pub(super) fn menu(b: &mut Build, s: &mut Shell) {
    backdrop(b, s);
    let canvas = b.canvas();
    // The scrim: the left of the scene darkened behind the panel, and the bottom edge.
    let mut scrim = El::new().key("scrim").cover().through();
    scrim.look = Look {
        paint: Paint::Linear {
            to: rgb(0x080b12, 0.0),
            angle: 90.0,
        },
        color: rgb(0x080b12, 0.58),
        ..Look::NONE
    };
    b.add(scrim);
    let root = El::row()
        .key("menu")
        .cover()
        .class("menu")
        .align(AlignItems::CENTER);
    b.with(root, |b| {
        let width = (canvas[0] * 0.36).clamp(360.0, 420.0);
        let mut panel = El::column()
            .key("panel")
            .w(width)
            .margin((canvas[0] * 0.05).max(32.0), 0.0, 0.0, 0.0)
            .pad_ltrb(32.0, 40.0, 32.0, 26.0)
            .gap(24.0)
            .enter(Move {
                opacity: 0.0,
                shift: [0.0, 14.0],
                ms: 700.0,
                delay: 0.0,
            });
        panel.look = Look {
            paint: Paint::Glass,
            color: rgb(0x161b26, 0.66),
            radius: 28.0,
            border: 1.0,
            border_color: GLASS_DARK_BORDER,
            shadow: Shadow {
                blur: 100.0,
                drop: 40.0,
                alpha: 0.4,
            },
        };
        b.with(panel, |b| {
            b.with(El::column().pad_xy(6.0, 0.0).gap(8.0), |b| {
                b.add(
                    El::text("Idyll Lives", Style::new(44.0, 750), LIGHT)
                        .leading(1.0)
                        .access(Kind::Box, "Idyll Lives")
                        .role("heading")
                        .attr("aria-level", "1"),
                );
                b.add(El::text(
                    "A little life, simulated in your browser.",
                    Style::new(15.0, 500),
                    rgb(0xf6f2ea, 0.78),
                ));
            });
            nav(b, s);
            b.with(
                El::row()
                    .gap(10.0)
                    .pad_xy(6.0, 0.0)
                    .align(AlignItems::CENTER),
                |b| {
                    let ink = rgb(0xf6f2ea, 0.6);
                    b.add(El::text(&format!("v{}", super::APP_VERSION), SMALL, ink));
                    b.add(El::new().size(4.0, 4.0).bg(ink, 2.0));
                    b.add(El::text(s.api, SMALL, ink));
                },
            );
        });
    });
    if !s.still_name.is_empty() {
        postcard(b, &s.still_name);
    }
}

fn nav(b: &mut Build, s: &mut Shell) {
    let icon = |b: &Build, name: &str| b.ui.drawings.named(name);
    b.with(El::column().key("nav").gap(4.0).role("navigation"), |b| {
        let mut entries = Vec::new();
        if let Some(latest) = s.latest.clone() {
            let r = continue_button(b, s, &latest);
            if r.clicked {
                s.asks.push(Ask::Open(latest.id.clone()));
            }
            entries.push((r, true));
        }
        let plus = icon(b, "icon.ui.plus");
        let first = s.latest.is_none();
        // shortcut: New game is P4's (U-07): shown, not to be picked, until its five steps are in (the app's
        // `?newgame` starts one as the steps open).
        let r = b.menu_item(MenuItem {
            label: "New game",
            icon: plus,
            variant: 0,
            arrow: first,
            disabled: !s.new_game,
            index: 1,
            ..MenuItem::default()
        });
        if r.clicked && s.new_game {
            s.asks.push(Ask::NewGame);
        }
        entries.push((r, s.new_game));
        let count = s.saves.as_ref().map_or(0, Vec::len);
        let badge = if count > 0 {
            count.to_string()
        } else {
            String::new()
        };
        let r = b.menu_item(MenuItem {
            label: "Load game",
            icon: icon(b, "icon.ui.load"),
            badge: &badge,
            index: 2,
            ..MenuItem::default()
        });
        if r.clicked {
            s.overlay = Some(Overlay::Load);
        }
        entries.push((r, true));
        let r = b.menu_item(MenuItem {
            label: "Settings",
            icon: icon(b, "icon.ui.settings"),
            index: 3,
            ..MenuItem::default()
        });
        if r.clicked {
            s.overlay = Some(Overlay::Settings);
            s.graphics_at_open = None;
        }
        entries.push((r, true));
        let r = b.menu_item(MenuItem {
            label: "Credits",
            icon: icon(b, "icon.ui.info"),
            variant: 2,
            index: 4,
            ..MenuItem::default()
        });
        if r.clicked {
            s.overlay = Some(Overlay::Credits);
        }
        entries.push((r, true));
        b.menu_keys(&entries);
    });
}

/// Continue: the newest playable save's picture, household, clock and when it was saved.
fn continue_button(
    b: &mut Build,
    s: &Shell,
    latest: &client_base::saves_rules::SaveMeta,
) -> crate::kit::Response {
    let id = b.id_of("continue");
    let (hovered, _) = b.held(id);
    let lit = hovered || b.ui.focus == Some(id);
    let over = b.tween_of(id, "over", f32::from(u8::from(lit)), FAST);
    let el = El::row()
        .key("continue")
        .gap(14.0)
        .pad_ltrb(10.0, 10.0, 18.0, 10.0)
        .margin(0.0, 0.0, 0.0, 8.0)
        .align(AlignItems::CENTER)
        .look(Look {
            paint: Paint::Linear {
                to: rgb(0xeef1f6, 1.0),
                angle: 180.0,
            },
            color: [1.0; 4],
            radius: 18.0,
            shadow: Shadow {
                blur: 36.0 + 8.0 * over,
                drop: 14.0 + 4.0 * over,
                alpha: 0.32 + 0.06 * over,
            },
            ..Look::NONE
        })
        .shift(0.0, -over)
        .access(Kind::Button, "Continue")
        .class("continue")
        .clickable()
        .sense(crate::kit::widgets::FOCUSABLE | crate::layout::sense::KEYS)
        .enter(Move {
            opacity: 0.0,
            shift: [0.0, 14.0],
            ms: 600.0,
            delay: 0.0,
        });
    let meta = format!(
        "{} · Day {}, {}",
        latest.household,
        latest.day,
        clock(latest.minute, s.settings.clock24h)
    );
    let when = format!("Saved {}", super::ago(s, latest.saved_at));
    let thumb = s.thumbs.get(&latest.id).copied().filter(|t| t.0 != 0);
    b.with(el, |b| {
        let mut picture = El::new().size(92.0, 58.0).fixed();
        picture.look = match thumb {
            Some((image, _, _)) => Look {
                paint: Paint::Image {
                    id: image,
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
                color: [1.0; 4],
                radius: 12.0,
                ..Look::NONE
            },
            None => Look {
                paint: Paint::Linear {
                    to: rgb(0xe7c9a3, 1.0),
                    angle: 160.0,
                },
                color: rgb(0x9cc1e6, 1.0),
                radius: 12.0,
                ..Look::NONE
            },
        };
        b.add(picture);
        b.with(El::column().grow().gap(2.0).min_w(0.0), |b| {
            b.add(El::text("Continue", Style::new(19.0, 750), TEXT_STRONG));
            b.add(El::text(&meta, Style::new(13.0, 600), rgb(0x3b4254, 1.0)).cut());
            b.add(El::text(&when, SMALL, TEXT_MUTED).cut());
        });
        if let Some(arrow) = b.ui.drawings.named("kit.arrow") {
            b.add(El::icon(arrow, 20.0, TEXT_STRONG).shift(3.0 * over, 0.0));
        }
    })
}

/// "Now showing": the town behind the menu, like a postcard's caption.
fn postcard(b: &mut Build, name: &str) {
    let canvas = b.canvas();
    let mut card = El::row()
        .key("postcard")
        .gap(12.0)
        .pad_ltrb(12.0, 10.0, 18.0, 10.0)
        .align(AlignItems::CENTER)
        .absolute(None, None, Some((canvas[0] * 0.03).max(28.0)), Some(32.0))
        .enter(Move {
            opacity: 0.0,
            shift: [0.0, 14.0],
            ms: 900.0,
            delay: 300.0,
        });
    card.look = Look {
        paint: Paint::Glass,
        color: rgb(0x0e121a, 0.4),
        radius: RADIUS_PILL,
        border: 1.0,
        border_color: GLASS_DARK_BORDER,
        ..Look::NONE
    };
    b.with(card, |b| {
        let mut sun = El::new().size(26.0, 26.0).fixed();
        sun.look = Look {
            paint: Paint::Radial {
                to: rgb(0xffaa50, 0.0),
            },
            color: rgb(0xfff3cf, 1.0),
            radius: 13.0,
            ..Look::NONE
        };
        b.add(sun);
        b.with(El::column().justify(JustifyContent::CENTER), |b| {
            b.add(El::text(name, Style::new(14.0, 700), LIGHT).leading(1.2));
            b.add(El::text("Golden hour", SMALL, rgb(0xf6f2ea, 0.72)).leading(1.2));
        });
    });
}
