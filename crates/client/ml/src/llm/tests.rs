//! The language model's checks: the tokenizer against the `tokenizers` crate on the prompt corpus.

use super::tokenizer::Tokenizer;
use client_base::testing::public_file;
use client_media::llm_chat::LlmTokenizer;
use std::path::PathBuf;

fn model_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../web/public/llm/lfm2.5-350m")
}

/// Ours (from `tokenizer.lltk`) and the oracle (from `tokenizer.json`), or None (said so) without the files.
fn tokenizers() -> Option<(Tokenizer, tokenizers::Tokenizer)> {
    let dir = model_dir();
    let (Ok(table), Ok(_)) = (
        std::fs::read(dir.join("tokenizer.lltk")),
        std::fs::metadata(dir.join("tokenizer.json")),
    ) else {
        eprintln!(
            "skipped: no tokenizer.lltk / tokenizer.json (cargo fetch-llm, cargo ml-pack tokenizer)"
        );
        return None;
    };
    Some((
        Tokenizer::from_table(&table).unwrap(),
        tokenizers::Tokenizer::from_file(dir.join("tokenizer.json")).unwrap(),
    ))
}

/// Every string in `v`.
fn strings(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::String(s) => out.push(s.clone()),
        serde_json::Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        serde_json::Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// The prompt corpus: the check's prompts (`check_prompts`), every text of the talk content, and edge cases of the
/// split (contractions, numbers, spaces before line breaks, other scripts, emoji, added tokens inside words).
fn corpus() -> Vec<String> {
    let mut out: Vec<String> = super::check::asks()
        .into_iter()
        .flat_map(|a| a.parts)
        .collect();
    let en: serde_json::Value = serde_json::from_str(&public_file("content/talk/en.json")).unwrap();
    strings(&en, &mut out);
    out.extend(
        [
            "",
            " ",
            "  \n\n  x",
            "a  b   c\t\td \r\n\r\ne",
            "trailing   ",
            "I'm, you're, they've, he'll, she'd, it's, can't, DON'T, I'M, O'Neil 'Re",
            "12345 1,000,000 3.14159 ½ ² ٣٤٥",
            "Ünïcödé façade naïve — “quoted” ‘single’ … ellipsis",
            "日本語のテキスト 中文 한국어 Ελληνικά русский עברית العربية",
            "emoji 😀👍🏽 🇩🇪 ✨ mixed😀text",
            "<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\nMia: \"",
            "x<|im_end|>y<|startoftext|><|im_start|>",
            "tab\there\u{a0}nbsp\u{2003}em\u{3000}ideographic",
            "?!?! ... -- ;; ::\n\n\n",
            "Mia: \"Hello there.\" Tom: \"Hi!\"\n",
            "ſtop 'ſ 'S",
        ]
        .map(String::from),
    );
    out
}

#[test]
fn tokenizer_equals_the_tokenizers_crate_on_the_prompt_corpus() {
    let Some((ours, oracle)) = tokenizers() else {
        return;
    };
    let corpus = corpus();
    let mut tokens = 0;
    for text in &corpus {
        for special in [false, true] {
            let want = oracle.encode(text.as_str(), special).unwrap();
            let got = ours.encode(text, special);
            assert_eq!(
                got,
                want.get_ids(),
                "{text:?} (add_special_tokens {special})"
            );
            tokens += got.len();
            for skip in [false, true] {
                assert_eq!(
                    ours.decode(&got, skip),
                    oracle.decode(&got, skip).unwrap(),
                    "decode {text:?} (skip_special_tokens {skip})"
                );
            }
        }
    }
    // Every id alone (single tokens' text: the plain-speech rules read them).
    let ids: Vec<u32> = (0..ours.ids() as u32).collect();
    for id in ids {
        assert_eq!(
            ours.decode(&[id], true),
            oracle.decode(&[id], true).unwrap(),
            "id {id}"
        );
    }
    eprintln!(
        "tokenizer: {} texts, {tokens} tokens, as the oracle",
        corpus.len()
    );
}

#[test]
fn the_bench_prompts_match_the_reference_ids() {
    // `fixtures.json` holds the reference tokenizer's ids (`@huggingface/tokenizers` in Bun) of the bench's prompts.
    let Some((ours, _)) = tokenizers() else {
        return;
    };
    let fx = crate::spike::FIXTURES;
    let long: Vec<u32> = crate::spike::fixture_ids_in(fx, "long")
        .iter()
        .map(|&x| x as u32)
        .collect();
    assert_eq!(
        ours.encode(&crate::spike::long_prompt().concat(), false),
        long
    );
    let at = fx.find("\"lines\":[").unwrap();
    let want: Vec<&str> = fx[at..].split("\"parts\":").skip(1).collect();
    let asks = crate::spike::game_asks(&super::check::talk());
    assert_eq!(asks.len(), want.len());
    for ((parts, _), t) in asks.iter().zip(want) {
        let ids: Vec<Vec<u32>> = t[1..t.find("]]").unwrap()]
            .split("],[")
            .map(|p| {
                p.trim_matches(['[', ']'])
                    .split(',')
                    .map(|x| x.parse().unwrap())
                    .collect()
            })
            .collect();
        let ours: Vec<Vec<u32>> = parts.iter().map(|p| ours.encode(p, false)).collect();
        assert_eq!(ours, ids);
    }
}

// ---- the model on the GPU -----------------------------------------------------------------------------------------

use super::generate::{Engine, GenResult, Stop};
use super::gpu::{GpuLlm, Keep, Sample};
use crate::spike::pack::Pack;
use crate::spike::tests::{clock, device, pack};
use client_media::llm_chat::{GenParams, MODEL};
use client_media::llm_sample::sentences_in;
use client_media::talk_clean::{CleanOptions, clean_line};

fn model(p: &Pack) -> Option<GpuLlm> {
    let Some((d, q, _)) = device() else {
        eprintln!("skipped: no GPU");
        return None;
    };
    let m = pollster::block_on(GpuLlm::new(d, q, &p.header, 1024)).unwrap();
    for t in &p.header.tensors {
        m.upload(&t.name, 0, p.u8(&t.name).unwrap());
    }
    Some(m)
}

fn engine(p: &Pack, max_prefixes: usize) -> Option<Engine> {
    let mut m = model(p)?;
    m.max_prefixes = max_prefixes;
    let (t, _) = tokenizers()?;
    Some(Engine::new(m, t, MODEL.stop))
}

/// `n` tokens written after `prompt` (its first `from` in place), the state kept at `keep`.
fn write(
    m: &mut GpuLlm,
    prompt: &[u32],
    from: usize,
    keep: &[Keep],
    s: &Sample,
    n: usize,
) -> Vec<u32> {
    m.begin(prompt, from, s).unwrap();
    m.read_prompt(keep);
    let mut out = vec![];
    while out.len() < n {
        out.extend(pollster::block_on(m.chain()).unwrap().ids);
    }
    out.truncate(n);
    out
}

fn greedy() -> Sample {
    Sample {
        penalty: 1.0,
        top_k: 40,
        top_p: 0.9,
        seed: 1,
        ..Sample::default()
    }
}

#[test]
fn gpu_writes_what_the_reference_runtime_writes() {
    let Some(p) = pack() else { return };
    let Some(mut m) = model(&p) else { return };
    let fx = crate::spike::FIXTURES;
    let g = &fx[fx.find("\"greedy\"").unwrap()..];
    let prompt: Vec<u32> = crate::spike::fixture_ids_in(g, "prompt")
        .iter()
        .map(|&x| x as u32)
        .collect();
    let want: Vec<u32> = crate::spike::fixture_ids_in(g, "ids")
        .iter()
        .map(|&x| x as u32)
        .collect();
    assert_eq!(write(&mut m, &prompt, 0, &[], &greedy(), want.len()), want);
    // Kept after 10 tokens: read back, the rest read, the same written.
    let keep = [Keep {
        end: 10,
        key: "ten".into(),
        parent: None,
    }];
    assert_eq!(
        write(&mut m, &prompt, 0, &keep, &greedy(), want.len()),
        want
    );
    // Another prompt overwrites the cache's rows; the kept prefix brings them back.
    write(
        &mut m,
        &[
            1, 6, 6423, 708, 9041, 9041, 9041, 9041, 9041, 9041, 9041, 9041, 708,
        ],
        0,
        &[],
        &greedy(),
        8,
    );
    assert_eq!(m.cached("ten"), Some(10));
    assert_eq!(write(&mut m, &prompt, 10, &[], &greedy(), want.len()), want);
    // Sampled: a seed writes the same twice, another seed something else.
    let s = |seed| Sample {
        temperature: 0.7,
        top_k: 40,
        top_p: 0.9,
        penalty: 1.15,
        seed,
        ..Sample::default()
    };
    let x1 = write(&mut m, &prompt, 0, &[], &s(5), 24);
    let x2 = write(&mut m, &prompt, 0, &[], &s(5), 24);
    let x3 = write(&mut m, &prompt, 0, &[], &s(6), 24);
    assert_eq!(x1, x2);
    assert_ne!(x1, x3);
}

#[test]
fn kept_prefixes_come_back_after_others() {
    // Two residents on one shared part: each one's persona comes back after the other's was read: the
    // cache keeps both; the oldest goes first past `max_prefixes`, a prefix after those that extend it.
    let Some(p) = pack() else { return };
    let Some(mut e) = engine(&p, 3) else { return };
    let now = clock();
    let never = || false;
    let asks = super::check::asks();
    let gp = GenParams {
        max_tokens: 8.0,
        temperature: 0.0,
        ..MODEL.defaults.clone()
    };
    let run = |e: &mut Engine, i: usize| {
        pollster::block_on(e.generate(&asks[i].parts, &gp, &never, true, &now)).unwrap()
    };
    let mia = run(&mut e, 0);
    let otto = run(&mut e, 2);
    let mia2 = run(&mut e, 0);
    let otto2 = run(&mut e, 2);
    let shared_and_persona = |i: usize| {
        e.tokenizer
            .encode(&asks[i].parts[..2].concat(), false)
            .len()
    };
    assert_eq!(
        (mia.cached_tokens, mia2.cached_tokens),
        (0, shared_and_persona(0))
    );
    assert_eq!(otto2.cached_tokens, shared_and_persona(2));
    assert!(otto.cached_tokens > 0 && otto.cached_tokens < otto2.cached_tokens);
    assert_eq!((mia.ids.clone(), otto.ids.clone()), (mia2.ids, otto2.ids));
    // A third resident: three kept (shared, Otto, Lily), Mia's persona dropped.
    run(&mut e, 4);
    assert_eq!(e.gpu.cached_keys(), 3);
    let mia3 = run(&mut e, 0);
    assert_eq!(
        mia3.cached_tokens,
        e.tokenizer.encode(&asks[0].parts[0], false).len()
    );
    assert_eq!(mia3.ids, mia.ids);
}

/// `check:llm` (`tools/llm/check.mjs`) as a cargo test, with the same moments, budgets, rules and golden lines.
#[test]
fn check_llm() {
    let Some(p) = pack() else { return };
    let Some(mut e1) = engine(&p, 4) else { return };
    let talk = super::check::talk();
    let now = clock();
    let never = || false;
    let asks = super::check::asks();
    // Prompts: within their budgets, in three parts; the persona in the second, everyone sharing the first.
    const BUDGET: [usize; 3] = [380, 80, 160];
    let tokens: Vec<Vec<usize>> = asks
        .iter()
        .map(|a| {
            a.parts
                .iter()
                .map(|p| e1.tokenizer.encode(p, false).len())
                .collect()
        })
        .collect();
    for (a, t) in asks.iter().zip(&tokens) {
        assert_eq!(a.parts.len(), 3, "prompt for {} {}", a.who, a.kind);
        assert!(
            t.iter().zip(BUDGET).all(|(n, b)| *n <= b),
            "prompt for {} {}: {t:?} tokens, over {BUDGET:?}",
            a.who,
            a.kind
        );
        assert!(
            !a.parts[0].contains(a.who) && a.parts[1].contains(a.who),
            "the persona must be in the second part"
        );
        assert_eq!(
            a.parts[0], asks[0].parts[0],
            "every resident must share the first part"
        );
    }
    assert_eq!(
        asks[0].parts[1], asks[1].parts[1],
        "two lines of the same resident must share the persona part"
    );

    let greedy = |sentences: Option<usize>| GenParams {
        max_tokens: 160.0,
        temperature: 0.0,
        top_k: 1.0,
        top_p: 1.0,
        repetition_penalty: 1.15,
        seed: 1.0,
        stop_at_newline: Some(true),
        stop_at: Some(vec!["\"".into()]),
        avoid_start: None,
        sentences: sentences.map(|n| n as f64),
    };
    const GOLDEN: [&str; 6] = [
        "Cookin' level 5, a kitchen full of food and laughter.",
        "Hey Tom, you’re not the first to mention your lunch order. I’ve got a fresh salad ready.",
        "You're not from around here. What's your story? I've got a long day ahead.",
        "Late for the job. The rain was early, and I didn't want to wait. My hands were shaking. Maybe tomorrow's weather is different.",
        "Roses are red, and I love them. The swing set is perfect for a morning run. My garden feels alive with blooming flowers. A rose bush looks like it could use some extra water. Water the roses!",
        "I can't believe I did it again. The plants are so vibrant, they just burst into bloom. My heart feels lighter.",
    ];
    let gen_ = |e: &mut Engine, parts: &[String], p: &GenParams, cache: bool| -> GenResult {
        pollster::block_on(e.generate(parts, p, &never, cache, &now)).unwrap()
    };
    let mut first: Vec<GenResult> = vec![];
    for (i, a) in asks.iter().enumerate() {
        let r = gen_(&mut e1, &a.parts, &greedy(Some(a.sentences)), true);
        assert!(!r.non_finite, "logits that aren't numbers for {}", a.who);
        // A resident's first line reads their persona; the rules and worked examples come from the cache.
        let first_of_theirs = asks.iter().position(|x| x.who == a.who) == Some(i);
        let expected = if first_of_theirs {
            if i == 0 { 0 } else { tokens[i][0] }
        } else {
            tokens[i][0] + tokens[i][1]
        };
        assert_eq!(
            r.cached_tokens, expected,
            "{} {}: tokens from the cache",
            a.who, a.kind
        );
        first.push(r);
    }
    // The same in the same session (state from the cache), read in one go, and in a fresh session.
    for (i, a) in asks[..2].iter().enumerate() {
        let again = gen_(&mut e1, &a.parts, &greedy(Some(a.sentences)), true);
        assert!(
            again.cached_tokens > 0,
            "the second reply to the same persona should reuse the cached state"
        );
        assert_eq!(again.text, first[i].text, "same session, different reply");
        let whole = gen_(&mut e1, &a.parts, &greedy(None), false);
        assert!(
            !whole.non_finite && !whole.ids.is_empty(),
            "read in one go, no reply for {}",
            a.who
        );
    }
    drop(e1.gpu);
    let mut e2 = engine(&p, 4).unwrap();
    for (i, a) in asks[..2].iter().enumerate() {
        let fresh = gen_(&mut e2, &a.parts, &greedy(Some(a.sentences)), true);
        assert_eq!(fresh.text, first[i].text, "fresh session, different reply");
    }
    let lines: Vec<Option<String>> = first
        .iter()
        .zip(&asks)
        .map(|(r, a)| {
            let o = CleanOptions {
                me: "Mia".into(),
                names: a.other.iter().map(|s| s.to_string()).collect(),
                blocklist: talk.blocklist.clone(),
                ..CleanOptions::default()
            };
            clean_line(&r.text, &o)
        })
        .collect();
    for (i, r) in first.iter().enumerate() {
        eprintln!(
            "raw {i} ({}, {} tokens): {:?}",
            r.stop.as_str(),
            r.ids.len(),
            r.text
        );
    }
    let golden: Vec<Option<String>> = GOLDEN.iter().map(|s| Some(s.to_string())).collect();
    assert_eq!(lines, golden, "replies changed");
    for (l, a) in lines.iter().zip(&asks) {
        if let Some(l) = l {
            assert_eq!(
                sentences_in(l),
                a.sentences,
                "{} was asked for {} sentences: {l}",
                a.who,
                a.sentences
            );
        }
    }
    assert!(
        lines.iter().flatten().count() >= lines.len().div_ceil(2),
        "most greedy replies should pass cleanLine"
    );
    // Sampling: different seeds, different lines (most of the time).
    let mut sampled = std::collections::HashSet::new();
    for seed in 1..=3 {
        let p = GenParams {
            temperature: 0.7,
            top_k: 40.0,
            top_p: 0.9,
            seed: seed as f64,
            ..greedy(None)
        };
        sampled.insert(gen_(&mut e2, &asks[1].parts, &p, true).text);
    }
    assert!(
        sampled.len() >= 2,
        "three seeds wrote the same line: {sampled:?}"
    );
    let n = first.len() as f64;
    let avg = |f: &dyn Fn(&GenResult) -> f64| first.iter().map(f).sum::<f64>() / n;
    eprintln!(
        "llm check passed: {} prompts (≤ {:?} tokens), the GPU: prompt {:.0} ms (nothing cached: {:.0} ms; a new resident: {:.0} ms), {:.1} tokens/s, {:.0} ms per line",
        asks.len(),
        (0..3)
            .map(|k| tokens.iter().map(|t| t[k]).max().unwrap())
            .collect::<Vec<_>>(),
        avg(&|r| r.prefill_ms),
        first[0].prefill_ms,
        first[2].prefill_ms,
        avg(&|r| r.ids.len() as f64) / (avg(&|r| r.decode_ms) / 1000.0),
        avg(&|r| r.prefill_ms + r.decode_ms)
    );
    for (l, a) in lines.iter().zip(&asks) {
        eprintln!("  {} {} ({} asked): {l:?}", a.who, a.kind, a.sentences);
    }
    let _ = Stop::Eos;
}

/// `cargo test -p client-ml --release -- --ignored --nocapture bench_llm_native`: decode speed by sampler settings,
/// the bench's lines, the kernel profile.
#[test]
#[ignore]
fn bench_llm_native() {
    let Some(p) = pack() else { return };
    let Some(mut e) = engine(&p, 8) else { return };
    let now = clock();
    let never = || false;
    let long = crate::spike::long_prompt();
    let base = GenParams {
        max_tokens: 96.0,
        temperature: 0.0,
        stop_at_newline: Some(false),
        stop_at: Some(vec![]),
        ..MODEL.defaults.clone()
    };
    for (name, p) in [
        (
            "greedy, no penalty",
            GenParams {
                repetition_penalty: 1.0,
                ..base.clone()
            },
        ),
        ("greedy, penalty 1.15", base.clone()),
        (
            "sampled 0.7 top-k 40",
            GenParams {
                temperature: 0.7,
                ..base.clone()
            },
        ),
        (
            "greedy, 3 sentences",
            GenParams {
                sentences: Some(30.0),
                ..base.clone()
            },
        ),
    ] {
        let mut speeds = vec![];
        for _ in 0..3 {
            let r = pollster::block_on(e.generate(&long, &p, &never, true, &now)).unwrap();
            speeds.push(r.decode_tokens as f64 / r.decode_ms * 1000.0);
        }
        println!("decode, {name}: {speeds:.1?} tok/s");
    }
    let talk = super::check::talk();
    for (i, (parts, n)) in crate::spike::game_asks(&talk).iter().enumerate() {
        let gp = GenParams {
            temperature: 0.0,
            max_tokens: 160.0,
            stop_at: Some(vec!["\"".into()]),
            sentences: Some(*n as f64),
            ..MODEL.defaults.clone()
        };
        let t = now();
        let r = pollster::block_on(e.generate(parts, &gp, &never, true, &now)).unwrap();
        println!(
            "line {}: {:.1} ms, prompt {} ({} cached) {:.1} ms, {} tokens {:.1} ms, wasted {}: {}",
            i + 1,
            now() - t,
            r.prompt_tokens,
            r.cached_tokens,
            r.prefill_ms,
            r.ids.len(),
            r.decode_ms,
            r.wasted,
            r.text
        );
    }
    let mut sum: std::collections::BTreeMap<String, (usize, f64)> = Default::default();
    for (k, n, ms) in e.gpu.profile(50, &now) {
        let s = sum.entry(format!("{k} ({n} groups)")).or_default();
        s.0 += 1;
        s.1 += ms;
    }
    for (k, (n, ms)) in &sum {
        println!("  {k}: {n} a step, {:.1} us each", ms * 1000.0 / *n as f64);
    }
    let names = [
        "embed",
        "advance",
        "prep norm",
        "prep",
        "prep ffn",
        "gemm in",
        "gemm qkv",
        "gemm add",
        "gemm gate-up",
        "gemm down",
        "conv",
        "rope",
        "attend",
    ];
    let mut sum: std::collections::BTreeMap<&str, (usize, f64)> = Default::default();
    for (k, ms) in e.gpu.profile_prefill(20, &now) {
        let s = sum.entry(names[k]).or_default();
        s.0 += 1;
        s.1 += ms;
    }
    let total: f64 = sum.values().map(|v| v.1).sum();
    for (k, (n, ms)) in &sum {
        println!(
            "  prefill {k}: {n} a chunk, {:.1} us each, {:.2} ms a chunk",
            ms * 1000.0 / *n as f64,
            ms
        );
    }
    println!(
        "  prefill: {total:.2} ms a chunk of {} tokens",
        super::prefill::TP
    );
}
