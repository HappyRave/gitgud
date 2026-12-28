use super::*;

#[test]
fn change_stats_answer_over_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "b\nc\n").write("new.md", "1\n2\n");
    let id = open(&ipc, &repo)["id"].clone();

    let stats = ipc.call("repo_status_extras", json!({ "id": id })).unwrap()["changeStats"].take();
    let unstaged = stats["unstaged"].as_array().unwrap();
    let new = unstaged.iter().find(|s| s["path"] == "new.md").unwrap();
    assert_eq!(new["added"], 2);
    assert_eq!(new["eolOnly"], false);
    assert_eq!(stats["staged"], json!([]));

    let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let commit = ipc
        .call(
            "diff_stats",
            json!({ "id": id, "target": { "kind": "commit", "commit": head } }),
        )
        .unwrap();
    assert_eq!(commit[0]["path"], "a.txt");
    assert_eq!(commit[0]["added"], 1);

    repo.git(&["stash", "push", "-u"]);
    let stash = ipc
        .call(
            "diff_stats",
            json!({ "id": id, "target": { "kind": "stash", "index": 0 } }),
        )
        .unwrap();
    assert!(
        stash
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["path"] == "new.md")
    );
}

#[test]
fn stage_and_commit_still_answer_over_ipc() {
    let repo = history();
    repo.write("a.txt", "c");
    let ipc = Ipc::new();
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt"] } }),
    )
    .unwrap();
    ipc.call("commit", json!({ "id": id, "message": "third" }))
        .unwrap();
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "third");
}

#[test]
fn open_repo_returns_id_root_and_row_count() {
    let ipc = Ipc::new();
    let opened = open(&ipc, &history());
    assert_eq!(opened.as_object().unwrap().len(), 7);
    assert_eq!(opened["refsMoved"], false);
    assert_eq!(opened["state"]["status"]["entries"], json!([]));
    assert!(opened["id"].is_u64());
    assert!(opened["root"].is_string());
    assert_eq!(opened["rows"], 2);
    assert_eq!(opened["graphVersion"], 0);
    assert_eq!(opened["graphOrder"], "date");
}

#[test]
fn open_repo_guesses_the_working_copy_row_and_counts_as_opened_once_shown() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "dirty");
    let library = ipc.app.state::<LibraryStore>();
    let path = repo.path().to_string_lossy().into_owned();
    ipc.call(
        "library_mutate",
        json!({ "op": { "kind": "addRepos", "entries": [{ "path": path, "folderPath": null, "name": null }] } }),
    )
    .unwrap();
    let last_opened = || library.snapshot().unwrap().state.repos[0].last_opened;
    let open_repo = || {
        ipc.call("open_repo", json!({ "path": repo.path() }))
            .unwrap()
    };

    let unknown = open_repo();
    assert_eq!(unknown["rows"], 2);
    assert_eq!(unknown["state"]["statusPending"], true);
    assert_eq!(unknown["state"]["status"]["head"]["name"], "main");

    library.refresh_summaries(&[path]).unwrap();
    let guessed = open_repo();
    assert_eq!(guessed["rows"], 3, "it had changes last time");
    assert_eq!(last_opened(), None, "opened behind the shown tab");

    ipc.call(
        "set_repo_shown",
        json!({ "id": guessed["id"], "shown": true, "lfsPrefetch": false }),
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while last_opened().is_none() {
        assert!(std::time::Instant::now() < deadline, "never recorded");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn stage_unstage_and_commit_return_the_refreshed_repo() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "changed").write("new file.txt", "n");
    let opened = open(&ipc, &repo);
    let id = opened["id"].clone();
    let version = opened["graphVersion"].as_u64().unwrap();
    let status =
        || ipc.call("repo_state", json!({ "id": id })).unwrap()["status"]["entries"].clone();

    let staged = ipc
        .call(
            "worktree_mutate",
            json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt", "new file.txt"] } }),
        )
        .unwrap();
    assert_eq!(
        staged["graphVersion"], version,
        "staging leaves history alone"
    );
    assert_eq!(status()[1]["index"], "added");

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "unstage", "paths": ["new file.txt"] } }),
    )
    .unwrap();
    assert_eq!(status()[1]["kind"], "untracked");

    let committed = ipc
        .call("commit", json!({ "id": id, "message": "via ipc" }))
        .unwrap();
    assert_eq!(committed["graphVersion"], version + 1);
    assert_eq!(
        committed["rows"], 4,
        "3 commits + the WIP row for new file.txt"
    );
    let rows = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 2 }))
        .unwrap();
    assert_eq!(rows[0]["wip"], true);
    assert_eq!(rows[1]["subject"], "via ipc");
}

