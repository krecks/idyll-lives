//! The mirrors' held reflections (`render/pc/mirrors.ts`): which glasses get a reflection (`pick`), how often one is
//! drawn again by its glass's size on screen (`mirror_period`), and whether a frame must look again at all (`due`):
//! a reflection is drawn again when it was marked (`dirty`: the light, the lamps, things placed or moving), the
//! camera moved since it was drawn, or a resident in its view moved; at the preset's `rate` at most, a small glass at
//! most `SMALL_RATE` times a second. Who a view shows is found again while anyone moves, even in frames that do not
//! draw: one walking into a view nobody was in would stay out of it otherwise.

/// Mirrors further from the camera than this (m) aren't worth a reflection.
pub const RANGE: f64 = 40.0;
/// Milliseconds a reflection's target is kept once no mirror uses it.
pub const KEEP_MS: f64 = 10_000.0;
/// Metres a resident's box may lie outside a mirror's view and still be drawn.
pub const MARGIN: f64 = 0.3;
/// A resident's box round their head top: half its width, and how far it reaches down (m).
pub const RESIDENT_HALF: f64 = 0.4;
pub const RESIDENT_DOWN: f64 = 1.9;
/// A glass of `SMALL_SHARE` of the screen or less draws at most `SMALL_RATE` times a second, one of `BIG_SHARE` or
/// more in every frame something in it changed.
pub const SMALL_SHARE: f64 = 0.02;
pub const BIG_SHARE: f64 = 0.15;
pub const SMALL_RATE: f64 = 12.0;
/// Milliseconds a draw may come before it is due.
pub const EARLY: f64 = 4.0;
/// The camera counts as moved past this change (relative) in any of its view × projection's numbers.
pub const STILL: f64 = 1e-5;
/// Residents a reflection can tell apart (`shows`, a bit each).
pub const MAX_RESIDENTS: usize = 64;

/// The least time (ms) between two draws of a reflection whose glass covered `share` of the screen, under a preset's
/// `period` (0: none).
pub fn mirror_period(share: f64, period: f64) -> f64 {
    let t = ((share - SMALL_SHARE) / (BIG_SHARE - SMALL_SHARE)).clamp(0.0, 1.0);
    period.max(1000.0 / SMALL_RATE * (1.0 - t))
}

/// Residents as last posed: head tops (x, y, z a row, game space), which are drawn, whether any moved this frame.
#[derive(Clone, Copy)]
pub struct Residents<'a> {
    pub heads: &'a [f32],
    pub visible: &'a [u8],
    pub posed: bool,
}

/// A held reflection.
#[derive(Clone, Debug)]
pub struct Reflection {
    /// When its next draw is due (ms).
    pub due: f64,
    /// Marked to draw again.
    pub dirty: bool,
    /// A glass still shows it (its mirror kept this slot at the last pick).
    pub shown: bool,
    /// The game camera's view × projection when it was last drawn.
    pub drawn_view_proj: [f32; 16],
    /// The glass's share of the screen when last drawn.
    pub share: f64,
    /// Its view's planes (x, y, z, d; inside positive): the glass's five, or fewer.
    pub planes: [[f32; 4]; 5],
    pub plane_count: usize,
    /// The resident rows it shows (a bit each), and whether anyone.
    pub shows: u64,
    pub shows_anyone: bool,
}

impl Default for Reflection {
    fn default() -> Reflection {
        Reflection {
            due: 0.0,
            dirty: true,
            shown: false,
            drawn_view_proj: [0.0; 16],
            share: 0.0,
            planes: [[0.0; 4]; 5],
            plane_count: 0,
            shows: 0,
            shows_anyone: false,
        }
    }
}

impl Reflection {
    /// What can be seen through a glass (its `centre`, `normal` and `corners`, game space) from `eye` (`view5`): the
    /// four planes from the eye's mirror image through its edges, and the glass's own.
    pub fn view_through(
        &mut self,
        centre: [f64; 3],
        n: [f64; 3],
        corners: &[[f64; 3]; 4],
        eye: [f64; 3],
    ) {
        let c = centre;
        let behind = (0..3).map(|k| (eye[k] - c[k]) * n[k]).sum::<f64>();
        let image: [f64; 3] = std::array::from_fn(|k| eye[k] - 2.0 * behind * n[k]);
        // A point surely seen: past the glass's middle on the line from the image.
        let seen: [f64; 3] = std::array::from_fn(|k| 2.0 * c[k] - image[k]);
        let mut k = 0;
        for i in 0..4 {
            let a: [f64; 3] = std::array::from_fn(|j| corners[i][j] - image[j]);
            let b: [f64; 3] = std::array::from_fn(|j| corners[(i + 1) % 4][j] - image[j]);
            let p = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let length = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            if length < 1e-9 {
                continue;
            }
            let mut p = p.map(|v| v / length);
            let mut d = -(p[0] * image[0] + p[1] * image[1] + p[2] * image[2]);
            if p[0] * seen[0] + p[1] * seen[1] + p[2] * seen[2] + d < 0.0 {
                (p, d) = (p.map(|v| -v), -d);
            }
            self.planes[k] = [p[0] as f32, p[1] as f32, p[2] as f32, d as f32];
            k += 1;
        }
        let d = -(n[0] * c[0] + n[1] * c[1] + n[2] * c[2]);
        self.planes[k] = [n[0] as f32, n[1] as f32, n[2] as f32, d as f32];
        self.plane_count = k + 1;
    }

