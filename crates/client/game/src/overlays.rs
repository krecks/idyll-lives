//! What is placed over the game's picture (RUST-PLAN.md 4.3 "World overlays"): the speech and thought bubbles over
//! the residents (`game/bubbles.ts`), a line said shown in its bubble (subtitles), a name called out; and Build
//! mode's room tags with the rooms' floors tinted by their scores (`game/roomOverlay.ts`). The TS writes DOM elements
//! over the canvas; here each is an overlay quad laid out by the interface (`build`) where the frame put it.
//!
//! The cost rules are the TS's: per frame only the places are worked out, and the overlays' generation goes up only
//! when something shown changed (a bubble came, went, moved, or changed its icon or words; a tag moved), so the
//! interface builds them again only then; the room tags are made again only when the rooms' key changed.

use crate::bridge::World;
use client_base::content_index::Content;
use client_base::js;
use client_base::protocol_build::SimInfo;
use client_base::protocol_ui::RoomView;
use client_base::render_types::{RoomOverlayTile, STOREY_HEIGHT};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::{StoreyLayout, ground_depth, storey_of_row, storey_row};
use std::collections::HashMap;

/// Thought kinds (snapshot `thought`) to bubble tones.
pub const THOUGHT_TONES: [&str; 12] = [
    "", "bad", "wish", "good", "love", "good", "bad", "bad", "bad", "bad", "good", "wish",
];

/// The icon of a room thought's subject (sim-core `rooms::room_subject`: kind × 8 + factor).
pub fn room_icon(content: &Content, subject: f64) -> String {
    let kind = (subject / 8.0).floor();
    if kind == 0.0 {
        return "icon.category.garden".into();
    }
    (kind >= 1.0)
        .then(|| content.room_kinds.get(kind as usize - 1))
        .flatten()
        .and_then(|k| k.icon.clone())
        .filter(|i| !i.is_empty())
        .unwrap_or_else(|| "icon.ui.room".into())
}

fn by<T>(list: &[T], i: f64) -> Option<&T> {
    (i >= 0.0).then(|| list.get(i as usize)).flatten()
}

