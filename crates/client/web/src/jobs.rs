//! Job workers (RUST-PLAN.md 1.1, 1.2; A-04; the TS `core/lazyWorker.ts`): a worker running `client.wasm` again with
//! the entry `job_main`, started when it is first asked something and stopped once it has had nothing to do for a
//! while, its answers matched to its asks by id.
//!
//! What differs from the TS: there is no page fallback (no worker can run, or one broke: every ask fails with
//! `JobError::Broken`). An ask is cancelled by a flag the worker reads between a job's passes (`Pass::step`), not
//! by stopping the worker, so the worker keeps what it holds (content, what was posted, what its jobs made) and the
//! asks behind go on in it. Dropping an `Answer` cancels it: newest wins by replacing the one held. A worker that
//! panics (its instance is gone) fails the ask it was on; those behind go to a fresh worker, or fail when something
//! was posted to the old one. The content reaches every worker as one blob (the merged content's JSON, in a
//! `SharedArrayBuffer` made once). Every job's start, run and end is kept as a `perf` span (`spans`).
//!
//! The rules (`Jobs` over `Host` and `Port`) run natively in tests; `Jobs::web` binds them to the browser.

use crate::worker;
use client_base::content_index::Content;
use js_sys::{Array, ArrayBuffer, Atomics, Int32Array, Object, SharedArrayBuffer, Uint8Array};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll, Waker};
use wasm_bindgen::prelude::*;
use web_sys::{MessageChannel, MessageEvent, MessagePort};

/// A job worker goes once it has had nothing to do (no ask waiting, nothing held) for this long: New game and the
/// editor hold it while they are open (`Jobs::hold`), so it stops 30 s after they close.
pub const IDLE_MS: f64 = 30_000.0;
/// The cancel flags shared with the workers: an ask is cancelled when its slot (`id % CANCEL_SLOTS`) holds its id.
pub const CANCEL_SLOTS: u32 = 1024;
/// Spans kept, at most (the oldest go).
const SPANS_KEPT: usize = 200;

/// Why an ask has no answer.
#[derive(Debug, Clone, PartialEq)]
pub enum JobError {
    /// The job failed: its message.
    Failed(String),
    /// Cancelled (`Answer::cancel`, or its `Answer` dropped).
    Superseded,
    /// No job worker can run here, or the worker broke (its content did not load): every ask fails so.
    Broken(String),
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JobError::Failed(why) => write!(f, "{why}"),
            JobError::Superseded => write!(f, "superseded"),
            JobError::Broken(why) => write!(f, "the job worker broke: {why}"),
        }
    }
}

/// What a worker is sent: a job of `kind` with its `input`, and the id its answer is to carry (0: none wanted).
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub id: u32,
    pub kind: String,
    pub input: Vec<u8>,
}

/// How a job ran in the worker: when it started (the shared clock, `worker::now`), for how long (ms), its passes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Ran {
    pub started: f64,
    pub ms: f64,
    pub passes: u32,
}

/// What a worker says.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// It runs: whether its thread is isolated, how long its content took to read (ms), its wasm memory (bytes).
    Alive {
        isolated: bool,
        content_ms: f64,
        memory: f64,
    },
    Answer {
        id: u32,
        output: Vec<u8>,
        ran: Ran,
    },
    Error {
        id: u32,
        message: String,
        ran: Ran,
    },
    /// It saw the ask's cancel flag (before it started, or between two passes).
    Cancelled {
        id: u32,
        ran: Ran,
    },
    /// How the ask is going (its `on_note`).
    Note {
        id: u32,
        note: Vec<u8>,
    },
    /// It can answer nothing (its content did not load; or the worker failed with no word on why).
    Broken(String),
    /// It panicked on `id`: its instance is gone.
    Crashed {
        id: u32,
        message: String,
    },
}

/// One `perf` span: a job (`job <kind>`) from its start in the worker, or a worker's start (`job worker`).
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub name: String,
    /// The shared clock (`worker::now`).
    pub start: f64,
    pub ms: f64,
    pub detail: String,
}

thread_local! {
    static SPANS: RefCell<VecDeque<Span>> = const { RefCell::new(VecDeque::new()) };
}

fn span(name: String, start: f64, ms: f64, detail: String) {
    SPANS.with(|s| {
        let mut s = s.borrow_mut();
        if s.len() == SPANS_KEPT {
            s.pop_front();
        }
        s.push_back(Span {
            name,
            start,
            ms,
            detail,
        });
    });
}

/// The job spans of this thread so far (the newest `SPANS_KEPT`).
pub fn spans() -> Vec<Span> {
    SPANS.with(|s| s.borrow().iter().cloned().collect())
}

/// Where workers come from, and the timer and clock (the browser's: `Jobs::web`; a fake in tests).
pub trait Host {
    /// A fresh worker, the `run`th; `Err`: no worker can run here.
    fn start(&mut self, run: u32) -> Result<Box<dyn Port>, String>;
    /// The ask `id` is to stop at its next pass (or not start).
    fn cancel(&self, id: u32);
    /// `Jobs::idle` called in `ms` (a timer set before is replaced); `None`: cleared.
    fn timer(&mut self, ms: Option<f64>);
    /// The shared clock (ms).
    fn now(&self) -> f64;
    /// Told once, why the workers broke (for the console).
    fn broke(&self, why: &str);
}

