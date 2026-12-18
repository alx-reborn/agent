//! ALX: `alxa` with the default structure only, for the tests of this crate.

use pi_coding_agent::agent_session::{Pieces, Structure};

fn main() {
    pi_coding_agent::entry::run_main(&[("default", Structure(Pieces::default))]);
}
