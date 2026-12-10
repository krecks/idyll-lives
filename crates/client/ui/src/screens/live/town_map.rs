//! The town map: who lives where, who is home, and visiting. It pans (drag) and zooms (the
//! wheel, + and −: 1 to 12 times), north up (`client_logic::map_view`); its names the same size on screen at any
//! zoom. "Look here" (or a double click) takes the camera to the lot or point picked; the lots take the keyboard
//! (Tab to one, Enter picks it, Enter again looks there).
//!
//! The land (zones, greens, roads, the lots and houses) is one picture drawn on the CPU (`Drawing::pixels`) for the
//! view in the frame, again only once the view has settled for `SETTLE_MS`; while it pans or zooms the last picture
//! is moved and scaled to the new view (its part of the image). The lots' buttons, the names, the residents' dots,
//! the camera's and the target's rings are the interface's own quads over it. The dots are asked for twice a second,
//! the camera marker moves only past 0.25 m (`Counts`).

use super::{CAMERA_STEP, Counts, DOTS_MS, Dot, Hud, View, face, tool};
use crate::a11y::Kind;
use crate::kit::path::{Drawing, Ink, Shape};
use crate::kit::theme::*;
use crate::kit::{Build, Button, El};
use crate::layout::taffy::AlignItems;
use crate::layout::{Look, Paint, sense};
use crate::paint::{Color, rgb};
use crate::text::Style;
use client_base::protocol_town::{LotsAndFlats, PlotKind, RoadKind, ZoneKind, lot_of};
use client_logic::game_state::Game;
use client_logic::map_view::{
    Box as MapBox, MapLabel, MapView, layout_labels, map_scale, map_to_screen, screen_to_map,
};
use client_logic::place::{flats_in, lot_title, plot_info, way_text};

/// The painter's image the map's land is drawn into (the shell's thumbnails start at 100).
pub const MAP_IMAGE: u32 = 90;
/// The margin round the town (m), the same on every side.
const MARGIN: f64 = 6.0;
/// The land is drawn again once the view has stood this long (ms).
const SETTLE_MS: f64 = 150.0;

/// The map's own state: its view, what is picked, the dots and the camera, the picture of its land.
#[derive(Default)]
pub struct MapState {
    zoom: f64,
    mid: Option<[f64; 2]>,
    picked: Option<f64>,
    target: Option<[f64; 2]>,
    wide: bool,
    pub(super) query: String,
    /// A drag under way: the view's middle as it began.
    drag_from: Option<[f64; 2]>,
    dots: Vec<Dot>,
    dots_at: f64,
    camera: Option<[f64; 2]>,
    /// The frame's size (px), from the last layout.
    frame: [f32; 2],
    /// The view the image shows, and the one asked for (with when it was last changed).
    drawn: Option<MapView>,
    asked: Option<(MapView, f64)>,
    /// The land to draw (the app takes it: `MapState::land`).
    land: Option<(Drawing, u32, u32, MapView)>,
    /// The world the picture is of (its plots' count and the world's size): a new one is drawn afresh.
    world: (usize, f64, f64),
}

impl MapState {
    pub(super) fn tick(&mut self, v: &View, counts: &mut Counts) -> bool {
        if !v.game.live.town_open {
            self.camera = None;
            self.dots.clear();
            self.dots_at = 0.0;
            return false;
        }
        let [x, z] = v.picture.target;
        match self.camera {
            Some([cx, cz]) if (x - cx).abs() <= CAMERA_STEP && (z - cz).abs() <= CAMERA_STEP => {
                counts.camera_still += 1;
                false
            }
            _ => {
                counts.camera_moves += 1;
                self.camera = Some([x, z]);
                true
            }
        }
    }

    pub(super) fn dots_due(&self, now: f64, game: &Game) -> bool {
        game.live.town_open && now >= self.dots_at
    }

    pub(super) fn set_dots(&mut self, now: f64, dots: Vec<Dot>) {
        self.dots_at = now + DOTS_MS;
        self.dots = dots;
    }

    /// The land picture to draw now: the drawing, its size in pixels, and the view it shows. The app rasterises
    /// it into `MAP_IMAGE` and says so (`MapState::shown`).
    pub fn land(&mut self) -> Option<(Drawing, u32, u32, MapView)> {
        self.land.take()
    }

    /// Whether the land waits to be drawn again (a view has to settle first): frames must keep coming.
    pub fn settling(&self) -> bool {
        self.asked.is_some()
    }

    pub fn shown(&mut self, view: MapView) {
        self.drawn = Some(view);
    }
}

