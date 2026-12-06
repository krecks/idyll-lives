//! The sun's shadow map's redraw policy (`render/pc/sunShadows.ts`): a fixed square round the viewed lot, drawn
//! again only when something in it changed (`moved`: the sun's step, a thing placed, the walls; `posed`: what moves
//! on its own, at the preset's `shadowRate`); a car or a resident moving counts only near the square (`reaches`).
//! The menus' town follows the view and draws every frame.
//!
//! The still casters' picture is kept apart (pass 5a): a redraw for what moves alone copies it into the map and
//! draws only the movers over it (5b); the picture is drawn again first when something in it changed (`moved`, the
//! light's view, the map, a still caster that came, went or moved), each such redraw counted by why (`Draws`).
//! `fit_square` holds the light's view through the fit's float noise, so orbiting never redraws the picture.

use std::collections::{BTreeMap, HashMap};

/// How far (m) past the square's edge a moving caster can still throw its shadow into the map.
pub const CASTER_REACH: f64 = 8.0;
/// How far the light's view × projection may differ, element by element, and still be the picture's.
pub const VIEW_NOISE: f64 = 1e-6;
/// How far (m) the light's view may lie across the light, and by what share its size may differ, and be the same.
pub const ACROSS_NOISE: f64 = 1e-3;
pub const HEIGHT_NOISE: f64 = 1e-5;
/// Metres a caster may lie past the depth the picture was drawn with and still be within it.
pub const FIT_NOISE: f64 = 0.05;

/// Why the still casters' picture was drawn again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Still {
    Moved,
    View,
    Depth,
    Map,
    List,
    Key,
    Count,
    Box,
}

impl Still {
    pub const ALL: [Still; 8] = [
        Still::Moved,
        Still::View,
        Still::Depth,
        Still::Map,
        Still::List,
        Still::Key,
        Still::Count,
        Still::Box,
    ];
    pub fn name(self) -> &'static str {
        [
            "moved", "view", "depth", "map", "list", "key", "count", "box",
        ][self as usize]
    }
}

/// Redraws since the page opened: of the still casters too (`whole`), of only what moves; why the picture was drawn
/// again, and on which draw (`by`: "why name").
#[derive(Clone, Debug, Default)]
pub struct Draws {
    pub whole: u32,
    pub moving: u32,
    pub why: [u32; 8],
    pub by: BTreeMap<String, u32>,
}

impl Draws {
    pub fn why(&self, w: Still) -> u32 {
        self.why[w as usize]
    }
}

/// A still caster as the picture sees it: its id (the batch or instance), its name (for `by`), its copies, its box
/// (centre, half extents), and its cast key (a keyed draw's: the parked cars' and bikes', whose copies stand all over
/// town: the same while the copies that can cast into the map are; None: not keyed).
#[derive(Clone, Copy, Debug)]
pub struct Caster<'a> {
    pub id: u64,
    pub name: &'a str,
    pub count: u32,
    pub centre: [f64; 3],
    pub half: [f64; 3],
    pub key: Option<f64>,
}

/// What the picture was drawn of.
#[derive(Default)]
struct Drawn {
    view_proj: [f32; 16],
    map: Option<u64>,
    ids: Vec<u64>,
    index: HashMap<u64, usize>,
    rows: Vec<(u32, [f64; 6], Option<f64>)>,
}

/// The light's view as fitted: where it stands, its way (unit), its half height and its far plane (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightView {
    pub at: [f64; 3],
    pub dir: [f64; 3],
    pub height: f64,
    pub far: f64,
}

/// The view the still casters' picture was last drawn with in full (`fit_square`). `fresh`: the next fit is taken
/// as it comes.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub view: LightView,
    pub across: [f64; 3],
    pub lo: f64,
    pub hi: f64,
    pub valid: bool,
    pub fresh: bool,
}

impl Default for Fit {
    fn default() -> Fit {
        Fit {
            view: LightView {
                at: [0.0; 3],
                dir: [0.0; 3],
                height: 0.0,
                far: 0.0,
            },
            across: [0.0; 3],
            lo: 0.0,
            hi: 0.0,
            valid: false,
            fresh: true,
        }
    }
}