fn or(icon: Option<&str>, fallback: &str) -> String {
    icon.filter(|i| !i.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

/// A thought's icon: the activity (skipped, wanted, kept), the goal reached, the room (loved, disliked), the broken
/// thing, the need behind the accident, a baby's need or the thing they'd like to buy.
pub fn thought_icon(content: &Content, kind: f64, subject: f64) -> String {
    match kind as i64 {
        4 => or(
            by(&content.goals, subject).map(|g| g.icon.as_str()),
            "icon.bubble.good",
        ),
        5 | 6 => room_icon(content, subject),
        7 => or(
            by(&content.object_list, subject).and_then(|o| o.icon.as_deref()),
            "icon.bubble.bad",
        ),
        // Something they'd like to buy.
        11 => or(
            by(&content.object_list, subject).and_then(|o| o.icon.as_deref()),
            "icon.ui.funds",
        ),
        8 => {
            let need = by(&content.accidents, subject).map(|a| a.need.as_str());
            let icon = content.needs.iter().find(|n| Some(n.id.as_str()) == need);
            or(icon.map(|n| n.icon.as_str()), "icon.bubble.bad")
        }
        // A baby crying for what they need most.
        9 => or(
            by(&content.needs, subject).map(|n| n.icon.as_str()),
            "icon.bubble.bad",
        ),
        // (`??`: an activity's empty icon stays empty.)
        _ => by(&content.activities, subject)
            .map_or_else(|| "icon.bubble.good".into(), |a| a.icon.clone()),
    }
}

/// The initiator shows the topic; the other (and anyone listening in, role 3) their reaction once it's revealed.
pub fn icon_for(content: &Content, social: f64, role: f64, outcome: f64) -> String {
    let Some(def) = by(&content.socials, social) else {
        return String::new();
    };
    let mean = def.category == "mean";
    if role == 1.0 {
        return def.icon.clone();
    }
    match outcome {
        0.0 => "",
        2.0 if mean => "icon.bubble.angry",
        2.0 => "icon.bubble.bad",
        _ if def.category == "romantic" => "icon.bubble.love",
        _ if mean => "icon.bubble.angry",
        _ => "icon.bubble.good",
    }
    .into()
}

/// A bubble over a resident.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bubble {
    /// The icon's asset key ('' for words alone), and the line said in it ('' none).
    pub key: String,
    pub text: String,
    /// The bubble's tone (`data-tone`): a thought's, a reaction's (`good`, `bad`, `love`, `angry`), else `topic`.
    pub tone: String,
    pub thought: bool,
    /// When its icon last changed (the pop starts there; ms).
    pub popped: f64,
    pub visible: bool,
    /// Where the head is on the canvas (CSS px).
    pub at: [f64; 2],
}

/// A line being said: its text, until when (ms).
struct Said {
    text: String,
    until: f64,
}

/// The speech and thought bubbles (`BubbleLayer`).
#[derive(Default)]
pub struct Bubbles {
    /// By snapshot row.
    pub list: Vec<Bubble>,
    said: HashMap<i64, Said>,
    /// The name last called out, and who it belongs to.
    called: (f64, String),
    /// Goes up when anything shown changed.
    pub generation: u64,
}

fn tone_of(key: &str) -> &str {
    key.strip_prefix("icon.bubble.").unwrap_or("topic")
}

impl Bubbles {
    /// Shows `text` in resident `id`'s bubble for `ms`.
    pub fn say(&mut self, id: f64, text: &str, ms: f64, now: f64) {
        self.said.insert(
            id as i64,
            Said {
                text: text.into(),
                until: now + ms,
            },
        );
    }

    /// The shown bubbles.
    pub fn shown(&self) -> impl Iterator<Item = &Bubble> {
        self.list.iter().filter(|b| b.visible)
    }

    /// The frame's bubbles: who shows what, and where their heads are (`head`: where row `i`'s head is drawn,
    /// `project`: a world point on the canvas). Whether anything shown changed.
    pub fn update(
        &mut self,
        now: f64,
        (snap, layout): (&[f32], &SnapshotLayout),
        content: &Content,
        roster: &[SimInfo],
        head: &dyn Fn(usize) -> Option<[f64; 3]>,
        project: &dyn Fn(f64, f64, f64) -> Option<[f64; 2]>,
    ) -> bool {
        let k = &layout.sim;
        let read = |o: f64, f: f64| {
            snap.get((o + f) as usize)
                .map_or(f64::NAN, |v| f64::from(*v))
        };
        // (Every resident the snapshot holds: a big world's 768.)
        let count = read(layout.header.sim_count, 0.0)
            .min(layout.max_sims)
            .max(0.0) as usize;
        self.said.retain(|_, s| s.until >= now);
        let mut changed = false;
        for i in 0..count {
            let o = layout.header_len + i as f64 * layout.sim_stride;
            let social = read(o, k.social);
            let thought = match k.thought {
                Some(t) if social <= 0.0 => read(o, t),
                _ => 0.0,
            };
            // Calling someone over: their name, shouted (with or without subtitles).
            let call = k.call.map_or(0.0, |c| read(o, c));
            let text = if call > 0.0 {
                self.call_out(call - 1.0, roster)
            } else {
                self.said
                    .get(&(read(o, k.id) as i64))
                    .map(|s| s.text.clone())
                    .unwrap_or_default()
            };
            let key = if social > 0.0 {
                icon_for(content, social - 1.0, read(o, k.role), read(o, k.outcome))
            } else if thought > 0.0 {
                thought_icon(content, thought, read(o, k.thought_subject.unwrap_or(0.0)))
            } else {
                String::new()
            };
            if key.is_empty() && text.is_empty() && i >= self.list.len() {
                continue;
            }
            if self.list.len() <= i {
                self.list.resize_with(i + 1, Bubble::default);
            }
            let at = (!key.is_empty() || !text.is_empty())
                .then(|| head(i))
                .flatten()
                .and_then(|[x, y, z]| project(x, y, z));
            let b = &mut self.list[i];
            let Some(at) = at else {
                changed |= hide(b);
                continue;
            };
            if b.text != text {
                b.text = text;
                if key.is_empty() {
                    b.tone = "topic".into();
                }
                changed = true;
            }
            if b.key != key {
                b.tone = if thought > 0.0 {
                    THOUGHT_TONES.get(thought as usize).copied().unwrap_or("")
                } else {
                    tone_of(&key)
                }
                .into();
                b.thought = thought > 0.0;
                b.key = key;
                b.popped = now;
                changed = true;
            }
            if !b.visible || b.at != at {
                b.visible = true;
                b.at = at;
                changed = true;
            }
        }
        for b in self.list.iter_mut().skip(count) {
            changed |= hide(b);
        }
        if changed {
            self.generation += 1;
        }
        changed
    }

    /// What someone calling resident `id` over shouts: their first name (the last one kept).
    fn call_out(&mut self, id: f64, roster: &[SimInfo]) -> String {
        if self.called.0 != id {
            let name = roster
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| s.name.split(' ').next());
            self.called = (id, name.map(|n| format!("{n}!")).unwrap_or_default());
        }
        self.called.1.clone()
    }
}

