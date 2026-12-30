//! One-time authoring of the ordinary Router configuration, shared by CLI and console.
use crate::{config, dashboard_accounts::random_token};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    ffi::{CStr, CString},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        },
    },
    path::{Path, PathBuf},
    time::Duration,
};

const ROUTER_PORT: u16 = 4011;
// Match the largest per-class limit supported by the key-store policy.
const MAX_SETUP_CLIENT_LANES: usize = 1024;
const CONFIG: &CStr = c"config.yaml";
const KEY: &CStr = c"client.key";
const SETUP_USAGE: &str = "Usage:
  soulsteads-router setup init [DIR] [--port PORT]
  soulsteads-router setup discover BASE_URL
  soulsteads-router setup connect BASE_URL [--directory DIR] [--model MODEL]
      [--alias ALIAS] [--context TOKENS] [--lanes COUNT] [--port PORT] [--stream] [--tools] [--append | --replace]
  soulsteads-router setup auto BASE_URL [BASE_URL ...] [--directory DIR]
      [--context TOKENS] [--lanes COUNT] [--port PORT] [--stream] [--tools]
  soulsteads-router setup auto [DIR] [--context TOKENS] [--exclude ALIAS,ALIAS | --include-all]
  soulsteads-router setup auto [DIR] [--show | --disable]
  soulsteads-router setup vela [DIR] --share-last-message [--code ALIAS] [--write ALIAS] [--general ALIAS] [--port PORT]
  soulsteads-router setup vela [DIR] --disable
  soulsteads-router setup vela-preview [--port PORT] < SAMPLE_TEXT
  soulsteads-router setup add-endpoint DIR ALIAS BASE_URL MODEL CONTEXT";
const AUTO_HELP: &str = "Route requests to eligible local inference servers with the auto model ID.

Usage:
  soulsteads-router setup auto BASE_URL [BASE_URL ...] [--directory DIR]
      [--context TOKENS] [--lanes COUNT] [--port PORT] [--stream] [--tools]
  soulsteads-router setup auto [DIR] [--context TOKENS] [--exclude ALIAS,ALIAS | --include-all]
  soulsteads-router setup auto [DIR] [--show | --disable]

Supply server URLs to verify them and create a new configuration. Supply a
setup directory to enable, adjust, or disable auto for saved endpoints.
Use --show to inspect saved choices without making changes. --exclude
replaces the list of local aliases reserved for direct requests.
--include-all removes exclusions. Other edits preserve the list.
Use --stream to require verified streaming on every server. Use --tools to
enable tools on servers that pass the check. Start or restart Router to apply
the saved configuration.";

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FirstEndpoint {
    pub(super) alias: String,
    #[serde(default = "default_provider")]
    pub(super) provider: String,
    pub(super) base_url: String,
    pub(super) model: String,
    pub(super) context_limit: u32,
    #[serde(default = "default_lanes")]
    pub(super) lanes: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) streaming: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) tools: bool,
    #[serde(default, skip_serializing)]
    pub(super) enable_auto: bool,
    #[serde(default, skip_serializing)]
    pub(super) api_key: Option<String>,
    #[serde(default, skip_serializing)]
    pub(super) allow_billed_chat_check: bool,
    // Set only by the writer after a browser chat check, never by JSON input.
    #[serde(skip)]
    local_chat_verified: bool,
}
fn is_false(value: &bool) -> bool {
    !value
}
fn default_provider() -> String {
    "local".into()
}
fn default_lanes() -> usize {
    1
}
pub(super) const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";

fn invalid(text: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

fn conflict() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "The initial Router config changed or already has an endpoint",
    )
}

fn uid() -> u32 {
    // SAFETY: geteuid takes no arguments.
    unsafe { libc::geteuid() }
}

fn trusted_directory(path: &Path) -> io::Result<(PathBuf, File)> {
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(invalid("Router setup requires a real directory"));
    }
    let path = fs::canonicalize(path)?;
    for ancestor in path.ancestors() {
        let m = fs::symlink_metadata(ancestor)?;
        let protected = m.mode() & 0o022 == 0 || (m.uid() == 0 && m.mode() & 0o1000 != 0);
        if !m.is_dir() || (m.uid() != uid() && m.uid() != 0) || !protected {
            return Err(invalid("Router setup directory requires trusted parents"));
        }
    }
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(&path)?;
    Ok((path, dir))
}

pub(crate) fn private_directory(path: &Path) -> io::Result<(PathBuf, File)> {
    let (path, dir) = trusted_directory(path)?;
    let m = dir.metadata()?;
    if m.uid() != uid() || m.mode() & 0o077 != 0 {
        return Err(invalid(
            "Router setup directory must be private and owned by you",
        ));
    }
    Ok((path, dir))
}

fn open_child(dir: &File, name: &CStr, flags: libc::c_int) -> io::Result<File> {
    // SAFETY: dir is live, name is a NUL-terminated leaf, and openat owns the returned FD.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            // openat is variadic: Darwin's 16-bit mode_t must be promoted.
            0o600 as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a new owned descriptor and it has no other owner.
    Ok(unsafe { File::from_raw_fd(fd) })
}

