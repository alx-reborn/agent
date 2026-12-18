//! ALX: checkpoints and rewind are a socket. The session tells its [`Checkpointer`] when a prompt
//! starts and what changed, and asks it to rewind for `/undo`; [`FileCheckpoints`] is pi-rust's
//! file checkpoints, unchanged, and a session can be given another one or none. With none,
//! nothing is recorded and nothing can be rewound.

use std::path::Path;
use std::sync::Arc;

use super::{AgentSession, FileCheckpoints, MAX_CHECKPOINT_FILE_BYTES, UndoCandidate, UndoReport, Written, lock};
use crate::tools::PriorContent;

/// What a rewind did, for `/undo` to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rewound {
    /// Files were restored.
    Files(UndoReport),
    /// Something else was rewound; these lines say what.
    Other(Vec<String>),
}

/// What a session can rewind, one checkpoint per prompt.
///
/// Only the first three methods are needed. The others are for implementations that follow files:
/// their defaults ignore every file change.
pub trait Checkpointer: Send + Sync {
    /// A prompt starts a run: later changes belong to a new checkpoint.
    fn begin_prompt(&self, session: &AgentSession);

    /// `session` is a clone or fork of the one recorded so far; its checkpoints stay.
    fn follow(&self, _session: &AgentSession) {}

    /// Checkpoints that [`Self::rewind`] can go back through.
    fn prompt_count(&self, session: &AgentSession) -> usize;

    /// Rewind the newest checkpoint; `None` when there is none. With `unreported` false, the
    /// changes in [`Self::candidates`] marked as detected stay as they are.
    fn rewind(&self, session: &AgentSession, unreported: bool) -> Option<Rewound>;

    /// What `/undo` says when [`Self::prompt_count`] is zero.
    fn nothing_to_undo(&self) -> String {
        "Nothing to undo in this session.".into()
    }

    /// The files that [`Self::rewind`] would restore. `/undo` asks before the detected ones.
    fn candidates(&self, _session: &AgentSession) -> Vec<UndoCandidate> {
        Vec::new()
    }

    /// Whether [`Self::record`] needs the state of `path` from before the coming change.
    fn wants_prior(&self, _session: &AgentSession, _path: &Path) -> bool {
        false
    }

    /// Files larger than this are passed to [`Self::record`] as not restorable.
    fn max_prior_bytes(&self) -> u64 {
        MAX_CHECKPOINT_FILE_BYTES
    }

    /// The edit or write tool, or an ACP agent, changed `path`.
    fn record(
        &self,
        _session: &AgentSession,
        _path: &Path,
        _prior: Option<PriorContent>,
        _written: Written<'_>,
        _detected: bool,
    ) {
    }

    /// Whether to scan the working directory around each ACP turn, which reports the changes the
    /// agent did not report to [`Self::record`] as detected.
    fn snapshots_workspace(&self) -> bool {
        false
    }
}

impl Checkpointer for FileCheckpoints {
    fn begin_prompt(&self, session: &AgentSession) {
        self.begin_prompt(&session.session_id());
    }

    fn follow(&self, session: &AgentSession) {
        self.follow(&session.session_id());
    }

    fn prompt_count(&self, session: &AgentSession) -> usize {
        self.prompt_count(&session.session_id())
    }

    fn rewind(&self, session: &AgentSession, unreported: bool) -> Option<Rewound> {
        self.undo_with(&session.session_id(), unreported).map(Rewound::Files)
    }

    fn nothing_to_undo(&self) -> String {
        "Nothing to undo: no edit or write tool changes recorded in this session.".into()
    }

    fn candidates(&self, session: &AgentSession) -> Vec<UndoCandidate> {
        self.candidates(&session.session_id())
    }

    fn wants_prior(&self, session: &AgentSession, path: &Path) -> bool {
        self.wants_prior(&session.session_id(), path)
    }

    fn max_prior_bytes(&self) -> u64 {
        self.max_file_bytes()
    }

    fn record(
        &self,
        session: &AgentSession,
        path: &Path,
        prior: Option<PriorContent>,
        written: Written<'_>,
        detected: bool,
    ) {
        self.record_change(&session.session_id(), path, prior, written, detected);
    }

    fn snapshots_workspace(&self) -> bool {
        true
    }
}

impl AgentSession {
    /// Replace the checkpoints of this session, or remove them with `None`.
    pub fn set_checkpointer(&self, checkpointer: Option<Arc<dyn Checkpointer>>) {
        lock(&self.pieces).checkpointer = checkpointer;
    }

    /// What records and rewinds this session, if anything.
    pub fn checkpointer(&self) -> Option<Arc<dyn Checkpointer>> {
        lock(&self.pieces).checkpointer.clone()
    }
}
