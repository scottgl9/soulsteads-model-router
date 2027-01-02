//! Loopback-only operator UI. Sessions do not authorize the inference listener.
use super::{
    AppState, config, dashboard,
    dashboard_accounts::{Accounts, LoginError, PasswordChange, digest, random_token},
    first_endpoint::{
        check_endpoint_chat, check_endpoint_stream, complete_probe_stream, discovery_client,
        endpoint_models, local_endpoint_ready, normalize_local_url, points_to_loopback_port,
    },
    status,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequest, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    env, io,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::Semaphore};

const COOKIE: &str = "soulsteads_router_dashboard";
const COOKIE_SCOPE: &str = "; Path=/dashboard; HttpOnly; SameSite=Strict";
const SESSION_TTL: Duration = Duration::from_secs(8 * 60 * 60);
const SESSION_LIMIT: usize = 32;
const ATTEMPT_INTERVAL: Duration = Duration::from_millis(400);
const ENDPOINT_CHECK_LIMIT: usize = 2;

#[path = "dashboard_reload.rs"]
mod reload;
#[path = "dashboard_storage.rs"]
mod storage;

struct Console {
    managed: Option<crate::managed::Managed>,
    routing_review: Option<Mutex<Option<reload::Review>>>,
    storage_reviews: crate::config_reviews::Reviews<[u8; 32], storage::Review>,
    storage_worker: Semaphore,
    direct_cookie: bool,
    first_endpoint: bool,
    first_alias: Option<String>,
    local_registration: Option<crate::local_registration::Registration>,
    endpoint_checks: Semaphore,
    manager_origin: Option<String>,
    launches: Mutex<HashMap<[u8; 32], Instant>>,
    mode: AuthMode,
    app: Arc<AppState>,
    authority: String,
    origin: String,
    accounts: Mutex<Accounts>,
    needs_setup: AtomicBool,
    sessions: Mutex<HashMap<[u8; 32], Instant>>,
    auth_worker: Arc<Semaphore>,
    next_attempt: Mutex<Instant>,
}

type Shared = Arc<Console>;

impl Console {
    fn local_port(&self) -> u16 {
        self.authority
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse().ok())
            .unwrap_or(0)
    }
    fn cookie_name(&self, headers: &HeaderMap) -> (String, bool) {
        if self.direct_cookie
            && let Some(name) = crate::loopback_cookie::for_request(
                "router",
                &self.origin,
                headers
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_bytes())),
            )
        {
            return (name, false);
        }
        (COOKIE.to_owned(), true)
    }

    fn signed_in(&self, headers: &HeaderMap) -> bool {
        let Some(key) = cookie_digest(headers, &self.cookie_name(headers).0) else {
            return false;
        };
        self.sessions.lock().is_ok_and(|sessions| {
            sessions
                .get(&key)
                .is_some_and(|deadline| *deadline > Instant::now())
        })
    }

    fn new_session(&self, headers: &HeaderMap) -> Result<HeaderValue, ()> {
        let token = random_token().map_err(|_| ())?;
        let mut sessions = self.sessions.lock().map_err(|_| ())?;
        let now = Instant::now();
        let (name, secure) = self.cookie_name(headers);
        let previous = cookie_digest(headers, &name);
        sessions.retain(|key, deadline| {
            let keep = Some(*key) != previous && *deadline > now;
            if !keep {
                storage::forget(self, *key);
            }
            keep
        });
        if sessions.len() >= SESSION_LIMIT
            && let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, deadline)| *deadline)
                .map(|(key, _)| *key)
        {
            sessions.remove(&oldest);
            storage::forget(self, oldest);
        }
        sessions.insert(session_key(&name, &token), now + SESSION_TTL);
        HeaderValue::from_str(&format!(
            "{name}={token}{COOKIE_SCOPE}{}; Max-Age={}",
            if secure { "; Secure" } else { "" },
            SESSION_TTL.as_secs()
        ))
        .map_err(|_| ())
    }
}

fn session_key(name: &str, token: &str) -> [u8; 32] {
    digest(&format!("{name}:{token}"))
}

fn cookie_digest(headers: &HeaderMap, cookie_name: &str) -> Option<[u8; 32]> {
    let mut value = None;
    for part in headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
    {
        if let Some((name, token)) = part.trim().split_once('=')
            && name == cookie_name
        {
            if value.is_some()
                || token.len() != 43
                || !token
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
            {
                return None;
            }
            value = Some(session_key(cookie_name, token));
        }
    }
    value
}

