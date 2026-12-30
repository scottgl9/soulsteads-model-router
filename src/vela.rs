//! Optional host-local task classification for an already-authorized auto request.

use crate::{Runtime, config, local_decision, routing};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{io, path::Path, time::Duration};
use tokio::sync::Semaphore;

const MAX_STATE_BYTES: usize = 8192;
const TIMEOUT: Duration = Duration::from_secs(2);
const CHOICES: &[(&str, &str)] = &[
    (
        "code",
        "Programming, implementation, debugging and development work",
    ),
    ("write", "Creative writing or rewriting a text"),
    (
        "general",
        "General assistance, everyday knowledge and planning",
    ),
];
static CLASSIFICATIONS: Semaphore = Semaphore::const_new(2);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    #[serde(default = "default_port")]
    pub(crate) port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) write: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) general: Option<String>,
}

fn default_port() -> u16 {
    local_decision::DEFAULT_PORT
}

impl Settings {
    fn targets(&self) -> [(&'static str, Option<&str>); 3] {
        [
            ("code", self.code.as_deref()),
            ("write", self.write.as_deref()),
            ("general", self.general.as_deref()),
        ]
    }
}

pub(super) fn cli_settings(args: &[String]) -> io::Result<(Option<&Path>, Option<Settings>)> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Use setup vela [DIR] --share-last-message with --code, --write or --general ALIAS, or use --disable.",
        )
    };
    let (directory, args) = match args {
        [directory, rest @ ..] if !directory.starts_with("--") => {
            (Some(Path::new(directory)), rest)
        }
        rest => (None, rest),
    };
    if matches!(args, [flag] if flag == "--disable") {
        return Ok((directory, None));
    }
    let mut share = false;
    let mut port = None;
    let mut settings = Settings {
        port: default_port(),
        code: None,
        write: None,
        general: None,
    };
    let mut args = args.iter().map(String::as_str);
    while let Some(flag) = args.next() {
        if flag == "--share-last-message" && !share {
            share = true;
            continue;
        }
        let value = args
            .next()
            .filter(|value| !value.is_empty() && !value.starts_with("--"))
            .ok_or_else(invalid)?;
        match flag {
            "--code" if settings.code.is_none() => settings.code = Some(value.into()),
            "--write" if settings.write.is_none() => settings.write = Some(value.into()),
            "--general" if settings.general.is_none() => settings.general = Some(value.into()),
            "--port" if port.is_none() => port = Some(value.parse().map_err(|_| invalid())?),
            _ => return Err(invalid()),
        }
    }
    if !share
        || settings
            .targets()
            .iter()
            .all(|(_, target)| target.is_none())
    {
        return Err(invalid());
    }
    settings.port = port.unwrap_or_else(default_port);
    Ok((directory, Some(settings)))
}

pub(super) fn validate_settings(
    settings: &Settings,
    config: &config::Config,
    generated_auto: Option<&str>,
) -> Result<(), String> {
    let auto = generated_auto
        .and_then(|name| config.aliases.get(name))
        .ok_or("Local Vela selection requires a generated auto alias")?;
    if settings.port < 1024 || settings.port == config.port {
        return Err("Choose a separate loopback Vela listener port from 1024 to 65535".into());
    }
    let mut has_target = false;
    for (_, target) in settings.targets() {
        let Some(target) = target else { continue };
        has_target = true;
        let alias = config
            .aliases
            .get(target)
            .filter(|_| Some(target) != generated_auto)
            .filter(|alias| {
                alias.endpoint == config::Endpoint::Chat && alias.passthrough_route.is_none()
            })
            .ok_or("Choose a concrete local chat alias for each Vela topic")?;
        let compatible = alias.enabled_routes(config.routes.iter()).any(|route| {
            route.kind == config::RouteKind::Local
                && auto
                    .routes
                    .iter()
                    .any(|entry| entry.enabled && entry.route == route.name)
        });
        if !compatible {
            return Err("A Vela target must have an eligible local route in the auto pool".into());
        }
    }
    if !has_target {
        return Err("Choose at least one local alias for Vela".into());
    }
    Ok(())
}

#[derive(Serialize)]
pub(super) struct Preview {
    topic: Option<String>,
    confidence: f64,
}

pub(super) async fn preview(port: u16, text: &str) -> io::Result<Preview> {
    if port < 1024 || text.trim().is_empty() || text.len() > MAX_STATE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Use a Vela port from 1024 to 65535 and up to 8192 bytes of preview text",
        ));
    }
    let _permit = CLASSIFICATIONS.try_acquire().map_err(|_| {
        io::Error::new(
            io::ErrorKind::WouldBlock,
            "Local Vela is busy. Try again shortly.",
        )
    })?;
    let decision = local_decision::choose(port, text, CHOICES, TIMEOUT)
        .await
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(Preview {
        topic: decision.choice,
        confidence: decision.confidence,
    })
}