#[test]
fn graph_find_returns_matching_rows() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    assert_eq!(
        ipc.call("graph_find", json!({ "id": id, "query": "FIRST" }))
            .unwrap(),
        json!([1])
    );
    assert_eq!(
        ipc.call("graph_find", json!({ "id": id, "query": "v1" }))
            .unwrap(),
        json!([0])
    );
    let rows = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 3 }))
        .unwrap();
    assert_eq!(
        ipc.call("graph_row_of", json!({ "id": id, "commit": rows[1]["id"] }))
            .unwrap(),
        json!(1)
    );
    assert_eq!(
        ipc.call("graph_row_of", json!({ "id": id, "commit": "abc" }))
            .unwrap(),
        json!(null)
    );
    let files = ipc
        .call(
            "graph_find",
            json!({ "id": id, "query": "TXT", "inFiles": true }),
        )
        .unwrap();
    assert!(!files.as_array().unwrap().is_empty(), "{files}");
}

#[test]
fn a_failed_commit_returns_gits_message() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let err = ipc
        .call("commit", json!({ "id": id, "message": "nothing staged" }))
        .unwrap_err();
    assert_eq!(err["kind"], "nothingStaged");
    assert!(
        err["message"]
            .as_str()
            .unwrap()
            .contains("nothing to commit"),
        "{err}"
    );
}

#[test]
fn a_commit_undoing_another_names_it_until_told_to_go_on() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("undone.txt", "old\n").commit_all("base");
    repo.write("undone.txt", "new\n").commit_all("tweak");
    repo.write("undone.txt", "old\n");
    repo.git(&["add", "undone.txt"]);
    let id = open(&ipc, &repo)["id"].clone();

    let err = ipc
        .call("commit", json!({ "id": id, "message": "mine" }))
        .unwrap_err();
    assert_eq!(err["kind"], "undoesCommits");
    assert_eq!(err["reversions"][0]["subject"], "tweak");
    assert_eq!(err["reversions"][0]["paths"], json!(["undone.txt"]));

    ipc.call(
        "commit",
        json!({ "id": id, "message": "mine", "undoCommits": true }),
    )
    .unwrap();
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "mine");
}

#[test]
fn refresh_repo_picks_up_outside_commits() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    repo.write("a.txt", "outside").commit_all("outside");

    let refreshed = ipc.call("refresh_repo", json!({ "id": id })).unwrap();
    assert_eq!(refreshed["rows"], 3);
    assert_eq!(refreshed["graphVersion"], 1);
}

#[test]
fn set_graph_order_rebuilds_open_graphs() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    ipc.call("set_graph_order", json!({ "order": "ancestor" }))
        .unwrap();
    // Re-sorted by the command itself: the refresh finds the graph current.
    let refreshed = ipc.call("refresh_repo", json!({ "id": id })).unwrap();
    assert_eq!(refreshed["graphVersion"], 1);
    assert!(
        ipc.call("set_graph_order", json!({ "order": "sideways" }))
            .is_err()
    );
}

#[test]
fn commit_detail_and_file_diff_shapes() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();

    let detail = ipc
        .call("commit_detail", json!({ "id": id, "commit": head }))
        .unwrap();
    assert_eq!(detail["subject"], "second");
    assert_eq!(detail["body"], "");
    assert_eq!(detail["author"]["email"], "tests@gitgud.invalid");
    assert!(detail["author"]["time"].is_i64());
    assert_eq!(detail["parents"].as_array().unwrap().len(), 1);
    assert_eq!(
        detail["files"],
        json!([{ "path": "a.txt", "change": "modified" }])
    );
    assert_eq!(detail["shortId"], &head[..7]);

    let diff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "commit", "commit": head }, "path": "a.txt" }),
        )
        .unwrap();
    assert_eq!(
        diff,
        json!({
            "path": "a.txt",
            "binary": false,
            "hunks": [{
                "oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1,
                "lines": [
                    { "kind": "removed", "old": 1, "new": null, "text": "a" },
                    { "kind": "added", "old": null, "new": 1, "text": "b" },
                ],
            }],
        })
    );
}