fn problem(status: StatusCode, message: &'static str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

fn unavailable() -> Response {
    problem(
        StatusCode::SERVICE_UNAVAILABLE,
        "Operator console is unavailable.",
    )
}

fn exact_header(headers: &HeaderMap, name: header::HeaderName, expected: &str) -> bool {
    let values = headers.get_all(name);
    let mut values = values.iter();
    values.next().is_some_and(|value| value == expected) && values.next().is_none()
}

async fn browser_boundary(State(console): State<Shared>, request: Request, next: Next) -> Response {
    let valid_host = exact_header(request.headers(), header::HOST, &console.authority)
        && request
            .uri()
            .authority()
            .is_none_or(|authority| authority.as_str() == console.authority);
    let write = request.method() != Method::GET && request.method() != Method::HEAD;
    let request_origin = match (request.method(), request.uri().path()) {
        (&Method::POST, "/dashboard/login/manager/issue") => false,
        (&Method::POST, "/dashboard/login/manager/redeem") => console
            .manager_origin
            .as_ref()
            .is_some_and(|origin| exact_header(request.headers(), header::ORIGIN, origin)),
        _ => !write || exact_header(request.headers(), header::ORIGIN, &console.origin),
    };
    let local_open = request.method() == Method::POST
        && request
            .uri()
            .path_and_query()
            .is_some_and(|p| p.as_str() == crate::local_registration::PATH)
        && request.uri().authority().is_none()
        && console.needs_setup.load(Ordering::Acquire)
        && console
            .local_registration
            .as_ref()
            .is_some_and(|r| r.pending())
        && crate::local_registration::permits_open(
            true,
            console.local_port(),
            request
                .headers()
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_bytes())),
        );
    let mut response = if (request.uri().path() == crate::local_registration::PATH && !local_open)
        || (!local_open && (!valid_host || !request_origin))
    {
        problem(
            StatusCode::FORBIDDEN,
            "Use the local operator console origin.",
        )
    } else if let Some(managed) = &console.managed {
        manager_request(&console, managed, request, next).await
    } else {
        next.run(request).await
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn manager_request(
    console: &Console,
    managed: &crate::managed::Managed,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if path.starts_with("/dashboard/login")
        || path == "/dashboard/setup"
        || path == "/dashboard/setup/key"
        || path == "/dashboard/auth-options"
        || path == crate::local_registration::PATH
        || request.headers().contains_key(header::AUTHORIZATION)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let logout = path == "/dashboard/logout" && request.method() == Method::POST;
    let handle = match managed
        .enter(
            request.headers(),
            request.uri(),
            request.method(),
            "/dashboard",
            logout,
            |account| {
                let current = console
                    .accounts
                    .lock()
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
                    .password_username()
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
                if current.as_deref() != Some(account) {
                    return Err(StatusCode::FORBIDDEN);
                }
                // Keep the operator cookie private so only this gate can present it.
                let cookie = console
                    .new_session(&HeaderMap::new())
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
                cookie
                    .to_str()
                    .ok()
                    .and_then(|s| s.split(';').next())
                    .map(str::to_owned)
                    .ok_or(StatusCode::SERVICE_UNAVAILABLE)
            },
        )
        .await
    {
        Ok(value) => value,
        Err(reply) => return crate::managed::private_response(reply),
    };
    if path == "/dashboard/account/credentials" {
        return if request.method() == Method::GET {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::FORBIDDEN
        }
        .into_response();
    }
    let prior = logout.then(|| request.headers().clone());
    let mut value = HeaderValue::from_str(&handle).expect("generated cookie");
    value.set_sensitive(true);
    request.headers_mut().insert(header::COOKIE, value);
    if !logout && !console.signed_in(request.headers()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut response = next.run(request).await;
    response.headers_mut().remove(header::SET_COOKIE);
    if let Some(original) = prior {
        managed.logout(&original).await;
    }
    response
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenSetup {
    ticket: String,
}
async fn open_local_setup(
    State(console): State<Shared>,
    axum::Form(form): axum::Form<OpenSetup>,
) -> Response {
    let Some(registration) = &console.local_registration else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match registration.exchange(&form.ticket) {
        Ok(Some(grant)) if grant.len() == 64 && grant.bytes().all(|b| b.is_ascii_hexdigit()) => {
            dashboard::local_setup_page(&grant)
        }
        Ok(_) => StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => unavailable(),
    }
}

async fn page(State(console): State<Shared>, headers: HeaderMap) -> Response {
    if console.signed_in(&headers) {
        return dashboard::account_page(console.first_endpoint);
    }
    let needs_setup = console.needs_setup.load(Ordering::Acquire);
    dashboard::login_page_pending(
        needs_setup,
        needs_setup
            && console
                .local_registration
                .as_ref()
                .is_some_and(|r| r.pending()),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    username: String,
    password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    username: String,
    password: String,
    code: String,
}

async fn authenticate(
    console: Shared,
    headers: HeaderMap,
    username: String,
    password: String,
    code: Option<String>,
) -> Response {
    if !console.mode.password() {
        return problem(
            StatusCode::FORBIDDEN,
            "Password authentication is disabled.",
        );
    }
    let permit = match auth_attempt(&console) {
        Ok(permit) => permit,
        Err(error) => return error,
    };
    let worker = console.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let accounts = worker.accounts.lock().map_err(|_| LoginError::Internal)?;
        match code {
            Some(code) => {
                if worker
                    .local_registration
                    .as_ref()
                    .and_then(|r| r.proof(&code))
                    .is_some()
                {
                    accounts.setup_local(&username, &password)?;
                } else {
                    accounts.setup(&code, &username, &password)?;
                }
                if let Some(registration) = &worker.local_registration {
                    registration.finish();
                }
                worker.needs_setup.store(false, Ordering::Release);
                Ok(())
            }
            None => accounts.login(&username, &password),
        }?;
        worker
            .new_session(&headers)
            .map_err(|_| LoginError::Internal)
    })
    .await;
    match result {
        Ok(Ok(cookie)) => (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response(),
        Ok(Err(LoginError::Invalid)) => problem(
            StatusCode::UNAUTHORIZED,
            "Check your sign-in or setup details and try again.",
        ),
        Ok(Err(LoginError::AlreadyConfigured)) => problem(
            StatusCode::CONFLICT,
            "Setup is complete. Reload the page to sign in.",
        ),
        _ => unavailable(),
    }
}

async fn login(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(login): Json<Login>,
) -> Response {
    authenticate(console, headers, login.username, login.password, None).await
}

async fn setup(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(setup): Json<Setup>,
) -> Response {
    authenticate(
        console,
        headers,
        setup.username,
        setup.password,
        Some(setup.code),
    )
    .await
}

async fn logout(State(console): State<Shared>, headers: HeaderMap) -> Response {
    let (name, secure) = console.cookie_name(&headers);
    if let Some(key) = cookie_digest(&headers, &name) {
        let Ok(mut sessions) = console.sessions.lock() else {
            return unavailable();
        };
        sessions.remove(&key);
        drop(sessions);
        storage::forget(&console, key);
    }
    let cookie = HeaderValue::from_str(&format!(
        "{name}={COOKIE_SCOPE}{}; Max-Age=0",
        if secure { "; Secure" } else { "" }
    ))
    .expect("fixed cookie format");
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

async fn account_settings(State(console): State<Shared>, headers: HeaderMap) -> Response {
    if setup_session(&console, &headers).is_none() {
        return problem(
            StatusCode::UNAUTHORIZED,
            "Sign in to view account settings.",
        );
    }
    if !console.mode.password() {
        return StatusCode::NO_CONTENT.into_response();
    }
    let Some(username) = console
        .accounts
        .lock()
        .ok()
        .and_then(|account| account.password_username().ok())
    else {
        return unavailable();
    };
    Json(serde_json::json!({"username": username})).into_response()
}

async fn change_owner(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(change): Json<PasswordChange>,
) -> Response {
    if !console.mode.password() {
        return problem(
            StatusCode::FORBIDDEN,
            "Password authentication is disabled.",
        );
    }
    let Some(session) = setup_session(&console, &headers) else {
        return problem(
            StatusCode::UNAUTHORIZED,
            "Sign in to change your credentials.",
        );
    };
    let permit = match auth_attempt(&console) {
        Ok(permit) => permit,
        Err(error) => return error,
    };
    let worker = console.clone();
    let changed = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let accounts = worker.accounts.lock().map_err(|_| LoginError::Internal)?;
        let mut sessions = worker.sessions.lock().map_err(|_| LoginError::Internal)?;
        if !sessions
            .get(&session)
            .is_some_and(|deadline| *deadline > Instant::now())
        {
            return Err(LoginError::Invalid);
        }
        accounts.change_password(&change)?;
        let old: Vec<_> = sessions.drain().map(|(key, _)| key).collect();
        drop(sessions);
        for key in old {
            storage::forget(&worker, key);
        }
        Ok(())
    })
    .await;
    match changed {
        Ok(Ok(())) => logout(State(console), headers).await,
        Ok(Err(LoginError::Invalid)) => problem(
            StatusCode::UNAUTHORIZED,
            "Review the current password, new username, and new password.",
        ),
        _ => unavailable(),
    }
}

async fn router_status(State(console): State<Shared>, headers: HeaderMap) -> Response {
    let signed_in = console.signed_in(&headers);
    if !signed_in && !status_key_valid(&console, &headers) {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to view router status.");
    }
    let runtime = console.app.current();
    let mut payload = status::http_status_payload(&runtime);
    if signed_in {
        if console.first_endpoint {
            payload["active_auto"] = json!(active_setup_auto(&runtime));
        }
        if console.routing_review.is_some() {
            payload["routing_reload_enabled"] = json!(true);
        }
        let config = &runtime.policy.config;
        let targets: std::collections::BTreeMap<_, _> = config
            .aliases
            .keys()
            .chain(config.codex.alias.iter())
            .chain(config.copilot.models.iter().map(|model| &model.alias))
            .filter(|alias| {
                config::concrete_routing_target(config, alias)
                    || config
                        .aliases
                        .get(*alias)
                        .is_some_and(|a| a.endpoint == config::Endpoint::Systemone)
            })
            .map(|alias| (alias, crate::routing_plan::kind_of(config, alias)))
            .collect();
        payload["routing_authoring"] = json!({"targets": targets});
    }
    Json(payload).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DraftIntent {
    Create,
    Replace,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutingDraft {
    intent: DraftIntent,
    alias: String,
    policy: config::RoutingPolicy,
}

async fn validate_routing_draft(State(console): State<Shared>, request: Request) -> Response {
    if !console.signed_in(request.headers()) {
        return problem(
            StatusCode::UNAUTHORIZED,
            "Sign in to validate routing drafts.",
        );
    }
    let Json(draft) = match Json::<RoutingDraft>::from_request(request, &console).await {
        Ok(draft) => draft,
        Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return problem(StatusCode::PAYLOAD_TOO_LARGE, "Draft exceeds 256 KiB.");
        }
        Err(_) => {
            return problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Draft has an invalid field, value, or user-text regex.",
            );
        }
    };
    let runtime = console.app.current();
    let exists = runtime
        .policy
        .config
        .routing_policies
        .contains_key(&draft.alias);
    match (draft.intent, exists) {
        (DraftIntent::Create, true) => {
            return problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                "This virtual alias already exists. Start a replacement draft to replace it.",
            );
        }
        (DraftIntent::Replace, false) => {
            return problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                "This virtual alias no longer exists. Start a new routing policy draft to create it.",
            );
        }
        _ => {}
    }
    match config::validate_routing_draft(&runtime.policy.config, &draft.alias, &draft.policy) {
        Ok(()) => {
            Json(json!({"valid": true, "policy_sha256": runtime.policy_digest})).into_response()
        }
        Err(message) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": message})),
        )
            .into_response(),
    }
}

pub(super) struct Enabled {
    pub(super) listener: TcpListener,
    router: Router,
    launch: Option<(tokio::net::UnixListener, Router)>,
}

