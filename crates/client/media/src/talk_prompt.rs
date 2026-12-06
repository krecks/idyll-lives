//! The prompt for a line: a port of web/src/talk/prompt.ts (W0-103).

// The chat messages that ask the language model for a resident's line, in three parts whose
// model state is kept as far as it's the same (`llm/chat.ts`, `llm/generate.ts`):
//
// 1. the rules and a few worked examples (residents of their own, moments unlike the real
//    ones, so there's nothing to copy): the same for everyone;
// 2. the resident: who they are, their personality, their job (`lead`): the same from line to
//    line of theirs;
// 3. the moment: when and where, how they feel, what's on their mind and around them, who
//    they're with, what just happened, and hand-written lines for it if any
//    (`content/voice/<lang>.json`) to show the tone.
//
// Words come from `content/talk/<lang>.json` (`TalkText`).

use std::collections::HashMap;

use serde::Deserialize;

use crate::llm_chat::{ChatMessage, ChatRole};

/// A worked example before the real moment: a resident of their own (`me`, `person`, `personality`), a moment with `{me}`, and the line.
#[derive(Clone, Debug, Deserialize)]
pub struct Demo {
    pub me: String,
    pub person: String,
    pub personality: Vec<String>,
    pub moment: String,
    pub line: String,
}

/// A social kind's words: the opener and the reply.
#[derive(Clone, Debug, Deserialize)]
pub struct SocialText {
    pub start: String,
    pub reply: String,
}

/// How a conversation ended, in words.
#[derive(Clone, Debug, Deserialize)]
pub struct Outcome {
    pub good: String,
    pub bad: String,
}

/// The day's parts, in words.
#[derive(Clone, Debug, Deserialize)]
pub struct Times {
    pub night: String,
    pub early: String,
    pub morning: String,
    pub midday: String,
    pub afternoon: String,
    pub evening: String,
}

/// The situation's sentence templates.
#[derive(Clone, Debug, Deserialize)]
pub struct SituationText {
    pub when: String,
    pub home: String,
    #[serde(rename = "homeRoom")]
    pub home_room: String,
    pub visiting: String,
    pub out: String,
    pub weather: String,
    pub feeling: String,
    pub mind: String,
    pub nearby: String,
    pub holding: String,
    pub with: String,
    pub now: String,
}

/// `content/talk/<lang>.json`.
#[derive(Clone, Debug, Deserialize)]
pub struct TalkText {
    pub rules: String,
    pub ask: String,
    /// The ask in a conversation: says to {name}.
    #[serde(rename = "askTo")]
    pub ask_to: String,
    pub examples: String,
    /// How long the line should be (`{subject}`: one of `sentences`).
    pub length: String,
    /// "one short sentence" … "five short sentences" (1 to 5).
    pub sentences: Vec<String>,
    /// The reply's first words, written for the model (`Mia: "`): it writes only what's said, up to the closing quote.
    pub reply: String,
    /// Worked examples before the real moment.
    pub demos: Vec<Demo>,
    pub traits: HashMap<String, String>,
    pub perks: HashMap<String, String>,
    /// Per life stage, per gender id ('' for any other).
    pub people: HashMap<String, HashMap<String, String>>,
    pub intro: String,
    pub job: String,
    pub school: String,
    pub personality: String,
    pub needs: HashMap<String, String>,
    pub times: Times,
    pub weekdays: Vec<String>,
    pub situation: SituationText,
    pub relations: HashMap<String, String>,
    pub social: HashMap<String, SocialText>,
    pub outcome: Outcome,
    #[serde(rename = "use")]
    pub use_: String,
    pub emotion: String,
    /// Walk mode's chat: what the player's resident `{name}` said to `{me}` (`{words}`).
    pub heard: String,
    pub thought: HashMap<String, String>,
    pub blocklist: Vec<String>,
}

/// Who is speaking, in words (the system message: stays the same while they do).
#[derive(Clone, Debug, Default)]
pub struct Persona {
    pub first: String,
    /// "a young woman" (`TalkText.people`).
    pub person: String,
    /// "Line cook (Culinary)"; none for those without a job.
    pub job: Option<String>,
    pub school: Option<bool>,
    /// Personality in a few words each: traits, then perks.
    pub personality: Vec<String>,
}

