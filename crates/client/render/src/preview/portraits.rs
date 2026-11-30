//! Head-and-shoulders portraits from the studio (`render/preview/portraits.ts`), drawn into the portraits' atlas.
//!
//! Requests are collected and drawn in batches: up to `BATCH` residents stand in a row far off to the side of the
//! stage (rows 1..), held still with a friendly face and eye contact, all put there at once (one build of the
//! studio's residents a batch). Once they have settled, a few portraits are drawn a frame (`Previews` says how many
//! the frame has room for), each by a camera of its own into a cell of the atlas. There is no read-back and no
//! encoding: the interface samples the atlas.
//!
//! What is on screen comes first (`Priority::Now`, in the order asked); the rest (`Idle`: drawn ahead of time, or a
//! face scrolled out of view) fills the batches after it. A request whose asker has gone (its `Signal`) is dropped if
//! it is not being drawn yet.

use super::atlas::Cell;
use client_base::household_types::Appearance;
use client_base::render_types::Shading;
use client_scene::characters::expressions::{LookAt, PartialFace, StageDirection};
use std::cell::Cell as Flag;
use std::rc::Rc;

/// Portrait size in pixels (shown at up to ~64 CSS px, so 2-3× for sharp HiDPI avatars).
pub const PORTRAIT_PX: u32 = 160;
/// Residents a batch stands in a row: about as many faces as step 2's list shows at once, so they come together.
pub const BATCH: usize = 32;
/// Portraits a frame at most (today's rate; the frame's room may say fewer).
pub const PER_FRAME: usize = 8;
const FIRST_ROW: usize = 1;
pub const ROW_X: f64 = 40.0;
pub const ROW_SPACING: f64 = 3.0;
/// Frames posed before drawing (heads settle; the camera and eye contact use them).
const SETTLE_FRAMES: u32 = 3;
/// Give up on a batch whose residents never become ready (ms).
const READY_TIMEOUT: f64 = 20_000.0;
pub const FOV: f32 = 0.3;
/// The camera a little to the side (towards the key light) and above the eyes.
const ANGLE: f64 = 0.28;
/// Framing for a resident whose head top is at `REF_TOP` (m): half the height in view and how far below the crown
/// its centre is. Both scale with the resident, so height does not change the picture.
const FRAME_HALF: f64 = 0.22;
const FRAME_DROP: f64 = 0.176;
const REF_TOP: f64 = 1.78;

/// A look the studio draws (`render/types.ts` `SimLook`).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub gender: String,
    pub appearance: Appearance,
    /// The resident's id: an older save's outfit and face come from it.
    pub id: Option<f64>,
}

/// A resident in the studio (`studio.ts` `Row`). `yaw` 0 faces the camera (+z).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub look: Look,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    /// Emotion code (content emotion index + 1; 0: none) and mood 0..1, as the game sends them.
    pub emotion: f64,
    pub mood: f64,
    /// Drawn with the close-up body (the creator's stage).
    pub close_up: bool,
}

impl Row {
    pub fn standing(look: Look, x: f64) -> Row {
        Row {
            look,
            x,
            z: 0.0,
            yaw: 0.0,
            emotion: 0.0,
            mood: 0.8,
            close_up: false,
        }
    }
}

/// Cache key: everything that changes the picture (the look's own face is in its appearance) and the shading; not
/// the height (framing follows the head) and not the voice. Without garments or a face of its own the look takes
/// them from the id (older saves), so the id is in the key then.
/// (Its text is not today's `JSON.stringify`: it is only compared in this page, nothing is kept between visits.)
pub fn look_key(look: &Look, shading: Shading) -> String {
    let mut a = serde_json::to_value(&look.appearance).unwrap_or_default();
    if let Some(m) = a.as_object_mut() {
        m.remove("height");
        m.remove("voice");
    }
    let legacy = look.appearance.top.is_none() || look.appearance.face.is_none();
    let id = if legacy { look.id.unwrap_or(0.0) } else { -1.0 };
    format!("{}|{a}|{id}|{shading:?}", look.gender)
}

