//! ALX: the loop is a socket. [`Agent`](crate::Agent) keeps the transcript, the queues and abort;
//! an [`AgentLoop`] runs the turns. [`DefaultLoop`] is pi-rust's loop, unchanged.
//!
//! Every loop must honour what `AgentLoopConfig` asks, because compaction, verification and
//! `/undo` plug in there. `tests/loop_socket.rs` is that contract.

use async_trait::async_trait;
use pi_ai::Message;
use tokio_util::sync::CancellationToken;

use crate::agent_loop::{EventSink, run_agent_loop, run_agent_loop_continue};
use crate::{AgentContext, AgentLoopConfig};

#[async_trait]
pub trait AgentLoop: Send + Sync {
    /// Add `prompts` to the context and run. Returns the messages added during the run.
    async fn run(
        &self,
        prompts: Vec<Message>,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> Vec<Message>;

    /// Run again from the context as it is, without a new prompt.
    async fn resume(
        &self,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> anyhow::Result<Vec<Message>>;
}

/// pi-rust's loop.
pub struct DefaultLoop;

#[async_trait]
impl AgentLoop for DefaultLoop {
    async fn run(
        &self,
        prompts: Vec<Message>,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> Vec<Message> {
        run_agent_loop(prompts, context, config, emit, cancel).await
    }

    async fn resume(
        &self,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> anyhow::Result<Vec<Message>> {
        run_agent_loop_continue(context, config, emit, cancel).await
    }
}
