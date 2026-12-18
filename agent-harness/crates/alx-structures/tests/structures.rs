//! What each structure chooses, observed in running sessions: the runtime (`/new`, `/resume`,
//! `/fork`, `/clone`, `/import`), a child session an extension creates, and the `alxa` binary.
//! Everything runs offline against the faux provider, in a temporary directory.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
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
use serde_json::json;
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

fn alxa(world: &World, args: &[&str]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_alxa"));
    command.env_clear().env("HOME", world.root.path()).env("PI_OFFLINE", "1");
    command.env("PI_CODING_AGENT_DIR", &world.agent_dir).current_dir(&world.cwd);
    command.args(args).stdin(std::process::Stdio::null()).output().unwrap()
}

#[test]
fn an_unknown_structure_is_an_error_that_lists_the_names() {
    let output = alxa(&World::new(), &["--structure", "nope", "-p", "hi"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unknown structure \"nope\". Structures: default, no-session"), "{stderr}");
}

#[test]
fn the_binary_refuses_to_fork_without_persistence() {
    let output = alxa(&World::new(), &["--structure", "no-session", "--fork", "x", "-p", "hi"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--fork cannot be combined"), "{stderr}");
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
