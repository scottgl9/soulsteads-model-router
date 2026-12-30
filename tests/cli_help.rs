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

#[test]
fn setup_auto_help_describes_new_and_saved_configurations() {
    let short = run(&["setup", "auto", "-h"]);
    let long = run(&["setup", "auto", "--help"]);

    for output in [&short, &long] {
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
    assert_eq!(short.stdout, long.stdout);
    let help = String::from_utf8_lossy(&long.stdout);
    assert!(help.contains("setup auto BASE_URL [BASE_URL ...] [--directory DIR]"));
    assert!(
        help.contains(
            "setup auto [DIR] [--context TOKENS] [--exclude ALIAS,ALIAS | --include-all]"
        )
    );
    assert!(help.contains("setup auto [DIR] [--show | --disable]"));
    assert!(help.contains("reserved for direct requests"));
    assert!(help.contains("auto model ID"));
    assert!(!help.contains("setup connect"));
}