/// The ground the map shows (m).
fn ground(v: &View) -> (f64, f64) {
    let plots = &v.game.place.plots;
    match &v.town_map.world {
        Some(w) => (w.width, w.depth),
        None => (
            plots.iter().map(|p| p.x + p.w).fold(10.0, f64::max),
            plots.iter().map(|p| p.z + p.d).fold(10.0, f64::max),
        ),
    }
}

fn color_of(kind: ZoneKind) -> Color {
    match kind {
        ZoneKind::Water => rgb(0x8fbfe0, 0.85),
        ZoneKind::Woods => rgb(0x6f9a55, 0.85),
        ZoneKind::Hill => rgb(0xc3cc95, 0.51),
        ZoneKind::Meadow => rgb(0xc8dd98, 0.85),
        ZoneKind::Fields => rgb(0xe4cf7f, 0.85),
        ZoneKind::Orchard => rgb(0x8fb25e, 0.85),
    }
}

/// The land as a drawing in the map's own units (m, y down: `map_y`).
fn land_drawing(v: &View, view: &MapView) -> Drawing {
    let (width, depth) = ground(v);
    let fy = |z: f64| -z as f32;
    let mut d = Drawing::new([
        view.x as f32,
        fy(view.z + view.d),
        view.w as f32,
        view.d as f32,
    ]);
    d.fill(
        crate::kit::path::rect(
            (-MARGIN) as f32,
            fy(depth + MARGIN),
            (width + 2.0 * MARGIN) as f32,
            (depth + 2.0 * MARGIN) as f32,
            0.0,
        ),
        rgb(0xb9d7a2, 1.0),
        false,
    );
    let pt = |x: f64, z: f64| format!("{},{}", x as f32, fy(z));
    let poly = |pts: &[[f64; 2]], close: bool| {
        let mut s = String::new();
        for (i, p) in pts.iter().enumerate() {
            s.push(if i == 0 { 'M' } else { 'L' });
            s.push_str(&pt(p[0], p[1]));
        }
        if close {
            s.push('Z');
        }
        s
    };
    let meta = v.town_map.world.as_ref().and_then(|w| w.meta.as_ref());
    if let Some(meta) = meta {
        const ORDER: [ZoneKind; 6] = [
            ZoneKind::Meadow,
            ZoneKind::Fields,
            ZoneKind::Hill,
            ZoneKind::Woods,
            ZoneKind::Orchard,
            ZoneKind::Water,
        ];
        let mut zones: Vec<_> = meta.zones.iter().flatten().collect();
        zones.sort_by_key(|z| ORDER.iter().position(|k| *k == z.kind).unwrap_or(0));
        for z in zones {
            d.fill(poly(&z.poly, true), color_of(z.kind), true);
        }
        for g in meta.greens.iter().flatten() {
            d.fill(poly(g, true), rgb(0x9cc883, 1.0), false);
        }
        for r in meta.roads.iter().flatten() {
            let kind = r.kind.unwrap_or(RoadKind::Street);
            let line = poly(&r.points, false);
            if kind == RoadKind::Trail {
                d.shapes.push(Shape {
                    d: line,
                    ink: Ink::Stroke {
                        width: (r.width * 0.6) as f32,
                        dash: [2.0, 1.2],
                        round: false,
                    },
                    color: rgb(0x8a6a3c, 1.0),
                });
            } else {
                d.stroke(
                    line,
                    if kind == RoadKind::Country {
                        rgb(0xd6c39d, 1.0)
                    } else {
                        rgb(0xe9e4d8, 1.0)
                    },
                    r.width as f32,
                );
            }
        }
    }
    let home_lot = home_lot(v);
    let spots: Vec<u32> = meta
        .and_then(|m| m.pads.as_ref())
        .map(|p| p.keys().copied().collect())
        .unwrap_or_default();
    for p in v.game.place.plots.iter() {
        let spot = spots.contains(&(p.id as u32));
        d.fill(
            crate::kit::path::rect(
                (p.x + 0.5) as f32,
                fy(p.z + p.d - 0.5),
                (p.w - 1.0) as f32,
                (p.d - 1.0) as f32,
                1.0,
            ),
            if spot {
                rgb(0xf2b366, 0.55)
            } else {
                [1.0, 1.0, 1.0, 0.2]
            },
            false,
        );
        if let Some([x0, z0, x1, z1]) = p.house {
            let mine = Some(p.id) == home_lot;
            d.fill(
                crate::kit::path::rect(x0 as f32, fy(z1), (x1 - x0) as f32, (z1 - z0) as f32, 0.5),
                if mine { ACCENT } else { rgb(0xf4f1ec, 1.0) },
                false,
            );
        }
    }
    d
}

