//! ALX: the persistence socket. A second one decides where a session is recorded, and without
//! one nothing is written, also for a session read from a file.

use std::path::PathBuf;
use std::sync::Arc;

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{CreateAgentSessionOptions, Persistence, create_agent_session};
use pi_coding_agent::session::SessionManager;

use crate::agent_session::harness::{Harness, Options, harness, harness_with, text};

fn answers(n: usize) -> Options {
    Options { responses: (0..n).map(|_| FauxResponse::text("answer")).collect(), ..Options::default() }
}

fn files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map(|entries| entries.count()).unwrap_or(0)
}

#[tokio::test]
async fn the_default_records_a_session_file() {
    let h = harness(answers(1)).await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    let file = h.session.session_file().unwrap();
    assert!(std::fs::read_to_string(file).unwrap().contains("\"go\""));
}

/// Records every session in one folder of its own.
struct Elsewhere(PathBuf);

impl Persistence for Elsewhere {
    fn open(&self, manager: SessionManager) -> anyhow::Result<SessionManager> {
        Ok(SessionManager::create(manager.cwd(), Some(&self.0)))
    }
}

#[tokio::test]
async fn another_persistence_decides_where_a_session_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = Arc::new(Elsewhere(dir.path().to_path_buf()));
    let h = harness_with(answers(1), |create| create.pieces.persistence = Some(elsewhere)).await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert!(h.session.session_file().unwrap().starts_with(dir.path()));
    assert_eq!(files(dir.path()), 1);
    assert_eq!(files(&h.agent_dir.join("sessions")), 0);
}

#[tokio::test]
async fn without_persistence_a_session_is_never_written() {
    let h: Harness = harness_with(answers(2), |create| create.pieces.persistence = None).await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.prompt("again", Vec::new()).await.unwrap();
    assert_eq!(h.session.session_file(), None);
    assert!(!h.session.session_manager().is_persisted());
    assert_eq!(files(&h.agent_dir.join("sessions")), 0);
    assert!(h.requests()[1].messages.iter().any(|m| text(m) == "go"), "the history is still sent");
}

#[tokio::test]
async fn without_persistence_a_resumed_file_is_read_and_left_as_it_is() {
    let first = harness(answers(2)).await;
    first.session.prompt("go", Vec::new()).await.unwrap();
    let file = first.session.session_file().unwrap();
    let written = std::fs::read(&file).unwrap();

    let manager = SessionManager::open(&file).unwrap();
    let mut create = CreateAgentSessionOptions::new(first.services.clone(), manager);
    create.pieces.persistence = None;
    let session = create_agent_session(create).await.unwrap().session;
    assert!(!session.messages().is_empty());
    session.prompt("again", Vec::new()).await.unwrap();

    assert_eq!(std::fs::read(&file).unwrap(), written);
    assert_eq!(session.session_file(), None);
}
