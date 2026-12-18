//! ALX: the tool system and its hooks are sockets.
//!
//! - A [`Toolbox`] supplies the built-in tools; [`DefaultToolbox`] is pi-rust's. Extension, MCP,
//!   `codemode`, `tool_search` and SDK tools are registered on their own and are not part of it.
//! - [`ToolHooks`] may change a call or its result; [`ExtensionToolHooks`] runs the extension
//!   `tool_call` and `tool_result` handlers, as pi-rust does.
//! - A [`Check`] verifies at four moments and either passes or sends a message back. A session
//!   has none by default.

use std::sync::Arc;

use async_trait::async_trait;
use pi_agent::{AfterToolCall, AfterToolCallResult, BeforeToolCall, BeforeToolCallResult, SharedTool};
use pi_ai::{AssistantMessage, ContentBlock, Message, StopReason, ToolResultMessage, UserContent};

use super::tools::{ActiveSelection, builtin_tools, default_tool_names};
use super::{AgentSession, lock};
use crate::messages::{CustomMessage, CustomRole};
use crate::tools::ToolsOptions;

/// `custom_type` of the messages checks send back.
pub const CHECK_MESSAGE_TYPE: &str = "check";

pub trait Toolbox: Send + Sync {
    /// True only for pi-rust's own; see [`AgentSession::acts_as_default`].
    fn is_default(&self) -> bool {
        false
    }

    /// The built-in tools of `session`, asked for at creation and on `/reload`.
    fn tools(&self, session: &AgentSession) -> Vec<SharedTool>;

    /// The tools active by default; `None` keeps the `defaultTools` setting and its default.
    fn default_tools(&self) -> Option<Vec<String>> {
        None
    }
}

/// pi-rust's built-in tools.
pub struct DefaultToolbox;

impl Toolbox for DefaultToolbox {
    fn is_default(&self) -> bool {
        true
    }

    fn tools(&self, session: &AgentSession) -> Vec<SharedTool> {
        let Some(environment) = session.environment() else { return Vec::new() };
        let custom = lock(&session.tools).tool_options.clone();
        let mut options = custom.unwrap_or_else(|| ToolsOptions::from_settings(session.settings()));
        environment.configure(&mut options);
        builtin_tools(session.cwd(), session.settings(), Some(&options), session.weak.clone())
    }
}

#[async_trait]
pub trait ToolHooks: Send + Sync {
    /// True only for pi-rust's own; see [`AgentSession::acts_as_default`].
    fn is_default(&self) -> bool {
        false
    }