/// Who they're talking to, and what they are to them ("good friend").
#[derive(Clone, Debug)]
pub struct Partner {
    pub name: String,
    pub relation: String,
}

/// The moment, in words.
#[derive(Clone, Debug, Default)]
pub struct Situation {
    /// "Tuesday evening".
    pub when: String,
    /// "at home, in the kitchen".
    pub place: String,
    /// None until the game has weather.
    pub weather: Option<String>,
    /// Emotion, strongest feelings, needs running low.
    pub feeling: Vec<String>,
    /// Thoughts, wishes and goals.
    pub mind: Vec<String>,
    pub nearby: Vec<String>,
    pub holding: Option<String>,
    pub partner: Option<Partner>,
}

/// A conversation's phase: the opener (`start`), or the answer once it went well or badly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialPhase {
    Start,
    Good,
    Bad,
}

/// What just happened, that the line is about.
#[derive(Clone, Debug)]
pub enum LineEvent {
    /// A conversation: the opener (`start`), or the answer once it went well or badly.
    Social {
        social: String,
        phase: SocialPhase,
        other: String,
    },
    /// Starting to use something: "Cook a meal (Stove)".
    Use {
        action: String,
    },
    Emotion {
        emotion: String,
    },
    /// Walk mode's chat: `other` said `words` to them, after the talk so far (`before`: `Name: "line"` lines, or '').
    Heard {
        other: String,
        words: String,
        before: String,
    },
    /// A planner thought kind (`TalkText.thought`) and what it's about.
    Thought {
        thought: String,
        subject: String,
    },
}

/// What `build_messages` gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltMessages {
    pub messages: Vec<ChatMessage>,
    pub lead: String,
    pub reply: String,
}

