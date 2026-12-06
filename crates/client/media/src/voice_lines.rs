//! Hand-written lines: a port of web/src/voice/lines.ts:33-61,74-199, web/src/voice/writer.ts (W0-098).
//!
//! What residents say, per language (`content/voice/<lang>.json`), keyed by content ids: social
//! interactions, objects and their interactions, interaction ids, animation tags, emotions and
//! planner thought kinds. Content packs add or replace lines under the same keys (`voice` in a
//! pack). The line for an event is picked with a hash, never the simulation's random numbers,
//! so voices can't change the game.
//!
//! No fetch (`loadLines`): `Lines` is built from the file's JSON text.

use std::collections::HashMap;

use client_base::content_index::merge_deep;
use client_base::js;
use client_base::voices::hash_unit;
use serde::{Deserialize, Serialize};

/// Lines, alone or with a tone for all of them.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Group {
    Lines(Vec<String>),
    Toned {
        lines: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<String>,
    },
}

/// Lines for one social interaction: opener, and the answer once it went well or badly.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SocialLines {
    #[serde(default)]
    pub start: Vec<String>,
    #[serde(default)]
    pub good: Vec<String>,
    #[serde(default)]
    pub bad: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
}

/// Lines for one object: for any of its interactions (`lines`), and per interaction id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ObjectLines {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interactions: Option<HashMap<String, Group>>,
}

/// The shape of `content/voice/<lang>.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LinesFile {
    #[serde(default)]
    pub social: HashMap<String, SocialLines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<HashMap<String, ObjectLines>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interaction: Option<HashMap<String, Group>>,
    #[serde(default)]
    pub action: HashMap<String, Group>,
    #[serde(default)]
    pub emotion: HashMap<String, Group>,
    #[serde(default)]
    pub thought: HashMap<String, Group>,
}

/// A hand-written line.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub tone: Option<String>,
    /// Where it came from, e.g. `object:fridge:gourmet` (for debugging).
    pub key: String,
}

/// What a resident is using, by content id.
#[derive(Clone, Debug, Default)]
pub struct Use {
    pub object: Option<String>,
    pub interaction: Option<String>,
}

/// Planner thought kinds in snapshot order (`thought` 1..10).
const THOUGHTS: [&str; 10] = [
    "skipped",
    "noPlace",
    "kept",
    "goal",
    "roomLoved",
    "roomDisliked",
    "broken",
    "accident",
    "crying",
    "dinnerReady",
];

fn thought_at(kind: f64) -> Option<&'static str> {
    let i = kind - 1.0;
    if i >= 0.0 && i.fract() == 0.0 && i < THOUGHTS.len() as f64 {
        Some(THOUGHTS[i as usize])
    } else {
        None
    }
}

/// A planner thought kind's id (snapshot `thought`, 1..).
pub fn thought_id(kind: f64) -> Option<&'static str> {
    thought_at(kind)
}

/// Lines are spoken in pieces of at least this many characters (a lone "Ha!" goes with the next sentence).
const MIN_PIECE: usize = 20;
/// Lines a resident said lately per key, not picked again while others are left.
const RECENT: usize = 3;
/// Forget everyone's recent lines past this many keys (a long session with many residents).
const MAX_RECENT_KEYS: usize = 4096;

/// Which part of a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Start,
    Good,
    Bad,
}

/// What kind of line a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Social,
    Use,
    Emotion,
    Thought,
    Call,
}

/// What a resident's line is about, by content id.
#[derive(Clone, Debug)]
pub struct LineRequest {
    /// Who speaks, their snapshot row now, and who they talk to (-1: nobody).
    pub speaker: f64,
    pub row: f64,
    pub partner: f64,
    pub kind: LineKind,
    /// Conversations: the social interaction, and the opener or the answer once it went well or badly.
    pub social: Option<String>,
    pub phase: Option<Phase>,
    /// Using something: the object and interaction ids, and the animation tag.
    pub object: Option<String>,
    pub interaction: Option<String>,
    pub tag: Option<String>,
    pub emotion: Option<String>,
    /// Planner thought kind (snapshot `thought`, 1..) and its subject.
    pub thought: Option<f64>,
    pub thought_subject: Option<f64>,
    /// Calling out: the name called (always said as it is, never written by the language model).
    pub name: Option<String>,
    /// Variation: picks among lines, seeds sampling.
    pub seed: f64,
}

/// The lines a request would pick from, their tone and where they came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidates {
    pub lines: Vec<String>,
    pub tone: Option<String>,
    pub key: String,
}

