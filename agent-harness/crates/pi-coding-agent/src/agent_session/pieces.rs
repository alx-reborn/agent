//! ALX: the pieces of an agent that sit in sockets. [`Pieces::default`] is pi-rust's agent; each
//! field can be replaced or removed, at creation (`CreateAgentSessionOptions::pieces`) or on a
//! running session.

use std::sync::Arc;

use super::{Check, DefaultToolbox, ExtensionToolHooks, ToolHooks, Toolbox};

#[derive(Clone)]
pub struct Pieces {
    /// The built-in tools; `None` gives the session no built-in tools.
    pub toolbox: Option<Arc<dyn Toolbox>>,
    /// What runs around each tool call and may change it: the extension handlers.
    pub tool_hooks: Option<Arc<dyn ToolHooks>>,
    /// Verification, run in order. Empty by default.
    pub checks: Vec<Arc<dyn Check>>,
}

impl Default for Pieces {
    fn default() -> Self {
        Self {
            toolbox: Some(Arc::new(DefaultToolbox)),
            tool_hooks: Some(Arc::new(ExtensionToolHooks)),
            checks: Vec::new(),
        }
    }
}
