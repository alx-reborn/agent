//! ALX: a structure reaches every socket of every session the runtime creates, the loop,
//! compaction and checkpoints included.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use pi_agent::{AgentContext, AgentLoop, AgentLoopConfig, DefaultLoop, agent_loop::EventSink};
use pi_ai::Message;
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{AgentSessionRuntime, ForkPosition, Pieces, Structure};
use pi_coding_agent::session::SessionManager;
use tokio_util::sync::CancellationToken;

use crate::agent_session::harness::{Options, harness};

static RUNS: AtomicUsize = AtomicUsize::new(0);

struct Counting;

#[async_trait]
impl AgentLoop for Counting {
    async fn run(
        &self,
        prompts: Vec<Message>,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> Vec<Message> {
        RUNS.fetch_add(1, Ordering::SeqCst);
        DefaultLoop.run(prompts, context, config, emit, cancel).await
    }

    async fn resume(
        &self,
        context: &mut AgentContext,
        config: &AgentLoopConfig,
        emit: EventSink,
        cancel: CancellationToken,
    ) -> anyhow::Result<Vec<Message>> {
        DefaultLoop.resume(context, config, emit, cancel).await
    }
}

fn bare() -> Pieces {
    Pieces { agent_loop: Arc::new(Counting), compactor: None, checkpointer: None, ..Pieces::default() }
}

/// One prompt, answered by this structure's loop, in a session without checkpoints or compaction.
async fn check(runtime: &AgentSessionRuntime, kind: &str) {
    let session = runtime.session();
    let runs = RUNS.load(Ordering::SeqCst);
    session.prompt(kind, Vec::new()).await.unwrap();
    assert_eq!(RUNS.load(Ordering::SeqCst), runs + 1, "{kind}: the loop");
    assert!(session.checkpointer().is_none(), "{kind}: checkpoints");
    let error = session.compact(None).await.unwrap_err().to_string();
    assert!(error.contains("this session has no compaction"), "{kind}: {error}");
}

#[tokio::test]
async fn every_session_of_the_runtime_is_built_from_the_structure() {
    let responses = (0..6).map(|_| FauxResponse::text("answer")).collect();
    let h = harness(Options { responses, ..Options::default() }).await;
    let mut options = h.app_options();
    options.structure = Structure(bare);
    let manager = SessionManager::create(&h.cwd, Some(&h.agent_dir.join("sessions")));
    let runtime = crate::offline_guard::app_runtime(options, manager).await;
    check(&runtime, "startup").await;
    let first = runtime.session().session_file().unwrap();
    runtime.new_session(None, None).await.unwrap();
    check(&runtime, "new").await;
    runtime.switch_session(&first, None).await.unwrap();
    check(&runtime, "resume").await;
    let question = runtime.session().user_messages_for_forking()[1].0.clone();
    runtime.fork(&question, ForkPosition::Before).await.unwrap();
    check(&runtime, "fork").await;
    runtime.clone_session().await.unwrap();
    check(&runtime, "clone").await;
    let imported = h.cwd.join("imported.jsonl");
    std::fs::copy(&first, &imported).unwrap();
    runtime.import_from_jsonl(&imported, None).await.unwrap();
    check(&runtime, "import").await;
    runtime.dispose().await;
}
