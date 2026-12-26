use super::*;

#[test]
fn git_info_returns_path_and_dotted_version() {
    let info = Ipc::new().call("git_info", json!({})).unwrap();
    assert!(info["path"].as_str().unwrap().contains("git"));
    assert_eq!(info["version"].as_str().unwrap().split('.').count(), 3);
}

#[test]
fn git_management_commands_answer_over_ipc() {
    let ipc = Ipc::new();
    let inv = ipc.call("git_inventory", json!({})).unwrap();
    assert!(inv["choice"]["mode"].is_string());
    assert!(inv["active"]["path"].as_str().unwrap().contains("git"));
    assert_eq!(inv["minGit"], "2.45.2");

    let err = ipc
        .call(
            "git_set_choice",
            json!({ "choice": { "mode": "custom", "path": "Z:/nowhere/git.exe" } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("not a git executable"));

    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let err = ipc
        .call("git_check_remote", json!({ "id": id }))
        .unwrap_err();
    assert!(err.to_string().contains("no remote"), "{err}");

    let err = ipc
        .call(
            "remote_repos",
            json!({ "host": "gitlab", "login": "saved" }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("unknown variant"), "{err}");
}

#[test]
fn repo_config_is_checked_and_fixed_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let health = || ipc.call("repo_config_health", json!({ "id": id })).unwrap();
    assert_eq!(health()["manyFilesEnabled"], false);

    for (on, version) in [(true, 4), (false, 2)] {
        let fix = json!({ "kind": "optimize", "manyFiles": on });
        let fixed = ipc
            .call("fix_repo_config", json!({ "id": id, "fix": fix }))
            .unwrap();
        assert_eq!(fixed["manyFilesEnabled"], on);
        assert_eq!(fixed["indexVersion"], version);
        assert_eq!(health(), fixed);
    }

    repo.git(&[
        "config",
        "lfs.https://bitbucket.org/team/game.git/info/lfs/object/verify?upload_id=1.access",
        "basic",
    ]);
    assert_eq!(health()["staleLfsVerifyEntries"], 1);
    ipc.call(
        "fix_repo_config",
        json!({ "id": id, "fix": { "kind": "clean" } }),
    )
    .unwrap();
    assert_eq!(health()["staleLfsVerifyEntries"], 0);

    let times = ipc.call("branch_times", json!({ "id": id })).unwrap();
    assert!(times["refs/heads/main"].is_i64(), "{times}");
}

#[test]
fn remotes_and_ssh_answer_over_ipc() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();
    let (tx, rx) = mpsc::channel();
    ipc.app.listen_any(REPO_CHANGED, move |e| {
        let _ = tx.send(changed_id(e.payload()));
    });

    let added = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "add", "name": "origin", "url": "https://github.com/Max/boat.git" } }),
        )
        .unwrap();
    assert_eq!(added[0]["transport"], "https");
    assert_eq!(added[0]["swapped"], "git@github.com:Max/boat.git");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );

    let set = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "setUrl", "name": "origin", "url": "git@github.com:Max/boat.git", "push": false } }),
        )
        .unwrap();
    assert_eq!(set[0]["transport"], "ssh");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );

    let renamed = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "rename", "from": "origin", "to": "hub" } }),
        )
        .unwrap();
    assert_eq!(renamed[0]["name"], "hub");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );

    let overview = ipc.call("ssh_overview", json!({ "id": id })).unwrap();
    let hosts = overview["hosts"].as_array().unwrap();
    let hub = hosts
        .iter()
        .find(|h| h["target"]["host"] == "github.com")
        .unwrap();
    assert_eq!(hub["remotes"], json!(["hub"]));

    let err = ipc
        .call(
            "ssh_configure",
            json!({ "op": { "kind": "useKey", "host": "github.com", "key": "../evil" } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("isn't a key file name"), "{err}");
    let err = ipc
        .call(
            "ssh_test",
            json!({ "target": { "user": "git", "host": "github.com", "port": null }, "key": "a/b" }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("isn't a key file name"), "{err}");

    let removed = ipc
        .call(
            "remote_mutate",
            json!({ "id": id, "op": { "kind": "remove", "name": "hub" } }),
        )
        .unwrap();
    assert_eq!(removed, json!([]));
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        id.to_string()
    );
    assert_eq!(
        ipc.call("remote_list", json!({ "id": id })).unwrap(),
        json!([])
    );
}

#[test]
fn branches_and_checkout_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    repo.git(&["branch", "feature/x", "HEAD~1"]);
    let id = open(&ipc, &repo)["id"].clone();

    let branches = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["branches"].take();
    assert_eq!(
        branches["local"],
        json!([
            { "name": "feature/x", "current": false, "upstream": null, "ahead": 0, "behind": 0 },
            { "name": "main", "current": true, "upstream": null, "ahead": 0, "behind": 0 },
        ])
    );
    assert_eq!(branches["remotes"], json!([]));

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkout", "branch": "feature/x" } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "feature/x");
    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Check out feature/x");

    let parent = repo.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    let options = ipc
        .call("checkout_options", json!({ "id": id, "commit": parent }))
        .unwrap();
    assert_eq!(
        options,
        json!([{ "kind": "switch", "branch": "feature/x" }])
    );
    repo.git(&["branch", "-f", "feature/x", "main"]);
    let options = ipc
        .call("checkout_options", json!({ "id": id, "commit": parent }))
        .unwrap();
    assert_eq!(options, json!([{ "kind": "detach", "commit": parent }]));
    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkoutOption", "option": options[0] } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).trim(), parent);
}

