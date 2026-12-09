//! The director over a fake speech engine and a fake output: who speaks, a line's pieces asked one after another
//! and played with their mouth shapes and subtitles, the limits, the answers' wait, the line made on the way, the
//! language model's lines, and the step-down and pauses (late lines, slow frames, the simulation behind).
//!
//! `voice/index.ts` has no unit tests (tests.md: none to port); the cases follow its rules line by line.

use super::context::Moment;
use super::director::{Director, Game, Moments, STEP_DOWN_TOAST, chance_of};
use super::{Ask, Clip, Out, Reply, Speech};
use crate::commands::Place;
use crate::feed::Frame;
use crate::testing::sim_layout;
use client_base::content_index::Content;
use client_base::protocol_build::SimInfo;
use client_base::protocol_worker::SimThreadStats;
use client_base::snapshot_layout::SnapshotLayout;
use client_base::testing::merged_content;
use client_base::voices::VoiceParams;
use client_media::talk_prompt::{LineEvent, Persona, Situation, SocialPhase, TalkText};
use client_media::visemes::VisemeTrack;
use client_media::voice_lines::{LineRequest, Lines};
use sim_core::snapshot::{self as s, sim};
use std::collections::HashMap;
use std::rc::Rc;

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web/public/content")
}

fn lines() -> Lines {
    Lines::from_json(
        &std::fs::read_to_string(root().join("voice/en.json")).unwrap(),
        None,
    )
    .unwrap()
}

fn talk() -> TalkText {
    serde_json::from_str(&std::fs::read_to_string(root().join("talk/en.json")).unwrap()).unwrap()
}

fn content() -> Rc<Content> {
    Rc::new(Content::new(merged_content()).expect("content"))
}

fn layout() -> SnapshotLayout {
    let mut l = sim_layout();
    l.sim = serde_json::from_value(serde_json::json!({
        "id": sim::ID, "x": sim::X, "z": sim::Z, "yaw": sim::YAW, "pose": sim::POSE, "moving": sim::MOVING,
        "social": sim::SOCIAL, "outcome": sim::OUTCOME, "partner": sim::PARTNER, "anim": sim::ANIM,
        "emotion": sim::EMOTION, "role": sim::ROLE, "away": sim::AWAY, "object": sim::OBJECT, "action": sim::ACTION,
        "objectDef": sim::OBJECT_DEF, "interaction": sim::INTERACTION, "thought": sim::THOUGHT,
        "thoughtSubject": sim::THOUGHT_SUBJECT, "call": sim::CALL, "held": sim::HELD, "recipe": sim::RECIPE,
    }))
    .expect("sim layout");
    l.actions = ["stand", "walk", "eat"]
        .iter()
        .map(|a| a.to_string())
        .collect();
    l
}

struct Snap {
    layout: SnapshotLayout,
    curr: Vec<f32>,
}

impl Snap {
    /// Residents `ids` in rows 0.., idle, standing apart.
    fn new(ids: &[f32]) -> Snap {
        let layout = layout();
        let mut curr = vec![0.0; layout.capacity as usize];
        for (i, id) in ids.iter().enumerate() {
            let o = s::HEADER_LEN + i * s::SIM_STRIDE;
            curr[o + sim::ID] = *id;
            curr[o + sim::X] = 5.0 + 3.0 * i as f32;
            curr[o + sim::Z] = 5.0;
            curr[o + sim::PARTNER] = -1.0;
            curr[o + sim::ACTION] = 0.0;
            curr[o + sim::OBJECT] = -1.0;
            curr[o + sim::OBJECT_DEF] = -1.0;
            curr[o + sim::INTERACTION] = -1.0;
        }
        curr[s::header::SIM_COUNT] = ids.len() as f32;
        Snap { layout, curr }
    }

    fn set(&mut self, row: usize, field: usize, v: f32) {
        self.curr[s::HEADER_LEN + row * s::SIM_STRIDE + field] = v;
    }

    /// Row `a` starts social `social` (content index + 1) with row `b`, `a` the opener.
    fn talk(&mut self, a: usize, b: usize, social: f32) {
        for (r, other, role) in [(a, b, 1.0), (b, a, 2.0)] {
            self.set(r, sim::SOCIAL, social);
            self.set(r, sim::PARTNER, other as f32);
            self.set(r, sim::ROLE, role);
            self.set(r, sim::OUTCOME, 0.0);
        }
    }

