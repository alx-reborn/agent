//! ALX: the permission and environment sockets. Everything is allowed and runs here by default;
//! another piece is what decides, and without an environment nothing runs.

use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_agent::BeforeToolCall;
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{AgentSession, BashResult, Environment, Permissions};
use pi_coding_agent::tools::{ShellSpawnContext, ToolsOptions};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::agent_session::harness::{Harness, Options, harness, harness_with};
use crate::agent_session::tool_support::{result_text, tool_result};

fn write_then_done() -> Options {
    let write = FauxResponse::tool_call("w1", "write", json!({"path": "made.txt", "content": "x"}));
    Options { responses: vec![write, FauxResponse::text("done")], ..Options::default() }
}

struct ReadOnly;

#[async_trait]
impl Permissions for ReadOnly {
    async fn deny(&self, _: &AgentSession, call: &BeforeToolCall<'_>, _: &CancellationToken) -> Option<String> {
        (call.tool_call.name != "read").then(|| "read only".into())
    }
}

#[tokio::test]
async fn by_default_everything_is_allowed_and_runs_here() {
    let h = harness(write_then_done()).await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert!(h.cwd.join("made.txt").exists());
    let ran = h.session.execute_bash("echo here", false, None, &mut |_| {}).await.unwrap();
    assert_eq!(ran.output, "here\n");
}

#[tokio::test]
async fn other_permissions_deny_a_call_until_they_are_removed() {
    let write = |id| FauxResponse::tool_call(id, "write", json!({"path": "made.txt", "content": "x"}));
    let responses = vec![write("w1"), FauxResponse::text("a"), write("w2"), FauxResponse::text("b")];
    let h = harness(Options { responses, ..Options::default() }).await;
    h.session.set_permissions(Some(Arc::new(ReadOnly)));
    h.session.prompt("go", Vec::new()).await.unwrap();
    let denied = tool_result(&h.session, "write");
    assert!(denied.is_error);
    assert_eq!(result_text(&denied), "read only");
    assert!(!h.cwd.join("made.txt").exists());

    h.session.set_permissions(None);
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert!(h.cwd.join("made.txt").exists());
}

/// Records what would run: `!` commands answer without a shell, and `bash` runs `true`.
#[derive(Default)]
struct Sandbox(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl Environment for Sandbox {
    fn configure(&self, options: &mut ToolsOptions) {
        let seen = self.0.clone();
        options.bash.spawn_hook = Some(Arc::new(move |mut context: ShellSpawnContext| {
            seen.lock().unwrap().push(format!("tool: {}", context.command));
            context.command = "echo sandboxed".into();
            context
        }));
    }

    async fn run(
        &self,
        command: &str,
        _: &Path,
        _: Option<&Path>,
        _: &CancellationToken,
        _: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> anyhow::Result<BashResult> {
        self.0.lock().unwrap().push(format!("user: {command}"));
        Ok(BashResult {
            output: "from the sandbox".into(),
            exit_code: Some(0),
            cancelled: false,
            truncated: false,
            full_output_path: None,
            full_output_error: None,
        })
    }
}

async fn run_both(h: &Harness) -> String {
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.execute_bash("touch here", false, None, &mut |_| {}).await.unwrap().output
}

fn bash_then_done() -> Options {
    let bash = FauxResponse::tool_call("b1", "bash", json!({"command": "touch made.txt"}));
    Options { responses: vec![bash, FauxResponse::text("done")], ..Options::default() }
}

#[tokio::test]
async fn another_environment_runs_the_tools_and_the_user_commands() {
    for at_creation in [true, false] {
        let seen = Sandbox::default().0;
        let sandbox: Arc<dyn Environment> = Arc::new(Sandbox(seen.clone()));
        let h = harness_with(bash_then_done(), |create| {
            if at_creation {
                create.pieces.environment = Some(sandbox.clone());
            }
        })
        .await;
        if !at_creation {
            h.session.set_environment(Some(sandbox.clone()));
        }
        assert_eq!(run_both(&h).await, "from the sandbox");
        assert_eq!(*seen.lock().unwrap(), ["tool: touch made.txt", "user: touch here"]);
        assert_eq!(result_text(&tool_result(&h.session, "bash")).trim(), "sandboxed");
        assert!(!h.cwd.join("made.txt").exists() && !h.cwd.join("here").exists());
    }
}

#[tokio::test]
async fn without_an_environment_nothing_runs() {
    let h = harness(bash_then_done()).await;
    h.session.set_environment(None);
    assert!(h.session.active_tool_names().is_empty());
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert!(tool_result(&h.session, "bash").is_error);
    let error = h.session.execute_bash("touch here", false, None, &mut |_| {}).await.unwrap_err();
    assert_eq!(error.to_string(), "This session has no execution environment");
    assert!(!h.cwd.join("made.txt").exists() && !h.cwd.join("here").exists());
}