fn hide(b: &mut Bubble) -> bool {
    if !b.visible {
        return false;
    }
    *b = Bubble::default();
    true
}

// (Moved to `client_logic::room_overlay` for the Home tab, U-04.)
pub use client_logic::room_overlay::{ROOM_FACTORS, room_name, score_color, weakest};
/// What a weak factor asks for, as a tag's second line.
fn needs(factor: &str) -> &'static str {
    match factor {
        "size" => "needs space",
        "light" => "needs light",
        "decor" => "needs decor",
        "clean" => "needs tidying",
        _ => "missing something",
    }
}

/// A room's tag.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomTag {
    /// "Kitchen · 72", and what would help most (if a factor is weak).
    pub head: String,
    pub line: Option<String>,
    /// The score's colour (0..1 sRGB).
    pub color: [f64; 3],
    /// Over the room's middle (m), and on the canvas this frame (None: behind the camera).
    pub world: [f64; 3],
    pub at: Option<[f64; 2]>,
}

/// Build mode's room-score overlay (`RoomOverlay`).
#[derive(Default)]
pub struct RoomTags {
    key: String,
    pub tags: Vec<RoomTag>,
    /// The tinted floor tiles (`setRoomOverlay`), made again with the tags.
    pub tiles: Vec<RoomOverlayTile>,
    /// Goes up when a tag came, went or moved.
    pub generation: u64,
}

impl RoomTags {
    /// Shows `rooms` on storey `storey` of `world` (None hides the overlay). Whether the tags and tiles were made
    /// again (cheap when nothing changed).
    pub fn set(
        &mut self,
        world: Option<&World>,
        rooms: Option<&[std::sync::Arc<RoomView>]>,
        storey: f64,
        content: &Content,
    ) -> bool {
        let (Some(world), Some(rooms)) = (world, rooms) else {
            if self.key.is_empty() {
                return false;
            }
            self.key.clear();
            (self.tags, self.tiles) = (Vec::new(), Vec::new());
            self.generation += 1;
            return true;
        };
        let rows = StoreyLayout {
            depth: world.depth,
            storey_depth: world.storey_depth,
            storeys: world.storeys,
            basement: world.basement,
        };
        let shown: Vec<&RoomView> = rooms
            .iter()
            .map(|r| &**r)
            .filter(|r| !r.garden && storey_of_row(&rows, r.centre[1]) == storey)
            .collect();
        let n = js::number_to_string;
        let key = format!(
            "{}|{}|{}",
            n(world.lot_version),
            n(storey),
            shown
                .iter()
                .map(|r| {
                    let scores: Vec<String> = r.scores.iter().map(|s| n(*s)).collect();
                    format!(
                        "{}:{}:{}",
                        n(r.id),
                        r.kind.map_or("undefined".into(), n),
                        scores.join(",")
                    )
                })
                .collect::<Vec<_>>()
                .join(";")
        );
        if key == self.key {
            return false;
        }
        self.key = key;
        self.tiles = tiles(world, &rows, &shown, storey);
        let lift = storey_row(&rows, storey);
        self.tags = shown
            .iter()
            .map(|r| {
                let weak = weakest(r);
                RoomTag {
                    head: format!(
                        "{} · {}",
                        room_name(content, r),
                        js::round(r.scores[5] * 100.0)
                    ),
                    line: weak.map(|w| {
                        if r.mixed && w == "function" {
                            "two rooms in one"
                        } else {
                            needs(w)
                        }
                        .into()
                    }),
                    color: score_color(r.scores[5]),
                    world: [r.centre[0], storey * STOREY_HEIGHT, r.centre[1] - lift],
                    at: None,
                }
            })
            .collect();
        self.generation += 1;
        true
    }

