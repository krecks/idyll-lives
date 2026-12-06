//! Placing tags on screen: a port of web/src/game/tagLayout.ts (W0-106).

/// A rectangle on screen (CSS pixels): left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box {
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
}

/// At most this many households' tags are shown at once, the winners' apart.
pub const MOST_HOMES: usize = 8;
/// How far (CSS pixels, sideways moves counted 1.4 times) a tag may be moved from right above its lot to find room:
/// a nudge, less than a tag's height. Allowed a tag's height, the lots along a street stacked theirs into a column
/// down the left of the picture, each one's stem pointing at a lot it no longer stood over.
pub const MOST_SHIFT: f64 = 28.0;

/// One tag to place: in, its lot's point and size; out, where it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct TagSpot {
    /// The lot's point on screen: the stem's foot wants to be there.
    pub sx: f64,
    pub sy: f64,
    /// The tag's size, its stem in the height.
    pub w: f64,
    pub h: f64,
    /// Its kind's rank (the lower first).
    pub rank: f64,
    /// A household's tag: counted against `MOST_HOMES`.
    pub capped: bool,
    /// A winner: placed before every other tag, the lower first (the selected lot's 0, the hovered lot's 1 on the menus),
    /// and shown however far it has to move and whatever it covers; None for the rest.
    pub wins: Option<f64>,
    /// Shown last frame: placed before the others of its rank, so two tags of a kind don't trade places as the camera moves.
    pub held: bool,
    /// Out: where its stem's foot goes.
    pub x: f64,
    pub y: f64,
    /// Out: no room near its lot (or too many households' tags): hidden.
    pub crowded: bool,
}

/// The order tags are placed in: the winners, then by rank, each rank the tags held from last frame first, then from the bottom of the screen up.
pub fn tag_order(t: &TagSpot) -> f64 {
    match t.wins {
        Some(w) => (w - 100.0) * 1e5 - t.sy,
        None => t.rank * 1e4 - t.sy - if t.held { 5e3 } else { 0.0 },
    }
}

fn overlaps(a: &Box, b: &Box) -> bool {
    a.l < b.r && a.r > b.l && a.t < b.b && a.b > b.t
}

/// How far round its point (CSS pixels) a tag that doesn't win can stand: `MOST_SHIFT` sideways (counted 1.4 times)
/// and up or down, and a pixel more for rounding. Only what lies there can be in its way.
const REACH_X: f64 = MOST_SHIFT / 1.4 + 1.0;
const REACH_Y: f64 = MOST_SHIFT + 1.0;