/// `now`: on screen (drawn first, in the order asked); `idle`: drawn ahead of time, or out of view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Priority {
    #[default]
    Now,
    Idle,
}

/// An asker that may go away (today's `AbortSignal`): aborted, its request is answered with nothing.
#[derive(Clone, Debug, Default)]
pub struct Signal(Rc<Flag<bool>>);

impl Signal {
    pub fn abort(&self) {
        self.0.set(true);
    }

    pub fn aborted(&self) -> bool {
        self.0.get()
    }
}

/// A request's handle: its answer comes from `Portraits::answers`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ticket(pub u64);

/// What the studio does for the queue (`Studio`, or a stand-in in tests).
pub trait Stand {
    /// Several rows at once, built together (None empties a row).
    fn set_rows(&mut self, rows: Vec<(usize, Option<Row>)>);
    /// Row `i`'s head top (m), when it is drawn.
    fn head_top(&self, row: usize) -> Option<f64>;
    fn direct(&mut self, row: usize, dir: Option<Rc<StageDirection>>);
    /// Every row's look is built.
    fn ready(&self) -> bool;
}

struct Job {
    key: String,
    look: Look,
    priority: Priority,
    waiters: Vec<(Ticket, Option<Signal>)>,
}

struct Batch {
    jobs: Vec<Job>,
    started: f64,
    frames: u32,
    next: usize,
    posed: bool,
    cams: Vec<[f64; 3]>,
}

/// A portrait to draw this frame: from `eye` at `target` (game space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    /// Its place in the batch.
    pub index: usize,
    pub eye: [f32; 3],
    pub target: [f32; 3],
}

#[derive(Default)]
pub struct Portraits {
    queue: Vec<Job>,
    batch: Option<Batch>,
    tickets: u64,
    answers: Vec<(Ticket, Option<Cell>)>,
}

impl Portraits {
    /// The portrait of `look` under `key` (drawn in a coming batch). Answered through `answers`: the atlas' cell,
    /// or nothing (the asker went, the studio failed). Already aborted: answered with nothing, never queued.
    pub fn request(
        &mut self,
        key: &str,
        look: &Look,
        priority: Priority,
        signal: Option<&Signal>,
    ) -> Ticket {
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        if signal.is_some_and(Signal::aborted) {
            self.answers.push((ticket, None));
            return ticket;
        }
        let waiter = (ticket, signal.cloned());
        let in_batch = self
            .batch
            .as_mut()
            .and_then(|b| b.jobs.iter_mut().find(|j| j.key == key));
        if let Some(job) = in_batch {
            job.waiters.push(waiter);
        } else if let Some(job) = self.queue.iter_mut().find(|j| j.key == key) {
            job.waiters.push(waiter);
            if priority == Priority::Now {
                job.priority = Priority::Now;
            }
        } else {
            self.queue.push(Job {
                key: key.to_string(),
                look: look.clone(),
                priority,
                waiters: vec![waiter],
            });
        }
        ticket
    }

    /// The answers since the last call (withdrawn askers' among them).
    pub fn answers(&mut self) -> Vec<(Ticket, Option<Cell>)> {
        self.sweep();
        std::mem::take(&mut self.answers)
    }

    /// Requests waiting or being drawn.
    pub fn busy(&self) -> bool {
        !self.queue.is_empty() || self.batch.is_some()
    }

    /// Fails every request (the studio is unavailable).
    pub fn fail_all(&mut self) {
        let batch = self.batch.take().map(|b| b.jobs).unwrap_or_default();
        for job in self.queue.drain(..).chain(batch) {
            self.answers
                .extend(job.waiters.into_iter().map(|(t, _)| (t, None)));
        }
    }