impl Enabled {
    pub(super) async fn serve<F>(self, shutdown: impl Fn() -> F) -> io::Result<()>
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let browser = axum::serve(self.listener, self.router).with_graceful_shutdown(shutdown());
        if let Some((socket, issuer)) = self.launch {
            let issuer = axum::serve(
                socket,
                issuer.into_make_service_with_connect_info::<LaunchPeer>(),
            )
            .with_graceful_shutdown(shutdown());
            tokio::try_join!(browser, issuer)?;
        } else {
            browser.await?;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct LaunchPeer(bool);

impl
    axum::extract::connect_info::Connected<
        axum::serve::IncomingStream<'_, tokio::net::UnixListener>,
    > for LaunchPeer
{
    fn connect_info(stream: axum::serve::IncomingStream<'_, tokio::net::UnixListener>) -> Self {
        // SAFETY: geteuid takes no arguments.
        let uid = unsafe { libc::geteuid() };
        Self(stream.io().peer_cred().is_ok_and(|peer| peer.uid() == uid))
    }
}

fn launch_directory(dir: &std::path::Path) -> io::Result<()> {
    use std::{fs, os::unix::fs::MetadataExt};
    // SAFETY: geteuid takes no arguments.
    let uid = unsafe { libc::geteuid() };
    for ancestor in dir
        .ancestors()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let meta = fs::symlink_metadata(ancestor)?;
        // A root-owned sticky directory (such as /tmp) also protects the
        // next entry once that entry's trusted owner has been checked.
        let protected = meta.mode() & 0o022 == 0 || (meta.uid() == 0 && meta.mode() & 0o1000 != 0);
        if !meta.is_dir() || (meta.uid() != 0 && meta.uid() != uid) || !protected {
            return Err(io::Error::other(
                "Manager launch requires trusted, non-writable ancestors",
            ));
        }
    }
    Ok(())
}

fn setup_session(console: &Console, headers: &HeaderMap) -> Option<[u8; 32]> {
    (!headers.contains_key(header::AUTHORIZATION) && console.signed_in(headers))
        .then(|| cookie_digest(headers, &console.cookie_name(headers).0))
        .flatten()
}

fn with_setup_owner(
    console: &Console,
    session: [u8; 32],
    write: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    // Keep session revocation ordered against the durable config write.
    let sessions = console
        .sessions
        .lock()
        .map_err(|_| io::Error::other("session state unavailable"))?;
    if !sessions
        .get(&session)
        .is_some_and(|deadline| *deadline > Instant::now())
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Expired session",
        ));
    }
    write()
}

fn local_setup_url(console: &Console, base_url: &str) -> Option<String> {
    let base_url = normalize_local_url(base_url).ok()?;
    (!points_to_loopback_port(&base_url, console.app.current().policy.config.port)
        && base_url != format!("{}/v1", console.origin))
    .then_some(base_url)
}

fn invalid_local_url() -> Response {
    problem(
        StatusCode::BAD_REQUEST,
        "Use a numeric loopback or Tailnet HTTP model server URL with an explicit port, optionally ending in /v1. Choose a server separate from Router.",
    )
}

async fn first_endpoint_status(State(console): State<Shared>, headers: HeaderMap) -> Response {
    if !console.first_endpoint {
        return problem(StatusCode::NOT_FOUND, "Endpoint setup is disabled.");
    }
    if setup_session(&console, &headers).is_none() {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to set up an endpoint.");
    }
    let path = console.app.path.clone();
    let runtime = console.app.current();
    let client_base_url = format!("http://127.0.0.1:{}/v1", runtime.policy.config.port);
    let active_auto = active_setup_auto(&runtime);
    let active_config_empty =
        runtime.policy.config.routes.is_empty() && runtime.policy.config.aliases.is_empty();
    match tokio::task::spawn_blocking(move || {
        crate::first_endpoint::setup_status(&path, &runtime.policy)
    })
    .await
    {
        Ok(Ok((endpoints, pending_restart, auto))) => {
            let first_alias = (active_config_empty && endpoints.is_empty())
                .then_some(console.first_alias.as_deref())
                .flatten();
            Json(
                json!({"can_save": true, "endpoints": endpoints, "pending_restart": pending_restart,
                   "client_base_url": client_base_url, "auto": auto, "active_auto": active_auto,
                   "first_alias": first_alias}),
            )
            .into_response()
        }
        _ => Json(json!({"can_save": false, "endpoints": []})).into_response(),
    }
}

fn active_setup_auto(runtime: &crate::Runtime) -> Option<serde_json::Value> {
    let name = runtime.policy.generated_auto_alias.as_deref()?;
    let alias = runtime.policy.config.aliases.get(name)?;
    let credential = &runtime
        .policy
        .credentials
        .iter()
        .find(|credential| credential.config.name == "setup-client")?
        .config;
    if !credential.aliases.iter().any(|grant| grant == name) {
        return None;
    }
    let mut available = 0;
    let mut busy = 0;
    let mut unavailable = 0;
    for entry in alias.routes.iter().filter(|entry| entry.enabled) {
        if !credential.allowed_routes.is_empty()
            && !credential.allowed_routes.contains(&entry.route)
        {
            continue;
        }
        let Some(idx) = runtime
            .policy
            .routes
            .iter()
            .position(|route| route.config.name == entry.route)
        else {
            continue;
        };
        if runtime.semaphores[idx].is_closed() {
            unavailable += 1;
            continue;
        }
        match crate::routing::route_ineligibility(
            runtime,
            idx,
            false,
            alias.context_limit,
            crate::RequestCapabilities::default(),
        ) {
            None => available += 1,
            Some("full") => busy += 1,
            Some(_) => unavailable += 1,
        }
    }
    Some(
        json!({"available": available, "busy": busy, "unavailable": unavailable, "streaming": alias.streaming}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoSettings {
    enabled: bool,
    context_limit: Option<u32>,
    excluded: Option<Vec<String>>,
    revision: String,
}

async fn save_setup_auto(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(settings): Json<AutoSettings>,
) -> Response {
    if !console.first_endpoint {
        return problem(StatusCode::NOT_FOUND, "Endpoint setup is disabled.");
    }
    let Some(session) = setup_session(&console, &headers) else {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to configure auto.");
    };
    if settings.revision.len() != 64
        || !settings
            .revision
            .bytes()
            .all(|value| value.is_ascii_hexdigit())
        || (!settings.enabled && (settings.context_limit.is_some() || settings.excluded.is_some()))
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "Refresh endpoints and check the auto settings.",
        );
    }
    let result = tokio::task::spawn_blocking(move || {
        // Hold the session lock while publishing, as for endpoint changes.
        let sessions = console
            .sessions
            .lock()
            .map_err(|_| io::Error::other("session state unavailable"))?;
        if !sessions
            .get(&session)
            .is_some_and(|deadline| *deadline > Instant::now())
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Expired session",
            ));
        }
        crate::first_endpoint::set_auto(
            &console.app.path,
            settings.enabled,
            settings.context_limit,
            settings.excluded,
            Some(&settings.revision),
        )
    })
    .await;
    match result {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(error)) if error.kind() == io::ErrorKind::AlreadyExists => problem(
            StatusCode::CONFLICT,
            "The saved configuration changed. Refresh endpoints before saving auto.",
        ),
        Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => problem(
            StatusCode::BAD_REQUEST,
            "Choose distinct local endpoints, keep an unused auto alias and include a model that fits the context and any saved Vela preferences.",
        ),
        Ok(Err(error)) if error.kind() == io::ErrorKind::PermissionDenied => {
            problem(StatusCode::UNAUTHORIZED, "Sign in to configure auto.")
        }
        _ => unavailable(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VelaSetup {
    settings: Option<crate::vela::Settings>,
    share_last_message: bool,
    revision: String,
}

async fn save_setup_vela(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<VelaSetup>,
) -> Response {
    if !console.first_endpoint {
        return problem(StatusCode::NOT_FOUND, "Endpoint setup is disabled.");
    }
    let Some(session) = setup_session(&console, &headers) else {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to configure Vela.");
    };
    if input.settings.is_some() && !input.share_last_message {
        return problem(
            StatusCode::BAD_REQUEST,
            "Confirm sharing the latest ordinary user message with local Vela.",
        );
    }
    if input.revision.len() != 64
        || !input
            .revision
            .bytes()
            .all(|value| value.is_ascii_hexdigit())
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "Refresh endpoints before saving Vela settings.",
        );
    }
    let result = tokio::task::spawn_blocking(move || {
        with_setup_owner(&console, session, || {
            crate::first_endpoint::set_vela(
                &console.app.path,
                input.settings,
                Some(&input.revision),
            )
        })
    })
    .await;
    match result {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(error)) if error.kind() == io::ErrorKind::AlreadyExists => problem(
            StatusCode::CONFLICT,
            "The saved configuration changed. Refresh before saving Vela.",
        ),
        Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => problem(
            StatusCode::BAD_REQUEST,
            "Enable auto and choose a matching local alias for at least one Vela topic.",
        ),
        Ok(Err(error)) if error.kind() == io::ErrorKind::PermissionDenied => {
            problem(StatusCode::UNAUTHORIZED, "Sign in to configure Vela.")
        }
        _ => unavailable(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VelaPreview {
    port: u16,
    text: String,
}

async fn preview_setup_vela(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<VelaPreview>,
) -> Response {
    if !console.first_endpoint {
        return problem(StatusCode::NOT_FOUND, "Endpoint setup is disabled.");
    }
    if setup_session(&console, &headers).is_none() {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to try Vela.");
    }
    match crate::vela::preview(input.port, &input.text).await {
        Ok(preview) => Json(preview).into_response(),
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => problem(
            StatusCode::BAD_REQUEST,
            "Use a valid local port and up to 8192 bytes of test text.",
        ),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => problem(
            StatusCode::TOO_MANY_REQUESTS,
            "Local Vela is busy. Try again shortly.",
        ),
        Err(_) => problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "Local Vela did not return a usable decision.",
        ),
    }
}

