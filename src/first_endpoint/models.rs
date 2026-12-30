//! Interpret model discovery metadata and exclude known non-chat endpoints.
use serde_json::{Value, json};
use std::collections::HashSet;

fn non_chat_id(id: &str, openai: bool) -> bool {
    // Local IDs are arbitrary. Use whole name components rather than rejecting
    // words like "image" inside a multimodal chat model's name.
    let lower = id.to_ascii_lowercase();
    if lower.starts_with("baai/bge-")
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| {
                matches!(
                    part,
                    "embed"
                        | "embedding"
                        | "embeddings"
                        | "rerank"
                        | "reranker"
                        | "whisper"
                        | "tts"
                )
            })
    {
        return true;
    }
    // OpenAI lists multiple products together. Retain its chat family allowlist.
    openai
        && (!(id.starts_with("gpt-")
            || id.starts_with("chatgpt-")
            || ["o1", "o3", "o4"].iter().any(|family| {
                id == *family
                    || id
                        .strip_prefix(family)
                        .is_some_and(|suffix| suffix.starts_with('-'))
            }))
            || [
                "image",
                "audio",
                "realtime",
                "transcribe",
                "moderation",
                "instruct",
                "codex",
                "deep-research",
            ]
            .iter()
            .any(|part| lower.contains(part)))
}

// Only exclude on known task names, not absent or unfamiliar metadata.
fn non_chat_task(value: &Value) -> bool {
    value.as_str().is_some_and(|task| {
        matches!(
            task.trim().to_ascii_lowercase().as_str(),
            "embed"
                | "embedding"
                | "embeddings"
                | "feature-extraction"
                | "sentence-similarity"
                | "rerank"
                | "reranker"
                | "classification"
                | "text-classification"
                | "moderation"
                | "audio"
                | "asr"
                | "transcription"
                | "automatic-speech-recognition"
                | "tts"
                | "text-to-speech"
                | "image"
                | "text-to-image"
        )
    })
}

fn advertises_non_chat(item: &Value) -> bool {
    let fields = [
        Some(item),
        item.get("model_info"),
        item.get("metadata"),
        item.get("meta"),
    ];
    fields.into_iter().flatten().any(|fields| {
        let capabilities = fields.get("capabilities");
        ["mode", "task", "pipeline_tag"]
            .into_iter()
            .any(|key| fields.get(key).is_some_and(non_chat_task))
            || capabilities
                .and_then(|c| c.get("chat"))
                .and_then(|v| v.as_bool())
                == Some(false)
            || capabilities
                .and_then(|c| c.as_array())
                .is_some_and(|tasks| !tasks.is_empty() && tasks.iter().all(non_chat_task))
            || fields
                .get("supported_endpoints")
                .and_then(|v| v.as_array())
                .is_some_and(|endpoints| {
                    !endpoints.is_empty()
                        && endpoints.iter().all(|value| {
                            value.as_str().is_some_and(|endpoint| {
                                matches!(
                                    endpoint.trim_start_matches('/').trim_start_matches("v1/"),
                                    "embeddings"
                                        | "responses"
                                        | "completions"
                                        | "rerank"
                                        | "moderations"
                                        | "audio/speech"
                                        | "audio/transcriptions"
                                        | "audio/translations"
                                        | "images/generations"
                                )
                            })
                        })
                })
    })
}

pub(super) fn models_from_json(value: &Value, openai: bool) -> Vec<Value> {
    fn context(item: &Value) -> Option<u64> {
        const KEYS: [&str; 8] = [
            "max_model_len",
            "context_length",
            "context_window",
            "max_context_length",
            "max_context_window",
            "context_limit",
            "n_ctx",
            "num_ctx",
        ];
        for key in KEYS {
            if let Some(v) = item
                .get(key)
                .and_then(|v| v.as_u64())
                .filter(|v| (256..=2_000_000).contains(v))
            {
                return Some(v);
            }
        }
        for nested in ["meta", "metadata", "details", "parameters"] {
            if let Some(v) = item.get(nested).and_then(context) {
                return Some(v);
            }
        }
        None
    }
    let mut models: Vec<Value> = value
        .get("data")
        .and_then(|v| v.as_array())
        .map(|items| {
            // Conflicting duplicate descriptions are not evidence for chat.
            let non_chat: HashSet<&str> = items
                .iter()
                .filter_map(|item| {
                    let id = item.get("id")?.as_str()?;
                    (non_chat_id(id, openai) || advertises_non_chat(item)).then_some(id)
                })
                .collect();
            items
                .iter()
                .filter_map(|item| {
                    let id = item.get("id").and_then(|v| v.as_str())?;
                    if id.is_empty()
                        || id.len() > 128
                        || id.trim() != id
                        || id.chars().any(char::is_control)
                        || non_chat.contains(id)
                    {
                        return None;
                    }
                    Some(json!({"id": id, "context_limit": context(item)}))
                })
                .collect()
        })
        .unwrap_or_default();
    models.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    models.dedup_by(|a, b| a["id"] == b["id"]);
    models.truncate(200);
    models
}