    /// Withdrawn askers answered with nothing; a queued look nobody waits for any more is dropped.
    fn sweep(&mut self) {
        let answers = &mut self.answers;
        let mut gone = |job: &mut Job| {
            job.waiters.retain(|(t, s)| {
                let aborted = s.as_ref().is_some_and(Signal::aborted);
                if aborted {
                    answers.push((*t, None));
                }
                !aborted
            });
        };
        if let Some(b) = &mut self.batch {
            b.jobs.iter_mut().for_each(&mut gone);
        }
        self.queue.iter_mut().for_each(&mut gone);
        self.queue.retain(|j| !j.waiters.is_empty());
    }

    /// Before posing: starts the next batch, puts it on its rows (once), and points each camera at its resident.
    pub fn direct(&mut self, stand: &mut impl Stand, now: f64) {
        self.sweep();
        if self.batch.is_none() && !self.queue.is_empty() {
            self.start_batch(now);
        }
        let Some(b) = &mut self.batch else {
            return;
        };
        if !b.posed {
            pose(stand, b);
        }
        for j in 0..b.jobs.len() {
            let top = stand.head_top(FIRST_ROW + j).unwrap_or(1.75);
            let x = ROW_X + j as f64 * ROW_SPACING;
            // Framed from the collarbones to just above the crown.
            let k = top / REF_TOP;
            let ty = top - FRAME_DROP * k;
            let dist = (FRAME_HALF * k) / (f64::from(FOV) / 2.0).tan();
            b.cams[j] = [x + ANGLE.sin() * dist, ty + 0.06, ANGLE.cos() * dist];
        }
    }

    /// After posing: the portraits to draw in this frame, `room` at most (`PER_FRAME` at most). A batch whose
    /// residents never get ready is given up after `READY_TIMEOUT`.
    pub fn prepare(&mut self, stand: &mut impl Stand, now: f64, room: usize) -> Vec<Shot> {
        let Some(b) = &mut self.batch else {
            return Vec::new();
        };
        if !b.posed || b.next >= b.jobs.len() {
            return Vec::new();
        }
        if !stand.ready() {
            if now - b.started > READY_TIMEOUT {
                self.finish(stand, true);
            }
            return Vec::new();
        }
        b.frames += 1;
        if b.frames < SETTLE_FRAMES {
            return Vec::new();
        }
        let mut shots = Vec::new();
        while b.next < b.jobs.len() && shots.len() < room.min(PER_FRAME) {
            let j = b.next;
            b.next += 1;
            let top = stand.head_top(FIRST_ROW + j).unwrap_or(1.75);
            let target = [
                ROW_X + j as f64 * ROW_SPACING,
                top - FRAME_DROP * (top / REF_TOP),
                0.0,
            ];
            shots.push(Shot {
                index: j,
                eye: b.cams[j].map(|v| v as f32),
                target: target.map(|v| v as f32),
            });
        }
        shots
    }

    /// The batch stands still on its rows (posed and settled): posing it again changes nothing.
    pub fn settled(&self) -> bool {
        self.batch
            .as_ref()
            .is_some_and(|b| b.posed && b.frames >= SETTLE_FRAMES)
    }

    /// Portrait `index` and those after it, prepared but not drawn (the frame had no room): drawn in a coming frame.
    pub fn unprepare(&mut self, index: usize) {
        if let Some(b) = &mut self.batch {
            b.next = b.next.min(index);
        }
    }

    /// The key of the batch's portrait `index` (for the atlas).
    pub fn key_of(&self, index: usize) -> Option<&str> {
        Some(self.batch.as_ref()?.jobs.get(index)?.key.as_str())
    }

    /// Portrait `index` of the batch is drawn into `cell` (None: there was no room): its askers are answered; the
    /// batch ends after its last.
    pub fn drawn(&mut self, stand: &mut impl Stand, index: usize, cell: Option<Cell>) {
        let Some(b) = &mut self.batch else {
            return;
        };
        if let Some(job) = b.jobs.get_mut(index) {
            self.answers
                .extend(job.waiters.drain(..).map(|(t, _)| (t, cell)));
        }
        if b.next >= b.jobs.len() && b.jobs.iter().all(|j| j.waiters.is_empty()) {
            self.finish(stand, false);
        }
    }