async fn save_first_endpoint(
    State(console): State<Shared>,
    method: Method,
    headers: HeaderMap,
    Json(mut endpoint): Json<crate::first_endpoint::FirstEndpoint>,
) -> Response {
    if !console.first_endpoint {
        return problem(StatusCode::NOT_FOUND, "Endpoint setup is disabled.");
    }
    let Some(session) = setup_session(&console, &headers) else {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to set up an endpoint.");
    };
    let expected_revision = if method == Method::PUT {
        let Some(revision) = headers
            .get(header::IF_MATCH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix('"'))
            .and_then(|value| value.strip_suffix('"'))
            .filter(|value| {
                value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        else {
            return problem(
                StatusCode::PRECONDITION_REQUIRED,
                "Refresh endpoints before editing.",
            );
        };
        if endpoint.provider != "local" || endpoint.enable_auto {
            return invalid_endpoint_fields();
        }
        Some(revision.to_owned())
    } else {
        None
    };
    if endpoint.provider == "local" {
        let Some(base_url) = local_setup_url(&console, &endpoint.base_url) else {
            return invalid_local_url();
        };
        endpoint.base_url = base_url;
    }
    if crate::first_endpoint::validate_for_save(&endpoint).is_err() {
        return invalid_endpoint_fields();
    }
    let openai = endpoint.provider == "openai";
    if openai && !endpoint.allow_billed_chat_check {
        return problem(
            StatusCode::BAD_REQUEST,
            "Allow one potentially billed OpenAI text chat check before saving.",
        );
    }
    let Ok(check) = console.endpoint_checks.try_acquire() else {
        return endpoint_checks_busy();
    };
    let api_key = discovery_key(openai, endpoint.api_key.as_deref());
    let client = match discovery_client(Duration::from_secs(if openai { 10 } else { 5 })) {
        Ok(client) => client,
        Err(_) => return unavailable(),
    };
    // Discovery only suggests candidates. Recheck the catalog, then prove that
    // the exact requested model can return non-streaming text before writing.
    let ready = if openai {
        api_key.is_some()
    } else {
        local_endpoint_ready(&client, &endpoint.base_url).await
    };
    if !ready
        || !endpoint_models(&client, &endpoint.base_url, openai, api_key)
            .await
            .is_some_and(|models| {
                models
                    .iter()
                    .any(|model| model["id"].as_str() == Some(endpoint.model.as_str()))
            })
    {
        return problem(
            StatusCode::BAD_REQUEST,
            if openai {
                "The OpenAI key or advertised chat candidate could not be confirmed. Check live models again."
            } else {
                "The local server is not ready or no longer advertises the selected model as a chat candidate. Check live models again."
            },
        );
    }
    if !check_endpoint_chat(&client, &endpoint.base_url, &endpoint.model, api_key).await {
        return problem(
            StatusCode::BAD_REQUEST,
            "The selected model did not return a valid text chat reply in the bounded check. No endpoint was saved.",
        );
    }
    if endpoint.streaming
        && !check_endpoint_stream(&client, &endpoint.base_url, &endpoint.model).await
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "The selected model did not return a valid text stream. Review the endpoint and try again.",
        );
    }
    if endpoint.tools
        && !crate::first_endpoint_tools::check(&client, &endpoint.base_url, &endpoint.model).await
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "The selected model did not return a valid tool call. Review the endpoint and try again.",
        );
    }
    drop(check);
    let saved = tokio::task::spawn_blocking(move || {
        // Keep session revocation and file publication ordered.
        let sessions = console
            .sessions
            .lock()
            .map_err(|_| io::Error::other("session state unavailable"))?;
        if !sessions
            .get(&session)
            .is_some_and(|deadline| *deadline > Instant::now())
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Expired session",
            ));
        }
        if let Some(revision) = expected_revision {
            crate::first_endpoint::replace_local(&console.app.path, &endpoint, &revision)
        } else {
            crate::first_endpoint::save(&console.app.path, &endpoint)
        }
    })
    .await;
    match saved {
        Ok(Ok(())) if method == Method::PUT => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(())) => StatusCode::CREATED.into_response(),
        Ok(Err(error)) if error.kind() == io::ErrorKind::AlreadyExists => problem(
            StatusCode::CONFLICT,
            "The configuration changed or that alias already exists. Review config.yaml before restarting.",
        ),
        Ok(Err(error)) if error.kind() == io::ErrorKind::PermissionDenied => {
            problem(StatusCode::UNAUTHORIZED, "Sign in to set up an endpoint.")
        }
        Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => invalid_endpoint_fields(),
        _ => unavailable(),
    }
}

fn invalid_endpoint_fields() -> Response {
    problem(
        StatusCode::BAD_REQUEST,
        "Check the endpoint fields. A model alias starts with a lowercase letter or digit and can contain up to 58 lowercase letters, digits, hyphens, or underscores.",
    )
}