pub(crate) fn identity(m: &Metadata) -> (u64, u64, u32, u32, u64, u64, i64, i64, i64, i64) {
    (
        m.dev(),
        m.ino(),
        m.mode(),
        m.uid(),
        m.nlink(),
        m.size(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

pub(crate) fn snapshot(dir: &File, name: &CStr, limit: u64) -> io::Result<(Vec<u8>, Metadata)> {
    let mut file = open_child(dir, name, libc::O_RDONLY | libc::O_NONBLOCK)?;
    let before = file.metadata()?;
    if !before.is_file()
        || before.uid() != uid()
        || before.mode() & 0o077 != 0
        || before.nlink() != 1
        || before.len() > limit
    {
        return Err(invalid(
            "Router setup files must be private regular files within their size limit",
        ));
    }
    let mut bytes = Vec::new();
    (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != before.len() || identity(&file.metadata()?) != identity(&before) {
        return Err(conflict());
    }
    Ok((bytes, before))
}

pub(crate) fn write_new(dir: &File, name: &CStr, bytes: &[u8]) -> io::Result<File> {
    let mut file = open_child(dir, name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(file)
}

struct ManagedSetup {
    port: u16,
    endpoints: Vec<FirstEndpoint>,
    auto_context: Option<u32>,
    excluded: Vec<String>,
    vela: Option<crate::vela::Settings>,
    refresh_seconds: Option<u64>,
    affinity_lease_seconds: Option<u64>,
}

impl ManagedSetup {
    fn auto_candidates(&self, context: u32) -> impl Iterator<Item = &FirstEndpoint> {
        self.endpoints.iter().filter(move |endpoint| {
            endpoint.provider == "local"
                && endpoint.context_limit >= context
                && !self.excluded.contains(&endpoint.alias)
        })
    }

    fn recommended_auto_context(&self) -> Option<u32> {
        self.auto_candidates(256)
            .map(|endpoint| endpoint.context_limit)
            .min()
            .map(|limit| limit.min(32_768))
    }
}

// Preserve the exact generated legacy shapes for inspection and upgrades.
// The generated class limit applies to all aliases, not only Auto requests.
#[derive(Clone, Copy)]
enum SetupClientLimit {
    LocalRoutes,
    LegacyAutoPool,
    LegacyDefault,
}

fn policy(
    dir: &Path,
    managed: &ManagedSetup,
    client_limit: SetupClientLimit,
) -> io::Result<Vec<u8>> {
    let key = dir.join("client.key");
    let key = key
        .to_str()
        .ok_or_else(|| invalid("Router setup path must be UTF-8"))?;
    let mut routes = Vec::new();
    let mut aliases = serde_json::Map::new();
    let mut allowed_routes = Vec::new();
    let mut allowed_aliases = Vec::new();
    for e in &managed.endpoints {
        validate(e)?;
        if points_to_loopback_port(&e.base_url, managed.port) {
            return Err(invalid(
                "Choose an upstream separate from the Router listener",
            ));
        }
        if aliases.contains_key(&e.alias) {
            return Err(conflict());
        }
        let route = format!("setup-{}", e.alias);
        if e.provider == "openai" {
            let credential = dir.join(format!("openai-{}.key", e.alias));
            let credential = credential
                .to_str()
                .ok_or_else(|| invalid("Router setup path must be UTF-8"))?;
            routes.push(json!({
                "name":route, "kind":"cloud", "base_url":OPENAI_BASE_URL, "model":e.model,
                "health_path":"/v1/models", "credential_file":credential,
                "safe_concurrency":e.lanes, "context_limit":e.context_limit, "adapter_version":"openai-cloud",
                "capabilities":["text","tools","json_schema","json_object","responses","responses_json_schema","responses_json_object"],
                "streaming":true, "timeout_seconds":120, "enabled":true
            }));
            aliases.insert(
                e.alias.clone(),
                json!({
                    "context_limit":e.context_limit, "capabilities":["text"], "streaming":true,
                    "routes":[{"route":route, "priority":10}]
                }),
            );
        } else {
            let adapter = if e.local_chat_verified {
                VERIFIED_LOCAL_TEXT_ADAPTER
            } else {
                OFFLINE_LOCAL_TEXT_ADAPTER
            };
            let capabilities = if e.tools {
                vec!["text", "tools"]
            } else {
                vec!["text"]
            };
            routes.push(json!({
                "name":route, "kind":"local", "base_url":e.base_url, "model":e.model,
                "safe_concurrency":e.lanes, "context_limit":e.context_limit, "adapter_version":adapter,
                "capabilities":capabilities, "streaming":e.streaming, "enabled":true
            }));
            aliases.insert(
                e.alias.clone(),
                json!({
                    "context_limit":e.context_limit, "capabilities":capabilities, "streaming":e.streaming,
                    "routes":[{"route":route, "priority":10}]
                }),
            );
        }
        allowed_routes.push(json!(route));
        allowed_aliases.push(json!(e.alias));
    }
    if let Some(context) = managed.auto_context {
        if aliases.contains_key("auto") {
            return Err(invalid(
                "The auto alias is already in use by a saved endpoint.",
            ));
        }
        if !(256..=2_000_000).contains(&context)
            || managed.auto_candidates(context).next().is_none()
        {
            return Err(invalid(
                "Auto requires a local text endpoint that fits the context limit. Add a replacement or disable auto first.",
            ));
        }
        allowed_aliases.push(json!("auto"));
    }
    let mut credential = json!({"name":"setup-client", "key_file":key, "aliases":allowed_aliases, "allowed_routes":allowed_routes, "class":"interactive", "operator":false});
    if let Some(context) = managed.auto_context {
        // Every saved local route is enabled and granted by its direct alias.
        // Count it once even if it also participates in Auto. Do not add paid
        // cloud capacity or change the default for configurations without Auto.
        let lanes = match client_limit {
            SetupClientLimit::LocalRoutes => managed
                .endpoints
                .iter()
                .filter(|endpoint| endpoint.provider == "local")
                .map(|endpoint| endpoint.lanes)
                .sum::<usize>(),
            SetupClientLimit::LegacyAutoPool => managed
                .auto_candidates(context)
                .map(|endpoint| endpoint.lanes)
                .sum::<usize>(),
            SetupClientLimit::LegacyDefault => 0,
        };
        let limit = lanes.min(MAX_SETUP_CLIENT_LANES);
        if limit > config::default_inflight() {
            credential["max_in_flight"] = json!(limit);
        }
    }
    if managed.endpoints.iter().any(|e| e.provider == "openai") {
        credential["cloud_allowed"] = json!(true);
    }
    let mut value = json!({
        "bind": "127.0.0.1", "listener_mode": "loopback", "port": managed.port,
        "credentials": [credential],
        "routes": routes, "aliases": aliases
    });
    if let Some(interval) = managed.refresh_seconds {
        value["refresh_seconds"] = json!(interval);
    }
    if let Some(lease) = managed.affinity_lease_seconds {
        value["affinity_lease_seconds"] = json!(lease);
    }
    if let Some(context) = managed.auto_context {
        value["auto_alias"] = json!({"enabled":true,"context_limit":context});
        if managed.auto_candidates(context).any(|e| e.tools) {
            value["auto_alias"]["tools"] = json!(true);
        }
        if let Some(vela) = &managed.vela {
            value["auto_alias"]["vela"] = serde_json::to_value(vela)?;
        }
    }
    if !managed.excluded.is_empty() {
        let mut seen = HashSet::new();
        for name in &managed.excluded {
            if !seen.insert(name)
                || !managed
                    .endpoints
                    .iter()
                    .any(|e| e.provider == "local" && &e.alias == name)
            {
                return Err(invalid(
                    "Choose distinct saved local aliases to exclude from auto.",
                ));
            }
        }
        // Preserve exclusions when Auto is turned off. Re-enabling must
        // not silently bring reserved endpoints back into the pool.
        if managed.auto_context.is_none() {
            value["auto_alias"] = json!({"enabled":false});
        }
        let routes: Vec<_> = managed
            .excluded
            .iter()
            .map(|alias| format!("setup-{alias}"))
            .collect();
        value["auto_alias"]["exclude_routes"] = json!(routes);
    }
    let mut bytes = serde_json::to_vec_pretty(&value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn parse_managed(dir: &Path, bytes: &[u8]) -> io::Result<ManagedSetup> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| conflict())?;
    let port = value["port"]
        .as_u64()
        .and_then(|number| u16::try_from(number).ok())
        .filter(|&port| allowed_port(port))
        .ok_or_else(conflict)?;
    let routes = value
        .get("routes")
        .and_then(|v| v.as_array())
        .ok_or_else(conflict)?;
    let aliases = value
        .get("aliases")
        .and_then(|v| v.as_object())
        .ok_or_else(conflict)?;
    let mut endpoints = Vec::new();
    for route in routes {
        let route_name = route
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(conflict)?;
        let alias = aliases
            .iter()
            .find_map(|(alias, spec)| {
                spec.get("routes")?
                    .as_array()?
                    .iter()
                    .any(|r| r.get("route").and_then(|v| v.as_str()) == Some(route_name))
                    .then(|| alias.clone())
            })
            .ok_or_else(conflict)?;
        endpoints.push(FirstEndpoint {
            alias,
            provider: if route.get("kind").and_then(|v| v.as_str()) == Some("cloud") {
                "openai".into()
            } else {
                "local".into()
            },
            base_url: route
                .get("base_url")
                .and_then(|v| v.as_str())
                .ok_or_else(conflict)?
                .into(),
            model: route
                .get("model")
                .and_then(|v| v.as_str())
                .ok_or_else(conflict)?
                .into(),
            context_limit: route
                .get("context_limit")
                .and_then(|v| v.as_u64())
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(conflict)?,
            lanes: route
                .get("safe_concurrency")
                .and_then(|v| v.as_u64())
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(1),
            streaming: route["kind"].as_str() == Some("local")
                && route["streaming"].as_bool() == Some(true),
            tools: route["kind"].as_str() == Some("local")
                && route["capabilities"]
                    .as_array()
                    .is_some_and(|values| values.iter().any(|value| value == "tools")),
            enable_auto: false,
            api_key: None,
            allow_billed_chat_check: false,
            local_chat_verified: route["adapter_version"].as_str()
                == Some(VERIFIED_LOCAL_TEXT_ADAPTER),
        });
    }
    let auto_context = value
        .get("auto_alias")
        .filter(|auto| auto["enabled"] != false)
        .map(|auto| {
            auto["context_limit"]
                .as_u64()
                .and_then(|limit| u32::try_from(limit).ok())
                .ok_or_else(conflict)
        })
        .transpose()?;
    let excluded = value["auto_alias"]
        .get("exclude_routes")
        .map(|names| serde_json::from_value::<Vec<String>>(names.clone()).map_err(|_| conflict()))
        .transpose()?
        .unwrap_or_default()
        .into_iter()
        .map(|name| {
            name.strip_prefix("setup-")
                .map(str::to_owned)
                .ok_or_else(conflict)
        })
        .collect::<io::Result<_>>()?;
    let vela = value["auto_alias"]
        .get("vela")
        .map(|settings| serde_json::from_value(settings.clone()).map_err(|_| conflict()))
        .transpose()?;
    let managed = ManagedSetup {
        port,
        endpoints,
        auto_context,
        excluded,
        vela,
        refresh_seconds: optional_integer(&value, "refresh_seconds")?,
        affinity_lease_seconds: optional_integer(&value, "affinity_lease_seconds")?,
    };
    // Accept only configs this setup flow generated (including the legacy
    // single local-server route), never arbitrary operator config.
    if bytes == policy(dir, &managed, SetupClientLimit::LocalRoutes)?
        || (auto_context.is_some()
            && (bytes == policy(dir, &managed, SetupClientLimit::LegacyAutoPool)?
                || bytes == policy(dir, &managed, SetupClientLimit::LegacyDefault)?))
    {
        return Ok(managed);
    }
    if managed.endpoints.len() == 1 && port == ROUTER_PORT && auto_context.is_none() {
        let e = &managed.endpoints[0];
        let key = dir.join("client.key");
        let key = key
            .to_str()
            .ok_or_else(|| invalid("Router setup path must be UTF-8"))?;
        let mut legacy = json!({
            "bind":"127.0.0.1","listener_mode":"loopback","port":ROUTER_PORT,
            "credentials":[{"name":"setup-client","key_file":key,"aliases":[e.alias],"allowed_routes":["local-server"],"class":"interactive","operator":false}],
            "routes":[{"name":"local-server","kind":"local","base_url":e.base_url,"model":e.model,"safe_concurrency":1,"context_limit":e.context_limit,"adapter_version":OFFLINE_LOCAL_TEXT_ADAPTER,"capabilities":["text"],"streaming":false,"enabled":true}],
            "aliases":{e.alias.clone():{"context_limit":e.context_limit,"capabilities":["text"],"streaming":false,"routes":[{"route":"local-server","priority":10}]}}
        });
        if let Some(value) = managed.refresh_seconds {
            legacy["refresh_seconds"] = json!(value);
        }
        if let Some(value) = managed.affinity_lease_seconds {
            legacy["affinity_lease_seconds"] = json!(value);
        }
        let mut legacy_bytes = serde_json::to_vec_pretty(&legacy)?;
        legacy_bytes.push(b'\n');
        if bytes == legacy_bytes {
            return Ok(managed);
        }
    }
    Err(conflict())
}

fn optional_integer(value: &serde_json::Value, field: &str) -> io::Result<Option<u64>> {
    value
        .get(field)
        .map(|value| value.as_u64().ok_or_else(conflict))
        .transpose()
}

pub(crate) fn portable_candidate(
    dir: &Path,
    source: &[u8],
    refresh_seconds: Option<u64>,
    affinity_lease_seconds: Option<u64>,
) -> io::Result<Option<Vec<u8>>> {
    if parse_managed(dir, source).is_err() {
        return Ok(None);
    }
    let mut value: serde_json::Value = serde_json::from_slice(source)?;
    if let Some(refresh_seconds) = refresh_seconds {
        value["refresh_seconds"] = json!(refresh_seconds);
    }
    if let Some(affinity_lease_seconds) = affinity_lease_seconds {
        value["affinity_lease_seconds"] = json!(affinity_lease_seconds);
    }
    let mut bytes = serde_json::to_vec_pretty(&value)?;
    bytes.push(b'\n');
    Ok(Some(bytes))
}

pub(super) const VERIFIED_LOCAL_TEXT_ADAPTER: &str = "setup-verified-local-text";
const OFFLINE_LOCAL_TEXT_ADAPTER: &str = "setup-local-text";
pub(super) const TEXT_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);
pub(super) const LOCAL_TEXT_CHECK_TIMEOUT: Duration = Duration::from_secs(12);
pub(super) const TEXT_CHECK_BYTES: usize = 128 * 1024;

pub(super) fn text_check_payload(model: &str, openai: bool) -> serde_json::Value {
    let (budget_field, budget) = if openai {
        ("max_completion_tokens", 128)
    } else {
        ("max_tokens", 256)
    };
    json!({"model":model, "messages":[{"role":"user", "content":"Reply with OK"}],
        "stream":false, (budget_field):budget})
}

pub(super) fn valid_text_check(
    reply: &serde_json::Value,
    model: &str,
    kind: config::RouteKind,
) -> bool {
    crate::upstream::valid_chat(reply, crate::upstream::ExpectedModel::new(model, kind))
        && reply["choices"]
            .as_array()
            .is_some_and(|choices| choices.len() == 1)
        && matches!(
            reply["choices"][0]["finish_reason"].as_str(),
            Some("stop" | "length")
        )
        && reply["choices"][0]["message"]["content"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty())
}

pub(super) async fn bounded_json(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Option<serde_json::Value>, reqwest::Error> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Ok(None);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > limit - body.len() {
            return Ok(None);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&body).ok())
}

pub(super) fn discovery_client(timeout: Duration) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(timeout)
        .build()
}

pub(super) async fn local_endpoint_ready(client: &reqwest::Client, base_url: &str) -> bool {
    let origin = base_url.trim_end_matches("/v1");
    matches!(client.get(format!("{origin}/health")).send().await,
        Ok(response) if response.status().is_success())
}

pub(super) async fn endpoint_models(
    client: &reqwest::Client,
    base_url: &str,
    openai: bool,
    api_key: Option<&str>,
) -> Option<Vec<serde_json::Value>> {
    let mut request = client.get(format!("{base_url}/models"));
    if let Some(key) = api_key {
        request = request.bearer_auth(key);
    }
    let value = bounded_setup_json(request, 2 * 1024 * 1024).await?;
    value.get("data")?.as_array()?;
    Some(models_from_json(&value, openai))
}

async fn bounded_setup_json(
    request: reqwest::RequestBuilder,
    limit: usize,
) -> Option<serde_json::Value> {
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    bounded_json(response, limit).await.ok().flatten()
}

pub(super) async fn check_endpoint_chat(
    client: &reqwest::Client,
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
) -> bool {
    let body = text_check_payload(model, api_key.is_some());
    let mut request =
        client
            .post(format!("{base_url}/chat/completions"))
            .timeout(if api_key.is_some() {
                TEXT_CHECK_TIMEOUT
            } else {
                LOCAL_TEXT_CHECK_TIMEOUT
            });
    let kind = if let Some(key) = api_key {
        request = request.bearer_auth(key);
        config::RouteKind::Cloud
    } else {
        config::RouteKind::Local
    };
    bounded_setup_json(request.json(&body), TEXT_CHECK_BYTES)
        .await
        .is_some_and(|reply| valid_text_check(&reply, model, kind))
}

pub(super) async fn check_endpoint_stream(
    client: &reqwest::Client,
    base_url: &str,
    model: &str,
) -> bool {
    let mut body = text_check_payload(model, false);
    body["stream"] = json!(true);
    // Reasoning chunks can consume the text budget before an answer begins.
    body["max_tokens"] = json!(256);
    let request = client
        .post(format!("{base_url}/chat/completions"))
        .timeout(Duration::from_secs(12))
        .json(&body);
    let Ok(response) = request.send().await else {
        return false;
    };
    response.status().is_success()
        && complete_probe_stream(response, Some(model)).await == Some(true)
}

pub(super) async fn complete_probe_stream(
    mut response: reqwest::Response,
    expected_model: Option<&str>,
) -> Option<bool> {
    if !response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/event-stream"))
    {
        return None;
    }
    let mut decoder = crate::sse::SseDecoder::default();
    let mut total = 0usize;
    let (mut text, mut stopped) = (false, false);
    while let Some(chunk) = response.chunk().await.ok()? {
        total += chunk.len();
        if total > 256 * 1024 {
            return None;
        }
        let mut bytes = chunk.as_ref();
        while let Some(event) = decoder.next_event(&mut bytes).ok()? {
            if event.event.as_deref() == Some("error") {
                return None;
            }
            let Some(data) = event.data else { continue };
            if data == b"[DONE]" {
                return (text && stopped).then_some(true);
            }
            let value: serde_json::Value = serde_json::from_slice(&data).ok()?;
            if value.get("error").is_some_and(|error| !error.is_null())
                || expected_model.is_some_and(|model| value["model"].as_str() != Some(model))
            {
                return None;
            }
            for choice in value.get("choices")?.as_array()? {
                if stopped || choice["index"].as_u64() != Some(0) {
                    return None;
                }
                let delta = choice.get("delta")?.as_object()?;
                text |= delta
                    .get("content")
                    .and_then(|v| v.as_str())
                    .is_some_and(|v| !v.trim().is_empty());
                match choice.get("finish_reason").filter(|v| !v.is_null()) {
                    None => {}
                    Some(reason)
                        if reason == "stop" || (expected_model.is_some() && reason == "length") =>
                    {
                        stopped = true
                    }
                    Some(_) => return None,
                }
            }
        }
    }
    None
}

pub(super) fn normalize_local_url(base_url: &str) -> io::Result<String> {
    let bad_url = || {
        invalid(
            "Use a numeric loopback or Tailnet HTTP URL with an explicit port, optionally ending in /v1",
        )
    };
    let url = reqwest::Url::parse(base_url).map_err(|_| bad_url())?;
    let ip: Ipv4Addr = url
        .host_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(bad_url)?;
    let port = url.port_or_known_default().ok_or_else(bad_url)?;
    let octets = ip.octets();
    let tailnet = octets[0] == 100 && (64..=127).contains(&octets[1]);
    if (!tailnet && ip != Ipv4Addr::LOCALHOST)
        || port == 0
        || (ip == Ipv4Addr::LOCALHOST && matches!(port, ROUTER_PORT | 4012))
    {
        return Err(bad_url());
    }
    let origin = format!("http://{ip}:{port}");
    let suffix = base_url.strip_prefix(&origin).ok_or_else(bad_url)?;
    if !matches!(suffix, "" | "/" | "/v1" | "/v1/") {
        return Err(bad_url());
    }
    Ok(format!("{origin}/v1"))
}

pub(super) fn points_to_loopback_port(base_url: &str, port: u16) -> bool {
    base_url == format!("http://127.0.0.1:{port}/v1")
}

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
fn non_chat_task(value: &serde_json::Value) -> bool {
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

fn advertises_non_chat(item: &serde_json::Value) -> bool {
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

pub(super) fn models_from_json(value: &serde_json::Value, openai: bool) -> Vec<serde_json::Value> {
    fn context(item: &serde_json::Value) -> Option<u64> {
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
    let mut models: Vec<serde_json::Value> = value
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

fn validate(e: &FirstEndpoint) -> io::Result<()> {
    let name = e.alias.as_bytes();
    if name.is_empty()
        || name.len() > 64
        || !(name[0].is_ascii_lowercase() || name[0].is_ascii_digit())
        || !name
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(c))
        || e.model.is_empty()
        || e.model.trim() != e.model
        || e.model.len() > 128
        || e.model.chars().any(char::is_control)
        || !(256..=2_000_000).contains(&e.context_limit)
        || !(1..=64).contains(&e.lanes)
        || !matches!(e.provider.as_str(), "local" | "openai")
        || e.api_key.as_deref().is_some_and(|key| {
            !(20..=4096).contains(&key.len())
                || !key.starts_with("sk-")
                || key.chars().any(|c| c.is_whitespace() || c.is_control())
        })
    {
        return Err(invalid(
            "Use a lowercase alias, the exact model ID, and a tested context limit",
        ));
    }
    if e.provider == "openai" {
        if e.base_url != OPENAI_BASE_URL {
            return Err(invalid("OpenAI endpoints use https://api.openai.com/v1"));
        }
        return Ok(());
    }
    if e.base_url != normalize_local_url(&e.base_url)? {
        return Err(invalid("Use the canonical upstream URL ending in /v1"));
    }
    Ok(())
}

fn config_directory(config: &Path) -> io::Result<(PathBuf, File)> {
    if config.file_name().is_none_or(|n| n != "config.yaml") {
        return Err(invalid("Onboarding only writes the initial config.yaml"));
    }
    private_directory(parent(config))
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(super) fn available(config: &Path) -> io::Result<bool> {
    let (path, dir) = config_directory(config)?;
    Ok(parse_managed(&path, &snapshot(&dir, CONFIG, 65536)?.0).is_ok())
}

#[cfg(test)]
fn list(config: &Path) -> io::Result<Vec<FirstEndpoint>> {
    let (path, dir) = config_directory(config)?;
    Ok(parse_managed(&path, &snapshot(&dir, CONFIG, 65536)?.0)?.endpoints)
}

#[derive(Serialize)]
pub(super) struct AutoSetupStatus {
    context_limit: Option<u32>,
    excluded: Vec<String>,
    suggested_context: Option<u32>,
    candidates: Vec<String>,
    streaming: bool,
    tools: bool,
    revision: String,
    vela: Option<crate::vela::Settings>,
}

pub(super) fn setup_status(
    config: &Path,
    loaded: &config::Policy,
) -> io::Result<(Vec<FirstEndpoint>, bool, AutoSetupStatus)> {
    let (path, dir) = config_directory(config)?;
    let bytes = snapshot(&dir, CONFIG, 65536)?.0;
    let managed = parse_managed(&path, &bytes)?;
    let saved: config::Config = serde_json::from_slice(&bytes)?;
    // Startup can synthesize an `auto` alias. The managed routes and the
    // credential's exact alias grants distinguish additions and removals.
    let pending = managed.port != loaded.config.port
        || saved.refresh_seconds != loaded.config.refresh_seconds
        || saved.affinity_lease_seconds != loaded.config.affinity_lease_seconds
        || saved.routes != loaded.config.routes
        || saved.credentials != loaded.config.credentials
        || saved.auto_alias != loaded.config.auto_alias
        || saved
            .aliases
            .iter()
            .any(|(alias, spec)| loaded.config.aliases.get(alias) != Some(spec))
        // Paths can be unchanged when a managed alias is removed and then
        // saved with a new key. Compare the private files to the loaded bytes.
        || !loaded.credentials.iter().all(|credential| {
            managed_key_matches(
                &dir,
                credential.config.key_file.as_deref(),
                credential.key.as_deref(),
            )
        })
        || !loaded.routes.iter().all(|route| {
            managed_key_matches(
                &dir,
                route.config.credential_file.as_deref(),
                route.key.as_deref(),
            )
        });
    let auto = auto_status(&managed, &bytes);
    Ok((managed.endpoints, pending, auto))
}

fn auto_status(managed: &ManagedSetup, bytes: &[u8]) -> AutoSetupStatus {
    let suggested_context = managed.recommended_auto_context();
    let candidates: Vec<_> = managed
        .auto_candidates(managed.auto_context.or(suggested_context).unwrap_or(0))
        .collect();
    AutoSetupStatus {
        context_limit: managed.auto_context,
        excluded: managed.excluded.clone(),
        suggested_context,
        streaming: !candidates.is_empty() && candidates.iter().all(|endpoint| endpoint.streaming),
        tools: candidates.iter().any(|endpoint| endpoint.tools),
        candidates: candidates
            .iter()
            .map(|endpoint| endpoint.alias.clone())
            .collect(),
        revision: revision(bytes),
        vela: managed.vela.clone(),
    }
}

fn revision(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn managed_key_matches(dir: &File, file: Option<&str>, loaded: Option<&[u8]>) -> bool {
    use subtle::ConstantTimeEq;

    let (Some(file), Some(loaded)) = (file, loaded) else {
        return file.is_none() && loaded.is_none();
    };
    // The matching managed config proved the path is a generated file here.
    // Read through the held directory descriptor, never through a symlink.
    let Some(name) = Path::new(file)
        .file_name()
        .and_then(|name| CString::new(name.as_bytes()).ok())
    else {
        return false;
    };
    // Match startup's one optional trailing newline (outside the key limit).
    snapshot(dir, &name, 4097).is_ok_and(|(bytes, _)| {
        bool::from(loaded.ct_eq(bytes.strip_suffix(b"\n").unwrap_or(&bytes)))
    })
}

pub(super) fn validate_for_save(endpoint: &FirstEndpoint) -> io::Result<()> {
    validate(endpoint)?;
    if endpoint.provider != "local"
        && (endpoint.streaming || endpoint.tools || endpoint.enable_auto)
    {
        return Err(invalid("These setup options apply to local endpoints."));
    }
    // The generated `setup-` route name also has a 64-byte limit.
    if endpoint.alias.len() > 58 {
        return Err(invalid("Use an alias of at most 58 characters"));
    }
    Ok(())
}

pub(super) fn save(config: &Path, endpoint: &FirstEndpoint) -> io::Result<()> {
    save_with_local_proof(config, endpoint, true)
}

/// Replace a verified local endpoint while preserving the client alias.
pub(super) fn replace_local(
    config: &Path,
    endpoint: &FirstEndpoint,
    expected_revision: &str,
) -> io::Result<()> {
    validate_for_save(endpoint)?;
    if endpoint.provider != "local" || endpoint.enable_auto || endpoint.api_key.is_some() {
        return Err(invalid(
            "Replace an existing local endpoint without changing auto settings.",
        ));
    }
    write_managed(config, Some(expected_revision), |_, managed| {
        let saved = managed
            .endpoints
            .iter_mut()
            .find(|saved| saved.alias == endpoint.alias && saved.provider == "local")
            .ok_or_else(conflict)?;
        *saved = endpoint.clone();
        saved.local_chat_verified = true;
        Ok(None)
    })
}

fn save_with_local_proof(
    config: &Path,
    endpoint: &FirstEndpoint,
    verified: bool,
) -> io::Result<()> {
    validate_for_save(endpoint)?;
    write_managed(config, None, |dir, managed| {
        if managed.endpoints.iter().any(|e| e.alias == endpoint.alias)
            || (managed.auto_context.is_some() && endpoint.alias == "auto")
        {
            return Err(conflict());
        }
        if endpoint.provider == "openai" {
            let key = endpoint
                .api_key
                .as_deref()
                .ok_or_else(|| invalid("An OpenAI API key is required"))?;
            let name =
                CString::new(format!("openai-{}.key", endpoint.alias)).map_err(io::Error::other)?;
            // Only the lock-held config can establish that an old key has
            // no endpoint. Keep the new key on an uncertain config write;
            // a later locked save can replace it if the alias is still absent.
            remove_key_file(dir, &endpoint.alias)?;
            write_new(dir, &name, format!("{key}\n").as_bytes())?;
            // Make the key's directory entry durable before any config can
            // refer to it, even if the later config directory sync fails.
            dir.sync_all()?;
        }
        let first_local = managed
            .endpoints
            .iter()
            .all(|saved| saved.provider != "local");
        let mut stored = endpoint.clone();
        stored.api_key = None;
        stored.allow_billed_chat_check = false;
        stored.enable_auto = false;
        stored.local_chat_verified = endpoint.provider == "local" && verified;
        managed.endpoints.push(stored);
        if endpoint.enable_auto && first_local && managed.auto_context.is_none() {
            managed.auto_context = managed.recommended_auto_context();
        }
        Ok(None)
    })
}

/// Deletes `openai-<alias>.key` through the held private directory, so a
/// symlink swapped into the path cannot redirect the unlink. A missing file is fine.
fn remove_key_file(dir: &File, alias: &str) -> io::Result<()> {
    let name = CString::new(format!("openai-{alias}.key")).map_err(io::Error::other)?;
    // SAFETY: `name` is a live C string scoped to the held directory FD.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } != 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::NotFound {
            return Err(error);
        }
    }
    Ok(())
}

pub(super) fn remove(config: &Path, alias: &str) -> io::Result<()> {
    write_managed(config, None, |_, managed| {
        let index = managed
            .endpoints
            .iter()
            .position(|e| e.alias == alias)
            .ok_or_else(conflict)?;
        let removed = managed.endpoints.remove(index);
        managed.excluded.retain(|name| name != alias);
        Ok((removed.provider == "openai").then_some(removed.alias))
    })
}

pub(super) fn set_auto(
    config: &Path,
    enabled: bool,
    context: Option<u32>,
    excluded: Option<Vec<String>>,
    expected_revision: Option<&str>,
) -> io::Result<()> {
    write_managed(config, expected_revision, |_, managed| {
        if let Some(excluded) = excluded {
            managed.excluded = excluded;
            managed.excluded.sort();
        }
        managed.auto_context = if enabled {
            Some(
                context
                    .or(managed.auto_context)
                    .or_else(|| managed.recommended_auto_context())
                    .ok_or_else(|| invalid("Add a local text endpoint before enabling auto."))?,
            )
        } else {
            managed.vela = None;
            None
        };
        Ok(None)
    })
}

pub(super) fn set_vela(
    config: &Path,
    settings: Option<crate::vela::Settings>,
    expected_revision: Option<&str>,
) -> io::Result<()> {
    write_managed(config, expected_revision, |_, managed| {
        if settings.is_some() && managed.auto_context.is_none() {
            return Err(invalid("Enable auto before configuring Vela."));
        }
        managed.vela = settings;
        Ok(None)
    })
}

fn write_managed(
    config: &Path,
    expected_revision: Option<&str>,
    change: impl FnOnce(&File, &mut ManagedSetup) -> io::Result<Option<String>>,
) -> io::Result<()> {
    let (path, dir) = config_directory(config)?;
    // SAFETY: flock acts on the live private directory FD. CLI and console share this lock.
    if unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = io::Error::last_os_error();
        return Err(if error.kind() == io::ErrorKind::WouldBlock {
            conflict()
        } else {
            error
        });
    }
    let (before, original) = snapshot(&dir, CONFIG, 65536)?;
    if expected_revision.is_some_and(|expected| expected != revision(&before)) {
        return Err(conflict());
    }
    let mut managed = parse_managed(&path, &before)?;
    let (_, key) = snapshot(&dir, KEY, 256)?;
    let delete_key_after_publish = change(&dir, &mut managed)?;
    let bytes = policy(&path, &managed, SetupClientLimit::LocalRoutes)?;
    let parsed = serde_yaml::from_slice(&bytes).map_err(io::Error::other)?;
    config::load_parsed(parsed)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let name =
        CString::new(format!(".config-{}.tmp", random_token()?)).map_err(io::Error::other)?;
    let staged = write_new(&dir, &name, &bytes)?.metadata()?;
    let held = dir.metadata()?;
    let (rebound_path, rebound) = config_directory(config)?;
    let rebound = rebound.metadata()?;
    // The enclosing directory is private. This checks local edits before the
    // rename; the directory lock serializes the supported CLI and web writers.
    if rebound_path != path
        || (rebound.dev(), rebound.ino()) != (held.dev(), held.ino())
        || identity(&snapshot(&dir, CONFIG, 65536)?.1) != identity(&original)
        || identity(&snapshot(&dir, KEY, 256)?.1) != identity(&key)
        || identity(&snapshot(&dir, &name, 65536)?.1) != identity(&staged)
    {
        return Err(conflict());
    }
    let fd = dir.as_raw_fd();
    // SAFETY: both names are live C strings scoped to the held private directory.
    if unsafe { libc::renameat(fd, name.as_ptr(), fd, CONFIG.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    dir.sync_all()?;
    let (rebound_path, rebound) = config_directory(config)?;
    let (published, m) = snapshot(&rebound, CONFIG, 65536)?;
    if rebound_path != path
        || published != bytes
        || (m.dev(), m.ino()) != (staged.dev(), staged.ino())
    {
        return Err(io::Error::other("Could not confirm the saved config"));
    }
    // Keep cleanup inside the same transaction so it cannot delete a key
    // installed by a successful re-add of this alias.
    if let Some(alias) = delete_key_after_publish
        && let Err(error) = remove_key_file(&dir, &alias).and_then(|()| dir.sync_all())
    {
        tracing::warn!(%error, "removed endpoint but could not confirm key file deletion");
    }
    Ok(())
}

pub(super) fn init(path: &Path) -> io::Result<()> {
    init_setup(Some(path), ROUTER_PORT, Vec::new(), false, None).map(|_| ())
}

fn initialize(path: &Path, managed: &ManagedSetup) -> io::Result<PathBuf> {
    let (root, parent) = trusted_directory(parent(path))?;
    let name = path
        .file_name()
        .ok_or_else(|| invalid("Supply a new Router setup directory"))?;
    let dir_path = root.join(name);
    // The documented startup/service command uses the absolute config path.
    crate::auth_control::validate_control_paths(&dir_path.join("config.yaml"), None)?;
    let bytes = policy(&dir_path, managed, SetupClientLimit::LocalRoutes)?;
    let key = format!("{}\n", random_token()?);
    let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
    // Publish the private policy and credential together, after both are durable.
    // The staging directory is never an accepted setup destination.
    let stage = tempfile::Builder::new()
        .prefix(".router-setup-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(&root)?;
    let stage_name = CString::new(
        stage
            .path()
            .file_name()
            .ok_or_else(|| invalid("Invalid setup staging path"))?
            .as_bytes(),
    )
    .map_err(io::Error::other)?;
    let dir = open_child(&parent, &stage_name, libc::O_DIRECTORY | libc::O_RDONLY)?;
    let created = dir.metadata()?;
    let staged_identity = fs::symlink_metadata(stage.path())?;
    if created.uid() != uid() || created.mode() & 0o077 != 0 {
        return Err(invalid(
            "Router setup directory must be private and owned by you",
        ));
    }
    if (created.dev(), created.ino()) != (staged_identity.dev(), staged_identity.ino()) {
        return Err(conflict());
    }
    dir.set_permissions(fs::Permissions::from_mode(0o700))?;
    write_new(&dir, KEY, key.as_bytes())?;
    write_new(&dir, CONFIG, &bytes)?;
    dir.sync_all()?;
    let (rebound_root, rebound_parent) = trusted_directory(&root)?;
    let held_parent = parent.metadata()?;
    let rebound_parent = rebound_parent.metadata()?;
    let staged =
        open_child(&parent, &stage_name, libc::O_DIRECTORY | libc::O_RDONLY)?.metadata()?;
    if rebound_root != root
        || (held_parent.dev(), held_parent.ino()) != (rebound_parent.dev(), rebound_parent.ino())
        || (created.dev(), created.ino()) != (staged.dev(), staged.ino())
    {
        return Err(conflict());
    }
    publish_initial(&parent, &stage_name, &name).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::new(
                error.kind(),
                format!(
                    "{} already exists; start the existing config or choose a new setup directory",
                    dir_path.display()
                ),
            )
        } else {
            error
        }
    })?;
    // The destination now owns the directory. Do not remove a replacement
    // that happens to appear later at the old staging name.
    let _ = stage.keep();
    parent.sync_all()?;
    println!("Router config: {}", dir_path.join("config.yaml").display());
    println!("Client key file: {}", dir_path.join("client.key").display());
    Ok(dir_path)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn publish_initial(parent: &File, stage: &CStr, destination: &CStr) -> io::Result<()> {
    rustix::fs::renameat_with(
        parent,
        stage,
        parent,
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn publish_initial(_parent: &File, _stage: &CStr, _destination: &CStr) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Native setup publication requires Linux or macOS",
    ))
}

fn default_setup_directory() -> io::Result<PathBuf> {
    if uid() == 0 {
        return Err(invalid(
            "Use an explicit directory for system configuration",
        ));
    }
    crate::layout::current_user_config_dir().map_err(io::Error::other)
}

fn create_default_parent(dir: &Path) -> io::Result<()> {
    let suite = dir
        .parent()
        .ok_or_else(|| invalid("Invalid Router directory"))?;
    let home = suite.parent().ok_or_else(|| invalid("Invalid user home"))?;
    let (_, parent) = trusted_directory(home)?;
    // Create the shared parent exclusively; never follow a symlink.
    if unsafe { libc::mkdirat(parent.as_raw_fd(), c".soulsteads".as_ptr(), 0o700) } != 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    let (_, shared) = trusted_directory(suite)?;
    let metadata = shared.metadata()?;
    if metadata.uid() != uid() || metadata.mode() & 0o022 != 0 {
        return Err(invalid(
            "The shared .soulsteads directory must be owned by you and writable only by you",
        ));
    }
    parent.sync_all()?;
    shared.sync_all()
}

fn allowed_port(port: u16) -> bool {
    port >= 1024 && port != 4001
}

fn parse_port(text: &str) -> io::Result<u16> {
    text.parse()
        .ok()
        .filter(|&port| allowed_port(port))
        .ok_or_else(|| invalid("Use a listener port from 1024 to 65535 other than 4001"))
}

fn init_setup(
    directory: Option<&Path>,
    port: u16,
    endpoints: Vec<FirstEndpoint>,
    auto: bool,
    context: Option<u32>,
) -> io::Result<PathBuf> {
    let mut managed = ManagedSetup {
        port,
        endpoints,
        auto_context: None,
        excluded: Vec::new(),
        vela: None,
        refresh_seconds: None,
        affinity_lease_seconds: None,
    };
    if auto {
        managed.auto_context = Some(
            context
                .or_else(|| managed.recommended_auto_context())
                .ok_or_else(|| invalid("Add a local text endpoint before enabling auto."))?,
        );
    }
    if let Some(path) = directory {
        return initialize(path, &managed);
    }
    let path = default_setup_directory()?;
    create_default_parent(&path)?;
    initialize(&path, &managed)
}

async fn discover_local(
    client: &reqwest::Client,
    base_url: &str,
) -> io::Result<Vec<serde_json::Value>> {
    if !local_endpoint_ready(client, base_url).await {
        return Err(invalid(
            "The model server did not pass GET /health. Check the address and server status.",
        ));
    }
    endpoint_models(client, base_url, false, None)
        .await
        .ok_or_else(|| invalid("The model server did not return a usable GET /v1/models catalog."))
}

struct SetupOptions<'a> {
    directory: Option<&'a Path>,
    model: Option<&'a str>,
    alias: Option<&'a str>,
    context: Option<u32>,
    lanes: usize,
    port: Option<u16>,
    stream: bool,
    tools: bool,
    append: bool,
    replace: bool,
    disable: bool,
    excluded: Option<Vec<String>>,
}

fn setup_options(args: &[String]) -> io::Result<SetupOptions<'_>> {
    let mut values = HashMap::new();
    let mut flags = HashSet::new();
    let mut args = args.iter().map(String::as_str);
    while let Some(flag) = args.next() {
        if matches!(
            flag,
            "--stream" | "--tools" | "--append" | "--replace" | "--disable" | "--include-all"
        ) {
            if !flags.insert(flag) {
                return Err(invalid(SETUP_USAGE));
            }
        } else if matches!(
            flag,
            "--directory"
                | "--model"
                | "--alias"
                | "--context"
                | "--lanes"
                | "--port"
                | "--exclude"
        ) {
            let value = args
                .next()
                .filter(|value| !value.is_empty() && !value.starts_with("--"))
                .ok_or_else(|| invalid(SETUP_USAGE))?;
            if values.insert(flag, value).is_some() {
                return Err(invalid(SETUP_USAGE));
            }
        } else {
            return Err(invalid(SETUP_USAGE));
        }
    }
    let context = values
        .get("--context")
        .map(|value| {
            value
                .parse::<u32>()
                .ok()
                .filter(|limit| (256..=2_000_000).contains(limit))
                .ok_or_else(|| invalid("Use --context with a limit from 256 to 2000000 tokens"))
        })
        .transpose()?;
    let lanes = values.get("--lanes").map_or(Ok(1), |value| {
        value
            .parse::<usize>()
            .ok()
            .filter(|count| (1..=64).contains(count))
            .ok_or_else(|| invalid("Use --lanes with a count from 1 to 64"))
    })?;
    let excluded = match (flags.contains("--include-all"), values.get("--exclude")) {
        (true, Some(_)) => return Err(invalid(SETUP_USAGE)),
        (true, None) => Some(Vec::new()),
        (false, Some(names)) => Some(names.split(',').map(str::to_owned).collect()),
        (false, None) => None,
    };
    Ok(SetupOptions {
        directory: values.get("--directory").copied().map(Path::new),
        model: values.get("--model").copied(),
        alias: values.get("--alias").copied(),
        context,
        lanes,
        port: values
            .get("--port")
            .map(|value| parse_port(value))
            .transpose()?,
        stream: flags.contains("--stream"),
        tools: flags.contains("--tools"),
        append: flags.contains("--append"),
        replace: flags.contains("--replace"),
        disable: flags.contains("--disable"),
        excluded,
    })
}

fn selected_path(directory: Option<&Path>) -> io::Result<PathBuf> {
    directory.map_or_else(default_setup_directory, |path| Ok(path.to_owned()))
}

fn check_fresh_path(path: &Path, port: u16) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} already exists; start its config, use --append or choose a new --directory",
                    path.display()
                ),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // This is a preflight only. The foreground or service process owns the listener.
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("Cannot use Router port {port}: {error}. Choose --port."),
        )
    })?;
    Ok(())
}