    fn apart(&mut self, rows: &[usize]) {
        for r in rows {
            self.set(*r, sim::SOCIAL, 0.0);
            self.set(*r, sim::PARTNER, -1.0);
            self.set(*r, sim::ROLE, 0.0);
            self.set(*r, sim::OUTCOME, 0.0);
        }
    }

    fn frame(&self, now: f64) -> Frame<'_> {
        Frame {
            curr: &self.curr,
            layout: &self.layout,
            now,
        }
    }
}

fn sim_info(id: f64, name: &str, gender: &str, stage: &str) -> SimInfo {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": name, "household": 0, "gender": gender, "attractedTo": [], "appearance": { "seed": id },
        "traits": [], "perks": [], "stage": stage,
    }))
    .expect("sim info")
}

fn roster() -> Vec<SimInfo> {
    vec![
        sim_info(1.0, "Mia Park", "female", "adult"),
        sim_info(2.0, "Tom Park", "male", "adult"),
        sim_info(3.0, "Bo Park", "male", "baby"),
    ]
}

fn game(roster: &[SimInfo], inspected: Option<f64>) -> Game<'_> {
    Game {
        inspected,
        live: true,
        hidden: false,
        speed: 1.0,
        roster,
        voices: true,
        subtitles: true,
        auto_device: true,
        llm_writes: false,
    }
}

#[derive(Default)]
struct Fake {
    ready: bool,
    gpu: bool,
    llm: bool,
    next: u32,
    asked: Vec<(u32, String)>,
    cache: HashMap<String, Clip>,
    clips: Vec<(u32, Option<Clip>)>,
    generated: Vec<(u32, Ask)>,
    replies: Vec<(u32, Option<Reply>)>,
    aborted: Vec<u32>,
    step_ok: bool,
    stepped: u32,
    paused: bool,
    unloaded: bool,
    busy: f64,
    held_at: Option<f64>,
}

fn voice_key(text: &str, v: &VoiceParams) -> String {
    format!("{}|{}|{}|{}|{text}", v.style, v.pitch, v.depth, v.speed)
}

impl Fake {
    fn new() -> Fake {
        Fake {
            ready: true,
            gpu: true,
            step_ok: true,
            ..Fake::default()
        }
    }

    /// Every clip asked so far is made: `seconds` of samples each, a mouth track of two shapes.
    fn make_all(&mut self, seconds: f64) {
        for (job, _) in std::mem::take(&mut self.asked) {
            self.clips.push((job, Some(clip(seconds))));
        }
    }
}

fn clip(seconds: f64) -> Clip {
    Clip {
        samples: vec![0.1; (seconds * 24_000.0) as usize],
        visemes: VisemeTrack {
            times: vec![0.0, 0.2, 0.4],
            visemes: vec![10, 1],
            energy: vec![0.5; 40],
        },
    }
}

impl Speech for Fake {
    fn voice_ready(&self) -> bool {
        self.ready
    }
    fn voice_on_gpu(&self) -> bool {
        self.gpu
    }
    fn has_clip(&self, text: &str, v: &VoiceParams) -> bool {
        self.cache.contains_key(&voice_key(text, v))
    }
    fn cached_clip(&mut self, text: &str, v: &VoiceParams) -> Option<Clip> {
        self.cache.get(&voice_key(text, v)).cloned()
    }
    fn speak(&mut self, text: &str, _v: &VoiceParams) -> u32 {
        self.next += 1;
        self.asked.push((self.next, text.into()));
        self.next
    }
    fn take_clips(&mut self) -> Vec<(u32, Option<Clip>)> {
        std::mem::take(&mut self.clips)
    }
    fn llm_ready(&self) -> bool {
        self.llm
    }
    fn llm_on(&self) -> bool {
        self.llm
    }
    fn generate(&mut self, ask: Ask) -> u32 {
        self.next += 1;
        self.generated.push((self.next, ask));
        self.next
    }
    fn abort(&mut self, job: u32) {
        self.aborted.push(job);
    }
    fn take_replies(&mut self) -> Vec<(u32, Option<Reply>)> {
        std::mem::take(&mut self.replies)
    }
    fn unload_llm(&mut self) {
        self.unloaded = true;
    }
    fn step_down(&mut self) -> bool {
        self.stepped += 1;
        self.gpu = false;
        self.step_ok
    }
    fn pause(&mut self) {
        self.paused = true;
    }
    fn resume(&mut self) {
        self.paused = false;
    }
    fn busy(&self) -> f64 {
        self.busy
    }
    fn held(&self) -> bool {
        false
    }
    fn held_since(&self, since: f64) -> bool {
        self.held_at.is_some_and(|t| t >= since)
    }
    fn testing(&self) -> bool {
        false
    }
}