fn endpoint_checks_busy() -> Response {
    problem(
        StatusCode::TOO_MANY_REQUESTS,
        "Endpoint checks are busy. Try again shortly.",
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscoverEndpoint {
    base_url: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    probe: bool,
}

async fn discover_endpoint(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(mut input): Json<DiscoverEndpoint>,
) -> Response {
    if !console.first_endpoint {
        return problem(StatusCode::NOT_FOUND, "Endpoint setup is disabled.");
    }
    if setup_session(&console, &headers).is_none() {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to set up an endpoint.");
    }
    let openai = input.provider.as_deref() == Some("openai");
    if openai {
        if input.base_url != crate::first_endpoint::OPENAI_BASE_URL
            || input
                .api_key
                .as_deref()
                .is_none_or(|key| !key.starts_with("sk-") || key.len() < 20)
        {
            return problem(
                StatusCode::BAD_REQUEST,
                "Enter an OpenAI API key to check live models.",
            );
        }
    } else {
        let Some(base_url) = local_setup_url(&console, &input.base_url) else {
            return invalid_local_url();
        };
        input.base_url = base_url;
    }
    let Ok(_check) = console.endpoint_checks.try_acquire() else {
        return endpoint_checks_busy();
    };
    let client = match discovery_client(Duration::from_secs(5)) {
        Ok(client) => client,
        Err(_) => return unavailable(),
    };
    if !openai && !local_endpoint_ready(&client, &input.base_url).await {
        // A model catalog alone is not evidence that this chat endpoint can
        // serve. Do not offer those models or send it capability requests.
        return Json(json!({"healthy": false, "live": false, "models": [], "capabilities": null}))
            .into_response();
    }
    let api_key = discovery_key(openai, input.api_key.as_deref());
    let listing = endpoint_models(&client, &input.base_url, openai, api_key).await;
    let healthy = listing.is_some();
    let models = listing.unwrap_or_default();
    let capabilities = if input.probe {
        let model = input.model.clone().or_else(|| {
            models
                .first()
                .and_then(|m| m.get("id"))
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        });
        match model {
            Some(model)
                if models
                    .iter()
                    .any(|m| m.get("id").and_then(|v| v.as_str()) == Some(model.as_str())) =>
            {
                // Probes run real completions that can run past the short discovery timeout.
                match discovery_client(Duration::from_secs(30)) {
                    Ok(probe_client) => Some(
                        probe_capabilities(&probe_client, &input.base_url, &model, api_key).await,
                    ),
                    Err(_) => return unavailable(),
                }
            }
            _ => None,
        }
    } else {
        None
    };
    Json(json!({"healthy": healthy, "live": healthy && !models.is_empty(), "models": models, "capabilities": capabilities})).into_response()
}

/// The key belongs to OpenAI. A local URL is operator-supplied, so it never
/// receives one, even if the request carries a key.
fn discovery_key(openai: bool, key: Option<&str>) -> Option<&str> {
    key.filter(|_| openai)
}

/// Result of one capability test request.
enum Reply {
    /// The endpoint answered with a body.
    Body(serde_json::Value),
    /// The endpoint refused the feature request: the feature is unsupported.
    Refused,
    /// Auth failure, timeout, transport error, rate limit or server error: nothing learned.
    Unknown,
}

/// Probes a model with four small requests and reports each capability as
/// `true`, `false`, or `null` when the test could not decide (auth failure,
/// timeout, rate limit, or a reasoning model that spent its token budget).
async fn probe_capabilities(
    client: &reqwest::Client,
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
) -> serde_json::Value {
    async fn send(
        request: reqwest::RequestBuilder,
        api_key: Option<&str>,
    ) -> Option<reqwest::Response> {
        let request = match api_key {
            Some(key) => request.bearer_auth(key),
            None => request,
        };
        request.send().await.ok()
    }
    fn classify(status: reqwest::StatusCode) -> Option<Reply> {
        if status.is_success() {
            None
        } else if status.is_client_error()
            && !matches!(
                status,
                StatusCode::UNAUTHORIZED
                    | StatusCode::FORBIDDEN
                    | StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::REQUEST_TIMEOUT
            )
        {
            Some(Reply::Refused)
        } else {
            Some(Reply::Unknown)
        }
    }
    async fn post(
        client: &reqwest::Client,
        url: &str,
        body: serde_json::Value,
        api_key: Option<&str>,
    ) -> Reply {
        let Some(response) = send(client.post(url).json(&body), api_key).await else {
            return Reply::Unknown;
        };
        if let Some(reply) = classify(response.status()) {
            return reply;
        }
        response
            .json::<serde_json::Value>()
            .await
            .map_or(Reply::Unknown, Reply::Body)
    }
    // Reasoning models spend completion tokens thinking before they answer.
    let reasoning = ["o1", "o3", "o4", "gpt-5"]
        .iter()
        .any(|prefix| model == *prefix || model.starts_with(&format!("{prefix}-")));
    let budget = |base: u32| if reasoning { base.max(2048) } else { base };
    // Local models can emit reasoning before their short answer without a
    // reasoning-specific model name. Leave room without raising billed probes.
    let text_budget = budget(if api_key.is_none() { 96 } else { 16 });
    let truncated = |v: &serde_json::Value| {
        v.pointer("/choices/0/finish_reason")
            .and_then(|r| r.as_str())
            == Some("length")
    };
    // true/false when decided, null when the test could not tell.
    let verdict =
        |reply: &Reply, check: &dyn Fn(&serde_json::Value) -> bool| -> serde_json::Value {
            match reply {
                Reply::Body(v) if truncated(v) => serde_json::Value::Null,
                Reply::Body(v) if check(v) => json!(true),
                Reply::Body(_) | Reply::Refused => json!(false),
                Reply::Unknown => serde_json::Value::Null,
            }
        };
    let url = format!("{base_url}/chat/completions");
    let started = Instant::now();
    let text_request = post(
        client,
        &url,
        json!({"model":model,"messages":[{"role":"user","content":"Reply with OK"}],"max_completion_tokens":text_budget}),
        api_key,
    );
    let tools_request = post(
        client,
        &url,
        crate::first_endpoint_tools::sample(model, budget(128)),
        api_key,
    );
    let structured_request = post(
        client,
        &url,
        json!({"model":model,"messages":[{"role":"user","content":"Return {\"ok\":true}"}],"max_completion_tokens":budget(64),
        "response_format":{"type":"json_schema","json_schema":{"name":"ok","strict":true,"schema":{"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"],"additionalProperties":false}}}}),
        api_key,
    );
    let stream_request = async {
        let body = json!({"model":model,"messages":[{"role":"user","content":"Reply with OK"}],"max_completion_tokens":text_budget,"stream":true});
        let Some(response) = send(client.post(&url).json(&body), api_key).await else {
            return json!(null);
        };
        if let Some(reply) = classify(response.status()) {
            return if matches!(reply, Reply::Refused) {
                json!(false)
            } else {
                json!(null)
            };
        }
        json!(complete_probe_stream(response, None).await)
    };
    // Independent requests run together, bounding the click to one timeout.
    let (text, tools, structured, streaming) = tokio::join!(
        text_request,
        tools_request,
        structured_request,
        stream_request
    );
    let text_ok = verdict(&text, &|v| {
        v.pointer("/choices/0/message/content")
            .and_then(|content| content.as_str())
            .is_some_and(|content| content.trim().eq_ignore_ascii_case("OK"))
    });
    let tools_ok = verdict(&tools, &crate::first_endpoint_tools::called_ping);
    let structured_ok = verdict(&structured, &|v| {
        v.pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .and_then(|c| serde_json::from_str::<serde_json::Value>(c).ok())
            .is_some_and(|c| c == json!({"ok": true}))
    });
    json!({"model":model,"text":text_ok,"tools":tools_ok,"structured_output":structured_ok,"streaming":streaming,
        "latency_ms":started.elapsed().as_millis() as u64})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveEndpoint {
    alias: String,
}

async fn remove_endpoint(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<RemoveEndpoint>,
) -> Response {
    if !console.first_endpoint {
        return problem(StatusCode::NOT_FOUND, "Endpoint setup is disabled.");
    }
    let Some(session) = setup_session(&console, &headers) else {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to set up an endpoint.");
    };
    let removed = tokio::task::spawn_blocking(move || {
        let sessions = console
            .sessions
            .lock()
            .map_err(|_| io::Error::other("session state unavailable"))?;
        if !sessions
            .get(&session)
            .is_some_and(|deadline| *deadline > Instant::now())
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Expired session",
            ));
        }
        crate::first_endpoint::remove(&console.app.path, &input.alias)
    })
    .await;
    match removed {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(error)) if error.kind() == io::ErrorKind::AlreadyExists => problem(
            StatusCode::CONFLICT,
            "That endpoint is no longer in the managed setup config.",
        ),
        Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => problem(
            StatusCode::CONFLICT,
            "This endpoint is needed for routing. Add a compatible replacement or disable auto and save its settings before removing it. Check any Vela preferences too.",
        ),
        Ok(Err(error)) if error.kind() == io::ErrorKind::PermissionDenied => {
            problem(StatusCode::UNAUTHORIZED, "Sign in to set up an endpoint.")
        }
        _ => unavailable(),
    }
}

