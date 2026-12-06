//! Resident voices in a game (`web/src/voice/index.ts`): watches the snapshot and decides who says what, then plays
//! the line once its speech is made, and hands its mouth shapes to the residents while it plays.
//!
//! Only two kinds of resident speak: the one whose panel is open (`inspected`) and whoever they talk to, and both
//! sides of a conversation the player started from the social menu. Lines are hand-written (`voice_lines`), or
//! written by the language model (`writer`) when it was chosen and found usable here. With subtitles on, the speech
//! bubble shows the line while it plays. Babies do not speak.
//!
//! Auto runs the voices on the graphics card and, when lines keep coming late or making speech slows the frames,
//! steps down to the processor with a message; if that is not the case or not possible, voices pause for the session.
//! The simulation falling behind while speech is made pauses them too.
//!
//! The TS's promise chains are a small state machine per line (`Saying`): its pieces asked one after another, the
//! first awaited (and timed), an answer waiting for the other side, each piece played to its end. Everything moves
//! in `update`, once a frame; new lines are decided every `TICK_MS`. Presentation only: nothing goes back to the
//! simulation.

use super::context::Moment;
use super::writer::{Finish, LlmWriter, WRITE_MS};
use super::{Clip, Out, Speech};
use crate::feed::Frame;
use client_base::content_index::Content;
use client_base::js;
use client_base::protocol_build::{SimInfo, SimLook};
use client_base::protocol_worker::SimThreadStats;
use client_base::voices::{VoiceParams, voice_for, with_tone};
use client_media::busy_share::BusyShare;
use client_media::talk_prompt::TalkText;
use client_media::visemes::VisemeTrack;
use client_media::voice_lines::{
    Line, LineKind, LineRequest, Lines, Phase, fill, scripted, speech_pieces,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

pub const TICK_MS: f64 = 100.0;
/// At most this many voices at once, and lines being made at once.
pub const MAX_VOICES: usize = 2;
pub const MAX_IN_FLIGHT: usize = 2;
/// A line not ready by then is dropped: the moment has passed.
pub const MAX_WAIT_MS: f64 = 4000.0;
/// The same for a line the language model writes (it has `WRITE_MS` of it, speech the rest).
pub const MAX_WAIT_LLM_MS: f64 = 6000.0;
/// Lines being written by the language model at once (it writes one after another).
pub const MAX_WRITING: usize = 2;
/// A line made ahead while its resident walks over is dropped if they have not arrived by then.
pub const AHEAD_MS: f64 = 60_000.0;
/// Lines this late, so many times in a row, pause voices for the session.
pub const LATE_RUN: u32 = 3;
/// Frames this slow, in this share of the frames drawn while speech is being made, pause them too.
pub const SLOW_FRAME_MS: f64 = 50.0;
const SLOW_SHARE: f64 = 0.1;
const FRAME_WINDOW: f64 = 120.0;
/// Frames this soon after the game let speech go again still carry its work (a scene being built).
const HELD_GRACE_MS: f64 = 500.0;
/// The simulation falling behind (fewer steps a second than `SIM_BEHIND` of its rate), in this share of the seconds
/// speech was being made in, pauses them too: the voices take its processor.
const SIM_BEHIND: f64 = 0.9;
const SIM_SHARE: f64 = 0.3;
const SIM_WINDOW: f64 = 20.0;
/// Speech is being made in a second when its workers were busy this share of the last few.
const MAKING_SHARE: f64 = 0.1;
/// An answer waits this long at most for the other side to finish their line.
pub const ANSWER_WAIT_MS: f64 = 15_000.0;
/// A subtitle stays this long after its line ends.
pub const SUBTITLE_LINGER_MS: f64 = 1200.0;
/// Quiet time after a resident's own thought before the next one.
pub const THOUGHT_GAP_MS: f64 = 6000.0;
/// How long a conversation the player ordered may take to begin (residents may walk over first).
pub const PLAYER_TALK_MS: f64 = 60_000.0;
/// Not every new action or mood is worth a line.
const ACTION_CHANCE: f64 = 0.6;
const EMOTION_CHANCE: f64 = 0.5;
/// The clips' sample rate (`voice/protocol.ts`).
const SAMPLE_RATE: f64 = 24_000.0;
const HEARD: usize = 50;

pub const STEP_DOWN_TOAST: &str =
    "Resident voices are switching to this computer's processor: the graphics card was too slow.";

/// What the director reads of the game's state and settings each frame.
pub struct Game<'a> {
    /// `game.inspected`.
    pub inspected: Option<f64>,
    /// `game.mode === 'live'`.
    pub live: bool,
    /// `document.hidden`.
    pub hidden: bool,
    pub speed: f64,
    pub roster: &'a [SimInfo],
    /// `settings.voices`, `subtitles`, `voiceDevice === 'auto'`.
    pub voices: bool,
    pub subtitles: bool,
    pub auto_device: bool,
    /// The language model writes the lines (`llmWrites`: chosen, and the device test found it usable here).
    pub llm_writes: bool,
}

/// The moment of a request in words (`context::gather_moment` over the game's state), for the writer.
pub trait Moments {
    fn moment(&self, text: &TalkText, req: &LineRequest, f: &Frame) -> Option<Moment>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Late,
    Frames,
    Sim,
}

/// For the debug overlay (`VoiceDirectorStats`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub speaking: usize,
    pub in_flight: usize,
    pub writing: usize,
    pub ahead: usize,
    pub spoken: u32,
    pub dropped: u32,
    /// "off", "english" or "paused".
    pub language: &'static str,
    /// "lines" or "llm".
    pub writer: &'static str,
}

#[derive(Clone, Copy, Debug, Default)]
struct SimState {
    social: f64,
    outcome: f64,
    action: f64,
    def: f64,
    interaction: f64,
    emotion: f64,
    thought: f64,
    call: f64,
    /// When this resident may next say a thought (ms).
    quiet_until: f64,
}

impl SimState {
    /// What they use or walk to use, as one key.
    fn use_key(&self) -> String {
        format!(
            "{}:{}",
            js::number_to_string(self.def),
            js::number_to_string(self.interaction)
        )
    }
}

/// A line made ahead: nothing (the animation, unknown while walking, may still find a hand-written line on arrival),
/// a line (or none, the model's reply did not pass), or being written.
#[derive(Clone, Debug)]
enum AheadLine {
    Nothing,
    Ready(Option<Line>),
    Writing(u32),
}