    /// Ends the batch and empties its rows; on failure, unanswered requests get nothing.
    fn finish(&mut self, stand: &mut impl Stand, failed: bool) {
        let Some(b) = self.batch.take() else {
            return;
        };
        for job in b.jobs.iter() {
            if failed {
                self.answers
                    .extend(job.waiters.iter().map(|(t, _)| (*t, None)));
            }
        }
        for j in 0..b.jobs.len() {
            stand.direct(FIRST_ROW + j, None);
        }
        stand.set_rows((0..b.jobs.len()).map(|j| (FIRST_ROW + j, None)).collect());
    }

    fn start_batch(&mut self, now: f64) {
        let queued = std::mem::take(&mut self.queue);
        let (mut jobs, idle): (Vec<Job>, Vec<Job>) = queued
            .into_iter()
            .partition(|j| j.priority == Priority::Now);
        jobs.extend(idle);
        self.queue = jobs.split_off(jobs.len().min(BATCH));
        self.batch = Some(Batch {
            cams: vec![[0.0; 3]; jobs.len()],
            jobs,
            started: now,
            frames: 0,
            next: 0,
            posed: false,
        });
    }
}

/// A friendly portrait face (`PORTRAIT_FACE`).
fn portrait_face() -> PartialFace {
    PartialFace {
        // (Today's `wide: 0.3` is no channel of the face: nothing reads it.)
        smile: Some(0.6),
        lid_l: Some(0.35),
        brow_up: Some(0.15),
        ..PartialFace::default()
    }
}

/// Puts the batch's residents on their rows (built together), still, with a friendly face and eye contact.
fn pose(stand: &mut impl Stand, b: &mut Batch) {
    b.posed = true;
    let rows = b
        .jobs
        .iter()
        .enumerate()
        .map(|(j, job)| {
            let row = Row::standing(job.look.clone(), ROW_X + j as f64 * ROW_SPACING);
            (FIRST_ROW + j, Some(row))
        })
        .collect();
    stand.set_rows(rows);
    for j in 0..b.jobs.len() {
        // (The eyes meet the camera where `direct` puts it this frame: the head top it frames from is a default
        // until the rows are posed, and after that within a few millimetres.)
        let x = ROW_X + j as f64 * ROW_SPACING;
        let dist = FRAME_HALF / (f64::from(FOV) / 2.0).tan();
        let dir = StageDirection {
            still: true,
            time: Some(0.6),
            face: Some(portrait_face()),
            look_at: Some(LookAt {
                x: x + ANGLE.sin() * dist,
                y: 1.75 - FRAME_DROP + 0.06,
                z: ANGLE.cos() * dist,
            }),
            hands: Some(0.6),
            ..StageDirection::default()
        };
        stand.direct(FIRST_ROW + j, Some(Rc::new(dir)));
    }
}

#[cfg(test)]
mod tests {
    //! portraitQueue.test.ts: the same cases on a stand-in studio (no GPU).
    use super::*;

    #[derive(Default)]
    struct Studio {
        built: Vec<Vec<(usize, Option<Row>)>>,
    }

    impl Stand for Studio {
        fn set_rows(&mut self, rows: Vec<(usize, Option<Row>)>) {
            self.built.push(rows);
        }
        fn head_top(&self, _: usize) -> Option<f64> {
            None
        }
        fn direct(&mut self, _: usize, _: Option<Rc<StageDirection>>) {}
        fn ready(&self) -> bool {
            true
        }
    }

    fn look(n: u32) -> Look {
        let a = serde_json::json!({ "body": "#5F86C9", "skin": format!("#{n:06}"), "hair": "#2B2320", "hairStyle": "short", "height": 1, "top": "top.tee", "face": {} });
        Look {
            gender: "female".into(),
            appearance: serde_json::from_value(a).expect("a look"),
            id: None,
        }
    }

    fn ask(p: &mut Portraits, n: u32, priority: Priority, signal: Option<&Signal>) -> Ticket {
        p.request(
            &look_key(&look(n), Shading::Soft),
            &look(n),
            priority,
            signal,
        )
    }

