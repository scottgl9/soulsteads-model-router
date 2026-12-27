//! Request-local output monitoring. Keep only hashes and fixed-size partial-word
//! state; never retain raw output or combine words from separate channels.
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};

const MAX_STREAMS: usize = 64;
const MAX_SHINGLES: usize = 4096;
// Six one-in-four samples correspond to roughly 31 consecutive words.
const LOOP_SHINGLES: usize = 6;
const SHINGLE_SAMPLE: u64 = 4;
// Batch in logical word order rather than per transport chunk. Flush the
// remaining hashes at part completion so short outputs are also counted.
const SAMPLE_BATCH: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Channel {
    Text,
    Reasoning,
    ReasoningSummary,
    Refusal,
}

// Choice (Chat) or item and part (Responses), then the kind of text.
type StreamKey = (u64, u64, Channel);

#[derive(Default)]
struct Word {
    live: Option<DefaultHasher>,
    before_suffix: Option<DefaultHasher>,
}

impl Word {
    fn push(&mut self, c: char) {
        if c.is_alphanumeric() {
            self.before_suffix = None;
            let hash = self.live.get_or_insert_with(DefaultHasher::new);
            for normalized in c.to_lowercase() {
                normalized.hash(hash);
            }
        } else if let Some(hash) = &mut self.live {
            // Punctuation is part of a word only if another alphanumeric
            // character follows it before whitespace or end of stream.
            if self.before_suffix.is_none() {
                self.before_suffix = Some(hash.clone());
            }
            for normalized in c.to_lowercase() {
                normalized.hash(hash);
            }
        }
    }

    fn finish(&mut self) -> Option<u64> {
        let live = self.live.take();
        self.before_suffix.take().or(live).map(|hash| hash.finish())
    }
}

#[derive(Default)]
struct Stream {
    words: WordStream,
    shared: HashSet<u64>,
    samples: Vec<u64>,
}

#[derive(Default)]
struct WordStream {
    word: Word,
    tail: [u64; 8],
    words_seen: usize,
}

impl WordStream {
    fn feed(&mut self, text: &str, finished: bool, mut on_shingle: impl FnMut(u64)) {
        for c in text.chars() {
            if c.is_whitespace() {
                self.finish_word(&mut on_shingle);
            } else {
                self.word.push(c);
            }
        }
        if finished {
            self.finish_word(&mut on_shingle);
        }
    }

    fn finish_word(&mut self, on_shingle: &mut impl FnMut(u64)) {
        let Some(word) = self.word.finish() else {
            return;
        };
        self.tail[self.words_seen % 8] = word;
        self.words_seen += 1;
        if self.words_seen >= 8 {
            let mut hasher = DefaultHasher::new();
            for offset in 0..8 {
                self.tail[(self.words_seen + offset) % 8].hash(&mut hasher);
            }
            on_shingle(hasher.finish());
        }
    }
}

#[derive(Default)]
pub(super) struct Repetition {
    streams: HashMap<StreamKey, Stream>,
    counts: HashMap<(StreamKey, u64), u8>,
    repeated: bool,
    looped: bool,
    responses_observed: bool,
}

impl Repetition {
    /// Returns only newly detected alerts (repetition within a single stream,
    /// and a longer passage shared by distinct prompts, respectively).
    pub(super) fn observe_chat(
        &mut self,
        value: &Value,
        prompt: Option<u64>,
        streaming: bool,
    ) -> (bool, bool) {
        let was_repeated = self.repeated;
        let was_looped = self.looped;
        if let Some(choices) = value.get("choices").and_then(Value::as_array) {
            for (position, choice) in choices.iter().enumerate() {
                let index = choice["index"].as_u64().unwrap_or(position as u64);
                let field = if streaming { "delta" } else { "message" };
                let finished = !streaming || choice["finish_reason"].is_string();
                if let Some(message) = choice.get(field) {
                    for (channel, text) in [
                        (Channel::Text, message["content"].as_str()),
                        (
                            Channel::Reasoning,
                            message["reasoning_content"]
                                .as_str()
                                .or_else(|| message["reasoning"].as_str()),
                        ),
                        (Channel::Refusal, message["refusal"].as_str()),
                    ] {
                        self.feed(
                            (index, 0, channel),
                            text.unwrap_or_default(),
                            finished,
                            prompt,
                        );
                    }
                }
            }
        }
        (!was_repeated && self.repeated, !was_looped && self.looped)
    }