async fn verified_endpoint(
    client: &reqwest::Client,
    base_url: String,
    alias: String,
    port: u16,
    options: &SetupOptions<'_>,
    auto: bool,
) -> io::Result<FirstEndpoint> {
    if points_to_loopback_port(&base_url, port) {
        return Err(invalid(
            "Choose an upstream separate from the Router listener, or set --port",
        ));
    }
    let models = discover_local(client, &base_url).await?;
    let selected = match options.model {
        Some(id) => models.iter().find(|model| model["id"].as_str() == Some(id))
            .ok_or_else(|| invalid("This model is not a selectable chat candidate. Run setup discover to see the catalog."))?,
        None => match models.as_slice() {
            [only] => only,
            [] => return Err(invalid("The model catalog has no selectable chat candidates.")),
            _ => return Err(invalid("Multiple chat candidates are available. Run setup discover and pass --model to setup connect.")),
        },
    };
    let model = selected["id"]
        .as_str()
        .ok_or_else(|| invalid("Model catalog entry has no ID"))?;
    let advertised = selected["context_limit"]
        .as_u64()
        .and_then(|limit| u32::try_from(limit).ok());
    let context_limit = match (auto, options.context, advertised) {
        (true, _, Some(limit)) | (false, None, Some(limit)) => limit,
        (_, Some(limit), _) => limit,
        (_, None, None) => {
            return Err(invalid(
                "The server did not advertise a context limit. Pass a tested limit with --context.",
            ));
        }
    };
    let mut endpoint = FirstEndpoint {
        alias,
        provider: default_provider(),
        base_url,
        model: model.into(),
        context_limit,
        lanes: options.lanes,
        streaming: false,
        tools: false,
        enable_auto: false,
        api_key: None,
        allow_billed_chat_check: false,
        local_chat_verified: true,
    };
    validate_for_save(&endpoint)?;
    if !check_endpoint_chat(client, &endpoint.base_url, model, None).await {
        return Err(invalid(
            "The model did not return a valid text reply in the bounded check. Review the model and retry.",
        ));
    }
    if options.stream || auto {
        endpoint.streaming = check_endpoint_stream(client, &endpoint.base_url, model).await;
        if options.stream && !endpoint.streaming {
            return Err(invalid(
                "The model did not return a valid text stream in the bounded check.",
            ));
        }
    }
    if options.tools {
        endpoint.tools =
            crate::first_endpoint_tools::check(client, &endpoint.base_url, model).await;
        if !auto && !endpoint.tools {
            return Err(invalid(
                "The model did not return a valid tool call in the bounded check.",
            ));
        }
    }
    Ok(endpoint)
}