    /// The looks a batch put on its rows, by their skin's number.
    fn drawn(rows: &[(usize, Option<Row>)]) -> Vec<u32> {
        rows.iter()
            .filter_map(|(_, r)| r.as_ref())
            .map(|r| r.look.appearance.skin[1..].parse().expect("a number"))
            .collect()
    }

    #[test]
    fn faces_on_screen_are_drawn_first_the_rest_after_them_in_the_order_asked() {
        let mut p = Portraits::default();
        let mut s = Studio::default();
        ask(&mut p, 1, Priority::Idle, None);
        ask(&mut p, 2, Priority::Idle, None);
        ask(&mut p, 3, Priority::Now, None);
        ask(&mut p, 4, Priority::default(), None);
        // (The idle one asked for again from screen comes up with the others on it.)
        ask(&mut p, 2, Priority::Now, None);
        p.direct(&mut s, 0.0);
        assert_eq!(s.built.len(), 1);
        assert_eq!(drawn(&s.built[0]), [2, 3, 4, 1]);
    }

    #[test]
    fn a_batchs_sims_are_put_on_their_rows_together_one_build() {
        let mut p = Portraits::default();
        let mut s = Studio::default();
        for i in 1..=40 {
            ask(&mut p, i, Priority::Now, None);
        }
        p.direct(&mut s, 0.0);
        p.direct(&mut s, 16.0);
        p.direct(&mut s, 32.0);
        assert_eq!(s.built.len(), 1);
        assert_eq!(drawn(&s.built[0]).len(), 32);
    }

    #[test]
    fn a_face_that_went_away_isnt_drawn_and_its_asker_gets_nothing() {
        let mut p = Portraits::default();
        let mut s = Studio::default();
        let gone = Signal::default();
        let asked = ask(&mut p, 1, Priority::Now, Some(&gone));
        ask(&mut p, 2, Priority::Now, None);
        // (Asked twice, withdrawn once: still drawn for the other.)
        let twice = Signal::default();
        ask(&mut p, 3, Priority::Now, Some(&twice));
        ask(&mut p, 3, Priority::Now, None);
        gone.abort();
        twice.abort();
        let answers = p.answers();
        assert!(answers.contains(&(asked, None)), "{answers:?}");
        p.direct(&mut s, 0.0);
        assert_eq!(drawn(&s.built[0]), [2, 3]);
        // Already withdrawn: never queued.
        let late = Signal::default();
        late.abort();
        let t = ask(&mut p, 9, Priority::Now, Some(&late));
        assert_eq!(p.answers(), [(t, None)]);
        assert!(p.queue.is_empty());
    }

    /// Past the TS cases: a batch's portraits come a frame's room at a time after it settles, each asker is
    /// answered with its cell, and the rows are emptied after the last.
    #[test]
    fn a_batch_draws_in_the_frames_room_and_ends() {
        let mut p = Portraits::default();
        let mut s = Studio::default();
        let tickets: Vec<_> = (1..=10)
            .map(|i| ask(&mut p, i, Priority::Now, None))
            .collect();
        let mut per_frame = Vec::new();
        for f in 0..8 {
            p.direct(&mut s, f as f64 * 16.0);
            let shots = p.prepare(&mut s, f as f64 * 16.0, 4);
            per_frame.push(shots.len());
            for shot in shots {
                let cell = Cell {
                    index: shot.index as u16,
                    generation: 1,
                };
                p.drawn(&mut s, shot.index, Some(cell));
            }
        }
        assert_eq!(per_frame, [0, 0, 4, 4, 2, 0, 0, 0]);
        let answers = p.answers();
        assert_eq!(answers.iter().map(|a| a.0).collect::<Vec<_>>(), tickets);
        assert!(answers.iter().all(|a| a.1.is_some()));
        assert!(!p.busy());
        // Built once with the looks, then emptied.
        assert_eq!(s.built.len(), 2);
        assert!(s.built[1].iter().all(|(_, r)| r.is_none()));
    }
}
