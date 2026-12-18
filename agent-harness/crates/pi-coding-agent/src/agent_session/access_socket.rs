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