fn print_start(path: &Path, port: u16, alias: &str) {
    let config = path.join("config.yaml");
    let config = config.to_string_lossy().replace('\'', "'\"'\"'");
    println!("Client model alias: {alias}");
    println!("Client base URL: http://127.0.0.1:{port}/v1");
    println!("Start Router: soulsteads-router '{config}'");
}

async fn connect_local(base_url: &str, args: &[String]) -> io::Result<()> {
    let options = setup_options(args)?;
    let existing = options.append || options.replace;
    if options.disable
        || options.excluded.is_some()
        || (existing && options.port.is_some())
        || (options.append && options.replace)
    {
        return Err(invalid(SETUP_USAGE));
    }
    let path = selected_path(options.directory)?;
    let alias = options.alias.unwrap_or("local-chat").to_owned();
    let config = path.join("config.yaml");
    let (port, expected_revision) = if existing {
        let (dir_path, dir) = config_directory(&config)?;
        let before = snapshot(&dir, CONFIG, 65536)?.0;
        let managed = parse_managed(&dir_path, &before)?;
        let saved = managed
            .endpoints
            .iter()
            .find(|endpoint| endpoint.alias == alias);
        if options.replace {
            if !saved.is_some_and(|endpoint| endpoint.provider == "local") {
                return Err(invalid(
                    "Choose an existing managed local alias to replace.",
                ));
            }
        } else if saved.is_some() || (managed.auto_context.is_some() && alias == "auto") {
            return Err(invalid("Choose an alias that is not already in use."));
        }
        (managed.port, revision(&before))
    } else {
        let port = options.port.unwrap_or(ROUTER_PORT);
        check_fresh_path(&path, port)?;
        (port, String::new())
    };
    let client = discovery_client(Duration::from_secs(5)).map_err(io::Error::other)?;
    let endpoint = verified_endpoint(
        &client,
        normalize_local_url(base_url)?,
        alias,
        port,
        &options,
        false,
    )
    .await?;
    println!("Verified text chat: {}", endpoint.model);
    println!("Context limit: {} tokens", endpoint.context_limit);
    if existing {
        if options.replace {
            replace_local(&config, &endpoint, &expected_revision)?;
        } else {
            save(&config, &endpoint)?;
        }
        println!(
            "Saved {}. Restart Router to apply the change.",
            endpoint.alias
        );
    } else {
        let alias = endpoint.alias.clone();
        let path = init_setup(options.directory, port, vec![endpoint], false, None)?;
        print_start(&path, port, &alias);
    }
    Ok(())
}

