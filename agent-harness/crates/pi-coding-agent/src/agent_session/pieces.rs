//! ALX: everything a session is made of, one field per socket, given at creation
//! (`CreateAgentSessionOptions::pieces`); most can also be replaced on a running session.
//! [`Pieces::default`] is pi-rust's behaviour for each. A [`Structure`] builds the pieces of every
//! session of a process: the first, replaced ones and child sessions.

use std::sync::Arc;

use pi_agent::{AgentLoop, DefaultLoop};

use super::{
    ChatHistory, Check, Checkpointer, Compactor, DefaultCompactor, DefaultPrompt, DefaultToolbox, Environment,
    ExtensionToolHooks, FileCheckpoints, LocalEnvironment, Memory, ModelRange, Permissions, Persistence, Prompt,
    SessionFiles, SessionUsage, ToolHooks, Toolbox, UsageMeter,
};

/// Builds the pieces of one session. It is called once per session, so a piece that holds state
/// (the file checkpoints) is not shared between them.
#[derive(Clone, Copy)]
pub struct Structure(pub fn() -> Pieces);

impl Structure {
    pub fn pieces(self) -> Pieces {
        (self.0)()
    }
}

impl Default for Structure {
    fn default() -> Self {
        Self(Pieces::default)
    }
}

#[derive(Clone)]
pub struct Pieces {
    /// What runs the turns. Read when a session is created (later: `Agent::set_agent_loop`).
    pub agent_loop: Arc<dyn AgentLoop>,
    /// What compacts the history; `None` compacts nothing.
    pub compactor: Option<Arc<dyn Compactor>>,
    /// What records and rewinds for `/undo`; `None` records nothing.
    pub checkpointer: Option<Arc<dyn Checkpointer>>,
    /// The built-in tools; `None` gives the session no built-in tools.
    pub toolbox: Option<Arc<dyn Toolbox>>,
    /// What runs around each tool call and may change it: the extension handlers.
    pub tool_hooks: Option<Arc<dyn ToolHooks>>,
    /// Verification, run in order. Empty by default.
    pub checks: Vec<Arc<dyn Check>>,
    /// The system prompt; `None` sends none.
    pub prompt: Option<Arc<dyn Prompt>>,
    /// What the model is given of the conversation; `None` gives it the current run only.
    pub memory: Option<Arc<dyn Memory>>,
    /// Where the session is recorded; `None` keeps it in memory. Read when a session is created.
    pub persistence: Option<Arc<dyn Persistence>>,
    /// What may deny a tool call; `None`, the default, allows everything.
    pub permissions: Option<Arc<dyn Permissions>>,
    /// Where the built-in tools and `!` commands run; `None` runs nothing.
    pub environment: Option<Arc<dyn Environment>>,
    /// Which models may be used; `None`, the default, allows every model.
    pub model_range: Option<Arc<dyn ModelRange>>,
    /// Usage and run limits; `None` limits nothing.
    pub usage: Option<Arc<dyn UsageMeter>>,
}

impl Default for Pieces {
    fn default() -> Self {
        Self {
            agent_loop: Arc::new(DefaultLoop),
            compactor: Some(Arc::new(DefaultCompactor)),
            checkpointer: Some(Arc::new(FileCheckpoints::default())),
            toolbox: Some(Arc::new(DefaultToolbox)),
            tool_hooks: Some(Arc::new(ExtensionToolHooks)),
            checks: Vec::new(),
            prompt: Some(Arc::new(DefaultPrompt)),
            memory: Some(Arc::new(ChatHistory)),
            persistence: Some(Arc::new(SessionFiles)),
            permissions: None,
            environment: Some(Arc::new(LocalEnvironment)),
            model_range: None,
            usage: Some(Arc::new(SessionUsage)),
        }
    }
}