#[test]
fn worktree_diff_and_hunk_staging_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    let lines: String = (1..=30).map(|i| format!("l{i}\n")).collect();
    repo.write("f.txt", &lines).commit_all("init");
    repo.write(
        "f.txt",
        &lines.replace("l2\n", "two\n").replace("l28\n", "x\n"),
    );
    let id = open(&ipc, &repo)["id"].clone();

    let diff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "f.txt" }),
        )
        .unwrap();
    assert_eq!(diff["hunks"].as_array().unwrap().len(), 2);
    let first = &diff["hunks"][0];
    let hunk = json!({
        "oldStart": first["oldStart"], "oldLines": first["oldLines"],
        "newStart": first["newStart"], "newLines": first["newLines"],
    });

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stageHunk", "path": "f.txt", "hunk": hunk } }),
    )
    .unwrap();
    let staged = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "staged" }, "path": "f.txt" }),
        )
        .unwrap();
    assert_eq!(staged["hunks"].as_array().unwrap().len(), 1);

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "unstageHunk", "path": "f.txt", "hunk": hunk } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]).trim(), "");

    let stale = ipc
        .call(
            "worktree_mutate",
            json!({ "id": id, "action": { "kind": "stageHunk", "path": "f.txt", "hunk": { "oldStart": 9, "oldLines": 9, "newStart": 9, "newLines": 9 } } }),
        )
        .unwrap_err();
    assert_eq!(
        stale["message"],
        "f.txt changed since its diff was shown; look again and retry"
    );
}

#[test]
fn undo_and_redo_name_the_action() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "changed").write("b.txt", "new");
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt", "b.txt"] } }),
    )
    .unwrap();
    ipc.call(
        "commit",
        json!({ "id": id, "message": "Subject here\n\nbody" }),
    )
    .unwrap();

    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Commit \"Subject here\"");
    assert!(undone["opened"]["graphVersion"].is_u64());
    assert_eq!(
        ipc.call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } })
        )
        .unwrap()["action"],
        "Stage 2 files"
    );
    assert_eq!(
        ipc.call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } })
        )
        .unwrap_err()["message"],
        "nothing to undo"
    );
    assert_eq!(
        ipc.call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "redo" } })
        )
        .unwrap()["action"],
        "Stage 2 files"
    );
}

#[test]
fn discard_through_ipc_is_undoable() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "precious")
        .write("scratch.txt", "draft");
    let id = open(&ipc, &repo)["id"].clone();

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "discard", "paths": ["a.txt", "scratch.txt"] } }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "b"
    );
    assert!(!repo.path().join("scratch.txt").exists());

    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Discard 2 files");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "precious"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path().join("scratch.txt")).unwrap(),
        "draft"
    );
}

#[test]
fn op_log_and_restores_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "keep");
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "discard", "paths": ["a.txt"] } }),
    )
    .unwrap();

    let log = ipc.call("op_log", json!({ "id": id })).unwrap();
    let entry = &log[0];
    assert_eq!(entry["action"], "Discard a.txt");
    assert_eq!(entry["undone"], false);
    assert_eq!(entry["paths"], json!(["a.txt"]));
    assert!(entry["time"].is_i64());
    assert_eq!(entry["movedHead"], false);
    assert_eq!(entry["drift"], Value::Null);
    assert_eq!(entry["reachable"], true);
    assert_eq!(entry.as_object().unwrap().len(), 8);

    ipc.call("restore_files", json!({ "id": id, "entry": entry["id"] }))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "keep"
    );

    let restored = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "to", "entry": entry["id"] } }),
        )
        .unwrap();
    assert_eq!(restored["action"], "Discard a.txt");
}

#[test]
fn outside_changes_emit_repo_changed_with_the_id_and_the_count() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let repo = history();
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |event| {
        let _ = tx.send(serde_json::from_str::<Value>(event.payload()).unwrap());
    });
    let id = open(&ipc, &repo)["id"].clone();
    std::thread::sleep(Duration::from_millis(100));

    repo.write("a.txt", "edited outside")
        .write("new.txt", "new");

    // A slow machine may report the first file before the second is written.
    loop {
        let payload = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a repo-changed that counts both files");
        assert_eq!(payload["id"], id);
        if payload["changes"] == 2 {
            break;
        }
    }
}

#[test]
fn a_write_that_fails_after_moving_something_emits_repo_changed() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let repo = history();
    repo.git(&["branch", "other"]);
    repo.write(".git/hooks/post-checkout", "#!/bin/sh\nexit 1\n");
    let id = open(&ipc, &repo)["id"].clone();
    std::thread::sleep(Duration::from_millis(300));
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |event| {
        let _ = tx.send(changed_id(event.payload()));
    });

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkout", "branch": "other" } }),
    )
    .unwrap_err();

    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "other");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );
}

