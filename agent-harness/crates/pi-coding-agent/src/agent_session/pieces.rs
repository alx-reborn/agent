//! ALX: a holder for the sockets added with it, given at creation
//! (`CreateAgentSessionOptions::pieces`); most can also be replaced on a running session.
//! [`Pieces::default`] is pi-rust's behaviour for each. It is not the whole agent: the loop,
//! compaction and checkpoints are set on their own, and a replaced or new session of the runtime,
//! or a child session, starts from the default again.

use std::sync::Arc;

use super::{
    ChatHistory, Check, DefaultPrompt, DefaultToolbox, Environment, ExtensionToolHooks, LocalEnvironment, Memory,
    ModelRange, Permissions, Persistence, Prompt, SessionFiles, SessionUsage, ToolHooks, Toolbox, UsageMeter,
};

#[derive(Clone)]
pub struct Pieces {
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