/// Fills `{key}` placeholders (`key`: word characters; an unknown key stays as written).
pub fn fill_in(template: &str, values: &[(&str, &str)]) -> String {
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            if j > i + 1 && j < chars.len() && chars[j] == '}' {
                let key: String = chars[i + 1..j].iter().collect();
                if let Some((_, v)) = values.iter().find(|(k, _)| *k == key) {
                    out.push_str(v);
                } else {
                    out.extend(&chars[i..=j]);
                }
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Who is speaking, in words (the start of the last message: `lead`).
pub fn persona_text(text: &TalkText, p: &Persona) -> String {
    let me = p.first.as_str();
    let mut parts = vec![fill_in(&text.intro, &[("me", me), ("person", &p.person)])];
    match &p.job {
        Some(job) if !job.is_empty() => {
            parts.push(fill_in(&text.job, &[("me", me), ("subject", job)]))
        }
        _ if p.school == Some(true) => parts.push(fill_in(&text.school, &[("me", me)])),
        _ => {}
    }
    if !p.personality.is_empty() {
        parts.push(fill_in(
            &text.personality,
            &[("me", me), ("subject", &p.personality.join(", "))],
        ));
    }
    parts.join(" ")
}

/// The event in words, about `me`.
pub fn event_text(text: &TalkText, me: &str, e: &LineEvent) -> Option<String> {
    match e {
        LineEvent::Social {
            social,
            phase,
            other,
        } => {
            let s = text.social.get(social)?;
            let values = [("me", me), ("name", other.as_str())];
            if *phase == SocialPhase::Start {
                return Some(fill_in(&s.start, &values));
            }
            let outcome = if *phase == SocialPhase::Good {
                &text.outcome.good
            } else {
                &text.outcome.bad
            };
            Some(fill_in(&s.reply, &values) + &fill_in(outcome, &values))
        }
        LineEvent::Use { action } => Some(fill_in(&text.use_, &[("me", me), ("action", action)])),
        LineEvent::Emotion { emotion } => {
            Some(fill_in(&text.emotion, &[("me", me), ("emotion", emotion)]))
        }
        LineEvent::Heard {
            other,
            words,
            before,
        } => {
            let heard = fill_in(
                &text.heard,
                &[("me", me), ("name", other), ("words", words)],
            );
            Some(if before.is_empty() {
                heard
            } else {
                format!("{before}\n{heard}")
            })
        }
        LineEvent::Thought { thought, subject } => {
            let t = text.thought.get(thought)?;
            Some(fill_in(t, &[("me", me), ("subject", subject)]))
        }
    }
}

/// `sentences`: how many the line should have (1–5; none: as the model likes).
pub fn situation_message(
    text: &TalkText,
    me: &str,
    s: &Situation,
    event: &str,
    examples: &[String],
    to: Option<&str>,
    sentences: Option<f64>,
) -> String {
    let w = &text.situation;
    let mut lines = vec![format!(
        "{}, {}.",
        fill_in(&w.when, &[("subject", &s.when)]),
        s.place
    )];
    if let Some(weather) = s.weather.as_deref().filter(|x| !x.is_empty()) {
        lines.push(fill_in(&w.weather, &[("me", me), ("subject", weather)]));
    }
    if !s.feeling.is_empty() {
        lines.push(fill_in(
            &w.feeling,
            &[("me", me), ("subject", &s.feeling.join(", "))],
        ));
    }
    if !s.mind.is_empty() {
        lines.push(fill_in(
            &w.mind,
            &[("me", me), ("subject", &s.mind.join("; "))],
        ));
    }
    if !s.nearby.is_empty() {
        lines.push(fill_in(
            &w.nearby,
            &[("me", me), ("subject", &s.nearby.join(", "))],
        ));
    }
    if let Some(h) = s.holding.as_deref().filter(|x| !x.is_empty()) {
        lines.push(fill_in(&w.holding, &[("me", me), ("subject", h)]));
    }
    if let Some(p) = &s.partner {
        lines.push(fill_in(
            &w.with,
            &[("me", me), ("name", &p.name), ("subject", &p.relation)],
        ));
    }
    lines.push(fill_in(&w.now, &[("me", me), ("subject", event)]));
    if !examples.is_empty() {
        let quoted: Vec<String> = examples.iter().map(|x| format!("\"{x}\"")).collect();
        lines.push(format!(
            "{} {}",
            fill_in(&text.examples, &[("me", me)]),
            quoted.join(" / ")
        ));
    }
    lines.push(match to.filter(|x| !x.is_empty()) {
        Some(name) => fill_in(&text.ask_to, &[("me", me), ("name", name)]),
        None => fill_in(&text.ask, &[("me", me)]),
    });
    // `text.sentences?.[sentences - 1]`: an index that is not a whole number in range is undefined.
    let length = sentences
        .filter(|n| *n != 0.0 && !n.is_nan())
        .and_then(|n| {
            let i = n - 1.0;
            (i >= 0.0 && i.fract() == 0.0)
                .then(|| text.sentences.get(i as usize))
                .flatten()
        });
    if let Some(l) = length.filter(|l| !l.is_empty())
        && !text.length.is_empty()
    {
        lines.push(fill_in(&text.length, &[("me", me), ("subject", l)]));
    }
    lines.join("\n")
}

/// The messages for one line, the persona that opens the last of them (`lead`) and the reply's
/// first words (`TalkText.reply`), or None if the event can't be put in words. Everything before
/// the last message (rules, worked examples) is the same for everyone. `sentences`: how many the
/// line should have (1–5).
pub fn build_messages(
    text: &TalkText,
    persona: &Persona,
    situation: &Situation,
    event: &LineEvent,
    examples: &[String],
    sentences: Option<f64>,
) -> Option<BuiltMessages> {
    let me = persona.first.as_str();
    let now = event_text(text, me, event).filter(|x| !x.is_empty())?;
    let to = match event {
        LineEvent::Social { other, .. } | LineEvent::Heard { other, .. } => Some(other.as_str()),
        _ => None,
    };
    let reply = fill_in(&text.reply, &[("me", me)]);
    let quote: String = reply
        .trim()
        .chars()
        .last()
        .map(String::from)
        .unwrap_or_default();
    let mut messages = vec![ChatMessage {
        role: ChatRole::System,
        content: text.rules.clone(),
    }];
    for d in &text.demos {
        let who = Persona {
            first: d.me.clone(),
            person: d.person.clone(),
            personality: d.personality.clone(),
            ..Persona::default()
        };
        messages.push(ChatMessage {
            role: ChatRole::User,
            content: format!(
                "{}\n{}",
                persona_text(text, &who),
                fill_in(&d.moment, &[("me", &d.me)])
            ),
        });
        messages.push(ChatMessage {
            role: ChatRole::Assistant,
            content: format!(
                "{}{}{}",
                fill_in(&text.reply, &[("me", &d.me)]),
                d.line,
                quote
            ),
        });
    }
    messages.push(ChatMessage {
        role: ChatRole::User,
        content: situation_message(text, me, situation, &now, examples, to, sentences),
    });
    Some(BuiltMessages {
        messages,
        lead: format!("{}\n", persona_text(text, persona)),
        reply,
    })
}

/// "Tuesday evening" from the weekday (0 = Monday) and minute of the day.
pub fn when_text(text: &TalkText, weekday: f64, minute: f64) -> String {
    let h = minute / 60.0;
    let t = &text.times;
    let part = if h < 5.0 {
        &t.night
    } else if h < 8.0 {
        &t.early
    } else if h < 11.5 {
        &t.morning
    } else if h < 13.5 {
        &t.midday
    } else if h < 17.5 {
        &t.afternoon
    } else if h < 22.0 {
        &t.evening
    } else {
        &t.night
    };
    let i = ((weekday % 7.0) + 7.0) % 7.0;
    let day = if i.fract() == 0.0 {
        text.weekdays
            .get(i as usize)
            .map(String::as_str)
            .unwrap_or("")
    } else {
        ""
    };
    format!("{day} {part}").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::testing::public_file;

    // No TS test file: goldens from `bun -e` with content/talk/en.json.
    fn en() -> TalkText {
        serde_json::from_str(&public_file("content/talk/en.json")).unwrap()
    }

    #[test]
    fn fill_in_keeps_unknown_keys() {
        assert_eq!(fill_in("{a} {b} {a}", &[("a", "x")]), "x {b} x");
    }

    #[test]
    fn when_text_parts_of_the_day() {
        let t = en();
        assert_eq!(when_text(&t, 1.0, 19.0 * 60.0), "Tuesday evening");
        assert_eq!(when_text(&t, -1.0, 60.0), "Sunday night");
        assert_eq!(when_text(&t, 0.0, 6.0 * 60.0), "Monday early morning");
    }

    #[test]
    fn build_messages_shape() {
        let t = en();
        let persona = Persona {
            first: "Mia".into(),
            person: "a young woman".into(),
            personality: vec!["kind".into()],
            ..Persona::default()
        };
        let sit = Situation {
            when: "Tuesday evening".into(),
            place: "at home".into(),
            ..Situation::default()
        };
        let ev = LineEvent::Emotion {
            emotion: "happy".into(),
        };
        let b = build_messages(&t, &persona, &sit, &ev, &[], Some(2.0)).unwrap();
        assert_eq!(b.messages.len(), 2 + 2 * t.demos.len());
        assert_eq!(b.messages[0].role, ChatRole::System);
        assert_eq!(b.reply, "Mia: \"");
        assert!(b.lead.ends_with('\n'));
        let none = LineEvent::Thought {
            thought: "no-such".into(),
            subject: "x".into(),
        };
        assert!(build_messages(&t, &persona, &sit, &none, &[], None).is_none());
    }

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn golden_from_ts() {
        let t = en();
        let mia = Persona {
            first: "Mia".into(),
            person: "a young woman".into(),
            job: Some("Line cook (Culinary)".into()),
            personality: v(&["kind", "a neat freak"]),
            ..Persona::default()
        };
        let sit = Situation {
            when: when_text(&t, 1.0, 19.0 * 60.0),
            place: "at home, in the kitchen".into(),
            weather: Some("rain".into()),
            feeling: v(&["happy", "hungry"]),
            mind: v(&["a promotion", "a new sofa"]),
            nearby: v(&["a stove", "Tom"]),
            holding: Some("a mug".into()),
            partner: Some(Partner {
                name: "Tom".into(),
                relation: "good friend".into(),
            }),
        };
        let mia_lead = "Mia is a young woman in a small town. Mia works as: Line cook (Culinary). Mia is kind, a neat freak.\n";
        let head = "Tuesday evening, at home, in the kitchen.\nThe weather: rain.\nMia feels happy, hungry.\nOn Mia's mind: a promotion; a new sofa.\nNearby: a stove, Tom.\nMia is holding a mug.\nTom is Mia's good friend.\n";

        let joke = LineEvent::Social {
            social: "joke".into(),
            phase: SocialPhase::Good,
            other: "Tom".into(),
        };
        let a =
            build_messages(&t, &mia, &sit, &joke, &v(&["Ha!", "Nice one."]), Some(3.0)).unwrap();
        assert_eq!(a.messages.len(), 8);
        assert_eq!(
            a.messages[7].content,
            format!(
                "{head}Tom just told Mia a joke, and Mia likes it.\nMia might say something like: \"Ha!\" / \"Nice one.\"\nWrite what Mia says to Tom now.\nAnswer in three short sentences."
            )
        );
        assert_eq!(a.lead, mia_lead);
        assert_eq!(a.reply, "Mia: \"");
        assert_eq!(
            a.messages[2].content,
            "Sam: \"Breakfast time, I'm starving!\""
        );

        let leo = Persona {
            first: "Leo".into(),
            person: "a boy".into(),
            school: Some(true),
            ..Persona::default()
        };
        let park = Situation {
            when: when_text(&t, 9.0, 23.0 * 60.0),
            place: "at the park".into(),
            ..Situation::default()
        };
        let heard = LineEvent::Heard {
            other: "Ann".into(),
            words: "Hi there".into(),
            before: "Ann: \"Hello\"".into(),
        };
        let b = build_messages(&t, &leo, &park, &heard, &[], None).unwrap();
        assert_eq!(
            b.messages[7].content,
            "Wednesday night, at the park.\nAnn: \"Hello\"\nAnn says to Leo: \"Hi there\"\nWrite what Leo says to Ann now."
        );
        assert_eq!(
            b.lead,
            "Leo is a boy in a small town. Leo goes to school.\n"
        );
        assert_eq!(b.reply, "Leo: \"");

        let goal = LineEvent::Thought {
            thought: "goal".into(),
            subject: "learn guitar".into(),
        };
        let c = build_messages(&t, &mia, &sit, &goal, &[], Some(9.0)).unwrap();
        assert_eq!(
            c.messages[7].content,
            format!("{head}Mia just reached a goal: learn guitar.\nWrite what Mia says now.")
        );

        let x = Persona {
            first: "Mia".into(),
            person: "x".into(),
            ..Persona::default()
        };
        let wp = Situation {
            when: "w".into(),
            place: "p".into(),
            ..Situation::default()
        };
        let d = build_messages(
            &t,
            &x,
            &wp,
            &LineEvent::Use {
                action: "Cook".into(),
            },
            &[],
            None,
        )
        .unwrap();
        assert_eq!(
            d.messages[1].content,
            "Sam is a young man in a small town. Sam is upbeat, sees the bright side, loves food and talks about it a lot.\nMonday morning, at home, in the kitchen.\nSam feels hungry.\nNearby: toaster, fridge.\nSam is about to eat breakfast (fridge).\nWrite what Sam says now.\nAnswer in one short sentence."
        );
        assert_eq!(
            d.messages[5].content,
            "Kit is a teenage boy in a small town. Kit is sleepy and unhurried.\nWednesday night, at home, in the bedroom.\nKit feels tired.\nOn Kit's mind: wants to read more.\nKit decides to skip the plan to read.\nWrite what Kit says now.\nAnswer in five short sentences."
        );
        assert_eq!(
            d.messages[6].content,
            "Kit: \"Too sleepy for books tonight. I read the same page three times already. My eyes keep closing on me. My bed looks so soft right now. Tomorrow, maybe.\""
        );
        assert_eq!(
            d.messages[7].content,
            "w, p.\nMia is about to Cook.\nWrite what Mia says now."
        );
    }
}