fn latest_text(request: &Value) -> Option<&str> {
    if crate::routing_plan::has_continuation_state(request, config::RoutingEndpoint::Chat) {
        return None;
    }
    let message = request.get("messages")?.as_array()?.last()?;
    if message["role"] != "user" {
        return None;
    }
    let text = message["content"].as_str().or_else(|| {
        // One ordinary text part is equivalent to a string. Skip attachments and
        // multipart text instead of copying more than the disclosed message.
        let [part] = message["content"].as_array()?.as_slice() else {
            return None;
        };
        (part["type"] == "text")
            .then(|| part["text"].as_str())
            .flatten()
    })?;
    (!text.trim().is_empty() && text.len() <= MAX_STATE_BYTES).then_some(text)
}

pub(super) async fn preferred_routes(
    runtime: &Runtime,
    request: &Value,
    selection: &routing::RouteSelection<'_>,
    remaining: Duration,
) -> Vec<usize> {
    let Some(settings) = runtime.policy.config.auto_alias.vela.as_ref() else {
        return Vec::new();
    };
    if !selection.direct_auto || selection.needs.image {
        return Vec::new();
    }
    if let Some(key) = selection.affinity_key {
        let leases = runtime.selection.lock().unwrap();
        if leases.leases.get(key).is_some_and(|lease| {
            lease.last_seen.elapsed()
                < Duration::from_secs(runtime.policy.config.affinity_lease_seconds)
        }) {
            return Vec::new();
        }
    }
    let Some(text) = latest_text(request) else {
        return Vec::new();
    };
    let timeout = remaining
        .saturating_sub(Duration::from_millis(300))
        .min(TIMEOUT);
    if timeout < Duration::from_millis(100) {
        return Vec::new();
    }
    let eligible: Vec<_> = selection
        .alias
        .routes
        .iter()
        .filter_map(|entry| {
            if !entry.enabled
                || (!selection.allowed_routes.is_empty()
                    && !selection.allowed_routes.contains(&entry.route))
            {
                return None;
            }
            let idx = runtime.policy.routes.iter().position(|route| {
                route.config.name == entry.route && route.config.kind == config::RouteKind::Local
            })?;
            (!runtime.semaphores[idx].is_closed()
                && routing::route_ineligibility(
                    runtime,
                    idx,
                    selection.stream,
                    selection.required_context,
                    selection.needs,
                )
                .is_none())
            .then_some(idx)
        })
        .collect();
    if eligible.len() < 2 {
        return Vec::new();
    }
    let choices: Vec<_> = settings
        .targets()
        .into_iter()
        .filter_map(|(topic, target)| {
            let alias = runtime.policy.config.aliases.get(target?)?;
            let routes: Vec<_> = eligible
                .iter()
                .copied()
                .filter(|idx| {
                    alias.routes.iter().any(|entry| {
                        entry.enabled && entry.route == runtime.policy.routes[*idx].config.name
                    })
                })
                .collect();
            (!routes.is_empty()).then_some((topic, routes))
        })
        .collect();
    if choices.is_empty() {
        return Vec::new();
    }
    let Ok(_permit) = CLASSIFICATIONS.try_acquire() else {
        return Vec::new();
    };
    let chosen = local_decision::choose(settings.port, text, CHOICES, timeout)
        .await
        .ok()
        .and_then(|decision| decision.choice);
    choices
        .into_iter()
        .find(|(topic, _)| Some(*topic) == chosen.as_deref())
        .map_or_else(Vec::new, |(_, routes)| routes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classification_sends_only_the_last_ordinary_user_text() {
        assert_eq!(
            latest_text(&json!({"messages":[
                {"role":"system","content":"private system instructions"},
                {"role":"user","content":"old question"},
                {"role":"assistant","content":"old reply"},
                {"role":"user","content":[{"type":"text","text":"new question"}]}
            ]})),
            Some("new question")
        );
        assert!(
            latest_text(&json!({"messages":[
                {"role":"assistant","tool_calls":[]},
                {"role":"user","content":"continuation"}
            ]}))
            .is_none()
        );
        assert!(latest_text(&json!({"messages":[
            {"role":"user","content":[{"type":"text","text":"text"},{"type":"image_url","image_url":{}}]}
        ]})).is_none());
        assert!(
            latest_text(&json!({"messages":[{"role":"user","content":"x".repeat(8193)}]}))
                .is_none()
        );
    }
}