struct Ahead {
    key: String,
    speak: bool,
    line: AheadLine,
    at: f64,
}

/// A line the model writes (one per resident).
struct Writing {
    job: u32,
    req: LineRequest,
    finish: Finish,
    thought: bool,
    requested: f64,
    /// Written ahead: kept for the arrival (`Ahead`), its speech made; `say`: the arrival came meanwhile.
    ahead: bool,
    say: bool,
}

struct Answering {
    id: f64,
    from: f64,
    finish: Finish,
}

#[derive(Clone, Debug)]
enum Piece {
    /// Not asked yet (asked once the one before is made).
    Wait,
    Asked(String),
    Ready(Clip),
    Failed,
}

#[derive(Debug)]
enum Stage {
    /// Waiting for the first piece.
    First,
    /// An answer waiting for the other lines to end (by `uid`), until then at most; `late`: at its first piece.
    Wait {
        others: Vec<u64>,
        until: f64,
        late: f64,
    },
    /// Playing piece `k` (its clip, None: waiting for it to be made); `start`: its first sample heard (s).
    Playing {
        k: usize,
        clip: Option<u32>,
        row: usize,
        track: VisemeTrack,
        start: Option<f64>,
    },
    Done,
}

/// A line being made, and said (`play`) or only kept in the cache for later (a resident on their way).
struct Saying {
    uid: u64,
    id: f64,
    index: usize,
    pieces: Vec<String>,
    voice: VoiceParams,
    clips: Vec<Piece>,
    thought: bool,
    requested: f64,
    budget: f64,
    /// Counted in `in_flight` until every piece is made or given up on.
    counted: bool,
    timed: bool,
    play: bool,
    stage: Stage,
}

impl Saying {
    /// Done with playing: pieces not asked yet are not asked any more (a line only made keeps going).
    fn given(&self) -> bool {
        self.play && matches!(self.stage, Stage::Done)
    }

    fn settled(&self) -> bool {
        let given = self.given();
        !self
            .clips
            .iter()
            .any(|p| matches!(p, Piece::Asked(_)) || (!given && matches!(p, Piece::Wait)))
    }

    fn speaking(&self) -> bool {
        matches!(self.stage, Stage::Playing { .. })
    }
}

/// The player started a conversation: these two speak until it ends.
struct PlayerTalk {
    a: f64,
    b: f64,
    until: f64,
    started: bool,
}

pub struct Director {
    content: Rc<Content>,
    lines: Option<Lines>,
    writer: Option<LlmWriter>,
    /// The resident whose persona the model last read ahead, and that job.
    primed: Option<f64>,
    priming: Option<u32>,
    writing: HashMap<i64, Writing>,
    ahead: HashMap<i64, Ahead>,
    sims: HashMap<i64, SimState>,
    rows: HashMap<i64, usize>,
    saying: Vec<Saying>,
    next_uid: u64,
    /// Clips asked of the speech, by job and by key (one job a text and voice).
    clip_jobs: HashMap<u32, String>,
    clip_keys: HashMap<String, u32>,
    answering: HashMap<u32, Answering>,
    answers: Vec<Option<String>>,
    spoken: u32,
    dropped: u32,
    paused: bool,
    late_run: u32,
    last_frame: f64,
    frames: BusyShare,
    sim_seconds: BusyShare,
    last_sim: Option<SimThreadStats>,
    last_tick: f64,
    counter: f64,
    player_talk: Option<PlayerTalk>,
    /// The last lines chosen, `id key: text` (`__voices.heard`).
    pub heard: VecDeque<String>,
    /// Times Auto stepped the voices down, and why voices paused (if they did).
    pub stepped_down: u32,
    pub paused_why: Option<Why>,
}

fn chance(seed: f64, p: f64) -> bool {
    let mut h = js::imul(js::to_int32(seed) ^ 0x5bd1_e995, 0x27d4_eb2d);
    h ^= ((h as u32) >> 15) as i32;
    f64::from(h as u32) / 4_294_967_296.0 < p
}

fn key_of(text: &str, v: &VoiceParams) -> String {
    format!("{}|{}|{}|{}|{text}", v.style, v.pitch, v.depth, v.speed)
}

fn at(f: &Frame, row: usize, field: f64) -> f64 {
    let l = f.layout;
    let i = l.header_len + row as f64 * l.sim_stride + field;
    if !i.is_finite() || i < 0.0 {
        return f64::NAN;
    }
    f.curr.get(i as usize).map_or(f64::NAN, |v| f64::from(*v))
}

fn opt(f: &Frame, row: usize, field: Option<f64>, or: f64) -> f64 {
    field.map_or(or, |k| at(f, row, k))
}

fn count(f: &Frame) -> usize {
    let n = f
        .curr
        .get(f.layout.header.sim_count as usize)
        .copied()
        .unwrap_or(0.0);
    n.max(0.0) as usize
}

fn key(id: f64) -> i64 {
    id as i64
}

impl Director {
    pub fn new(content: Rc<Content>) -> Director {
        Director {
            content,
            lines: None,
            writer: None,
            primed: None,
            priming: None,
            writing: HashMap::new(),
            ahead: HashMap::new(),
            sims: HashMap::new(),
            rows: HashMap::new(),
            saying: Vec::new(),
            next_uid: 1,
            clip_jobs: HashMap::new(),
            clip_keys: HashMap::new(),
            answering: HashMap::new(),
            answers: Vec::new(),
            spoken: 0,
            dropped: 0,
            paused: false,
            late_run: 0,
            last_frame: 0.0,
            frames: BusyShare::new(FRAME_WINDOW, SLOW_SHARE),
            sim_seconds: BusyShare::new(SIM_WINDOW, SIM_SHARE),
            last_sim: None,
            last_tick: f64::NEG_INFINITY,
            counter: 0.0,
            player_talk: None,
            heard: VecDeque::new(),
            stepped_down: 0,
            paused_why: None,
        }
    }

    /// The voice language's lines and the model's words for it (loaded by the app; None while loading).
    pub fn set_language(&mut self, lines: Option<Lines>, talk: Option<TalkText>) {
        self.lines = lines;
        self.writer = talk.map(LlmWriter::new);
    }

