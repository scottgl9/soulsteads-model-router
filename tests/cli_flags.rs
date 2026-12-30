use std::process::Command;

fn run(args: &[&str], directory: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_soulsteads-router"))
        .args(args)
        .current_dir(directory)
        .output()
        .expect("run router CLI")
}

#[test]
fn help_and_version_work_without_a_configuration() {
    let directory = tempfile::tempdir().unwrap();
    let help = run(&["--help"], directory.path());
    let version = run(&["--version"], directory.path());
    for result in [&help, &version] {
        assert!(result.status.success(), "{result:?}");
        assert!(result.stderr.is_empty(), "{result:?}");
    }
    let help_text = String::from_utf8(help.stdout).unwrap();
    assert!(help_text.contains("soulsteads-router CONFIG.yaml"));
    assert!(help_text.contains("--check-config CONFIG.yaml"));
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim_end(),
        concat!("soulsteads-router ", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(directory.path().read_dir().unwrap().count(), 0);
}

#[test]
fn a_positional_path_still_loads_the_configuration() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("fixture.yaml"), "not: [valid").unwrap();
    let output = run(&["fixture.yaml"], directory.path());
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("config parse:")
    );
}

#[test]
fn accepts_named_config_for_validation_and_reports_stopped_status() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let key = directory.path().join("fixture.key");
    std::fs::write(&key, b"fixture-only-router-credential\n").unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let config = "fixture with spaces.yaml";
    std::fs::write(
        directory.path().join(config),
        serde_json::to_vec(&serde_json::json!({
            "bind":"127.0.0.1","listener_mode":"loopback","port":43121,
            "routes":[],"aliases":{},
            "credentials":[{"name":"fixture","class":"test","aliases":[],"key_file":key}],
        }))
        .unwrap(),
    )
    .unwrap();
    let equals = format!("--config={config}");
    for args in [
        &["--check-config", config][..],
        &["--config", config, "--check-config"][..],
        &["--check-config", "--config", config][..],
        &[equals.as_str(), "--check-config"][..],
    ] {
        let output = run(args, directory.path());
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            "soulsteads-router configuration valid"
        );
        assert!(output.stderr.is_empty());
    }
    for args in [
        &["--config", "--check-config"][..],
        &["--config", config, "--config", config][..],
        &["status", "--config", config, config][..],
    ] {
        let output = run(args, directory.path());
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("configuration path")
        );
    }
    let stopped = run(&["status", "--json", "--config", config], directory.path());
    assert!(!stopped.status.success());
    assert!(
        String::from_utf8(stopped.stderr)
            .unwrap()
            .contains("Start Router with the same configuration")
    );
}
