//! Runs the real binary against a stand-in Central on this machine.

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
};

use serde_json::Value;
use tungstenite::{
    Message, accept_hdr,
    handshake::server::{Request, Response},
};

const TOKEN: &str = "secret-token-123";

fn alx(home: &PathBuf) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_alx"));
    command.env("ALX_HOME", home);
    command
}

fn login(home: &PathBuf, url: &str) -> std::process::Output {
    let mut child = alx(home)
        .args(["login", url])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{TOKEN}").unwrap();
    child.wait_with_output().unwrap()
}

fn fresh_home(name: &str) -> PathBuf {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&home);
    home
}

#[test]
fn login_saves_a_private_file_and_warns_on_plain_http() {
    use std::os::unix::fs::PermissionsExt;
    let home = fresh_home("login");
    let output = login(&home, "http://desk:4000");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("warning"));
    let file = home.join("node.json");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(std::fs::read_to_string(file).unwrap().contains(TOKEN));
    let output = login(&home, "http://localhost:4000");
    assert!(output.stderr.is_empty());
}

#[test]
fn connects_answers_reconnects_and_stops_on_unsupported_version() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let home = fresh_home("run");
    assert!(login(&home, &url).status.success());
    let child = alx(&home)
        .arg("run")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let accept = || {
        let (stream, _) = listener.accept().unwrap();
        #[allow(clippy::result_large_err)]
        let check = |request: &Request, response: Response| {
            assert_eq!(request.uri().path(), "/node/websocket");
            assert_eq!(request.headers()["x-alx-token"], TOKEN);
            Ok(response)
        };
        accept_hdr(stream, check).unwrap()
    };
    let next = |socket: &mut tungstenite::WebSocket<std::net::TcpStream>| -> Value {
        serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap()
    };

    let mut socket = accept();
    let hello = next(&mut socket);
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["os"], "linux");
    assert_eq!(hello["version"], env!("CARGO_PKG_VERSION"));
    let send = |socket: &mut tungstenite::WebSocket<_>, text: &str| {
        socket.send(Message::text(text)).unwrap();
    };
    send(
        &mut socket,
        r#"{"v":1,"type":"welcome","heartbeat_seconds":1}"#,
    );
    let stats = next(&mut socket);
    assert_eq!(stats["type"], "stats");
    assert!(stats["memory_total_kb"].as_u64().unwrap() > 0);
    assert_eq!(next(&mut socket)["type"], "ping");
    // The second reading has a CPU share to tell.
    assert!(next(&mut socket)["cpu_percent"].as_u64().unwrap() <= 100);
    send(&mut socket, r#"{"v":1,"type":"ping","id":7}"#);
    let pong = std::iter::repeat_with(|| next(&mut socket))
        .find(|m| m["type"] == "pong")
        .unwrap();
    assert_eq!(pong, serde_json::json!({"v":1,"type":"pong","id":7}));
    drop(socket);

    let mut socket = accept();
    assert_eq!(next(&mut socket)["type"], "hello");
    send(
        &mut socket,
        r#"{"v":1,"type":"error","reason":"unsupported_version"}"#,
    );

    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    let stdout: Vec<String> = BufReader::new(&output.stdout[..])
        .lines()
        .map(Result::unwrap)
        .collect();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stdout.len(), 3, "{stdout:?}");
    assert!(stdout[1].starts_with("connected to "), "{stdout:?}");
    assert!(stdout[2].ends_with("retrying in 1 s"), "{stdout:?}");
    assert!(stderr.contains("update alx"), "{stderr}");
    assert!(!stdout.concat().contains(TOKEN) && !stderr.contains(TOKEN));
}

#[test]
fn an_account_is_private_listed_without_secrets_and_given_to_the_agent() {
    use std::os::unix::fs::PermissionsExt;
    let home = fresh_home("account");
    let add = |name: &str, provider: &str| {
        let mut child = alx(&home)
            .args(["account", "add", name, "--provider", provider])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "sk-ant-fake-key").unwrap();
        child.wait_with_output().unwrap()
    };
    assert!(add("work", "anthropic").status.success());
    assert!(
        !add("work", "anthropic").status.success(),
        "must not overwrite"
    );
    assert!(
        add("work", "minimax").status.success(),
        "a second provider joins"
    );
    assert!(!add("work", "nope").status.success());
    let dir = home.join("accounts/work");
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("auth.json")), 0o600);

    let list = alx(&home).args(["account", "list"]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&list.stdout),
        "work: anthropic (api_key), minimax (api_key)\n"
    );

    // A stand-in agent that prints where it was told to find its credentials.
    let agent = home.join("agent.sh");
    std::fs::write(
        &agent,
        "#!/bin/sh\ncat \"$PI_CODING_AGENT_DIR/auth.json\"\necho \"$@\"\nexit 7\n",
    )
    .unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = alx(&home)
        .env("ALX_AGENT_BIN", &agent)
        .args(["agent", "run", "work", "--", "-p", "hi"])
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(7));
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(out.contains("sk-ant-fake-key") && out.contains("minimax") && out.contains("-p hi"));
    assert_eq!(mode(&dir.join("auth.json")), 0o600);

    assert!(
        alx(&home)
            .args(["account", "remove", "work"])
            .status()
            .unwrap()
            .success()
    );
    assert!(!dir.exists());
    assert!(
        !alx(&home)
            .args(["agent", "run", "work"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn login_starts_the_agent_and_check_reports_each_provider() {
    use std::os::unix::fs::PermissionsExt;
    let home = fresh_home("login-check");
    let dir = home.join("accounts/sub");
    // Stand-in agent: `auth check` answers by provider; otherwise it "logs in" a Claude subscription.
    let agent = home.join("agent.sh");
    let script = r#"#!/bin/sh
if [ "$1" = auth ]; then
  case "$4" in missing) echo '{"status":"not_ready"}';; *) echo '{"status":"ready"}';; esac
else
  echo "agent started in $PI_CODING_AGENT_DIR"
  echo '{"anthropic":{"type":"oauth","refresh":"r","access":"a","expires":1}}' > "$PI_CODING_AGENT_DIR/auth.json"
fi
"#;
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(&agent, script).unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();

    let login = alx(&home)
        .env("ALX_AGENT_BIN", &agent)
        .args(["account", "login", "sub"])
        .output()
        .unwrap();
    assert!(login.status.success());
    let out = String::from_utf8_lossy(&login.stdout);
    assert!(
        out.contains("/login") && out.contains("agent started in"),
        "{out}"
    );
    assert!(out.contains("anthropic: a new oauth entry"), "{out}");
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);

    let list = alx(&home).args(["account", "list"]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&list.stdout),
        "sub: anthropic (oauth)\n"
    );
    // The same provider with an API key is refused: the entry would be replaced.
    let mut add = alx(&home)
        .args(["account", "add", "sub"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(add.stdin.take().unwrap(), "sk-ant-key").unwrap();
    assert!(!add.wait_with_output().unwrap().status.success());

    let check = alx(&home)
        .env("ALX_AGENT_BIN", &agent)
        .args(["account", "check", "sub"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&check.stdout),
        "anthropic: expired\n"
    );

    // A login that saves nothing leaves no new account behind.
    std::fs::write(&agent, "#!/bin/sh\n").unwrap();
    let none = alx(&home)
        .env("ALX_AGENT_BIN", &agent)
        .args(["account", "login", "empty"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&none.stdout).contains("nothing new"));
    assert!(!home.join("accounts/empty").exists());
}