#[test]
fn open_repo_rejects_a_plain_folder_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let err = Ipc::new()
        .call("open_repo", json!({ "path": dir.path() }))
        .unwrap_err();
    assert_eq!(err["kind"], "notARepo");
    assert!(
        err["message"]
            .as_str()
            .unwrap()
            .ends_with("is not inside a git repository"),
        "{err}"
    );
}

#[test]
fn repo_state_reads_status_conflicts_and_undo_labels_in_one_call() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "dirty");
    let id = open(&ipc, &repo)["id"].clone();

    let state = ipc.call("repo_state", json!({ "id": id })).unwrap();
    assert_eq!(state["status"]["entries"][0]["path"], "a.txt");
    assert_eq!(state["merge"], json!(null));
    assert_eq!(state["rebase"], json!(null));
    assert_eq!(state["sequencer"], json!(null));
    assert_eq!(state["undo"], json!(null));

    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt"] } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap();
    assert_eq!(state["undo"], "Stage a.txt");
    assert_eq!(state["redo"], json!(null));

    ipc.call(
        "revert_op",
        json!({ "id": id, "target": { "kind": "undo" } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap();
    assert_eq!(state["undo"], json!(null));
    assert_eq!(state["redo"], "Stage a.txt");
}

#[test]
fn repo_status_by_id() {
    let ipc = Ipc::new();
    let repo = history();
    repo.write("a.txt", "dirty").write("new.txt", "n");
    let id = open(&ipc, &repo)["id"].clone();

    let status = ipc.call("repo_state", json!({ "id": id })).unwrap()["status"].take();
    assert_eq!(status["head"], json!({ "kind": "branch", "name": "main" }));
    assert_eq!(
        status["entries"],
        json!([
            { "path": "a.txt", "kind": "tracked", "index": null, "worktree": "modified" },
            { "path": "new.txt", "kind": "untracked", "index": null, "worktree": null },
        ])
    );
}

#[test]
fn graph_rows_shape() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    let rows = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 10 }))
        .unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let head = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(
        rows[0],
        json!({
            "id": head.trim(),
            "shortId": &head.trim()[..7],
            "subject": "second",
            "author": "gitgud tests",
            "time": rows[0]["time"],
            "labels": [
                { "kind": "branch", "name": "main", "current": true },
                { "kind": "tag", "name": "v1" },
            ],
            "wip": false,
            "after": null,
            "faded": false,
            "place": "straight",
            "parentPlace": "first",
            "layout": {
                "node": 0,
                "segments": [{ "from": 0, "to": 0, "part": "bottom" }],
                "overflow": false,
            },
        })
    );
    assert!(rows[0]["time"].as_i64().unwrap() > 1_700_000_000);
}

#[test]
fn closed_and_unknown_ids_fail_with_a_message() {
    let ipc = Ipc::new();
    let id = open(&ipc, &history())["id"].clone();
    ipc.call("close_repo", json!({ "id": id })).unwrap();

    let err = ipc
        .call("graph_rows", json!({ "id": id, "start": 0, "count": 1 }))
        .unwrap_err();
    assert_eq!(err["message"], format!("repository {id} is not open"));
    assert!(ipc.call("repo_state", json!({ "id": 4242 })).is_err());
}

#[test]
fn an_identity_is_saved_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "config_set_identity",
        json!({ "id": id, "name": "Alice Test", "email": "alice@example.com" }),
    )
    .unwrap();
    let ident = ipc
        .call("config_get_identity", json!({ "id": id }))
        .unwrap();
    assert_eq!(ident["userName"], "Alice Test");
    assert_eq!(ident["userEmail"], "alice@example.com");
}

/// What picks the lines of `diff`'s first hunk that read as one of `texts`.
fn select(diff: &Value, texts: &[&str]) -> Value {
    let hunk = &diff["hunks"][0];
    let lines: Vec<usize> = hunk["lines"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, l)| texts.iter().any(|t| l["text"] == *t))
        .map(|(i, _)| i)
        .collect();
    json!({
        "hunk": {
            "oldStart": hunk["oldStart"],
            "oldLines": hunk["oldLines"],
            "newStart": hunk["newStart"],
            "newLines": hunk["newLines"],
        },
        "lines": lines,
    })
}