/// The ground lot the home is on (a flat's building).
fn home_lot(v: &View) -> Option<f64> {
    let home = v.home()?;
    Some(lot_of(
        &LotsAndFlats {
            plots: &v.game.place.plots,
            flats: Some(&v.game.place.flats),
        },
        home,
    ))
}

fn ring(b: &mut Build, key: &str, at: [f64; 2], r: f32, width: f32, color: Color) {
    b.add(
        El::new()
            .key(key)
            .size(2.0 * r, 2.0 * r)
            .absolute(Some(at[0] as f32 - r), Some(at[1] as f32 - r), None, None)
            .look(Look {
                paint: Paint::None,
                radius: r,
                border: width,
                border_color: color,
                ..Look::NONE
            })
            .through(),
    );
}

pub(super) fn town(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    if !g.live.town_open {
        return;
    }
    let m = &mut h.map;
    if m.zoom < 1.0 {
        m.zoom = 1.0;
    }
    // A lot handed over to pick as the map opens (a home for sale's tag): picked, shown.
    if let Some(id) = v.town_map.pick {
        h.act(|p| p.town_map_mut().pick = None);
        let m = &mut h.map;
        m.picked = Some(id);
        if let Some(p) = plot_info(&v.lots(), Some(id)) {
            m.target = Some([p.x + p.w / 2.0, p.z + p.d / 2.0]);
            m.zoom = m.zoom.max(3.0);
            m.mid = Some([p.x + p.w / 2.0, p.z + p.d / 2.0]);
        }
    }
    let m = &mut h.map;
    let (width, depth) = ground(v);
    let big = width.max(depth) > 300.0;
    let (full_w, full_d) = (width + MARGIN * 2.0, depth + MARGIN * 2.0);
    let (view_w, view_d) = (full_w / m.zoom, full_d / m.zoom);
    let clamp = |v: f64, size: f64, full: f64| {
        v.clamp(
            -MARGIN + size / 2.0,
            (full - MARGIN - size / 2.0).max(-MARGIN + size / 2.0),
        )
    };
    let cx = clamp(m.mid.map_or(width / 2.0, |m| m[0]), view_w, full_w);
    let cz = clamp(m.mid.map_or(depth / 2.0, |m| m[1]), view_d, full_d);
    let view = MapView {
        x: cx - view_w / 2.0,
        z: cz - view_d / 2.0,
        w: view_w,
        d: view_d,
    };
    let canvas = b.canvas();
    let below = if g.live.strip_height > 0.0 {
        g.live.strip_height as f32 + GAP
    } else {
        0.0
    };
    let panel_w: f32 = if m.wide {
        (canvas[0] - 2.0 * EDGE).min(900.0)
    } else {
        460.0
    };
    let frame_w = panel_w - 28.0;
    // (As wide as there is room for, no taller than 70 % of the window, nor than leaves room above the strip.)
    let reserve = if m.query.trim().is_empty() {
        235.0
    } else {
        355.0
    };
    let room = (canvas[1] * 0.7)
        .min(canvas[1] - super::TOP - EDGE - below - reserve)
        .max(120.0);
    let frame_h = (frame_w * (full_d / full_w) as f32).min(room);
    let frame_w = frame_w.min(frame_h * (full_w / full_d) as f32);
    m.frame = [frame_w, frame_h];
    let ppm = map_scale(f64::from(frame_w), f64::from(frame_h), &view);
    let bx = MapBox {
        left: 0.0,
        top: 0.0,
        width: f64::from(frame_w),
        height: f64::from(frame_h),
    };
    // The land's picture: asked again when the view changed, drawn once it has stood still a moment.
    let now = h.now;
    let world = (g.place.plots.len(), width, depth);
    let m = &mut h.map;
    if m.world != world {
        m.world = world;
        m.drawn = None;
    }
    let fresh = m.drawn != Some(view);
    if fresh && m.asked.is_none_or(|(a, _)| a != view) {
        m.asked = Some((view, now));
    }
    if let Some((asked, at)) = m.asked
        && (now - at >= SETTLE_MS || m.drawn.is_none())
    {
        m.asked = None;
        let scale = 2.0_f32;
        let (w, hgt) = (
            (frame_w * scale).round().max(1.0) as u32,
            (frame_h * scale).round().max(1.0) as u32,
        );
        m.land = Some((land_drawing(v, &asked), w.min(2048), hgt.min(2048), asked));
    }
    let drawn = m.drawn;
    let home_plot = v.home();
    let home_lot = home_lot(v);
    let me = g.people.selected_sim().cloned();
    let picked = m.picked;
    let picked_lot = picked.map(|p| {
        lot_of(
            &LotsAndFlats {
                plots: &g.place.plots,
                flats: Some(&g.place.flats),
            },
            p,
        )
    });
    let households = v.households();
    let spots: Vec<u32> = v
        .town_map
        .world
        .as_ref()
        .and_then(|w| w.meta.as_ref())
        .and_then(|m| m.pads.as_ref())
        .map(|p| p.keys().copied().collect())
        .unwrap_or_default();
    let top = super::TOP;
    let panel = El::column()
        .key("town")
        .w(panel_w)
        .max_h((canvas[1] - top - EDGE - below).max(160.0))
        .gap(10.0)
        .pad(14.0)
        .absolute(None, Some(top), Some(EDGE), None)
        .look(glass())
        .sense(sense::CLICK)
        .access(Kind::Box, "")
        .role("dialog")
        .named("Town map")
        .attr("id", "town-map")
        .class(if m.wide {
            "town glass wide"
        } else {
            "town glass"
        })
        .enter(crate::kit::Move::RISE);
    let target = m.target;
    let mut look_here = false;
    b.with(panel, |b| {
        b.with(
            El::row().key("head").gap(6.0).align(AlignItems::CENTER),
            |b| {
                b.add(El::text("Town", TITLE, TEXT_STRONG).grow());
                if let Some(me) = me.as_ref().filter(|s| s.plot != home_plot) {
                    let r = b.button(
                        Button::new(&format!("{}: go home", me.name))
                            .with_icon(b.ui.drawings.named("icon.ui.home"))
                            .class("btn small"),
                    );
                    if r.clicked {
                        h.act(|p| p.go_home());
                    }
                }
                if b.button(
                    Button::new("Look here")
                        .disabled(target.is_none())
                        .tip("Take the camera to the place picked on the map")
                        .class("btn small"),
                )
                .clicked
                {
                    look_here = true;
                }
                if big {
                    let wide = h.map.wide;
                    if b.button(
                        Button::new(if wide { "Smaller" } else { "Bigger" })
                            .pressed(wide)
                            .class("btn small"),
                    )
                    .clicked
                    {
                        h.map.wide = !wide;
                    }
                }
                if let Some(hl) = home_lot
                    && let Some(hp) = plot_info(&v.lots(), Some(hl))
                    && b.button(
                        Button::new("My home")
                            .with_icon(b.ui.drawings.named("icon.ui.home"))
                            .tip("Center map on your home")
                            .class("btn small"),
                    )
                    .clicked
                {
                    let center = [hp.x + hp.w / 2.0, hp.z + hp.d / 2.0];
                    h.map.picked = Some(hl);
                    h.map.target = Some(center);
                    h.map.mid = Some(center);
                    h.map.zoom = h.map.zoom.max(3.0);
                }
                if tool(b, "icon.ui.close", "Close", "", false, None, false, 28.0).clicked {
                    h.act(|p| p.game_mut().live.town_open = false);
                }
            },
        );
        b.with(El::row().key("search").gap(6.0).w_full(), |b| {
            b.with(El::new().grow(), |b| {
                let typed = b.field(
                    crate::kit::Field::new("Search town")
                        .kind("search")
                        .placeholder("Search households, lots, places…"),
                    &mut h.map.query,
                );
                if typed.cancelled && !h.map.query.is_empty() {
                    h.map.query.clear();
                }
            });
            if !h.map.query.is_empty()
                && b.button(Button::new("Clear").tone(crate::kit::Tone::Ghost).small())
                    .clicked
            {
                h.map.query.clear();
            }
        });
        let query = h.map.query.trim().to_lowercase();
        if !query.is_empty() {
            let matches: Vec<_> = g
                .place
                .plots
                .iter()
                .filter_map(|p| {
                    let title = lot_title(p, &households, Some("Empty"));
                    let sub = if p.public || title == "Empty" {
                        p.name.clone()
                    } else {
                        format!("{title} · {}", p.name)
                    };
                    let hay = format!("{title} {}", p.name).to_lowercase();
                    hay.contains(&query).then_some((
                        p.id,
                        title,
                        sub,
                        [p.x + p.w / 2.0, p.z + p.d / 2.0],
                    ))
                })
                .collect();
            b.scroll(
                El::column().key("matches").gap(4.0).max_h(120.0).w_full(),
                |b| {
                    if matches.is_empty() {
                        super::muted(b, "No matching lots or places.", 12.0);
                    }
                    for (id, title, sub, center) in &matches {
                        let on = picked_lot == Some(*id);
                        let r = b.with(
                            El::row()
                                .key(("match", *id as i64))
                                .gap(8.0)
                                .pad_xy(8.0, 5.0)
                                .bg(if on { ACCENT_SOFT } else { SURFACE }, RADIUS_SM)
                                .access(Kind::Button, title)
                                .sense(sense::CLICK | sense::HOVER | sense::FOCUS),
                            |b| {
                                b.add(El::text(title, Style::new(12.5, 650), TEXT_STRONG));
                                super::muted(b, sub, 11.5);
                            },
                        );
                        if r.clicked {
                            h.map.picked = Some(*id);
                            h.map.target = Some(*center);
                            h.map.mid = Some(*center);
                            h.map.zoom = h.map.zoom.max(3.0);
                        }
                    }
                },
            );
        }
        // The map: its land, the lots to pick, the dots, the names, the rings.
        let frame = El::new()
            .key("frame")
            .size(frame_w, frame_h)
            .align_self(crate::layout::taffy::AlignSelf::CENTER)
            .bg(rgb(0xb9d7a2, 1.0), RADIUS_SM)
            .clip()
            .sense(sense::CLICK | sense::DRAG | sense::WHEEL)
            .access(Kind::Box, "")
            .class("frame");
        let fr = b.with(frame, |b| {
            if let Some(drawn) = drawn {
                // (The picture of the view drawn last, as much of it as the view now shows.)
                let uv = [
                    ((view.x - drawn.x) / drawn.w) as f32,
                    ((drawn.z + drawn.d - (view.z + view.d)) / drawn.d) as f32,
                    ((view.x + view.w - drawn.x) / drawn.w) as f32,
                    ((drawn.z + drawn.d - view.z) / drawn.d) as f32,
                ];
                b.add(
                    El::new()
                        .key("land")
                        .cover()
                        .look(Look {
                            paint: Paint::Image { id: MAP_IMAGE, uv },
                            color: [1.0; 4],
                            ..Look::NONE
                        })
                        .through(),
                );
            }
            let at = |x: f64, z: f64| map_to_screen(x, z, &bx, &view);
            for p in g.place.plots.iter() {
                let [x0, y0] = at(p.x, p.z + p.d);
                let [x1, y1] = at(p.x + p.w, p.z);
                if x1 < 0.0 || y1 < 0.0 || x0 > f64::from(frame_w) || y0 > f64::from(frame_h) {
                    continue;
                }
                let title = lot_title(p, &households, Some("Empty"));
                let name = if p.public || title == "Empty" {
                    title.clone()
                } else {
                    format!("{title}, {}", p.name)
                };
                let is_picked = Some(p.id) == picked_lot;
                let mine = Some(p.id) == home_lot;
                let viewing = Some(p.id) == g.place.view_plot;
                let id = b.id_of(("plot", p.id as i64));
                let (hovered, _) = b.held(id);
                let mut class = String::from("plot");
                for (on, c) in [
                    (mine, " mine"),
                    (is_picked, " picked"),
                    (viewing, " viewing"),
                    (spots.contains(&(p.id as u32)), " spot"),
                ] {
                    if on {
                        class.push_str(c);
                    }
                }
                let (bg, border, bw) = if is_picked || hovered {
                    (rgb(0x5b7cfa, 0.2), ACCENT, if viewing { 2.0 } else { 1.2 })
                } else {
                    (
                        [0.0; 4],
                        [1.0, 1.0, 1.0, 0.6],
                        if viewing { 2.0 } else { 0.6 },
                    )
                };
                let r = b.add(
                    El::new()
                        .key(("plot", p.id as i64))
                        .absolute(Some(x0 as f32 + 1.0), Some(y0 as f32 + 1.0), None, None)
                        .size(
                            ((x1 - x0) as f32 - 2.0).max(2.0),
                            ((y1 - y0) as f32 - 2.0).max(2.0),
                        )
                        .look(Look {
                            paint: Paint::Solid,
                            color: bg,
                            radius: 1.0,
                            border: bw,
                            border_color: border,
                            ..Look::NONE
                        })
                        .access(Kind::Button, "")
                        .named(&name)
                        .attr("aria-pressed", is_picked.to_string())
                        .class(&class)
                        .sense(sense::CLICK | sense::HOVER | sense::FOCUS | sense::DRAG),
                );
                let id = p.id;
                let center = [p.x + p.w / 2.0, p.z + p.d / 2.0];
                if r.double {
                    h.map.picked = Some(id);
                    h.map.target = Some(center);
                    look_here = true;
                } else if r.clicked && r.drag.is_none() {
                    if h.map.picked == Some(id) && r.key.is_none() {
                        h.map.target = Some(center);
                    }
                    h.map.picked = Some(id);
                    h.map.target = Some(center);
                }
                if r.keys.iter().any(|k| k == "Enter") {
                    if h.map.picked == Some(id) {
                        look_here = true;
                    } else {
                        h.map.picked = Some(id);
                        h.map.target = Some(center);
                    }
                }
            }
            for (i, d) in h.map.dots.iter().enumerate() {
                let [x, y] = at(d.x, d.z);
                let r = if d.mine { 4.0 } else { 3.0 };
                b.add(
                    El::new()
                        .key(("dot", i))
                        .size(2.0 * r, 2.0 * r)
                        .absolute(Some(x as f32 - r), Some(y as f32 - r), None, None)
                        .look(
                            Look::fill(if d.mine { ACCENT } else { rgb(0xf4f1ec, 1.0) }, r)
                                .border(0.8, rgb(0x1d2230, 0.6)),
                        )
                        .through(),
                );
            }
            // The names where there is room for them (`layout_labels`).
            let mut list: Vec<MapLabel<String>> = Vec::new();
            let here = |id: f64| g.people.sims.iter().filter(|s| s.plot == Some(id)).count();
            for p in g.place.plots.iter() {
                let roomy = p.w * ppm > 46.0;
                let spot = spots.contains(&(p.id as u32));
                if !roomy && !spot {
                    continue;
                }
                let wins = if Some(p.id) == home_lot {
                    Some(0.0)
                } else if Some(p.id) == picked_lot {
                    Some(1.0)
                } else {
                    None
                };
                list.push(MapLabel {
                    key: format!("p{}", p.id),
                    x: p.x + p.w / 2.0,
                    z: p.z + p.d / 2.0,
                    text: lot_title(p, &households, Some("Empty")),
                    size: 11.0,
                    sub: roomy.then_some(9.0),
                    rank: if spot { 1.0 } else { 2.0 },
                    wins,
                });
            }
            for (i, a) in v.areas().iter().enumerate() {
                list.push(MapLabel {
                    key: format!("a{i}"),
                    x: a.x + a.w / 2.0,
                    z: a.z + a.d / 2.0,
                    text: a.name.clone(),
                    size: 14.0,
                    sub: None,
                    rank: 0.0,
                    wins: None,
                });
            }
            let zoom_box = client_logic::tag_layout::Box {
                l: f64::from(frame_w) - if h.map.zoom > 1.0 { 160.0 } else { 74.0 },
                t: f64::from(frame_h) - 40.0,
                r: f64::from(frame_w),
                b: f64::from(frame_h),
            };
            for (key, at) in layout_labels(
                &list,
                f64::from(frame_w),
                f64::from(frame_h),
                &view,
                &[zoom_box],
            ) {
                let Some(label) = list.iter().find(|l| l.key == key) else {
                    continue;
                };
                let [_, y] = map_to_screen(0.0, -at.y, &bx, &view);
                let [x, _] = map_to_screen(at.x, 0.0, &bx, &view);
                let size = label.size as f32;
                let w = client_logic::map_view::label_width(&label.text, label.size) as f32;
                let ink = if key.starts_with('a') {
                    TEXT_STRONG
                } else {
                    rgb(0x1d2230, 0.9)
                };
                b.add(
                    El::text(
                        &label.text,
                        Style::new(size, if key.starts_with('a') { 750 } else { 650 }),
                        ink,
                    )
                    .key(("name", key.as_str()))
                    .absolute(Some(x as f32 - w / 2.0), Some(y as f32 - size), None, None)
                    .w(w)
                    .centered()
                    .through(),
                );
                if let (Some(id), true) = (
                    key.strip_prefix('p').and_then(|k| k.parse::<f64>().ok()),
                    label.sub.is_some(),
                ) {
                    let n = here(id);
                    if n > 0 {
                        let [_, sy] = map_to_screen(0.0, -at.sub_y, &bx, &view);
                        b.add(
                            El::text(&format!("{n} here"), Style::new(9.0, 600), TEXT_MUTED)
                                .key(("here", key.as_str()))
                                .absolute(
                                    Some(x as f32 - w / 2.0),
                                    Some(sy as f32 - 9.0),
                                    None,
                                    None,
                                )
                                .w(w)
                                .centered()
                                .through(),
                        );
                    }
                }
            }
            if let Some([x, z]) = h.map.camera {
                ring(b, "camera", at(x, z), 7.0, 2.0, rgb(0x1d2230, 1.0));
            }
            if let Some([x, z]) = h.map.target {
                ring(b, "target", at(x, z), 5.0, 2.0, ACCENT);
            }
            // Zoom.
            b.with(
                El::row()
                    .key("zoom")
                    .gap(4.0)
                    .absolute(None, None, Some(6.0), Some(6.0))
                    .access(Kind::Box, "")
                    .role("group")
                    .named("Zoom")
                    .class("zoom"),
                |b| {
                    let zoom = h.map.zoom;
                    if zoom > 1.0
                        && b.button(Button::new("Whole town").class("btn small"))
                            .clicked
                    {
                        h.map.zoom = 1.0;
                        h.map.mid = None;
                    }
                    if b.button(Button {
                        name: "Zoom in",
                        ..Button::new("+")
                            .disabled(zoom >= 12.0)
                            .tip("Zoom in")
                            .class("btn small square")
                    })
                    .clicked
                    {
                        zoom_by(&mut h.map, 1.6, [cx, cz], [cx, cz]);
                    }
                    let out = b.button(Button {
                        name: "Zoom out",
                        ..Button::new("−")
                            .disabled(zoom <= 1.0)
                            .tip("Zoom out")
                            .class("btn small square")
                    });
                    if out.clicked {
                        zoom_by(&mut h.map, 1.0 / 1.6, [cx, cz], [cx, cz]);
                    }
                },
            );
        });
        // A drag pans (the ground goes with the pointer), the wheel zooms round the pointer, a click picks a point.
        if let Some([dx, dy]) = fr.drag {
            let from = *h.map.drag_from.get_or_insert([cx, cz]);
            h.map.mid = Some([from[0] - f64::from(dx) / ppm, from[1] + f64::from(dy) / ppm]);
        } else if h.map.drag_from.is_some() && fr.dropped.is_some() {
            h.map.drag_from = None;
        }
        if let Some(rect) = fr.rect {
            let p = b.pointer();
            let local = MapBox {
                left: f64::from(rect[0]),
                top: f64::from(rect[1]),
                width: f64::from(rect[2]),
                height: f64::from(rect[3]),
            };
            let at = screen_to_map(f64::from(p[0]), f64::from(p[1]), &local, &view);
            if fr.clicked && fr.drag.is_none() {
                h.map.target = Some(at);
                if fr.double {
                    look_here = true;
                }
            }
        }
        // The key.
        b.with(
            El::row()
                .key("legend")
                .gap(12.0)
                .wrap()
                .access(Kind::Box, "")
                .role("list")
                .named("Map key")
                .class("legend"),
            |b| {
                let key = |b: &mut Build, color: Color, round: bool, ring: bool, words: &str| {
                    b.with(
                        El::row()
                            .key(words)
                            .gap(5.0)
                            .access(Kind::Box, "")
                            .role("listitem"),
                        |b| {
                            let mut look = Look::fill(
                                if ring { [0.0; 4] } else { color },
                                if round { 5.0 } else { 2.0 },
                            );
                            if ring {
                                look = look.border(2.0, color);
                            }
                            b.add(El::new().size(10.0, 10.0).fixed().look(look));
                            b.add(El::text(words, Style::new(11.0, 550), TEXT_MUTED));
                        },
                    );
                };
                if !spots.is_empty() {
                    key(b, rgb(0xf2b366, 0.8), false, false, "Outdoor place");
                }
                key(b, ACCENT, false, false, "Your home");
                key(b, ACCENT, true, false, "Your household");
                key(b, rgb(0xf4f1ec, 1.0), true, false, "Residents");
                key(b, rgb(0x1d2230, 1.0), true, true, "Camera");
                key(b, ACCENT, true, true, "Picked");
            },
        );
        details(b, h, v, picked, home_plot);
    });
    if look_here && let Some([x, z]) = h.map.target {
        h.act(move |p| p.look_at(x, z));
    }
}

