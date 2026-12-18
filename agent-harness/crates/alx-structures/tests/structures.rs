//! What each structure chooses, observed in running sessions: the runtime (`/new`, `/resume`,
//! `/fork`, `/clone`, `/import`), a child session an extension creates, and the `alxa` binary.
//! Everything runs offline against the faux provider, in a temporary directory.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use alx_structures::STRUCTURES;
use pi_ai::auth::InMemoryCredentialStore;
use pi_ai::env::EnvLookup;
use pi_ai::providers::faux::{FauxProvider, FauxResponse};
use pi_ai::register_api_provider;
use pi_coding_agent::agent_session::{AgentSessionRuntime, ForkPosition, Structure};
use pi_coding_agent::app::{AppOptions, create_app_runtime};
use pi_coding_agent::session::SessionManager;
use pi_coding_agent::settings::SettingsManager;
use serde_json::{Value, json};
use tempfile::TempDir;

fn structure(name: &str) -> Structure {
    STRUCTURES.iter().find(|(known, _)| *known == name).expect("a known structure").1
}

/// No provider keys: sessions see only the faux model.
struct NoEnv;

impl EnvLookup for NoEnv {
    fn var(&self, _: &str) -> Option<String> {
        None
    }
}

struct World {
    root: TempDir,
    provider: Arc<FauxProvider>,
    cwd: PathBuf,
    agent_dir: PathBuf,
}