    pub fn has_lines(&self) -> bool {
        self.lines.is_some()
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The player asked resident `a` to start a conversation with `b`.
    pub fn player_conversation(&mut self, a: f64, b: f64, now: f64) {
        self.player_talk = Some(PlayerTalk {
            a,
            b,
            until: now + PLAYER_TALK_MS,
            started: false,
        });
    }

    /// Walk mode's chat: resident `id`'s answer to what `from` said to them (`before`: the talk so far), said aloud
    /// too; comes out of `take_answers` (None: the model gives none, or its words are still loading).
    #[allow(clippy::too_many_arguments)]
    pub fn answer(
        &mut self,
        id: f64,
        from: f64,
        words: &str,
        before: &str,
        f: &Frame,
        g: &Game,
        speech: &mut dyn Speech,
        moments: &dyn Moments,
    ) {
        let Some(writer) = &self.writer else {
            self.answers.push(None);
            return;
        };
        let Some(row) = (0..count(f)).find(|&i| at(f, i, f.layout.sim.id) == id) else {
            self.answers.push(None);
            return;
        };
        let req = LineRequest {
            emotion: Some("calm".into()),
            ..request(id, row, -1.0, LineKind::Emotion, 0.0)
        };
        let req = LineRequest {
            partner: from,
            ..req
        };
        let other = first_name(g, from);
        let asked = moments
            .moment(&writer.text, &req, f)
            .and_then(|m| writer.answer(m, &other, words, before, f.now));
        match asked {
            Some((ask, finish)) => {
                let job = speech.generate(ask);
                self.answering.insert(job, Answering { id, from, finish });
            }
            None => self.answers.push(None),
        }
    }

    /// A line said now by resident `id`, as an answer is (a bench's check: `__voices.say`).
    pub fn say_now(&mut self, id: f64, text: &str, f: &Frame, g: &Game, speech: &mut dyn Speech) {
        let Some(row) = (0..count(f)).find(|&i| at(f, i, f.layout.sim.id) == id) else {
            return;
        };
        let line = Line {
            text: text.into(),
            tone: None,
            key: "bench".into(),
        };
        self.say(
            id,
            row,
            &line,
            -1.0,
            false,
            f.now,
            f.now,
            MAX_WAIT_MS,
            g,
            speech,
        );
    }

    /// The model's replies being written for lines (a session that ends aborts them).
    pub fn writing_jobs(&self) -> Vec<u32> {
        self.writing.values().map(|w| w.job).collect()
    }

    /// The answers walk mode's chat asked for, as they came.
    pub fn take_answers(&mut self) -> Vec<Option<String>> {
        std::mem::take(&mut self.answers)
    }

    /// Once a frame: what the speech and the model gave taken in, the lines moved on, the frames and the simulation
    /// watched; every `TICK_MS` who says what decided. `sim`: the simulation worker's latest report.
    pub fn update(
        &mut self,
        f: &Frame,
        g: &Game,
        sim: Option<&SimThreadStats>,
        speech: &mut dyn Speech,
        out: &mut dyn Out,
        moments: &dyn Moments,
    ) {
        let now = f.now;
        self.take_in(f, g, speech, out);
        self.advance(f, g, speech, out);
        self.watch_frames(now, g, speech, out);
        self.watch_sim(now, g, sim, speech, out);
        if now - self.last_tick < TICK_MS {
            return;
        }
        self.last_tick = now;
        if !g.voices || self.paused {
            self.stop_all(speech, out);
            return;
        }

        let n = count(f);
        let k = &f.layout.sim;
        self.rows.clear();
        for i in 0..n {
            self.rows.insert(key(at(f, i, k.id)), i);
        }
        let stale: Vec<i64> = self
            .ahead
            .iter()
            .filter(|(id, a)| now - a.at > AHEAD_MS || !self.rows.contains_key(id))
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.drop_ahead(id, speech);
        }

        // A newly picked resident's persona is read ahead by the language model.
        if g.inspected != self.primed
            && let Some(inspected) = g.inspected
            && g.llm_writes
            && speech.llm_ready()
            && let Some(writer) = &self.writer
            && let Some(&row) = self.rows.get(&key(inspected))
        {
            self.primed = Some(inspected);
            let req = LineRequest {
                emotion: Some("happy".into()),
                ..request(inspected, row, -1.0, LineKind::Emotion, 0.0)
            };
            if let Some(ask) = moments
                .moment(&writer.text, &req, f)
                .and_then(|m| writer.prime(&m))
            {
                if let Some(old) = self.priming.take() {
                    speech.abort(old);
                }
                self.priming = Some(speech.generate(ask));
            }
        }

        // Who may speak this tick.
        let mut voiced: HashSet<i64> = HashSet::new();
        for i in 0..n {
            let id = at(f, i, k.id);
            let talk = self
                .player_talk
                .as_ref()
                .is_some_and(|t| id == t.a || id == t.b);
            if Some(id) == g.inspected || talk {
                voiced.insert(key(id));
                let partner = at(f, i, k.partner);
                if at(f, i, k.social) > 0.0 && partner >= 0.0 && (partner as usize) < n {
                    voiced.insert(key(at(f, partner as usize, k.id)));
                }
            }
        }
        if let Some(t) = &mut self.player_talk {
            let busy = [t.a, t.b].iter().any(|&id| {
                (0..n)
                    .find(|&i| at(f, i, k.id) == id)
                    .is_some_and(|i| at(f, i, k.social) > 0.0)
            });
            if busy {
                t.started = true;
            } else if t.started || now > t.until {
                self.player_talk = None;
            }
        }

        // Nothing is said while the device test runs (it measures the voices and the model), nor while the game
        // holds speech off (loading, a focus switch).
        let quiet =
            !g.live || g.hidden || self.lines.is_none() || speech.testing() || speech.held();
        let fast = g.speed >= 3.0;
        for i in 0..n {
            let id = at(f, i, k.id);
            let mut next = SimState {
                social: at(f, i, k.social),
                outcome: at(f, i, k.outcome),
                action: at(f, i, k.action),
                def: opt(f, i, k.object_def, -1.0),
                interaction: opt(f, i, k.interaction, -1.0),
                emotion: at(f, i, k.emotion),
                thought: opt(f, i, k.thought, 0.0),
                call: opt(f, i, k.call, 0.0),
                quiet_until: 0.0,
            };
            let prev = self.sims.get(&key(id)).copied();
            next.quiet_until = prev.map_or(0.0, |p| p.quiet_until);
            self.sims.insert(key(id), next);
            let Some(prev) = prev else { continue };
            if quiet || !voiced.contains(&key(id)) {
                continue;
            }
            // At high speed only the conversation the player started is voiced.
            let player_side = self.player_talk.as_ref().is_some_and(|t| {
                id == t.a || id == t.b || {
                    let partner = at(f, i, k.partner);
                    at(f, i, k.social) > 0.0
                        && partner >= 0.0
                        && [t.a, t.b].contains(&at(f, partner as usize, k.id))
                }
            });
            if fast && !player_side {
                continue;
            }
            self.set_out(&prev, &next, f, g, i, id, now, speech, moments);
            if let Some(e) = self.event(&prev, &next, f, g, i, id, now) {
                self.write(e, f, g, now, speech, out, moments);
            }
        }
        self.pan(f, out);
    }