pub(super) async fn from_env(
    app: Arc<AppState>,
) -> super::dashboard_accounts::Result<Option<Enabled>> {
    let port = env::var_os("SOULSTEADS_ROUTER_DASHBOARD_PORT");
    let dir = env::var_os("SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR");
    let (port, dir) = match (port, dir) {
        (None, None) => return Ok(None),
        (Some(port), Some(dir)) => (port, PathBuf::from(dir)),
        _ => return Err(io::Error::other(
            "set both SOULSTEADS_ROUTER_DASHBOARD_PORT and SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR",
        )
        .into()),
    };
    let port: u16 = port
        .to_str()
        .and_then(|port| port.parse().ok())
        .filter(|port| *port != 0)
        .ok_or_else(|| io::Error::other("dashboard port must be between 1 and 65535"))?;
    if !dir.is_absolute()
        || dir.file_name().is_none()
        || dir
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(
            io::Error::other("dashboard state requires a dedicated absolute directory").into(),
        );
    }
    let direct_cookie = env::var_os("SOULSTEADS_ROUTER_DASHBOARD_ORIGIN").is_none();
    let (authority, origin) = console_origin(port)?;
    let mode = match env::var("SOULSTEADS_ROUTER_DASHBOARD_AUTH").as_deref() {
        Ok("key") => AuthMode::Key,
        Ok("password") => AuthMode::Password,
        Ok("both") | Err(env::VarError::NotPresent) => AuthMode::Both,
        _ => {
            return Err(
                io::Error::other("dashboard auth mode must be key, password or both").into(),
            );
        }
    };
    let manager_origin = match env::var("SOULSTEADS_ROUTER_DASHBOARD_MANAGER_ORIGIN") {
        Ok(value) if mode.key() && loopback_origin(&origin) && loopback_origin(&value)
            && value != origin => Some(value),
        Err(env::VarError::NotPresent) => None,
        _ => return Err(io::Error::other("Manager launch requires key login and a different canonical http://127.0.0.1:PORT console origin").into()),
    };
    let routing_review = match env::var("SOULSTEADS_ROUTER_DASHBOARD_ROUTING_RELOAD").as_deref() {
        Ok("1") => Some(Mutex::new(None)),
        Ok("0") | Err(env::VarError::NotPresent) => None,
        _ => return Err(io::Error::other("set dashboard routing reload to 0 or 1").into()),
    };
    let first_endpoint = env::var("SOULSTEADS_ROUTER_FIRST_ENDPOINT").as_deref() == Ok("1")
        && loopback_origin(&origin)
        && manager_origin.is_none()
        && routing_review.is_none()
        && crate::first_endpoint::available(&app.path).unwrap_or(false);
    let active_config_empty = {
        let runtime = app.current();
        runtime.policy.config.routes.is_empty() && runtime.policy.config.aliases.is_empty()
    };
    let first_alias = if first_endpoint && active_config_empty {
        first_alias_preference(env::var("SOULSTEADS_ROUTER_FIRST_ALIAS"))?
    } else {
        None
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let listener = TcpListener::bind(address).await?;
    if manager_origin.is_some() {
        launch_directory(&dir)?;
    }
    let accounts = Accounts::open(&dir)?;
    let local_owner = accounts.password_username()?;
    let managed = crate::managed::Managed::inspect(&dir, &origin, local_owner.as_deref())?;
    if managed.is_some()
        && (local_owner.is_none() || accounts.needs_setup()? || manager_origin.is_some())
    {
        return Err(io::Error::other(
            "Manager sign-in requires an enrolled named dashboard owner and HTTPS",
        )
        .into());
    }
    let require_code = match env::var("SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE").as_deref() {
        Ok("1") => true,
        Ok("0") | Err(env::VarError::NotPresent) => false,
        _ => {
            return Err(
                io::Error::other("set SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE to 0 or 1").into(),
            );
        }
    };
    let local_enabled = first_endpoint && mode.password() && !require_code;
    if accounts.is_new() && local_enabled {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| io::Error::other("random source unavailable"))?;
        let ticket: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        crate::local_registration::publish(&dir, port, &ticket, "router")?;
    }
    let local_registration = if local_enabled && accounts.needs_setup()? {
        crate::local_registration::Registration::load(&dir, port, "router")?
    } else {
        None
    };
    let needs_setup = AtomicBool::new(accounts.needs_setup()?);
    // A rejected first setup must leave local enrollment available.
    if let Some(client) = &managed {
        client.persist_required(&dir)?;
    }
    let console = Arc::new(Console {
        managed,
        routing_review,
        storage_reviews: Default::default(),
        storage_worker: Semaphore::new(1),
        direct_cookie,
        first_endpoint,
        first_alias,
        local_registration,
        endpoint_checks: Semaphore::new(ENDPOINT_CHECK_LIMIT),
        manager_origin,
        launches: Mutex::new(HashMap::new()),
        app,
        origin,
        mode,
        authority,
        accounts: Mutex::new(accounts),
        needs_setup,
        sessions: Mutex::new(HashMap::new()),
        auth_worker: Arc::new(Semaphore::new(1)),
        next_attempt: Mutex::new(Instant::now()),
    });
    let launch = if console.manager_origin.is_some() {
        let (socket, _) = crate::auth_control::bind_control_socket(dir.join("launch.sock"))?;
        let issuer = Router::new()
            .route("/dashboard/login/manager/issue", post(issue_manager_launch))
            .with_state(console.clone());
        Some((socket, issuer))
    } else {
        None
    };
    let router = Router::new()
        .route(
            crate::local_registration::PATH,
            post(open_local_setup).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/", get(|| async { Redirect::to("/dashboard") }))
        .route("/dashboard", get(page))
        .route("/dashboard/auth-options", get(auth_options))
        .route("/dashboard/setup/key", post(setup_key))
        .route("/dashboard/login/key", post(login_key))
        .route(
            "/dashboard/login/manager/redeem",
            post(redeem_manager_launch),
        )
        .route("/dashboard/setup", post(setup))
        .route("/dashboard/login", post(login))
        .route("/dashboard/logout", post(logout))
        .route(
            "/dashboard/account/credentials",
            get(account_settings)
                .post(change_owner)
                .layer(DefaultBodyLimit::max(20480)),
        )
        .route("/dashboard/status", get(router_status))
        .route(
            "/dashboard/setup/endpoints",
            get(first_endpoint_status)
                .post(save_first_endpoint)
                .put(save_first_endpoint)
                .delete(remove_endpoint),
        )
        .route(
            "/dashboard/setup/endpoints/discover",
            post(discover_endpoint),
        )
        .route("/dashboard/setup/auto", post(save_setup_auto))
        .route("/dashboard/setup/vela", post(save_setup_vela))
        .route("/dashboard/routing/reload", post(reload::handle))
        .route("/dashboard/storage/status", get(storage::status))
        .route("/dashboard/storage/apply", post(storage::apply))
        .route("/dashboard/storage/cancel", post(storage::cancel))
        .route("/favicon.svg", get(dashboard::favicon))
        .route("/favicon.png", get(dashboard::product_tile))
        .route("/assets/dashboard.css", get(dashboard::css))
        .route("/assets/dashboard.js", get(dashboard::javascript))
        .route("/assets/dashboard-login.js", get(dashboard::login_script))
        .route("/assets/config-storage.js", get(dashboard::storage_script))
        .route("/assets/config-storage.css", get(dashboard::storage_css))
        .layer(DefaultBodyLimit::max(4096))
        .route(
            "/dashboard/storage/preview",
            post(storage::preview).layer(DefaultBodyLimit::max(128 * 1024)),
        )
        .route(
            "/dashboard/setup/vela/preview",
            post(preview_setup_vela).layer(DefaultBodyLimit::max(56 * 1024)),
        )
        .route(
            "/dashboard/routing/validate",
            post(validate_routing_draft).layer(DefaultBodyLimit::max(256 * 1024)),
        )
        .layer(middleware::from_fn_with_state(
            console.clone(),
            browser_boundary,
        ))
        .with_state(console);
    Ok(Some(Enabled {
        listener,
        router,
        launch,
    }))
}

fn first_alias_preference(value: Result<String, env::VarError>) -> io::Result<Option<String>> {
    match value {
        Err(env::VarError::NotPresent) => Ok(None),
        Ok(alias)
            if alias != "auto"
                && alias.len() <= 58
                && alias
                    .bytes()
                    .next()
                    .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                && alias.bytes().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(&c)
                }) =>
        {
            Ok(Some(alias))
        }
        _ => Err(io::Error::other(
            "SOULSTEADS_ROUTER_FIRST_ALIAS must be a lowercase alias of 1 to 58 letters, digits, hyphens or underscores, excluding auto",
        )),
    }
}

#[cfg(test)]
#[test]
fn first_alias_preference_accepts_only_usable_aliases() {
    assert_eq!(
        first_alias_preference(Err(env::VarError::NotPresent)).unwrap(),
        None
    );
    assert_eq!(
        first_alias_preference(Ok("local-chat".into()))
            .unwrap()
            .as_deref(),
        Some("local-chat")
    );
    for invalid in ["", "auto", "Bad", "-bad", "a.b", &"a".repeat(59)] {
        assert!(
            first_alias_preference(Ok(invalid.into())).is_err(),
            "{invalid}"
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuthMode {
    Key,
    Password,
    Both,
}

impl AuthMode {
    fn key(self) -> bool {
        self != Self::Password
    }
    fn password(self) -> bool {
        self != Self::Key
    }
}

pub(super) fn console_origin(port: u16) -> io::Result<(String, String)> {
    let Ok(raw) = env::var("SOULSTEADS_ROUTER_DASHBOARD_ORIGIN") else {
        if env::var_os("SOULSTEADS_ROUTER_DASHBOARD_ORIGIN").is_some() {
            return Err(io::Error::other("invalid dashboard origin"));
        }
        let authority = format!("127.0.0.1:{port}");
        return Ok((authority.clone(), format!("http://{authority}")));
    };
    let bad = || io::Error::other("dashboard origin must be a canonical HTTPS origin");
    let url = reqwest::Url::parse(&raw).map_err(|_| bad())?;
    let origin = url.origin().ascii_serialization();
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || raw != origin
    {
        return Err(bad());
    }
    Ok((origin.trim_start_matches("https://").to_owned(), origin))
}

async fn auth_options(State(console): State<Shared>) -> Response {
    let (key, password) = if console.needs_setup.load(Ordering::Acquire) {
        (true, true)
    } else {
        let Some(methods) = console
            .accounts
            .lock()
            .ok()
            .and_then(|accounts| accounts.configured_methods().ok())
        else {
            return unavailable();
        };
        methods
    };
    Json(serde_json::json!({"key": key && console.mode.key(), "password": password && console.mode.password()}))
        .into_response()
}

#[derive(serde::Deserialize)]
struct KeySetup {
    code: String,
    verifier: Option<[u8; 32]>,
    password_login: Option<Login>,
}

#[derive(serde::Deserialize)]
struct KeyLogin {
    key: String,
}

fn auth_attempt(console: &Console) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
    let limited = || {
        problem(
            StatusCode::TOO_MANY_REQUESTS,
            "Wait a moment and try again.",
        )
    };
    let permit = console
        .auth_worker
        .clone()
        .try_acquire_owned()
        .map_err(|_| limited())?;
    let mut next = console.next_attempt.lock().map_err(|_| unavailable())?;
    let now = Instant::now();
    if *next > now {
        return Err(limited());
    }
    *next = now + ATTEMPT_INTERVAL;
    Ok(permit)
}

async fn setup_key(State(console): State<Shared>, Json(setup): Json<KeySetup>) -> Response {
    if !console.mode.key() || (setup.password_login.is_some() && !console.mode.password()) {
        return problem(StatusCode::FORBIDDEN, "This onboarding method is disabled.");
    }
    if !console.needs_setup.load(Ordering::Acquire) {
        return problem(StatusCode::CONFLICT, "Operator already configured.");
    }
    let permit = match auth_attempt(&console) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let Some(verifier) = setup.verifier.filter(|v| *v != [0; 32]) else {
        return problem(StatusCode::BAD_REQUEST, "A saved key verifier is required.");
    };
    let worker = console.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let accounts = worker.accounts.lock().map_err(|_| LoginError::Internal)?;
        let login = setup
            .password_login
            .as_ref()
            .map(|p| (p.username.as_str(), p.password.as_str()));
        accounts.setup_key(&setup.code, login, verifier)?;
        if let Some(registration) = &worker.local_registration {
            registration.finish();
        }
        worker.needs_setup.store(false, Ordering::Release);
        Ok::<(), LoginError>(())
    })
    .await;
    match result {
        Ok(Ok(())) => StatusCode::CREATED.into_response(),
        Ok(Err(LoginError::Invalid)) => problem(
            StatusCode::UNAUTHORIZED,
            "Invalid setup code or account details.",
        ),
        Ok(Err(LoginError::AlreadyConfigured)) => {
            problem(StatusCode::CONFLICT, "Operator already configured.")
        }
        _ => unavailable(),
    }
}