impl World {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        pi_ai::env::set_child_process_env("PI_OFFLINE", "1");
        let root = tempfile::tempdir().unwrap();
        let (cwd, agent_dir) = (root.path().join("work"), root.path().join("agent"));
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(&agent_dir).unwrap();
        let api = format!("faux-structures-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let models = json!({"providers": {"local": {"baseUrl": "http://127.0.0.1:9/v1", "api": api,
            "apiKey": "test-key", "models": [{"id": "tiny"}]}}});
        std::fs::write(agent_dir.join("models.json"), models.to_string()).unwrap();
        let provider = FauxProvider::new((0..40).map(|_| FauxResponse::text("answer")).collect::<Vec<_>>());
        register_api_provider(api, provider.clone());
        Self { root, provider, cwd, agent_dir }
    }

    fn sessions(&self) -> PathBuf {
        self.agent_dir.join("sessions")
    }

    fn options(&self, name: &str) -> AppOptions {
        let mut options = AppOptions {
            agent_dir: self.agent_dir.clone(),
            settings: Some(Arc::new(SettingsManager::in_memory(
                json!({"defaultProvider": "local", "defaultModel": "tiny"}),
            ))),
            credentials: Some(Arc::new(InMemoryCredentialStore::new(BTreeMap::new()))),
            credential_env: Some(Arc::new(NoEnv)),
            structure: structure(name),
            ..AppOptions::default()
        };
        options.resources.home = Some(self.root.path().to_path_buf());
        options.resources.context_files_ceiling = Some(self.root.path().to_path_buf());
        options
    }

    async fn runtime(&self, options: AppOptions, manager: SessionManager) -> AgentSessionRuntime {
        let runtime = create_app_runtime(options, manager).await.unwrap();
        let model = runtime.session().model().expect("a model");
        assert!(model.api.starts_with("faux"), "not the faux model: {}/{}", model.provider, model.id);
        runtime
    }

    /// Every session file anywhere in the world, with its content.
    fn session_files(&self) -> BTreeMap<PathBuf, String> {
        fn walk(dir: &Path, found: &mut BTreeMap<PathBuf, String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|extension| extension == "jsonl") {
                    found.insert(path.clone(), std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(self.root.path(), &mut found);
        found
    }

    /// A session file written by the default structure, outside the session directory.
    async fn saved_session(&self) -> PathBuf {
        let dir = self.root.path().join("saved");
        let runtime = self.runtime(self.options("default"), SessionManager::create(&self.cwd, Some(&dir))).await;
        runtime.session().prompt("saved question", Vec::new()).await.unwrap();
        let file = runtime.session().session_file().unwrap();
        runtime.dispose().await;
        file
    }
}

/// A prompt in the current session, which the model must get.
async fn turn(world: &World, runtime: &AgentSessionRuntime, text: &str) {
    let before = world.provider.requests().len();
    runtime.session().prompt(text, Vec::new()).await.unwrap();
    assert_eq!(world.provider.requests().len(), before + 1, "{text}");
}

fn first_user_id(runtime: &AgentSessionRuntime) -> String {
    runtime.session().user_messages_for_forking()[0].0.clone()
}

/// A prompt in the first session and in every kind of session that can replace it. Returns the
/// session file of each.
async fn every_kind_of_session(world: &World, name: &str, saved: &Path) -> Vec<(&'static str, Option<PathBuf>)> {
    let imported = world.root.path().join("imported.jsonl");
    std::fs::copy(saved, &imported).unwrap();
    let manager = SessionManager::create(&world.cwd, Some(&world.sessions()));
    let runtime = world.runtime(world.options(name), manager).await;
    let mut files = Vec::new();
    let mut record = |kind, runtime: &AgentSessionRuntime| files.push((kind, runtime.session().session_file()));

    turn(world, &runtime, "first").await;
    record("startup", &runtime);
    runtime.new_session(None, None).await.unwrap();
    turn(world, &runtime, "after new").await;
    record("new", &runtime);
    runtime.fork(&first_user_id(&runtime), ForkPosition::Before).await.unwrap();
    turn(world, &runtime, "after fork").await;
    record("fork", &runtime);
    runtime.clone_session().await.unwrap();
    turn(world, &runtime, "after clone").await;
    record("clone", &runtime);
    runtime.switch_session(saved, None).await.unwrap();
    assert_eq!(first_user_message(&runtime), "saved question", "the saved session was read");
    turn(world, &runtime, "after resume").await;
    record("resume", &runtime);
    runtime.import_from_jsonl(&imported, None).await.unwrap();
    turn(world, &runtime, "after import").await;
    record("import", &runtime);
    runtime.dispose().await;
    files
}

fn first_user_message(runtime: &AgentSessionRuntime) -> String {
    runtime.session().user_messages_for_forking()[0].1.clone()
}

#[test]
fn the_names_are_unique_and_include_the_default() {
    let names: BTreeSet<&str> = STRUCTURES.iter().map(|(name, _)| *name).collect();
    assert_eq!(names.len(), STRUCTURES.len());
    assert_eq!(names, BTreeSet::from(["default", "no-session"]));
}

#[tokio::test]
async fn the_default_structure_records_every_session() {
    let world = World::new();
    let saved = world.saved_session().await;
    let before = world.session_files();
    for (kind, file) in every_kind_of_session(&world, "default", &saved).await {
        assert!(file.is_some_and(|file| file.exists()), "{kind} has a session file");
    }
    let after = world.session_files();
    assert!(after.len() > before.len() + 1, "{:?}", after.keys());
    assert!(after[&saved].contains("after resume"));
}

#[tokio::test]
async fn no_session_writes_and_changes_no_session_file() {
    let world = World::new();
    let saved = world.saved_session().await;
    // `every_kind_of_session` makes this copy; make it first so the comparison includes it.
    std::fs::copy(&saved, world.root.path().join("imported.jsonl")).unwrap();
    let before = world.session_files();
    for (kind, file) in every_kind_of_session(&world, "no-session", &saved).await {
        assert_eq!(file, None, "{kind}");
    }
    assert_eq!(world.session_files(), before);
    // A session in memory has no session folder: a copy by `/import` would land where the process runs.
    assert!(!Path::new("imported.jsonl").exists(), "/import copied the file");
    assert_eq!(std::fs::read_dir(&world.cwd).unwrap().count(), 0, "nothing was written to the project");
}

/// An extension command that runs a prompt in a child session with a session folder of its own.
async fn run_child(world: &World, name: &str) -> Option<usize> {
    let folder = world.root.path().join("child-sessions");
    let extension = world.root.path().join("child.ts");
    let source = format!(
        "import {{ createAgentSession, SessionManager, SettingsManager }} from '@earendil-works/pi-coding-agent';
export default (pi) => pi.registerCommand('child', {{ handler: async (_args, ctx) => {{
  const {{ session }} = await createAgentSession({{ model: ctx.model, tools: [],
    sessionManager: SessionManager.create(ctx.cwd, {folder}), settingsManager: SettingsManager.inMemory({{}}) }});
  await session.prompt('from the child');
  session.dispose();
}} }});
",
        folder = json!(folder.display().to_string())
    );
    std::fs::write(&extension, source).unwrap();
    let mut options = world.options(name);
    options.resources.extension_sources = vec![extension.display().to_string()];
    let runtime = world.runtime(options, SessionManager::in_memory(&world.cwd)).await;
    let session = runtime.session();
    session.bind_extensions(Default::default()).await;
    session.prompt("/child", Vec::new()).await.unwrap();
    assert_eq!(world.provider.requests().len(), 1, "the child prompted the model");
    runtime.dispose().await;
    std::fs::read_dir(folder).ok().map(|entries| entries.count())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_session_of_the_default_structure_is_recorded() {
    assert_eq!(run_child(&World::new(), "default").await, Some(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_session_gets_the_structure_of_its_parent() {
    assert_eq!(run_child(&World::new(), "no-session").await.unwrap_or(0), 0);
}

fn command(world: &World, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_alxa"));
    command.env_clear().env("HOME", world.root.path()).env("PI_OFFLINE", "1");
    command.env("PI_CODING_AGENT_DIR", &world.agent_dir).current_dir(&world.cwd);
    command.args(args);
    command
}

fn alxa(world: &World, args: &[&str]) -> std::process::Output {
    command(world, args).stdin(Stdio::null()).output().unwrap()
}

#[test]
fn an_unknown_structure_is_an_error_that_lists_the_names() {
    let output = alxa(&World::new(), &["--structure", "nope", "-p", "hi"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unknown structure \"nope\". Structures: default, no-session"), "{stderr}");
}

#[tokio::test]
async fn the_binary_refuses_to_fork_without_persistence() {
    let world = World::new();
    let saved = world.saved_session().await;
    let before = world.session_files();
    let output = alxa(&world, &["--structure", "no-session", "--fork", &saved.display().to_string(), "-p", "hi"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Cannot fork a session"), "{stderr}");
    assert_eq!(world.session_files(), before);
}

/// `--name` is recorded before the session exists, so it has its own way around the structure.
#[tokio::test]
async fn the_binary_names_a_session_file_only_with_persistence() {
    let world = World::new();
    let saved = world.saved_session().await;
    let original = std::fs::read_to_string(&saved).unwrap();
    let session = saved.display().to_string();
    let rename =
        |structure| alxa(&world, &["--structure", structure, "--session", &session, "--name", "renamed", "-p"]);

    let output = rename("no-session");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), original);

    let output = rename("default");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(std::fs::read_to_string(&saved).unwrap().contains("renamed"));
}

/// A running `alxa` that is spoken to in JSON lines (RPC and ACP).
struct Lines {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Lines {
    fn start(world: &World, args: &[&str]) -> Self {
        let mut child = command(world, args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (input, output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Self { child, input, output }
    }

    /// Send `message` and read up to the answer with its `id`.
    fn request(&mut self, message: Value) -> Value {
        writeln!(self.input, "{message}").unwrap();
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "alxa stopped before answering {message}");
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == message["id"] && answer.get("method").is_none() {
                return answer;
            }
        }
    }

    fn end(mut self) {
        drop(self.input);
        self.child.wait().unwrap();
    }
}

/// The binary hands the structure to its runtime: a session file opened while it runs, not at
/// startup, is left alone too.
#[tokio::test]
async fn the_binary_applies_the_structure_to_sessions_opened_over_rpc() {
    for (structure, recorded) in [("no-session", false), ("default", true)] {
        let world = World::new();
        let saved = world.saved_session().await;
        let original = std::fs::read_to_string(&saved).unwrap();
        let mut alxa = Lines::start(
            &world,
            &["--structure", structure, "--provider", "local", "--model", "tiny", "--mode", "rpc"],
        );
        let switch = json!({"id": "1", "type": "switch_session", "sessionPath": saved});
        assert_eq!(alxa.request(switch)["success"], true);
        let rename = json!({"id": "2", "type": "set_session_name", "name": "renamed"});
        assert_eq!(alxa.request(rename)["success"], true);
        alxa.end();
        assert_eq!(std::fs::read_to_string(&saved).unwrap() != original, recorded, "{structure}");
    }
}

/// An OpenAI-compatible model on loopback that always answers `answer`.
fn model_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if header.trim().is_empty() {
                    break;
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let chunk = json!({"id": "c", "object": "chat.completion.chunk",
                "choices": [{"index": 0, "delta": {"content": "answer"}, "finish_reason": "stop"}]});
            let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close";
            write!(reader.get_mut(), "{head}\r\n\r\n{body}").unwrap();
        }
    });
    port
}

#[test]
fn the_binary_applies_the_structure_to_acp_sessions() {
    for (structure, recorded) in [("no-session", 0), ("default", 1)] {
        let world = World::new();
        let models = json!({"providers": {"local": {"baseUrl": format!("http://127.0.0.1:{}/v1", model_server()),
            "api": "openai-completions", "apiKey": "test-key", "models": [{"id": "tiny"}]}}});
        std::fs::write(world.agent_dir.join("models.json"), models.to_string()).unwrap();
        let args = ["--structure", structure, "--provider", "local", "--model", "tiny", "--mode", "acp"];
        let mut alxa = Lines::start(&world, &args);
        let request = |id: u32, method: &str, params: Value| json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        alxa.request(request(1, "initialize", json!({"protocolVersion": 1})));
        let created = alxa.request(request(2, "session/new", json!({"cwd": world.cwd, "mcpServers": []})));
        let id = created["result"]["sessionId"].as_str().expect("a session").to_string();
        let prompt = json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]});
        let answer = alxa.request(request(3, "session/prompt", prompt));
        assert_eq!(answer["result"]["stopReason"], "end_turn", "{structure}: {answer}");
        alxa.end();
        assert_eq!(world.session_files().len(), recorded, "{structure}");

        // A later process loads the session only if it was recorded.
        let mut alxa = Lines::start(&world, &args);
        alxa.request(request(1, "initialize", json!({"protocolVersion": 1})));
        let load = json!({"sessionId": id, "cwd": world.cwd, "mcpServers": []});
        let loaded = alxa.request(request(2, "session/load", load));
        assert_eq!(loaded.get("result").is_some(), recorded == 1, "{structure}: {loaded}");
        alxa.end();
    }
}