#[derive(Default)]
struct Shown {
    next: u32,
    /// Handle, samples, pan.
    played: Vec<(u32, usize, f64)>,
    stopped: Vec<u32>,
    ended: Vec<u32>,
    /// Row, track's shapes (None: stopped), start.
    mouths: Vec<(usize, Option<usize>, f64)>,
    subtitles: Vec<(f64, String, f64)>,
    toasts: Vec<String>,
    /// The frames' clock, s: a clip's first sample is heard 50 ms after it plays.
    now: f64,
    starts: HashMap<u32, f64>,
}

impl Out for Shown {
    fn play(&mut self, samples: Vec<f32>, place: Place) -> Option<u32> {
        self.next += 1;
        self.played.push((self.next, samples.len(), place.pan));
        self.starts.insert(self.next, self.now + 0.05);
        Some(self.next)
    }
    fn set_place(&mut self, _clip: u32, _place: Place) {}
    fn started(&self, clip: u32) -> Option<f64> {
        self.starts.get(&clip).copied()
    }
    fn stop(&mut self, clip: u32) {
        self.stopped.push(clip);
    }
    fn take_ended(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.ended)
    }
    fn place_for(&self, row: usize, _x: f64, _z: f64) -> Place {
        Place {
            pan: row as f64 * 0.1,
            ..Place::default()
        }
    }
    fn set_speech(&mut self, row: usize, track: Option<&VisemeTrack>, start: f64) {
        self.mouths
            .push((row, track.map(|t| t.visemes.len()), start));
    }
    fn subtitle(&mut self, id: f64, text: &str, ms: f64) {
        self.subtitles.push((id, text.into(), ms));
    }
    fn toast(&mut self, text: &str, _ms: f64) {
        self.toasts.push(text.into());
    }
}

/// The moment in words for the writer (the game's state is `context`'s, tested through the prompt in the browser).
struct Plain;

impl Moments for Plain {
    fn moment(&self, _text: &TalkText, req: &LineRequest, _f: &Frame) -> Option<Moment> {
        Some(Moment {
            persona: Persona {
                first: "Mia".into(),
                person: "a woman".into(),
                ..Persona::default()
            },
            situation: Situation {
                when: "Tuesday evening".into(),
                place: "at home".into(),
                ..Situation::default()
            },
            event: LineEvent::Social {
                social: req.social.clone().unwrap_or_else(|| "chat".into()),
                phase: SocialPhase::Start,
                other: "Tom".into(),
            },
            me: "Mia".into(),
            names: vec!["Tom".into()],
        })
    }
}

struct Rig {
    d: Director,
    snap: Snap,
    roster: Vec<SimInfo>,
    sp: Fake,
    out: Shown,
    now: f64,
    inspected: Option<f64>,
    llm_writes: bool,
    sim: Option<SimThreadStats>,
}

impl Rig {
    fn new(ids: &[f32], inspected: Option<f64>) -> Rig {
        let mut d = Director::new(content());
        d.set_language(Some(lines()), Some(talk()));
        let mut r = Rig {
            d,
            snap: Snap::new(ids),
            roster: roster(),
            sp: Fake::new(),
            out: Shown::default(),
            now: 1000.0,
            inspected,
            llm_writes: false,
            sim: None,
        };
        // (The first sight of everyone: nothing changed yet.)
        r.frame(16.0);
        r
    }

    /// A frame `dt` ms after the last.
    fn frame(&mut self, dt: f64) {
        self.now += dt;
        self.out.now = self.now / 1000.0;
        let mut g = game(&self.roster, self.inspected);
        g.llm_writes = self.llm_writes;
        let f = self.snap.frame(self.now);
        self.d.update(
            &f,
            &g,
            self.sim.as_ref(),
            &mut self.sp,
            &mut self.out,
            &Plain,
        );
    }