async fn setup_auto(args: &[String]) -> io::Result<()> {
    let urls = args.iter().take_while(|arg| !arg.starts_with("--")).count();
    let (targets, flags) = args.split_at(urls);
    if matches!(flags, [flag] if flag == "--show") {
        if targets.len() > 1 || targets.first().is_some_and(|target| target.contains("://")) {
            return Err(invalid(SETUP_USAGE));
        }
        let path = selected_path(targets.first().map(Path::new))?;
        let (path, dir) = config_directory(&path.join("config.yaml"))?;
        let bytes = snapshot(&dir, CONFIG, 65536)?.0;
        let managed = parse_managed(&path, &bytes)?;
        let endpoints: Vec<_> = managed
            .endpoints
            .iter()
            .map(|e| {
                json!({
                    "alias": e.alias, "provider": e.provider, "context_limit": e.context_limit,
                    "streaming": e.streaming, "tools": e.tools, "lanes": e.lanes
                })
            })
            .collect();
        println!(
            "{}",
            json!({"auto":auto_status(&managed, &bytes), "endpoints":endpoints})
        );
        return Ok(());
    }
    let options = setup_options(flags)?;
    if options.alias.is_some() || options.model.is_some() || options.append || options.replace {
        return Err(invalid(SETUP_USAGE));
    }
    if targets.first().is_some_and(|target| target.contains("://")) {
        if options.disable || options.excluded.is_some() {
            return Err(invalid(SETUP_USAGE));
        }
        let path = selected_path(options.directory)?;
        let port = options.port.unwrap_or(ROUTER_PORT);
        check_fresh_path(&path, port)?;
        let mut addresses = HashSet::new();
        let mut endpoints = Vec::new();
        let client = discovery_client(Duration::from_secs(5)).map_err(io::Error::other)?;
        for (index, target) in targets.iter().enumerate() {
            let base_url = normalize_local_url(target)?;
            if !addresses.insert(base_url.clone()) {
                return Err(invalid("Each auto backend URL must be different."));
            }
            let result = verified_endpoint(
                &client,
                base_url.clone(),
                format!("local-{}", index + 1),
                port,
                &options,
                true,
            )
            .await;
            let endpoint = result
                .map_err(|error| io::Error::new(error.kind(), format!("{base_url}: {error}")))?;
            println!(
                "{}: {} (streaming {}, tools {})",
                endpoint.alias,
                endpoint.model,
                if endpoint.streaming {
                    "verified"
                } else {
                    "off"
                },
                if endpoint.tools { "verified" } else { "off" }
            );
            endpoints.push(endpoint);
        }
        if options.tools
            && !endpoints
                .iter()
                .any(|e| e.tools && options.context.is_none_or(|limit| e.context_limit >= limit))
        {
            return Err(invalid(
                "None of the eligible backends returned a valid tool call.",
            ));
        }
        let path = init_setup(options.directory, port, endpoints, true, options.context)?;
        print_start(&path, port, "auto");
    } else {
        if targets.len() > 1
            || options.directory.is_some()
            || options.port.is_some()
            || options.lanes != 1
            || options.stream
            || options.tools
            || (options.disable && (options.context.is_some() || options.excluded.is_some()))
        {
            return Err(invalid(SETUP_USAGE));
        }
        let path = selected_path(targets.first().map(Path::new))?;
        set_auto(
            &path.join("config.yaml"),
            !options.disable,
            options.context,
            options.excluded,
            None,
        )?;
        println!(
            "Saved auto {}. Restart Router to apply the change.",
            if options.disable {
                "disabled"
            } else {
                "enabled"
            }
        );
    }
    Ok(())
}