/// The light's view `view` as just fitted to the square's casters (its near plane 0.1 m before the nearest along
/// the light, its far 0.1 m past the furthest): the one the picture was drawn with while it differs from it only by
/// float noise and its casters lie within that one's depth; else this one (and remembered).
pub fn fit_square(fit: &mut Fit, view: &mut LightView) {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let along = dot(view.at, view.dir);
    let lo = along + 0.1;
    let hi = along + view.far - 0.1;
    let across: [f64; 3] = std::array::from_fn(|k| view.at[k] - view.dir[k] * along);
    let d: f64 = (0..3)
        .map(|k| (across[k] - fit.across[k]).powi(2))
        .sum::<f64>()
        .sqrt();
    if !fit.fresh
        && fit.valid
        && fit.view.dir == view.dir
        && d <= ACROSS_NOISE
        && (view.height - fit.view.height).abs() <= fit.view.height * HEIGHT_NOISE
        && lo >= fit.lo - FIT_NOISE
        && hi <= fit.hi + FIT_NOISE
    {
        *view = fit.view;
        return;
    }
    *fit = Fit {
        view: *view,
        across,
        lo,
        hi,
        valid: true,
        fresh: false,
    };
}

pub struct SunShadows {
    /// Milliseconds between pose-driven redraws (0: every change), and when the last was made.
    interval: f64,
    last_draw: f64,
    pending: bool,
    /// A redraw asked for this frame (PlayCanvas's `SHADOWUPDATE_THISFRAME`): `take_redraw` reads and clears it.
    now: bool,
    overview: bool,
    /// The square on the ground (game space): x0, z0, x1, z1.
    ground: [f64; 4],
    /// The still casters' picture is kept (`?diag=wholeshadows` off), and what moves is told (`movers`).
    pub still: bool,
    pub movers: bool,
    pub draws: Draws,
    /// The picture is drawn again at the next redraw.
    whole: bool,
    pub fit: Fit,
    drawn: Drawn,
}

impl SunShadows {
    /// `rate`: pose-driven redraws a second at most (`QualitySettings.shadowRate`; 0: every change).
    pub fn new(rate: f64) -> SunShadows {
        SunShadows {
            interval: if rate > 0.0 {
                1000.0 / rate.min(240.0)
            } else {
                0.0
            },
            last_draw: f64::NEG_INFINITY,
            pending: false,
            now: false,
            overview: false,
            ground: [-30.0, -30.0, 30.0, 30.0],
            still: true,
            movers: true,
            draws: Draws::default(),
            whole: true,
            fit: Fit::default(),
            drawn: Drawn::default(),
        }
    }

    /// The square round the viewed lot: its middle (game space) and half side (m). Drawn again at once.
    pub fn set_square(&mut self, x: f64, z: f64, radius: f64, now: f64) {
        self.ground = [x - radius, z - radius, x + radius, z + radius];
        self.moved(true, now);
    }

    /// Whether a caster moving at (x, z) could change the map: within `CASTER_REACH` (+ `slack`) m of the square
    /// (always in the menus' town).
    pub fn reaches(&self, x: f64, z: f64, slack: f64) -> bool {
        let [x0, z0, x1, z1] = self.ground;
        let r = CASTER_REACH + slack;
        self.overview || (x >= x0 - r && x <= x1 + r && z >= z0 - r && z <= z1 + r)
    }

    /// The menus' town (drawn every frame, `realtime`) or the game.
    pub fn set_overview(&mut self, on: bool, now: f64) {
        self.overview = on;
        self.moved(true, now);
    }

    /// Drawn in every frame (the menus' town).
    pub fn realtime(&self) -> bool {
        self.overview
    }

    /// Something in the map changed: drawn again, the picture too; `urgent` (the sun, the walls, a thing placed) at
    /// once, else at the shadow rate.
    pub fn moved(&mut self, urgent: bool, now: f64) {
        self.whole = true;
        self.fit.fresh = true;
        self.redraw(urgent, now);
    }