/// Places `tags` inside `area` clear of `blocks` (the panels over the town), setting each one's `x`, `y` and
/// `crowded`. A winner is pulled inside the area and shown wherever it lands (unless the area has no room for it at
/// all); the others only where they fit, near their lot.
///
/// (Run every frame the town view moves: a tag that doesn't win is checked only against the boxes within its reach,
/// and of the spots tried for it only those it may move to, which places every tag where trying them all would.)
pub fn layout_tags(tags: &mut [TagSpot], area: &Box, blocks: &[Box]) {
    let mut order: Vec<usize> = (0..tags.len()).collect();
    order.sort_by(|&a, &c| {
        (tag_order(&tags[a]) - tag_order(&tags[c]))
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut done: Vec<Box> = Vec::new();
    // What may be in the way of the tag being placed: everything for a winner, else what lies within its reach.
    let mut near: Vec<Box> = Vec::new();
    let mut homes = 0usize;
    let clamp_x = |x: f64, w: f64| (area.l + w / 2.0).max(x).min(area.r - w / 2.0);
    let clamp_y = |y: f64, h: f64| (area.t + h).max(y).min(area.b);
    for idx in order {
        let tag = &mut tags[idx];
        let (w, h, sx, sy) = (tag.w, tag.h, tag.sx, tag.sy);
        let wins = tag.wins.is_some();
        // (The households' few are shown already: no need to look for room.)
        if !wins && tag.capped && homes >= MOST_HOMES {
            tag.x = sx;
            tag.y = sy;
            tag.crowded = true;
            continue;
        }
        near.clear();
        if wins {
            near.extend(done.iter().copied());
            near.extend(blocks.iter().copied());
        } else {
            let reach = Box {
                l: sx - REACH_X - w / 2.0,
                t: sy - REACH_Y - h,
                r: sx + REACH_X + w / 2.0,
                b: sy + REACH_Y,
            };
            near.extend(done.iter().filter(|o| overlaps(o, &reach)).copied());
            near.extend(blocks.iter().filter(|o| overlaps(o, &reach)).copied());
        }
        // The anchor (x, y) is the stem's foot: the box spans [x - w/2, x + w/2] x [y - h, y].
        let wx = clamp_x(sx, w);
        let wy = clamp_y(sy, h);
        // Inside the town's part of the screen (a tag taller or wider than that has nowhere to go).
        let inside = |x: f64, y: f64| {
            y - h >= area.t - 0.5
                && y <= area.b + 0.5
                && x - w / 2.0 >= area.l - 0.5
                && x + w / 2.0 <= area.r + 0.5
        };
        let free = |x: f64, y: f64| {
            if !inside(x, y) {
                return false;
            }
            let l = x - w / 2.0;
            let r = x + w / 2.0;
            let t = y - h;
            !near
                .iter()
                .any(|o| l < o.r && r > o.l && t < o.b && y > o.t)
        };
        // Vertical moves read better than sideways ones (the tag stays over its column).
        let shift = |x: f64, y: f64| (x - sx).abs() * 1.4 + (y - sy).abs();
        // Candidates: the wanted spot, and spots just beside every tag placed and every obstacle (above, below, left,
        // right and the diagonals); the free one nearest the lot wins.
        let mut x = wx;
        let mut y = wy;
        if !free(wx, wy) {
            let mut best = f64::INFINITY;
            // Tries the spot (`cx0`, `cy0`), clamped: taken if free and nearer the lot than the best so far.
            let mut try_at = |cx0: f64, cy0: f64, best: &mut f64| {
                let cx = clamp_x(cx0, w);
                let cy = clamp_y(cy0, h);
                let cost = shift(cx, cy);
                // (Only a winner may go further than `MOST_SHIFT`: the rest don't look there.)
                if cost < *best && (wins || cost <= MOST_SHIFT) && free(cx, cy) {
                    *best = cost;
                    x = cx;
                    y = cy;
                }
            };
            let around: Vec<Box> = if !done.is_empty() {
                done.iter().chain(blocks.iter()).copied().collect()
            } else {
                blocks.to_vec()
            };
            for o in &around {
                for i in 0..3 {
                    let cx = match i {
                        0 => wx,
                        1 => o.l - w / 2.0 - 3.0,
                        _ => o.r + w / 2.0 + 3.0,
                    };
                    // (A spot that far sideways costs more than the best, or than a tag that doesn't win may move, whatever its height.)
                    let across = (clamp_x(cx, w) - sx).abs() * 1.4;
                    if across >= best || (!wins && across > MOST_SHIFT) {
                        continue;
                    }
                    try_at(cx, wy, &mut best);
                    try_at(cx, o.t - 3.0, &mut best);
                    try_at(cx, o.b + h + 3.0, &mut best);
                }
            }
            // Crowded corner: combine edges of different boxes (rare, a little more work). For a tag that doesn't win,
            // only the edges within `MOST_SHIFT` of its point (a spot further either way costs more than that).
            if best == f64::INFINITY {
                let mut xs = vec![wx];
                let mut ys = vec![wy];
                for o in &around {
                    xs.push(o.l - w / 2.0 - 3.0);
                    xs.push(o.r + w / 2.0 + 3.0);
                }
                for o in &around {
                    ys.push(o.t - 3.0);
                    ys.push(o.b + h + 3.0);
                }
                if !wins {
                    xs.retain(|&cx| (clamp_x(cx, w) - sx).abs() * 1.4 <= MOST_SHIFT);
                    ys.retain(|&cy| (clamp_y(cy, h) - sy).abs() <= MOST_SHIFT);
                }
                for &cx in &xs {
                    for &cy in &ys {
                        try_at(cx, cy, &mut best);
                    }
                }
            }
        }
        tag.x = x;
        tag.y = y;
        tag.crowded = if wins {
            !inside(x, y)
        } else {
            !free(x, y) || shift(x, y) > MOST_SHIFT
        };
        if tag.crowded {
            continue;
        }
        if !wins && tag.capped {
            homes += 1;
        }
        done.push(Box {
            l: x - w / 2.0,
            t: y - h,
            r: x + w / 2.0,
            b: y,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: f64 = 1.0;
    const PARK: f64 = 3.0;
    const AREA: Box = Box {
        l: 0.0,
        t: 0.0,
        r: 1400.0,
        b: 900.0,
    };

    fn tag(sx: f64, sy: f64, rank: f64, wins: Option<f64>) -> TagSpot {
        TagSpot {
            sx,
            sy,
            w: 120.0,
            h: 50.0,
            rank,
            capped: rank == HOME,
            wins,
            held: false,
            x: 0.0,
            y: 0.0,
            crowded: false,
        }
    }

    #[test]
    fn order_winners_then_households_then_places() {
        let mut v = [
            tag(100.0, 300.0, PARK, None),
            tag(100.0, 200.0, HOME, None),
            tag(100.0, 800.0, PARK, None),
            tag(100.0, 100.0, PARK, Some(1.0)),
            tag(100.0, 700.0, HOME, None),
            tag(100.0, 50.0, PARK, Some(0.0)),
        ];
        v.sort_by(|a, b| (tag_order(a) - tag_order(b)).partial_cmp(&0.0).unwrap());
        let got: Vec<(f64, f64, Option<f64>)> = v.iter().map(|t| (t.sy, t.rank, t.wins)).collect();
        assert_eq!(
            got,
            vec![
                (50.0, PARK, Some(0.0)),
                (100.0, PARK, Some(1.0)),
                (700.0, HOME, None),
                (200.0, HOME, None),
                (800.0, PARK, None),
                (300.0, PARK, None),
            ]
        );
    }

    #[test]
    fn household_takes_room_from_place() {
        let mut v = vec![tag(500.0, 400.0, PARK, None), tag(510.0, 405.0, HOME, None)];
        layout_tags(&mut v, &AREA, &[]);
        assert!(!v[1].crowded);
        assert_eq!((v[1].x, v[1].y), (510.0, 405.0));
        assert!(v[0].crowded);
    }

    #[test]
    fn no_room_waits() {
        let mut row: Vec<TagSpot> = (0..8)
            .map(|i| tag(160.0, 200.0 + i as f64 * 30.0, HOME, None))
            .collect();
        layout_tags(&mut row, &AREA, &[]);
        let shown: Vec<&TagSpot> = row.iter().filter(|t| !t.crowded).collect();
        assert!(!shown.is_empty());
        assert!(shown.len() < row.len());
        for t in shown {
            assert!((t.x - t.sx).abs() * 1.4 + (t.y - t.sy).abs() <= MOST_SHIFT);
        }
    }

    #[test]
    fn most_homes_cap() {
        let mut v: Vec<TagSpot> = (0..MOST_HOMES + 6)
            .map(|i| {
                tag(
                    80.0 + (i % 8) as f64 * 160.0,
                    150.0 + (i / 8) as f64 * 400.0,
                    HOME,
                    None,
                )
            })
            .collect();
        let n = v.len();
        v.push(tag(700.0, 600.0, HOME, Some(1.0)));
        v.push(tag(1000.0, 600.0, HOME, Some(0.0)));
        v.push(tag(300.0, 600.0, PARK, None));
        v.push(tag(1300.0, 850.0, PARK, None));
        layout_tags(&mut v, &AREA, &[]);
        let shown: Vec<&TagSpot> = v[..n].iter().filter(|t| !t.crowded).collect();
        assert_eq!(shown.len(), MOST_HOMES);
        let min_shown = shown.iter().map(|t| t.sy).fold(f64::INFINITY, f64::min);
        let max_hidden = v[..n]
            .iter()
            .filter(|t| t.crowded)
            .map(|t| t.sy)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(min_shown >= max_hidden);
        assert!(!v[n].crowded);
        assert!(!v[n + 1].crowded);
        assert!(v[n + 2..].iter().all(|t| !t.crowded));
    }

    #[test]
    fn keeps_clear_of_panels() {
        let panel = Box {
            l: 0.0,
            t: 700.0,
            r: 600.0,
            b: 900.0,
        };
        let mut v = vec![
            tag(200.0, 800.0, HOME, None),
            tag(1395.0, 30.0, HOME, Some(1.0)),
        ];
        layout_tags(&mut v, &AREA, &[panel]);
        assert!(v[0].crowded);
        assert!(!v[1].crowded);
        assert!(v[1].x + 60.0 <= AREA.r);
        assert!(v[1].y - 50.0 >= AREA.t);
    }

    /// The layout as it was before it looked only within each tag's reach (every spot tried against every box).
    fn layout_every_box(tags: &mut [TagSpot], area: &Box, blocks: &[Box]) {
        let mut order: Vec<usize> = (0..tags.len()).collect();
        order.sort_by(|&a, &c| {
            (tag_order(&tags[a]) - tag_order(&tags[c]))
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut done: Vec<Box> = Vec::new();
        let mut homes = 0usize;
        let clamp_x = |x: f64, w: f64| (area.r - w / 2.0).min((area.l + w / 2.0).max(x));
        let clamp_y = |y: f64, h: f64| area.b.min((area.t + h).max(y));
        for idx in order {
            let tag = &mut tags[idx];
            let (w, h, sx, sy) = (tag.w, tag.h, tag.sx, tag.sy);
            let wins = tag.wins.is_some();
            if !wins && tag.capped && homes >= MOST_HOMES {
                tag.x = sx;
                tag.y = sy;
                tag.crowded = true;
                continue;
            }
            let wx = clamp_x(sx, w);
            let wy = clamp_y(sy, h);
            let inside = |x: f64, y: f64| {
                y - h >= area.t - 0.5
                    && y <= area.b + 0.5
                    && x - w / 2.0 >= area.l - 0.5
                    && x + w / 2.0 <= area.r + 0.5
            };
            let free = |x: f64, y: f64, done: &[Box]| {
                let b = Box {
                    l: x - w / 2.0,
                    t: y - h,
                    r: x + w / 2.0,
                    b: y,
                };
                inside(x, y)
                    && !blocks.iter().any(|o| overlaps(&b, o))
                    && !done.iter().any(|o| overlaps(&b, o))
            };
            let shift = |x: f64, y: f64| (x - sx).abs() * 1.4 + (y - sy).abs();
            let (mut x, mut y) = (wx, wy);
            if !free(wx, wy, &done) {
                let mut best = f64::INFINITY;
                let mut try_at = |cx0: f64, cy0: f64| {
                    let cx = clamp_x(cx0, w);
                    let cy = clamp_y(cy0, h);
                    let cost = shift(cx, cy);
                    if cost < best && (wins || cost <= MOST_SHIFT) && free(cx, cy, &done) {
                        best = cost;
                        x = cx;
                        y = cy;
                    }
                };
                let around: Vec<Box> = done.iter().chain(blocks.iter()).copied().collect();
                for o in &around {
                    for cx in [wx, o.l - w / 2.0 - 3.0, o.r + w / 2.0 + 3.0] {
                        for cy in [wy, o.t - 3.0, o.b + h + 3.0] {
                            try_at(cx, cy);
                        }
                    }
                }
                drop(try_at);
                if best == f64::INFINITY {
                    let mut xs = vec![wx];
                    let mut ys = vec![wy];
                    for o in &around {
                        xs.extend([o.l - w / 2.0 - 3.0, o.r + w / 2.0 + 3.0]);
                        ys.extend([o.t - 3.0, o.b + h + 3.0]);
                    }
                    for &cx in &xs {
                        for &cy in &ys {
                            let (cx, cy) = (clamp_x(cx, w), clamp_y(cy, h));
                            let cost = shift(cx, cy);
                            if cost < best && (wins || cost <= MOST_SHIFT) && free(cx, cy, &done) {
                                best = cost;
                                x = cx;
                                y = cy;
                            }
                        }
                    }
                }
            }
            tag.x = x;
            tag.y = y;
            tag.crowded = if wins {
                !inside(x, y)
            } else {
                !free(x, y, &done) || shift(x, y) > MOST_SHIFT
            };
            if tag.crowded {
                continue;
            }
            if !wins && tag.capped {
                homes += 1;
            }
            done.push(Box {
                l: x - w / 2.0,
                t: y - h,
                r: x + w / 2.0,
                b: y,
            });
        }
    }

    #[test]
    fn each_tag_goes_where_trying_every_spot_against_every_box_would_put_it() {
        use client_base::js::round;
        let mut rand = client_base::noise::mulberry32(11.0);
        let mut r = move || rand.next();
        let mut crowded = 0;
        let mut moved = 0;
        for _round in 0..120 {
            let at = |lo: f64, hi: f64, r: &mut dyn FnMut() -> f64| lo + r() * (hi - lo);
            let area = Box {
                l: 8.0,
                t: 8.0,
                r: at(600.0, 1912.0, &mut r),
                b: at(400.0, 1072.0, &mut r),
            };
            let blocks: Vec<Box> = (0..at(0.0, 5.0, &mut r).floor() as usize)
                .map(|_| {
                    let l = at(0.0, area.r, &mut r);
                    let t = at(0.0, area.b, &mut r);
                    Box {
                        l,
                        t,
                        r: l + at(40.0, 400.0, &mut r),
                        b: t + at(30.0, 200.0, &mut r),
                    }
                })
                .collect();
            let centres: Vec<(f64, f64)> = (0..1 + at(0.0, 4.0, &mut r).floor() as usize)
                .map(|_| {
                    (
                        at(-50.0, area.r + 50.0, &mut r),
                        at(-50.0, area.b + 50.0, &mut r),
                    )
                })
                .collect();
            let n = at(1.0, 120.0, &mut r).floor() as usize;
            let mut tags: Vec<TagSpot> = (0..n)
                .map(|i| {
                    let (cx, cy) = centres[i % centres.len()];
                    let spread = at(10.0, 400.0, &mut r);
                    let roll = r();
                    let rank = at(0.0, 6.0, &mut r).floor();
                    let sx = round(cx + at(-spread, spread, &mut r));
                    let sy = round(cy + at(-spread, spread, &mut r));
                    let w = round(at(30.0, 260.0, &mut r));
                    let h = round(at(14.0, 40.0, &mut r));
                    let wins = if roll < 0.04 {
                        Some(0.0)
                    } else if roll < 0.12 {
                        Some(1.0)
                    } else if roll < 0.15 {
                        Some(2.0)
                    } else {
                        None
                    };
                    TagSpot {
                        sx,
                        sy,
                        w,
                        h,
                        rank,
                        capped: rank == 1.0,
                        wins,
                        held: r() < 0.5,
                        x: 0.0,
                        y: 0.0,
                        crowded: false,
                    }
                })
                .collect();
            let mut again = tags.clone();
            layout_tags(&mut tags, &area, &blocks);
            layout_every_box(&mut again, &area, &blocks);
            for (t, a) in tags.iter().zip(&again) {
                assert_eq!((t.x, t.y, t.crowded), (a.x, a.y, a.crowded));
                if t.crowded {
                    crowded += 1;
                } else if t.x != t.sx || t.y != t.sy {
                    moved += 1;
                }
            }
        }
        // (The rounds crowd: many tags hidden, many moved to find room.)
        assert!(crowded > 400, "{crowded}");
        assert!(moved > 400, "{moved}");
    }

    // not ported: townTags "ranks: ..." needs ui/town/tags (tagRank, TAG_RANK)
    // not ported: townTags "the household's own always show ..." needs ui/town/tags (tagRank)
    // not ported: townTags "a tag at the screen's edge ..." needs ui/town/tags (tagRank)
    // not ported: townTags "your people take the room before the places ..." needs ui/town/tags (tagRank)
    // not ported: townTags "a tag shown last frame keeps its place ..." needs ui/town/tags (tagRank)
    // not ported: townTags "the winners in their order ..." needs ui/town/tags (tagRank)
}