    /// Places the tags on the canvas (each frame while shown). Whether one moved.
    pub fn update(&mut self, project: &dyn Fn(f64, f64, f64) -> Option<[f64; 2]>) -> bool {
        let mut moved = false;
        for t in &mut self.tags {
            let at = project(t.world[0], t.world[1] + 0.2, t.world[2]);
            moved |= at != t.at;
            t.at = at;
        }
        if moved {
            self.generation += 1;
        }
        moved
    }
}

/// Tiles of the storey's rooms, in its lot rows (the renderer lifts them to that storey).
fn tiles(
    world: &World,
    rows: &StoreyLayout,
    rooms: &[&RoomView],
    storey: f64,
) -> Vec<RoomOverlayTile> {
    let colors: HashMap<i64, [f64; 3]> = rooms
        .iter()
        .map(|r| (r.id as i64, score_color(r.scores[5])))
        .collect();
    let width = world.width;
    let split: HashMap<i64, [f64; 2]> = world
        .diagonals
        .iter()
        .flat_map(|d| d.iter())
        .map(|d| ((d.z * width + d.x) as i64, d.rooms))
        .collect();
    let mut out = Vec::new();
    let first = storey_row(rows, storey);
    let end = world.depth.min(first + ground_depth(rows));
    let mut z = first;
    while z < end {
        for x in 0..width as i64 {
            let i = z as i64 * width as i64 + x;
            let id = match world.rooms.get(i as usize).copied().unwrap_or(0) {
                0 => split
                    .get(&i)
                    .map_or(0.0, |h| if h[0] != 0.0 { h[0] } else { h[1] }),
                r => f64::from(r),
            };
            if id != 0.0
                && let Some(rgb) = colors.get(&(id as i64))
            {
                out.push(RoomOverlayTile {
                    x: x as f64,
                    z,
                    rgb: *rgb,
                });
            }
        }
        z += 1.0;
    }
    out
}

/// A bubble's tone as a colour (`theme.css`' `--tone`).
fn tone_color(tone: &str) -> client_ui::paint::Color {
    use client_ui::kit::theme::*;
    match tone {
        "love" => client_ui::paint::rgb(0xe0607e, 1.0),
        "angry" => BAD,
        "bad" => client_ui::paint::rgb(0x7a8194, 1.0),
        "good" => GOOD,
        "wish" => WARN,
        _ => ACCENT,
    }
}

