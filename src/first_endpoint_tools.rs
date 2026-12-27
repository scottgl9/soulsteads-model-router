//! A local model may advertise function calls without actually producing one.
//! This sample has no side effects. No returned tool request is ever executed.
use serde_json::{Value, json};
use std::time::Duration;

pub(super) fn sample(model: &str, budget: u32) -> Value {
    json!({
        "model":model,
        "messages":[{"role":"user","content":"Call ping"}],
        "max_completion_tokens":budget,
        "tools":[{"type":"function","function":{
            "name":"ping","description":"Ping","parameters":{"type":"object","properties":{}}
        }}],
        "tool_choice":"required"
    })
}

pub(super) fn called_ping(reply: &Value) -> bool {
    reply
        .pointer("/choices/0/message/tool_calls")
        .and_then(Value::as_array)
        .is_some_and(|calls| {
            matches!(calls.as_slice(), [call]
                if call["type"] == "function"
                && call["id"].as_str().is_some_and(|id| !id.trim().is_empty() && id.len() <= 128)
                && call["function"]["name"] == "ping"
                && call["function"]["arguments"].as_str()
                    .and_then(|args| serde_json::from_str::<Value>(args).ok())
                    .is_some_and(|args| args == json!({})))
        })
}

// An informational probe can report partial evidence. Creating a route also
// requires the expected model, an ordinary envelope and a complete choice.
fn valid(reply: &Value, model: &str) -> bool {
    reply["model"] == model
        && crate::upstream::valid_chat(reply, model)
        && reply["choices"]
            .as_array()
            .is_some_and(|choices| choices.len() == 1)
        && reply["choices"][0]["finish_reason"] == "tool_calls"
        && called_ping(reply)
}

pub(super) async fn check(client: &reqwest::Client, base_url: &str, model: &str) -> bool {
    let Ok(response) = client
        .post(format!("{base_url}/chat/completions"))
        .timeout(Duration::from_secs(12))
        .json(&sample(model, 256))
        .send()
        .await
    else {
        return false;
    };
    response.status().is_success()
        && crate::first_endpoint::bounded_json(response, 64 * 1024)
            .await
            .ok()
            .flatten()
            .is_some_and(|reply| valid(&reply, model))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_accepts_only_the_expected_complete_call() {
        let good = json!({
            "id":"chatcmpl-1","model":"exact-model","object":"chat.completion",
            "choices":[{"index":0,"finish_reason":"tool_calls",
                "message":{"role":"assistant","content":null,"tool_calls":[
                    {"type":"function","id":"one","function":{"name":"ping","arguments":"{}"}}
                ]}}]
        });
        assert!(valid(&good, "exact-model"));
        assert!(!valid(&good, "other-model"));
        for (path, value) in [
            ("/model", Value::Null),
            ("/choices/0/finish_reason", json!("length")),
            ("/choices/0/message/tool_calls/0/id", json!(" ")),
            (
                "/choices/0/message/tool_calls/0/function/name",
                json!("other"),
            ),
            (
                "/choices/0/message/tool_calls/0/function/arguments",
                json!("{\"extra\":true}"),
            ),
            (
                "/choices/0/message/tool_calls/0/function/arguments",
                json!("invalid"),
            ),
        ] {
            let mut wrong = good.clone();
            *wrong.pointer_mut(path).unwrap() = value;
            assert!(!valid(&wrong, "exact-model"));
        }
    }
}