/// A worker started.
pub trait Port {
    fn post(&self, ask: &Ask) -> Result<(), String>;
    fn terminate(&self);
}

type Listener = Box<dyn FnMut(&[u8])>;

struct Slot {
    result: Option<Result<Vec<u8>, JobError>>,
    settled: bool,
    waker: Option<Waker>,
    on_note: Option<Listener>,
}

impl Slot {
    fn settle(&mut self, result: Result<Vec<u8>, JobError>) {
        if self.settled {
            return;
        }
        self.settled = true;
        self.result = Some(result);
        self.on_note = None;
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

type Shared<T> = Rc<RefCell<T>>;

struct Pending {
    kind: String,
    input: Vec<u8>,
    asked: f64,
    slot: Shared<Slot>,
}

struct State {
    host: Box<dyn Host>,
    idle_ms: f64,
    worker: Option<Box<dyn Port>>,
    broken: Option<String>,
    /// Workers started so far: tells the one running from one before it.
    starts: u32,
    /// When the running worker was started (for its span).
    started_at: f64,
    next_id: u32,
    /// Asks sent and not yet answered, in the order they were sent.
    pending: BTreeMap<u32, Pending>,
    /// Asks cancelled that the worker has not yet said it stopped: their kind and when they were cancelled.
    cancelled: BTreeMap<u32, (String, f64)>,
    holds: u32,
    /// Something was `post`ed to the worker running: state a fresh one would not have.
    posted: bool,
}

impl State {
    fn start(&mut self) -> bool {
        if self.worker.is_some() {
            return true;
        }
        if self.broken.is_some() {
            return false;
        }
        match self.host.start(self.starts + 1) {
            Ok(port) => {
                self.worker = Some(port);
                self.starts += 1;
                self.started_at = self.host.now();
                self.posted = false;
                true
            }
            Err(why) => {
                self.host.broke(&why);
                self.broken = Some(why);
                false
            }
        }
    }

    fn settle(&mut self, id: u32, result: Result<Vec<u8>, JobError>) {
        if let Some(p) = self.pending.remove(&id) {
            p.slot.borrow_mut().settle(result);
        }
    }

    /// Hands the ask `id` to the worker, started if need be.
    fn send(&mut self, id: u32) {
        if !self.start() {
            let why = self.broken.clone().unwrap_or_default();
            return self.settle(id, Err(JobError::Broken(why)));
        }
        self.host.timer(None);
        let Some(p) = self.pending.get(&id) else {
            return;
        };
        let ask = Ask {
            id,
            kind: p.kind.clone(),
            input: p.input.clone(),
        };
        if let Some(Err(why)) = self.worker.as_ref().map(|w| w.post(&ask)) {
            // (It cannot be sent.) Settled here, or it would wait for ever.
            self.settle(id, Err(JobError::Failed(why)));
            self.idle_soon();
        }
    }

    fn stop(&mut self) {
        if let Some(w) = self.worker.take() {
            w.terminate();
        }
        self.cancelled.clear();
        self.host.timer(None);
    }

    fn idle_soon(&mut self) {
        if self.pending.is_empty() && self.holds == 0 {
            self.host.timer(Some(self.idle_ms));
        }
    }

    /// The workers broke: every ask waiting fails, and so do later ones.
    fn break_down(&mut self, why: String) {
        self.host.broke(&why);
        self.stop();
        for (_, p) in std::mem::take(&mut self.pending) {
            p.slot
                .borrow_mut()
                .settle(Err(JobError::Broken(why.clone())));
        }
        self.broken = Some(why);
    }

    fn cancel(&mut self, id: u32) {
        let Some(p) = self.pending.remove(&id) else {
            return;
        };
        p.slot.borrow_mut().settle(Err(JobError::Superseded));
        if self.worker.is_some() {
            self.host.cancel(id);
            self.cancelled.insert(id, (p.kind, self.host.now()));
        }
        self.idle_soon();
    }
}

/// The job workers of one kind of work: at most one running at a time, taking its asks in turn.
#[derive(Clone)]
pub struct Jobs {
    state: Shared<State>,
}

impl Jobs {
    /// Workers from `host`, each stopped once idle `idle_ms` (`IDLE_MS`).
    pub fn new(host: Box<dyn Host>, idle_ms: f64) -> Jobs {
        Jobs::with(idle_ms, |_| host)
    }

    fn with(idle_ms: f64, host: impl FnOnce(Weak<RefCell<State>>) -> Box<dyn Host>) -> Jobs {
        let state = Rc::new_cyclic(|weak| {
            RefCell::new(State {
                host: host(weak.clone()),
                idle_ms,
                worker: None,
                broken: None,
                starts: 0,
                started_at: 0.0,
                next_id: 1,
                pending: BTreeMap::new(),
                cancelled: BTreeMap::new(),
                holds: 0,
                posted: false,
            })
        });
        Jobs { state }
    }

    /// The worker running (a number of its own, from 1), or 0 when none is.
    pub fn run(&self) -> u32 {
        let s = self.state.borrow();
        if s.worker.is_some() { s.starts } else { 0 }
    }

    /// The answer of a job of `kind` on `input`, from the worker (started if need be). `on_note`: the worker's notes
    /// on it as it goes, until it is answered.
    pub fn ask(&self, kind: &str, input: Vec<u8>, on_note: Option<Listener>) -> Answer {
        let slot = Rc::new(RefCell::new(Slot {
            result: None,
            settled: false,
            waker: None,
            on_note,
        }));
        let mut s = self.state.borrow_mut();
        let id = s.next_id;
        s.next_id += 1;
        let asked = s.host.now();
        s.pending.insert(
            id,
            Pending {
                kind: kind.to_string(),
                input,
                asked,
                slot: slot.clone(),
            },
        );
        s.send(id);
        Answer {
            id,
            slot,
            state: Rc::downgrade(&self.state),
        }
    }

    /// Sends a job of `kind` on `input` with no answer wanted (state for later jobs: it lives in that worker only):
    /// the `run` it went to, 0 if none can run or it could not be sent.
    pub fn post(&self, kind: &str, input: Vec<u8>) -> u32 {
        let mut s = self.state.borrow_mut();
        if !s.start() {
            return 0;
        }
        let ask = Ask {
            id: 0,
            kind: kind.to_string(),
            input,
        };
        if s.worker.as_ref().is_some_and(|w| w.post(&ask).is_err()) {
            return 0;
        }
        s.posted = true;
        // (A post wants no answer, so nothing else would set it going once idle.)
        s.idle_soon();
        s.starts
    }

    /// Keeps the worker running (not stopped for being idle) until the `Hold` is dropped.
    pub fn hold(&self) -> Hold {
        let mut s = self.state.borrow_mut();
        s.holds += 1;
        s.host.timer(None);
        Hold {
            state: Rc::downgrade(&self.state),
        }
    }

    /// The host's idle timer went off.
    pub fn idle(&self) {
        let mut s = self.state.borrow_mut();
        if s.pending.is_empty() && s.holds == 0 {
            s.stop();
        }
    }

    /// What the `run`th worker said (one stopped since is not heard).
    pub fn hear(&self, run: u32, reply: Reply) {
        let mut s = self.state.borrow_mut();
        if s.worker.is_none() || run != s.starts {
            return;
        }
        let ended = |kind: &str, ran: Ran, how: &str, asked: f64| {
            let waited = ran.started - asked;
            let detail = format!("{how}; waited {waited:.1} ms, {} passes", ran.passes);
            span(format!("job {kind}"), ran.started, ran.ms, detail);
        };
        match reply {
            Reply::Alive {
                isolated,
                content_ms,
                memory,
            } => {
                let ms = s.host.now() - s.started_at;
                let mb = memory / 1048576.0;
                let detail = format!(
                    "run {run} started; isolated: {isolated}; content read in {content_ms:.1} ms; {mb:.1} MB"
                );
                span("job worker".to_string(), s.started_at, ms, detail);
            }
            Reply::Note { id, note } => {
                let Some(slot) = s.pending.get(&id).map(|p| p.slot.clone()) else {
                    return;
                };
                drop(s);
                // (Taken out while it runs: it may drop its own `Answer`, or ask again.)
                let taken = slot.borrow_mut().on_note.take();
                if let Some(mut on_note) = taken {
                    on_note(&note);
                    let mut slot = slot.borrow_mut();
                    if !slot.settled {
                        slot.on_note = Some(on_note);
                    }
                }
            }
            Reply::Answer { id, output, ran } => {
                if let Some(p) = s.pending.get(&id) {
                    ended(&p.kind, ran, "answered", p.asked);
                    s.settle(id, Ok(output));
                } else if let Some((kind, at)) = s.cancelled.remove(&id) {
                    ended(&kind, ran, "answered after its cancel", at);
                }
                s.idle_soon();
            }
            Reply::Error { id, message, ran } => {
                if let Some(p) = s.pending.get(&id) {
                    ended(&p.kind, ran, &format!("failed: {message}"), p.asked);
                    s.settle(id, Err(JobError::Failed(message)));
                } else {
                    s.cancelled.remove(&id);
                }
                s.idle_soon();
            }
            Reply::Cancelled { id, ran } => {
                if let Some((kind, at)) = s.cancelled.remove(&id) {
                    let after = ran.started + ran.ms - at;
                    let detail = format!(
                        "cancelled; stopped {after:.1} ms after its cancel, {} passes",
                        ran.passes
                    );
                    span(format!("job {kind}"), ran.started, ran.ms, detail);
                }
                s.idle_soon();
            }
            Reply::Broken(why) => s.break_down(why),
            Reply::Crashed { id, message } => {
                let why = format!("the job panicked: {message}");
                s.settle(id, Err(JobError::Failed(why)));
                let posted = s.posted;
                s.stop();
                // Those behind go to a fresh worker, which lacks what was posted to this one.
                let behind: Vec<u32> = s.pending.keys().copied().collect();
                for id in behind {
                    if posted {
                        let why =
                            "the job worker panicked, and a fresh one lacks what was posted to it";
                        s.settle(id, Err(JobError::Failed(why.to_string())));
                    } else {
                        s.send(id);
                    }
                }
                s.idle_soon();
            }
        }
    }
}

/// An ask's answer, to await. Dropped before it settles, it cancels the ask (newest wins by replacing it).
pub struct Answer {
    id: u32,
    slot: Shared<Slot>,
    state: Weak<RefCell<State>>,
}

impl Answer {
    /// The ask's id (`Ask::id`).
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Cancels the ask: it settles with `JobError::Superseded`, and the worker stops it at its next pass.
    pub fn cancel(&self) {
        if self.slot.borrow().settled {
            return;
        }
        if let Some(state) = self.state.upgrade() {
            state.borrow_mut().cancel(self.id);
        }
        self.slot.borrow_mut().settle(Err(JobError::Superseded));
    }
}

impl Future for Answer {
    type Output = Result<Vec<u8>, JobError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self.slot.borrow_mut();
        match slot.result.take() {
            Some(result) => Poll::Ready(result),
            // (Polled again after it was ready.)
            None if slot.settled => Poll::Ready(Err(JobError::Superseded)),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Keeps the worker running while it lives (`Jobs::hold`).
pub struct Hold {
    state: Weak<RefCell<State>>,
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(state) = self.state.upgrade() {
            let mut s = state.borrow_mut();
            s.holds -= 1;
            s.idle_soon();
        }
    }
}

// ---- The worker's side ----

/// Why a job stopped without an answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    /// Its cancel flag was seen.
    Cancelled,
    Failed(String),
}

/// What a job in the worker has: its passes, checked for a cancel; notes to its asker; the content.
pub struct Pass<'a> {
    cancelled: &'a dyn Fn() -> bool,
    note: &'a dyn Fn(&[u8]),
    content: Option<&'a Content>,
    passes: u32,
}

impl<'a> Pass<'a> {
    pub fn new(
        cancelled: &'a dyn Fn() -> bool,
        note: &'a dyn Fn(&[u8]),
        content: Option<&'a Content>,
    ) -> Pass<'a> {
        Pass {
            cancelled,
            note,
            content,
            passes: 0,
        }
    }