#[test]
fn a_diff_can_leave_out_whitespace_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("f.txt", "one\ntwo\nthree\nfour\n")
        .commit_all("base");
    let id = open(&ipc, &repo)["id"].clone();

    repo.write("f.txt", "one\n  two  \nthree changed\nfour\n");

    let ws_on = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "f.txt", "ignoreWhitespace": false }),
        )
        .unwrap();
    let ws_lines = ws_on["hunks"][0]["lines"].as_array().unwrap();
    assert!(ws_lines.iter().any(|l| l["text"] == "  two  "));

    let ws_off = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "worktree", "side": "unstaged" }, "path": "f.txt", "ignoreWhitespace": true }),
        )
        .unwrap();
    let ws_off_lines = ws_off["hunks"][0]["lines"].as_array().unwrap();
    assert!(!ws_off_lines.iter().any(|l| l["text"] == "  two  "));
    assert!(ws_off_lines.iter().any(|l| l["text"] == "three changed"));
}

#[test]
fn single_lines_are_staged_unstaged_and_discarded_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("f.txt", "one\ntwo\nthree\nfour\n")
        .commit_all("base");
    let edited = "one changed\ntwo\nthree changed\nfour\n";
    repo.write("f.txt", edited);
    let id = open(&ipc, &repo)["id"].clone();
    let diff = |side: &str| {
        let target = json!({ "kind": "worktree", "side": side });
        ipc.call(
            "file_diff",
            json!({ "id": id, "target": target, "path": "f.txt" }),
        )
        .unwrap()
    };
    let mutate = |kind: &str, select: Value| {
        let action = json!({ "kind": kind, "path": "f.txt", "select": select });
        ipc.call("worktree_mutate", json!({ "id": id, "action": action }))
            .unwrap();
    };
    let staged = || repo.git(&["show", ":f.txt"]);
    let on_disk = || std::fs::read_to_string(repo.path().join("f.txt")).unwrap();

    mutate(
        "stageLines",
        select(&diff("unstaged"), &["three", "three changed"]),
    );
    assert_eq!(staged(), "one\ntwo\nthree changed\nfour\n");

    mutate(
        "unstageLines",
        select(&diff("staged"), &["three", "three changed"]),
    );
    assert_eq!(staged(), "one\ntwo\nthree\nfour\n");

    mutate(
        "discardLines",
        select(&diff("unstaged"), &["three", "three changed"]),
    );
    assert_eq!(on_disk(), "one changed\ntwo\nthree\nfour\n");

    ipc.call(
        "revert_op",
        json!({ "id": id, "target": { "kind": "undo" } }),
    )
    .unwrap();
    assert_eq!(on_disk(), edited);
}

#[test]
fn compares_two_branches_and_takes_a_file_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "Feature"]);
    repo.write("a.txt", "feature\n").commit_all("feature: a");
    repo.git(&["checkout", "-q", "main"]);
    let id = open(&ipc, &repo)["id"].clone();
    let main = json!({ "kind": "rev", "rev": "main" });
    let feature = json!({ "kind": "rev", "rev": "Feature" });

    let c = ipc
        .call(
            "compare",
            json!({ "id": id, "a": main, "b": feature, "mode": "brings" }),
        )
        .unwrap();
    assert_eq!(c["mode"], "brings");
    assert_eq!(
        c["files"],
        json!([{ "path": "a.txt", "change": "modified" }])
    );
    assert_eq!(c["onlyB"]["count"], 1);
    assert_eq!(c["onlyB"]["commits"][0]["subject"], "feature: a");
    assert_eq!(
        ipc.call(
            "diff_stats",
            json!({ "id": id, "target": { "kind": "compare", "from": main, "to": feature } })
        )
        .unwrap(),
        json!([{ "path": "a.txt", "added": 1, "removed": 1, "binary": false, "eolOnly": false }])
    );

    let d = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "compare", "from": main, "to": feature }, "path": "a.txt" }),
        )
        .unwrap();
    assert_eq!(d["hunks"][0]["lines"][1]["text"], "feature");

    let wc = ipc
        .call(
            "compare",
            json!({ "id": id, "a": feature, "b": { "kind": "worktree" }, "mode": "snapshot" }),
        )
        .unwrap();
    assert_eq!(wc["files"][0]["path"], "a.txt");

    ipc.call(
        "take_version",
        json!({ "id": id, "rev": "Feature", "path": "a.txt" }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "feature\n"
    );
}