    /// What moves on its own moved where it casts into the map: drawn again at the shadow rate, over the picture.
    pub fn posed(&mut self, now: f64) {
        if !self.still || !self.movers {
            self.whole = true;
            self.fit.fresh = true;
        }
        self.redraw(false, now);
    }

    fn redraw(&mut self, urgent: bool, now: f64) {
        if self.overview {
            return;
        }
        if self.interval <= 0.0 || urgent || now - self.last_draw >= self.interval {
            self.pending = false;
            self.last_draw = now;
            self.now = true;
        } else {
            self.pending = true;
        }
    }

    /// A redraw is still to come: held back to the rate, or asked for and not drawn yet (a held frame waits for it).
    pub fn waiting(&self) -> bool {
        self.pending || self.now
    }

    /// Each frame: a pose redraw held back draws once the interval has passed.
    pub fn frame(&mut self, now: f64) {
        if !self.pending || now - self.last_draw < self.interval {
            return;
        }
        self.pending = false;
        self.last_draw = now;
        self.now = true;
    }

    /// The next redraw draws the still casters' picture again (what `still_pass` will say first).
    pub fn whole(&self) -> bool {
        self.whole
    }

    /// Whether the map is drawn in this frame (the pass then calls `still_pass`); clears the ask.
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.now) || self.overview
    }

    /// Whether the sun's pass is drawn as two: the still casters' picture, then what moves.
    pub fn splits(&self, cascades: u32) -> bool {
        self.still && self.movers && !self.overview && cascades == 1
    }

    /// Before the sun's pass: the still casters (`still`, those not moving on their own) seen through `view_proj`
    /// into map `map` (an id, new whenever the map is made again: its size or format). Some(why): the picture is to
    /// be drawn again first; None: only copied. Either way the movers are drawn over the copy after; counted.
    pub fn still_pass(
        &mut self,
        view_proj: &[f32; 16],
        map: u64,
        still: &[Caster],
    ) -> Option<Still> {
        let change = if self.whole {
            Some(Still::Moved)
        } else {
            self.still_change(view_proj, map, still)
        };
        match change {
            Some(w) => {
                self.remember(view_proj, map, still);
                self.draws.whole += 1;
                self.draws.why[w as usize] += 1;
            }
            None => self.draws.moving += 1,
        }
        self.whole = false;
        change
    }

    fn still_change(&mut self, view_proj: &[f32; 16], map: u64, still: &[Caster]) -> Option<Still> {
        let d = &self.drawn;
        if d.map != Some(map) {
            return Some(Still::Map);
        }
        // (The fit's float noise as the camera moves isn't a change. The third row is the depth.)
        for k in 0..16 {
            if f64::from((view_proj[k] - d.view_proj[k]).abs()) > VIEW_NOISE {
                return Some(if k % 4 == 2 {
                    Still::Depth
                } else {
                    Still::View
                });
            }
        }
        if d.ids.len() != still.len() {
            let name = still
                .iter()
                .find(|c| !d.index.contains_key(&c.id))
                .map(|c| c.name)
                .or_else(|| {
                    d.ids
                        .iter()
                        .find(|id| !still.iter().any(|c| c.id == **id))
                        .map(|_| "?")
                });
            return Some(self.changed_by(Still::List, name));
        }
        for (i, c) in still.iter().enumerate() {
            // (In whatever order they were culled: depths are depths whatever order they are drawn in.)
            let j = if d.ids[i] == c.id {
                Some(i)
            } else {
                d.index.get(&c.id).copied()
            };
            let Some(j) = j else {
                return Some(self.changed_by(Still::List, Some(c.name)));
            };
            let (count, b, key) = d.rows[j];
            if let Some(k) = c.key {
                if Some(k) != key {
                    return Some(self.changed_by(Still::Key, Some(c.name)));
                }
                continue;
            }
            if c.count != count {
                return Some(self.changed_by(Still::Count, Some(c.name)));
            }
            if b != [
                c.centre[0],
                c.centre[1],
                c.centre[2],
                c.half[0],
                c.half[1],
                c.half[2],
            ] {
                return Some(self.changed_by(Still::Box, Some(c.name)));
            }
        }
        None
    }

    fn changed_by(&mut self, w: Still, name: Option<&str>) -> Still {
        let name = name.filter(|n| !n.is_empty()).unwrap_or("?");
        *self
            .draws
            .by
            .entry(format!("{} {name}", w.name()))
            .or_insert(0) += 1;
        w
    }

    fn remember(&mut self, view_proj: &[f32; 16], map: u64, still: &[Caster]) {
        let d = &mut self.drawn;
        d.view_proj = *view_proj;
        d.map = Some(map);
        d.ids.clear();
        d.index.clear();
        d.rows.clear();
        for (i, c) in still.iter().enumerate() {
            d.ids.push(c.id);
            d.index.insert(c.id, i);
            d.rows.push((
                c.count,
                [
                    c.centre[0],
                    c.centre[1],
                    c.centre[2],
                    c.half[0],
                    c.half[1],
                    c.half[2],
                ],
                c.key,
            ));
        }
    }

    /// The device was lost: the picture with it.
    pub fn restored(&mut self) {
        self.whole = true;
        self.fit.fresh = true;
    }
}

