#!/usr/bin/env bun
/**
 * ML-01's oracle (a dev tool, never shipped, not client code): today's runtime (ONNX Runtime, CPU, through
 * `tools/llm/engine.mjs`) writes what the spike is checked and timed against, into `fixtures.json` beside it:
 * - `greedy`: a short prompt's ids, the 24 ids today's runtime writes greedily (no penalty), and the first step's
 *   top logits;
 * - `long`: the bench's decode prompt (`web/src/llm/bench.ts` LONG) as ids;
 * - `lines`: the bench's five game asks (`gameAsks`) as token ids per part (shared, lead, moment).
 * The tokenizer is today's (`@huggingface/tokenizers`); ML-03 brings our own. Run: `bun crates/client/ml/src/spike/oracle.mjs`.
 */
import { writeFileSync, readFileSync } from 'node:fs';
const engineUrl = new URL('../../../../../tools/llm/engine.mjs', import.meta.url);
const { engine, formatChat, generate, SPEC, tokenizer } = await import(engineUrl.href);
const web = new URL('../../../../../web/', import.meta.url);
const P = await import(new URL('src/talk/prompt.ts', web).href);
const text = JSON.parse(readFileSync(new URL('public/content/talk/en.json', web), 'utf8'));
const ids = (s) => tokenizer.encode(s, { add_special_tokens: false }).ids;

const e = await engine(4);
const short = formatChat(SPEC.chat, [{ role: 'user', content: 'Write one sentence about a cat in a garden.' }]);
const g = await generate(e, short, { maxTokens: 24, temperature: 0, topK: 40, topP: 0.9, repetitionPenalty: 1, seed: 1, stopAtNewline: false, stopAt: [] }, () => false, false);

// The first step's logits, as the session gives them.
const prompt = ids(short.parts.join(''));
const feeds = {};
for (const name of e.session.inputNames) {
  if (name === 'input_ids') feeds[name] = new e.ort.Tensor('int64', BigInt64Array.from(prompt.map(BigInt)), [1, prompt.length]);
  else if (name === 'attention_mask') feeds[name] = new e.ort.Tensor('int64', new BigInt64Array(prompt.length).fill(1n), [1, prompt.length]);
  else if (name === 'position_ids') feeds[name] = new e.ort.Tensor('int64', BigInt64Array.from(prompt.map((_, i) => BigInt(i))), [1, prompt.length]);
  else if (name === 'num_logits_to_keep') feeds[name] = new e.ort.Tensor('int64', BigInt64Array.from([1n]), []);
  else if (name.startsWith('past_conv')) feeds[name] = new e.ort.Tensor('float32', new Float32Array(1024 * 3), [1, 1024, 3]);
  else feeds[name] = new e.ort.Tensor('float32', new Float32Array(0), [1, 8, 0, 64]);
}
const out = await e.session.run(feeds);
const logits = Array.from(out.logits.data.slice(-65536));
const top = logits.map((v, i) => [v, i]).sort((a, b) => b[0] - a[0]).slice(0, 8).map(([v, i]) => ({ id: i, logit: v }));

const LONG = [
  { role: 'system', content: 'You write detailed, vivid diary entries in plain English, without headings or lists.' },
  { role: 'user', content: 'Write a long diary entry about a busy day working as a line cook. Write at least ten sentences, one after another, and do not stop early.' },
];
const persona = { first: 'Mia', person: text.people.youngAdult?.female ?? 'a young woman', job: 'Line cook (Culinary)', personality: [text.traits.cheerful, text.traits.foodie].filter(Boolean) };
const base = { when: 'Tuesday evening', place: 'at home, in the kitchen', feeling: ['happy'], mind: [], nearby: ['fridge', 'dining table'] };
const moments = [
  [{}, { kind: 'use', action: 'cook a meal (stove)' }],
  [{ place: 'in the garden', partner: { name: 'Tom', relation: 'good friend' } }, { kind: 'social', social: 'chat', phase: 'start', other: 'Tom' }],
  [{ partner: { name: 'Tom', relation: 'friend' } }, { kind: 'social', social: 'joke', phase: 'good', other: 'Tom' }],
  [{ feeling: ['tired'] }, { kind: 'thought', thought: 'skipped', subject: 'work out' }],
  [{ place: 'at home, in the living room' }, { kind: 'emotion', emotion: 'inspired' }],
];
const lines = moments.map(([s, ev], i) => {
  const b = P.buildMessages(text, persona, { ...base, ...s }, ev, [], i + 1);
  return { sentences: i + 1, parts: formatChat(SPEC.chat, b.messages, b.reply, b.lead).parts.map(ids) };
});
const stops = SPEC.stop.map((t) => tokenizer.token_to_id(t));
writeFileSync(new URL('fixtures.json', import.meta.url), JSON.stringify({
  greedy: { prompt, ids: g.ids, text: g.text, top },
  long: ids(formatChat(SPEC.chat, LONG).parts.join('')),
  lines,
  stops,
  quote: ids('"'),
}));
console.log('oracle:', g.text, top.slice(0, 3), lines.map((l) => l.parts.map((p) => p.length)));