    /// For the debug overlay.
    pub fn stats(&self, g: &Game) -> Stats {
        Stats {
            speaking: self.saying.iter().filter(|s| s.speaking()).count(),
            in_flight: self.in_flight(),
            writing: self.writing.len(),
            ahead: self.ahead.len(),
            spoken: self.spoken,
            dropped: self.dropped,
            language: if !g.voices {
                "off"
            } else if self.paused {
                "paused"
            } else {
                "english"
            },
            writer: if g.llm_writes { "llm" } else { "lines" },
        }
    }

    fn in_flight(&self) -> usize {
        self.saying
            .iter()
            .filter(|s| s.counted && !s.settled())
            .count()
    }

    /// The game's session ended: voices paused for it may start again, nothing more is written or said.
    pub fn dispose(&mut self, speech: &mut dyn Speech, out: &mut dyn Out) {
        if self.paused {
            speech.resume();
        }
        for (_, w) in self.writing.drain() {
            speech.abort(w.job);
        }
        self.stop_all(speech, out);
        for s in &mut self.saying {
            s.stage = Stage::Done;
        }
        self.saying.clear();
    }

    // ---- taking in what came ------------------------------------------------------------------------------------

    fn take_in(&mut self, f: &Frame, g: &Game, speech: &mut dyn Speech, out: &mut dyn Out) {
        let now = f.now;
        let mut made: HashMap<String, Option<Clip>> = HashMap::new();
        for (job, clip) in speech.take_clips() {
            if let Some(k) = self.clip_jobs.remove(&job) {
                self.clip_keys.remove(&k);
                made.insert(k, clip);
            }
        }
        if !made.is_empty() {
            for s in &mut self.saying {
                for p in &mut s.clips {
                    if let Piece::Asked(k) = p
                        && let Some(c) = made.get(k)
                    {
                        *p = c.clone().map_or(Piece::Failed, Piece::Ready);
                    }
                }
            }
        }
        for (job, reply) in speech.take_replies() {
            if self.priming == Some(job) {
                self.priming = None;
                continue;
            }
            if let Some(a) = self.answering.remove(&job) {
                let text = a.finish.text(reply.as_ref());
                if let Some(text) = &text {
                    // (Said by the row they are at now: the rows may have moved while the model wrote.)
                    if let Some(row) = (0..count(f)).find(|&i| at(f, i, f.layout.sim.id) == a.id) {
                        let line = Line {
                            text: text.clone(),
                            tone: None,
                            key: "llm:chat".into(),
                        };
                        self.say(
                            a.id,
                            row,
                            &line,
                            a.from,
                            false,
                            now,
                            now,
                            MAX_WAIT_LLM_MS,
                            g,
                            speech,
                        );
                    }
                }
                self.answers.push(text);
                continue;
            }
            let Some(id) = self
                .writing
                .iter()
                .find(|(_, w)| w.job == job)
                .map(|(id, _)| *id)
            else {
                continue;
            };
            let w = self.writing.remove(&id).expect("found");
            let line = w.finish.line(reply.as_ref());
            if w.ahead {
                if let Some(a) = self.ahead.get_mut(&id)
                    && matches!(a.line, AheadLine::Writing(j) if j == job)
                {
                    a.line = AheadLine::Ready(line.clone());
                }
                if let Some(l) = &line {
                    self.make(w.req.speaker, l, g, speech);
                    if w.say {
                        self.say(
                            w.req.speaker,
                            w.req.row as usize,
                            l,
                            w.req.partner,
                            w.thought,
                            now,
                            w.requested,
                            MAX_WAIT_MS,
                            g,
                            speech,
                        );
                    }
                }
                continue;
            }
            match line {
                Some(l) => self.say(
                    w.req.speaker,
                    w.req.row as usize,
                    &l,
                    w.req.partner,
                    w.thought,
                    now,
                    w.requested,
                    MAX_WAIT_LLM_MS,
                    g,
                    speech,
                ),
                // Not written in time counts as late; a line that did not pass does not.
                None if now - w.requested >= WRITE_MS => {
                    self.timed(w.requested, f64::INFINITY, MAX_WAIT_LLM_MS, g, speech, out)
                }
                None => self.dropped += 1,
            }
        }
        let ended = out.take_ended();
        if !ended.is_empty() {
            for s in &mut self.saying {
                if let Stage::Playing { clip: Some(c), .. } = &s.stage
                    && ended.contains(c)
                    && let Stage::Playing { k, clip, .. } = &mut s.stage
                {
                    *k += 1;
                    *clip = None;
                }
            }
        }
    }

