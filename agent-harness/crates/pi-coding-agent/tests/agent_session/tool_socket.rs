//! ALX: the tool system and hook sockets. A second toolbox, other hooks and checks are used at
//! every moment, and without them nothing of theirs happens.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_agent::{
    AfterToolCall, AfterToolCallResult, AgentTool, AgentToolResult, BeforeToolCall, BeforeToolCallResult, SharedTool,
    ToolUpdateCallback,
};
use pi_ai::providers::faux::FauxResponse;
use pi_ai::{AssistantMessage, ContentBlock, Message, ToolResultMessage};
use pi_coding_agent::agent_session::{AgentSession, Check, RunLimits, ToolHooks, Toolbox};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::agent_session::harness::{Harness, Options, harness, harness_with, roles, text};
use crate::agent_session::tool_support::{declared_tool_names, result_text, tool_result};

struct Ping;

#[async_trait]
impl AgentTool for Ping {
    fn name(&self) -> &str {
        "ping"
    }

    fn description(&self) -> &str {
        "Answer pong"
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }

    async fn execute(
        &self,
        _: &str,
        _: Value,
        _: CancellationToken,
        _: ToolUpdateCallback,
    ) -> anyhow::Result<AgentToolResult> {
        Ok(AgentToolResult::text("pong"))
    }
}

struct PingBox;

impl Toolbox for PingBox {
    fn tools(&self, _: &AgentSession) -> Vec<SharedTool> {
        vec![Arc::new(Ping)]
    }

    fn default_tools(&self) -> Option<Vec<String>> {
        Some(vec!["ping".into()])
    }
}

fn read_call() -> FauxResponse {
    FauxResponse::tool_call("r1", "read", json!({"path": "notes.txt"}))
}

fn with_notes(responses: Vec<FauxResponse>) -> Options {
    Options { responses, files: vec![("notes.txt", "from notes")], ..Options::default() }
}

/// The text of each message of the request `index`, system messages left out.
fn sent(h: &Harness, index: usize) -> Vec<String> {
    h.requests()[index].messages.iter().filter(|m| !matches!(m, Message::System(_))).map(text).collect()
}

#[tokio::test]
async fn another_toolbox_supplies_the_tools_at_creation_and_after_a_reload() {
    let pieces_tool = FauxResponse::tool_call("p1", "ping", json!({}));
    let responses = vec![pieces_tool.clone(), FauxResponse::text("ok"), pieces_tool, FauxResponse::text("ok")];
    let h = harness_with(Options { responses, ..Options::default() }, |create| {
        create.pieces.toolbox = Some(Arc::new(PingBox));
    })
    .await;

    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(declared_tool_names(&h.session), ["ping"]);
    assert!(h.session.tool("read").is_none());

    h.session.reload();
    h.session.prompt("again", Vec::new()).await.unwrap();
    assert!(h.session.tool("read").is_none());
    assert_eq!(result_text(&tool_result(&h.session, "ping")), "pong");
}

#[tokio::test]
async fn a_toolbox_set_on_a_running_session_is_used_and_none_leaves_no_built_in_tools() {
    let h = harness(with_notes(vec![FauxResponse::text("one"), read_call(), FauxResponse::text("two")])).await;
    h.session.set_toolbox(Some(Arc::new(PingBox)));
    assert_eq!(h.session.active_tool_names(), ["ping"]);
    h.session.set_toolbox(None);
    assert!(h.session.active_tool_names().is_empty());
    // `codemode` and `tool_search` are built-in extensions, not part of the toolbox.
    let names: Vec<String> = h.session.all_tools().into_iter().map(|tool| tool.name).collect();
    assert_eq!(names, ["codemode", "tool_search"]);

    h.session.prompt("go", Vec::new()).await.unwrap();
    assert!(declared_tool_names(&h.session).is_empty());
    h.session.prompt("read it", Vec::new()).await.unwrap();
    assert!(tool_result(&h.session, "read").is_error);
}

#[tokio::test]
async fn the_default_agent_has_the_built_in_tools_and_no_checks() {
    let h = harness(with_notes(vec![read_call(), FauxResponse::text("done")])).await;
    assert_eq!(h.session.active_tool_names(), ["read", "bash", "edit", "write"]);
    assert!(h.session.checks().is_empty());
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(result_text(&tool_result(&h.session, "read")), "from notes");
    assert_eq!(h.requests().len(), 2);
    assert_eq!(sent(&h, 1), ["go", "", "from notes"]);
}

