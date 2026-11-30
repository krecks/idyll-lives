//! `tools/llm/check.mjs`'s moments and prompts (the cargo port of `check:llm`, in `llm::tests`): the game's own prompt
//! (`client_media::talk_prompt`, `content/talk/en.json`) for six moments, everything filled in.

use client_base::testing::public_file;
use client_media::llm_chat::{ChatFormat, format_chat};
use client_media::talk_prompt::{
    LineEvent, Partner, Persona, Situation, SocialPhase, TalkText, build_messages,
};

pub struct Ask {
    pub who: &'static str,
    pub kind: &'static str,
    pub parts: Vec<String>,
    pub sentences: usize,
    /// Who they talk to (the cleaning's other names).
    pub other: Option<&'static str>,
}

/// LFM2.5's chat format (`SPEC.chat`).
pub const CHAT: ChatFormat = ChatFormat {
    bos: "<|startoftext|>",
};

pub fn talk() -> TalkText {
    serde_json::from_str(&public_file("content/talk/en.json")).unwrap()
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// The six moments (`MOMENTS`) with the sentences each asks for (`SENTENCES`), as prompts.
pub fn asks() -> Vec<Ask> {
    let t = talk();
    let person = |stage: &str, g: &str| t.people[stage][g].clone();
    let mia = Persona {
        first: "Mia".into(),
        person: person("youngAdult", "female"),
        job: Some("Line cook (Culinary)".into()),
        school: None,
        personality: vec![
            t.traits["cheerful"].clone(),
            t.traits["foodie"].clone(),
            t.perks["charming"].clone(),
        ],
    };
    let otto = Persona {
        first: "Otto".into(),
        person: person("elder", "male"),
        personality: vec![t.traits["hotHeaded"].clone(), t.traits["gloomy"].clone()],
        ..Persona::default()
    };
    let lily = Persona {
        first: "Lily".into(),
        person: person("child", "female"),
        school: Some(true),
        personality: vec![
            t.traits["energetic"].clone(),
            t.traits["natureLover"].clone(),
        ],
        ..Persona::default()
    };
    let sit = |when: &str,
               place: &str,
               feeling: &[&str],
               mind: &[&str],
               nearby: &[&str],
               partner: Option<(&str, &str)>| Situation {
        when: when.into(),
        place: place.into(),
        feeling: strs(feeling),
        mind: strs(mind),
        nearby: strs(nearby),
        partner: partner.map(|(n, r)| Partner {
            name: n.into(),
            relation: r.into(),
        }),
        ..Situation::default()
    };
    type Moment<'a> = (
        &'a Persona,
        &'static str,
        Situation,
        LineEvent,
        &'static str,
        Option<&'static str>,
    );
    let moments: Vec<Moment> = vec![
        (
            &mia,
            "Mia",
            sit(
                "Tuesday evening",
                "at home, in the kitchen",
                &["happy", "good conversation", "hungry"],
                &["reach Cooking level 5", "a place to work out"],
                &["fridge", "dining table", "counter", "sink"],
                None,
            ),
            LineEvent::Use {
                action: "cook a meal (stove)".into(),
            },
            "use",
            None,
        ),
        (
            &mia,
            "Mia",
            sit(
                "Saturday morning",
                "in the garden",
                &["tired"],
                &[],
                &["bench", "grill"],
                Some(("Tom", "good friend")),
            ),
            LineEvent::Social {
                social: "chat".into(),
                phase: SocialPhase::Start,
                other: "Tom".into(),
            },
            "social",
            Some("Tom"),
        ),
        (
            &otto,
            "Otto",
            sit(
                "Monday afternoon",
                "at home, in the living room",
                &["angry"],
                &[],
                &["TV", "sofa"],
                Some(("Mia", "neighbour you just met")),
            ),
            LineEvent::Social {
                social: "joke".into(),
                phase: SocialPhase::Bad,
                other: "Mia".into(),
            },
            "social",
            Some("Mia"),
        ),
        (
            &otto,
            "Otto",
            sit(
                "Thursday morning",
                "at home, in the bathroom",
                &[],
                &[],
                &["shower", "sink"],
                None,
            ),
            LineEvent::Thought {
                thought: "broken".into(),
                subject: "toilet".into(),
            },
            "thought",
            None,
        ),
        (
            &lily,
            "Lily",
            sit(
                "Sunday midday",
                "in the garden",
                &["energized"],
                &[],
                &["rose bush", "swing set"],
                None,
            ),
            LineEvent::Use {
                action: "water (rose bush)".into(),
            },
            "use",
            None,
        ),
        (
            &lily,
            "Lily",
            sit(
                "Wednesday afternoon",
                "at home, in the kitchen",
                &["happy"],
                &[],
                &["fridge"],
                None,
            ),
            LineEvent::Emotion {
                emotion: "inspired".into(),
            },
            "emotion",
            None,
        ),
    ];
    const SENTENCES: [usize; 6] = [1, 2, 3, 4, 5, 3];
    moments
        .into_iter()
        .zip(SENTENCES)
        .map(|((p, who, s, e, kind, other), n)| {
            let b = build_messages(&t, p, &s, &e, &[], Some(n as f64))
                .expect("a prompt for every moment");
            Ask {
                who,
                kind,
                parts: format_chat(&CHAT, &b.messages, &b.reply, &b.lead).parts,
                sentences: n,
                other,
            }
        })
        .collect()
}
