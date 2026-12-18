//! ALX: the checkpoint socket behind `/undo`. A second implementation is told of every prompt and
//! tool change and does the rewinding, and without one nothing is recorded or restored.

use std::path::Path;
use std::sync::{Arc, Mutex};

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{AgentSession, Checkpointer, Rewound, UndoCandidate, Written};
use pi_coding_agent::tools::PriorContent;
use serde_json::json;

use crate::interactive::harness::{Options, Ui, local, start};

/// Logs each call and rewinds nothing but its own prompt count.
#[derive(Default)]
struct Recording {
    calls: Mutex<Vec<String>>,
    prompts: Mutex<usize>,
}

impl Recording {
    fn log(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

impl Checkpointer for Recording {
    fn begin_prompt(&self, _: &AgentSession) {
        *self.prompts.lock().unwrap() += 1;
        self.log("begin".into());
    }

    fn prompt_count(&self, _: &AgentSession) -> usize {
        *self.prompts.lock().unwrap()
    }

    fn rewind(&self, _: &AgentSession, unreported: bool) -> Option<Rewound> {
        *self.prompts.lock().unwrap() -= 1;
        self.log(format!("rewind unreported={unreported}"));
        Some(Rewound::Other(vec!["rewound-by-recording".into()]))
    }

    fn candidates(&self, _: &AgentSession) -> Vec<UndoCandidate> {
        self.log("candidates".into());
        vec![UndoCandidate { path: "elsewhere.txt".into(), detected: true }]
    }

    fn wants_prior(&self, _: &AgentSession, path: &Path) -> bool {
        self.log(format!("wants_prior {}", name(path)));
        true
    }

    fn max_prior_bytes(&self) -> u64 {
        4
    }

    fn record(&self, _: &AgentSession, path: &Path, prior: Option<PriorContent>, written: Written<'_>, detected: bool) {
        let prior = match prior {
            Some(PriorContent::Bytes(bytes)) => format!("{:?}", String::from_utf8_lossy(&bytes)),
            Some(PriorContent::Missing) => "missing".into(),
            Some(PriorContent::NotRestorable(_)) => "not-kept".into(),
            None => "none".into(),
        };
        let Written::Bytes(written) = written else { panic!("the tools report bytes") };
        let written = String::from_utf8_lossy(written);
        self.log(format!("record {} prior={prior} written={written:?} detected={detected}", name(path)));
    }
}

fn changes() -> Vec<FauxResponse> {
    vec![
        FauxResponse::tool_calls(&[
            ("call-1", "write", json!({"path": "new.txt", "content": "n\n"})),
            ("call-2", "edit", json!({"path": "old.txt", "edits": [{"oldText": "a", "newText": "b"}]})),
            ("call-3", "write", json!({"path": "big.txt", "content": "small\n"})),
        ]),
        FauxResponse::text("changes-made"),
    ]
}

async fn change_files() -> Ui {
    let files = vec![("old.txt", "a\n"), ("big.txt", "longer than four bytes\n")];
    start(Options { responses: changes(), files, ..Options::default() }).await
}

async fn run_prompt(ui: &Ui) {
    ui.submit("change the files").await;
    ui.wait_for("changes-made").await;
    ui.wait_until("the run to settle", |ui| !ui.session().is_streaming()).await;
}

fn read(ui: &Ui, file: &str) -> String {
    std::fs::read_to_string(ui.session().cwd().join(file)).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_checkpointer_records_the_tools_and_rewinds_undo() {
    local(async {
        let ui = change_files().await;
        let recording = Arc::new(Recording::default());
        ui.session().set_checkpointer(Some(recording.clone()));
        run_prompt(&ui).await;

        let mut calls = recording.calls();
        assert_eq!(calls.remove(0), "begin");
        // Tool calls run in parallel, so only the order within one file is fixed.
        calls.sort();
        assert_eq!(
            calls,
            [
                r#"record big.txt prior=not-kept written="small\n" detected=false"#,
                r#"record new.txt prior=missing written="n\n" detected=false"#,
                r#"record old.txt prior="a\n" written="b\n" detected=false"#,
                "wants_prior big.txt",
                "wants_prior new.txt",
                "wants_prior old.txt",
            ]
        );
        assert_eq!(ui.session().undoable_prompts(), 1);

        ui.submit("/undo").await;
        ui.wait_for("Restore only the changes the agent reported").await;
        ui.send("\x1b[B").await;
        ui.send("\r").await;
        ui.wait_for("rewound-by-recording").await;
        assert_eq!(recording.calls(), ["candidates", "rewind unreported=false"]);
        assert_eq!(read(&ui, "old.txt"), "b\n", "the file checkpoints are gone");

        ui.submit("/undo").await;
        ui.wait_for("Nothing to undo in this session.").await;
        assert!(recording.calls().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_checkpointer_nothing_is_recorded_or_restored() {
    local(async {
        let ui = change_files().await;
        let default = ui.session().checkpointer().expect("file checkpoints are on by default");
        ui.session().set_checkpointer(None);
        run_prompt(&ui).await;

        assert_eq!(ui.session().undoable_prompts(), 0);
        assert!(ui.session().undo_candidates().is_empty());
        assert!(ui.session().undo_file_changes().is_none());
        ui.submit("/undo").await;
        ui.wait_for("Nothing to undo: this session has no checkpoints.").await;
        assert_eq!(read(&ui, "old.txt"), "b\n");
        assert_eq!(read(&ui, "new.txt"), "n\n");

        ui.session().set_checkpointer(Some(default));
        assert_eq!(ui.session().undoable_prompts(), 0, "nothing reached the removed checkpoints");
        ui.submit("/undo").await;
        ui.wait_for("Nothing to undo: no edit or write tool changes recorded in this session.").await;
    })
    .await;
}