fn group_parts(g: &Group) -> (&[String], Option<&str>) {
    match g {
        Group::Lines(l) => (l, None),
        Group::Toned { lines, tone } => (lines, tone.as_deref()),
    }
}

/// JavaScript truthiness of an optional string.
fn some(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

pub struct Lines {
    data: LinesFile,
    /// Recently said line indices per resident and key, newest last.
    recent: HashMap<String, Vec<usize>>,
}

impl Lines {
    /// `packs`: the same layout from content packs (`Content.voice[language]`), laid over the file.
    pub fn new(file: LinesFile, packs: Option<&serde_json::Value>) -> Lines {
        let data = match packs {
            Some(p) => {
                let base = serde_json::to_value(&file).unwrap_or_default();
                serde_json::from_value(merge_deep(&base, p)).unwrap_or(file)
            }
            None => file,
        };
        Lines {
            data,
            recent: HashMap::new(),
        }
    }

    /// Builds from the text of `content/voice/<lang>.json` (the part of `loadLines` after the fetch).
    pub fn from_json(text: &str, packs: Option<&serde_json::Value>) -> Option<Lines> {
        serde_json::from_str(text)
            .ok()
            .map(|f| Lines::new(f, packs))
    }

    pub fn social(&mut self, who: f64, id: &str, part: Phase, seed: f64) -> Option<Line> {
        let s = self.data.social.get(id)?.clone();
        let list = match part {
            Phase::Start => &s.start,
            Phase::Good => &s.good,
            Phase::Bad => &s.bad,
        };
        let tone = if part == Phase::Bad && s.tone.as_deref() == Some("happy") {
            None
        } else {
            s.tone.as_deref()
        };
        self.pick(
            who,
            &format!("social:{id}:{}", part_name(part)),
            Some(list),
            tone,
            seed,
        )
    }

    /// A line for using something, the most specific first: this object's lines for this
    /// interaction, the object's lines, lines for the interaction id on any object, lines for the
    /// animation tag.
    pub fn use_(&mut self, who: f64, tag: Option<&str>, use_: &Use, seed: f64) -> Option<Line> {
        let object = some(&use_.object);
        let interaction = some(&use_.interaction);
        let o = object
            .and_then(|o| self.data.object.as_ref()?.get(o))
            .cloned();
        if let (Some(object), Some(o), Some(interaction)) = (object, &o, interaction) {
            let g = o
                .interactions
                .as_ref()
                .and_then(|m| m.get(interaction))
                .cloned();
            if let Some(line) = self.group(
                who,
                &format!("object:{object}:{interaction}"),
                g.as_ref(),
                seed,
            ) {
                return Some(line);
            }
        }
        if let (Some(object), Some(o)) = (object, &o)
            && let Some(line) = self.pick(
                who,
                &format!("object:{object}"),
                o.lines.as_deref(),
                o.tone.as_deref(),
                seed,
            )
        {
            return Some(line);
        }
        if let Some(interaction) = interaction {
            let g = self
                .data
                .interaction
                .as_ref()
                .and_then(|m| m.get(interaction))
                .cloned();
            if let Some(line) =
                self.group(who, &format!("interaction:{interaction}"), g.as_ref(), seed)
            {
                return Some(line);
            }
        }
        let tag = tag.filter(|t| !t.is_empty())?;
        let g = self.data.action.get(tag).cloned();
        self.group(who, &format!("action:{tag}"), g.as_ref(), seed)
    }

    pub fn emotion(&mut self, who: f64, id: &str, seed: f64) -> Option<Line> {
        let g = self.data.emotion.get(id).cloned();
        self.group(who, &format!("emotion:{id}"), g.as_ref(), seed)
    }

    pub fn thought(&mut self, who: f64, kind: f64, seed: f64) -> Option<Line> {
        let id = thought_at(kind)?;
        let g = self.data.thought.get(id).cloned();
        self.group(who, &format!("thought:{id}"), g.as_ref(), seed)
    }

    /// The lines a request would pick from and their tone, without picking (examples for the
    /// language model): the same, most specific first, as `social`, `use`, `emotion`, `thought`.
    pub fn candidates(&self, req: &LineRequest) -> Option<Candidates> {
        fn of(key: String, g: Option<&Group>) -> Option<Candidates> {
            let (lines, tone) = group_parts(g?);
            Some(Candidates {
                lines: lines.to_vec(),
                tone: tone.map(str::to_string),
                key,
            })
        }
        fn found(c: Option<Candidates>) -> Option<Candidates> {
            c.filter(|c| !c.lines.is_empty())
        }
        match req.kind {
            LineKind::Social => {
                let s = some(&req.social).and_then(|id| self.data.social.get(id))?;
                let phase = req.phase?;
                let lines = match phase {
                    Phase::Start => &s.start,
                    Phase::Good => &s.good,
                    Phase::Bad => &s.bad,
                };
                let tone = if phase == Phase::Bad && s.tone.as_deref() == Some("happy") {
                    None
                } else {
                    s.tone.clone()
                };
                found(Some(Candidates {
                    lines: lines.clone(),
                    tone,
                    key: format!(
                        "social:{}:{}",
                        req.social.as_deref().unwrap_or(""),
                        part_name(phase)
                    ),
                }))
            }
            LineKind::Use => {
                let object = some(&req.object);
                let interaction = some(&req.interaction);
                let o = object.and_then(|o| self.data.object.as_ref()?.get(o));
                if let (Some(object), Some(o), Some(interaction)) = (object, o, interaction) {
                    let g = o.interactions.as_ref().and_then(|m| m.get(interaction));
                    if let Some(c) = found(of(format!("object:{object}:{interaction}"), g)) {
                        return Some(c);
                    }
                }
                if let (Some(object), Some(o)) = (object, o) {
                    let c = Candidates {
                        lines: o.lines.clone().unwrap_or_default(),
                        tone: o.tone.clone(),
                        key: format!("object:{object}"),
                    };
                    if let Some(c) = found(Some(c)) {
                        return Some(c);
                    }
                }
                if let Some(interaction) = interaction {
                    let g = self
                        .data
                        .interaction
                        .as_ref()
                        .and_then(|m| m.get(interaction));
                    if let Some(c) = found(of(format!("interaction:{interaction}"), g)) {
                        return Some(c);
                    }
                }
                let tag = some(&req.tag)?;
                found(of(format!("action:{tag}"), self.data.action.get(tag)))
            }
            LineKind::Emotion => {
                let e = some(&req.emotion)?;
                found(of(format!("emotion:{e}"), self.data.emotion.get(e)))
            }
            LineKind::Thought => {
                let id = thought_at(req.thought.filter(|t| *t != 0.0 && !t.is_nan())?)?;
                found(of(format!("thought:{id}"), self.data.thought.get(id)))
            }
            LineKind::Call => None,
        }
    }

    fn group(&mut self, who: f64, key: &str, g: Option<&Group>, seed: f64) -> Option<Line> {
        let (lines, tone) = group_parts(g?);
        self.pick(who, key, Some(lines), tone, seed)
    }

    /// A line by hash, skipping the ones this resident said last under this key.
    fn pick(
        &mut self,
        who: f64,
        key: &str,
        lines: Option<&[String]>,
        tone: Option<&str>,
        seed: f64,
    ) -> Option<Line> {
        let lines = lines.filter(|l| !l.is_empty())?;
        let n = lines.len();
        let memo = format!("{}:{key}", js::number_to_string(who));
        let mut recent = self.recent.get(&memo).cloned().unwrap_or_default();
        let mut at = (hash_unit(seed, 7.0) * n as f64).floor() as usize;
        let mut i = 0;
        while i < n && recent.contains(&at) {
            at = (at + 1) % n;
            i += 1;
        }
        recent.push(at);
        // Remember fewer than there are lines, so there is always another one to pick.
        while recent.len() > RECENT.min(n - 1) {
            recent.remove(0);
        }
        if !self.recent.contains_key(&memo) && self.recent.len() >= MAX_RECENT_KEYS {
            self.recent.clear();
        }
        self.recent.insert(memo, recent);
        Some(Line {
            text: lines[at].clone(),
            tone: tone.map(str::to_string),
            key: key.to_string(),
        })
    }
}

fn part_name(p: Phase) -> &'static str {
    match p {
        Phase::Start => "start",
        Phase::Good => "good",
        Phase::Bad => "bad",
    }
}