    /// Which of the first `count` residents stand where the glass shows them (`shows`).
    pub fn sees_residents(&mut self, residents: Option<Residents>, count: usize) {
        self.shows = 0;
        self.shows_anyone = false;
        let Some(r) = residents else { return };
        for i in 0..count.min(MAX_RESIDENTS) {
            if r.visible.get(i).is_none_or(|v| *v == 0) {
                continue;
            }
            let [x, y, z] = [0, 1, 2].map(|k| f64::from(r.heads[i * 3 + k]));
            let lo = [x - RESIDENT_HALF, y - RESIDENT_DOWN, z - RESIDENT_HALF];
            let hi = [x + RESIDENT_HALF, y + 0.1, z + RESIDENT_HALF];
            if reaches(&self.planes[..self.plane_count], lo, hi, MARGIN) {
                self.shows |= 1 << i;
                self.shows_anyone = true;
            }
        }
    }

    /// The camera moved since it was drawn, or a resident in its view did.
    pub fn seen_moving(&self, view_proj: &[f32; 16], residents: Option<Residents>) -> bool {
        !same(view_proj, &self.drawn_view_proj, STILL)
            || (self.shows_anyone && residents.is_some_and(|r| r.posed))
    }

    /// In a frame that picks: whether to draw it now (marked, or the camera, its glass's `face` moved or a resident
    /// in view did; and due), its next due time set. `period`: the preset's (ms, 0: none); `moved`: its glass moved.
    pub fn draw_now(
        &mut self,
        now: f64,
        period: f64,
        stale: bool,
        moved: bool,
        view_proj: &[f32; 16],
        residents: Option<Residents>,
    ) -> bool {
        if stale || moved || self.seen_moving(view_proj, residents) {
            self.dirty = true;
        }
        if !self.dirty || now < self.due - EARLY {
            return false;
        }
        // Steady at its rate while it keeps changing; after a still spell, not two draws in a row.
        let every = mirror_period(self.share, period);
        self.due = (self.due + every).max(now + every * 0.75);
        true
    }

    /// Drawn now for `view_proj`.
    pub fn drawn(&mut self, view_proj: &[f32; 16]) {
        self.drawn_view_proj = *view_proj;
        self.dirty = false;
    }
}

/// Whether this frame can find anything to draw again (a frame that can't skips the picking): a reflection is due,
/// and it was marked while a glass still shows it, or the camera moved since it was drawn, or a resident in its view
/// (as it is now) did. None held: the glasses have to be picked again.
pub fn due(
    pool: &mut [Option<Reflection>],
    now: f64,
    view_proj: &[f32; 16],
    residents: Option<Residents>,
    count: usize,
) -> bool {
    let mut held = false;
    for r in pool.iter_mut().flatten() {
        held = true;
        if now < r.due - EARLY {
            continue;
        }
        if r.shown && residents.is_some_and(|r| r.posed) {
            r.sees_residents(residents, count);
        }
        if (r.dirty && r.shown) || r.seen_moving(view_proj, residents) {
            return true;
        }
    }
    !held
}

/// A mirror as the pick sees it: its distance from the eye, how far the eye stands in front of its glass (along
/// its normal), whether its glass is on screen; its slot (None: no reflection).
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub distance: f64,
    pub facing: f64,
    pub on_screen: bool,
    pub slot: Option<usize>,
}

/// Gives the `slots` reflections to the nearest mirrors on screen facing the camera within `RANGE`, each chosen mirror
/// keeping its slot where it can (no flicker as the order changes). `order`: scratch.
pub fn pick(items: &mut [Candidate], slots: usize, order: &mut Vec<usize>) {
    order.clear();
    order.extend((0..items.len()).filter(|&i| {
        let c = &items[i];
        c.facing > 0.0 && c.distance < RANGE && c.on_screen
    }));
    order.sort_by(|&a, &b| items[a].distance.total_cmp(&items[b].distance));
    order.truncate(slots);
    let mut free = [true; 8];
    for (i, c) in items.iter_mut().enumerate() {
        match c.slot {
            Some(s) if order.contains(&i) => free[s] = false,
            _ => c.slot = None,
        }
    }
    for &i in order.iter() {
        if items[i].slot.is_none() {
            let s = free.iter().position(|f| *f);
            if let Some(s) = s {
                free[s] = false;
            }
            items[i].slot = s;
        }
    }
}

/// Whether the box `lo`–`hi` reaches into every plane (inside positive), with `margin` to spare.
pub fn reaches(planes: &[[f32; 4]], lo: [f64; 3], hi: [f64; 3], margin: f64) -> bool {
    planes.iter().all(|p| {
        let [x, y, z, d] = p.map(f64::from);
        let far = x * if x >= 0.0 { hi[0] } else { lo[0] }
            + y * if y >= 0.0 { hi[1] } else { lo[1] }
            + z * if z >= 0.0 { hi[2] } else { lo[2] }
            + d;
        far >= -margin * (x * x + y * y + z * z).sqrt()
    })
}