    /// Moves each line on: the next piece asked, the first awaited, an answer's wait, pieces played.
    fn advance(&mut self, f: &Frame, g: &Game, speech: &mut dyn Speech, out: &mut dyn Out) {
        let now = f.now;
        let mut late: Vec<(f64, f64, f64)> = Vec::new();
        let playing: Vec<(u64, f64)> = self
            .saying
            .iter()
            .filter(|s| s.speaking())
            .map(|s| (s.uid, s.id))
            .collect();
        let mut speaking = self.saying.iter().filter(|s| s.speaking()).count();
        let mut quiet_rows: Vec<usize> = Vec::new();
        for i in 0..self.saying.len() {
            // Each piece is asked for once the one before is made, so another line's can go between.
            {
                let s = &mut self.saying[i];
                let given = s.given();
                for j in 0..s.clips.len() {
                    match &s.clips[j] {
                        Piece::Wait
                            if !given && (j == 0 || matches!(s.clips[j - 1], Piece::Ready(_))) =>
                        {
                            let text = s.pieces[j].clone();
                            s.clips[j] = match speech.cached_clip(&text, &s.voice) {
                                Some(c) => Piece::Ready(c),
                                None => {
                                    let k = key_of(&text, &s.voice);
                                    if !self.clip_keys.contains_key(&k) {
                                        let job = speech.speak(&text, &s.voice);
                                        self.clip_jobs.insert(job, k.clone());
                                        self.clip_keys.insert(k.clone(), job);
                                    }
                                    Piece::Asked(k)
                                }
                            };
                        }
                        Piece::Wait if j > 0 && matches!(s.clips[j - 1], Piece::Failed) => {
                            s.clips[j] = Piece::Failed;
                        }
                        _ => {}
                    }
                }
                if s.counted && !s.timed && matches!(s.clips[0], Piece::Ready(_)) {
                    s.timed = true;
                    late.push((s.requested, now - s.requested, s.budget));
                }
            }
            let s = &mut self.saying[i];
            loop {
                match &mut s.stage {
                    Stage::Done => break,
                    Stage::First => {
                        if !s.play {
                            s.stage = Stage::Done;
                            continue;
                        }
                        match &s.clips[0] {
                            Piece::Ready(_) => {}
                            Piece::Failed => {
                                s.stage = Stage::Done;
                                continue;
                            }
                            _ => break,
                        }
                        let late = now - s.requested;
                        // An answer waits for the other side to finish (within reason): the lines of others playing
                        // as its first piece was made.
                        let others = if s.thought {
                            vec![]
                        } else {
                            playing
                                .iter()
                                .filter(|(_, id)| *id != s.id)
                                .map(|(u, _)| *u)
                                .collect()
                        };
                        s.stage = Stage::Wait {
                            others,
                            until: now + ANSWER_WAIT_MS,
                            late,
                        };
                    }
                    Stage::Wait {
                        others,
                        until,
                        late,
                    } => {
                        let waiting = now < *until
                            && others.iter().any(|u| playing.iter().any(|p| p.0 == *u));
                        if waiting {
                            break;
                        }
                        let late = *late;
                        if !g.voices {
                            s.stage = Stage::Done;
                            continue;
                        }
                        if late > s.budget + 3000.0 || speaking >= MAX_VOICES {
                            self.dropped += 1;
                            s.stage = Stage::Done;
                            continue;
                        }
                        s.stage = Stage::Playing {
                            k: 0,
                            clip: None,
                            row: usize::MAX,
                            track: VisemeTrack::default(),
                            start: None,
                        };
                        speaking += 1;
                        self.spoken += 1;
                    }
                    Stage::Playing {
                        k,
                        clip,
                        row,
                        track,
                        start,
                    } => {
                        if let Some(c) = clip {
                            if start.is_none()
                                && let Some(t) = out.started(*c)
                            {
                                *start = Some(t);
                                out.set_speech(*row, Some(track), t);
                            }
                            break;
                        }
                        if *k >= s.pieces.len() || !g.voices {
                            if *row != usize::MAX {
                                quiet_rows.push(*row);
                            }
                            s.stage = Stage::Done;
                            if let Some(st) = self.sims.get_mut(&key(s.id))
                                && s.thought
                            {
                                st.quiet_until = st.quiet_until.max(now + THOUGHT_GAP_MS);
                            }
                            continue;
                        }
                        let c = match &s.clips[*k] {
                            Piece::Ready(c) => c.clone(),
                            Piece::Failed => {
                                *k = s.pieces.len();
                                continue;
                            }
                            _ => break,
                        };
                        // Where the resident is now (rows move as residents come and go).
                        let r = if *row != usize::MAX {
                            *row
                        } else {
                            self.rows.get(&key(s.id)).copied().unwrap_or(s.index)
                        };
                        let place =
                            out.place_for(r, at(f, r, f.layout.sim.x), at(f, r, f.layout.sim.z));
                        let secs = c.samples.len() as f64 / SAMPLE_RATE;
                        let Some(h) = out.play(c.samples, place) else {
                            *k = s.pieces.len();
                            continue;
                        };
                        *row = r;
                        *track = c.visemes;
                        *clip = Some(h);
                        *start = None;
                        if g.subtitles {
                            out.subtitle(s.id, &s.pieces[*k], secs * 1000.0 + SUBTITLE_LINGER_MS);
                        }
                    }
                }
            }
        }
        for row in quiet_rows {
            self.quiet(row, out);
        }
        // Lines said and made, with nothing more coming, go.
        self.saying
            .retain(|s| !(matches!(s.stage, Stage::Done) && s.settled()));
        for (requested, ms, budget) in late {
            self.timed(requested, ms, budget, g, speech, out);
        }
    }

    // ---- what to say ----------------------------------------------------------------------------------------------

    /// A resident setting out to use something (the object and interaction show while they walk, the animation only
    /// once there): the dice decide now whether they will speak, and if so the line is written and its speech made on
    /// the way, so it plays the moment they arrive (`event`). A plan given up on the way is forgotten.
    #[allow(clippy::too_many_arguments)]
    fn set_out(
        &mut self,
        prev: &SimState,
        next: &SimState,
        f: &Frame,
        g: &Game,
        i: usize,
        id: f64,
        now: f64,
        speech: &mut dyn Speech,
        moments: &dyn Moments,
    ) {
        let going = next.action < 0.0 && next.def >= 0.0 && next.interaction >= 0.0;
        let use_key = if going { next.use_key() } else { String::new() };
        let k = key(id);
        if let Some(have) = self.ahead.get(&k)
            && have.key != use_key
            && next.action < 0.0
        {
            // Off somewhere else before arriving: that plan is forgotten.
            self.drop_ahead(k, speech);
        }
        if !going
            || self.ahead.get(&k).is_some_and(|a| a.key == use_key)
            || (next.def == prev.def && next.interaction == prev.interaction)
        {
            return;
        }
        // In their quiet time after a line: decided on arrival instead.
        if now < next.quiet_until {
            return;
        }
        self.counter += 1.0;
        let seed = id * 7919.0 + self.counter;
        if !chance(seed + 1.0, ACTION_CHANCE) {
            self.ahead.insert(
                k,
                Ahead {
                    key: use_key,
                    speak: false,
                    line: AheadLine::Nothing,
                    at: now,
                },
            );
            return;
        }
        let object = self.content.object_list.get(next.def as usize);
        let interaction = object
            .and_then(|o| o.interactions.get(next.interaction as usize))
            .map(|x| x.id.clone());
        let req = LineRequest {
            object: object.map(|o| o.id.clone()),
            interaction,
            ..request(id, i, -1.0, LineKind::Use, seed)
        };
        let mut line = AheadLine::Nothing;
        if !g.llm_writes {
            if let Some(l) = self.lines.as_mut().and_then(|lines| scripted(lines, &req)) {
                line = AheadLine::Ready(Some(l));
            }
        } else if let Some(writer) = &self.writer
            && speech.llm_ready()
            && self.writing.len() < MAX_WRITING
        {
            if let Some(w) = self.writing.remove(&k) {
                speech.abort(w.job);
            }
            let asked = moments
                .moment(&writer.text, &req, f)
                .and_then(|m| writer.write(m, self.lines.as_ref(), &req));
            line = match asked {
                Some((ask, finish)) => {
                    let job = speech.generate(ask);
                    self.writing.insert(
                        k,
                        Writing {
                            job,
                            req: req.clone(),
                            finish,
                            thought: false,
                            requested: now,
                            ahead: true,
                            say: false,
                        },
                    );
                    AheadLine::Writing(job)
                }
                None => AheadLine::Ready(None),
            };
        }
        // The speech too, so arriving plays it from the cache.
        if let AheadLine::Ready(Some(l)) = &line {
            let l = l.clone();
            self.make(id, &l, g, speech);
        }
        self.ahead.insert(
            k,
            Ahead {
                key: use_key,
                speak: true,
                line,
                at: now,
            },
        );
    }