/// A running `alxa --mode acp` of a structure, against the loopback model.
struct Acp {
    lines: Lines,
    next: u32,
    cwd: PathBuf,
}

impl Acp {
    fn start(world: &World, structure: &str) -> Self {
        let models = json!({"providers": {"local": {"baseUrl": format!("http://127.0.0.1:{}/v1", model_server()),
            "api": "openai-completions", "apiKey": "test-key", "models": [{"id": "tiny"}]}}});
        std::fs::write(world.agent_dir.join("models.json"), models.to_string()).unwrap();
        let args = ["--structure", structure, "--provider", "local", "--model", "tiny", "--mode", "acp"];
        let mut acp = Self { lines: Lines::start(world, &args), next: 0, cwd: world.cwd.clone() };
        acp.call("initialize", json!({"protocolVersion": 1}));
        acp
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        self.lines.request(json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}))
    }

    fn new_session(&mut self) -> String {
        let created = self.call("session/new", json!({"cwd": self.cwd, "mcpServers": []}));
        created["result"]["sessionId"].as_str().expect("a session").to_string()
    }

    fn prompt(&mut self, id: &str) {
        let answer = self.call("session/prompt", json!({"sessionId": id, "prompt": [{"type": "text", "text": "hi"}]}));
        assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
    }

    fn load(&mut self, id: &str) -> Value {
        self.call("session/load", json!({"sessionId": id, "cwd": self.cwd, "mcpServers": []}))
    }
}