    /// Frames for `ms`, 16 ms apart.
    fn run(&mut self, ms: u32) {
        for _ in 0..ms.div_ceil(16) {
            self.frame(16.0);
        }
    }

    fn stats(&self) -> super::director::Stats {
        self.d.stats(&game(&self.roster, self.inspected))
    }

    /// The clip playing ends.
    fn end(&mut self) {
        let last = self.out.played.last().expect("a clip").0;
        self.out.ended.push(last);
    }
}

#[test]
fn the_inspected_resident_says_a_conversation_opener_with_mouth_shapes_and_subtitles() {
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    r.snap.talk(0, 1, 1.0);
    r.run(200);
    // One piece asked of the engine; nothing plays until it is made.
    assert_eq!(r.sp.asked.len(), 1, "{:?}", r.sp.asked);
    let text = r.sp.asked[0].1.clone();
    assert!(!text.contains("{me}") && !text.is_empty(), "{text}");
    assert!(r.out.played.is_empty());
    assert_eq!(r.stats().in_flight, 1);
    r.sp.make_all(1.5);
    r.frame(16.0);
    assert_eq!(r.out.played.len(), 1);
    assert_eq!(r.out.played[0].1, 36_000);
    // The mouth on Mia's row from when the first sample is heard; the subtitle for the clip and the linger.
    let start = r.out.now + 0.05;
    assert_eq!(r.out.mouths, vec![(0, Some(2), start)]);
    assert_eq!(r.out.subtitles, vec![(1.0, text.clone(), 1500.0 + 1200.0)]);
    assert_eq!(r.stats().speaking, 1);
    assert_eq!(r.stats().spoken, 1);
    assert_eq!(r.stats().in_flight, 0);
    assert!(r.d.heard.back().unwrap().starts_with("1 social:"));
    // Its end: the mouth rests, the line is gone.
    r.end();
    r.frame(16.0);
    assert_eq!(r.out.mouths.last(), Some(&(0, None, 0.0)));
    assert_eq!(r.stats().speaking, 0);
    // The answer, once the outcome shows: Tom (the partner of the inspected) says it.
    r.snap.set(0, sim::OUTCOME, 1.0);
    r.snap.set(1, sim::OUTCOME, 1.0);
    r.run(200);
    assert_eq!(r.sp.asked.len(), 1);
    r.sp.make_all(1.0);
    r.frame(16.0);
    assert_eq!(r.out.played.len(), 2);
    assert_eq!(r.out.mouths.last().map(|m| m.0), Some(1));
    assert_eq!(r.out.subtitles.last().map(|s| s.0), Some(2.0));
}

#[test]
fn only_the_inspected_and_their_partner_speak_and_babies_never() {
    // Nobody inspected: a conversation says nothing.
    let mut r = Rig::new(&[1.0, 2.0], None);
    r.snap.talk(0, 1, 1.0);
    r.run(300);
    assert!(r.sp.asked.is_empty());
    // A baby inspected, opening a conversation: silent.
    let mut r = Rig::new(&[3.0, 2.0], Some(3.0));
    r.snap.talk(0, 1, 1.0);
    r.run(300);
    assert!(r.sp.asked.is_empty());
    // Voices off: nothing, and nothing in Build mode either.
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    r.snap.talk(0, 1, 1.0);
    r.now += 16.0;
    let mut g = game(&r.roster, Some(1.0));
    g.live = false;
    let f = r.snap.frame(r.now);
    r.d.update(&f, &g, None, &mut r.sp, &mut r.out, &Plain);
    assert!(r.sp.asked.is_empty());
}

