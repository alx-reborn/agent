//! ALX: `/resume` without persistence lists the folder's sessions and leaves their files alone.

use pi_coding_agent::agent_session::{Pieces, Structure};
use serde_json::json;

use crate::interactive::harness::{Options, local, start};

fn pieces() -> Pieces {
    Pieces { persistence: None, ..Pieces::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_lists_saved_sessions_and_neither_renames_nor_deletes_them() {
    local(async {
        let ui = start(Options { structure: Structure(pieces), ..Options::default() }).await;
        let file = ui.agent_dir.join("sessions/2024-01-01_s1.jsonl");
        let header = json!({"type": "session", "id": "s1", "version": 3, "timestamp": "2024-01-01T00:00:00.000Z",
            "cwd": ui.cwd().display().to_string()});
        let question = json!({"type": "message", "id": "e1", "parentId": null,
            "timestamp": "2024-01-01T00:00:01.000Z",
            "message": {"role": "user", "content": "kept question", "timestamp": 1}});
        let content = format!("{header}\n{question}\n");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, &content).unwrap();

        ui.submit("/resume").await;
        ui.wait_for("kept question").await;
        ui.send("\x04").await; // ctrl+d
        ui.send("\r").await;
        ui.settle(500).await;
        assert_eq!(std::fs::read_to_string(&file).unwrap(), content, "after delete:\n{}", ui.screen());
        assert!(ui.screen().contains("records no sessions"), "{}", ui.screen());
        ui.send("\x12").await; // ctrl+r
        ui.send("renamed\r").await;
        ui.settle(500).await;
        assert_eq!(std::fs::read_to_string(&file).unwrap(), content, "after rename");
    })
    .await;
}