#[tokio::test]
async fn no_session_renames_no_saved_session() {
    let world = World::new();
    let saved = world.saved_session().await;
    let original = std::fs::read_to_string(&saved).unwrap();
    let runtime = world.runtime(world.options("no-session"), SessionManager::in_memory(&world.cwd)).await;
    assert!(runtime.session().rename_session_at(&saved, "renamed").is_err());
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), original);
    runtime.dispose().await;
}

#[tokio::test]
async fn no_session_deletes_no_session_over_acp() {
    let world = World::new();
    let mut acp = Acp::start(&world, "default");
    let id = acp.new_session();
    acp.prompt(&id);
    acp.lines.end();
    let before = world.session_files();
    assert_eq!(before.len(), 1);

    let mut acp = Acp::start(&world, "no-session");
    let answer = acp.call("session/delete", json!({"sessionId": id}));
    assert!(answer.get("error").is_some(), "{answer}");
    acp.lines.end();
    assert_eq!(world.session_files(), before);
}

#[test]
fn a_live_acp_session_without_persistence_can_be_loaded() {
    let world = World::new();
    let mut acp = Acp::start(&world, "no-session");
    let id = acp.new_session();
    acp.prompt(&id);
    let loaded = acp.load(&id);
    assert!(loaded.get("result").is_some(), "{loaded}");
    acp.prompt(&id);
    acp.lines.end();
}

