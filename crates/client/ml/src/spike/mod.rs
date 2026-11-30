//! ML-01, the model spike (GATE-3, `render-plan/gate-3.md`): LFM2.5's decode on our own WGSL kernels (4-bit GEMV,
//! attention over a KV cache, short convolutions, chained on-GPU sampling, 8 tokens a submit), its weights streamed
//! to the GPU, one Supertonic ConvNeXt block, and the same on one CPU thread; the `llm-bench` and `voice-bench`
//! pages with today's hooks (`__llmPerf`, `__voicePerf`). ML-02 to ML-04 take what holds into `llm`, `tts`,
//! `kernels`; the rest goes with this folder.

pub mod cpu;
/// The GPU helpers the voice block shares with the language model (ML-03 took the model into `llm`).
pub use crate::llm::gpu;
pub mod pack;
pub mod voice;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(target_arch = "wasm32")]
pub mod web;

/// What the spike is checked and timed with: written by `oracle.mjs` from today's runtime and tokenizer.
pub(crate) const FIXTURES: &str = include_str!("fixtures.json");

/// `"key":[1,2,3]` out of the fixtures (the first such key).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn fixture_ids(key: &str) -> Vec<usize> {
    fixture_ids_in(FIXTURES, key)
}

pub(crate) fn fixture_ids_in(json: &str, key: &str) -> Vec<usize> {
    let at = json.find(&format!("\"{key}\":[")).unwrap() + key.len() + 4;
    let end = at + json[at..].find(']').unwrap();
    json[at..end]
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| s.trim().parse().unwrap())
        .collect()
}

use client_media::llm_chat::{ChatMessage, ChatRole, MODEL, format_chat};
use client_media::talk_prompt::{
    self, LineEvent, Partner, Persona, Situation, SocialPhase, TalkText,
};

/// The bench's five game asks (`web/src/llm/bench.ts` `gameAsks`): one persona, five moments, 1 to 5 sentences.
pub fn game_asks(text: &TalkText) -> Vec<(Vec<String>, usize)> {
    let persona = Persona {
        first: "Mia".into(),
        person: text
            .people
            .get("youngAdult")
            .and_then(|p| p.get("female"))
            .cloned()
            .unwrap_or_else(|| "a young woman".into()),
        job: Some("Line cook (Culinary)".into()),
        personality: ["cheerful", "foodie"]
            .iter()
            .filter_map(|t| text.traits.get(*t).cloned())
            .collect(),
        ..Persona::default()
    };
    let base = Situation {
        when: "Tuesday evening".into(),
        place: "at home, in the kitchen".into(),
        feeling: vec!["happy".into()],
        nearby: vec!["fridge".into(), "dining table".into()],
        ..Situation::default()
    };
    let partner = |relation: &str| {
        Some(Partner {
            name: "Tom".into(),
            relation: relation.into(),
        })
    };
    let moments = [
        (
            base.clone(),
            LineEvent::Use {
                action: "cook a meal (stove)".into(),
            },
        ),
        (
            Situation {
                place: "in the garden".into(),
                partner: partner("good friend"),
                ..base.clone()
            },
            LineEvent::Social {
                social: "chat".into(),
                phase: SocialPhase::Start,
                other: "Tom".into(),
            },
        ),
        (
            Situation {
                partner: partner("friend"),
                ..base.clone()
            },
            LineEvent::Social {
                social: "joke".into(),
                phase: SocialPhase::Good,
                other: "Tom".into(),
            },
        ),
        (
            Situation {
                feeling: vec!["tired".into()],
                ..base.clone()
            },
            LineEvent::Thought {
                thought: "skipped".into(),
                subject: "work out".into(),
            },
        ),
        (
            Situation {
                place: "at home, in the living room".into(),
                ..base.clone()
            },
            LineEvent::Emotion {
                emotion: "inspired".into(),
            },
        ),
    ];
    moments
        .iter()
        .enumerate()
        .filter_map(|(i, (sit, e))| {
            let b = talk_prompt::build_messages(text, &persona, sit, e, &[], Some(i as f64 + 1.0))?;
            Some((
                format_chat(&MODEL.chat, &b.messages, &b.reply, &b.lead).parts,
                i + 1,
            ))
        })
        .collect()
}

/// The bench's decode prompt (`LONG`): it keeps writing for a while.
pub fn long_prompt() -> Vec<String> {
    let m = |role, content: &str| ChatMessage {
        role,
        content: content.into(),
    };
    let messages = [
        m(
            ChatRole::System,
            "You write detailed, vivid diary entries in plain English, without headings or lists.",
        ),
        m(
            ChatRole::User,
            "Write a long diary entry about a busy day working as a line cook. Write at least ten sentences, one after another, and do not stop early.",
        ),
    ];
    format_chat(&MODEL.chat, &messages, "", "").parts
}

/// Token ids as text, through the pack's vocabulary (the CPU bench's text).
pub fn text(p: &pack::Pack, ids: &[u32]) -> String {
    let (Ok(v), Ok(at)) = (p.u8("vocab"), p.u8("vocab_at")) else {
        return String::new();
    };
    let at = |i: usize| u32::from_le_bytes(at[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
    let bytes: Vec<u8> = ids
        .iter()
        .flat_map(|&i| v[at(i as usize)..at(i as usize + 1)].to_vec())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