#[cfg(test)]
mod tests {
    // `shadowSquare.test.ts`.
    use super::*;

    #[test]
    fn a_caster_reaches_it_in_the_square_or_near_it_not_across_town() {
        let mut s = SunShadows::new(0.0);
        s.set_square(100.0, 200.0, 40.0, 0.0);
        assert!(s.reaches(130.0, 230.0, 0.0));
        assert!(s.reaches(60.0, 160.0, 0.0));
        // Just outside, within reach of a long shadow; further out, not.
        assert!(s.reaches(140.0 + CASTER_REACH - 1.0, 200.0, 0.0));
        assert!(!s.reaches(140.0 + CASTER_REACH + 1.0, 200.0, 0.0));
        assert!(!s.reaches(100.0, 160.0 - CASTER_REACH - 1.0, 0.0));
        assert!(!s.reaches(500.0, 500.0, 0.0));
    }

    #[test]
    fn a_moved_caster_draws_it_again_a_pose_at_the_shadow_rate() {
        let mut s = SunShadows::new(10.0);
        s.set_square(100.0, 200.0, 40.0, 1000.0);
        assert!(s.take_redraw());
        // A caster moving right after: held back for the rate, drawn once it has passed.
        s.moved(false, 1000.0);
        assert!(s.waiting());
        assert!(!s.take_redraw());
        s.frame(1000.0);
        assert!(!s.take_redraw());
        s.frame(1110.0);
        assert!(s.waiting());
        assert!(s.take_redraw());
        assert!(!s.waiting());
        // The sun, the walls, a thing placed: at once.
        s.moved(true, 1110.0);
        assert!(s.take_redraw());
    }

    #[test]
    fn in_the_menus_town_everything_counts() {
        let mut s = SunShadows::new(0.0);
        s.set_overview(true, 0.0);
        assert!(s.reaches(9000.0, 9000.0, 0.0));
    }

    /// The pass as the renderer draws it: the casters culled (`visible`), those that move (`movers`); its log.
    struct Split {
        s: SunShadows,
        view_proj: [f32; 16],
        map: u64,
        visible: Vec<Caster<'static>>,
        movers: Vec<u64>,
    }

    const HOUSE: u64 = 1;
    const BODY: u64 = 2;
    const TREE: u64 = 3;

