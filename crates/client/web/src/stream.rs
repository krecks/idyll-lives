//! The order in which assets download (port of web/src/assets/stream.ts, A-05). Loads someone is waiting for (the
//! viewed lot, the model in hand, catalog pictures) run at once; files fetched ahead of time (`prefetch`, or a
//! `background` load) wait until none of those is running and go two at a time, so they never hold up what is on
//! screen. A plan (`plan`) says what this session will fetch, so the HUD can show the streamed share.
//!
//! The scheduler and the plan are plain Rust over a downloader the caller hands in (`Stream::new`), so the order is
//! tested natively; `Stream::web` is the browser's (`fetch::download`).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use crate::fetch::FetchError;

/// Background downloads at once.
pub const BACKGROUND_PARALLEL: usize = 2;
/// Foreground downloads at once (a loading screen's plan: mostly small files).
pub const FOREGROUND_PARALLEL: usize = 8;
/// Tries per file in one load: the first, and one more after a stall or a network error.
pub const TRIES: usize = 2;

/// A ranking of the waiting files (lower first).
pub type Rank = Rc<dyn Fn(&str) -> f64>;
pub type LocalFut<T> = Pin<Box<dyn Future<Output = T>>>;
/// Downloads a file (its key, without the build's query) with a priority, `"high"` or `"low"`.
pub type Downloader = Rc<dyn Fn(String, &'static str) -> LocalFut<Result<(), FetchError>>>;
/// Runs a future on its own (`wasm_bindgen_futures::spawn_local` in the browser).
pub type Spawn = Rc<dyn Fn(LocalFut<()>)>;

/// A waiting load's turn: set when the queue lets it start.
#[derive(Default)]
struct Turn {
    started: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Future for &Turn {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.started.get() {
            Poll::Ready(())
        } else {
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

struct Waiter {
    url: Option<String>,
    order: usize,
    turn: Rc<Turn>,
}

#[derive(Default)]
struct Queue {
    foreground: usize,
    background: usize,
    waiting: Vec<Waiter>,
    asked: usize,
    rank: Option<Rank>,
}

/// The queue: foreground loads hold the background ones back.
#[derive(Clone, Default)]
pub struct Scheduler(Rc<RefCell<Queue>>);

struct Counted(Scheduler, bool);

impl Drop for Counted {
    fn drop(&mut self) {
        {
            let mut q = (self.0).0.borrow_mut();
            if self.1 {
                q.foreground -= 1
            } else {
                q.background -= 1
            }
        }
        self.0.next();
    }
}

impl Scheduler {
    /// Runs a load someone is waiting for; background downloads hold back while it runs.
    pub async fn foreground<T>(&self, load: impl Future<Output = T>) -> T {
        self.0.borrow_mut().foreground += 1;
        let _count = Counted(self.clone(), true);
        load.await
    }

    /// Runs a load nobody is waiting for: it waits until no foreground load is running, a couple at a time.
    /// `url`, if known, is what `reprioritize` ranks it by.
    pub async fn background<T>(&self, load: impl Future<Output = T>, url: Option<&str>) -> T {
        let turn = Rc::new(Turn::default());
        {
            let mut q = self.0.borrow_mut();
            let order = q.asked;
            q.asked += 1;
            q.waiting.push(Waiter {
                url: url.map(str::to_string),
                order,
                turn: turn.clone(),
            });
        }
        self.next();
        (&*turn).await;
        let _count = Counted(self.clone(), false);
        load.await
    }

    /// Orders the files waiting to stream by `by` (lower first; ties and files it does not know, infinity, in the
    /// order asked). None: in the order asked again.
    pub fn reprioritize(&self, by: Option<Rank>) {
        self.0.borrow_mut().rank = by;
    }

    fn next(&self) {
        loop {
            let turn = {
                let mut q = self.0.borrow_mut();
                if q.foreground != 0 || q.background >= BACKGROUND_PARALLEL || q.waiting.is_empty()
                {
                    return;
                }
                q.background += 1;
                let mut best = 0;
                if let Some(rank) = q.rank.clone() {
                    let mut best_rank = f64::INFINITY;
                    for (i, w) in q.waiting.iter().enumerate() {
                        let r = w.url.as_deref().map_or(f64::INFINITY, |u| rank(u));
                        if r < best_rank || (r == best_rank && w.order < q.waiting[best].order) {
                            (best, best_rank) = (i, r);
                        }
                    }
                }
                q.waiting.remove(best).turn
            };
            turn.started.set(true);
            if let Some(w) = turn.waker.borrow_mut().take() {
                w.wake();
            }
        }
    }
}

/// A download in flight, shared by whoever asks for the file meanwhile.
#[derive(Default)]
struct Flight {
    result: RefCell<Option<Result<(), FetchError>>>,
    wakers: RefCell<Vec<Waker>>,
}

impl Future for &Flight {
    type Output = Result<(), FetchError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &*self.result.borrow() {
            Some(r) => Poll::Ready(r.clone()),
            None => {
                self.wakers.borrow_mut().push(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// What the HUD's indicator reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamSnapshot {
    /// Files in the plan.
    pub total: usize,
    /// Files fetched (or failed, so the indicator does not hang).
    pub done: usize,
    pub label: String,
    pub active: bool,
}

#[derive(Default)]
struct State {
    requested: HashSet<String>,
    finished: HashSet<String>,
    inflight: HashMap<String, Rc<Flight>>,
    planned: HashSet<String>,
    settled: HashSet<String>,
    done: usize,
    label: String,
    listeners: Vec<Rc<dyn Fn()>>,
}

/// The download scheduler and the stream plan of one page.
#[derive(Clone)]
pub struct Stream {
    pub scheduler: Scheduler,
    state: Rc<RefCell<State>>,
    download: Downloader,
    spawn: Spawn,
    /// A URL without the query the build gave it: one key per file across releases (`BuildQuery::without_build`).
    key: Rc<dyn Fn(&str) -> String>,
}

impl Stream {
    pub fn new(download: Downloader, spawn: Spawn, key: Rc<dyn Fn(&str) -> String>) -> Stream {
        Stream {
            scheduler: Scheduler::default(),
            state: Rc::default(),
            download,
            spawn,
            key,
        }
    }

    /// The browser's: `fetch::download` under the build's query (`with_build`), tasks on the page's event loop.
    pub fn web(
        with_build: Rc<dyn Fn(&str) -> String>,
        without_build: Rc<dyn Fn(&str) -> String>,
    ) -> Stream {
        let download: Downloader = Rc::new(move |url, priority| {
            let url = with_build(&url);
            Box::pin(async move { crate::fetch::download(&url, priority).await })
        });
        let spawn: Spawn = Rc::new(wasm_bindgen_futures::spawn_local);
        Stream::new(download, spawn, without_build)
    }

    /// Downloads `url` once per page (shared by `prefetch` and `prefetch_now`): tried again once if it stalls or the
    /// network fails; a server that answers with an error is not asked again.
    async fn load(&self, url: &str, priority: &'static str) -> Result<(), FetchError> {
        let existing = self.state.borrow().inflight.get(url).cloned();
        if let Some(flight) = existing {
            return (&*flight).await;
        }
        let flight = Rc::new(Flight::default());
        self.state
            .borrow_mut()
            .inflight
            .insert(url.to_string(), flight.clone());
        let mut result = Ok(());
        for tried in 1.. {
            result = (self.download)(url.to_string(), priority).await;
            match &result {
                Err(FetchError::Network(_)) if tried < TRIES => continue,
                _ => break,
            }
        }
        {
            let mut s = self.state.borrow_mut();
            s.inflight.remove(url);
            if result.is_ok() {
                s.finished.insert(url.to_string());
            }
        }
        *flight.result.borrow_mut() = Some(result.clone());
        for w in flight.wakers.take() {
            w.wake();
        }
        result
    }

    /// Whether the file at `url` has been downloaded this page.
    pub fn fetched(&self, url: &str) -> bool {
        self.state.borrow().finished.contains(&(self.key)(url))
    }

    /// Called whenever the plan or its progress changes.
    pub fn on_change(&self, f: Rc<dyn Fn()>) {
        self.state.borrow_mut().listeners.push(f);
    }

    pub fn snapshot(&self) -> StreamSnapshot {
        let s = self.state.borrow();
        StreamSnapshot {
            total: s.planned.len(),
            done: s.done,
            label: s.label.clone(),
            active: !s.planned.is_empty() && s.done < s.planned.len(),
        }
    }

    fn notify(&self) {
        let listeners = self.state.borrow().listeners.clone();
        for f in listeners {
            f();
        }
    }

    fn settle(&self, url: &str, ok: bool) {
        {
            let mut s = self.state.borrow_mut();
            if !s.settled.insert(url.to_string()) {
                return;
            }
            if ok {
                s.finished.insert(url.to_string());
            }
            if s.planned.contains(url) {
                s.done += 1;
            }
        }
        self.notify();
    }

    /// Sets what this session will fetch; files already cached (the menu, an earlier session) start out done.
    pub fn plan<'a>(&self, urls: impl IntoIterator<Item = &'a str>, label: &str) {
        {
            let mut s = self.state.borrow_mut();
            s.planned.clear();
            s.settled.clear();
            s.done = 0;
            s.label = label.to_string();
            for url in urls {
                let k = (self.key)(url);
                if s.finished.contains(&k) {
                    s.settled.insert(k.clone());
                    s.done += 1;
                }
                s.planned.insert(k);
            }
        }
        self.notify();
    }

    /// Streams the game's data in the background from the main menu: the plan unless a game already planned its own.
    pub fn stream_game_data(&self, urls: &[String]) {
        if self.state.borrow().planned.is_empty() {
            self.plan(urls.iter().map(String::as_str), "Getting the game ready…");
        }
        self.prefetch(urls.iter().map(String::as_str));
    }

    /// Resolves once the plan has nothing left to fetch.
    pub async fn when_settled(&self) {
        let waker: Rc<RefCell<Option<Waker>>> = Rc::default();
        let me = self.clone();
        let w = waker.clone();
        self.on_change(Rc::new(move || {
            if !me.snapshot().active
                && let Some(w) = w.borrow_mut().take()
            {
                w.wake();
            }
        }));
        std::future::poll_fn(|cx| {
            if self.snapshot().active {
                *waker.borrow_mut() = Some(cx.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await
    }

    /// Downloads files in the background so they come from the browser's cache when needed (each URL once per page,
    /// in the order asked).
    pub fn prefetch<'a>(&self, urls: impl IntoIterator<Item = &'a str>) {
        for url in urls {
            let k = (self.key)(url);
            {
                let mut s = self.state.borrow_mut();
                if s.finished.contains(&k) || !s.requested.insert(k.clone()) {
                    continue;
                }
            }
            let me = self.clone();
            (self.spawn)(Box::pin(async move {
                let result = me.scheduler.background(me.load(&k, "low"), Some(&k)).await;
                if result.is_err() {
                    me.state.borrow_mut().requested.remove(&k);
                }
                me.settle(&k, result.is_ok());
            }));
        }
    }

    /// Downloads `urls` now, a few at a time, pausing the background stream: a loading screen's (the menu's assets,
    /// then the viewed house), so nothing it needs is left to stream later. `on_progress(done, total)`.
    pub async fn prefetch_now<'a>(
        &self,
        urls: impl IntoIterator<Item = &'a str>,
        on_progress: &dyn Fn(usize, usize),
    ) {
        let mut list: Vec<String> = Vec::new();
        for url in urls {
            let k = (self.key)(url);
            if !list.contains(&k) {
                list.push(k);
            }
        }
        let total = list.len();
        let completed = Cell::new(0);
        let at = Cell::new(0);
        on_progress(0, total);
        let worker = || async {
            while at.get() < list.len() {
                let url = &list[at.get()];
                at.set(at.get() + 1);
                let finished = self.state.borrow().finished.contains(url);
                if finished {
                    self.settle(url, true);
                } else {
                    self.state.borrow_mut().requested.insert(url.clone());
                    // A background load may already be queued for this file: wait for it without counting as a
                    // foreground load (the queue only starts when none runs, so it would wait on itself).
                    let inflight = self.state.borrow().inflight.contains_key(url);
                    let result = if inflight {
                        self.load(url, "high").await
                    } else {
                        self.scheduler.foreground(self.load(url, "high")).await
                    };
                    if result.is_err() {
                        self.state.borrow_mut().requested.remove(url);
                    }
                    self.settle(url, result.is_ok());
                }
                completed.set(completed.get() + 1);
                on_progress(completed.get(), total);
            }
        };
        let mut workers: Vec<Option<Pin<Box<dyn Future<Output = ()> + '_>>>> = (0
            ..FOREGROUND_PARALLEL.min(total))
            .map(|_| Some(Box::pin(worker()) as Pin<Box<dyn Future<Output = ()> + '_>>))
            .collect();
        // (`join_all`: every worker polled on each wake, until all are done.)
        std::future::poll_fn(|cx| {
            for slot in workers.iter_mut() {
                if let Some(f) = slot
                    && f.as_mut().poll(cx).is_ready()
                {
                    *slot = None;
                }
            }
            if workers.iter().all(Option::is_none) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use std::task::Wake;

    struct Task(usize, Arc<Mutex<VecDeque<usize>>>);
    impl Wake for Task {
        fn wake(self: Arc<Self>) {
            self.1.lock().unwrap().push_back(self.0);
        }
    }

    /// Runs the futures to completion, each polled when woken (in wake order, as promises run in the order they settle).
    fn run(mut futs: Vec<LocalFut<()>>) {
        let queue = Arc::new(Mutex::new((0..futs.len()).collect::<VecDeque<_>>()));
        let mut open = futs.len();
        let mut done = vec![false; futs.len()];
        while open > 0 {
            let id = queue
                .lock()
                .unwrap()
                .pop_front()
                .expect("every future is waiting on something that never comes");
            if done[id] {
                continue;
            }
            let waker = Waker::from(Arc::new(Task(id, queue.clone())));
            if futs[id]
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_ready()
            {
                done[id] = true;
                open -= 1;
            }
        }
    }

    #[test]
    fn waiting_files_start_by_rank_the_unranked_last_ties_in_the_order_asked() {
        let sched = Scheduler::default();
        let started = Rc::new(RefCell::new(Vec::new()));
        let release = Rc::new(Cell::new(false));
        let waker: Rc<RefCell<Option<Waker>>> = Rc::default();
        let mut futs: Vec<LocalFut<()>> = Vec::new();
        // A load someone waits for holds the background back while the queue fills.
        {
            let (s, r, w) = (sched.clone(), release.clone(), waker.clone());
            futs.push(Box::pin(async move {
                s.foreground(std::future::poll_fn(move |cx| {
                    if r.get() {
                        Poll::Ready(())
                    } else {
                        *w.borrow_mut() = Some(cx.waker().clone());
                        Poll::Pending
                    }
                }))
                .await
            }));
        }
        for url in ["far", "near", "unknown", "focus", "near2"] {
            let (s, st) = (sched.clone(), started.clone());
            futs.push(Box::pin(async move {
                s.background(async { st.borrow_mut().push(url) }, Some(url))
                    .await
            }));
        }
        // The last task ranks the queue and lets the foreground load go.
        let (s, r) = (sched.clone(), release.clone());
        futs.push(Box::pin(async move {
            s.reprioritize(Some(Rc::new(|u: &str| match u {
                "far" => 2.5,
                "near" | "near2" => 1.1,
                "focus" => 0.0,
                _ => f64::INFINITY,
            })));
            r.set(true);
            waker.borrow_mut().take().unwrap().wake();
        }));
        run(futs);
        assert_eq!(
            *started.borrow(),
            ["focus", "near", "near2", "far", "unknown"]
        );
    }

    fn stream(fail: Vec<(&str, usize)>, missing: Vec<&str>) -> (Stream, Rc<RefCell<Vec<String>>>) {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let fail: Rc<RefCell<HashMap<String, usize>>> = Rc::new(RefCell::new(
            fail.into_iter().map(|(u, n)| (u.to_string(), n)).collect(),
        ));
        let missing: Vec<String> = missing.into_iter().map(String::from).collect();
        let a = asked.clone();
        let download: Downloader = Rc::new(move |url, _| {
            a.borrow_mut().push(url.clone());
            let left = fail.borrow().get(&url).copied().unwrap_or(0);
            if left > 0 {
                fail.borrow_mut().insert(url.clone(), left - 1);
            }
            let result = if left > 0 {
                Err(FetchError::Network("network error".into()))
            } else if missing.contains(&url) {
                Err(FetchError::Http("404".into()))
            } else {
                Ok(())
            };
            Box::pin(async move { result })
        });
        let spawn: Spawn = Rc::new(|_| unreachable!("prefetch_now spawns nothing"));
        (
            Stream::new(download, spawn, Rc::new(|u| u.to_string())),
            asked,
        )
    }

    #[test]
    fn a_download_that_fails_is_tried_once_more_a_missing_file_is_not_the_rest_carries_on() {
        let (stream, asked) = stream(vec![("once", 1), ("twice", 2)], vec!["missing"]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = stream.clone();
        let sn = seen.clone();
        run(vec![Box::pin(async move {
            s.prefetch_now(["once", "twice", "missing", "fine"], &|done, _| {
                sn.borrow_mut().push(done)
            })
            .await
        })]);
        assert!(stream.fetched("once") && stream.fetched("fine"));
        assert!(!stream.fetched("twice") && !stream.fetched("missing"));
        let count = |u: &str| asked.borrow().iter().filter(|a| *a == u).count();
        assert_eq!((count("once"), count("twice"), count("missing")), (2, 2, 1));
        assert_eq!(*seen.borrow().last().unwrap(), 4);
    }

    #[test]
    fn the_plan_counts_cached_files_as_done_and_goes_inactive_when_all_settle() {
        let (stream, _) = stream(vec![], vec![]);
        let s = stream.clone();
        run(vec![Box::pin(async move {
            s.prefetch_now(["a"], &|_, _| {}).await
        })]);
        stream.plan(["a", "b"], "label");
        assert_eq!(
            stream.snapshot(),
            StreamSnapshot {
                total: 2,
                done: 1,
                label: "label".into(),
                active: true
            }
        );
        let s = stream.clone();
        run(vec![
            Box::pin(async move { s.prefetch_now(["b"], &|_, _| {}).await }),
            {
                let s = stream.clone();
                Box::pin(async move { s.when_settled().await })
            },
        ]);
        assert!(!stream.snapshot().active);
    }
}
