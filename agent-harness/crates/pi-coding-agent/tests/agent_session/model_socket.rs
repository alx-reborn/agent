//! ALX: the model range and usage sockets. Every model and pi's limits by default; another range
//! or meter decides, and without a meter nothing is limited.

use std::sync::Arc;

use async_trait::async_trait;
use pi_agent::{AfterToolCall, AfterToolCallResult, BeforeToolCall, BeforeToolCallResult};
use pi_ai::providers::faux::FauxResponse;
use pi_ai::{Model, StopReason, ThinkingLevel};
use pi_coding_agent::agent_session::{
    AgentSession, Check, CreateAgentSessionOptions, ModelRange, Permissions, RunLimitKind, RunLimits, ToolHooks,
    UsageMeter,
};
use pi_coding_agent::virtual_models::{
    ModelLookup, ModelRoute, ModelRouteRequest, ModelRouter, VirtualModelDefinition,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::agent_session::harness::{Harness, Options, harness, harness_with};

/// Allows the listed model ids.
struct Only(&'static [&'static str]);

impl ModelRange for Only {
    fn allows(&self, model: &Model) -> bool {
        self.0.contains(&model.id.as_str())
    }
}

/// The harness models and one more provider, `spare`, at an address nothing is sent to.
fn two_models(responses: Vec<FauxResponse>) -> Options {
    let providers: Value = json!({"spare": {
        "baseUrl": "http://127.0.0.1:9/v1", "api": "openai-completions", "apiKey": "key",
        "models": [{"id": "other"}],
    }});
    Options { responses, providers, ..Options::default() }
}

fn model(h: &Harness, provider: &str, id: &str) -> Model {
    h.session.model_runtime().get_model(provider, id).unwrap()
}

#[tokio::test]
async fn every_model_is_in_the_default_range() {
    let h = harness(two_models(Vec::new())).await;
    assert!(h.session.cycle_model(false, false).is_some());
    h.session.set_model(model(&h, "spare", "other"), false).await.unwrap();
}

#[tokio::test]
async fn another_range_limits_the_choice_and_the_requests() {
    let h = harness(two_models(vec![FauxResponse::text("never")])).await;
    h.session.set_model_range(Some(Arc::new(Only(&["tiny"]))));
    let error = h.session.set_model(model(&h, "spare", "other"), false).await.unwrap_err().to_string();
    assert_eq!(error, "Model spare/other is outside this session's model range");
    assert!(h.session.cycle_model(false, false).is_none());

    // The selected model itself leaves the range: its request is not sent.
    h.session.set_model_range(Some(Arc::new(Only(&["other"]))));
    let _ = h.session.prompt("go", Vec::new()).await;
    assert!(h.requests().is_empty());
    let last = h.session.messages().pop().unwrap();
    let pi_ai::Message::Assistant(last) = last else { panic!("{last:?}") };
    assert_eq!(last.stop_reason, StopReason::Error);
    assert_eq!(last.error_message.as_deref(), Some("Model local/tiny is outside this session's model range"));
}

#[tokio::test]
async fn a_new_session_starts_with_a_model_in_its_range() {
    let h = harness_with(two_models(Vec::new()), |create| {
        create.pieces.model_range = Some(Arc::new(Only(&["tiny"])));
    })
    .await;
    assert_eq!(h.session.model().unwrap().id, "tiny");

    let mut create = pi_coding_agent::agent_session::CreateAgentSessionOptions::new(
        h.services.clone(),
        pi_coding_agent::session::SessionManager::in_memory(&h.cwd),
    );
    create.pieces.model_range = Some(Arc::new(Only(&["other"])));
    let created = pi_coding_agent::agent_session::create_agent_session(create).await.unwrap();
    assert_eq!(created.session.model().unwrap().id, "other");
    let message = created.model_fallback_message.unwrap();
    assert_eq!(message, "Model local/tiny is outside this session's model range. Using local/other");
}

