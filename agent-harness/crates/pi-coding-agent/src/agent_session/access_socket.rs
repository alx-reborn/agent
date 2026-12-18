//! ALX: permissions and the execution environment are sockets.
//!
//! - [`Permissions`] may deny any tool call. A session has none by default: everything is
//!   allowed. An ACP client still asks its own user after it.
//! - An [`Environment`] is where the session's commands and built-in tools run;
//!   [`LocalEnvironment`] is this machine, as in pi-rust. With none, nothing can be run: the
//!   default toolbox offers no tools and `!` commands fail.
//!
//! The environment covers the built-in tools and `!` commands. Extensions, MCP servers,
//! `codemode` and the loading of context files and skills run where pi-rust runs them.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use pi_agent::BeforeToolCall;
use pi_ai::Model;
use tokio_util::sync::CancellationToken;

use super::bash::{BashResult, execute_bash_command};
use super::{AgentSession, lock};
use crate::tools::ToolsOptions;

#[async_trait]
pub trait Permissions: Send + Sync {
    /// `None` allows the call; a reason denies it. Nested calls are asked too.
    async fn deny(
        &self,
        session: &AgentSession,
        call: &BeforeToolCall<'_>,
        cancel: &CancellationToken,
    ) -> Option<String>;
}

#[async_trait]
pub trait Environment: Send + Sync {
    /// True only for this machine as pi-rust uses it; see [`AgentSession::acts_as_default`].
    fn is_default(&self) -> bool {
        false
    }

    /// Set the backends of the built-in tools.
    fn configure(&self, _options: &mut ToolsOptions) {}

    /// Run a `!` command of the user.
    async fn run(
        &self,
        command: &str,
        cwd: &Path,
        shell_path: Option<&Path>,
        cancel: &CancellationToken,
        on_chunk: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> anyhow::Result<BashResult>;
}

/// pi-rust: this machine.
pub struct LocalEnvironment;

#[async_trait]
impl Environment for LocalEnvironment {
    fn is_default(&self) -> bool {
        true
    }

    async fn run(
        &self,
        command: &str,
        cwd: &Path,
        shell_path: Option<&Path>,
        cancel: &CancellationToken,
        on_chunk: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> anyhow::Result<BashResult> {
        execute_bash_command(command, cwd, shell_path, cancel, on_chunk).await
    }
}

impl AgentSession {
    /// Whether permissions, checks, hooks, toolbox and environment are all pi-rust's.
    fn acts_as_default(&self) -> bool {
        let pieces = lock(&self.pieces);
        pieces.permissions.is_none()
            && pieces.checks.is_empty()
            && pieces.tool_hooks.as_ref().is_some_and(|hooks| hooks.is_default())
            && pieces.toolbox.as_ref().is_some_and(|toolbox| toolbox.is_default())
            && pieces.environment.as_ref().is_some_and(|environment| environment.is_default())
    }

    /// Why no request may go to `model`. An ACP agent runs its own tools, past the pieces above.
    pub(crate) fn model_refusal(&self, model: &Model) -> Option<String> {
        if !self.allows_model(model) {
            return Some(super::model_socket::outside_range(model));
        }
        (model.api == pi_ai::providers::acp::API && !self.acts_as_default()).then(|| {
            format!(
                "Model {}/{} is an ACP agent, which runs its own tools: this session's permissions, checks, hooks, \
                 toolbox and environment cannot apply to it. Choose another model or the default structure.",
                model.provider, model.id
            )
        })
    }

    /// Replace the permissions of this session; `None` allows everything.
    pub fn set_permissions(&self, permissions: Option<Arc<dyn Permissions>>) {
        lock(&self.pieces).permissions = permissions;
    }

    pub(crate) async fn denied(&self, call: &BeforeToolCall<'_>, cancel: &CancellationToken) -> Option<String> {
        let permissions = lock(&self.pieces).permissions.clone()?;
        permissions.deny(self, call, cancel).await
    }

    /// Replace where this session runs things, or remove it with `None`.
    pub fn set_environment(&self, environment: Option<Arc<dyn Environment>>) {
        lock(&self.pieces).environment = environment;
        self.rebuild_builtin_tools();
    }

    pub(crate) fn environment(&self) -> Option<Arc<dyn Environment>> {
        lock(&self.pieces).environment.clone()
    }
}