    /// Forgets the line made ahead for resident `id` (and stops writing it, if it still is).
    fn drop_ahead(&mut self, id: i64, speech: &mut dyn Speech) {
        let Some(a) = self.ahead.remove(&id) else {
            return;
        };
        if let AheadLine::Writing(job) = a.line
            && self.writing.get(&id).is_some_and(|w| w.job == job)
        {
            self.writing.remove(&id);
            speech.abort(job);
        }
    }

    /// What just changed for resident `id` (row `i`) that is worth a line, if anything.
    #[allow(clippy::too_many_arguments)]
    fn event(
        &mut self,
        prev: &SimState,
        next: &SimState,
        f: &Frame,
        g: &Game,
        i: usize,
        id: f64,
        now: f64,
    ) -> Option<Event> {
        let k = &f.layout.sim;
        self.counter += 1.0;
        let seed = id * 7919.0 + self.counter;
        let partner = at(f, i, k.partner);
        let partner_id = if partner >= 0.0 {
            at(f, partner as usize, k.id)
        } else {
            -1.0
        };
        let role = at(f, i, k.role);
        // Conversations: the one who starts says the opener, the other answers once the outcome shows (those listening
        // in, role 3, say nothing).
        if next.social > 0.0 {
            let def = self.content.social((next.social - 1.0) as usize)?;
            let social = |phase| LineRequest {
                social: Some(def.id.clone()),
                phase: Some(phase),
                ..request(id, i, partner_id, LineKind::Social, seed)
            };
            if role == 1.0 && next.social != prev.social {
                return Some(Event::new(social(Phase::Start), false));
            }
            if role == 2.0 && prev.outcome == 0.0 && next.outcome > 0.0 {
                let phase = if next.outcome == 1.0 {
                    Phase::Good
                } else {
                    Phase::Bad
                };
                return Some(Event::new(social(phase), false));
            }
            return None;
        }
        // Calling someone over: their name.
        if next.call > 0.0 && next.call != prev.call {
            let name = first_name(g, next.call - 1.0);
            if name.is_empty() {
                return None;
            }
            let req = LineRequest {
                name: Some(name),
                ..request(id, i, next.call - 1.0, LineKind::Call, seed)
            };
            return Some(Event::new(req, false));
        }
        if now < next.quiet_until {
            return None;
        }
        if next.thought > 0.0 && next.thought != prev.thought {
            let subject = opt(f, i, k.thought_subject, 0.0);
            let req = LineRequest {
                thought: Some(next.thought),
                thought_subject: Some(subject),
                ..request(id, i, -1.0, LineKind::Thought, seed)
            };
            return Some(Event::new(req, true));
        }
        if next.emotion > 0.0
            && next.emotion != prev.emotion
            && chance(seed, EMOTION_CHANCE)
            && let Some(e) = self.content.emotions.get((next.emotion - 1.0) as usize)
        {
            let req = LineRequest {
                emotion: Some(e.id.clone()),
                ..request(id, i, -1.0, LineKind::Emotion, seed)
            };
            return Some(Event::new(req, true));
        }
        // Starting something, or going on to another thing with the same animation (a snack, then a meal).
        let started = next.action != prev.action
            || next.def != prev.def
            || next.interaction != prev.interaction;
        if next.action >= 0.0 && started {
            // Arrived where they set out to: what was decided (and made) on the way holds.
            let ahead = self
                .ahead
                .get(&key(id))
                .filter(|a| a.key == next.use_key())
                .map(|a| (a.speak, a.line.clone()));
            if ahead.is_some() {
                self.ahead.remove(&key(id));
            }
            let speak = match &ahead {
                Some((speak, _)) => *speak,
                None => chance(seed + 1.0, ACTION_CHANCE),
            };
            if !speak {
                return None;
            }
            let object = (next.def >= 0.0)
                .then(|| self.content.object_list.get(next.def as usize))
                .flatten();
            let interaction = (next.interaction >= 0.0)
                .then(|| object.and_then(|o| o.interactions.get(next.interaction as usize)))
                .flatten()
                .map(|x| x.id.clone());
            let req = LineRequest {
                object: object.map(|o| o.id.clone()),
                interaction,
                tag: f.layout.actions.get(next.action as usize).cloned(),
                ..request(id, i, -1.0, LineKind::Use, seed)
            };
            let mut e = Event::new(req, true);
            e.ahead = ahead
                .map(|(_, l)| l)
                .filter(|l| !matches!(l, AheadLine::Nothing));
            return Some(e);
        }
        None
    }