    /// A pass begins: `Err(Stop::Cancelled)` when the ask was cancelled (the job returns it with `?`). A job calls
    /// it between pieces of work no longer than it may run on after a cancel.
    pub fn step(&mut self) -> Result<(), Stop> {
        self.passes += 1;
        if (self.cancelled)() {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    pub fn passes(&self) -> u32 {
        self.passes
    }

    /// A note to the asker on how the job goes.
    pub fn note(&self, note: &[u8]) {
        (self.note)(note);
    }

    /// The game's content (the blob the worker was started with).
    pub fn content(&self) -> Result<&'a Content, Stop> {
        self.content
            .ok_or_else(|| Stop::Failed("the job worker has no content".to_string()))
    }
}

// ---- The browser's side ----
//
// On the job's port, client to worker: `[id, kind, ArrayBuffer]` (the buffer moved). Worker to client:
// `[1, isolated, contentMs, memory]` alive, `[2, id, ArrayBuffer, started, ms, passes]` answer, `[3, id, message, started,
// ms, passes]` error, `[4, id, started, ms, passes]` cancelled, `[5, id, ArrayBuffer]` note, `[6, why]` broken,
// `[7, id, message]` crashed. The worker's first message (to the generated script): `{ module, port, cancel,
// content? }`, the last two `SharedArrayBuffer`s.

fn bytes_buffer(bytes: &[u8]) -> ArrayBuffer {
    Uint8Array::from(bytes).buffer()
}

fn buffer_bytes(value: &JsValue) -> Vec<u8> {
    Uint8Array::new(value).to_vec()
}

fn num(of: &Array, at: u32) -> f64 {
    of.get(at).as_f64().unwrap_or(0.0)
}

impl Ask {
    /// The ask as posted, and what it moves.
    pub fn to_js(&self) -> (Array, Array) {
        let buffer = bytes_buffer(&self.input);
        let message = Array::of3(&self.id.into(), &self.kind.as_str().into(), &buffer);
        (message, Array::of1(&buffer))
    }