#[test]
fn branches_are_created_renamed_checked_out_and_deleted_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "create", "name": "feat/a", "at": null, "checkout": true } }),
    )
    .unwrap();
    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "rename", "old": "feat/a", "new": "feat/b" } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["branch", "--show-current"]).trim(), "feat/b");

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "checkout", "branch": "main" } }),
    )
    .unwrap();
    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "delete", "name": "feat/b", "force": false } }),
    )
    .unwrap();
    assert_eq!(repo.git(&["branch", "--list", "feat/*"]), "");
}

#[test]
fn some_files_are_stashed_popped_and_ignored_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    repo.write("one.txt", "only me");
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "files", "message": null, "paths": ["one.txt"] } }),
    )
    .unwrap();
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "pop", "stash": repo.git(&["rev-parse", "stash"]).trim() } }),
    )
    .unwrap();
    ipc.call(
        "ignore_path",
        json!({ "id": id, "path": "one.txt", "scope": "extension" }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join(".gitignore")).unwrap(),
        "*.txt\n"
    );
}

#[test]
fn a_stash_is_listed_read_and_popped_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    repo.write("a.txt", "stash me");
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "save", "message": "wip", "includeUntracked": false } }),
    )
    .unwrap();
    let list = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["stashes"].take();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["message"], "wip");
    let detail = ipc
        .call("stash_detail", json!({ "id": id, "index": 0 }))
        .unwrap();
    assert_eq!(detail["files"][0]["path"], "a.txt");
    let diff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "stash", "index": 0 }, "path": "a.txt" }),
        )
        .unwrap();
    assert!(!diff["hunks"].as_array().unwrap().is_empty());
    ipc.call(
        "stash_op",
        json!({ "id": id, "op": { "kind": "pop", "stash": list[0]["id"] } }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "stash me"
    );
}

#[test]
fn a_commit_signs_off_and_a_hard_reset_drops_it_through_ipc() {
    let ipc = Ipc::new();
    let repo = history();
    let id = open(&ipc, &repo)["id"].clone();

    repo.write("a.txt", "signed");
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt"] } }),
    )
    .unwrap();
    ipc.call(
        "commit",
        json!({ "id": id, "message": "signed", "amend": false, "signoff": true, "noVerify": true }),
    )
    .unwrap();
    assert!(
        ipc.call("head_commit_message", json!({ "id": id }))
            .unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("Signed-off-by:")
    );
    let prev = repo.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    ipc.call("reset", json!({ "id": id, "target": prev, "mode": "hard" }))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "b"
    );
}