/// Edits the path before a call and replaces the result after it.
#[derive(Default)]
struct Rewrite(Mutex<Vec<&'static str>>);

#[async_trait]
impl ToolHooks for Rewrite {
    async fn before_tool(&self, _: &AgentSession, _: &BeforeToolCall<'_>) -> Option<BeforeToolCallResult> {
        self.0.lock().unwrap().push("before");
        Some(BeforeToolCallResult { args: Some(json!({"path": "other.txt"})), ..Default::default() })
    }

    async fn after_tool(&self, _: &AgentSession, call: &AfterToolCall<'_>) -> Option<AfterToolCallResult> {
        self.0.lock().unwrap().push("after");
        let seen = call.result.content.iter().filter_map(ContentBlock::as_text).collect::<String>();
        Some(AfterToolCallResult {
            content: Some(vec![ContentBlock::text(format!("hooked {seen}"))]),
            ..Default::default()
        })
    }
}

#[tokio::test]
async fn other_hooks_run_around_each_call_and_none_runs_nothing() {
    let responses = vec![read_call(), FauxResponse::text("a"), read_call(), FauxResponse::text("b")];
    let mut options = with_notes(responses);
    options.files.push(("other.txt", "from other"));
    let h = harness(options).await;
    let hooks = Arc::new(Rewrite::default());
    h.session.set_tool_hooks(Some(hooks.clone()));
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(*hooks.0.lock().unwrap(), ["before", "after"]);
    assert_eq!(result_text(&tool_result(&h.session, "read")), "hooked from other");

    h.session.set_tool_hooks(None);
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(hooks.0.lock().unwrap().len(), 2);
    assert_eq!(result_text(&tool_result(&h.session, "read")), "from notes");
}

/// Answers once at each moment it is told to, and records every call.
#[derive(Default)]
struct Scripted {
    name: &'static str,
    block: Mutex<Option<&'static str>>,
    after_tool: Mutex<Option<&'static str>>,
    after_turn: Mutex<Option<&'static str>>,
    before_stop: Mutex<Option<&'static str>>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Scripted {
    fn answer(&self, moment: &str, slot: &Mutex<Option<&'static str>>) -> Option<String> {
        self.calls.lock().unwrap().push(format!("{}{moment}", self.name));
        slot.lock().unwrap().take().map(String::from)
    }
}

#[async_trait]
impl Check for Scripted {
    async fn before_tool(&self, _: &AgentSession, _: &BeforeToolCall<'_>) -> Option<String> {
        self.answer("before_tool", &self.block)
    }

    async fn after_tool(&self, _: &AgentSession, _: &AfterToolCall<'_>) -> Option<String> {
        self.answer("after_tool", &self.after_tool)
    }

    async fn after_turn(&self, _: &AgentSession, _: &AssistantMessage, _: &[ToolResultMessage]) -> Option<String> {
        self.answer("after_turn", &self.after_turn)
    }

    async fn before_stop(&self, _: &AgentSession) -> Option<String> {
        self.answer("before_stop", &self.before_stop)
    }
}

fn some(text: &'static str) -> Mutex<Option<&'static str>> {
    Mutex::new(Some(text))
}

#[tokio::test]
async fn checks_are_asked_in_order_at_the_four_moments() {
    let h = harness(with_notes(vec![read_call(), FauxResponse::text("done")])).await;
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let first = Scripted { name: "1:", calls: calls.clone(), ..Scripted::default() };
    let second = Scripted { name: "2:", calls: calls.clone(), ..Scripted::default() };
    h.session.set_checks(vec![Arc::new(first), Arc::new(second)]);
    h.session.prompt("go", Vec::new()).await.unwrap();
    let asked = ["before_tool", "after_tool", "after_turn", "after_turn", "before_stop"];
    let expected: Vec<String> = asked.iter().flat_map(|m| [format!("1:{m}"), format!("2:{m}")]).collect();
    assert_eq!(*calls.lock().unwrap(), expected);
    assert_eq!(h.requests().len(), 2, "passing checks change nothing");
}

#[tokio::test]
async fn a_check_blocks_a_tool_with_its_reason() {
    let write = FauxResponse::tool_call("w1", "write", json!({"path": "made.txt", "content": "x"}));
    let h = harness(with_notes(vec![write, FauxResponse::text("done")])).await;
    h.session.set_checks(vec![Arc::new(Scripted { block: some("not that file"), ..Scripted::default() })]);
    h.session.prompt("go", Vec::new()).await.unwrap();
    let result = tool_result(&h.session, "write");
    assert!(result.is_error);
    assert_eq!(result_text(&result), "not that file");
    assert!(!h.cwd.join("made.txt").exists());
    assert_eq!(sent(&h, 1).last().unwrap(), "not that file");
}

#[tokio::test]
async fn a_message_after_a_tool_is_added_to_its_result() {
    let h = harness(with_notes(vec![read_call(), FauxResponse::text("done")])).await;
    h.session.set_checks(vec![Arc::new(Scripted { after_tool: some("lint: one warning"), ..Scripted::default() })]);
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(result_text(&tool_result(&h.session, "read")), "from notes\nlint: one warning");
    assert_eq!(sent(&h, 1).last().unwrap(), "from noteslint: one warning", "both blocks reach the model");
}

#[tokio::test]
async fn a_message_after_a_turn_is_sent_before_the_next_request() {
    let h = harness(with_notes(vec![read_call(), FauxResponse::text("done")])).await;
    h.session.set_checks(vec![Arc::new(Scripted { after_turn: some("look again"), ..Scripted::default() })]);
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(h.requests().len(), 2);
    assert_eq!(sent(&h, 1), ["go", "", "from notes", "look again"]);
}

#[tokio::test]
async fn a_message_before_stopping_makes_the_agent_continue_until_the_check_passes() {
    let h = harness(with_notes(vec![FauxResponse::text("first"), FauxResponse::text("fixed")])).await;
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let check = Scripted { before_stop: some("tests still fail"), calls: calls.clone(), ..Scripted::default() };
    h.session.set_checks(vec![Arc::new(check)]);
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(h.requests().len(), 2);
    assert_eq!(sent(&h, 1), ["go", "first", "tests still fail"]);
    assert_eq!(h.session.last_assistant_text().as_deref(), Some("fixed"));
    assert_eq!(calls.lock().unwrap().iter().filter(|call| *call == "before_stop").count(), 2);
    assert_eq!(roles(&h.session.messages())[1..], ["user", "assistant", "custom", "assistant"]);
    assert_eq!(h.events_of("agent_settled").len(), 1);
}

#[tokio::test]
async fn a_failed_turn_is_not_checked() {
    let h = harness(with_notes(vec![FauxResponse::Error("bad request".into())])).await;
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let check = Scripted { before_stop: some("more"), calls: calls.clone(), ..Scripted::default() };
    h.session.set_checks(vec![Arc::new(check)]);
    let _ = h.session.prompt("go", Vec::new()).await;
    assert!(calls.lock().unwrap().is_empty(), "{:?}", calls.lock().unwrap());
    assert_eq!(h.requests().len(), 1);
}

struct Never;

#[async_trait]
impl Check for Never {
    async fn before_stop(&self, _: &AgentSession) -> Option<String> {
        Some("not yet".into())
    }
}

#[tokio::test]
async fn max_turns_ends_a_run_a_check_keeps_alive() {
    let responses = (0..5).map(|_| FauxResponse::text("again")).collect();
    let h = harness_with(Options { responses, ..Options::default() }, |create| {
        create.run_limits = RunLimits { max_turns: Some(3), max_cost: None };
        create.pieces.checks = vec![Arc::new(Never)];
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(h.requests().len(), 3);
    assert_eq!(h.session.run_limit_stop().map(|stop| stop.turns), Some(3));
}

#[tokio::test]
async fn tools_the_user_turned_off_stay_off_when_a_piece_is_replaced() {
    let h = harness(Options::default()).await;
    h.session.set_active_tools_by_name(&["read".to_string()]);

    h.session.set_toolbox(Some(Arc::new(pi_coding_agent::agent_session::DefaultToolbox)));
    assert_eq!(h.session.active_tool_names(), ["read"], "toolbox");

    h.session.set_environment(None);
    assert!(h.session.active_tool_names().is_empty());
    h.session.set_environment(Some(Arc::new(pi_coding_agent::agent_session::LocalEnvironment)));
    assert_eq!(h.session.active_tool_names(), ["read"], "environment");
}
