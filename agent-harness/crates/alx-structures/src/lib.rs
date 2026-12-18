//! ALX: the named agent structures, one per file (docs/alx/STRUCTURES.md). A structure chooses
//! the pieces of every session; what it does not mention stays as the default.

mod default;
mod no_session;

use pi_coding_agent::agent_session::Structure;

/// The names `alxa --structure` takes. `default` runs without the flag.
pub const STRUCTURES: &[(&str, Structure)] =
    &[("default", Structure(default::pieces)), ("no-session", Structure(no_session::pieces))];