    /// The line for an event: hand-written at once, or written by the language model (one at a time per resident,
    /// a newer event replacing theirs); then said.
    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        e: Event,
        f: &Frame,
        g: &Game,
        now: f64,
        speech: &mut dyn Speech,
        out: &mut dyn Out,
        moments: &dyn Moments,
    ) {
        let Event {
            req,
            thought,
            ahead,
        } = e;
        let id = req.speaker;
        let k = key(id);
        if let Some(ahead) = ahead {
            // Made on the way over: said from the cache (or as soon as it is there).
            match ahead {
                AheadLine::Ready(Some(line)) => self.say(
                    id,
                    req.row as usize,
                    &line,
                    req.partner,
                    thought,
                    now,
                    now,
                    MAX_WAIT_MS,
                    g,
                    speech,
                ),
                AheadLine::Writing(job) => {
                    if let Some(w) = self.writing.get_mut(&k)
                        && w.job == job
                    {
                        w.say = true;
                        w.thought = thought;
                        w.requested = now;
                        w.req.row = req.row;
                        w.req.partner = req.partner;
                    }
                }
                _ => {}
            }
            return;
        }
        // (A name called out is said as it is.)
        let writer = if g.llm_writes && req.kind != LineKind::Call {
            self.writer.as_ref()
        } else {
            None
        };
        let Some(writer) = writer else {
            if let Some(line) = self.lines.as_mut().and_then(|l| scripted(l, &req)) {
                self.say(
                    id,
                    req.row as usize,
                    &line,
                    req.partner,
                    thought,
                    now,
                    now,
                    MAX_WAIT_MS,
                    g,
                    speech,
                );
            }
            return;
        };
        // Nothing is written while the model loads: the moment passes.
        if !speech.llm_ready() {
            return;
        }
        if let Some(w) = self.writing.remove(&k) {
            speech.abort(w.job);
        }
        if self.writing.len() >= MAX_WRITING {
            self.dropped += 1;
            return;
        }
        if thought && let Some(s) = self.sims.get_mut(&k) {
            s.quiet_until = now + THOUGHT_GAP_MS;
        }
        let asked = moments
            .moment(&writer.text, &req, f)
            .and_then(|m| writer.write(m, self.lines.as_ref(), &req));
        let Some((ask, finish)) = asked else {
            self.dropped += 1;
            return;
        };
        let job = speech.generate(ask);
        self.writing.insert(
            k,
            Writing {
                job,
                req,
                finish,
                thought,
                requested: now,
                ahead: false,
                say: false,
            },
        );
        let _ = out;
    }

    /// Says a line: its speech from the cache or made, then played, a piece at a time (`speech_pieces`): a long line
    /// starts once its first piece is made, the next one being made while one plays. `requested`: when the moment
    /// was; `budget`: how late its first piece may be.
    #[allow(clippy::too_many_arguments)]
    fn say(
        &mut self,
        id: f64,
        index: usize,
        line: &Line,
        partner: f64,
        thought: bool,
        now: f64,
        requested: f64,
        budget: f64,
        g: &Game,
        speech: &mut dyn Speech,
    ) {
        let Some((text, voice, pieces)) = spoken_as(g, id, line, partner) else {
            return;
        };
        self.heard
            .push_back(format!("{} {}: {text}", js::number_to_string(id), line.key));
        if self.heard.len() > HEARD {
            self.heard.pop_front();
        }
        // A line said before plays at once, even while the engine is unloaded.
        let cached = pieces.iter().all(|p| speech.has_clip(p, &voice));
        if !cached {
            // Nothing new is said while the engine loads: the moment passes.
            if !speech.voice_ready() {
                return;
            }
            if self.in_flight() >= MAX_IN_FLIGHT {
                self.dropped += 1;
                return;
            }
        }
        if thought && let Some(s) = self.sims.get_mut(&key(id)) {
            s.quiet_until = now + THOUGHT_GAP_MS;
        }
        self.push(
            id, index, pieces, voice, thought, requested, budget, !cached, true,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        id: f64,
        index: usize,
        pieces: Vec<String>,
        voice: VoiceParams,
        thought: bool,
        requested: f64,
        budget: f64,
        counted: bool,
        play: bool,
    ) {
        let uid = self.next_uid;
        self.next_uid += 1;
        self.saying.push(Saying {
            uid,
            id,
            index,
            clips: vec![Piece::Wait; pieces.len()],
            pieces,
            voice,
            thought,
            requested,
            budget,
            counted,
            // (A line only made is not timed.)
            timed: !play,
            play,
            stage: Stage::First,
        });
    }

    /// Makes a line's speech into the cache without playing it (for a resident on their way somewhere).
    fn make(&mut self, id: f64, line: &Line, g: &Game, speech: &mut dyn Speech) {
        let Some((_, voice, pieces)) = spoken_as(g, id, line, -1.0) else {
            return;
        };
        if self.in_flight() >= MAX_IN_FLIGHT || !speech.voice_ready() {
            return;
        }
        if pieces.iter().all(|p| speech.has_clip(p, &voice)) {
            return;
        }
        self.push(id, 0, pieces, voice, false, 0.0, 0.0, true, false);
    }

    /// How long a line asked for at `requested` took to make (waiting included); too many late ones in a row pause
    /// voices. One the game held up says nothing about the engine.
    fn timed(
        &mut self,
        requested: f64,
        ms: f64,
        budget: f64,
        g: &Game,
        speech: &mut dyn Speech,
        out: &mut dyn Out,
    ) {
        if ms > budget && speech.held_since(requested) {
            return;
        }
        self.late_run = if ms > budget { self.late_run + 1 } else { 0 };
        if self.late_run >= LATE_RUN {
            self.pause(Why::Late, g, speech, out);
        }
    }

    // ---- watching the frames and the simulation --------------------------------------------------------------

    /// Counts slow frames while speech is being made, against those while it is not.
    fn watch_frames(&mut self, now: f64, g: &Game, speech: &mut dyn Speech, out: &mut dyn Out) {
        let dt = now - self.last_frame;
        self.last_frame = now;
        // Gaps from a hidden tab or a paused game say nothing about voices, nor do the game's own slow frames while
        // it holds speech off (and just after).
        if dt <= 0.0
            || dt > 1000.0
            || g.hidden
            || self.paused
            || speech.held_since(now - HELD_GRACE_MS)
        {
            return;
        }
        let making = (self.in_flight() > 0 && speech.voice_ready()) || !self.writing.is_empty();
        if self.frames.add(making, dt > SLOW_FRAME_MS) {
            self.pause(Why::Frames, g, speech, out);
        }
    }

    /// Counts the simulation's seconds behind its rate while speech is being made, against those while it is not
    /// (its reports come once a second).
    fn watch_sim(
        &mut self,
        now: f64,
        g: &Game,
        sim: Option<&SimThreadStats>,
        speech: &mut dyn Speech,
        out: &mut dyn Out,
    ) {
        let Some(s) = sim else { return };
        if self.last_sim.as_ref() == Some(s) {
            return;
        }
        self.last_sim = Some(s.clone());
        if g.hidden
            || self.paused
            || speech.held_since(now - 1000.0 - HELD_GRACE_MS)
            || s.target_per_second <= 0.0
        {
            return;
        }
        let making = speech.busy() > MAKING_SHARE;
        if self.sim_seconds.add(
            making,
            s.steps_per_second < s.target_per_second * SIM_BEHIND,
        ) {
            self.pause(Why::Sim, g, speech, out);
        }
    }

    /// Speech is late or slow. Auto first steps the engine down to the processor (the card was too slow); if that is
    /// not the case, or it cannot start, voices pause for the session.
    fn pause(&mut self, why: Why, g: &Game, speech: &mut dyn Speech, out: &mut dyn Out) {
        if self.paused {
            return;
        }
        // (A simulation short of processor would only be worse with the voices on it.)
        if why != Why::Sim && g.auto_device && speech.voice_on_gpu() {
            if !speech.step_down() {
                self.pause_for_session(why, speech, out);
                return;
            }
            self.stepped_down += 1;
            // Give the processor a clean window to prove itself.
            self.late_run = 0;
            self.frames.reset();
            self.sim_seconds.reset();
            out.toast(STEP_DOWN_TOAST, 6000.0);
            return;
        }
        self.pause_for_session(why, speech, out);
    }

    fn pause_for_session(&mut self, why: Why, speech: &mut dyn Speech, out: &mut dyn Out) {
        self.paused = true;
        self.paused_why = Some(why);
        speech.pause();
        if speech.llm_on() {
            speech.unload_llm();
        }
        out.toast(
            match why {
                Why::Late => {
                    "Resident voices are paused for now: speech came too slowly on this computer."
                }
                Why::Sim => {
                    "Resident voices are paused for now: making speech held the simulation back."
                }
                Why::Frames => {
                    "Resident voices are paused for now: making speech slowed the game down."
                }
            },
            6000.0,
        );
    }

    // ---- the mouths and the places ---------------------------------------------------------------------------

    /// Stops the mouth shapes on `row` unless another line is playing there.
    fn quiet(&self, row: usize, out: &mut dyn Out) {
        let busy = self
            .saying
            .iter()
            .any(|s| matches!(&s.stage, Stage::Playing { row: r, .. } if *r == row));
        if !busy {
            out.set_speech(row, None, 0.0);
        }
    }

    fn pan(&mut self, f: &Frame, out: &mut dyn Out) {
        let n = count(f);
        let mut moved: Vec<usize> = Vec::new();
        for s in &mut self.saying {
            let Stage::Playing {
                clip,
                row,
                track,
                start,
                ..
            } = &mut s.stage
            else {
                continue;
            };
            let Some(i) = (0..n).find(|&i| at(f, i, f.layout.sim.id) == s.id) else {
                continue;
            };
            if let Some(c) = clip {
                out.set_place(
                    *c,
                    out.place_for(i, at(f, i, f.layout.sim.x), at(f, i, f.layout.sim.z)),
                );
            }
            // Their row moved: the mouth shapes go with them.
            if i != *row && *row != usize::MAX {
                moved.push(*row);
                *row = i;
                if let Some(t) = start {
                    out.set_speech(i, Some(track), *t);
                }
            }
        }
        for old in moved {
            self.quiet(old, out);
        }
    }

    fn stop_all(&mut self, speech: &mut dyn Speech, out: &mut dyn Out) {
        for (_, w) in self.writing.drain() {
            speech.abort(w.job);
        }
        self.ahead.clear();
        for s in &mut self.saying {
            if let Stage::Playing { clip, row, .. } = &s.stage {
                if let Some(c) = clip {
                    out.stop(*c);
                }
                if *row != usize::MAX {
                    out.set_speech(*row, None, 0.0);
                }
                s.stage = Stage::Done;
            }
        }
        // (Their ends come back from `take_ended`: no line is playing them any more.)
        let _ = out.take_ended();
    }
}