    pub fn from_js(data: &JsValue) -> Option<Ask> {
        let m: &Array = data.dyn_ref()?;
        Some(Ask {
            id: m.get(0).as_f64()? as u32,
            kind: m.get(1).as_string()?,
            input: buffer_bytes(&m.get(2)),
        })
    }
}

impl Reply {
    /// The reply as posted, and what it moves.
    pub fn to_js(&self) -> (Array, Array) {
        let moved = Array::new();
        let m = Array::new();
        let mut push = |v: JsValue| {
            m.push(&v);
        };
        let ran = |push: &mut dyn FnMut(JsValue), r: &Ran| {
            push(r.started.into());
            push(r.ms.into());
            push(r.passes.into());
        };
        match self {
            Reply::Alive {
                isolated,
                content_ms,
                memory,
            } => {
                push(1.into());
                push((*isolated).into());
                push((*content_ms).into());
                push((*memory).into());
            }
            Reply::Answer { id, output, ran: r } => {
                let buffer = bytes_buffer(output);
                moved.push(&buffer);
                push(2.into());
                push((*id).into());
                push(buffer.into());
                ran(&mut push, r);
            }
            Reply::Error {
                id,
                message,
                ran: r,
            } => {
                push(3.into());
                push((*id).into());
                push(message.as_str().into());
                ran(&mut push, r);
            }
            Reply::Cancelled { id, ran: r } => {
                push(4.into());
                push((*id).into());
                ran(&mut push, r);
            }
            Reply::Note { id, note } => {
                let buffer = bytes_buffer(note);
                moved.push(&buffer);
                push(5.into());
                push((*id).into());
                push(buffer.into());
            }
            Reply::Broken(why) => {
                push(6.into());
                push(why.as_str().into());
            }
            Reply::Crashed { id, message } => {
                push(7.into());
                push((*id).into());
                push(message.as_str().into());
            }
        }
        (m, moved)
    }