/// The bubbles and room tags as the interface's elements, over the whole canvas, not taking the pointer; built again
/// only when their generations moved (or `icons`, the icons found, did). `icon`: a drawing's id by its asset key (None: not loaded yet; the bubble
/// shows without it).
pub fn build(
    b: &mut client_ui::kit::Build,
    bubbles: &Bubbles,
    tags: &RoomTags,
    icons: u64,
    icon: &dyn Fn(&str) -> Option<u32>,
) {
    use client_ui::kit::el::{El, Move};
    use client_ui::kit::theme::*;
    use client_ui::layout::taffy::prelude::{AlignItems, JustifyContent};
    use client_ui::text::Style;
    let body = client_ui::paint::rgb(0xffffff, 0.94);
    // (An anchor of no size at the point: what is inside is centred across it and stands on it.)
    let anchor = |at: [f64; 2], key: u64| {
        El::column()
            .absolute(Some(at[0] as f32), Some(at[1] as f32), None, None)
            .size(0.0, 0.0)
            .align(AlignItems::CENTER)
            .justify(JustifyContent::FLEX_END)
            .key(key)
    };
    // (An icon come in builds them again too.)
    let generation = (bubbles.generation.wrapping_mul(0x9e37_79b9) ^ tags.generation)
        .wrapping_mul(0x9e37_79b9)
        ^ icons;
    b.memo(
        generation,
        El::new().cover().through().key("world-overlays"),
        |b| {
            for t in &tags.tags {
                let Some(at) = t.at else { continue };
                let [r, g, bl] = t.color.map(|c| c as f32);
                b.with(
                    anchor(at, client_ui::kit::el::key(&t.head)).justify(JustifyContent::CENTER),
                    |b| {
                        let tag = El::column()
                            .fixed()
                            .align(AlignItems::CENTER)
                            .pad_ltrb(9.0, 4.0, 9.0, 4.0)
                            .bg(client_ui::paint::rgb(0xffffff, 0.92), RADIUS_SM)
                            .border(4.0, [r, g, bl, 1.0])
                            .shadow(SHADOW_SM);
                        b.with(tag, |b| {
                            b.add(El::text(
                                &t.head,
                                Style {
                                    line: 1.25,
                                    ..Style::new(12.0, 650)
                                },
                                TEXT,
                            ));
                            if let Some(line) = &t.line {
                                b.add(El::text(
                                    line,
                                    Style {
                                        line: 1.25,
                                        ..Style::new(11.0, 500)
                                    },
                                    TEXT_MUTED,
                                ));
                            }
                        });
                    },
                );
            }
            let (tail, puffs) = bubble_tails(b);
            let [width, height] = b.canvas();
            for (row, bubble) in bubbles.list.iter().enumerate() {
                if !bubble.visible {
                    continue;
                }
                let tone = tone_color(&bubble.tone);
                let icon = (!bubble.key.is_empty())
                    .then(|| icon(&bubble.key))
                    .flatten();
                let words = !bubble.text.is_empty();
                let Some(at) = clamp(bubble.at, words, [width, height]) else {
                    continue;
                };
                b.with(anchor(at, row as u64), |b| {
                    // (Keyed by its icon: a new icon pops in again, its tail with it.)
                    // (Fixed: the anchor has no room, it must not shrink into it.)
                    let mut whole = El::column()
                        .fixed()
                        .key(&bubble.key)
                        .align(AlignItems::CENTER)
                        .enter(Move::RISE.over(360.0));
                    if bubble.thought {
                        whole = whole.opacity(0.95);
                    }
                    b.with(whole, |b| {
                        let mut el = El::row()
                            .fixed()
                            .align(AlignItems::CENTER)
                            .bg(body, if bubble.thought { RADIUS_LG } else { RADIUS_MD })
                            .shadow(SHADOW_MD);
                        el = if words {
                            el.min_h(38.0)
                                .max_w(240.0)
                                .gap(6.0)
                                .pad_ltrb(12.0, 7.0, 12.0, 7.0)
                        } else {
                            el.size(42.0, 38.0).justify(JustifyContent::CENTER)
                        };
                        b.with(el, |b| {
                            if let Some(id) = icon {
                                b.add(El::icon(id, if words { 18.0 } else { 22.0 }, tone));
                            }
                            if words {
                                // (Its own most width, the bubble's 240 less the padding and the icon: a line wraps there.)
                                let room = if icon.is_some() { 192.0 } else { 216.0 };
                                b.add(
                                    El::text(
                                        &bubble.text,
                                        Style {
                                            line: 1.3,
                                            ..Style::new(13.0, 500)
                                        },
                                        TEXT,
                                    )
                                    .wrapped()
                                    .max_w(room),
                                );
                            }
                        });
                        // The body stands 10 px over the head: a speech bubble's tail points down to 4 px over it, a
                        // thought's two puffs trail down and left (`.bubble-body::after`).
                        if bubble.thought {
                            b.add(El::icon(puffs, 16.0, body).margin(-20.0, 0.0, 0.0, -6.0));
                        } else {
                            b.add(
                                El::icon(tail, 14.0, body)
                                    .size(14.0, 7.0)
                                    .margin(0.0, -1.0, 0.0, 4.0),
                            );
                        }
                    });
                });
            }
        },
    );
}

/// The tails' drawings, made once: a speech bubble's (its rotated square's lower half, 14 × 7) and a thought's
/// two puffs (16 × 16).
fn bubble_tails(b: &mut client_ui::kit::Build) -> (u32, u32) {
    use client_ui::kit::path::{Drawing, circle};
    let d = &mut b.ui.drawings;
    let tail = d.named("bubble.tail").unwrap_or_else(|| {
        let mut t = Drawing::new([0.0, 0.0, 14.0, 7.0]);
        t.fill("M0 0H14L7.8 6.3Q7 7 6.2 6.3Z", [0.0, 0.0, 0.0, 1.0], false);
        d.name("bubble.tail", t)
    });
    let puffs = d.named("bubble.puffs").unwrap_or_else(|| {
        let mut p = Drawing::new([0.0, 0.0, 16.0, 16.0]);
        p.fill(
            circle(10.5, 4.5, 4.5) + &circle(4.5, 11.5, 2.5),
            [0.0, 0.0, 0.0, 1.0],
            false,
        );
        d.name("bubble.puffs", p)
    });
    (tail, puffs)
}