/// Zooms by `factor` round `at` (m), which stays where it is on screen.
fn zoom_by(m: &mut MapState, factor: f64, at: [f64; 2], mid: [f64; 2]) {
    let next = (m.zoom * factor).clamp(1.0, 12.0);
    let k = m.zoom / next;
    m.mid = Some([at[0] + (mid[0] - at[0]) * k, at[1] + (mid[1] - at[1]) * k]);
    m.zoom = next;
}

fn details(b: &mut Build, h: &mut Hud, v: &View, picked: Option<f64>, home_plot: Option<f64>) {
    let g = v.game;
    let Some(plot) = plot_info(&v.lots(), picked) else {
        super::muted(
            b,
            "Click a lot to see who lives there; double-click anywhere to look there.",
            12.0,
        );
        return;
    };
    let household = g
        .people
        .households
        .iter()
        .find(|hh| hh.plot == Some(plot.id));
    let residents: Vec<_> = household
        .map(|hh| {
            g.people
                .sims
                .iter()
                .filter(|s| s.household == hh.id)
                .collect()
        })
        .unwrap_or_default();
    let lot = lot_of(
        &LotsAndFlats {
            plots: &g.place.plots,
            flats: Some(&g.place.flats),
        },
        plot.id,
    );
    let flats = flats_in(&v.lots(), lot);
    let me = g.people.selected_sim().cloned();
    b.with(
        El::column()
            .key("details")
            .gap(8.0)
            .access(Kind::Box, "")
            .role("region")
            .class("details"),
        |b| {
            b.with(El::row().gap(6.0).wrap(), |b| {
                let title = household.map_or(plot.name.clone(), |hh| format!("The {}s", hh.name));
                b.add(El::text(&title, Style::new(14.0, 700), TEXT_STRONG));
                if household.is_some() {
                    super::muted(b, &plot.name, 12.0);
                }
            });
            if !plot.public && household.is_none() {
                let sale = crate::screens::town::homes_for_sale(v)
                    .into_iter()
                    .find(|s| s.plot == plot.id);
                if let Some(s) = sale {
                    super::muted(b, &crate::screens::town::sale_text(v, &s), 12.0);
                }
            }
            if !flats.is_empty() {
                b.with(
                    El::column()
                        .key("flats")
                        .gap(2.0)
                        .access(Kind::Box, "")
                        .role("list")
                        .named("Flats")
                        .class("flats"),
                    |b| {
                        for f in &flats {
                            let line = g
                                .people
                                .households
                                .iter()
                                .find(|hh| hh.plot == Some(f.id))
                                .map_or("For sale".to_string(), |hh| format!("The {}s", hh.name));
                            let on = Some(f.id) == picked;
                            let r = b.with(
                                El::row()
                                    .key(f.id as i64)
                                    .gap(8.0)
                                    .pad_xy(8.0, 4.0)
                                    .bg(if on { ACCENT_SOFT } else { CLEAR }, RADIUS_SM)
                                    .access(Kind::Button, &f.name)
                                    .class(if on { "flat on" } else { "flat" })
                                    .sense(sense::CLICK | sense::HOVER | sense::FOCUS),
                                |b| {
                                    b.add(El::text(&f.name, Style::new(12.5, 650), TEXT));
                                    super::muted(b, &line, 11.5);
                                },
                            );
                            if r.clicked {
                                h.map.picked = Some(f.id);
                            }
                        }
                    },
                );
            }
            b.with(
                El::column()
                    .key("residents")
                    .gap(4.0)
                    .access(Kind::Box, "")
                    .role("list"),
                |b| {
                    for s in &residents {
                        let hh = (s.household >= 0.0)
                            .then(|| g.people.households.get(s.household as usize))
                            .flatten();
                        let way = way_text(
                            &super::sim_way(s),
                            hh.and_then(|h| h.plot),
                            &v.lots(),
                            &v.households(),
                            &|m| v.time(m),
                        );
                        let status = if !way.is_empty() {
                            way
                        } else if let Some(back) = s.away_until {
                            format!("At work until {}", v.time(back))
                        } else if let Some(at) = s.visiting {
                            format!(
                                "Visiting {}",
                                plot_info(&v.lots(), Some(at)).map_or(String::new(), |p| p.name)
                            )
                        } else if s.plot.is_none() {
                            "Out and about".into()
                        } else if s.plot == hh.and_then(|h| h.plot) {
                            "At home".into()
                        } else {
                            format!(
                                "At {}",
                                plot_info(&v.lots(), s.plot).map_or(String::new(), |p| p.name)
                            )
                        };
                        let job = s
                            .job
                            .as_ref()
                            .map_or(String::new(), |j| format!(" · {}", j.title));
                        b.with(
                            El::row()
                                .key(s.id as i64)
                                .gap(8.0)
                                .access(Kind::Box, "")
                                .role("listitem"),
                            |b| {
                                face(b, v, s.id, &s.name, None, 30.0);
                                b.with(El::column().min_w(0.0), |b| {
                                    b.add(El::text(&s.name, Style::new(12.5, 700), TEXT_STRONG));
                                    super::muted(b, &format!("{status}{job}"), 11.5);
                                });
                            },
                        );
                    }
                },
            );
            if let Some(me) = me {
                if Some(plot.id) != me.plot
                    && Some(plot.id) != home_plot
                    && plot.kind != Some(PlotKind::Flats)
                {
                    let id = plot.id;
                    let r = b.button(
                        Button::new(&format!("Send {} to visit", me.name))
                            .primary()
                            .disabled(me.homebound.is_some())
                            .tip(me.homebound.as_deref().unwrap_or("")),
                    );
                    if r.clicked {
                        h.act(move |p| p.visit(id));
                    }
                    if let Some(why) = &me.homebound {
                        super::muted(b, why, 11.5);
                    }
                } else if Some(plot.id) == home_plot
                    && me.plot != home_plot
                    && b.button(Button::new(&format!("Send {} home", me.name)).primary())
                        .clicked
                {
                    h.act(|p| p.go_home());
                }
            }
        },
    );
}
