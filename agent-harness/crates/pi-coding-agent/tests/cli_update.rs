//! `update --self` is off in ALX, and `PI_TIMING`, through the binary.

use crate::cli_support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use cli_support::{isolate, mock_server, setup, text_body};

/// Run `executable` in `root/work` with the agent directory `root/agent` and `envs`.
async fn run(executable: PathBuf, root: &Path, args: &[&str], envs: &[(&str, String)]) -> Output {
    let mut command = Command::new(executable);
    // Online, for the local servers, but without inherited credentials for real providers.
    isolate(&mut command, root)
        .env_remove("PI_OFFLINE")
        .args(args)
        .current_dir(root.join("work"))
        .env("CARGO_HOME", root.join("cargo-home"))
        .env_remove("PI_TIMING")
        .stdin(Stdio::null());
    for (name, value) in envs {
        command.env(name, value);
    }
    // A fresh copy can be briefly busy on Linux while a sibling test's fork still holds its
    // write descriptor (ETXTBSY); that clears as soon as the fork execs, so retry.
    tokio::task::spawn_blocking(move || {
        for _ in 0..100 {
            match command.output() {
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                result => return result.unwrap(),
            }
        }
        command.output().unwrap()
    })
    .await
    .unwrap()
}

fn pi_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_alxa-core"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// ALX does its own updates: none of the self-update spellings fetches or replaces anything.
#[tokio::test(flavor = "multi_thread")]
async fn update_says_to_run_alx_update() {
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    for args in [&["update"][..], &["update", "self"], &["update", "pi"], &["update", "--self"]] {
        let output = run(pi_binary(), root.path(), args, &[]).await;
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(text(&output.stderr).contains("run `alx update`"), "{args:?}: {}", text(&output.stderr));
    }
    let all = run(pi_binary(), root.path(), &["update", "--all"], &[]).await;
    assert_eq!(all.status.code(), Some(0), "{}", text(&all.stderr));
    let help = run(pi_binary(), root.path(), &["update", "--help"], &[]).await;
    let help = text(&help.stdout);
    assert!(help.contains("alx update") && !help.contains("Update pi"), "{help}");
}

#[tokio::test(flavor = "multi_thread")]
async fn timings_go_to_stderr_and_json_mode_keeps_stdout_for_events() {
    let root = tempfile::tempdir().unwrap();
    let (url, _) = mock_server(vec![text_body("Hello"), text_body("Again")]).await;
    setup(root.path(), &url);
    let args = ["--model", "mock-model", "--mode", "json", "--no-session", "-p", "Hi"];
    let output = run(pi_binary(), root.path(), &args, &[("PI_TIMING", "1".into())]).await;
    assert!(output.status.success(), "stderr: {}", text(&output.stderr));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("Startup Timings: main") && stderr.contains("createRuntime"), "{stderr}");
    assert_eq!(stderr.matches("Startup Timings: main").count(), 1, "{stderr}");
    let labels: Vec<&str> = stderr
        .split("Startup Timings: main ---\n")
        .nth(1)
        .unwrap()
        .lines()
        .take_while(|line| !line.contains("TOTAL"))
        .filter_map(|line| line.trim().split(':').next())
        .collect();
    let expected = [
        "parseArgs",
        "runMigrations",
        "createSessionManager",
        "createRuntime",
        "createAgentSessionRuntime",
        "readPipedStdin",
        "prepareInitialMessage",
        "initTheme",
        "resolveModelScope",
        "createAgentSession",
    ];
    assert_eq!(labels, expected, "{stderr}");
    let stdout = text(&output.stdout);
    assert!(stdout.lines().all(|line| serde_json::from_str::<serde_json::Value>(line).is_ok()), "{stdout}");

    let output = run(pi_binary(), root.path(), &args, &[]).await;
    assert!(output.status.success(), "stderr: {}", text(&output.stderr));
    assert!(!text(&output.stderr).contains("Startup Timings"), "timings are off by default");

    std::fs::write(root.path().join("work/timed.ts"), "export default function () {}\n").unwrap();
    let with_extension = ["-e", "./timed.ts", "--model", "mock-model", "--mode", "json", "--no-session", "-p", "Hi"];
    let output = run(pi_binary(), root.path(), &with_extension, &[("PI_TIMING", "1".into())]).await;
    assert!(output.status.success(), "stderr: {}", text(&output.stderr));
    let stderr = text(&output.stderr);
    let extensions = stderr.split("--- Startup Timings: extensions ---\n").nth(1).expect(&stderr);
    let import = extensions.find("timed.ts module import: ").expect(extensions);
    let factory = extensions.find("timed.ts factory: ").expect(extensions);
    assert!(import < factory, "{extensions}");
}