/// Where a bubble over a head at `at` stands so it is seen whole on a `canvas` of CSS px (the TS lets the canvas'
/// edge cut it): moved in from the sides and down from the top by its most size (a line said: 240 px wide, three
/// lines high). None: the head is off the canvas, its bubble not shown (as the TS's layer clips it away).
fn clamp(at: [f64; 2], words: bool, canvas: [f32; 2]) -> Option<[f64; 2]> {
    const MARGIN: f64 = 8.0;
    let [w, h] = canvas.map(f64::from);
    if at[0] < 0.0 || at[0] > w || at[1] < 0.0 || at[1] > h {
        return None;
    }
    // (Half the widest body, and the body's most height with the 10 px it stands over the head.)
    let (half, tall) = if words { (120.0, 75.0) } else { (21.0, 48.0) };
    let x = at[0].clamp(
        (half + MARGIN).min(w / 2.0),
        (w - half - MARGIN).max(w / 2.0),
    );
    Some([x, at[1].max((tall + MARGIN).min(h))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::snapshot_layout::{HeaderLayout, SimLayout};

    fn content() -> Content {
        let mut c = Content::new(client_base::testing::merged_content()).unwrap();
        c.room_kinds = serde_json::from_str(
            r#"[{"id":"kitchen","label":"Kitchen","icon":"icon.room.kitchen","tags":[]},{"id":"den","tags":[]},{"id":"bath","icon":"","tags":[]}]"#,
        )
        .unwrap();
        c
    }

    fn room(scores: [f64; 6]) -> RoomView {
        serde_json::from_value(serde_json::json!({
            "id": 1, "garden": false, "mixed": false, "tiles": 9, "windows": 0, "doors": 0, "lamps": 0, "dirt": 0,
            "centre": [0, 0], "scores": scores
        }))
        .unwrap()
    }

    // Goldens from the TS (`cd web && bun` on `roomOverlay.ts` and `bubbles.ts`).
    #[test]
    fn scores_colours_names_and_the_weakest_factor_are_the_tss() {
        let want = [
            (-0.2, [0.9, 0.33, 0.3]),
            (0.0, [0.9, 0.33, 0.3]),
            (0.1, [0.91, 0.40800000000000003, 0.29]),
            (0.25, [0.925, 0.525, 0.275]),
            (0.5, [0.95, 0.72, 0.25]),
            (0.62, [0.794, 0.7272, 0.3028]),
            (0.9, [0.43000000000000005, 0.744, 0.426]),
            (1.0, [0.30000000000000004, 0.75, 0.47]),
            (1.4, [0.30000000000000004, 0.75, 0.47]),
        ];
        for (s, rgb) in want {
            assert_eq!(score_color(s), rgb, "{s}");
        }
        let weak: Vec<_> = [
            [0.9, 0.8, 0.7, 0.6, 0.65, 0.7],
            [0.3, 0.3, 0.9, 0.9, 0.9, 0.5],
            [0.9, 0.59, 0.95, 0.2, 0.9, 0.5],
            [0.7, 0.7, 0.7, 0.7, 0.1, 0.5],
        ]
        .map(|s| weakest(&room(s)))
        .into();
        assert_eq!(weak, [None, Some("size"), Some("clean"), Some("function")]);
        let c = content();
        let named = |garden: bool, kind: Option<f64>| {
            let mut r = room([0.0; 6]);
            (r.garden, r.kind) = (garden, kind);
            room_name(&c, &r)
        };
        assert_eq!(
            [
                named(true, None),
                named(false, Some(0.0)),
                named(false, Some(1.0)),
                named(false, None),
                named(false, Some(7.0))
            ],
            ["Garden", "Kitchen", "den", "Spare room", "Spare room"]
        );
        let icons: Vec<String> = [0.0, 3.0, 8.0, 9.0, 12.0, 16.0, 17.0, 23.0, 24.0, 40.0]
            .map(|s| room_icon(&c, s))
            .into();
        assert_eq!(
            icons,
            [
                "icon.category.garden",
                "icon.category.garden",
                "icon.room.kitchen",
                "icon.room.kitchen",
                "icon.room.kitchen",
                "icon.ui.room",
                "icon.ui.room",
                "icon.ui.room",
                "icon.ui.room",
                "icon.ui.room"
            ]
        );
    }

    fn layout() -> SnapshotLayout {
        SnapshotLayout {
            header_len: 1.0,
            sim_stride: 8.0,
            max_sims: 4.0,
            header: HeaderLayout::default(),
            sim: SimLayout {
                id: 0.0,
                social: 1.0,
                role: 2.0,
                outcome: 3.0,
                thought: Some(4.0),
                thought_subject: Some(5.0),
                call: Some(6.0),
                ..SimLayout::default()
            },
            ..SnapshotLayout::default()
        }
    }

    #[test]
    fn a_bubble_shows_the_topic_the_reaction_a_thought_a_line_said_and_a_name_called_only_when_it_changes()
     {
        let mut c = content();
        c.socials = serde_json::from_str(
            r#"[{"id":"chat","label":"Chat","category":"friendly","icon":"icon.social.chat"},{"id":"fight","label":"Fight","category":"mean","icon":"icon.social.fight"}]"#,
        )
        .unwrap();
        c.needs = serde_json::from_value(serde_json::json!([])).unwrap();
        let roster: Vec<SimInfo> = Vec::new();
        let l = layout();
        // Row 0 starts a fight; row 1 hasn't reacted yet; row 2 thinks of a loved kitchen; row 3 off screen.
        let mut snap = vec![4.0f32];
        for row in [
            [0, 2, 1, 0, 0, 0, 0],
            [1, 2, 2, 0, 0, 0, 0],
            [2, 0, 0, 0, 5, 9, 0],
            [3, 1, 1, 0, 0, 0, 0],
        ] {
            snap.extend(row.map(|v| v as f32));
            snap.push(0.0);
        }
        let head = |i: usize| (i != 3).then_some([i as f64, 1.0, 0.0]);
        let project = |x: f64, y: f64, _: f64| Some([x * 100.0, y * 10.0]);
        let mut b = Bubbles::default();
        assert!(b.update(0.0, (&snap, &l), &c, &roster, &head, &project));
        let shown: Vec<(&str, &str, bool)> = b
            .shown()
            .map(|b| (b.key.as_str(), b.tone.as_str(), b.thought))
            .collect();
        assert_eq!(
            shown,
            [
                ("icon.social.fight", "topic", false),
                ("icon.room.kitchen", "good", true)
            ]
        );
        // Nothing moved: nothing changed.
        let g = b.generation;
        assert!(!b.update(16.0, (&snap, &l), &c, &roster, &head, &project));
        assert_eq!(b.generation, g);
        // The fight goes badly for row 1 (outcome 2): angry; a line said by row 3 (off screen: not shown).
        snap[1 + 8 + 3] = 2.0;
        b.say(3.0, "Hello", 1000.0, 16.0);
        b.update(32.0, (&snap, &l), &c, &roster, &head, &project);
        assert_eq!(b.list[1].key, "icon.bubble.angry");
        assert_eq!(b.list[1].tone, "angry");
        assert_eq!(b.list[1].popped, 32.0);
        assert!(!b.list[3].visible);
        // A line said by row 2 while it thinks: words in the thought bubble; gone after its time.
        b.say(2.0, "Nice", 100.0, 32.0);
        b.update(48.0, (&snap, &l), &c, &roster, &head, &project);
        assert_eq!(b.list[2].text, "Nice");
        b.update(200.0, (&snap, &l), &c, &roster, &head, &project);
        assert_eq!(b.list[2].text, "");
        // The fight over: rows 0 and 1 hide.
        for i in [0, 1] {
            snap[1 + i * 8 + 1] = 0.0;
        }
        b.update(220.0, (&snap, &l), &c, &roster, &head, &project);
        assert_eq!(b.shown().count(), 1);
    }

    /// A spoken line (a subtitle) wraps inside its bubble, which is never wider than `.bubble-body.has-text`'s
    /// 240 px (`theme.css`); a short one keeps the bubble at its words' width.
    #[test]
    fn a_line_said_wraps_in_its_bubble() {
        use client_ui::kit::{Canvas, Ui};
        let font = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/assets/fonts/Inter.ttf"
        );
        let text = client_ui::text::Text::new(std::fs::read(font).expect("the font file"))
            .expect("a font");
        let mut ui = Ui::new(text);
        let canvas = Canvas {
            width: 1280.0,
            height: 720.0,
            ratio: 1.0,
        };
        let line = "Oh look, Finn, the apples by the fence are ripe at last.";
        let tags = RoomTags::default();
        let mut boxes = |said: &str| {
            let bubbles = Bubbles {
                list: vec![Bubble {
                    text: said.into(),
                    tone: "topic".into(),
                    visible: true,
                    at: [640.0, 300.0],
                    ..Bubble::default()
                }],
                generation: said.len() as u64,
                ..Bubbles::default()
            };
            ui.invalidate();
            ui.frame(0.0, canvas, || 0.0, &mut |b| {
                build(b, &bubbles, &tags, 0, &|_| None)
            });
            let words = ui
                .tree
                .placed()
                .find(|(_, e)| e.label.is_some())
                .map(|(p, _)| p.rect)
                .expect("the line");
            let body = ui
                .tree
                .placed()
                .filter(|(p, _)| p.rect[2] > 0.0 && p.rect[0] <= words[0] && p.rect[2] <= 240.5)
                .map(|(p, _)| p.rect)
                .fold([0.0f32; 4], |a, r| if r[2] > a[2] { r } else { a });
            (words, body)
        };
        let (words, body) = boxes(line);
        assert!(words[2] <= 216.5, "the words keep to the bubble: {words:?}");
        assert!(words[3] > 30.0, "two lines or more: {words:?}");
        assert!(
            body[2] <= 240.5 && body[3] >= words[3] + 14.0 - 0.5,
            "the bubble holds them: {body:?} {words:?}"
        );
        // (Centred over the head.)
        assert!((body[0] + body[2] / 2.0 - 640.0).abs() < 1.0, "{body:?}");
        let (short, _) = boxes("Hello");
        assert!(
            short[2] < 60.0 && short[3] < 22.0,
            "one short line: {short:?}"
        );
    }

    #[test]
    fn a_bubble_has_its_tail_and_stays_whole_on_the_canvas() {
        use client_ui::kit::{Canvas, Ui};
        use client_ui::layout::Paint;
        let font = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/assets/fonts/Inter.ttf"
        );
        let text = client_ui::text::Text::new(std::fs::read(font).expect("the font file"))
            .expect("a font");
        let mut ui = Ui::new(text);
        let canvas = Canvas {
            width: 1280.0,
            height: 720.0,
            ratio: 1.0,
        };
        let tags = RoomTags::default();
        let mut now = 0.0;
        let mut frame = |at: [f64; 2], thought: bool| {
            let bubbles = Bubbles {
                list: vec![Bubble {
                    text: "Oh look, the apples are ripe.".into(),
                    tone: "topic".into(),
                    thought,
                    visible: true,
                    at,
                    ..Bubble::default()
                }],
                generation: (at[0] + at[1] * 7.0) as u64 + u64::from(thought),
                ..Bubbles::default()
            };
            // (A second of frames: its pop-in done.)
            now += 1000.0;
            for t in [now, now + 500.0] {
                ui.invalidate();
                ui.frame(t, canvas, || 0.0, &mut |b| {
                    build(b, &bubbles, &tags, 0, &|_| None)
                });
            }
            let body = ui
                .tree
                .placed()
                .filter(|(p, e)| p.rect[2] > 100.0 && e.look.radius > 0.0)
                .map(|(p, _)| p.rect)
                .next();
            let tail = ui
                .tree
                .placed()
                .filter(|(_, e)| matches!(e.look.paint, Paint::Mask(_)))
                .map(|(p, _)| p.rect)
                .next();
            (body, tail)
        };
        // Over a head in the middle: the body 10 px over it, the tail under the body pointing at the head.
        let (body, tail) = frame([640.0, 400.0], false);
        let (body, tail) = (body.expect("the body"), tail.expect("the tail"));
        assert!((body[1] + body[3] - 390.0).abs() < 0.5, "{body:?}");
        assert!(
            (tail[0] + tail[2] / 2.0 - 640.0).abs() < 0.5
                && tail[1] < 390.0
                && tail[1] + tail[3] > 395.0,
            "{tail:?}"
        );
        // A thought trails its puffs instead.
        assert!(frame([640.0, 400.0], true).1.expect("the puffs")[2] > 15.0);
        // A head at the top and at the side of the canvas: the bubble is all on it.
        for at in [[640.0, 4.0], [3.0, 300.0], [1278.0, 30.0]] {
            let body = frame(at, false).0.expect("the body");
            assert!(
                body[0] >= 0.0 && body[1] >= 0.0 && body[0] + body[2] <= 1280.0,
                "{at:?}: {body:?}"
            );
        }
        // A head off the canvas: no bubble.
        assert_eq!(frame([640.0, -20.0], false), (None, None));
    }
}
