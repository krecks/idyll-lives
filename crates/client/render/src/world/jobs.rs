//! A build's share of the thread (`PlayCanvasRenderer.ts` `pace`; interface.md 10): it runs for a slice of thread
//! time, then gives the frames a turn and goes on after the next one is drawn. In the client worker a build no
//! longer holds the page's thread, but it still holds the frames: the slices are today's.
//!
//! A build is a future (it waits for files); `Turns::pace` is its `await this.pace()`. The frame loop calls
//! `Frames::drawn` once a frame, which lets every build waiting for its turn go on.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// A world build's slice (ms of thread time) before it gives the frames a turn.
pub const BUILD_SLICE_MS: f64 = 8.0;
/// Once the camera roams (the street streams, or it settled on another lot): the frames go on moving behind the
/// build, and one it takes shows. The street's own streaming keeps to this too.
pub const ROAM_SLICE_MS: f64 = 4.0;
/// Behind the loading screen or the warm-up: nothing is seen and nothing roams (at 4 ms the first build ran a
/// quarter of the time; the bar still moves about 20 times a second).
pub const COVERED_SLICE_MS: f64 = 40.0;
/// The menus' town built again over itself (at 8 ms an edit's town took twice as long).
pub const AGAIN_SLICE_MS: f64 = 32.0;

/// What runs while a build asks for its slice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Running {
    /// The loading screen covers the view, or the warm-up runs.
    pub covered: bool,
    /// A world is being built (`ladder::Builds::building`).
    pub world: bool,
    /// The menus' town is being built; `again`: over one on screen.
    pub town: bool,
    pub again: bool,
    /// The camera roams: the street streams, or the roaming camera chose the lot in view.
    pub roaming: bool,
}

impl Running {
    /// The slice (ms); None: nothing is being built, so nothing is paced.
    pub fn slice(&self) -> Option<f64> {
        if !self.world && !self.town {
            return None;
        }
        Some(if self.covered {
            COVERED_SLICE_MS
        } else if !self.town && self.roaming {
            ROAM_SLICE_MS
        } else if self.town && self.again && !self.world {
            AGAIN_SLICE_MS
        } else {
            BUILD_SLICE_MS
        })
    }
}

/// The loading screen's steps of a world build (`onLoadStep`): the label and how far the bar is (0..1; the warm-up
/// takes 0.65 to 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadStep {
    Land,
    House,
    Street,
    Things,
    Residents,
    Birds,
}

impl LoadStep {
    pub fn label(self) -> &'static str {
        match self {
            LoadStep::Land => "Laying out the land",
            LoadStep::House => "Building the house",
            LoadStep::Street => "Building the street",
            LoadStep::Things => "Furnishing the house",
            LoadStep::Residents => "Bringing everyone home",
            LoadStep::Birds => "Finding the birds",
        }
    }

    pub fn share(self) -> f64 {
        match self {
            LoadStep::Land => 0.05,
            LoadStep::House => 0.2,
            LoadStep::Street => 0.35,
            LoadStep::Things => 0.45,
            LoadStep::Residents => 0.55,
            LoadStep::Birds => 0.6,
        }
    }
}

#[derive(Default)]
struct Waiting {
    drawn: u64,
    wakers: Vec<Waker>,
    /// Asks the loop for a frame (it may be idle: a still view draws none).
    ask: Option<Rc<dyn Fn()>>,
}

/// The frames as builds wait for them: `drawn` once a frame, `next` the turn a build gives.
#[derive(Clone, Default)]
pub struct Frames(Rc<RefCell<Waiting>>);

impl Frames {
    /// Frames of a loop that draws only when asked: `ask` is called when a build starts waiting for one.
    pub fn asking(ask: Rc<dyn Fn()>) -> Frames {
        Frames(Rc::new(RefCell::new(Waiting {
            ask: Some(ask),
            ..Waiting::default()
        })))
    }

    /// A frame passed: every build waiting for its turn goes on (after the frame's own work: a woken future runs
    /// when the loop next polls it).
    pub fn drawn(&self) {
        let mut w = self.0.borrow_mut();
        w.drawn += 1;
        for waker in w.wakers.drain(..) {
            waker.wake();
        }
    }

    /// Whether a build waits for a frame (the loop keeps frames coming while one does).
    pub fn waiting(&self) -> bool {
        !self.0.borrow().wakers.is_empty()
    }

    /// Done once the next frame passed.
    pub fn next(&self) -> NextFrame {
        NextFrame {
            frames: self.clone(),
            after: self.0.borrow().drawn,
        }
    }
}

pub struct NextFrame {
    frames: Frames,
    after: u64,
}

impl Future for NextFrame {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut w = self.frames.0.borrow_mut();
        if w.drawn > self.after {
            return Poll::Ready(());
        }
        w.wakers.push(cx.waker().clone());
        let ask = w.ask.clone();
        drop(w);
        if let Some(ask) = ask {
            ask();
        }
        Poll::Pending
    }
}