struct ToOther;

#[async_trait]
impl ModelRouter for ToOther {
    async fn route(&self, _: ModelRouteRequest, models: &dyn ModelLookup) -> anyhow::Result<ModelRoute> {
        let model = models.find("spare", "other").unwrap();
        Ok(ModelRoute { model, thinking_level: ThinkingLevel::Off, state: None })
    }
}

#[tokio::test]
async fn a_routed_model_must_be_in_the_range_too() {
    let h = harness(two_models(Vec::new())).await;
    let definition = VirtualModelDefinition::new("router", "auto", "Auto", Arc::new(ToOther));
    h.session.register_virtual_model(definition).unwrap();
    h.session.set_model(model(&h, "router", "auto"), false).await.unwrap();
    h.session.set_model_range(Some(Arc::new(Only(&["auto", "tiny"]))));
    let _ = h.session.prompt("go", Vec::new()).await;
    let last = h.session.messages().pop().unwrap();
    let pi_ai::Message::Assistant(last) = last else { panic!("{last:?}") };
    assert_eq!(last.error_message.as_deref(), Some("Model spare/other is outside this session's model range"));
}

/// Says the money is gone after `0` responses of a run.
struct Budget(u32);

impl UsageMeter for Budget {
    fn cost(&self, _: &AgentSession) -> f64 {
        1.5
    }

    fn exhausted(&self, _: &AgentSession, _: RunLimits, turns: u32) -> Option<RunLimitKind> {
        (turns >= self.0).then_some(RunLimitKind::Cost)
    }
}

fn keeps_reading(limits: RunLimits) -> (Options, RunLimits) {
    let read = |id| FauxResponse::tool_call(id, "read", json!({"path": "notes.txt"}));
    let responses = vec![read("r1"), read("r2"), FauxResponse::text("done")];
    (Options { responses, files: vec![("notes.txt", "n")], ..Options::default() }, limits)
}

async fn run_limited(limits: RunLimits, set: impl FnOnce(&AgentSession)) -> Harness {
    let (options, limits) = keeps_reading(limits);
    let h = harness_with(options, |create| create.run_limits = limits).await;
    set(&h.session);
    h.session.prompt("go", Vec::new()).await.unwrap();
    h
}

#[tokio::test]
async fn the_default_meter_applies_the_run_limits() {
    let h = run_limited(RunLimits { max_turns: Some(1), max_cost: None }, |_| {}).await;
    assert_eq!(h.requests().len(), 1);
    assert_eq!(h.session.run_limit_stop().unwrap().kind, RunLimitKind::Turns);
}

#[tokio::test]
async fn another_meter_decides_when_a_run_stops_and_what_it_cost() {
    let meter = |turns| move |session: &AgentSession| session.set_usage_meter(Some(Arc::new(Budget(turns))));
    let h = run_limited(RunLimits::default(), meter(2)).await;
    assert_eq!(h.requests().len(), 2);
    let stop = h.session.run_limit_stop().unwrap();
    assert_eq!(stop.message(), "stopped at $1.5000 session cost");

    let h = run_limited(RunLimits::default(), meter(0)).await;
    assert!(h.requests().is_empty(), "asked before the run");
}

#[tokio::test]
async fn without_a_meter_no_limit_applies() {
    let limits = RunLimits { max_turns: Some(1), max_cost: Some(0.0) };
    let h = run_limited(limits, |session| session.set_usage_meter(None)).await;
    assert_eq!(h.requests().len(), 3);
    assert_eq!(h.session.run_limit_stop(), None);
}

struct NoChecks;

impl Check for NoChecks {}

struct NoHooks;

#[async_trait]
impl ToolHooks for NoHooks {
    async fn before_tool(&self, _: &AgentSession, _: &BeforeToolCall<'_>) -> Option<BeforeToolCallResult> {
        None
    }