#[test]
fn the_shown_repo_tells_its_overlap_and_again_when_the_main_check_is_toggled() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_NEWS, move |event| {
        let news: serde_json::Value = serde_json::from_str(event.payload()).unwrap();
        if news["kind"] == "overlap" {
            let _ = tx.send(news);
        }
    });
    let (repo_tx, repo_rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |event| {
        let _ = repo_tx.send(event.payload().to_owned());
    });
    let told = || rx.recv_timeout(Duration::from_secs(10)).expect("overlap");
    let bare = tempfile::tempdir().unwrap();
    let url = bare.path().join("o.git");
    let url = url.to_str().unwrap();
    let mine = TestRepo::init();
    mine.write("a.txt", "a\n").commit_all("a");
    mine.git(&["init", "-q", "--bare", "-b", "main", url]);
    mine.git(&["remote", "add", "origin", url]);
    mine.git(&["push", "-q", "-u", "origin", "main"]);

    let theirs = TestRepo::init();
    theirs.git(&["config", "user.name", "JG"]);
    theirs.git(&["remote", "add", "origin", url]);
    theirs.git(&["pull", "-q", "origin", "main"]);
    theirs.write("a.txt", "theirs\n").commit_all("JG - a");
    theirs.git(&["push", "-q", "origin", "HEAD:main"]);
    mine.git(&["fetch", "-q"]);
    mine.write("a.txt", "mine\n");

    let id = open(&ipc, &mine)["id"].clone();
    ipc.call(
        "set_repo_shown",
        json!({ "id": id, "shown": true, "lfsPrefetch": false }),
    )
    .unwrap();
    let got = told();
    assert_eq!(got["id"], id);
    assert_eq!(got["fresh"], json!([]), "it merges, so no heads-up");
    assert_eq!(got["overlap"]["against"], json!(["origin/main"]));
    let file = &got["overlap"]["files"][0];
    assert_eq!(file["path"], "a.txt");
    assert_eq!(file["risk"], "mayConflict");
    assert_eq!(file["authors"], json!(["JG"]));
    assert_eq!(file["dirty"], true);
    assert!(file["newestCommit"].as_str().unwrap().len() == 40);

    let args = json!({ "id": id });
    assert_eq!(ipc.call("overlap_main_check", args.clone()).unwrap(), true);
    while repo_rx.try_recv().is_ok() {}
    assert_eq!(
        ipc.call("overlap_main_check", json!({ "id": id, "set": false }))
            .unwrap(),
        false
    );
    assert_eq!(ipc.call("overlap_main_check", args.clone()).unwrap(), false);
    told();
    assert!(
        repo_rx.try_recv().is_err(),
        "overlap toggle must not emit repo-changed"
    );
    ipc.call("set_repo_shown", json!({ "id": id, "shown": false }))
        .unwrap();
}

#[test]
fn repo_refs_extras_and_status_extras_return_all_sections() {
    let ipc = Ipc::new();
    let repo = history();
    repo.git(&["branch", "feature/x", "HEAD~1"]);
    repo.write("a.txt", "b\nc\n");
    let opened = gitgud_core::repo::open(repo.path()).unwrap();
    let git = gitgud_core::cli::GitCli::new(&gitgud_core::git::locate().unwrap());
    let proposal = gitgud_core::proposals::create_proposal(
        &opened,
        &git,
        &gitgud_core::proposals::CreateProposalInput {
            message: "feat: extras check".into(),
            why: None,
            agent: Some("codex".into()),
            paths: vec!["a.txt".into()],
            hunk_ids: vec![],
        },
    )
    .unwrap();
    let id = open(&ipc, &repo)["id"].clone();

    let refs = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap();
    assert!(refs["branches"]["local"].as_array().unwrap().len() >= 2);
    assert!(
        refs["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "v1")
    );
    assert!(refs["stashes"].is_array());
    assert!(refs["stacks"].is_array());
    assert!(refs["lfs"].is_object());
    assert!(refs["unity"].is_object());
    assert!(!refs["worktrees"].as_array().unwrap().is_empty());

    let status = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": true }),
        )
        .unwrap();
    assert_eq!(status["changeStats"]["unstaged"][0]["path"], "a.txt");
    assert_eq!(status["proposals"]["proposals"][0]["id"], proposal.id);

    let without_stats = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": false }),
        )
        .unwrap();
    assert_eq!(without_stats["changeStats"], Value::Null);
    assert_eq!(
        without_stats["proposals"]["proposals"][0]["id"],
        proposal.id
    );
}
