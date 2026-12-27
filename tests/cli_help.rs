use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_soulsteads-router"))
        .args(args)
        .output()
        .expect("router binary should run")
}

#[test]
fn short_help_flag_matches_long_help() {
    let short = run(&["-h"]);
    let long = run(&["--help"]);

    assert!(short.status.success(), "-h should succeed: {short:?}");
    assert_eq!(short.stdout, long.stdout);
    assert!(short.stderr.is_empty(), "unexpected stderr: {short:?}");
    assert!(String::from_utf8_lossy(&short.stdout).contains("Usage:"));
}

#[test]
fn status_help_never_treats_the_flag_as_a_configuration_file() {
    for flag in ["-h", "--help"] {
        let output = run(&["status", flag]);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty());
        assert!(String::from_utf8_lossy(&output.stdout).contains("status [CONFIG.yaml] [--json]"));
    }
}