    async fn after_tool(&self, _: &AgentSession, _: &AfterToolCall<'_>) -> Option<AfterToolCallResult> {
        None
    }
}

struct AllowAll;

#[async_trait]
impl Permissions for AllowAll {
    async fn deny(&self, _: &AgentSession, _: &BeforeToolCall<'_>, _: &CancellationToken) -> Option<String> {
        None
    }
}

/// An ACP agent runs its own tools on the machine, past every one of these.
#[tokio::test]
async fn an_acp_model_is_refused_when_the_structure_changes_what_acts_on_the_machine() {
    type Change = fn(&mut CreateAgentSessionOptions);
    let changes: [(&str, Change); 5] = [
        ("permissions", |create| create.pieces.permissions = Some(Arc::new(AllowAll))),
        ("checks", |create| create.pieces.checks = vec![Arc::new(NoChecks)]),
        ("hooks", |create| create.pieces.tool_hooks = Some(Arc::new(NoHooks))),
        ("toolbox", |create| create.pieces.toolbox = None),
        ("environment", |create| create.pieces.environment = None),
    ];
    let options = || {
        let providers = json!({"agent": {"baseUrl": "acp://agent", "api": "acp", "apiKey": "acp",
            "models": [{"id": "default"}]}});
        Options { providers, ..Options::default() }
    };
    let h = harness(options()).await;
    h.session.set_model(model(&h, "agent", "default"), false).await.unwrap();

    for (what, change) in changes {
        let h = harness_with(options(), change).await;
        let result = h.session.set_model(model(&h, "agent", "default"), false).await;
        let error = result.expect_err(what).to_string();
        assert!(error.starts_with("Model agent/default is an ACP agent"), "{what}: {error}");
    }

    // A piece changed after the model was chosen: the request is not sent.
    h.session.set_environment(None);
    let _ = h.session.prompt("go", Vec::new()).await;
    let pi_ai::Message::Assistant(last) = h.session.messages().pop().unwrap() else { panic!("no response") };
    assert!(last.error_message.unwrap().contains("is an ACP agent"));
}

#[tokio::test]
async fn codemode_classifiers_and_image_models_stay_in_the_range() {
    let settings = json!({"defaultTools": ["codemode"]});
    let h = harness(Options { settings, ..Options::default() }).await;
    h.session.set_model_range(Some(Arc::new(Only(&["tiny"]))));
    let code = r#"
        const c = await models.classify({ provider: "typesafe", id: "jev-latest" },
            { state: { text: "x" }, questions: { q: { type: "bool", instructions: "x",
                criteria: { true: "a", false: "b" } } } });
        const i = await models.generateImages({ provider: "openrouter", id: "google/gemini-2.5-flash-image" },
            { input: [{ type: "text", text: "x" }] });
        return [c.errorMessage, i.errorMessage].join(" | ");
    "#;
    let result = crate::agent_session::codemode::run(&h, code).await;
    let text = crate::agent_session::tool_support::result_text(&result);
    for model in ["typesafe/jev-latest", "openrouter/google/gemini-2.5-flash-image"] {
        assert!(text.contains(&format!("Model {model} is outside this session's model range")), "{text}");
    }
}

/// Counts how often the meter is asked after a response.
struct Asked(Arc<std::sync::atomic::AtomicUsize>);

impl UsageMeter for Asked {
    fn cost(&self, _: &AgentSession) -> f64 {
        0.0
    }

    fn exhausted(&self, _: &AgentSession, _: RunLimits, turns: u32) -> Option<RunLimitKind> {
        if turns > 0 {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        None
    }
}

/// The meter may read the whole session, so a run that ends anyway does not ask it.
#[tokio::test]
async fn the_meter_is_not_asked_after_the_final_response() {
    let h = harness(Options { responses: vec![FauxResponse::text("done")], ..Options::default() }).await;
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    h.session.set_usage_meter(Some(Arc::new(Asked(asked.clone()))));
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}