#[test]
fn reversions_head_distance_and_fast_forward_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "old").commit_all("base");
    repo.write("a.txt", "new").commit_all("tweak");
    let tweak = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let id = open(&ipc, &repo)["id"].clone();

    let target = json!({ "id": id, "commit": tweak });
    assert_eq!(
        ipc.call("head_distance", target.clone()).unwrap(),
        json!({ "ahead": 0, "behind": 1 })
    );
    ipc.call("fast_forward", target).unwrap();
    let file = repo.path().join("a.txt");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");

    std::fs::write(&file, "old").unwrap();
    ipc.call(
        "worktree_mutate",
        json!({ "id": id, "action": { "kind": "stage", "paths": ["a.txt"] } }),
    )
    .unwrap();
    let found = ipc.call("staged_reversions", json!({ "id": id })).unwrap();
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["commit"], json!(tweak));
    assert_eq!(found[0]["shortId"], json!(tweak[..7]));
    assert_eq!(found[0]["subject"], "tweak");
    assert_eq!(found[0]["paths"], json!(["a.txt"]));
}

#[test]
fn fetch_and_tag_ops_through_ipc_move_refs_and_report_task_progress() {
    use std::sync::{Arc, Mutex};
    use tauri::Listener;

    let ipc = Ipc::new();
    let local = history();
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("o.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    ipc.app.listen_any(JOB, move |e| {
        sink.lock().unwrap().push(e.payload().to_owned());
    });
    let id = open(&ipc, &local)["id"].clone();
    assert_eq!(ipc.call("cancel_task", json!({ "id": id })).unwrap(), false);

    let opened = ipc.call("fetch", json!({ "id": id })).unwrap();

    assert_eq!(opened["graphVersion"], 1, "origin/main appeared");
    assert!(local.git_ok(&["rev-parse", "--verify", "-q", "origin/main"]));
    let fetch_jobs: Vec<Value> = events
        .lock()
        .unwrap()
        .iter()
        .map(|p| serde_json::from_str::<Value>(p).unwrap())
        .filter(|v| v["kind"] == "fetch")
        .collect();
    assert!(!fetch_jobs.is_empty());
    for v in &fetch_jobs {
        assert_eq!(v["repo"], id);
        if let Some(p) = v["progress"].as_object() {
            assert!(p["percent"].as_u64().unwrap() <= 100);
        }
    }

    events.lock().unwrap().clear();
    ipc.call(
        "tag_op",
        json!({ "id": id, "op": { "kind": "create", "name": "v2", "message": null } }),
    )
    .unwrap();
    ipc.call(
        "remote_tag_op",
        json!({ "id": id, "op": { "kind": "push", "remote": "origin", "name": "v2" } }),
    )
    .unwrap();
    assert!(
        local
            .git(&["ls-remote", "--tags", "origin"])
            .contains("refs/tags/v2")
    );
    ipc.call(
        "remote_tag_op",
        json!({ "id": id, "op": { "kind": "delete", "remote": "origin", "name": "v2" } }),
    )
    .unwrap();
    assert!(
        !local
            .git(&["ls-remote", "--tags", "origin"])
            .contains("refs/tags/v2")
    );
    let push_jobs: Vec<Value> = events
        .lock()
        .unwrap()
        .iter()
        .map(|p| serde_json::from_str::<Value>(p).unwrap())
        .filter(|v| v["kind"] == "push")
        .collect();
    assert!(!push_jobs.is_empty());

    let failed = ipc
        .call(
            "remote_tag_op",
            json!({ "id": id, "op": { "kind": "delete", "remote": "nowhere", "name": "v2" } }),
        )
        .unwrap_err();
    let job = ipc
        .call("jobs_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["state"] == "failed")
        .cloned()
        .unwrap();
    assert_eq!(failed["job"], job["id"], "the error names its job");
    assert!(failed["message"].as_str().unwrap().contains("nowhere"));
}