/// A build's turns: it runs until its slice is spent, then waits for a frame.
pub struct Turns {
    frames: Frames,
    /// The thread's clock (ms).
    clock: Rc<dyn Fn() -> f64>,
    start: Cell<f64>,
    /// Turns given, and the longest stretch (ms) between two.
    pub given: Cell<u32>,
    pub longest: Cell<f64>,
}

impl Turns {
    /// A build starting now.
    pub fn new(frames: Frames, clock: Rc<dyn Fn() -> f64>) -> Turns {
        let start = Cell::new(clock());
        Turns {
            frames,
            clock,
            start,
            given: Cell::new(0),
            longest: Cell::new(0.0),
        }
    }

    /// Whether `slice` ms of the thread are spent since the build started or last gave a turn.
    pub fn spent(&self, slice: f64) -> bool {
        (self.clock)() - self.start.get() >= slice
    }

    /// The build's `await pace()`: gives the frames a turn when its slice (`Running::slice`) is spent. (Whether a
    /// newer lot took its place meanwhile is the caller's to ask after it: `ladder::Builds::superseded`.)
    pub async fn pace(&self, slice: Option<f64>) {
        let Some(slice) = slice else {
            return;
        };
        if !self.spent(slice) {
            return;
        }
        self.turn().await;
    }

    /// Gives the frames a turn whatever was spent (before a piece of work that cannot be cut, to have a frame to itself).
    pub async fn turn(&self) {
        self.resumed();
        self.given.set(self.given.get() + 1);
        self.frames.next().await;
        self.start.set((self.clock)());
    }

    /// Back from waiting on something else (a file): the stretch run so far is noted and the slice starts again,
    /// as the frames went on meanwhile.
    pub fn resumed(&self) {
        let now = (self.clock)();
        self.longest
            .set(self.longest.get().max(now - self.start.get()));
        self.start.set(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slices_are_todays() {
        let r = Running::default();
        assert_eq!(r.slice(), None);
        let world = Running { world: true, ..r };
        assert_eq!(world.slice(), Some(8.0));
        assert_eq!(
            Running {
                roaming: true,
                ..world
            }
            .slice(),
            Some(4.0)
        );
        // Behind the loading screen whatever else.
        assert_eq!(
            Running {
                covered: true,
                roaming: true,
                ..world
            }
            .slice(),
            Some(40.0)
        );
        // The menus' town: 8 ms, 32 over itself, but not while a world builds too; never the roaming slice.
        let town = Running {
            town: true,
            roaming: true,
            ..r
        };
        assert_eq!(town.slice(), Some(8.0));
        assert_eq!(
            Running {
                again: true,
                ..town
            }
            .slice(),
            Some(32.0)
        );
        assert_eq!(
            Running {
                again: true,
                world: true,
                ..town
            }
            .slice(),
            Some(8.0)
        );
        assert_eq!(LoadStep::Land.share(), 0.05);
        assert_eq!(LoadStep::Birds.label(), "Finding the birds");
    }

    #[test]
    fn a_build_gives_a_turn_when_its_slice_is_spent() {
        let asked = Rc::new(Cell::new(0));
        let count = asked.clone();
        let frames = Frames::asking(Rc::new(move || count.set(count.get() + 1)));
        let now = Rc::new(Cell::new(0.0));
        let clock = now.clone();
        let turns = Turns::new(frames.clone(), Rc::new(move || clock.get()));
        let steps = Cell::new(0);
        // Five pieces of 3 ms each in 8 ms slices.
        let mut build = Box::pin(async {
            for _ in 0..5 {
                now.set(now.get() + 3.0);
                steps.set(steps.get() + 1);
                turns.pace(Some(8.0)).await;
            }
        });
        let mut cx = Context::from_waker(Waker::noop());
        // Three pieces (9 ms), then it waits for a frame.
        assert!(build.as_mut().poll(&mut cx).is_pending());
        assert_eq!((steps.get(), frames.waiting(), asked.get()), (3, true, 1));
        // Polled again before a frame passed: still waiting.
        assert!(build.as_mut().poll(&mut cx).is_pending());
        assert_eq!(steps.get(), 3);
        frames.drawn();
        assert!(!frames.waiting());
        // The slice starts again after the frame: the last two pieces (6 ms) run through.
        now.set(now.get() + 16.0);
        assert!(build.as_mut().poll(&mut cx).is_ready());
        drop(build);
        assert_eq!(
            (steps.get(), turns.given.get(), turns.longest.get()),
            (5, 1, 9.0)
        );
        // Nothing being built: never paced.
        let mut idle = Box::pin(turns.pace(None));
        assert!(idle.as_mut().poll(&mut cx).is_ready());
    }
}