/// More sessions than ACP keeps open: without persistence an evicted one would be lost.
#[test]
fn idle_acp_sessions_without_persistence_are_not_evicted() {
    let world = World::new();
    let mut acp = Acp::start(&world, "no-session");
    let first = acp.new_session();
    acp.prompt(&first);
    for _ in 0..8
    /* MAX_OPEN_SESSIONS */
    {
        acp.new_session();
    }
    acp.prompt(&first);
    acp.lines.end();
}

#[tokio::test]
async fn no_session_does_not_recreate_a_missing_session_file_over_acp() {
    let world = World::new();
    let mut acp = Acp::start(&world, "default");
    let id = acp.new_session();
    acp.prompt(&id);
    acp.lines.end();
    let file = world.session_files().into_keys().next().unwrap();
    std::fs::remove_file(&file).unwrap();

    let mut acp = Acp::start(&world, "no-session");
    let loaded = acp.load(&id);
    assert!(loaded.get("error").is_some(), "{loaded}");
    acp.lines.end();
    assert!(!file.exists());
}

#[tokio::test]
async fn no_session_writes_no_header_into_an_empty_session_file() {
    let world = World::new();
    let empty = world.root.path().join("empty.jsonl");
    std::fs::write(&empty, "").unwrap();
    let runtime = world.runtime(world.options("no-session"), SessionManager::in_memory(&world.cwd)).await;
    runtime.switch_session(&empty, None).await.unwrap();
    assert_eq!(std::fs::read_to_string(&empty).unwrap(), "", "resume");
    runtime.import_from_jsonl(&empty, None).await.unwrap();
    assert_eq!(std::fs::read_to_string(&empty).unwrap(), "", "import");
    runtime.dispose().await;

    let args = ["--structure", "no-session", "--provider", "local", "--model", "tiny", "--session"];
    let output = alxa(&world, &[&args[..], &[empty.to_str().unwrap(), "-p"]].concat());
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(std::fs::read_to_string(&empty).unwrap(), "", "startup");
}

#[test]
fn rpc_refuses_to_switch_to_a_missing_session_file() {
    let world = World::new();
    let missing = world.root.path().join("missing.jsonl");
    let args = ["--provider", "local", "--model", "tiny", "--mode", "rpc"];
    let mut alxa = Lines::start(&world, &args);
    let answer = alxa.request(json!({"id": "1", "type": "switch_session", "sessionPath": missing}));
    assert_eq!(answer["success"], false, "{answer}");
    alxa.end();
    assert!(!missing.exists());
}

