//! ALX: compaction is a socket. The session calls its [`Compactor`] at every moment it may
//! compact; [`DefaultCompactor`] is pi-rust's compaction, unchanged, and a session can be given
//! another one or none. With none, nothing is compacted and a context overflow ends the run.

use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use pi_ai::{AssistantMessage, Model, StopReason, is_context_overflow};

use super::{AgentSession, AgentSessionEvent, CompactionReason, lock};
use crate::compaction::{CompactionResult, exceeds_compaction_threshold};

const UNAVAILABLE: &str = "this session has no compaction";

#[async_trait]
pub trait Compactor: Send + Sync {
    /// Between two turns of one run, before the next request.
    async fn before_next_response(&self, session: &AgentSession);

    /// After a run, and before a new prompt for the last response (`skip_aborted` false).
    /// Overflow recovery happens here. True continues the run; before a prompt it is ignored.
    async fn after_response(
        &self,
        session: &AgentSession,
        response: &AssistantMessage,
        entry_id: Option<&str>,
        skip_aborted: bool,
        tool_results: &[String],
    ) -> bool;

    /// A virtual selection was routed to `routed`. True when the history was rewritten.
    async fn after_routing(&self, session: &AgentSession, selected: &Model, routed: &Model) -> bool;

    /// `/compact` and RPC `compact`. Stopping the current operation is up to the implementation.
    async fn compact(
        &self,
        session: &AgentSession,
        custom_instructions: Option<&str>,
    ) -> anyhow::Result<CompactionResult>;
}

/// pi-rust's compaction.
pub struct DefaultCompactor;

#[async_trait]
impl Compactor for DefaultCompactor {
    async fn before_next_response(&self, session: &AgentSession) {
        session.default_compact_before_next_response().await;
    }

    async fn after_response(
        &self,
        session: &AgentSession,
        response: &AssistantMessage,
        entry_id: Option<&str>,
        skip_aborted: bool,
        tool_results: &[String],
    ) -> bool {
        session.default_check_compaction(response, entry_id, skip_aborted, tool_results).await
    }

    async fn after_routing(&self, session: &AgentSession, selected: &Model, routed: &Model) -> bool {
        session.default_compact_after_routing(selected, routed).await
    }

    async fn compact(
        &self,
        session: &AgentSession,
        custom_instructions: Option<&str>,
    ) -> anyhow::Result<CompactionResult> {
        session.default_compact(custom_instructions).await
    }
}

impl AgentSession {
    /// Replace the compaction of this session, or remove it with `None`.
    pub fn set_compactor(&self, compactor: Option<Arc<dyn Compactor>>) {
        lock(&self.pieces).compactor = compactor;
    }

    fn compactor(&self) -> Option<Arc<dyn Compactor>> {
        lock(&self.pieces).compactor.clone()
    }

    /// Summarize older history now (`/compact`, RPC `compact`).
    pub async fn compact(&self, custom_instructions: Option<&str>) -> anyhow::Result<CompactionResult> {
        match self.compactor() {
            Some(compactor) => compactor.compact(self, custom_instructions).await,
            None => {
                // The interactive `/compact` shows events, not the returned error.
                let message = format!("Compaction failed: {UNAVAILABLE}");
                self.emit_compaction_error(CompactionReason::Manual, message.clone());
                anyhow::bail!(message)
            }
        }
    }

    pub(crate) async fn compact_before_next_response(&self) {
        if let Some(compactor) = self.compactor() {
            compactor.before_next_response(self).await;
        }
    }

    pub(crate) async fn check_compaction(
        &self,
        response: &AssistantMessage,
        entry_id: Option<&str>,
        skip_aborted: bool,
        tool_results: &[String],
    ) -> bool {
        match self.compactor() {
            Some(compactor) => compactor.after_response(self, response, entry_id, skip_aborted, tool_results).await,
            None => false,
        }
    }

    pub(crate) async fn compact_after_routing(&self, selected: &Model, routed: &Model) -> bool {
        match self.compactor() {
            Some(compactor) => compactor.after_routing(self, selected, routed).await,
            None => false,
        }
    }

    /// The route stands; a smaller window of the routed model compacts before the request.
    async fn default_compact_after_routing(&self, selected: &Model, routed: &Model) -> bool {
        let settings = self.compaction_settings(Some(selected));
        let exceeds = exceeds_compaction_threshold(&self.session_manager(), routed, &settings);
        if exceeds {
            self.run_auto_compaction(CompactionReason::Threshold, false).await;
        }
        exceeds
    }

    /// Without compaction an overflow cannot be recovered: end the run, queued messages included.
    pub(crate) fn fail_on_overflow_without_compaction(&self, response: &AssistantMessage) -> anyhow::Result<()> {
        if self.compactor().is_some() || response.stop_reason == StopReason::Stop {
            return Ok(());
        }
        let window = self.limits_model_for(response).map_or(0, |model| model.context_window);
        if !is_context_overflow(response, Some(window)) {
            return Ok(());
        }
        let mut message = format!(
            "Context overflow and {UNAVAILABLE}. Start a new session or switch to a model with a larger context window."
        );
        if let Some(error) = &response.error_message {
            message = format!("{message} Provider error: {error}");
        }
        // RPC has already answered the prompt, so it sees only events.
        self.emit_compaction_error(CompactionReason::Overflow, message.clone());
        anyhow::bail!(message)
    }

    /// Extensions can append compaction entries at turn boundaries; without compaction they are
    /// dropped and the other entries kept.
    pub(crate) fn allowed_boundary_drafts<'a>(&self, drafts: &'a [serde_json::Value]) -> Cow<'a, [serde_json::Value]> {
        if self.compactor().is_some() {
            return Cow::Borrowed(drafts);
        }
        Cow::Owned(drafts.iter().filter(|draft| draft["type"] != "compaction").cloned().collect())
    }

    fn emit_compaction_error(&self, reason: CompactionReason, message: String) {
        self.emit(&AgentSessionEvent::CompactionEnd {
            reason,
            result: None,
            aborted: false,
            will_retry: false,
            error_message: Some(message),
        });
    }
}
