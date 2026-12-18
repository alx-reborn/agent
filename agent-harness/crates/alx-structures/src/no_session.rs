//! The default without persistence: sessions are held in memory, so no session file is written
//! or changed. Existing session files can still be read.

use pi_coding_agent::agent_session::Pieces;

pub fn pieces() -> Pieces {
    Pieces { persistence: None, ..Pieces::default() }
}