/// What a line is about, and how it is said.
struct Event {
    req: LineRequest,
    thought: bool,
    ahead: Option<AheadLine>,
}

impl Event {
    fn new(req: LineRequest, thought: bool) -> Event {
        Event {
            req,
            thought,
            ahead: None,
        }
    }
}

fn request(speaker: f64, row: usize, partner: f64, kind: LineKind, seed: f64) -> LineRequest {
    LineRequest {
        speaker,
        row: row as f64,
        partner,
        kind,
        social: None,
        phase: None,
        object: None,
        interaction: None,
        tag: None,
        emotion: None,
        thought: None,
        thought_subject: None,
        name: None,
        seed,
    }
}

fn first_name(g: &Game, id: f64) -> String {
    g.roster
        .iter()
        .find(|s| s.id == id)
        .map_or("", |s| s.name.as_str())
        .split(' ')
        .next()
        .unwrap_or("")
        .to_string()
}

/// A resident's voice (babies do not speak).
fn voice_of(g: &Game, id: f64) -> Option<VoiceParams> {
    let info = g.roster.iter().find(|s| s.id == id)?;
    if info.stage.as_deref() == Some("baby") {
        return None;
    }
    let choice = match &info.appearance {
        SimLook::Look(a) => a.voice.as_ref(),
        SimLook::Seeded(s) => s.voice.as_ref(),
        SimLook::Unset(_) => None,
    };
    Some(voice_for(
        id,
        Some(&info.gender),
        info.stage.as_deref(),
        choice,
    ))
}

/// A line as resident `id` says it: the names filled in, their voice with the line's tone, and its pieces.
fn spoken_as(
    g: &Game,
    id: f64,
    line: &Line,
    partner: f64,
) -> Option<(String, VoiceParams, Vec<String>)> {
    let own = voice_of(g, id)?;
    let other = if partner >= 0.0 {
        first_name(g, partner)
    } else {
        String::new()
    };
    let text = fill(&line.text, &first_name(g, id), &other);
    let pieces = speech_pieces(&text);
    Some((text, with_tone(&own, line.tone.as_deref()), pieces))
}

#[cfg(test)]
pub(super) fn chance_of(seed: f64, p: f64) -> bool {
    chance(seed, p)
}