fn dashboard_key_valid(console: &Console, key: &str) -> bool {
    console.mode.key()
        && console
            .accounts
            .try_lock()
            .is_ok_and(|accounts| accounts.login_key(key).is_ok())
}

fn status_key_valid(console: &Console, headers: &HeaderMap) -> bool {
    let mut entries = headers.get_all(header::AUTHORIZATION).iter();
    let Some(first) = entries.next() else {
        return false;
    };
    if entries.next().is_some() {
        return false;
    }
    first
        .to_str()
        .ok()
        .and_then(|s| s.strip_prefix("Bearer "))
        .is_some_and(|key| dashboard_key_valid(console, key))
}

async fn login_key(
    State(console): State<Shared>,
    headers: HeaderMap,
    Json(login): Json<KeyLogin>,
) -> Response {
    if !console.mode.key() {
        return problem(StatusCode::FORBIDDEN, "Key login is disabled.");
    }
    let _permit = match auth_attempt(&console) {
        Ok(p) => p,
        Err(e) => return e,
    };
    if !dashboard_key_valid(&console, &login.key) {
        return problem(StatusCode::UNAUTHORIZED, "Invalid operator key.");
    }
    match console.new_session(&headers) {
        Ok(cookie) => (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response(),
        Err(()) => unavailable(),
    }
}

// The initial adapter is deliberately same-machine only. Do not infer trust
// from localhost names, forwarded hosts or private IP ranges.
fn loopback_origin(origin: &str) -> bool {
    origin
        .strip_prefix("http://127.0.0.1:")
        .is_some_and(|port| {
            port.parse::<u16>()
                .is_ok_and(|number| number != 0 && number != 80 && number.to_string() == port)
        })
}

const LAUNCH_TTL: Duration = Duration::from_secs(20);
const LAUNCH_LIMIT: usize = 32;

async fn issue_manager_launch(
    State(console): State<Shared>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<LaunchPeer>,
    headers: HeaderMap,
) -> Response {
    if !peer.0
        || headers.contains_key(header::ORIGIN)
        || !exact_header(&headers, header::HOST, &console.authority)
    {
        return problem(StatusCode::FORBIDDEN, "Use the local launch socket.");
    }
    let _permit = match auth_attempt(&console) {
        Ok(permit) => permit,
        Err(error) => return error,
    };
    if !status_key_valid(&console, &headers) {
        return problem(StatusCode::UNAUTHORIZED, "Invalid console operator key.");
    }
    let Ok(ticket) = random_token() else {
        return unavailable();
    };
    let Ok(mut launches) = console.launches.lock() else {
        return unavailable();
    };
    let now = Instant::now();
    launches.retain(|_, expires| *expires > now);
    if launches.len() >= LAUNCH_LIMIT {
        return problem(StatusCode::TOO_MANY_REQUESTS, "Wait and try again.");
    }
    launches.insert(digest(&ticket), now + LAUNCH_TTL);
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"ticket": ticket})),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchTicket {
    ticket: String,
}

async fn redeem_manager_launch(
    State(console): State<Shared>,
    headers: HeaderMap,
    axum::Form(form): axum::Form<LaunchTicket>,
) -> Response {
    let Some(origin) = console.manager_origin.as_ref() else {
        return unavailable();
    };
    let redeemed = {
        let Ok(mut launches) = console.launches.lock() else {
            return unavailable();
        };
        form.ticket.len() == 43
            && form
                .ticket
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            && launches
                .remove(&digest(&form.ticket))
                .is_some_and(|expires| expires > Instant::now())
    };
    let mut response = if !redeemed {
        problem(
            StatusCode::UNAUTHORIZED,
            "This launch expired or was already used.",
        )
    } else {
        match console.new_session(&headers) {
            Ok(cookie) => (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response(),
            Err(()) => unavailable(),
        }
    };
    let headers = response.headers_mut();
    if let Ok(origin) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
        HeaderValue::from_static("true"),
    );
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    response
}

#[cfg(test)]
mod manager_launch_tests {
    use super::loopback_origin;

    // Exercise the production dashboard listener in isolation when the test
    // environment cannot start the separate inference/control listeners.
    // The test harness is not built into the installed router.
    #[tokio::test]
    #[ignore = "disposable browser fixture; started explicitly by cross-product QA"]
    async fn serve_dashboard_fixture() {
        let path = std::path::PathBuf::from(std::env::var_os("ROUTER_FIXTURE_POLICY").unwrap());
        let policy = crate::config::load(&path).unwrap();
        let app = std::sync::Arc::new(crate::AppState::new(path, policy).unwrap());
        let dashboard = super::from_env(app).await.unwrap().unwrap();
        dashboard.serve(std::future::pending).await.unwrap();
    }

    #[test]
    fn only_canonical_explicit_loopback_origins() {
        assert!(loopback_origin("http://127.0.0.1:7310"));
        let fixture_userinfo = format!("{}{}@invalid.test", "http://", "127.0.0.1:7310");
        for bad in [
            "http://localhost:7310",
            "http://127.0.0.1:0",
            "http://127.0.0.1:80",
            "http://127.0.0.1:07310",
            "http://127.0.0.1:7310/",
            "https://127.0.0.1:7310",
            &fixture_userinfo,
        ] {
            assert!(!loopback_origin(bad), "{bad}");
        }
    }
}