/// Fills `{name}` (the other resident) and `{me}`.
pub fn fill(text: &str, me: &str, other: &str) -> String {
    text.replace("{me}", if me.is_empty() { "me" } else { me })
        .replace("{name}", if other.is_empty() { "friend" } else { other })
}

/// A line in the pieces it's spoken in: its sentences, short ones joined to the next (or the last).
pub fn speech_pieces(text: &str) -> Vec<String> {
    let is_end = |c: char| matches!(c, '.' | '!' | '?' | '…');
    // `/[^.!?…]+[.!?…]+["'”’)]*|[^.!?…]+$/g`, matched by hand.
    let chars: Vec<char> = text.chars().collect();
    let mut sentences: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if is_end(chars[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len() && !is_end(chars[j]) {
            j += 1;
        }
        let mut k = j;
        while k < chars.len() && is_end(chars[k]) {
            k += 1;
        }
        while k < chars.len() && matches!(chars[k], '"' | '\'' | '”' | '’' | ')') {
            k += 1;
        }
        sentences.push(chars[i..k].iter().collect());
        i = k;
    }
    if sentences.is_empty() {
        sentences.push(text.to_string());
    }
    let mut pieces: Vec<String> = Vec::new();
    let mut piece = String::new();
    for sentence in &sentences {
        let t = sentence.trim();
        if t.is_empty() {
            continue;
        }
        piece = if piece.is_empty() {
            t.to_string()
        } else {
            format!("{piece} {t}")
        };
        if piece.encode_utf16().count() >= MIN_PIECE {
            pieces.push(std::mem::take(&mut piece));
        }
    }
    if !piece.is_empty() {
        match pieces.last_mut() {
            Some(last) => {
                last.push(' ');
                last.push_str(&piece);
            }
            None => pieces.push(piece),
        }
    }
    pieces
}

/// The hand-written line for a request (`Lines` remembers what each resident said lately).
pub fn scripted(lines: &mut Lines, req: &LineRequest) -> Option<Line> {
    let (who, seed) = (req.speaker, req.seed);
    match req.kind {
        LineKind::Social => match (some(&req.social), req.phase) {
            (Some(s), Some(p)) => lines.social(who, s, p, seed),
            _ => None,
        },
        LineKind::Use => {
            let u = Use {
                object: req.object.clone(),
                interaction: req.interaction.clone(),
            };
            lines.use_(who, req.tag.as_deref(), &u, seed)
        }
        LineKind::Emotion => some(&req.emotion).and_then(|e| lines.emotion(who, e, seed)),
        LineKind::Thought => match req.thought {
            Some(t) if t != 0.0 && !t.is_nan() => lines.thought(who, t, seed),
            _ => None,
        },
        LineKind::Call => some(&req.name).map(|n| Line {
            text: format!("{n}!"),
            tone: None,
            key: "call".to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en() -> Lines {
        let text = client_base::testing::public_file("content/voice/en.json");
        Lines::from_json(&text, None).unwrap()
    }

    fn req(kind: LineKind) -> LineRequest {
        LineRequest {
            speaker: 3.0,
            row: 0.0,
            partner: -1.0,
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
            seed: 5.0,
        }
    }

    #[test]
    fn fill_names() {
        assert_eq!(
            fill("Hi {name}, I'm {me}. {me}!", "Ann", "Bo"),
            "Hi Bo, I'm Ann. Ann!"
        );
        assert_eq!(fill("{me} {name}", "", ""), "me friend");
    }

    #[test]
    fn pieces_join_short_sentences() {
        assert_eq!(
            speech_pieces("Ha! That was a really good one."),
            vec!["Ha! That was a really good one."]
        );
        assert_eq!(
            speech_pieces("This is a long first sentence. Ok."),
            vec!["This is a long first sentence. Ok."]
        );
        assert_eq!(
            speech_pieces("This is a long first sentence. And a second long one."),
            vec!["This is a long first sentence.", "And a second long one."]
        );
        assert_eq!(speech_pieces("No end"), vec!["No end"]);
        assert_eq!(speech_pieces("..."), vec!["..."]);
        assert!(speech_pieces("").is_empty());
    }

    #[test]
    fn call_is_said_as_it_is() {
        let mut l = en();
        let mut r = req(LineKind::Call);
        assert_eq!(scripted(&mut l, &r), None);
        r.name = Some("Ann".into());
        assert_eq!(
            scripted(&mut l, &r),
            Some(Line {
                text: "Ann!".into(),
                tone: None,
                key: "call".into()
            })
        );
    }

    #[test]
    fn most_specific_first_and_no_repeat() {
        let mut l = en();
        let u = Use {
            object: Some("fridge".into()),
            interaction: Some("gourmet".into()),
        };
        let line = l.use_(1.0, Some("eat"), &u, 9.0).unwrap();
        assert_eq!(line.key, "object:fridge:gourmet");
        assert_eq!(line.tone.as_deref(), Some("happy"));
        let cand = l
            .candidates(&LineRequest {
                object: Some("fridge".into()),
                interaction: Some("gourmet".into()),
                ..req(LineKind::Use)
            })
            .unwrap();
        assert!(cand.lines.contains(&line.text));
        // The same seed again never repeats the last line while others are left.
        let mut seen = vec![line.text];
        for _ in 0..3 {
            let t = l.use_(1.0, None, &u, 9.0).unwrap().text;
            assert!(!seen.contains(&t));
            seen.push(t);
        }
    }

    #[test]
    fn thoughts_and_social() {
        let mut l = en();
        assert_eq!(thought_id(1.0), Some("skipped"));
        assert_eq!(thought_id(0.0), None);
        assert_eq!(thought_id(11.0), None);
        assert!(l.thought(1.0, 2.0, 4.0).unwrap().key == "thought:noPlace");
        assert!(l.thought(1.0, 11.0, 4.0).is_none());
        let s = l.social(1.0, "introduce", Phase::Start, 2.0).unwrap();
        assert_eq!(s.key, "social:introduce:start");
        assert!(l.social(1.0, "nope", Phase::Start, 2.0).is_none());
    }

    #[test]
    fn golden_from_ts() {
        // bun -e: the TS `scripted` on these requests in this order (one `Lines`), with content/voice/en.json.
        let mut l = en();
        let s = |x: &str| Some(x.to_string());
        let use_ = |object: Option<String>, interaction: Option<String>, tag: &str, seed: f64| {
            LineRequest {
                object,
                interaction,
                tag: s(tag),
                seed,
                ..req(LineKind::Use)
            }
        };
        let social = |id: &str, phase: Phase, seed: f64| LineRequest {
            social: s(id),
            phase: Some(phase),
            seed,
            ..req(LineKind::Social)
        };
        let reqs = [
            use_(s("fridge"), s("gourmet"), "eat", 9.0),
            use_(s("fridge"), s("gourmet"), "eat", 9.0),
            use_(s("fridge"), s("gourmet"), "eat", 9.0),
            use_(s("fridge"), s("gourmet"), "eat", 9.0),
            use_(s("stove"), None, "cook", 12345.0),
            use_(None, s("nap"), "sleep", 77.0),
            use_(None, None, "watch", 0.5),
            social("joke", Phase::Bad, 31.0),
            social("chat", Phase::Good, 2.0),
            LineRequest {
                emotion: s("happy"),
                seed: 1e9,
                ..req(LineKind::Emotion)
            },
            LineRequest {
                thought: Some(4.0),
                seed: 42.0,
                ..req(LineKind::Thought)
            },
            LineRequest {
                thought: Some(9.0),
                seed: 42.0,
                speaker: 4.0,
                ..req(LineKind::Thought)
            },
        ];
        let want: [(&str, Option<&str>, &str); 12] = [
            (
                "A gourmet meal, coming up.",
                Some("happy"),
                "object:fridge:gourmet",
            ),
            (
                "This needs fresh herbs.",
                Some("happy"),
                "object:fridge:gourmet",
            ),
            (
                "Let it simmer. Patience.",
                Some("happy"),
                "object:fridge:gourmet",
            ),
            (
                "A real chef never rushes.",
                Some("happy"),
                "object:fridge:gourmet",
            ),
            ("Dinner is coming right up!", None, "action:cook"),
            ("Just resting my eyes.", None, "interaction:nap"),
            ("Let's see what's on.", None, "action:watch"),
            ("I don't get it.", None, "social:joke:bad"),
            ("It's been a really nice day.", None, "social:chat:good"),
            ("I can't stop smiling.", Some("happy"), "emotion:happy"),
            ("Another goal reached!", Some("happy"), "thought:goal"),
            ("Wah, wah, wah!", Some("sad"), "thought:crying"),
        ];
        for (r, (text, tone, key)) in reqs.iter().zip(want) {
            let got = scripted(&mut l, r).unwrap();
            assert_eq!(
                (got.text.as_str(), got.tone.as_deref(), got.key.as_str()),
                (text, tone, key)
            );
        }
        let c = l.candidates(&use_(s("stove"), None, "cook", 5.0)).unwrap();
        assert_eq!(
            (c.lines.len(), c.tone, c.key.as_str()),
            (6, None, "action:cook")
        );
        assert_eq!(
            speech_pieces("Ha! Oh. Well, that is that then\u{2026} \"Fine!\" ok"),
            ["Ha! Oh. Well, that is that then\u{2026} \"Fine!\" ok"]
        );
    }
}