#[test]
fn a_long_line_is_made_and_played_a_piece_at_a_time() {
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    // A line of three pieces (each of 20 characters or more), said as written.
    let line = client_media::voice_lines::Line {
        text:
            "Hello there, my friend. How lovely it is to see you today. Shall we go for a walk now?"
                .into(),
        tone: None,
        key: "test".into(),
    };
    // (Through walk mode's chat with the model: its answer is said.)
    r.d.set_language(Some(lines()), Some(talk()));
    let g = game(&r.roster, Some(1.0));
    let f = r.snap.frame(r.now);
    r.d.answer(1.0, 2.0, "Hi", "", &f, &g, &mut r.sp, &Plain);
    let (job, ask) = r.sp.generated.pop().expect("an ask");
    assert_eq!(ask.budget_ms, super::writer::ANSWER_MS);
    assert_eq!(ask.params.sentences, Some(2.0));
    r.sp.replies.push((
        job,
        Some(Reply {
            text: line.text.clone(),
            non_finite: false,
            cut: false,
        }),
    ));
    r.frame(16.0);
    assert_eq!(r.d.take_answers(), vec![Some(line.text.clone())]);
    r.frame(16.0);
    // Piece one asked alone; the second once the first is made, while it plays.
    assert_eq!(
        r.sp.asked.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(),
        ["Hello there, my friend."]
    );
    r.sp.make_all(1.0);
    r.frame(16.0);
    assert_eq!(r.out.played.len(), 1);
    assert_eq!(
        r.sp.asked.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(),
        ["How lovely it is to see you today."]
    );
    r.sp.make_all(1.0);
    r.frame(16.0);
    // Made, but the first is still playing.
    assert_eq!(r.out.played.len(), 1);
    r.end();
    r.frame(16.0);
    assert_eq!(r.out.played.len(), 2);
    assert_eq!(r.out.subtitles.len(), 2);
    r.sp.make_all(1.0);
    r.end();
    r.frame(16.0);
    r.end();
    r.frame(16.0);
    assert_eq!(r.out.played.len(), 3);
    assert_eq!(r.stats().speaking, 0);
    assert_eq!(r.stats().spoken, 1);
}

#[test]
fn lines_past_the_limits_are_dropped() {
    let mut r = Rig::new(&[1.0, 2.0, 4.0, 5.0], Some(1.0));
    r.roster.push(sim_info(4.0, "Ann Lee", "female", "adult"));
    r.roster.push(sim_info(5.0, "Ben Lee", "male", "adult"));
    // Not ready: the moment passes, nothing is asked.
    r.sp.ready = false;
    r.snap.talk(0, 1, 1.0);
    r.run(200);
    assert!(r.sp.asked.is_empty());
    assert_eq!(r.stats().dropped, 0);
    r.sp.ready = true;
    r.snap.apart(&[0, 1]);
    r.run(200);
    // Two in flight (Mia's opener, then Tom's answer), a third dropped.
    r.snap.talk(0, 1, 1.0);
    r.run(200);
    r.snap.set(1, sim::OUTCOME, 2.0);
    r.run(200);
    assert_eq!(r.stats().in_flight, 2);
    r.inspected = Some(4.0);
    r.snap.talk(2, 3, 1.0);
    r.run(200);
    assert_eq!(r.stats().in_flight, 2);
    assert_eq!(r.stats().dropped, 1);
}

#[test]
fn an_answer_waits_for_the_other_side_to_finish() {
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    r.snap.talk(0, 1, 1.0);
    r.run(200);
    r.sp.make_all(2.0);
    r.frame(16.0);
    assert_eq!(r.out.played.len(), 1);
    // Tom's answer is made while Mia still speaks: it waits.
    r.snap.set(1, sim::OUTCOME, 1.0);
    r.run(200);
    r.sp.make_all(1.0);
    r.run(500);
    assert_eq!(r.out.played.len(), 1);
    r.end();
    r.frame(16.0);
    r.frame(16.0);
    assert_eq!(r.out.played.len(), 2);
    assert_eq!(r.out.mouths.last().map(|m| m.0), Some(1));
}