pub(super) async fn run(args: &[String]) -> io::Result<()> {
    match args {
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{SETUP_USAGE}");
            println!(
                "Discover chat candidates or verify one and create a private local Router config."
            );
            Ok(())
        }
        [command] if command == "init" => {
            init_setup(None, ROUTER_PORT, Vec::new(), false, None).map(|_| ())
        }
        [command, dir] if command == "init" && !dir.starts_with("--") => init(Path::new(dir)),
        [command, flag, port] if command == "init" && flag == "--port" => {
            init_setup(None, parse_port(port)?, Vec::new(), false, None).map(|_| ())
        }
        [command, dir, flag, port] if command == "init" && flag == "--port" => init_setup(
            Some(Path::new(dir)),
            parse_port(port)?,
            Vec::new(),
            false,
            None,
        )
        .map(|_| ()),
        [command, base_url] if command == "discover" => {
            let base_url = normalize_local_url(base_url)?;
            let client = discovery_client(Duration::from_secs(5)).map_err(io::Error::other)?;
            let models = discover_local(&client, &base_url).await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"base_url": base_url, "models": models}))?
            );
            Ok(())
        }
        [command, flag] if command == "auto" && matches!(flag.as_str(), "--help" | "-h") => {
            println!("{AUTO_HELP}");
            Ok(())
        }
        [command, options @ ..] if command == "auto" => setup_auto(options).await,
        [command, options @ ..] if command == "vela" => {
            let (directory, settings) = crate::vela::cli_settings(options)?;
            let path = selected_path(directory)?.join("config.yaml");
            let enabled = settings.is_some();
            set_vela(&path, settings, None)?;
            println!(
                "Saved Vela {}. Restart Router to apply the change.",
                if enabled { "enabled" } else { "disabled" }
            );
            Ok(())
        }
        [command, options @ ..] if command == "vela-preview" => {
            let port = match options {
                [] => crate::local_decision::DEFAULT_PORT,
                [flag, port] if flag == "--port" => parse_port(port)?,
                _ => return Err(invalid(SETUP_USAGE)),
            };
            let mut text = String::new();
            io::stdin().take(8193).read_to_string(&mut text)?;
            let preview = crate::vela::preview(port, &text).await?;
            println!("{}", serde_json::to_string_pretty(&preview)?);
            Ok(())
        }
        [command, base_url, options @ ..] if command == "connect" => {
            connect_local(base_url, options).await
        }
        [command, dir, alias, base_url, model, context_limit] if command == "add-endpoint" => {
            save_with_local_proof(
                &Path::new(dir).join("config.yaml"),
                &FirstEndpoint {
                    alias: alias.clone(),
                    provider: "local".into(),
                    base_url: base_url.clone(),
                    model: model.clone(),
                    context_limit: context_limit
                        .parse()
                        .map_err(|_| invalid("CONTEXT must be a positive tested context limit"))?,
                    lanes: 1,
                    streaming: false,
                    tools: false,
                    enable_auto: false,
                    api_key: None,
                    allow_billed_chat_check: false,
                    local_chat_verified: false,
                },
                false,
            )?;
            println!("Endpoint saved in config.yaml. Start or restart Router to activate it.");
            Ok(())
        }
        _ => Err(invalid(SETUP_USAGE)),
    }
}