    pub fn from_js(data: &JsValue) -> Option<Reply> {
        let m: &Array = data.dyn_ref()?;
        let id = num(m, 1) as u32;
        let ran = |at: u32| Ran {
            started: num(m, at),
            ms: num(m, at + 1),
            passes: num(m, at + 2) as u32,
        };
        Some(match num(m, 0) as u32 {
            1 => Reply::Alive {
                isolated: m.get(1).as_bool()?,
                content_ms: num(m, 2),
                memory: num(m, 3),
            },
            2 => Reply::Answer {
                id,
                output: buffer_bytes(&m.get(2)),
                ran: ran(3),
            },
            3 => Reply::Error {
                id,
                message: m.get(2).as_string()?,
                ran: ran(3),
            },
            4 => Reply::Cancelled { id, ran: ran(2) },
            5 => Reply::Note {
                id,
                note: buffer_bytes(&m.get(2)),
            },
            6 => Reply::Broken(m.get(1).as_string()?),
            7 => Reply::Crashed {
                id,
                message: m.get(2).as_string()?,
            },
            _ => return None,
        })
    }
}

/// Whether the ask `id` was cancelled, in the flags the worker was started with.
pub fn is_cancelled(flags: &Int32Array, id: u32) -> bool {
    id != 0 && Atomics::load(flags, id % CANCEL_SLOTS).ok() == Some(id as i32)
}

struct WebHost {
    jobs: Weak<RefCell<State>>,
    /// The generated `job-worker.js`.
    script: String,
    flags: Int32Array,
    content: Option<SharedArrayBuffer>,
    timer: Option<(JsValue, Closure<dyn FnMut()>)>,
}

struct WebPort {
    port: MessagePort,
    worker: web_sys::Worker,
    _heard: Closure<dyn FnMut(MessageEvent)>,
    _failed: Closure<dyn FnMut(web_sys::Event)>,
}

impl Port for WebPort {
    fn post(&self, ask: &Ask) -> Result<(), String> {
        let (message, moved) = ask.to_js();
        self.port
            .post_message_with_transferable(&message, &moved)
            .map_err(|e| format!("{e:?}"))
    }

    fn terminate(&self) {
        // (Nothing of it is heard after: its closures go with it.)
        self.port.set_onmessage(None);
        self.worker.set_onerror(None);
        self.port.close();
        self.worker.terminate();
    }
}

fn heard(jobs: &Weak<RefCell<State>>, run: u32, reply: Reply) {
    if let Some(state) = jobs.upgrade() {
        Jobs { state }.hear(run, reply);
    }
}

fn global_call(name: &str, args: &Array) -> Option<JsValue> {
    let global = js_sys::global();
    let f: js_sys::Function = worker::get(&global, name).dyn_into().ok()?;
    f.apply(&global, args).ok()
}

impl Host for WebHost {
    fn start(&mut self, run: u32) -> Result<Box<dyn Port>, String> {
        let why = |e: JsValue| format!("{e:?}");
        let channel = MessageChannel::new().map_err(why)?;
        let start = Object::new();
        worker::set(&start, "module", &wasm_bindgen::module());
        worker::set(&start, "port", &channel.port2());
        worker::set(&start, "cancel", &self.flags.buffer());
        if let Some(content) = &self.content {
            worker::set(&start, "content", content);
        }
        let w = worker::spawn(&self.script, &start, &Array::of1(&channel.port2())).map_err(why)?;
        let jobs = self.jobs.clone();
        let heard_fn = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            if let Some(reply) = Reply::from_js(&e.data()) {
                heard(&jobs, run, reply);
            }
        });
        let jobs = self.jobs.clone();
        let failed = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            e.prevent_default();
            let message = worker::get(&e, "message")
                .as_string()
                .unwrap_or_else(|| "the job worker failed".to_string());
            heard(&jobs, run, Reply::Broken(message));
        });
        let port = channel.port1();
        port.set_onmessage(Some(heard_fn.as_ref().unchecked_ref()));
        w.set_onerror(Some(failed.as_ref().unchecked_ref()));
        Ok(Box::new(WebPort {
            port,
            worker: w,
            _heard: heard_fn,
            _failed: failed,
        }))
    }

    fn cancel(&self, id: u32) {
        let _ = Atomics::store(&self.flags, id % CANCEL_SLOTS, id as i32);
    }

    fn timer(&mut self, ms: Option<f64>) {
        if let Some((handle, _)) = self.timer.take() {
            global_call("clearTimeout", &Array::of1(&handle));
        }
        let Some(ms) = ms else {
            return;
        };
        let jobs = self.jobs.clone();
        let fired = Closure::<dyn FnMut()>::new(move || {
            if let Some(state) = jobs.upgrade() {
                Jobs { state }.idle();
            }
        });
        if let Some(handle) = global_call("setTimeout", &Array::of2(fired.as_ref(), &ms.into())) {
            self.timer = Some((handle, fired));
        }
    }

    fn now(&self) -> f64 {
        worker::now()
    }

    fn broke(&self, why: &str) {
        web_sys::console::warn_1(&format!("[jobs] the job worker broke: {why}").into());
    }
}

