use super::validate_responses_request;
use crate::config::{self, Endpoint};
use serde_json::{Value, json};

fn alias() -> config::Alias {
    config::Alias {
        passthrough_route: None,
        context_limit: 10000,
        tokenizer: None,
        endpoint: Endpoint::Chat,
        routes: Vec::new(),
        capabilities: vec!["text".into(), "responses".into()],
        streaming: true,
    }
}

fn validate(input_item: Value) -> Result<(), axum::response::Response> {
    let request = json!({
        "model": "inventory",
        "input": [
            json!({"role": "user", "content": "Choose a sample inventory tag."}),
            input_item,
            json!({"role": "user", "content": "Repeat the tag you chose."}),
        ],
        "store": false,
    });
    validate_responses_request(&request, &alias(), None, false).map(|_| ())
}

#[test]
fn managed_responses_accepts_empty_annotations_on_assistant_output_text_replay() {
    assert!(
        validate(json!({
            "type": "message",
            "role": "assistant",
            "content": [{
                "type": "output_text",
                "text": "inventory-tag-amber-271",
                "annotations": [],
            }],
        }))
        .is_ok()
    );
}

#[test]
fn managed_responses_rejects_nonempty_output_text_annotations() {
    assert!(
        validate(json!({
            "type": "message",
            "role": "assistant",
            "content": [{
                "type": "output_text",
                "text": "inventory-tag-amber-271",
                "annotations": [{"type": "url_citation"}],
            }],
        }))
        .is_err()
    );
}

#[test]
fn managed_responses_rejects_malformed_output_text_annotations() {
    assert!(
        validate(json!({
            "type": "message",
            "role": "assistant",
            "content": [{
                "type": "output_text",
                "text": "inventory-tag-amber-271",
                "annotations": null,
            }],
        }))
        .is_err()
    );
}

#[test]
fn managed_responses_does_not_allow_annotations_on_user_input_text() {
    assert!(
        validate(json!({
            "type": "message",
            "role": "user",
            "content": [{
                "type": "input_text",
                "text": "inventory-tag-amber-271",
                "annotations": [],
            }],
        }))
        .is_err()
    );
}

#[test]
fn short_windows_leave_room_for_real_prompts_and_bound_implicit_output() {
    use crate::upstream::ResponseContract;
    let mut small = alias();
    small.context_limit = 4096;
    let chat = json!({"model":"test","messages":[{"role":"user","content":"What is 14 plus 7?"}]});
    let (_, reserve, required, _) = super::validate_request(&chat, &small, None, false).unwrap();
    assert_eq!(reserve, 2048);
    assert!(required > reserve && required <= small.context_limit);
    let mut sent = chat.clone();
    ResponseContract::Chat.apply_small_window_limit(&mut sent, reserve);
    assert_eq!(sent["max_tokens"], reserve);
    for field in ["max_tokens", "max_completion_tokens"] {
        let mut explicit = chat.clone();
        explicit[field] = json!(512);
        let before = explicit.clone();
        ResponseContract::Chat.apply_small_window_limit(&mut explicit, 512);
        assert_eq!(explicit, before);
        explicit[field] = json!(4096);
        assert!(super::validate_request(&explicit, &small, None, false).is_err());
    }
    let mut full = chat.clone();
    ResponseContract::Chat.apply_small_window_limit(&mut full, 4096);
    assert_eq!(full, chat);
    assert_eq!(
        super::validate_request(&full, &alias(), None, false)
            .unwrap()
            .1,
        4096
    );
    let mut responses = json!({"model":"test","input":"hello","store":false});
    let (_, reserve, ..) = validate_responses_request(&responses, &small, None, false).unwrap();
    ResponseContract::Responses.apply_small_window_limit(&mut responses, reserve);
    assert_eq!(responses["max_output_tokens"], 2048);
    responses["max_output_tokens"] = json!(4096);
    ResponseContract::Responses.apply_small_window_limit(&mut responses, reserve);
    assert!(validate_responses_request(&responses, &small, None, false).is_err());
}

#[test]
fn long_prompts_use_only_the_space_left_in_a_short_window() {
    use crate::upstream::ResponseContract;
    let mut small = alias();
    small.context_limit = 4096;
    let history = "The launch review starts at 10am. ".repeat(74);
    let mut chat = json!({"model":"test","messages":[{"role":"user","content":history}]});
    let (_, reserve, required, _) = super::validate_request(&chat, &small, None, false).unwrap();
    assert_eq!(required, small.context_limit);
    assert!(reserve > 0 && reserve < 2048);
    ResponseContract::Chat.apply_small_window_limit(&mut chat, reserve);
    assert_eq!(chat["max_tokens"], reserve);
    assert!(super::validate_request(&chat, &small, None, false).is_ok());
    chat["max_tokens"] = json!(reserve + 1);
    assert!(super::validate_request(&chat, &small, None, false).is_err());

    let mut responses = json!({"model":"test","input":history,"store":false});
    let (_, reserve, required, ..) =
        validate_responses_request(&responses, &small, None, false).unwrap();
    assert_eq!(required, small.context_limit);
    assert!(reserve > 0 && reserve < 2048);
    ResponseContract::Responses.apply_small_window_limit(&mut responses, reserve);
    assert_eq!(responses["max_output_tokens"], reserve);
    assert!(validate_responses_request(&responses, &small, None, false).is_ok());
    responses["max_output_tokens"] = json!(reserve + 1);
    assert!(validate_responses_request(&responses, &small, None, false).is_err());

    let huge = "x".repeat(4096);
    let chat = json!({"model":"test","messages":[{"role":"user","content":huge}]});
    assert!(super::validate_request(&chat, &small, None, false).is_err());
    let responses = json!({"model":"test","input":huge,"store":false});
    assert!(validate_responses_request(&responses, &small, None, false).is_err());
}
