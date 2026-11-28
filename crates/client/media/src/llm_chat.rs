//! Chat format and model spec: a port of web/src/llm/chat.ts, web/src/llm/models.ts (W0-100).

// Chat messages to the text the model reads, in ChatML (`<|im_start|>role\n…<|im_end|>\n`, as
// LFM2.5 writes it): a small function instead of the model's Jinja template. The text comes in
// `parts`; the model's state after each part but the last is kept (`generate.ts`), so calls that
// start the same only read what differs:
//
// 1. the start, the system message and the turns before the last user message (worked examples);
// 2. if given, the `lead` of the last user message (who is speaking);
// 3. the rest of it, up to where the assistant's reply starts, and the reply's first words if
//    given (`Mia: "` makes a small model write just what Mia says).

/// The role of a chat message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

impl ChatRole {
    fn as_str(self) -> &'static str {
        match self {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

/// The model's chat format: ChatML, after `bos` if the model starts with one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatFormat {
    pub bos: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatPrompt {
    /// The text in parts, the model's state kept after each but the last (empty parts left out).
    pub parts: Vec<String>,
}

fn open(role: &str) -> String {
    format!("<|im_start|>{role}\n")
}
const CLOSE: &str = "<|im_end|>\n";
const ANSWER: &str = "<|im_start|>assistant\n";

fn turn(m: &ChatMessage) -> String {
    open(m.role.as_str()) + &m.content + CLOSE
}

fn turns(ms: &[ChatMessage]) -> String {
    ms.iter().map(turn).collect()
}

/// Drops empty parts except the last.
fn keep(parts: Vec<String>) -> Vec<String> {
    let n = parts.len();
    parts
        .into_iter()
        .enumerate()
        .filter(|(i, p)| !p.is_empty() || *i == n - 1)
        .map(|(_, p)| p)
        .collect()
}

/// `lead`: the start of the last user message, its own part (see above).
pub fn format_chat(
    format: &ChatFormat,
    messages: &[ChatMessage],
    reply: &str,
    lead: &str,
) -> ChatPrompt {
    let at = messages
        .iter()
        .rposition(|m| m.role == ChatRole::User)
        .unwrap_or(messages.len());
    let shared = format!("{}{}", format.bos, turns(&messages[..at]));
    let rest = &messages[at..];
    if lead.is_empty() || rest.is_empty() {
        return ChatPrompt {
            parts: keep(vec![shared, format!("{}{ANSWER}{reply}", turns(rest))]),
        };
    }
    let first = &rest[0];
    ChatPrompt {
        parts: keep(vec![
            shared,
            open(first.role.as_str()) + lead,
            format!(
                "{}{CLOSE}{}{ANSWER}{reply}",
                first.content,
                turns(&rest[1..])
            ),
        ]),
    }
}

/// The pieces of `@huggingface/tokenizers` used here.
pub trait LlmTokenizer {
    /// Token ids of `text` (`add_special_tokens`).
    fn encode(&self, text: &str, add_special_tokens: bool) -> Vec<u32>;
    /// The text of `ids` (`skip_special_tokens`).
    fn decode(&self, ids: &[u32], skip_special_tokens: bool) -> String;
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenParams {
    /// Tokens to write at most.
    pub max_tokens: f64,
    /// 0: always the likeliest token (greedy).
    pub temperature: f64,
    /// Sample among the `top_k` likeliest tokens, and of those the fewest that make up `top_p`.
    pub top_k: f64,
    pub top_p: f64,
    /// Tokens already written are this much less likely again (1: off).
    pub repetition_penalty: f64,
    /// Same seed, prompt and model: the same text.
    pub seed: f64,
    /// End at the first line break after some text (replies of one line).
    pub stop_at_newline: Option<bool>,
    /// End where any of these is written (left out of the text): a closing quote after `Mia: "`.
    pub stop_at: Option<Vec<String>>,
    /// The reply may not start the way any of these does (their first token is barred).
    pub avoid_start: Option<Vec<String>>,
    /// Exactly this many sentences of plain speech (see `generate.ts`).
    pub sentences: Option<f64>,
}

/// A file: its name under the model's `url`, size in bytes (progress bars) and SHA-256 if known
/// (checked on download). A name ending in `z` is gzipped: the size is the download's, the
/// SHA-256 the unpacked file's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelFile(pub &'static str, pub u64, pub Option<&'static str>);

#[derive(Clone, Debug, PartialEq)]
pub struct ModelSpec {
    pub id: &'static str,
    /// Shown in settings.
    pub label: &'static str,
    /// A line about it for settings.
    pub about: &'static str,
    /// Changes when any file does: older device-test results are dropped.
    pub version: &'static str,
    /// Where its files are: a folder under the app's base URL.
    pub url: &'static str,
    pub tokenizer: ModelFile,
    pub tokenizer_config: ModelFile,
    /// The 4-bit graph, and its weights file if they're outside it.
    pub graph: ModelFile,
    pub data: Option<ModelFile>,
    /// Positions it can read: a prompt and its reply together (its rotary tables' rows).
    pub positions: u32,
    pub chat: ChatFormat,
    /// Tokens that end a reply.
    pub stop: &'static [&'static str],
    pub defaults: GenParams,
    pub licence: &'static str,
}

const DEFAULTS: GenParams = GenParams {
    max_tokens: 32.0,
    temperature: 0.7,
    top_k: 40.0,
    top_p: 0.9,
    repetition_penalty: 1.15,
    seed: 1.0,
    stop_at_newline: Some(true),
    stop_at: None,
    avoid_start: None,
    sentences: None,
};

pub const MODEL: ModelSpec = ModelSpec {
    id: "lfm2.5-350m",
    label: "LFM2.5 350M",
    about: "Liquid AI. Fast, and good at keeping to the moment.",
    version: "lfm2.5-350m@7dd4999-slim",
    url: "llm/lfm2.5-350m/",
    tokenizer: ModelFile(
        "tokenizer.json",
        3_297_793,
        Some("29d43b4be8e8a896fefd7cd836ca6d6b4eedd249f823866ce0453b368e646f49"),
    ),
    tokenizer_config: ModelFile(
        "tokenizer_config.json",
        3_825,
        Some("e70cd070c2696bf1b0f1ad303c34502753670cca6f844637821cb1c37e6bea8d"),
    ),
    graph: ModelFile(
        "model_q4.onnx",
        183_345,
        Some("e17d03a87346295631d71358fd98abad930172bbf52819a26c34ca4d1dc4d04c"),
    ),
    data: Some(ModelFile(
        "model_q4.onnx_dataz",
        195_523_654,
        Some("3b7570c237498b56b6276ceae327a11dd7f3e96dee8a4eaa3dad27548ee6a9de"),
    )),
    positions: 4096,
    chat: ChatFormat {
        bos: "<|startoftext|>",
    },
    stop: &["<|im_end|>", "<|endoftext|>"],
    defaults: DEFAULTS,
    licence: "LFM Open License v1.0",
};

/// Download size in MB: tokenizer, graph and weights (the runtime not included).
pub fn download_mb(spec: &ModelSpec) -> f64 {
    let mut files = vec![spec.tokenizer, spec.tokenizer_config, spec.graph];
    files.extend(spec.data);
    files.iter().fold(0.0, |n, f| n + f.1 as f64) / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(role: ChatRole, c: &str) -> ChatMessage {
        ChatMessage {
            role,
            content: c.to_string(),
        }
    }

    #[test]
    fn parts_split_at_last_user_message() {
        let msgs = [m(ChatRole::System, "S"), m(ChatRole::User, "U")];
        let f = MODEL.chat;
        let p = format_chat(&f, &msgs, "Mia: \"", "");
        assert_eq!(
            p.parts,
            vec![
                "<|startoftext|><|im_start|>system\nS<|im_end|>\n".to_string(),
                "<|im_start|>user\nU<|im_end|>\n<|im_start|>assistant\nMia: \"".to_string(),
            ]
        );
        let p = format_chat(&f, &msgs, "", "L");
        assert_eq!(p.parts.len(), 3);
        assert_eq!(p.parts[1], "<|im_start|>user\nL");
        assert_eq!(p.parts[2], "U<|im_end|>\n<|im_start|>assistant\n");
    }

    #[test]
    fn empty_parts_dropped_but_last() {
        let p = format_chat(&ChatFormat { bos: "" }, &[m(ChatRole::User, "U")], "", "");
        assert_eq!(p.parts.len(), 1);
        assert!((download_mb(&MODEL) - 199.008617).abs() < 1e-9);
    }

    #[test]
    fn golden_from_ts() {
        // bun -e formatChat({bos:"B"}, [system S, user ex, assistant a, user U, assistant x], "R", "L")
        let msgs = [
            m(ChatRole::System, "S"),
            m(ChatRole::User, "ex"),
            m(ChatRole::Assistant, "a"),
            m(ChatRole::User, "U"),
            m(ChatRole::Assistant, "x"),
        ];
        let p = format_chat(&ChatFormat { bos: "B" }, &msgs, "R", "L");
        assert_eq!(
            p.parts,
            [
                "B<|im_start|>system\nS<|im_end|>\n<|im_start|>user\nex<|im_end|>\n<|im_start|>assistant\na<|im_end|>\n",
                "<|im_start|>user\nL",
                "U<|im_end|>\n<|im_start|>assistant\nx<|im_end|>\n<|im_start|>assistant\nR",
            ]
        );
    }
}