    pub(super) fn observe_responses_frame(
        &mut self,
        value: &Value,
        prompt: Option<u64>,
    ) -> (bool, bool) {
        // The validated snapshot is authoritative. Mixed-index deltas cannot
        // be merged safely, and a response.done tail is not an output snapshot.
        if matches!(
            value["type"].as_str(),
            Some("response.completed" | "response.incomplete")
        ) {
            self.observe_responses(&value["response"], prompt)
        } else {
            (false, false)
        }
    }

    pub(super) fn observe_responses(&mut self, value: &Value, prompt: Option<u64>) -> (bool, bool) {
        let was_repeated = self.repeated;
        let was_looped = self.looped;
        self.observe_responses_output(&value["output"], prompt);
        (!was_repeated && self.repeated, !was_looped && self.looped)
    }

    fn observe_responses_output(&mut self, output: &Value, prompt: Option<u64>) {
        let Some(output) = output.as_array().filter(|_| !self.responses_observed) else {
            return;
        };
        self.responses_observed = true;
        for (item_index, item) in output.iter().enumerate() {
            let fields: &[_] = match item["type"].as_str() {
                Some("message") => &[
                    ("content", "output_text", Channel::Text, "text"),
                    ("content", "refusal", Channel::Refusal, "refusal"),
                ],
                // The Responses contract validates the summary, not raw
                // reasoning content. Do not treat extension fields as text.
                Some("reasoning") => {
                    &[("summary", "summary_text", Channel::ReasoningSummary, "text")]
                }
                _ => continue,
            };
            for &(field, part_kind, channel, text_field) in fields {
                for (part_index, part) in item[field].as_array().into_iter().flatten().enumerate() {
                    let key = (item_index as u64, part_index as u64, channel);
                    if part["type"].as_str() == Some(part_kind)
                        && let Some(text) = part[text_field].as_str()
                    {
                        self.feed(key, text, true, prompt);
                    }
                }
            }
        }
    }

    fn feed(&mut self, key: StreamKey, text: &str, finished: bool, prompt: Option<u64>) {
        if self.repeated && (self.looped || prompt.is_none()) {
            return;
        }
        if (text.is_empty() || self.streams.len() >= MAX_STREAMS)
            && !self.streams.contains_key(&key)
        {
            return;
        }
        let stream = self.streams.entry(key).or_default();
        let Stream {
            words,
            shared,
            samples,
        } = stream;
        let flush = |shared: &mut HashSet<u64>, samples: &mut Vec<u64>, looped: &mut bool| {
            if let Some(prompt) = prompt.filter(|_| !samples.is_empty() && !*looped) {
                for shingle in crate::realtime_telemetry::observe_shingles(prompt, samples) {
                    shared.insert(shingle);
                    if shared.len() >= LOOP_SHINGLES {
                        *looped = true;
                        break;
                    }
                }
            }
            samples.clear();
        };
        words.feed(text, finished, |shingle| {
            if !self.repeated {
                let count_key = (key, shingle);
                if self.counts.len() >= MAX_SHINGLES && !self.counts.contains_key(&count_key) {
                    self.counts.clear();
                }
                let count = self.counts.entry(count_key).or_default();
                *count += 1;
                self.repeated = *count >= 3;
            }
            if !self.looped && prompt.is_some() && shingle.is_multiple_of(SHINGLE_SAMPLE) {
                // Domain-separate hashes before sending them to the shared window.
                let mut hash = DefaultHasher::new();
                (key.2, shingle).hash(&mut hash);
                samples.push(hash.finish());
                if samples.len() == SAMPLE_BATCH {
                    flush(shared, samples, &mut self.looped);
                }
            }
        });
        if finished {
            flush(shared, samples, &mut self.looped);
        }
    }
}
