//! ALX: the contract every loop in the socket must keep, run against the default loop and a
//! second, minimal one. A new loop is added to `loops()`.

use crate::support;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures::{FutureExt, StreamExt};
use pi_agent::{
    Agent, AgentContext, AgentEvent, AgentHooks, AgentInitialState, AgentLoop, AgentLoopConfig, AgentLoopTurnUpdate,
    AgentTurnDecision, DefaultLoop, EventSink, PrepareNextTurnContext, PrepareRequestContext, RunToolCallOptions,
    SharedTool, default_convert_to_llm, run_tool_call,
};
use pi_ai::{
    AssistantMessage, AssistantMessageEvent, ContentBlock, Context, Message, StreamOptions, ThinkingLevel,
    ToolResultMessage,
};
use serde_json::json;
use support::*;
use tokio_util::sync::CancellationToken;

/// Ask the model, run its tool calls, repeat. No streaming updates, no queues.
struct TinyLoop;

async fn tiny(
    context: &mut AgentContext,
    config: &AgentLoopConfig,
    emit: &EventSink,
    cancel: &CancellationToken,
    mut added: Vec<Message>,
) -> Vec<Message> {
    let mut first = true;
    while !cancel.is_cancelled() {
        let model = config.model.clone();
        if !first && let Some(prepare) = &config.prepare_next_turn {
            let turn = PrepareNextTurnContext {
                message: last_reply(context),
                tool_results: &[],
                context,
                new_messages: &added,
            };
            if let Some(replaced) = prepare(turn, cancel.clone()).await.and_then(|update| update.context) {
                *context = replaced;
            }
        }
        first = false;
        if let Some(prepare) = &config.prepare_request {
            let request = PrepareRequestContext { context, model: &model, thinking_level: ThinkingLevel::Off };
            if let Some(replaced) = prepare(request, cancel.clone()).await.and_then(|update| update.context) {
                *context = replaced;
            }
        }
        let mut messages = context.messages.clone();
        if let Some(transform) = &config.transform_context {
            messages = transform(messages, cancel.clone()).await;
        }
        let request = Context {
            system_prompt: context.system_prompt.clone(),
            messages: default_convert_to_llm(&messages),
            tools: context.tools.iter().map(|tool| tool.declaration()).collect(),
        };
        let options = StreamOptions { cancel: cancel.clone(), ..StreamOptions::default() };
        let stream_fn = config.stream_fn.as_ref().expect("tests set a stream function");
        let mut response = stream_fn(&config.model, &request, options);
        let mut reply: Option<AssistantMessage> = None;
        while let Some(event) = response.next().await {
            if let AssistantMessageEvent::Done { message, .. } | AssistantMessageEvent::Error { error: message, .. } =
                event
            {
                reply = Some(message);
            }
        }
        let Some(reply) = reply else { break };
        record(context, &mut added, emit, Message::Assistant(reply.clone())).await;
        let mut results = Vec::new();
        for block in &reply.content {
            let ContentBlock::ToolCall(call) = block else { continue };
            let outcome = run_tool_call(
                call.clone(),
                RunToolCallOptions {
                    tools: &context.tools,
                    assistant_message: &reply,
                    context,
                    before_tool_call: config.before_tool_call.as_ref(),
                    after_tool_call: config.after_tool_call.as_ref(),
                    parent_tool_call_id: None,
                    tool_context: None,
                    on_update: None,
                    cancel: cancel.clone(),
                },
            )
            .await;
            let result = ToolResultMessage {
                tool_call_id: outcome.tool_call.id,
                tool_name: outcome.tool_call.name,
                content: outcome.result.content,
                is_error: outcome.is_error,
                ..Default::default()
            };
            record(context, &mut added, emit, Message::ToolResult(result.clone())).await;
            results.push(result);
        }
        let decision = match &config.finish_turn {
            Some(finish) => {
                let turn = pi_agent::AgentTurnContext {
                    message: &reply,
                    tool_results: &results,
                    context,
                    new_messages: &added,
                };
                finish(turn, cancel.clone()).await
            }
            None => None,
        };
        let done = match decision {
            Some(AgentTurnDecision::Continue) => false,
            Some(AgentTurnDecision::End) => true,
            None => results.is_empty(),
        };
        if done {
            break;
        }
    }
    emit(AgentEvent::AgentEnd { messages: added.clone() }).await;
    added
}

fn last_reply(context: &AgentContext) -> &AssistantMessage {
    context
        .messages
        .iter()
        .rev()
        .find_map(|message| match message {
            Message::Assistant(reply) => Some(reply),
            _ => None,
        })
        .expect("a turn after the first follows a reply")
}

async fn record(context: &mut AgentContext, added: &mut Vec<Message>, emit: &EventSink, message: Message) {
    context.messages.push(message.clone());
    added.push(message.clone());
    emit(AgentEvent::MessageStart { message: message.clone() }).await;
    emit(AgentEvent::MessageEnd { message }).await;
}