    fn caster(id: u64, x: f64) -> Caster<'static> {
        Caster {
            id,
            name: "",
            count: 1,
            centre: [x, 0.5, 0.0],
            half: [0.5; 3],
            key: None,
        }
    }

    /// A light looking straight down from (x, 50, 0), ortho 30 high: its view × projection (x and y rows).
    fn light(x: f64) -> [f32; 16] {
        let mut m = [0.0; 16];
        m[0] = (1.0 / 30.0) as f32;
        m[9] = (-1.0 / 30.0) as f32;
        m[6] = 1.0;
        m[12] = (-x / 30.0) as f32;
        m[14] = -50.0;
        m[15] = 1.0;
        m
    }

    impl Split {
        fn new() -> Split {
            let mut s = SunShadows::new(0.0);
            s.set_square(0.0, 0.0, 30.0, 0.0);
            Split {
                s,
                view_proj: light(0.0),
                map: 1,
                visible: vec![caster(HOUSE, 0.0), caster(BODY, 0.0), caster(TREE, 10.0)],
                movers: vec![BODY],
            }
        }

        fn name(id: u64) -> &'static str {
            match id {
                HOUSE => "house",
                TREE => "tree",
                _ => "body",
            }
        }

        fn draw(&mut self) -> Vec<String> {
            let still: Vec<Caster> = self
                .visible
                .iter()
                .filter(|c| !self.movers.contains(&c.id))
                .copied()
                .collect();
            let mut log = Vec::new();
            if self
                .s
                .still_pass(&self.view_proj, self.map, &still)
                .is_some()
            {
                let names: Vec<&str> = still.iter().map(|c| Self::name(c.id)).collect();
                log.push(format!("still: {}", names.join(" ")));
            }
            log.push("copy still → map".into());
            let moving: Vec<&str> = self
                .visible
                .iter()
                .filter(|c| self.movers.contains(&c.id))
                .map(|c| Self::name(c.id))
                .collect();
            log.push(format!("map: {}", moving.join(" ")));
            log
        }

        fn tree(&mut self) -> &mut Caster<'static> {
            self.visible.iter_mut().find(|c| c.id == TREE).unwrap()
        }
    }

    #[test]
    fn the_first_redraw_draws_the_still_casters_into_their_picture_a_pose_only_copies_it() {
        let mut p = Split::new();
        assert_eq!(
            p.draw(),
            ["still: house tree", "copy still → map", "map: body"]
        );
        p.s.posed(0.0);
        assert_eq!(p.draw(), ["copy still → map", "map: body"]);
        assert_eq!(
            p.visible.iter().map(|c| c.id).collect::<Vec<_>>(),
            [HOUSE, BODY, TREE]
        );
        let d = &p.s.draws;
        assert_eq!((d.whole, d.moving), (1, 1));
        assert_eq!(
            (d.why(Still::Moved), d.why(Still::View), d.why(Still::Depth)),
            (1, 0, 0)
        );
    }

    #[test]
    fn anything_else_drawn_again_first_a_thing_moved_a_still_caster_moved_or_went_the_light_turned()
    {
        let mut p = Split::new();
        p.draw();
        p.s.moved(false, 0.0);
        assert_eq!(p.draw()[0], "still: house tree");
        p.tree().centre[0] += 1.0;
        p.s.posed(0.0);
        assert_eq!(p.draw()[0], "still: house tree");
        p.visible.pop();
        p.s.posed(0.0);
        assert_eq!(p.draw()[0], "still: house");
        p.view_proj = light(1.0);
        p.s.posed(0.0);
        assert_eq!(p.draw()[0], "still: house");
        // The fit's float noise (as the camera turns) is no change.
        p.view_proj = light(1.0 + 1e-9);
        p.s.posed(0.0);
        assert_eq!(p.draw(), ["copy still → map", "map: body"]);
        // Nor the same casters culled in another order.
        let last = p.visible.pop().unwrap();
        p.visible.insert(0, last);
        p.s.posed(0.0);
        assert_eq!(p.draw(), ["copy still → map", "map: body"]);
        // Each redraw of the picture counted by the first check that failed, and the draw it failed on.
        let d = &p.s.draws;
        let why = [Still::Moved, Still::List, Still::Box, Still::View].map(|w| d.why(w));
        assert_eq!(why, [2, 1, 1, 1]);
        let by: Vec<(&str, u32)> = d.by.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(by, [("box ?", 1), ("list ?", 1)]);
    }

    #[test]
    fn a_draw_with_a_cast_key_is_drawn_again_only_when_its_key_changes() {
        let mut p = Split::new();
        p.tree().key = Some(1.0);
        p.draw();
        // A bike ridden off across town: fewer copies, another box, the same ones in the map.
        p.tree().count = 3;
        p.tree().centre[0] += 40.0;
        p.s.posed(0.0);
        assert_eq!(p.draw(), ["copy still → map", "map: body"]);
        // One in the map ridden off.
        p.tree().key = Some(2.0);
        p.s.posed(0.0);
        assert_eq!(p.draw()[0], "still: house tree");
    }

    // `shadowSquare.test.ts`'s "the picture is drawn the same way up as the map" guarded PlayCanvas's bottom-up
    // target (drawn with Y flipped on WebGPU). wgpu has one texture origin, so the rule left is the one beside it:
    // a picture is used only with the map it was drawn for.
    #[test]
    fn the_picture_is_drawn_again_for_a_map_made_again() {
        let mut p = Split::new();
        p.draw();
        p.map = 2;
        p.s.posed(0.0);
        assert_eq!(p.draw()[0], "still: house tree");
        assert_eq!(p.s.draws.why(Still::Map), 1);
    }

    #[test]
    fn without_what_moves_to_ask_or_the_picture_off_the_pass_is_one() {
        let mut p = Split::new();
        assert!(p.s.splits(1));
        p.s.movers = false;
        assert!(!p.s.splits(1));
    }

    /// The light's view as fitted: turned by `pitch` (−70° or −71°) and 30° about y (PlayCanvas's `forward` and
    /// `right` for those Euler angles, from the TS), the square's middle at (100, 0, −40).
    struct Light {
        fit: Fit,
        dir: [f64; 3],
    }

    const RIGHT: [f64; 3] = [
        0.8660253998985324,
        -2.775557598925154e-17,
        -0.5000000067305869,
    ];
    const DIR_70: [f64; 3] = [-0.171010077693927, -0.9396926202776495, -0.2961981308564289];
    const DIR_71: [f64; 3] = [
        -0.1627840878021707,
        -0.9455185714052529,
        -0.28195030038321445,
    ];
    const CENTRE: [f64; 3] = [100.0, 0.0, -40.0];

    impl Light {
        /// As the fit leaves it: 0.1 m before the nearest caster along the light, `noise` m off across it.
        fn culled(&mut self, lo: f64, hi: f64, noise: f64) -> LightView {
            let dir = self.dir;
            let c_dot = CENTRE[0] * dir[0] + CENTRE[1] * dir[1] + CENTRE[2] * dir[2];
            let at =
                std::array::from_fn(|k| CENTRE[k] + RIGHT[k] * noise + dir[k] * (lo - 0.1 - c_dot));
            let mut view = LightView {
                at,
                dir,
                height: 32.0 * (1.0 + noise / 10.0),
                far: hi - lo + 0.2,
            };
            fit_square(&mut self.fit, &mut view);
            view
        }
    }

    #[test]
    fn the_first_fit_is_taken_the_same_view_after_while_it_differs_by_float_noise() {
        let mut l = Light {
            fit: Fit::default(),
            dir: DIR_70,
        };
        let first = l.culled(-50.0, 60.0, 0.0);
        assert_eq!(first.height, 32.0);
        assert!((first.far - 110.2).abs() < 5e-10);
        assert_eq!(l.culled(-40.0, 55.0, 3e-5), first);
        assert_eq!(l.culled(-50.03, 60.02, -2e-6), first);
    }

    #[test]
    fn its_own_when_a_caster_lies_out_of_it_the_view_moved_or_the_sun_turned_or_drawn_in_full() {
        let mut l = Light {
            fit: Fit::default(),
            dir: DIR_70,
        };
        let first = l.culled(-50.0, 60.0, 0.0);
        assert!((l.culled(-50.0, 61.0, 0.0).far - 111.2).abs() < 5e-10);
        assert!((l.culled(-50.0, 60.5, 0.0).far - 111.2).abs() < 5e-10);
        assert_ne!(l.culled(-50.0, 60.0, 0.04).at, first.at);
        l.dir = DIR_71;
        assert!((l.culled(-50.0, 60.0, 0.0).far - 110.2).abs() < 5e-10);
        l.fit.fresh = true;
        assert!((l.culled(-50.0, 50.0, 0.0).far - 100.2).abs() < 5e-10);
    }
}
