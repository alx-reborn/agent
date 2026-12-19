//! `ALXA_*` variables work like the `PI_*` ones and win over them; help shows only `ALXA_*`.

use std::process::Command;

fn alxa(home: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_alxa"))
        .env_clear()
        .env("HOME", home)
        .env("PI_OFFLINE", "1")
        .env("PI_CODING_AGENT_DIR", home.join("from-pi"))
        .env("ALXA_CODING_AGENT_DIR", home.join("from-alxa"))
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn an_alxa_variable_wins_over_the_pi_one() {
    let home = tempfile::tempdir().unwrap();
    let report = alxa(home.path(), &["doctor", "--json"]);
    assert!(report.contains("from-alxa"), "{report}");
    assert!(!report.contains("from-pi"), "{report}");
}

#[test]
fn help_names_no_pi_variable() {
    let home = tempfile::tempdir().unwrap();
    let help = alxa(home.path(), &["--help"]);
    assert!(help.contains("ALXA_OFFLINE"), "{help}");
    let left: Vec<_> =
        help.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|word| word.starts_with("PI_")).collect();
    assert!(left.is_empty(), "{left:?}");
}
