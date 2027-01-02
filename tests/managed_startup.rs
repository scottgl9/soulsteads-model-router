//! Verify managed sign-in against the real dashboard and a disposable owner.
use std::{fs, net::TcpListener, os::unix::fs::PermissionsExt, process::Stdio, time::Duration};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

const ROUTER: &str = env!("CARGO_BIN_EXE_soulsteads-router");
const ORIGIN: &str = "https://router.example";

#[tokio::test]
async fn only_a_ready_dashboard_commits_managed_sign_in() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("router");
    let state = root.join("dashboard");
    let profile = state.join("manager-auth.json");
    let marker = state.join("manager-auth.required");
    let inference = TcpListener::bind("127.0.0.1:0").unwrap();
    let dashboard = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = dashboard.local_addr().unwrap().port();
    let init = Command::new(ROUTER)
        .args(["setup", "init"])
        .arg(&root)
        .arg("--port")
        .arg(inference.local_addr().unwrap().port().to_string())
        .output()
        .await
        .unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    drop((inference, dashboard));

    let mut router = Command::new(ROUTER);
    router
        .kill_on_drop(true)
        .current_dir(&root)
        .arg("./config.yaml")
        .env_clear()
        .env("HOME", tmp.path())
        .env("SOULSTEADS_ROUTER_DASHBOARD_PORT", port.to_string())
        .env("SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR", &state)
        .env("SOULSTEADS_ROUTER_DASHBOARD_ORIGIN", ORIGIN)
        .stdout(Stdio::null());

    let url = format!("http://127.0.0.1:{port}/dashboard");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let start = async |cmd: &mut Command, managed: bool| {
        let mut child = cmd.spawn().unwrap();
        timeout(Duration::from_secs(10), async {
            loop {
                assert!(child.try_wait().unwrap().is_none(), "dashboard exited");
                if let Ok(response) = client
                    .get(&url)
                    .header("Host", "router.example")
                    .send()
                    .await
                {
                    assert_eq!(response.status(), 200);
                    assert_eq!(
                        response
                            .text()
                            .await
                            .unwrap()
                            .contains("/auth/manager/start"),
                        managed
                    );
                    return;
                }
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("dashboard did not start");
        child
    };
    let reject = async |cmd: &mut Command, expected: &str| {
        let result = timeout(Duration::from_secs(10), cmd.output())
            .await
            .expect("unexpected startup")
            .unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(expected),
            "{result:?}"
        );
    };
    let install = || {
        let config = serde_json::json!({
            "manager_origin": "https://manager.example", "product_origin": ORIGIN,
            "issuer": "manager.studio", "client_id": "router", "team": "studio",
            "client_secret": uuid::Uuid::new_v4().simple().to_string(),
            "principals": [{"subject": uuid::Uuid::new_v4(), "account": "alex"}]
        });
        fs::write(&profile, config.to_string()).unwrap();
        fs::set_permissions(&profile, fs::Permissions::from_mode(0o600)).unwrap();
    };

    start(&mut router, false).await.kill().await.unwrap();
    install();
    reject(&mut router, "enrolled named dashboard owner").await;
    assert!(
        !marker.try_exists().unwrap(),
        "rejected setup blocked enrollment"
    );
    fs::remove_file(&profile).unwrap();

    let mut local = start(&mut router, false).await;
    let code = fs::read_to_string(state.join("setup-code")).unwrap();
    let response = client.post(format!("{url}/setup"))
        .header("Host", "router.example").header("Origin", ORIGIN)
        .json(&serde_json::json!({"code": code.trim(), "username":"alex", "password":"disposable fixture password"}))
        .send().await.unwrap();
    assert_eq!(response.status(), 204);
    local.kill().await.unwrap();

    install();
    for _ in 0..2 {
        let mut managed = start(&mut router, true).await;
        assert!(marker.is_file());
        managed.kill().await.unwrap();
    }
    fs::remove_file(&profile).unwrap();
    reject(&mut router, "Invalid or missing private manager-auth.json").await;
    assert!(marker.is_file());
}
