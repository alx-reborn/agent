//! ALX: session persistence is a socket. A session records into the [`SessionManager`] its
//! [`Persistence`] gives for the one the caller built; [`SessionFiles`] keeps it, which is
//! pi-rust: session files, or memory under `--no-session`. With none, the session is held in
//! memory, as under `--no-session`, also when it was read from a file.
//!
//! The file format and the listing of sessions are [`SessionManager`]'s and not part of this.

use super::{AgentSession, lock};
use crate::session::SessionManager;

/// Why no session file is forked without persistence.
pub const NO_FORK: &str = "Cannot fork a session with a structure that records no sessions";

pub trait Persistence: Send + Sync {
    /// The manager a new session records into. `manager` may be new, resumed or forked.
    fn open(&self, manager: SessionManager) -> anyhow::Result<SessionManager>;
}

/// pi-rust's session files.
pub struct SessionFiles;

impl Persistence for SessionFiles {
    fn open(&self, manager: SessionManager) -> anyhow::Result<SessionManager> {
        Ok(manager)
    }
}

impl AgentSession {
    /// False when this session has no persistence: then nothing else may write a session file
    /// for it either.
    pub(crate) fn has_persistence(&self) -> bool {
        lock(&self.pieces).persistence.is_some()
    }
}