#[async_trait]
impl AgentLoop for TinyLoop {
    async fn run(
        &self,
        prompts: Vec<Message>,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> Vec<Message> {
        emit(AgentEvent::AgentStart).await;
        let mut added = Vec::new();
        for prompt in prompts {
            record(context, &mut added, &emit, prompt).await;
        }
        tiny(context, config, &emit, &cancel, added).await
    }

    async fn resume(
        &self,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> anyhow::Result<Vec<Message>> {
        anyhow::ensure!(!context.messages.is_empty(), "Cannot continue: no messages in context");
        emit(AgentEvent::AgentStart).await;
        Ok(tiny(context, config, &emit, &cancel, Vec::new()).await)
    }
}

fn loops() -> Vec<(&'static str, Arc<dyn AgentLoop>)> {
    vec![("default", Arc::new(DefaultLoop)), ("tiny", Arc::new(TinyLoop))]
}

/// An agent with the `echo` tool whose model calls it once and then answers.
fn agent(agent_loop: Arc<dyn AgentLoop>, log: Arc<Mutex<Vec<String>>>) -> (Agent, Arc<Mutex<Vec<Request>>>) {
    let (requests, stream_fn) = sequence(vec![tool_use(vec![call("1", "echo", json!({"value": "hi"}))])]);
    let tool: SharedTool = FnTool::echo();
    let agent =
        Agent::with_initial_state(AgentInitialState { model: Some(model()), tools: vec![tool], ..Default::default() });
    let mut hooks = AgentHooks { stream_fn: Some(stream_fn), ..AgentHooks::default() };
    let seen = log.clone();
    hooks.transform_context = Some(Arc::new(move |messages, _| {
        seen.lock().unwrap().push("context".into());
        async move { messages }.boxed()
    }));
    let seen = log.clone();
    hooks.before_tool_call = Some(Arc::new(move |_, _| {
        seen.lock().unwrap().push("before_tool".into());
        async { None }.boxed()
    }));
    let seen = log.clone();
    hooks.after_tool_call = Some(Arc::new(move |_, _| {
        seen.lock().unwrap().push("after_tool".into());
        async { None }.boxed()
    }));
    let seen = log.clone();
    hooks.prepare_request = Some(Arc::new(move |_, _| {
        seen.lock().unwrap().push("prepare_request".into());
        async { None }.boxed()
    }));
    let seen = log.clone();
    hooks.prepare_next_turn = Some(Arc::new(move |_, _| {
        seen.lock().unwrap().push("prepare_next_turn".into());
        async { None }.boxed()
    }));
    let seen = log;
    hooks.finish_turn = Some(Arc::new(move |_, _| {
        seen.lock().unwrap().push("finish_turn".into());
        async { None }.boxed()
    }));
    agent.set_hooks(hooks);
    agent.set_agent_loop(agent_loop);
    (agent, requests)
}

#[tokio::test]
async fn every_loop_calls_the_hooks_and_keeps_the_transcript() {
    for (name, agent_loop) in loops() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (agent, requests) = agent(agent_loop, log.clone());
        agent.prompt("go", Vec::new()).await.unwrap();
        assert_eq!(
            *log.lock().unwrap(),
            [
                "prepare_request",
                "context",
                "before_tool",
                "after_tool",
                "finish_turn",
                "prepare_next_turn",
                "prepare_request",
                "context",
                "finish_turn"
            ],
            "{name}"
        );
        assert_eq!(requests.lock().unwrap().len(), 2, "{name}");
        let messages = agent.state().messages;
        let added: Vec<_> = roles(&messages).into_iter().filter(|role| *role != "system").collect();
        assert_eq!(added, ["user", "assistant", "toolResult", "assistant"], "{name}");
    }
}

#[tokio::test]
async fn every_loop_stops_on_abort() {
    for (name, agent_loop) in loops() {
        let (agent, requests) = agent(agent_loop, Arc::default());
        let abort = agent.clone();
        agent.update_hooks(|hooks| {
            hooks.before_tool_call = Some(Arc::new(move |_, _| {
                abort.abort();
                async { None }.boxed()
            }));
        });
        agent.prompt("go", Vec::new()).await.unwrap();
        assert_eq!(requests.lock().unwrap().len(), 1, "{name}: no request after abort");
        assert!(!agent.is_running(), "{name}");
    }
}

/// Compaction works by handing the loop a new history: the loop must send that one.
#[tokio::test]
async fn every_loop_uses_the_history_a_hook_replaces() {
    for (name, agent_loop) in loops() {
        let (agent, requests) = agent(agent_loop, Arc::default());
        agent.update_hooks(|hooks| {
            hooks.prepare_next_turn = Some(Arc::new(|turn, _| {
                let mut context = turn.context.clone();
                context.messages.insert(0, Message::user("summary"));
                async { Some(AgentLoopTurnUpdate { context: Some(context), ..Default::default() }) }.boxed()
            }));
        });
        agent.prompt("go", Vec::new()).await.unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(user_texts(&requests[1].context).first().map(String::as_str), Some("summary"), "{name}");
    }
}