#[cfg(test)]
mod openai_endpoint_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fixture_key(label: &str) -> String {
        format!("sk-fixture-{label}-placeholder")
    }

    #[test]
    fn local_replacement_preserves_alias_key_and_rejects_a_stale_revision() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let state = root.path().join("router");
        init(&state).unwrap();
        let config = state.join("config.yaml");
        let key = fs::read(state.join("client.key")).unwrap();
        let mut endpoint = FirstEndpoint {
            alias: "local-chat".into(),
            provider: "local".into(),
            base_url: "http://127.0.0.1:8000/v1".into(),
            model: "first".into(),
            context_limit: 8192,
            lanes: 2,
            streaming: true,
            tools: true,
            enable_auto: false,
            api_key: None,
            allow_billed_chat_check: false,
            local_chat_verified: false,
        };
        save(&config, &endpoint).unwrap();
        let expected = revision(&fs::read(&config).unwrap());
        endpoint.base_url = "http://127.0.0.1:8001/v1".into();
        endpoint.model = "second".into();
        replace_local(&config, &endpoint, &expected).unwrap();
        let updated = fs::read(&config).unwrap();
        endpoint.model = "third".into();
        assert_eq!(
            replace_local(&config, &endpoint, &expected)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&config).unwrap(), updated);
        assert_eq!(fs::read(state.join("client.key")).unwrap(), key);
        let endpoints = list(&config).unwrap();
        assert_eq!(endpoints.len(), 1);
        assert_eq!(endpoints[0].alias, "local-chat");
        assert_eq!(endpoints[0].model, "second");
    }

    #[test]
    fn openai_endpoint_stores_key_separately_and_removes_it() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let state = root.path().join("router");
        init(&state).unwrap();
        let config = state.join("config.yaml");
        let endpoint = FirstEndpoint {
            alias: "cloud-chat".into(),
            provider: "openai".into(),
            base_url: OPENAI_BASE_URL.into(),
            model: "gpt-test".into(),
            context_limit: 32768,
            lanes: 4,
            streaming: false,
            tools: false,
            enable_auto: false,
            api_key: Some(fixture_key("initial")),
            allow_billed_chat_check: false,
            local_chat_verified: false,
        };
        save(&config, &endpoint).unwrap();
        let config_text = fs::read_to_string(&config).unwrap();
        assert!(!config_text.contains("sk-fixture-"));
        assert!(config_text.contains("\"kind\": \"cloud\""));
        assert!(config_text.contains("\"cloud_allowed\": true"));
        let key_file = state.join("openai-cloud-chat.key");
        assert_eq!(
            fs::metadata(&key_file).unwrap().permissions().mode() & 0o077,
            0
        );
        let listed = list(&config).unwrap();
        assert_eq!(listed[0].provider, "openai");
        assert_eq!(listed[0].lanes, 4);
        assert!(listed[0].api_key.is_none());
        remove(&config, "cloud-chat").unwrap();
        assert!(!key_file.exists());
    }

    fn managed_state() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let state = root.path().join("router");
        init(&state).unwrap();
        (root, state)
    }

    fn openai(alias: &str) -> FirstEndpoint {
        FirstEndpoint {
            alias: alias.into(),
            provider: "openai".into(),
            base_url: OPENAI_BASE_URL.into(),
            model: "gpt-4o".into(),
            context_limit: 128000,
            lanes: 4,
            streaming: false,
            tools: false,
            enable_auto: false,
            api_key: Some(fixture_key("initial")),
            allow_billed_chat_check: false,
            local_chat_verified: false,
        }
    }

    fn local(alias: &str) -> FirstEndpoint {
        FirstEndpoint {
            alias: alias.into(),
            provider: "local".into(),
            base_url: "http://127.0.0.1:8000/v1".into(),
            model: "qwen".into(),
            context_limit: 32768,
            lanes: 2,
            streaming: false,
            tools: false,
            enable_auto: false,
            api_key: None,
            allow_billed_chat_check: false,
            local_chat_verified: false,
        }
    }

    #[test]
    fn managed_auto_client_limit_counts_only_distinct_local_routes_and_accepts_legacy() {
        let (_root, state) = managed_state();
        let path = state.join("config.yaml");
        let mut pool = local("pool");
        pool.lanes = 3;
        let mut direct = local("direct");
        direct.lanes = 4;
        direct.base_url = "http://127.0.0.1:8001/v1".into();
        let mut small = local("small");
        small.lanes = 5;
        small.base_url = "http://127.0.0.1:8002/v1".into();
        small.context_limit = 4096;
        for endpoint in [pool, direct, small, openai("cloud")] {
            save(&path, &endpoint).unwrap();
        }
        let configured = || config::read(&path).unwrap();
        assert_eq!(
            configured().credentials[0].max_in_flight,
            config::default_inflight()
        );

        set_auto(&path, true, Some(8192), Some(vec!["direct".into()]), None).unwrap();
        let saved = fs::read(&path).unwrap();
        let managed = parse_managed(&state, &saved).unwrap();
        assert_eq!(configured().credentials[0].max_in_flight, 12);
        assert_eq!(managed.auto_candidates(8192).count(), 1);
        let active = config::load_parsed(configured()).unwrap();
        assert_eq!(active.config.aliases["auto"].routes.len(), 1);
        assert!(active.config.aliases.contains_key("direct"));
        assert!(active.config.aliases.contains_key("small"));
        assert!(active.config.aliases.contains_key("cloud"));

        for previous in [
            SetupClientLimit::LegacyAutoPool,
            SetupClientLimit::LegacyDefault,
        ] {
            let legacy = policy(&state, &managed, previous).unwrap();
            assert_ne!(legacy, saved);
            fs::write(&path, &legacy).unwrap();
            assert!(parse_managed(&state, &legacy).is_ok());
            let before = config::load_parsed(configured()).unwrap();
            assert!(!setup_status(&path, &before).unwrap().1);
            set_auto(&path, true, None, None, None).unwrap();
            assert_eq!(fs::read(&path).unwrap(), saved);
            assert!(setup_status(&path, &before).unwrap().1);
        }

        // An explicitly authored client quota is still authoritative. The
        // managed writer must not claim or replace that separate policy.
        let mut manual: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        manual["credentials"][0]["max_in_flight"] = json!(7);
        let mut manual = serde_json::to_vec_pretty(&manual).unwrap();
        manual.push(b'\n');
        fs::write(&path, &manual).unwrap();
        assert_eq!(
            config::load_parsed(configured())
                .unwrap()
                .config
                .credentials[0]
                .max_in_flight,
            7
        );
        assert!(set_auto(&path, true, None, None, None).is_err());
        assert_eq!(fs::read(&path).unwrap(), manual);
    }

    #[tokio::test]
    async fn reserved_direct_lanes_are_available_while_auto_is_full() {
        use axum::{
            Json,
            body::Bytes,
            extract::State,
            http::{HeaderMap, StatusCode, header},
        };
        use std::sync::Arc;
        use tokio::sync::Semaphore;

        struct HeldBackend {
            url: String,
            arrived: Arc<Semaphore>,
            finish: Arc<Semaphore>,
            task: tokio::task::JoinHandle<()>,
        }
        impl Drop for HeldBackend {
            fn drop(&mut self) {
                self.task.abort();
            }
        }
        async fn backend() -> HeldBackend {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/v1", listener.local_addr().unwrap());
            let arrived = Arc::new(Semaphore::new(0));
            let finish = Arc::new(Semaphore::new(0));
            let (arrival, release) = (arrived.clone(), finish.clone());
            let app = axum::Router::new().fallback(axum::routing::post(move || {
                let (arrival, release) = (arrival.clone(), release.clone());
                async move {
                    arrival.add_permits(1);
                    release.acquire().await.unwrap().forget();
                    Json(
                        json!({"model":"qwen","choices":[{"index":0,"finish_reason":"stop",
                        "message":{"role":"assistant","content":"fixture reply"}}]}),
                    )
                }
            }));
            let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            HeldBackend {
                url,
                arrived,
                finish,
                task,
            }
        }
        async fn call(
            runtime: Arc<crate::Runtime>,
            headers: HeaderMap,
            alias: &'static str,
        ) -> axum::response::Response {
            crate::handlers::chat(State(runtime), headers, Bytes::from(json!({
                "model":alias,"messages":[{"role":"user","content":"fixture request"}],"max_tokens":16
            }).to_string())).await
        }
        async fn wait_arrival(backend: &HeldBackend, count: u32) {
            tokio::time::timeout(Duration::from_secs(3), backend.arrived.acquire_many(count))
                .await
                .expect("fixture requests reached their intended route")
                .unwrap()
                .forget();
        }

        let (pool, reserved) = (backend().await, backend().await);
        let (_root, state) = managed_state();
        let path = state.join("config.yaml");
        let mut pool_endpoint = local("pool");
        pool_endpoint.base_url = pool.url.clone();
        pool_endpoint.lanes = 3;
        let mut direct_endpoint = local("direct");
        direct_endpoint.base_url = reserved.url.clone();
        direct_endpoint.lanes = 3;
        save(&path, &pool_endpoint).unwrap();
        save(&path, &direct_endpoint).unwrap();
        set_auto(&path, true, Some(8192), Some(vec!["direct".into()]), None).unwrap();
        let key = fs::read_to_string(state.join("client.key")).unwrap();
        let app = crate::AppState::new(path.clone(), config::load(&path).unwrap()).unwrap();
        let runtime = app.current();
        for observation in runtime.observations.lock().unwrap().iter_mut() {
            observation.status = crate::RouteStatus::Serving;
            observation.checked = Some(crate::Instant::now());
            observation.qualified = Some(crate::Instant::now());
        }
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", key.trim()).parse().unwrap(),
        );
        let first: Vec<_> = (0..3)
            .map(|_| tokio::spawn(call(runtime.clone(), headers.clone(), "auto")))
            .collect();
        wait_arrival(&pool, 3).await;

        // Give one direct call the opportunity to complete while all Auto
        // slots remain held. If admission returns immediately with an error,
        // the status assertion reports the precise regression, not a timeout.
        reserved.finish.add_permits(1);
        let direct = call(runtime.clone(), headers.clone(), "direct").await;
        assert_eq!(direct.status(), StatusCode::OK);
        wait_arrival(&reserved, 1).await;

        let second: Vec<_> = (0..3)
            .map(|_| tokio::spawn(call(runtime.clone(), headers.clone(), "direct")))
            .collect();
        wait_arrival(&reserved, 3).await;
        for alias in ["auto", "direct"] {
            let response = call(runtime.clone(), headers.clone(), alias).await;
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            let body = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&body).unwrap()["error"]["code"],
                "class_capacity"
            );
        }
        pool.finish.add_permits(3);
        reserved.finish.add_permits(3);
        for task in first.into_iter().chain(second) {
            let response = tokio::time::timeout(Duration::from_secs(3), task)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
        assert_eq!(
            runtime
                .semaphores
                .iter()
                .map(|s| s.available_permits())
                .collect::<Vec<_>>(),
            [3, 3]
        );
        assert_eq!(config::read(&path).unwrap().credentials[0].max_in_flight, 6);
    }

    #[test]
    fn cloud_alias_readded_with_rotated_key_needs_restart() {
        let (_root, state) = managed_state();
        let config = state.join("config.yaml");
        let mut endpoint = openai("cloud-chat");
        save(&config, &endpoint).unwrap();
        let original_config = fs::read(&config).unwrap();
        let load = || config::load_parsed(config::read(&config).unwrap()).unwrap();
        let loaded = load();
        assert!(!setup_status(&config, &loaded).unwrap().1);

        remove(&config, &endpoint.alias).unwrap();
        save(&config, &endpoint).unwrap();
        assert_eq!(fs::read(&config).unwrap(), original_config);
        assert!(!setup_status(&config, &loaded).unwrap().1);

        remove(&config, &endpoint.alias).unwrap();
        endpoint.api_key = Some(fixture_key("rotated"));
        save(&config, &endpoint).unwrap();
        assert_eq!(fs::read(&config).unwrap(), original_config);
        let (endpoints, pending, _) = setup_status(&config, &loaded).unwrap();
        assert!(
            pending,
            "an identical config does not mean the loaded key matches"
        );
        assert!(endpoints.iter().all(|endpoint| endpoint.api_key.is_none()));
        let reloaded = load();
        assert!(!setup_status(&config, &reloaded).unwrap().1);

        fs::remove_file(state.join("openai-cloud-chat.key")).unwrap();
        assert!(setup_status(&config, &reloaded).unwrap().1);
    }

    #[test]
    fn a_leftover_key_file_does_not_block_registering_the_alias_again() {
        let (_root, state) = managed_state();
        let config = state.join("config.yaml");
        let stale = state.join("openai-cloud-chat.key");
        fs::write(&stale, format!("{}\n", fixture_key("stale"))).unwrap();
        fs::set_permissions(&stale, fs::Permissions::from_mode(0o644)).unwrap();
        save(&config, &openai("cloud-chat")).unwrap();
        assert_eq!(
            fs::read_to_string(&stale).unwrap(),
            format!("{}\n", fixture_key("initial"))
        );
        assert_eq!(
            fs::metadata(&stale).unwrap().permissions().mode() & 0o077,
            0
        );
    }

    #[test]
    fn losing_the_directory_lock_leaves_cloud_key_and_config_unchanged() {
        let (_root, state) = managed_state();
        let config = state.join("config.yaml");
        let original_policy = fs::read(&config).unwrap();
        let key_name = c"openai-cloud-chat.key";
        let original_key = b"unregistered synthetic key file\n";
        let (_, locked_dir) = config_directory(&config).unwrap();
        write_new(&locked_dir, key_name, original_key).unwrap();
        // Another managed operation owns the directory transaction.
        assert_eq!(
            unsafe { libc::flock(locked_dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0
        );
        let error = save(&config, &openai("cloud-chat")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&config).unwrap(), original_policy);
        assert_eq!(
            fs::read(state.join("openai-cloud-chat.key")).unwrap(),
            original_key
        );
    }

    #[test]
    fn saving_a_registered_alias_again_keeps_its_key() {
        let (_root, state) = managed_state();
        let config = state.join("config.yaml");
        save(&config, &openai("cloud-chat")).unwrap();
        let mut again = openai("cloud-chat");
        again.api_key = Some(fixture_key("conflicting"));
        assert!(save(&config, &again).is_err());
        assert_eq!(
            fs::read_to_string(state.join("openai-cloud-chat.key")).unwrap(),
            format!("{}\n", fixture_key("initial"))
        );
    }

    #[test]
    fn cloud_route_is_granted_by_name_to_the_setup_client() {
        let (_root, state) = managed_state();
        let config = state.join("config.yaml");
        save(&config, &local("local-chat")).unwrap();
        save(&config, &openai("cloud-chat")).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
        let credential = &value["credentials"][0];
        assert_eq!(credential["cloud_allowed"], true);
        let allowed: Vec<_> = credential["allowed_routes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r.as_str())
            .collect();
        let cloud: Vec<_> = value["routes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|route| route["kind"] == "cloud")
            .filter_map(|route| route["name"].as_str())
            .collect();
        // An empty allowed_routes means "every route" and would not reach the cloud.
        assert_eq!(cloud.len(), 1);
        assert!(
            allowed.contains(&cloud[0]),
            "{allowed:?} must name {cloud:?}"
        );
        assert_eq!(allowed.len(), 2);
    }

    #[tokio::test]
    async fn offline_cli_preserves_legacy_routes_while_managing_a_mixed_config() {
        let (_root, state) = managed_state();
        let config = state.join("config.yaml");
        let add_offline = async |alias: &str| {
            run(&[
                "add-endpoint".into(),
                state.display().to_string(),
                alias.into(),
                "http://127.0.0.1:45671/v1".into(),
                "fixture-model".into(),
                "8192".into(),
            ])
            .await
            .unwrap();
        };
        let adapter_markers = || {
            serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap()["routes"]
                .as_array().unwrap().iter().map(|r| r["adapter_version"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        add_offline("old-local").await;
        // Simulate the exact previous-version CLI format, not a hand-edited file.
        let legacy = fs::read_to_string(&config)
            .unwrap()
            .replace(VERIFIED_LOCAL_TEXT_ADAPTER, "setup-local-text");
        fs::write(&config, legacy).unwrap();
        add_offline("new-local").await;
        assert_eq!(adapter_markers(), ["setup-local-text", "setup-local-text"]);
        save(&config, &local("browser-local")).unwrap();
        assert_eq!(
            adapter_markers(),
            [
                "setup-local-text",
                "setup-local-text",
                VERIFIED_LOCAL_TEXT_ADAPTER
            ]
        );
        remove(&config, "new-local").unwrap();
        assert_eq!(
            adapter_markers(),
            ["setup-local-text", VERIFIED_LOCAL_TEXT_ADAPTER]
        );
    }

    #[test]
    fn managed_endpoints_round_trip_and_hand_edits_are_never_rewritten() {
        let (_root, state) = managed_state();
        let config = state.join("config.yaml");
        save(&config, &local("local-chat")).unwrap();
        save(&config, &openai("cloud-chat")).unwrap();
        let listed = list(&config).unwrap();
        let by_alias = |alias: &str| listed.iter().find(|e| e.alias == alias).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(by_alias("local-chat").provider, "local");
        assert_eq!(by_alias("local-chat").lanes, 2);
        assert_eq!(by_alias("cloud-chat").provider, "openai");
        assert_eq!(by_alias("cloud-chat").model, "gpt-4o");
        assert!(listed.iter().all(|e| e.api_key.is_none()));

        // An operator edit makes the file something this flow did not generate.
        let mut edited = fs::read(&config).unwrap();
        edited.extend_from_slice(b"\n");
        fs::write(&config, &edited).unwrap();
        assert!(!available(&config).unwrap());
        assert!(save(&config, &local("another")).is_err());
        assert!(remove(&config, "local-chat").is_err());
        assert_eq!(fs::read(&config).unwrap(), edited);
    }

    #[test]
    fn model_discovery_reads_context_windows_and_drops_unsafe_ids() {
        let listing = json!({"data": [
            {"id": "b-model", "max_model_len": 8192},
            {"id": "a-model", "meta": {"n_ctx": 4096}},
            {"id": "c-model", "context_length": 12},
            {"id": "d-model", "details": {"parameters": {"num_ctx": 65536}}},
            {"id": "a-model", "max_model_len": 999999},
            {"id": " padded "},
            {"id": ""},
            {"id": "bad\nid"},
            {"name": "no-id"}
        ]});
        let models = models_from_json(&listing, false);
        let summary: Vec<_> = models
            .iter()
            .map(|m| (m["id"].as_str().unwrap(), m["context_limit"].as_u64()))
            .collect();
        // Sorted and deduplicated; out-of-range windows are ignored.
        assert_eq!(
            summary,
            [
                ("a-model", Some(4096)),
                ("b-model", Some(8192)),
                ("c-model", None),
                ("d-model", Some(65536))
            ]
        );
        assert!(models_from_json(&json!({"object": "list"}), false).is_empty());
    }
}