impl Jobs {
    /// Job workers in the browser, from the generated `script` (`job-worker.js` in `Start::files`), each started with
    /// this module and `content` (the merged content's JSON: copied once into a shared blob every worker reads).
    pub fn web(script: &str, content: Option<&str>, idle_ms: f64) -> Jobs {
        let flags = Int32Array::new(&SharedArrayBuffer::new(CANCEL_SLOTS * 4));
        let content = content.map(|json| {
            let blob = SharedArrayBuffer::new(json.len() as u32);
            Uint8Array::new(&blob).copy_from(json.as_bytes());
            blob
        });
        let script = script.to_string();
        Jobs::with(idle_ms, move |jobs| {
            Box::new(WebHost {
                jobs,
                script,
                flags,
                content,
                timer: None,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    //! `lazyWorker.test.ts`, case for case (RUST-PLAN.md A-04: no page fallback, a cancel by flag; how each case maps:
    //! `render-plan/notes/A-04.md`).
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    struct Fake {
        sent: RefCell<Vec<Ask>>,
        terminated: Cell<bool>,
    }

    struct FakePort(Rc<Fake>);

    impl Port for FakePort {
        fn post(&self, ask: &Ask) -> Result<(), String> {
            if ask.kind == "uncloneable" {
                return Err("could not be cloned".to_string());
            }
            self.0.sent.borrow_mut().push(ask.clone());
            Ok(())
        }
        fn terminate(&self) {
            self.0.terminated.set(true);
        }
    }

    #[derive(Default)]
    struct World {
        workers: RefCell<Vec<Rc<Fake>>>,
        broke: RefCell<Vec<String>>,
        cancelled: RefCell<Vec<u32>>,
        now: Cell<f64>,
        timer: Cell<Option<f64>>,
        no_workers: Cell<bool>,
    }

    struct FakeHost(Rc<World>);

    impl Host for FakeHost {
        fn start(&mut self, _run: u32) -> Result<Box<dyn Port>, String> {
            if self.0.no_workers.get() {
                return Err("no workers here".to_string());
            }
            let w = Rc::new(Fake::default());
            self.0.workers.borrow_mut().push(w.clone());
            Ok(Box::new(FakePort(w)))
        }
        fn cancel(&self, id: u32) {
            self.0.cancelled.borrow_mut().push(id);
        }
        fn timer(&mut self, ms: Option<f64>) {
            self.0.timer.set(ms.map(|ms| self.0.now.get() + ms));
        }
        fn now(&self) -> f64 {
            self.0.now.get()
        }
        fn broke(&self, why: &str) {
            self.0.broke.borrow_mut().push(why.to_string());
        }
    }

    fn lazy() -> (Jobs, Rc<World>) {
        let world = Rc::new(World::default());
        (Jobs::new(Box::new(FakeHost(world.clone())), 1000.0), world)
    }

    /// The fake clock moved on `ms`; the timer fires if it is due.
    fn advance(jobs: &Jobs, world: &World, ms: f64) {
        world.now.set(world.now.get() + ms);
        if let Some(at) = world.timer.get()
            && at <= world.now.get()
        {
            world.timer.set(None);
            jobs.idle();
        }
    }

    fn worker(world: &World, n: usize) -> Rc<Fake> {
        world.workers.borrow()[n].clone()
    }

    fn ids(w: &Fake) -> Vec<u32> {
        w.sent.borrow().iter().map(|a| a.id).collect()
    }

    fn kinds(w: &Fake) -> Vec<String> {
        w.sent.borrow().iter().map(|a| a.kind.clone()).collect()
    }

    fn settled(answer: &mut Answer) -> Option<Result<Vec<u8>, JobError>> {
        match Pin::new(answer).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(r) => Some(r),
            Poll::Pending => None,
        }
    }

    fn answer(jobs: &Jobs, run: u32, id: u32, out: &str) {
        let output = out.as_bytes().to_vec();
        let ran = Ran::default();
        jobs.hear(run, Reply::Answer { id, output, ran });
    }

    fn ok(out: &str) -> Option<Result<Vec<u8>, JobError>> {
        Some(Ok(out.as_bytes().to_vec()))
    }

    fn failed(why: &str) -> Option<Result<Vec<u8>, JobError>> {
        Some(Err(JobError::Failed(why.to_string())))
    }

    #[test]
    fn started_on_the_first_ask_answers_by_id_stopped_once_idle() {
        let (jobs, world) = lazy();
        let mut a = jobs.ask("a", vec![], None);
        let mut b = jobs.ask("b", vec![], None);
        assert_eq!(world.workers.borrow().len(), 1);
        let w = worker(&world, 0);
        assert_eq!(kinds(&w), ["a", "b"]);
        let [ia, ib] = ids(&w)[..] else { panic!() };
        answer(&jobs, 1, ib, "B");
        let (message, ran) = ("no".to_string(), Ran::default());
        jobs.hear(
            1,
            Reply::Error {
                id: ia,
                message,
                ran,
            },
        );
        assert_eq!(settled(&mut b), ok("B"));
        assert_eq!(settled(&mut a), failed("no"));
        advance(&jobs, &world, 999.0);
        assert!(!w.terminated.get());
        advance(&jobs, &world, 1.0);
        assert!(w.terminated.get());
        assert_eq!(jobs.run(), 0);
    }

    #[test]
    fn notes_go_to_their_asks_listener_until_it_is_answered() {
        let (jobs, world) = lazy();
        let heard = Rc::new(RefCell::new(Vec::<String>::new()));
        let listener = |name: &'static str| -> Option<Listener> {
            let heard = heard.clone();
            Some(Box::new(move |n: &[u8]| {
                heard.borrow_mut().push(format!("{name}{}", n[0]))
            }))
        };
        let mut a = jobs.ask("a", vec![], listener("a"));
        let mut b = jobs.ask("b", vec![], listener("b"));
        let [ia, ib] = ids(&worker(&world, 0))[..] else {
            panic!()
        };
        let note = |id, n: u8| jobs.hear(1, Reply::Note { id, note: vec![n] });
        note(ia, 1);
        note(ib, 1);
        note(ia, 2);
        answer(&jobs, 1, ia, "A");
        note(ia, 3);
        assert_eq!(settled(&mut a), ok("A"));
        assert_eq!(*heard.borrow(), ["a1", "b1", "a2"]);
        // (A note is not an answer: b still waits.)
        assert_eq!(settled(&mut b), None);
        answer(&jobs, 1, ib, "B");
        assert_eq!(settled(&mut b), ok("B"));
    }

    #[test]
    fn a_hold_keeps_it_running_while_idle() {
        let (jobs, world) = lazy();
        let run = jobs.post("open", vec![]);
        let hold = jobs.hold();
        assert_eq!(run, 1);
        advance(&jobs, &world, 5000.0);
        assert!(!worker(&world, 0).terminated.get());
        drop(hold);
        advance(&jobs, &world, 1000.0);
        assert!(worker(&world, 0).terminated.get());
    }

    #[test]
    fn no_worker_can_start_every_ask_fails() {
        let (jobs, world) = lazy();
        world.no_workers.set(true);
        let mut a = jobs.ask("a", vec![], None);
        let broken = Some(Err(JobError::Broken("no workers here".to_string())));
        assert_eq!(settled(&mut a), broken);
        assert_eq!(jobs.post("open", vec![]), 0);
        assert_eq!(*world.broke.borrow(), ["no workers here"]);
    }

    #[test]
    fn a_broken_worker_fails_the_asks_waiting_and_later_ones() {
        let (jobs, world) = lazy();
        let mut a = jobs.ask("a", vec![], None);
        let mut b = jobs.ask("b", vec![], None);
        jobs.hear(1, Reply::Broken("no content".to_string()));
        let broken = Some(Err(JobError::Broken("no content".to_string())));
        assert_eq!(
            [settled(&mut a), settled(&mut b)],
            [broken.clone(), broken.clone()]
        );
        assert_eq!(*world.broke.borrow(), ["no content"]);
        assert!(worker(&world, 0).terminated.get());
        let mut c = jobs.ask("c", vec![], None);
        assert_eq!(settled(&mut c), broken);
        assert_eq!(world.workers.borrow().len(), 1);
    }

    #[test]
    fn cancelling_the_ask_it_is_on_flags_it_and_those_behind_go_on_in_the_same_worker() {
        let (jobs, world) = lazy();
        let mut a = jobs.ask("a", vec![], None);
        let mut b = jobs.ask("b", vec![], None);
        let mut c = jobs.ask("c", vec![], None);
        let [ia, ib, ic] = ids(&worker(&world, 0))[..] else {
            panic!()
        };
        b.cancel();
        assert_eq!(settled(&mut b), Some(Err(JobError::Superseded)));
        a.cancel();
        assert_eq!(settled(&mut a), Some(Err(JobError::Superseded)));
        assert_eq!(*world.cancelled.borrow(), [ib, ia]);
        // (Not stopped: it keeps what it holds, and c is still its.)
        assert!(!worker(&world, 0).terminated.get());
        assert_eq!(world.workers.borrow().len(), 1);
        jobs.hear(
            1,
            Reply::Cancelled {
                id: ia,
                ran: Ran::default(),
            },
        );
        jobs.hear(
            1,
            Reply::Cancelled {
                id: ib,
                ran: Ran::default(),
            },
        );
        answer(&jobs, 1, ic, "C");
        assert_eq!(settled(&mut c), ok("C"));
        // (Already settled: a second cancel does nothing.)
        a.cancel();
        assert_eq!(world.cancelled.borrow().len(), 2);
    }

    #[test]
    fn newest_wins_by_replacing_the_answer_held() {
        let (jobs, world) = lazy();
        let mut held = jobs.ask("edit", vec![1], None);
        let first = held.id();
        held = jobs.ask("edit", vec![2], None);
        assert_eq!(*world.cancelled.borrow(), [first]);
        answer(&jobs, 1, held.id(), "2");
        assert_eq!(settled(&mut held), ok("2"));
        // (An answer that comes for the dropped one is thrown away.)
        answer(&jobs, 1, first, "1");
    }

    #[test]
    fn a_post_with_nothing_else_to_do_lets_it_stop_once_idle_asks_and_holds_still_keep_it() {
        let (jobs, world) = lazy();
        jobs.post("open", vec![]);
        advance(&jobs, &world, 1000.0);
        assert!(worker(&world, 0).terminated.get());
        assert_eq!(jobs.run(), 0);

        let mut a = jobs.ask("a", vec![], None);
        jobs.post("more", vec![]);
        advance(&jobs, &world, 5000.0);
        assert!(!worker(&world, 1).terminated.get());
        answer(&jobs, 2, ids(&worker(&world, 1))[0], "A");
        assert_eq!(settled(&mut a), ok("A"));

        let hold = jobs.hold();
        jobs.post("more", vec![]);
        advance(&jobs, &world, 5000.0);
        assert!(!worker(&world, 1).terminated.get());
        drop(hold);
        advance(&jobs, &world, 1000.0);
        assert!(worker(&world, 1).terminated.get());
    }

    #[test]
    fn a_panic_on_the_ask_it_is_on_sends_those_behind_to_a_fresh_worker() {
        let (jobs, world) = lazy();
        let mut a = jobs.ask("a", vec![], None);
        let mut b = jobs.ask("b", vec![9; 8], None);
        let mut c = jobs.ask("c", vec![], None);
        let ia = ids(&worker(&world, 0))[0];
        jobs.hear(
            1,
            Reply::Crashed {
                id: ia,
                message: "boom".to_string(),
            },
        );
        assert_eq!(settled(&mut a), failed("the job panicked: boom"));
        assert!(worker(&world, 0).terminated.get());
        let fresh = worker(&world, 1);
        assert_eq!(kinds(&fresh), ["b", "c"]);
        assert_eq!(fresh.sent.borrow()[0].input, vec![9; 8]);
        // (The old worker's failing is not heard: it is gone.)
        jobs.hear(1, Reply::Broken("trap".to_string()));
        assert!(world.broke.borrow().is_empty());
        let [ib, ic] = ids(&fresh)[..] else { panic!() };
        answer(&jobs, 2, ib, "B");
        answer(&jobs, 2, ic, "C");
        assert_eq!([settled(&mut b), settled(&mut c)], [ok("B"), ok("C")]);
    }

    #[test]
    fn a_panic_after_a_post_fails_all_those_behind() {
        let (jobs, world) = lazy();
        jobs.post("open", vec![]);
        let mut a = jobs.ask("a", vec![], None);
        let mut b = jobs.ask("b", vec![], None);
        let ia = ids(&worker(&world, 0))[1];
        jobs.hear(
            1,
            Reply::Crashed {
                id: ia,
                message: "boom".to_string(),
            },
        );
        assert!(matches!(settled(&mut a), Some(Err(JobError::Failed(_)))));
        assert!(matches!(settled(&mut b), Some(Err(JobError::Failed(_)))));
        assert_eq!(world.workers.borrow().len(), 1);
        assert_eq!(jobs.run(), 0);
        // A fresh worker later starts clean: what went before it is not counted against it.
        let mut d = jobs.ask("d", vec![], None);
        assert_eq!(world.workers.borrow().len(), 2);
        answer(&jobs, 2, ids(&worker(&world, 1))[0], "D");
        assert_eq!(settled(&mut d), ok("D"));
    }

    #[test]
    fn an_ask_that_cannot_be_sent_fails_not_left_waiting() {
        let (jobs, world) = lazy();
        let mut a = jobs.ask("uncloneable", vec![], None);
        assert_eq!(settled(&mut a), failed("could not be cloned"));
        advance(&jobs, &world, 1000.0);
        assert!(worker(&world, 0).terminated.get());
    }

    #[test]
    fn a_listener_may_drop_its_own_answer() {
        let (jobs, world) = lazy();
        let kept: Rc<RefCell<Option<Answer>>> = Rc::default();
        let inner = kept.clone();
        let on_note: Listener = Box::new(move |_| drop(inner.borrow_mut().take()));
        *kept.borrow_mut() = Some(jobs.ask("a", vec![], Some(on_note)));
        let id = ids(&worker(&world, 0))[0];
        jobs.hear(1, Reply::Note { id, note: vec![0] });
        assert!(kept.borrow().is_none());
        assert_eq!(*world.cancelled.borrow(), [id]);
    }

    #[test]
    fn a_pass_stops_once_its_flag_is_set_and_spans_are_kept() {
        let flag = Cell::new(false);
        let cancelled = || flag.get();
        let note = |_: &[u8]| {};
        let mut pass = Pass::new(&cancelled, &note, None);
        assert_eq!(pass.step(), Ok(()));
        flag.set(true);
        assert_eq!(pass.step(), Err(Stop::Cancelled));
        assert_eq!(pass.passes(), 2);
        assert!(pass.content().is_err());

        let (jobs, world) = lazy();
        world.now.set(100.0);
        let a = jobs.ask("probe", vec![], None);
        let id = a.id();
        world.now.set(110.0);
        drop(a);
        let ran = Ran {
            started: 101.0,
            ms: 14.0,
            passes: 3,
        };
        jobs.hear(1, Reply::Cancelled { id, ran });
        let last = spans().pop().unwrap();
        assert_eq!(last.name, "job probe");
        assert_eq!(last.start, 101.0);
        assert_eq!(
            last.detail,
            "cancelled; stopped 5.0 ms after its cancel, 3 passes"
        );
    }
}