/// Whether two matrices are the same to within `still` (relative).
pub fn same(a: &[f32; 16], b: &[f32; 16], still: f64) -> bool {
    a.iter().zip(b).all(|(a, b)| {
        let (a, b) = (f64::from(*a), f64::from(*b));
        (a - b).abs() <= still * a.abs().max(1.0)
    })
}

#[cfg(test)]
mod tests {
    // `mirrorsDue.test.ts`, and the pick's slots.
    use super::*;

    #[test]
    fn a_resident_walking_into_a_held_reflection_nobody_was_in_draws_it_again() {
        let view_proj = [0.0; 16];
        // The view: in front of the glass (z > 0), one plane is enough here.
        let mut planes = [[0.0; 4]; 5];
        planes[0] = [0.0, 0.0, 1.0, 0.0];
        let r = Reflection {
            due: 0.0,
            dirty: false,
            shown: true,
            drawn_view_proj: view_proj,
            planes,
            plane_count: 1,
            ..Reflection::default()
        };
        let mut pool = [Some(r)];
        let mut due = |z: f32| {
            let heads = [0.0, 1.7, z];
            let residents = Residents {
                heads: &heads,
                visible: &[1],
                posed: true,
            };
            due(&mut pool, 1000.0, &view_proj, Some(residents), 1)
        };
        // Walking behind the glass, out of its view: nothing to draw.
        assert!(!due(-5.0));
        // Walking in front of it: drawn again.
        assert!(due(2.0));
    }

    #[test]
    fn a_reflection_draws_again_as_often_as_its_glass_is_big_never_more_often_than_the_rate() {
        // High (no rate): a small glass about 12 times a second, a big one in every frame, one between in between.
        assert!((mirror_period(0.01, 0.0) - 1000.0 / 12.0).abs() < 0.005);
        assert_eq!(mirror_period(0.5, 0.0), 0.0);
        let mid = mirror_period(0.085, 0.0);
        assert!(mid > 0.0 && mid < 1000.0 / 12.0);
        // Low and Medium (10 a second): their rate holds however big the glass.
        assert_eq!(mirror_period(0.01, 100.0), 100.0);
        assert_eq!(mirror_period(0.5, 100.0), 100.0);
    }

    #[test]
    fn the_nearest_glasses_on_screen_get_the_slots_and_keep_them_as_the_order_changes() {
        let c = |distance: f64| Candidate {
            distance,
            facing: 1.0,
            on_screen: true,
            slot: None,
        };
        let mut items = [
            c(5.0),
            c(3.0),
            c(50.0),
            Candidate {
                facing: -1.0,
                ..c(1.0)
            },
            c(4.0),
        ];
        let mut order = Vec::new();
        pick(&mut items, 2, &mut order);
        let slots = || items.map(|c| c.slot);
        assert_eq!(slots(), [None, Some(0), None, None, Some(1)]);
        // The first comes nearer than the last: it takes the last's slot, the second keeps its own.
        items[0].distance = 2.0;
        pick(&mut items, 2, &mut order);
        assert_eq!(items.map(|c| c.slot), [Some(1), Some(0), None, None, None]);
    }

    #[test]
    fn a_marked_reflection_draws_when_due_then_waits_its_period() {
        let vp = [0.0; 16];
        let mut r = Reflection {
            share: 0.01,
            ..Reflection::default()
        };
        assert!(r.draw_now(1000.0, 0.0, false, false, &vp, None));
        r.drawn(&vp);
        // Marked again at once: held to a small glass's 12 a second.
        assert!(!r.draw_now(1010.0, 0.0, true, false, &vp, None));
        assert!(r.draw_now(1000.0 + 1000.0 / 12.0, 0.0, false, false, &vp, None));
    }

    /// The view through a glass (1 m square at z = 0, facing +z) from an eye in front of it: one standing before it
    /// is shown, one behind the glass or far off to the side is not.
    #[test]
    fn a_glass_shows_only_who_stands_in_its_view() {
        let corners = [
            [-0.5, 1.0, 0.0],
            [0.5, 1.0, 0.0],
            [0.5, 2.0, 0.0],
            [-0.5, 2.0, 0.0],
        ];
        let mut r = Reflection::default();
        r.view_through([0.0, 1.5, 0.0], [0.0, 0.0, 1.0], &corners, [0.0, 1.6, 3.0]);
        assert_eq!(r.plane_count, 5);
        let heads = [0.0, 1.7, 1.5, 0.0, 1.7, -1.0, 9.0, 1.7, 1.0];
        let residents = Residents {
            heads: &heads,
            visible: &[1, 1, 1],
            posed: true,
        };
        r.sees_residents(Some(residents), 3);
        assert_eq!((r.shows, r.shows_anyone), (0b001, true));
    }
}
