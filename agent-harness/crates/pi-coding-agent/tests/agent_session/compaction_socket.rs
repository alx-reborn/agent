//! ALX: the compaction socket. A second compaction is called at every trigger point, and without
//! one nothing is compacted and an overflow ends the run.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_ai::providers::faux::FauxResponse;
use pi_ai::{AssistantMessage, Message, Model, StopReason, ThinkingLevel};
use pi_coding_agent::agent_session::{AgentSession, Compactor};
use pi_coding_agent::compaction::CompactionResult;
use pi_coding_agent::virtual_models::{
    ModelLookup, ModelRoute, ModelRouteRequest, ModelRouter, VirtualModelDefinition,
};
use serde_json::json;

use crate::agent_session::harness::{Harness, Options, harness};

const OVERFLOW: &str = "prompt is too long: 213462 tokens > 200000 maximum";

/// Records each call. Its whole overflow recovery is to drop the failed response and retry.
#[derive(Default)]
struct Recording(Mutex<Vec<&'static str>>);

impl Recording {
    fn log(&self, call: &'static str) {
        self.0.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

#[async_trait]
impl Compactor for Recording {
    async fn before_next_response(&self, _: &AgentSession) {
        self.log("between_turns");
    }

    async fn after_response(
        &self,
        session: &AgentSession,
        response: &AssistantMessage,
        entry_id: Option<&str>,
        skip_aborted: bool,
        _: &[String],
    ) -> bool {
        self.log(if skip_aborted { "after_run" } else { "before_prompt" });
        if !skip_aborted || response.stop_reason != StopReason::Error {
            return false;
        }
        session.session_manager().append_context_edit(entry_id.unwrap(), None).unwrap();
        session.refresh_context();
        true
    }

    async fn after_routing(&self, _: &AgentSession, selected: &Model, routed: &Model) -> bool {
        assert_eq!((selected.id.as_str(), routed.id.as_str()), ("auto", "tiny"));
        self.log("after_routing");
        false
    }

    async fn compact(&self, _: &AgentSession, instructions: Option<&str>) -> anyhow::Result<CompactionResult> {
        self.log("manual");
        Ok(CompactionResult {
            summary: instructions.unwrap_or_default().into(),
            first_kept_entry_id: String::new(),
            tokens_before: 0,
            estimated_tokens_after: None,
            usage: Default::default(),
            details: None,
        })
    }
}

/// Large enough that two exchanges cross the threshold, so the default compaction would run.
fn long() -> String {
    "x".repeat(6500)
}

fn crowded(responses: Vec<FauxResponse>) -> Options {
    Options {
        responses,
        context_window: 8000,
        settings: json!({"compaction": {"reserveTokens": 2500, "keepRecentTokens": 1}}),
        ..Options::default()
    }
}

/// Two long exchanges and one with a tool call: every place but routing and `/compact`.
fn three_prompts() -> Vec<FauxResponse> {
    vec![
        FauxResponse::text(long()),
        FauxResponse::text(long()),
        FauxResponse::tool_call("r1", "read", json!({"path": "notes.txt"})),
        FauxResponse::text("done"),
    ]
}

async fn run_three_prompts(h: &Harness) {
    h.session.prompt(&long(), Vec::new()).await.unwrap();
    h.session.prompt(&long(), Vec::new()).await.unwrap();
    h.session.prompt("read notes.txt", Vec::new()).await.unwrap();
}

fn assert_nothing_compacted(h: &Harness) {
    let summaries = h.requests().into_iter().filter(|context| {
        context.system_prompt.as_deref().is_some_and(|prompt| prompt.starts_with("You are a context summarization"))
    });
    assert_eq!(summaries.count(), 0, "no summary request");
    assert!(h.events_of("compaction_start").is_empty(), "{:?}", h.events_of("compaction_start"));
    assert!(!h.entries().iter().any(|entry| entry["type"] == "compaction"));
}

struct ToTiny;

#[async_trait]
impl ModelRouter for ToTiny {
    async fn route(&self, _: ModelRouteRequest, models: &dyn ModelLookup) -> anyhow::Result<ModelRoute> {
        let model = models.find("local", "tiny").unwrap();
        Ok(ModelRoute { model, thinking_level: ThinkingLevel::Low, state: None })
    }
}

async fn select_virtual(h: &Harness) {
    let definition = VirtualModelDefinition::new("router", "auto", "Auto", Arc::new(ToTiny));
    h.session.register_virtual_model(definition).unwrap();
    let model = h.session.model_runtime().get_model("router", "auto").unwrap();
    h.session.set_model(model, false).await.unwrap();
}

#[tokio::test]
async fn another_compaction_is_called_between_turns_around_runs_and_by_compact() {
    let h = harness(crowded(three_prompts())).await;
    let recording = Arc::new(Recording::default());
    h.session.set_compactor(Some(recording.clone()));

    h.session.prompt(&long(), Vec::new()).await.unwrap();
    assert_eq!(recording.calls(), ["after_run"]);
    h.session.prompt(&long(), Vec::new()).await.unwrap();
    assert_eq!(recording.calls(), ["before_prompt", "after_run"]);
    h.session.prompt("read notes.txt", Vec::new()).await.unwrap();
    assert_eq!(recording.calls(), ["before_prompt", "between_turns", "after_run"]);
    assert_eq!(h.session.compact(Some("mine")).await.unwrap().summary, "mine");
    assert_eq!(recording.calls(), ["manual"]);
    assert_nothing_compacted(&h);
}

#[tokio::test]
async fn another_compaction_recovers_an_overflow_and_the_run_continues() {
    let h = harness(Options {
        responses: vec![FauxResponse::Error(OVERFLOW.into()), FauxResponse::text("recovered")],
        ..Options::default()
    })
    .await;
    let recording = Arc::new(Recording::default());
    h.session.set_compactor(Some(recording.clone()));

    h.session.prompt("go", Vec::new()).await.unwrap();

    assert_eq!(recording.calls(), ["after_run", "after_run"]);
    assert_eq!(h.requests().len(), 2);
    assert_eq!(h.session.last_assistant_text().as_deref(), Some("recovered"));
    assert_nothing_compacted(&h);
}

#[tokio::test]
async fn another_compaction_is_called_after_routing() {
    let h = harness(crowded(vec![FauxResponse::text("answer")])).await;
    select_virtual(&h).await;
    let recording = Arc::new(Recording::default());
    h.session.set_compactor(Some(recording.clone()));

    h.session.prompt("go", Vec::new()).await.unwrap();

    assert_eq!(recording.calls(), ["after_routing", "after_run"]);
    assert_nothing_compacted(&h);
}

#[tokio::test]
async fn without_compaction_a_crowded_context_is_left_alone() {
    let h = harness(crowded(three_prompts())).await;
    h.session.set_compactor(None);
    run_three_prompts(&h).await;
    assert_eq!(h.requests().len(), 4);
    assert_nothing_compacted(&h);
}

#[tokio::test]
async fn without_compaction_routing_compacts_nothing() {
    let h =
        harness(crowded(vec![FauxResponse::text(long()), FauxResponse::text(long()), FauxResponse::text("ok")])).await;
    select_virtual(&h).await;
    h.session.set_compactor(None);
    h.session.prompt(&long(), Vec::new()).await.unwrap();
    h.session.prompt(&long(), Vec::new()).await.unwrap();
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(h.requests().len(), 3);
    assert_nothing_compacted(&h);
}

#[tokio::test]
async fn without_compaction_an_overflow_ends_the_run_with_an_error() {
    let h = harness(Options {
        responses: vec![
            FauxResponse::Error(OVERFLOW.into()),
            FauxResponse::Error(OVERFLOW.into()),
            FauxResponse::text("never"),
        ],
        ..Options::default()
    })
    .await;
    h.session.set_compactor(None);
    let error = h.session.prompt("go", Vec::new()).await.unwrap_err().to_string();

    assert!(error.starts_with("Context overflow and this session has no compaction"), "{error}");
    assert!(error.contains(OVERFLOW), "{error}");
    assert_eq!(h.requests().len(), 1);
    assert!(h.session.is_idle());
    let ends = h.events_of("compaction_end");
    assert_eq!(ends.len(), 1);
    assert_eq!((ends[0]["reason"].clone(), ends[0]["errorMessage"].clone()), (json!("overflow"), json!(error)));
    assert_eq!(h.events_of("agent_settled").len(), 1);

    // The next prompt is sent once and fails the same way.
    h.session.prompt("again", Vec::new()).await.unwrap_err();
    assert_eq!(h.requests().len(), 2);
    assert_nothing_compacted(&h);
}

#[tokio::test]
async fn without_compaction_compact_fails_and_sends_nothing() {
    let h = harness(Options { responses: vec![FauxResponse::text("answer")], ..Options::default() }).await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.set_compactor(None);

    let error = h.session.compact(None).await.unwrap_err().to_string();

    assert_eq!(error, "Compaction failed: this session has no compaction");
    assert_eq!(h.events_of("compaction_end")[0]["errorMessage"], json!(error));
    assert_eq!(h.requests().len(), 1);
    assert_nothing_compacted(&h);
}

/// Whether a follow-up queued during a run that overflows is sent in that run, and whether it
/// stays queued for the next prompt.
async fn overflow_with_a_queued_message(compaction: bool) -> (bool, bool) {
    let responses = vec![FauxResponse::Error(OVERFLOW.into()), FauxResponse::text("answer"), FauxResponse::text("b")];
    let h = harness(Options { responses, ..Options::default() }).await;
    if !compaction {
        h.session.set_compactor(None);
    }
    let agent = h.session.agent().clone();
    let queued = std::sync::atomic::AtomicBool::new(false);
    h.session.subscribe(move |event| {
        if event.to_json()["type"] == "agent_start" && !queued.swap(true, std::sync::atomic::Ordering::SeqCst) {
            agent.follow_up(Message::user("queued"));
        }
    });
    let _ = h.session.prompt("go", Vec::new()).await;
    let sent = h.requests().iter().any(|context| {
        context.messages.iter().any(|message| {
            !matches!(message, Message::System(_)) && crate::agent_session::harness::text(message) == "queued"
        })
    });
    (sent, h.session.agent().has_queued_messages())
}

#[tokio::test]
async fn a_queued_message_is_treated_after_an_overflow_as_the_default_treats_it() {
    let default = overflow_with_a_queued_message(true).await;
    assert_eq!(default, (true, false), "the default");
    assert_eq!(overflow_with_a_queued_message(false).await, default);
}

/// ALX: without compaction, a compaction draft is dropped and the other drafts are kept.
#[tokio::test(flavor = "multi_thread")]
async fn compaction_drafts_need_compaction() {
    use crate::extensions::harness::{Setup, harness};

    let body = r#"export default function (pi) {
	pi.registerTool({
		name: "probe", label: "Probe", description: "Echo", parameters: { type: "object", properties: {} },
		async execute() { return { content: [{ type: "text", text: "echo" }], details: {} }; },
	});
	pi.on("turn_end", (event) => {
		const note = { type: "custom", customType: "kept", data: 1 };
		return { entries: [...event.entries, note, { type: "compaction", summary: "from extension" }] };
	});
}
"#;
    for with_compaction in [true, false] {
        let h = harness(Setup {
            files: vec![("drafter.ts", body.to_string())],
            load: vec!["drafter.ts"],
            responses: vec![FauxResponse::tool_call("c1", "probe", json!({})), FauxResponse::text("done")],
            ..Setup::default()
        })
        .await;
        if !with_compaction {
            h.session.set_compactor(None);
        }
        h.session.prompt("go", Vec::new()).await.unwrap();
        let entries = h.entries();
        assert!(entries.iter().any(|entry| entry["customType"] == "kept"));
        assert_eq!(entries.iter().any(|entry| entry["type"] == "compaction"), with_compaction);
    }
}