#[test]
fn a_line_is_made_on_the_way_and_said_on_arrival_from_the_cache() {
    let c = content();
    // Something with a hand-written line for its use.
    let (def, interaction) = c
        .object_list
        .iter()
        .enumerate()
        .find_map(|(i, o)| {
            let l = lines();
            o.interactions.iter().enumerate().find_map(|(j, x)| {
                let req = LineRequest {
                    object: Some(o.id.clone()),
                    interaction: Some(x.id.clone()),
                    ..request(1.0)
                };
                l.candidates(&req)
                    .filter(|c| c.key.starts_with("object:"))
                    .map(|_| (i, j))
            })
        })
        .expect("an object with lines");
    let mut r = Rig::new(&[1.0], Some(1.0));
    // Seeds whose dice say "speak" (the counter goes up once a resident's tick in set_out, once in event).
    let mut spoke = false;
    for _ in 0..12 {
        // Walking over (no animation yet), the plan shows.
        r.snap.set(0, sim::ACTION, -1.0);
        r.snap.set(0, sim::OBJECT_DEF, def as f32);
        r.snap.set(0, sim::INTERACTION, interaction as f32);
        r.run(200);
        if !r.sp.asked.is_empty() {
            spoke = true;
            break;
        }
        // Arrived without a word (the dice said no), and done.
        r.snap.set(0, sim::ACTION, 2.0);
        r.run(200);
        r.snap.set(0, sim::OBJECT_DEF, -1.0);
        r.snap.set(0, sim::INTERACTION, -1.0);
        r.snap.set(0, sim::ACTION, 0.0);
        r.run(200);
        // (A line said on arrival anyway is not this test's.)
        r.sp.asked.clear();
        r.out.played.clear();
    }
    assert!(spoke, "the dice never said speak");
    // Made into the cache while they walk.
    let asked: Vec<String> = r.sp.asked.iter().map(|a| a.1.clone()).collect();
    for (job, text) in std::mem::take(&mut r.sp.asked) {
        r.sp.clips.push((job, Some(clip(1.0))));
        let v = client_base::voices::voice_for(1.0, Some("female"), Some("adult"), None);
        r.sp.cache.insert(voice_key(&text, &v), clip(1.0));
    }
    r.run(100);
    assert!(r.out.played.is_empty());
    // Arrived: the animation starts and the line plays at once, nothing asked again.
    r.snap.set(0, sim::ACTION, 2.0);
    r.run(200);
    assert!(r.sp.asked.is_empty(), "{:?}", r.sp.asked);
    assert_eq!(r.out.played.len(), 1, "{asked:?}");
}

fn request(speaker: f64) -> LineRequest {
    LineRequest {
        speaker,
        row: 0.0,
        partner: -1.0,
        kind: client_media::voice_lines::LineKind::Use,
        social: None,
        phase: None,
        object: None,
        interaction: None,
        tag: None,
        emotion: None,
        thought: None,
        thought_subject: None,
        name: None,
        seed: 1.0,
    }
}

#[test]
fn the_language_model_writes_the_line_when_it_is_chosen_and_usable() {
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    r.llm_writes = true;
    r.sp.llm = true;
    r.snap.talk(0, 1, 1.0);
    r.run(200);
    // The persona read ahead as Mia was picked, then the line asked within its time.
    let budgets: Vec<f64> = r.sp.generated.iter().map(|g| g.1.budget_ms).collect();
    assert_eq!(budgets, [super::writer::PRIME_MS, super::writer::WRITE_MS]);
    let (job, ask) = r.sp.generated.pop().unwrap();
    assert_eq!(ask.params.max_tokens, super::writer::LINE_TOKENS);
    assert!(
        ask.params
            .stop_at
            .as_ref()
            .unwrap()
            .contains(&"\"".to_string())
    );
    assert_eq!(r.stats().writing, 1);
    r.sp.replies.push((
        job,
        Some(Reply {
            text: "Hi Tom, lovely to see you again.".into(),
            non_finite: false,
            cut: false,
        }),
    ));
    r.frame(16.0);
    r.frame(16.0);
    assert_eq!(r.sp.asked.len(), 1);
    assert_eq!(r.sp.asked[0].1, "Hi Tom, lovely to see you again.");
    assert!(r.d.heard.back().unwrap().contains("llm:"));
    // A reply that does not pass is not said, and is not late.
    r.snap.apart(&[0, 1]);
    r.run(200);
    r.snap.talk(0, 1, 1.0);
    r.run(200);
    let (job, _) = r.sp.generated.pop().unwrap();
    r.sp.replies.push((job, None));
    r.frame(16.0);
    assert_eq!(r.stats().dropped, 1);
    assert!(r.out.toasts.is_empty());
}

#[test]
fn late_lines_step_the_voices_down_to_the_processor_then_pause_them() {
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    let late_line = |r: &mut Rig| {
        r.snap.apart(&[0, 1]);
        r.run(200);
        r.snap.talk(0, 1, 1.0);
        r.run(200);
        assert_eq!(r.sp.asked.len(), 1);
        // Made 4.5 s after it was asked (over the 4 s budget).
        r.run(4300);
        r.sp.make_all(0.5);
        r.frame(16.0);
        r.end();
        r.frame(16.0);
    };
    late_line(&mut r);
    late_line(&mut r);
    assert_eq!(r.sp.stepped, 0);
    late_line(&mut r);
    // Auto on the graphics card: down to the processor, with the toast; voices go on.
    assert_eq!(r.sp.stepped, 1);
    assert_eq!(r.out.toasts, [STEP_DOWN_TOAST]);
    assert!(!r.d.paused());
    // Three more late on the processor: paused for the session.
    for _ in 0..3 {
        late_line(&mut r);
    }
    assert!(r.d.paused());
    assert!(r.sp.paused);
    assert_eq!(
        r.out.toasts.last().unwrap(),
        "Resident voices are paused for now: speech came too slowly on this computer."
    );
    assert_eq!(r.stats().language, "paused");
}