    /// May block the call or change its arguments.
    async fn before_tool(&self, session: &AgentSession, call: &BeforeToolCall<'_>) -> Option<BeforeToolCallResult>;

    /// May change the result.
    async fn after_tool(&self, session: &AgentSession, call: &AfterToolCall<'_>) -> Option<AfterToolCallResult>;
}

/// The extension `tool_call` and `tool_result` handlers.
pub struct ExtensionToolHooks;

#[async_trait]
impl ToolHooks for ExtensionToolHooks {
    fn is_default(&self) -> bool {
        true
    }

    async fn before_tool(&self, session: &AgentSession, call: &BeforeToolCall<'_>) -> Option<BeforeToolCallResult> {
        let (result, blocker) = session.extension_tool_call(call).await;
        if let Some(blocked) = result.as_ref().filter(|result| result.block) {
            let reason = blocked.reason.as_deref();
            let input = blocked.args.as_ref().unwrap_or(call.args);
            session.emit_tool_call_blocked(call, input, reason, "extension", blocker.as_deref());
        }
        result
    }

    async fn after_tool(&self, session: &AgentSession, call: &AfterToolCall<'_>) -> Option<AfterToolCallResult> {
        session.extension_tool_result(call).await
    }
}

/// One verification. Every method passes by default; implement the moments that matter.
///
/// A check that keeps answering keeps the agent running: it must pass once it is satisfied.
/// `--max-turns` still ends the run.
#[async_trait]
pub trait Check: Send + Sync {
    /// Before a tool runs, nested calls included. A reason blocks the call.
    async fn before_tool(&self, _session: &AgentSession, _call: &BeforeToolCall<'_>) -> Option<String> {
        None
    }

    /// After a tool ran. A message is added to its result, and the agent continues.
    async fn after_tool(&self, _session: &AgentSession, _call: &AfterToolCall<'_>) -> Option<String> {
        None
    }

    /// After a turn that did not fail. A message is sent before the next request.
    async fn after_turn(
        &self,
        _session: &AgentSession,
        _response: &AssistantMessage,
        _results: &[ToolResultMessage],
    ) -> Option<String> {
        None
    }

    /// When the run is about to end without an error. A message makes it continue.
    async fn before_stop(&self, _session: &AgentSession) -> Option<String> {
        None
    }
}

fn failed(response: &AssistantMessage) -> bool {
    matches!(response.stop_reason, StopReason::Error | StopReason::Aborted)
}

impl AgentSession {
    /// Replace the built-in tools of this session, or remove them with `None`.
    pub fn set_toolbox(&self, toolbox: Option<Arc<dyn Toolbox>>) {
        lock(&self.pieces).toolbox = toolbox;
        self.rebuild_builtin_tools();
    }

    /// Ask the toolbox again and keep the active tools.
    pub(crate) fn rebuild_builtin_tools(&self) {
        let builtins = self.builtin_tools();
        {
            let defaults = self.current_default_tools();
            let mut tools = lock(&self.tools);
            tools.note_turned_off();
            let mut names = tools.registry.active_names();
            names.extend(defaults.into_iter().filter(|name| !tools.turned_off(name)));
            tools.set_builtin(builtins);
            tools.refresh(ActiveSelection { names: Some(names), include_all_registered: false });
        }
        self.sync_agent_tools();
    }

    pub(crate) fn toolbox(&self) -> Option<Arc<dyn Toolbox>> {
        lock(&self.pieces).toolbox.clone()
    }

    /// Replace what runs around each tool call, or remove it with `None`.
    pub fn set_tool_hooks(&self, hooks: Option<Arc<dyn ToolHooks>>) {
        lock(&self.pieces).tool_hooks = hooks;
    }

    pub(crate) fn tool_hooks(&self) -> Option<Arc<dyn ToolHooks>> {
        lock(&self.pieces).tool_hooks.clone()
    }

    /// Replace the checks of this session.
    pub fn set_checks(&self, checks: Vec<Arc<dyn Check>>) {
        lock(&self.pieces).checks = checks;
    }

    pub fn checks(&self) -> Vec<Arc<dyn Check>> {
        lock(&self.pieces).checks.clone()
    }

    /// The `defaultTools` of the toolbox or of the settings, with `modifiers`.
    pub(crate) fn toolbox_default_tools(&self, modifiers: &[String]) -> Vec<String> {
        match self.toolbox().and_then(|toolbox| toolbox.default_tools()) {
            Some(names) => crate::settings::tools::apply_tool_modifiers(&names, modifiers),
            None => default_tool_names(self.settings(), modifiers),
        }
    }

    /// The first reason a check gives against `call`.
    pub(crate) async fn check_before_tool(&self, call: &BeforeToolCall<'_>) -> Option<String> {
        for check in self.checks() {
            if let Some(reason) = check.before_tool(self, call).await {
                return Some(reason);
            }
        }
        None
    }

    /// Every message the checks have about a finished call.
    pub(crate) async fn check_after_tool(&self, call: &AfterToolCall<'_>) -> Vec<ContentBlock> {
        let mut messages = Vec::new();
        for check in self.checks() {
            messages.extend(check.after_tool(self, call).await.map(ContentBlock::text));
        }
        messages
    }

    pub(crate) async fn check_after_turn(&self, response: &AssistantMessage, results: &[ToolResultMessage]) {
        if failed(response) {
            return;
        }
        let mut messages = Vec::new();
        for check in self.checks() {
            messages.extend(check.after_turn(self, response, results).await);
        }
        self.send_check_messages(messages);
    }

    /// Whether a check sent a message, so the run that was about to end goes on.
    pub(crate) async fn check_before_stop(&self) -> bool {
        let checks = self.checks();
        if checks.is_empty() {
            return false;
        }
        let ended_well = self.with_state(|state| {
            let last = state.messages.iter().rev().find_map(|message| match message {
                Message::Assistant(assistant) => Some(assistant),
                _ => None,
            });
            last.is_some_and(|assistant| !failed(assistant))
        });
        if !ended_well {
            return false;
        }
        let mut messages = Vec::new();
        for check in checks {
            messages.extend(check.before_stop(self).await);
        }
        !messages.is_empty() && !self.limit_forbids_continuing() && self.send_check_messages(messages)
    }

    /// Queue `messages` as one message before the next request of the run.
    fn send_check_messages(&self, messages: Vec<String>) -> bool {
        if messages.is_empty() {
            return false;
        }
        let message = CustomMessage {
            custom_type: CHECK_MESSAGE_TYPE.into(),
            content: UserContent::Text(messages.join("\n\n")),
            display: Some(true),
            details: None,
            timestamp: pi_ai::now_ms(),
        };
        self.agent.steer(message.into_message());
        true
    }
}
