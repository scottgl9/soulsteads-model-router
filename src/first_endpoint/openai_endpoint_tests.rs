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
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["adapter_version"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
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