#[test]
fn slow_frames_while_speech_is_made_step_the_voices_down() {
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    // Smooth frames with nothing being made.
    r.run(2000);
    // A line being made (never finished here), and the frames turn slow: judged after 120 frames while making.
    r.snap.talk(0, 1, 1.0);
    while r.stats().in_flight == 0 {
        r.frame(16.0);
    }
    for _ in 0..119 {
        r.frame(60.0);
    }
    assert_eq!(r.sp.stepped, 0);
    r.frame(60.0);
    assert_eq!(
        r.sp.stepped, 1,
        "120 slow frames out of 120 while making speech"
    );
    assert_eq!(r.out.toasts, [STEP_DOWN_TOAST]);
    assert!(!r.d.paused());
    // On the processor already (or a manual device): slow frames pause the voices for the session.
    for _ in 0..120 {
        r.frame(60.0);
    }
    assert!(r.d.paused());
    assert!(r.sp.paused);
    assert_eq!(
        r.out.toasts.last().unwrap(),
        "Resident voices are paused for now: making speech slowed the game down."
    );
}

#[test]
fn slow_frames_say_nothing_while_the_game_holds_speech_off_or_is_slow_anyway() {
    // As slow with nothing being made: not speech's fault.
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    for _ in 0..200 {
        r.frame(60.0);
    }
    r.snap.talk(0, 1, 1.0);
    while r.stats().in_flight == 0 {
        r.frame(60.0);
    }
    for _ in 0..120 {
        r.frame(60.0);
    }
    assert_eq!(r.sp.stepped, 0);
    // Smooth when idle, slow while speech is made, but the game held it off just now (a scene being built).
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    r.run(2000);
    r.snap.talk(0, 1, 1.0);
    while r.stats().in_flight == 0 {
        r.frame(16.0);
    }
    for _ in 0..240 {
        r.sp.held_at = Some(r.now);
        r.frame(60.0);
    }
    assert_eq!(r.sp.stepped, 0);
    // Let go 500 ms ago and more: counted again.
    r.sp.held_at = Some(r.now - 600.0);
    for _ in 0..120 {
        r.frame(60.0);
    }
    assert_eq!(r.sp.stepped, 1);
}

#[test]
fn the_simulation_falling_behind_while_speech_is_made_pauses_the_voices() {
    let mut r = Rig::new(&[1.0, 2.0], Some(1.0));
    let second = |r: &mut Rig, steps: f64, i: usize| {
        r.sim = Some(SimThreadStats {
            steps_per_second: steps,
            target_per_second: 60.0,
            ticks_per_second: steps,
            step_ms: 1.0,
            step_max_ms: 2.0,
            busy: 0.5,
            memory_bytes: i as f64,
        });
        r.frame(16.0);
    };
    for i in 0..20 {
        second(&mut r, 60.0, i);
    }
    r.sp.busy = 0.5;
    for i in 20..39 {
        second(&mut r, 40.0, i);
    }
    assert!(!r.d.paused());
    second(&mut r, 40.0, 39);
    // Paused at once (no step-down: the processor would only be shorter).
    assert!(r.d.paused());
    assert_eq!(r.sp.stepped, 0);
    assert_eq!(
        r.out.toasts,
        ["Resident voices are paused for now: making speech held the simulation back."]
    );
}

#[test]
fn chance_is_the_ts_hash() {
    // `chance(seed, p)` of voice/index.ts (its body run in bun -e: it is not exported).
    let got: Vec<bool> = [7920.0, 7921.0, 15839.0, 15840.0, 1.0, 0.0]
        .iter()
        .map(|s| chance_of(*s, 0.6))
        .collect();
    assert_eq!(got, [true, false, false, true, false, false]);
}