/// An OpenAI-compatible model on loopback that refuses every request as too long.
fn overflow_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if header.trim().is_empty() {
                    break;
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let body = r#"{"error":{"message":"prompt is too long: 213462 tokens > 200000 maximum"}}"#;
            let head = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close";
            write!(reader.get_mut(), "{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    port
}

#[test]
fn print_and_json_modes_fail_on_an_overflow_with_nothing_to_compact() {
    let world = World::new();
    let models = json!({"providers": {"local": {"baseUrl": format!("http://127.0.0.1:{}/v1", overflow_server()),
        "api": "openai-completions", "apiKey": "test-key", "models": [{"id": "tiny"}]}}});
    std::fs::write(world.agent_dir.join("models.json"), models.to_string()).unwrap();
    for mode in ["text", "json"] {
        let output = alxa(&world, &["--provider", "local", "--model", "tiny", "--mode", mode, "-p", "hi"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{mode}: {stderr}");
        assert!(stderr.contains("prompt is too long"), "{mode}: {stderr}");
    }
}

#[tokio::test]
async fn a_session_in_memory_is_exported_to_html() {
    let world = World::new();
    let runtime = world.runtime(world.options("no-session"), SessionManager::in_memory(&world.cwd)).await;
    let out = world.root.path().join("out.html");
    let out_path = out.display().to_string();
    assert!(runtime.session().export_to_html(Some(&out_path)).is_err(), "nothing to export yet");
    turn(&world, &runtime, "exported question").await;
    runtime.session().export_to_html(Some(&out_path)).unwrap();
    assert!(out.exists());
    runtime.dispose().await;
}

#[test]
fn acp_exports_a_session_in_memory_to_the_path_given() {
    let world = World::new();
    let mut acp = Acp::start(&world, "no-session");
    let id = acp.new_session();
    acp.prompt(&id);
    let prompt = json!({"sessionId": id, "prompt": [{"type": "text", "text": "/export out.html"}]});
    let answer = acp.call("session/prompt", prompt);
    assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
    acp.lines.end();
    assert!(world.cwd.join("out.html").exists());
}

#[test]
fn resume_without_a_terminal_is_an_error() {
    let world = World::new();
    let mut child = command(&world, &["-r", "-p", "hi"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed().as_secs() > 10 {
            child.kill().unwrap();
            panic!("alxa -r hangs without a terminal");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("needs a terminal"), "{stderr}");
}

/// Whether `text` names the program `pi`, as a word.
fn names_pi(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).any(|word| word == "pi" || word == "Pi")
}

#[tokio::test]
async fn the_binary_calls_itself_alxa() {
    let world = World::new();
    for args in [
        &["extensions", "--help"][..],
        &["auth", "--help"],
        &["usage", "--help"],
        &["mcp", "--help"],
        &["update", "--help"],
        &["--help"],
    ] {
        let output = alxa(&world, args);
        let text = String::from_utf8_lossy(&output.stdout).replace("[source|self|pi]", "").replace("update pi", "");
        assert!(!text.is_empty() && !names_pi(&text), "{args:?}: {text}");
    }

    let mut acp = Acp::start(&world, "default");
    let initialized = acp.call("initialize", json!({"protocolVersion": 1}));
    let result = &initialized["result"];
    assert_eq!(result["agentInfo"]["name"], "alxa");
    assert_eq!(result["agentInfo"]["title"], "alxa");
    let method = &result["authMethods"][0];
    assert!(!names_pi(method["name"].as_str().unwrap()) && !names_pi(method["description"].as_str().unwrap()));
    let id = acp.new_session();
    acp.prompt(&id);
    let export = json!({"sessionId": id, "prompt": [{"type": "text", "text": "/export"}]});
    acp.call("session/prompt", export);
    let changelog = json!({"sessionId": id, "prompt": [{"type": "text", "text": "/changelog"}]});
    acp.call("session/prompt", changelog);
    acp.lines.end();
    assert!(world.cwd.join(format!("alxa-session-{id}.html")).exists());

    let changelog = pi_coding_agent::headless_commands::changelog_text();
    assert!(changelog.contains("alx-reborn/agent/releases") && !changelog.contains("yannelli"), "{changelog}");
}
