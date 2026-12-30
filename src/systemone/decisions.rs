//! Text subset shared by OpenAI Decisions and the native System One contract.
//! Keep client question order separate from the keyed provider representation.
use super::*;

pub(super) const ADAPTER: &str = "openai-decisions-v1";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    model: String,
    input: String,
    questions: Vec<Question>,
}

#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Question {
    Predicate {
        name: String,
        instructions: String,
    },
    Choice {
        name: String,
        instructions: String,
        choices: Vec<OptionValue>,
    },
    Score {
        name: String,
        instructions: String,
        levels: Vec<Level>,
    },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionValue {
    value: String,
    description: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    label: String,
}

pub(super) fn parse(raw: Value) -> Option<(DecisionRequest, Vec<String>)> {
    let raw: Request = serde_json::from_value(raw).ok()?;
    let mut questions = Map::new();
    let mut order = Vec::new();
    for question in raw.questions {
        let (key, native) = match question {
            Question::Predicate { name, instructions } => {
                (name, json!({"type":"noul", "instructions": instructions}))
            }
            Question::Choice {
                name,
                instructions,
                choices,
            } => {
                if !(2..=255).contains(&choices.len()) {
                    return None;
                }
                let mut criteria = Map::new();
                for choice in choices {
                    if criteria
                        .insert(choice.value, json!(choice.description))
                        .is_some()
                    {
                        return None;
                    }
                }
                (
                    name,
                    json!({"type":"choice","instructions":instructions,"criteria":criteria}),
                )
            }
            Question::Score {
                name,
                instructions,
                levels,
            } => {
                if !(2..=10).contains(&levels.len()) {
                    return None;
                }
                let labels: Vec<_> = levels.into_iter().map(|level| level.label).collect();
                (
                    name,
                    json!({"type":"score","instructions":instructions,"criteria":labels}),
                )
            }
        };
        if questions.insert(key.clone(), native).is_some() {
            return None;
        }
        order.push(key);
    }
    Some((
        DecisionRequest {
            model: raw.model,
            state: Value::String(raw.input),
            questions,
        },
        order,
    ))
}

pub(super) fn outbound(request: &DecisionRequest) -> Option<Value> {
    let input = request
        .state
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| request.state.to_string());
    let mut questions = Vec::new();
    for (name, native) in &request.questions {
        let instructions = match &native["instructions"] {
            Value::String(s) => s.as_str(),
            Value::Null => "Evaluate the input using the supplied options.",
            _ => return None,
        };
        let mut question = json!({"name":name,"instructions":instructions,"type":native["type"]});
        match native["type"].as_str()? {
            "noul" if native["criteria"].is_null() => question["type"] = json!("predicate"),
            "choice" => {
                let criteria = native["criteria"].as_object()?;
                if criteria.len() < 2 {
                    return None;
                }
                let mut choices = Vec::new();
                for (value, description) in criteria {
                    let mut item = json!({"value":value});
                    if !description.is_null() {
                        item["description"] = json!(description.as_str()?);
                    }
                    choices.push(item);
                }
                question["choices"] = Value::Array(choices);
            }
            "score" => {
                let levels = native["criteria"].as_array()?;
                if levels.len() < 2 || !levels.iter().all(Value::is_string) {
                    return None;
                }
                question["levels"] = levels.iter().map(|label| json!({"label":label})).collect();
            }
            _ => return None,
        }
        questions.push(question);
    }
    Some(json!({"model":request.model, "input":input, "questions":questions}))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    model: String,
    answers: Vec<Answer>,
    usage: Value,
}

#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Answer {
    Predicate {
        name: String,
        probability: f64,
    },
    Choice {
        name: String,
        choice: String,
        confidence: f64,
        probabilities: Vec<Weight>,
    },
    Score {
        name: String,
        score: f64,
        confidence: f64,
        probabilities: Vec<ScoreWeight>,
    },
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Weight {
    value: String,
    probability: f64,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScoreWeight {
    value: usize,
    label: String,
    probability: f64,
}

// Validate order and uniqueness before translating to maps. The native validator
// then checks question types, full distributions, maxima and expected scores.
pub(super) fn normalize(raw: Value, request: &DecisionRequest) -> Option<Value> {
    let Response {
        model,
        answers,
        mut usage,
    } = serde_json::from_value(raw).ok()?;
    if answers.len() != request.questions.len() {
        return None;
    }
    let mut result = Map::new();
    for (expected, answer) in request.questions.keys().zip(answers) {
        let (name, answer) = match answer {
            Answer::Predicate { name, probability } => {
                (name, json!({"type":"noul","noul":probability}))
            }
            Answer::Choice {
                name,
                choice,
                confidence,
                probabilities,
            } => {
                let mut weights = Map::new();
                for item in probabilities {
                    if weights
                        .insert(item.value, json!(item.probability))
                        .is_some()
                    {
                        return None;
                    }
                }
                (
                    name,
                    json!({"type":"choice","choice":choice,"confidence":confidence,"probabilities":weights}),
                )
            }
            Answer::Score {
                name,
                score,
                confidence,
                probabilities,
            } => {
                let mut legend = Map::new();
                let mut weights = Map::new();
                for item in probabilities {
                    if weights
                        .insert(item.value.to_string(), json!(item.probability))
                        .is_some()
                    {
                        return None;
                    }
                    legend.insert(item.value.to_string(), json!(item.label));
                }
                (
                    name,
                    json!({"type":"score","score":score,"confidence":confidence,"probabilities":weights,"legend":legend}),
                )
            }
        };
        if &name != expected {
            return None;
        }
        result.insert(name, answer);
    }
    let counts = usage.as_object_mut()?;
    for (key, allowed) in [
        (
            "input_tokens_details",
            &["cached_tokens", "cache_write_tokens"][..],
        ),
        ("output_tokens_details", &["reasoning_tokens"][..]),
    ] {
        if let Some(details) = counts.remove(key) {
            if !details.as_object()?.iter().all(|(k, v)| {
                allowed.contains(&k.as_str()) && v.as_u64().is_some_and(|n| n <= 1_000_000_000)
            }) {
                return None;
            }
        }
    }
    if counts.len() != 3
        || !["input_tokens", "output_tokens", "total_tokens"]
            .iter()
            .all(|k| counts.contains_key(*k))
    {
        return None;
    }
    Some(json!({"answers":result, "usage":usage, "model":model}))
}

pub(super) fn render(model: &str, reply: &Value, order: Vec<String>) -> Value {
    let mut answers = Vec::new();
    for name in order {
        let a = &reply["answers"][&name];
        let answer = match a["type"].as_str() {
            Some("noul") => json!({"name":name,"type":"predicate","probability":a["noul"]}),
            Some("choice") => {
                let probabilities: Vec<_> = a["probabilities"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(value, p)| json!({"value":value,"probability":p}))
                    .collect();
                json!({"name":name,"type":"choice","choice":a["choice"],"confidence":a["confidence"],"probabilities":probabilities})
            }
            Some("score") => {
                let probabilities:Vec<_> = (0..a["legend"].as_object().unwrap().len()).map(|i| {
                    let key = i.to_string();
                    json!({"value":i,"label":a["legend"][&key],"probability":a["probabilities"][&key]})
                }).collect();
                json!({"name":name,"type":"score","score":a["score"],"confidence":a["confidence"],"probabilities":probabilities})
            }
            _ => unreachable!("validated decision"),
        };
        answers.push(answer);
    }
    let mut response = json!({"model":model, "answers":answers});
    if let Some(usage) = reply.get("usage") {
        response["usage"] = usage.clone();
    }
    response
}