#[test]
fn pull_push_sequencer_and_pr_url_through_ipc() {
    let ipc = Ipc::new();
    let local = history();
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("o.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["branch", "-q", "--set-upstream-to=origin/main", "main"]);
    local.git(&["remote", "add", "gh", "git@github.com:HappyRave/gitgud.git"]);
    let id = open(&ipc, &local)["id"].clone();

    let pulled = ipc
        .call(
            "pull",
            json!({ "id": id, "strategy": "auto", "remember": false }),
        )
        .unwrap();
    assert_eq!(pulled["outcome"]["kind"], "upToDate");

    let info = ipc
        .call("push_info", json!({ "id": id, "remote": "origin" }))
        .unwrap();
    assert_eq!(info["branch"], "main");
    assert_eq!(info["remote"], "origin");

    local.write("p.txt", "p").commit_all("pushable");
    ipc.call(
        "push",
        json!({ "id": id, "remote": "origin", "branch": "main", "remoteBranch": "main", "setUpstream": false, "lease": info["upstreamId"], "unlock": [] }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("push_info", json!({ "id": id, "remote": "gh" }))
            .unwrap()["prUrl"],
        "https://github.com/HappyRave/gitgud/pull/new/main"
    );
    assert!(validate_external_url("https://github.com/a/b").is_ok());
    assert!(validate_external_url("javascript:alert(1)").is_err());

    // Sequencer IPC: conflicting cherry-pick -> resolve -> continue.
    local.git(&["checkout", "-q", "-b", "other"]);
    local.write("a.txt", "theirs\n").commit_all("theirs");
    let target = local.git(&["rev-parse", "HEAD"]).trim().to_owned();
    local.git(&["checkout", "-q", "main"]);
    local.write("a.txt", "ours\n").commit_all("ours");
    assert_eq!(
        ipc.call(
            "predict_conflicts",
            json!({ "id": id, "op": { "kind": "cherryPick", "commit": target } })
        )
        .unwrap(),
        json!(["a.txt"])
    );
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "cherryPick", "commit": target } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap()["sequencer"].take();
    assert_eq!(state["kind"], "cherryPick");
    ipc.call(
        "resolve_conflict",
        json!({ "id": id, "path": "a.txt", "how": { "kind": "with", "content": "merged\n", "how": "edit" } }),
    )
    .unwrap();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "sequencerStep", "step": "continue" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["sequencer"],
        Value::Null
    );
}

#[test]
fn tags_blame_reflog_and_commit_graph_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("notes.txt", "alpha\nbeta\ngamma\n")
        .commit_all("add notes");

    let id = open(&ipc, &repo)["id"].clone();

    ipc.call(
        "tag_op",
        json!({ "id": id, "op": { "kind": "create", "name": "v0.1.0", "message": "release 0.1" } }),
    )
    .unwrap();
    let listed = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["tags"].take();
    let arr = listed.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["name"], "v0.1.0");
    assert_eq!(arr[0]["annotated"], true);
    assert_eq!(arr[0]["message"], "release 0.1");

    let hist = ipc
        .call("file_history", json!({ "id": id, "path": "notes.txt" }))
        .unwrap();
    assert_eq!(hist.as_array().unwrap().len(), 1);
    assert_eq!(hist[0]["subject"], "add notes");

    let blame = ipc
        .call("blame_file", json!({ "id": id, "path": "notes.txt" }))
        .unwrap();
    assert_eq!(blame.as_array().unwrap().len(), 3);
    assert_eq!(blame[1]["text"], "beta");

    let reflog = ipc.call("outside_reflog", json!({ "id": id })).unwrap();
    assert!(!reflog.as_array().unwrap().is_empty());

    let stats = ipc
        .call("op_log_maintenance", json!({ "id": id, "prune": false }))
        .unwrap();
    assert_eq!(stats["entryCount"], 0);
    let pruned = ipc
        .call("op_log_maintenance", json!({ "id": id, "prune": true }))
        .unwrap();
    assert_eq!(pruned["entryCount"], 0);

    // Opening writes one in the background; the command rewrites it whole either way.
    ipc.call("write_commit_graph", json!({ "id": id })).unwrap();
    assert_eq!(
        ipc.call("has_commit_graph", json!({ "id": id })).unwrap(),
        true
    );

    ipc.call(
        "tag_op",
        json!({ "id": id, "op": { "kind": "delete", "name": "v0.1.0" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["tags"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}