#[cfg(test)]
mod capability_probe_tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[test]
    fn only_openai_discovery_carries_a_key() {
        assert_eq!(discovery_key(true, Some("sk-x")), Some("sk-x"));
        assert_eq!(discovery_key(false, Some("sk-x")), None);
        assert_eq!(discovery_key(true, None), None);
    }

    /// Serves canned chat completions and records the Authorization header and
    /// the completion-token budget of every request.
    async fn serve(
        behaviour: fn(&serde_json::Value) -> (StatusCode, serde_json::Value),
    ) -> (String, Arc<StdMutex<Vec<(Option<String>, u64)>>>) {
        serve_with_stream(
            behaviour,
            concat!(
                "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"OK\"}}]}\n\n",
                "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n",
            ),
            "Text/Event-Stream; charset=utf-8",
        )
        .await
    }

    async fn serve_with_stream(
        behaviour: fn(&serde_json::Value) -> (StatusCode, serde_json::Value),
        stream: &'static str,
        media_type: &'static str,
    ) -> (String, Arc<StdMutex<Vec<(Option<String>, u64)>>>) {
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let log = seen.clone();
        let app = Router::new().route(
            "/v1/chat/completions",
            post(
                move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let log = log.clone();
                    async move {
                        let auth = headers
                            .get(header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_owned);
                        log.lock()
                            .unwrap()
                            .push((auth, body["max_completion_tokens"].as_u64().unwrap_or(0)));
                        let (status, payload) = behaviour(&body);
                        if body["stream"] == true && status.is_success() {
                            return ([(header::CONTENT_TYPE, media_type)], stream).into_response();
                        }
                        (status, Json(payload)).into_response()
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{address}/v1"), seen)
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
    }

    fn capable(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
        if body.get("tools").is_some() {
            return (
                StatusCode::OK,
                json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[{"id":"1","type":"function","function":{"name":"ping","arguments":"{}"}}]}}]}),
            );
        }
        if body.get("response_format").is_some() {
            return (
                StatusCode::OK,
                json!({"choices":[{"finish_reason":"stop","message":{"content":"{\"ok\":true}"}}]}),
            );
        }
        (
            StatusCode::OK,
            json!({"choices":[{"finish_reason":"stop","message":{"content":"OK"}}]}),
        )
    }

    #[tokio::test]
    async fn incomplete_or_non_sse_responses_do_not_prove_streaming() {
        for (media_type, frames) in [
            ("text/plain", "data: [DONE]\n\n"),
            (
                "text/event-stream",
                "data: {\"error\":{\"message\":\"not streaming\"}}\n\ndata: [DONE]\n\n",
            ),
            (
                "text/event-stream",
                "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"OK\"}}]}\n\n",
            ),
            (
                "text/event-stream",
                "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
            ),
        ] {
            let (base, _) = serve_with_stream(capable, frames, media_type).await;
            let result = probe_capabilities(&client(), &base, "qwen", None).await;
            assert!(result["streaming"].is_null(), "{result}");
            assert_eq!(result["text"], true);
        }
    }

    #[tokio::test]
    async fn mismatched_probe_outputs_do_not_prove_capabilities() {
        fn wrong(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            let message = if body.get("tools").is_some() {
                json!({"tool_calls":[{"type":"function","function":{"name":"wrong","arguments":"{}"}}]})
            } else if body.get("response_format").is_some() {
                json!({"content":"{\"ok\":\"true\"}"})
            } else {
                json!({"content":"","reasoning_content":"still thinking"})
            };
            (
                StatusCode::OK,
                json!({"choices":[{"finish_reason":"stop","message":message}]}),
            )
        }
        let (base, _) = serve(wrong).await;
        let result = probe_capabilities(&client(), &base, "qwen", None).await;
        for feature in ["text", "tools", "structured_output"] {
            assert_eq!(result[feature], false, "{result}");
        }
        assert_eq!(result["streaming"], true);
    }

    #[tokio::test]
    async fn incomplete_text_is_unknown_and_wrong_completed_text_is_not_a_pass() {
        fn partial(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            if body.get("tools").is_none() && body.get("response_format").is_none() {
                return (
                    StatusCode::OK,
                    json!({"choices":[{"finish_reason":"length","message":{"content":"O"}}]}),
                );
            }
            capable(body)
        }
        fn unrelated(_: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            (
                StatusCode::OK,
                json!({"choices":[{"finish_reason":"stop","message":{"content":"unrelated"}}]}),
            )
        }
        let (base, _) = serve(partial).await;
        assert!(probe_capabilities(&client(), &base, "qwen", None).await["text"].is_null());
        let (base, _) = serve(unrelated).await;
        assert_eq!(
            probe_capabilities(&client(), &base, "qwen", None).await["text"],
            false
        );
    }

    #[tokio::test]
    async fn short_local_probes_leave_room_for_reasoning_before_text() {
        let (base, seen) = serve(capable).await;
        probe_capabilities(&client(), &base, "qwen", None).await;
        assert!(seen.lock().unwrap().iter().all(|(_, budget)| *budget >= 64));
    }

    #[tokio::test]
    async fn tool_probe_requires_a_usable_call_id() {
        fn without_id(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            let (status, mut reply) = capable(body);
            if let Some(call) = reply.pointer_mut("/choices/0/message/tool_calls/0") {
                call.as_object_mut().unwrap().remove("id");
            }
            (status, reply)
        }
        let (base, _) = serve(without_id).await;
        let result = probe_capabilities(&client(), &base, "qwen", None).await;
        assert_eq!(result["tools"], false, "{result}");
    }

    #[tokio::test]
    async fn a_capable_model_reports_every_capability() {
        let (base, seen) = serve(capable).await;
        let result = probe_capabilities(&client(), &base, "gpt-4o", Some("sk-test")).await;
        assert_eq!(
            (
                &result["text"],
                &result["tools"],
                &result["structured_output"],
                &result["streaming"]
            ),
            (&json!(true), &json!(true), &json!(true), &json!(true))
        );
        assert!(
            seen.lock()
                .unwrap()
                .iter()
                .all(|(auth, _)| auth.as_deref() == Some("Bearer sk-test"))
        );
    }

    #[tokio::test]
    async fn cloud_save_check_sends_one_bounded_model_qualified_text_request() {
        use super::{check_endpoint_chat, discovery_client};

        fn snapshot(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            let requested = body["model"].as_str().unwrap();
            assert_eq!(
                *body,
                json!({"model": requested, "messages": [{"role": "user", "content": "Reply with OK"}],
                    "stream": false, "max_completion_tokens": 128})
            );
            (
                StatusCode::OK,
                json!({"model":"gpt-4o-2024-08-06","choices":[{"finish_reason":"stop",
                    "message":{"role":"assistant","content":"OK"}}]}),
            )
        }
        let client = discovery_client(Duration::from_secs(5)).unwrap();
        for (model, accepted) in [("gpt-4o", true), ("gpt-4o-mini", false)] {
            let (base, seen) = serve(snapshot).await;
            assert_eq!(
                check_endpoint_chat(&client, &base, model, Some("sk-test")).await,
                accepted
            );
            assert_eq!(
                *seen.lock().unwrap(),
                [(Some("Bearer sk-test".into()), 128)]
            );
        }
    }

    #[tokio::test]
    async fn no_credential_is_sent_when_none_is_given() {
        let (base, seen) = serve(capable).await;
        probe_capabilities(&client(), &base, "qwen", None).await;
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert!(seen.iter().all(|(auth, _)| auth.is_none()));
    }

    #[tokio::test]
    async fn a_refusal_is_unsupported_but_a_server_error_is_unknown() {
        fn refuses_tools(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            if body.get("tools").is_some() {
                return (StatusCode::BAD_REQUEST, json!({"error":"no tools"}));
            }
            if body.get("response_format").is_some() {
                return (StatusCode::TOO_MANY_REQUESTS, json!({"error":"slow down"}));
            }
            capable(body)
        }
        let (base, _) = serve(refuses_tools).await;
        let result = probe_capabilities(&client(), &base, "qwen", None).await;
        assert_eq!(result["text"], true);
        assert_eq!(
            result["tools"], false,
            "a 400 means the feature is unsupported"
        );
        assert!(
            result["structured_output"].is_null(),
            "a rate limit says nothing about support"
        );
    }

    #[tokio::test]
    async fn auth_failures_leave_capability_probes_inconclusive() {
        fn denied(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            let status = if body["stream"] == true || body.get("response_format").is_some() {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::UNAUTHORIZED
            };
            (status, json!({"error": "access denied"}))
        }
        let (base, seen) = serve(denied).await;
        let result = probe_capabilities(&client(), &base, "gpt-4o", Some("sk-test")).await;
        assert_eq!(seen.lock().unwrap().len(), 4);
        for feature in ["text", "tools", "structured_output", "streaming"] {
            assert_eq!(
                result.get(feature),
                Some(&json!(null)),
                "{feature}: {result}"
            );
        }
    }

    #[tokio::test]
    async fn a_reasoning_model_that_runs_out_of_budget_is_unknown_not_unsupported() {
        fn thinks_too_long(body: &serde_json::Value) -> (StatusCode, serde_json::Value) {
            if body.get("tools").is_some() || body.get("response_format").is_some() {
                return (
                    StatusCode::OK,
                    json!({"choices":[{"finish_reason":"length","message":{"content":""}}]}),
                );
            }
            capable(body)
        }
        let (base, seen) = serve(thinks_too_long).await;
        let result = probe_capabilities(&client(), &base, "o3-mini", None).await;
        assert!(
            result["tools"].is_null() && result["structured_output"].is_null(),
            "{result}"
        );
        assert!(
            seen.lock()
                .unwrap()
                .iter()
                .all(|(_, budget)| *budget >= 2048),
            "reasoning models need room to think"
        );
        let (base, seen) = serve(capable).await;
        probe_capabilities(&client(), &base, "gpt-4o", None).await;
        assert!(
            seen.lock()
                .unwrap()
                .iter()
                .any(|(_, budget)| *budget <= 128),
            "other models keep the small, cheap budget"
        );
    }
}
