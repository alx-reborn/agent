//! ALX: the context sockets. Another system prompt and another memory are what the model gets,
//! and without them it gets no prompt and only the current run.

use std::sync::Arc;

use pi_ai::providers::faux::FauxResponse;
use pi_ai::{Message, transcript::system_message_text};
use pi_coding_agent::agent_session::{AgentSession, Memory, Prompt};
use pi_coding_agent::system_prompt::{BuildSystemPromptOptions, SystemPromptSections};
use serde_json::json;

use crate::agent_session::harness::{Harness, Options, harness, text};

fn read_call() -> FauxResponse {
    FauxResponse::tool_call("r1", "read", json!({"path": "notes.txt"}))
}

/// The system prompt of the request `index` as the model replays it.
fn prompt_of(h: &Harness, index: usize) -> String {
    let context = &h.requests()[index];
    context.system_prompt.clone().unwrap_or_else(|| {
        pi_ai::transcript::current_system_message(&context.messages)
            .map(|system| system_message_text(&system))
            .unwrap_or_default()
    })
}

fn sent(h: &Harness, index: usize) -> Vec<String> {
    h.requests()[index].messages.iter().filter(|m| !matches!(m, Message::System(_))).map(text).collect()
}

struct Pirate;

impl Prompt for Pirate {
    fn sections(&self, _: &AgentSession, _: &BuildSystemPromptOptions) -> anyhow::Result<SystemPromptSections> {
        Ok(vec![("preamble".into(), "You are a pirate.".into())])
    }
}

#[tokio::test]
async fn the_default_prompt_and_memory_are_pi() {
    let h =
        harness(Options { responses: vec![FauxResponse::text("a"), FauxResponse::text("b")], ..Options::default() })
            .await;
    h.session.prompt("one", Vec::new()).await.unwrap();
    h.session.prompt("two", Vec::new()).await.unwrap();
    assert!(prompt_of(&h, 1).starts_with("You are an expert coding assistant"), "{}", prompt_of(&h, 1));
    assert_eq!(h.session.system_prompt(), prompt_of(&h, 1));
    assert_eq!(sent(&h, 1), ["one", "a", "two"]);
}

#[tokio::test]
async fn another_prompt_is_the_one_sent_and_none_sends_none() {
    let h =
        harness(Options { responses: vec![FauxResponse::text("a"), FauxResponse::text("b")], ..Options::default() })
            .await;
    h.session.set_prompt(Some(Arc::new(Pirate)));
    assert_eq!(h.session.system_prompt(), "You are a pirate.");
    h.session.prompt("one", Vec::new()).await.unwrap();
    assert_eq!(prompt_of(&h, 0), "You are a pirate.");
    // "You are a pirate." is 17 characters.
    assert_eq!(h.session.context_breakdown().system_prompt, 5);

    h.session.set_prompt(None);
    assert_eq!(h.session.system_prompt(), "");
    assert_eq!(h.session.context_breakdown().system_prompt, 0);
    h.session.prompt("two", Vec::new()).await.unwrap();
    assert_eq!(prompt_of(&h, 1), "");
}

/// Puts a remembered fact first.
struct Notes;

impl Memory for Notes {
    fn recall(&self, _: &AgentSession, mut history: Vec<Message>) -> Vec<Message> {
        history.insert(0, Message::user("remember: blue"));
        history
    }
}

#[tokio::test]
async fn another_memory_shapes_each_request_and_not_the_session() {
    let h = harness(Options { responses: vec![FauxResponse::text("a")], ..Options::default() }).await;
    h.session.set_memory(Some(Arc::new(Notes)));
    h.session.prompt("one", Vec::new()).await.unwrap();
    assert_eq!(sent(&h, 0), ["remember: blue", "one"]);
    assert!(!h.session.messages().iter().any(|message| text(message) == "remember: blue"));
}

#[tokio::test]
async fn without_memory_a_request_holds_the_current_run_with_its_tool_calls() {
    let h = harness(Options {
        responses: vec![FauxResponse::text("a"), read_call(), FauxResponse::text("done")],
        files: vec![("notes.txt", "from notes")],
        ..Options::default()
    })
    .await;
    h.session.set_memory(None);
    h.session.prompt("one", Vec::new()).await.unwrap();
    // Timestamps are in milliseconds; the runs must not share one.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    h.session.prompt("two", Vec::new()).await.unwrap();
    assert_eq!(sent(&h, 1), ["two"]);
    assert_eq!(sent(&h, 2), ["two", "", "from notes"]);
    assert!(prompt_of(&h, 2).starts_with("You are an expert coding assistant"));
    assert_eq!(h.session.messages().iter().filter(|m| !matches!(m, Message::System(_))).count(), 6);
}
