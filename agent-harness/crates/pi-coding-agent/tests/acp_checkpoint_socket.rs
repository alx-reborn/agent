//! ALX: the checkpoint socket for ACP turns, whose changes reach the session through the ACP host
//! and not through pi's tools. The model is the fake ACP agent of pi-ai, which this test binary
//! runs when started with [`AGENT_ENV`].

#[path = "../../pi-ai/tests/support/fake_acp_agent.rs"]
mod fake_agent;
#[path = "offline_guard/mod.rs"]
mod offline_guard;

use std::path::Path;
use std::sync::{Arc, Mutex};

use pi_ai::auth::InMemoryCredentialStore;
use pi_coding_agent::agent_session::{
    AgentSession, Checkpointer, CreateAgentSessionOptions, CreateServicesOptions, ResourceOptions, Rewound, Written,
    create_agent_session, create_agent_session_services,
};
use pi_coding_agent::session::SessionManager;
use pi_coding_agent::settings::SettingsManager;
use pi_coding_agent::tools::PriorContent;
use serde_json::json;

const AGENT_ENV: &str = "PI_TEST_FAKE_ACP_AGENT";
const TEST_NAME: &str = "fake_acp_agent_process";

/// The fake agent, when this binary runs as one; a no-op test otherwise.
#[test]
fn fake_acp_agent_process() {
    if std::env::var_os(AGENT_ENV).is_some() {
        fake_agent::main();
    }
}

struct Recording {
    snapshots: bool,
    calls: Mutex<Vec<String>>,
}

impl Recording {
    fn new(snapshots: bool) -> Arc<Self> {
        Arc::new(Self { snapshots, calls: Mutex::default() })
    }

    /// The calls so far: `begin` first, then the records sorted by file.
    fn calls(&self) -> Vec<String> {
        let mut calls = std::mem::take(&mut *self.calls.lock().unwrap());
        calls.sort();
        calls
    }
}

impl Checkpointer for Recording {
    fn begin_prompt(&self, _: &AgentSession) {
        self.calls.lock().unwrap().push("begin".into());
    }

    fn prompt_count(&self, _: &AgentSession) -> usize {
        1
    }

    fn rewind(&self, _: &AgentSession, _: bool) -> Option<Rewound> {
        Some(Rewound::Other(vec!["rewound".into()]))
    }

    fn record(&self, _: &AgentSession, path: &Path, _: Option<PriorContent>, _: Written<'_>, detected: bool) {
        let name = path.file_name().unwrap().to_string_lossy();
        self.calls.lock().unwrap().push(format!("record {name} detected={detected}"));
    }

    fn snapshots_workspace(&self) -> bool {
        self.snapshots
    }
}

/// The files the agent's `own-edit` turn changes, as they are before it.
fn reset(cwd: &Path) {
    for (name, text) in [("b.txt", "old b\n"), ("same.txt", "ABC\n"), ("gone.txt", "bye\n")] {
        std::fs::write(cwd.join(name), text).unwrap();
    }
    let _ = std::fs::remove_file(cwd.join("c.txt"));
}

#[tokio::test(flavor = "multi_thread")]
async fn acp_turns_record_through_the_sessions_checkpointer() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, agent_dir) = (root.path().join("work"), root.path().join("agent"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();
    let exe = std::env::current_exe().unwrap();
    let settings = Arc::new(SettingsManager::in_memory(json!({
        "defaultProvider": "fake-acp", "defaultModel": "default",
        "acpAgents": [{"id": "fake", "name": "Fake agent", "command": exe,
            "args": ["--exact", TEST_NAME, "--nocapture", "--quiet", "--test-threads=1"], "env": {AGENT_ENV: "1"}}]})));
    let services = create_agent_session_services(CreateServicesOptions {
        settings: Some(settings),
        credentials: Some(Arc::new(InMemoryCredentialStore::default())),
        credential_env: Some(offline_guard::credential_free_env()),
        resources: ResourceOptions { home: Some(root.path().to_path_buf()), ..ResourceOptions::default() },
        ..CreateServicesOptions::new(&cwd, &agent_dir)
    })
    .await;
    let options = CreateAgentSessionOptions::new(services, SessionManager::in_memory(&cwd));
    let session = create_agent_session(options).await.unwrap().session;
    let default = session.checkpointer().unwrap();

    let scanning = Recording::new(true);
    session.set_checkpointer(Some(scanning.clone()));
    reset(&cwd);
    session.prompt("own-edit", Vec::new()).await.unwrap();
    assert_eq!(
        scanning.calls(),
        [
            "begin",
            "record b.txt detected=false",
            "record c.txt detected=true",
            "record gone.txt detected=true",
            "record same.txt detected=true",
        ]
    );
    assert_eq!(session.rewind(true), Some(Rewound::Other(vec!["rewound".into()])));

    // Without the workspace scan, only what the agent reported arrives.
    let reported = Recording::new(false);
    session.set_checkpointer(Some(reported.clone()));
    reset(&cwd);
    session.prompt("own-edit", Vec::new()).await.unwrap();
    assert_eq!(reported.calls(), ["begin", "record b.txt detected=false"]);
    assert!(scanning.calls().is_empty(), "the replaced checkpointer is no longer told");

    session.set_checkpointer(None);
    reset(&cwd);
    session.prompt("own-edit", Vec::new()).await.unwrap();
    assert_eq!(std::fs::read_to_string(cwd.join("b.txt")).unwrap(), "agent edit\n", "the turn ran");
    assert_eq!(session.rewind(true), None);
    session.set_checkpointer(Some(default));
    assert_eq!(session.undoable_prompts(), 0, "nothing reached the removed checkpoints");
}
