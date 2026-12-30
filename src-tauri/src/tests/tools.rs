use super::*;

#[test]
fn blocking_work_runs_off_the_async_workers_and_a_panic_comes_back_as_an_error() {
    let ipc = Ipc::new();
    let handle = ipc.app.handle().clone();
    let on_worker = tauri::async_runtime::block_on(blocking(handle.clone(), |_| {
        Ok(std::thread::current().name().map(str::to_owned))
    }))
    .unwrap();
    assert_ne!(on_worker.as_deref(), Some("tokio-runtime-worker"));

    let err = tauri::async_runtime::block_on(blocking(handle, |_| -> Result<(), Error> {
        panic!("decoder blew up")
    }))
    .unwrap_err();
    assert!(err.to_string().contains("background task failed"), "{err}");
}

/// On Windows, Tauri's own file-drop handler swallows every HTML5 drag in the
/// webview (Library rows onto folders, history plan steps) unless it's off.
#[test]
fn the_window_leaves_drag_and_drop_to_the_page() {
    let conf: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    assert_eq!(conf["app"]["windows"][0]["dragDropEnabled"], false);
}

#[test]
fn the_text_size_is_set_within_bounds() {
    let ipc = Ipc::new();
    ipc.call("set_text_size", json!({ "percent": 120 }))
        .unwrap();
    let err = ipc
        .call("set_text_size", json!({ "percent": 500 }))
        .unwrap_err();
    assert!(err.to_string().contains("500 %"), "{err}");
}

// `guarded`, `blocking` and the font reader turn a reader's panic into an error.
#[test]
fn release_builds_unwind_so_a_caught_panic_does_not_end_the_app() {
    let manifest = include_str!("../../../Cargo.toml");
    assert!(!manifest.contains("panic ="), "{manifest}");
}

#[test]
fn launch_path_is_null_without_gitgud_open() {
    assert_eq!(
        Ipc::new().call("launch_path", json!({})).unwrap(),
        Value::Null
    );
}

#[test]
fn launching_refuses_paths_outside_the_repo_and_reports_the_tools() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    let root = repo.path().to_str().unwrap();
    let err = ipc
        .call(
            "launch_in_repo",
            json!({ "root": root, "path": null, "target": { "kind": "reveal" } }),
        )
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("isn't an open or Library repository"),
        "{err}"
    );
    open(&ipc, &repo);
    let tools = ipc.call("launch_tools", json!({})).unwrap();
    for key in [
        "windowsTerminal",
        "gitBash",
        "vsCode",
        "rider",
        "visualStudio",
    ] {
        assert!(tools[key].is_boolean(), "{key}: {tools}");
    }
    for target in [
        json!({ "kind": "reveal" }),
        json!({ "kind": "terminal", "terminal": "powerShell" }),
        json!({ "kind": "editor", "editor": { "kind": "vsCode" } }),
    ] {
        let err = ipc
            .call(
                "launch_in_repo",
                json!({ "root": root, "path": "../outside", "target": target }),
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("isn't inside the repository"),
            "{target}: {err}"
        );
    }
    let err = ipc
        .call(
            "launch_in_repo",
            json!({ "root": root, "path": null, "target": { "kind": "editor", "editor": { "kind": "custom", "program": "" } } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("Settings › Tools"), "{err}");
    let err = ipc
        .call(
            "launch_in_repo",
            json!({ "root": "C:/no/such/folder", "path": null, "target": { "kind": "reveal" } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("isn't a folder on disk"), "{err}");
}

#[test]
fn tauri_config_sets_a_restrictive_csp() {
    let conf: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let csp = conf["app"]["security"]["csp"].as_str().unwrap();
    assert!(csp.contains("default-src 'self'"), "{csp}");
    assert!(csp.contains("object-src 'none'"), "{csp}");
    assert!(!csp.contains("'unsafe-eval'"), "{csp}");
}

#[test]
fn vitals_answer_over_ipc_with_only_what_is_new() {
    let ipc = Ipc::new();
    let news = ipc.call("vitals", json!({ "since": 0 })).unwrap();
    let sample = &news["samples"][0];
    assert!(sample["appBytes"].as_u64().unwrap() > 0, "{news}");
    assert!(sample["cpu"].as_f64().unwrap() <= 100.0);
    assert!(news["traffic"].is_array(), "{news}");

    let far = sample["at"].as_u64().unwrap() + 3_600_000;
    let later = ipc.call("vitals", json!({ "since": far })).unwrap();
    assert_eq!(later["samples"], json!([]));
}

#[test]
fn composition_and_disk_space_answer_over_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("main.rs", "fn main() {}")
        .write(".gitignore", "target/\n")
        .commit_all("init");
    repo.write("target/out.bin", "0123456789");
    let id = open(&ipc, &repo)["id"].clone();
    let made_of = ipc.call("repo_composition", json!({ "id": id })).unwrap();
    assert_eq!(
        made_of["code"],
        json!([{ "name": "Rust", "bytes": 12, "files": 1 }])
    );
    let disk = ipc.call("repo_disk_space", json!({ "id": id })).unwrap();
    assert_eq!(disk["ignored"], json!([{ "path": "target", "bytes": 10 }]));
}

#[test]
fn repo_caches_answer_over_ipc() {
    let ipc = Ipc::new();
    let (open_repo, closed) = (history(), history());
    open(&ipc, &open_repo);
    let roots = json!([open_repo.path(), closed.path(), "Z:/gone"]);
    let caches = ipc.call("repo_caches", json!({ "roots": roots })).unwrap();
    assert_eq!(
        caches.as_array().unwrap().len(),
        2,
        "the missing one is left out"
    );
    assert_eq!(caches[0]["previewBytes"], 0);

    let cleared = ipc
        .call("clear_repo_caches", json!({ "root": closed.path() }))
        .unwrap();
    assert_eq!(cleared["unityBytes"], 0);
    let err = ipc
        .call("clear_repo_caches", json!({ "root": "Z:/gone" }))
        .unwrap_err();
    assert!(!err.to_string().is_empty());
}

#[test]
fn jobs_through_ipc_list_detail_emit_and_dismiss() {
    use std::sync::{Arc, Mutex};
    use tauri::Listener;

    let ipc = Ipc::new();
    let local = history();
    let origin = tempfile::tempdir().unwrap();
    let bare = origin.path().join("o.git");
    local.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    local.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    let events = Arc::new(Mutex::new(Vec::<Value>::new()));
    let sink = events.clone();
    ipc.app.listen_any(JOB, move |e| {
        sink.lock()
            .unwrap()
            .push(serde_json::from_str(e.payload()).unwrap());
    });
    let id = open(&ipc, &local)["id"].clone();
    ipc.call("fetch", json!({ "id": id })).unwrap();

    let jobs = ipc.call("jobs_list", json!({})).unwrap();
    let fetch = jobs
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["kind"] == "fetch")
        .expect("a fetch job")
        .clone();
    assert_eq!(fetch["state"], "done");
    assert_eq!(fetch["repo"], id);
    assert_eq!(fetch["steps"][0]["name"], "Fetch");
    let states: Vec<_> = events
        .lock()
        .unwrap()
        .iter()
        .filter(|j| j["id"] == fetch["id"])
        .map(|j| j["state"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(states.first().map(String::as_str), Some("queued"));
    assert_eq!(states.last().map(String::as_str), Some("done"));

    let detail = ipc
        .call("job_detail", json!({ "id": fetch["id"] }))
        .unwrap();
    assert!(
        detail["log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["kind"] == "command" && l["text"].as_str().unwrap().contains("fetch")),
        "{detail}"
    );
    assert_eq!(
        ipc.call("cancel_job", json!({ "id": fetch["id"] }))
            .unwrap(),
        false
    );

    ipc.call("jobs_dismiss", json!({ "ids": [fetch["id"]] }))
        .unwrap();
    assert_eq!(
        ipc.call("job_detail", json!({ "id": fetch["id"] }))
            .unwrap(),
        Value::Null
    );
    ipc.call("jobs_dismiss", json!({})).unwrap();
    assert!(
        ipc.call("jobs_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .all(|j| j["state"] == "running" || j["state"] == "queued")
    );
}

/// An agent's proposal to commit `path`.
fn propose(repo: &TestRepo, path: &str) -> gitgud_core::proposals::ProposalSummary {
    gitgud_core::proposals::create_proposal(
        &gitgud_core::repo::open(repo.path()).unwrap(),
        &gitgud_core::testing::cli(),
        &gitgud_core::proposals::CreateProposalInput {
            message: format!("feat: {path}"),
            why: Some("a test".into()),
            agent: Some("claude".into()),
            paths: vec![path.into()],
            hunk_ids: vec![],
        },
    )
    .unwrap()
}

#[test]
fn a_proposal_is_reviewed_sent_back_and_approved_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("hello.txt", "v1\n").commit_all("initial");
    repo.write("hello.txt", "v2\n");
    let p1 = propose(&repo, "hello.txt");
    let id = open(&ipc, &repo)["id"].clone();

    let listed = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": false }),
        )
        .unwrap()["proposals"]["proposals"]
        .take();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], p1.id);

    let pdiff = ipc
        .call(
            "file_diff",
            json!({ "id": id, "target": { "kind": "proposal", "proposalId": p1.id }, "path": "hello.txt" }),
        )
        .unwrap();
    assert!(!pdiff["hunks"].as_array().unwrap().is_empty());

    let updated = ipc
        .call(
            "proposal_request_changes",
            json!({ "id": id, "proposalId": p1.id, "comment": "add docstring" }),
        )
        .unwrap();
    assert_eq!(updated["status"], "changesRequested");

    ipc.call(
        "proposal_op",
        json!({
            "id": id,
            "op": {
                "kind": "approve",
                "proposalId": p1.id,
                "message": "feat: approved greeting",
                "selectedPaths": ["hello.txt"],
                "commit": true
            }
        }),
    )
    .unwrap();
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]).trim(),
        "feat: approved greeting"
    );

    repo.write("hello.txt", "v3\n");
    let p2 = propose(&repo, "hello.txt");
    ipc.call(
        "proposal_op",
        json!({
            "id": id,
            "op": {
                "kind": "approve",
                "proposalId": p2.id,
                "message": "feat: approved greeting",
                "selectedPaths": ["hello.txt"],
                "commit": false
            }
        }),
    )
    .unwrap();
    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]).trim(),
        "hello.txt"
    );
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]).trim(), "2");
}

#[test]
fn proposals_are_rejected_together_and_a_damaged_one_removed_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("hello.txt", "v1\n").commit_all("initial");
    repo.write("extra.txt", "discard me\n")
        .write("other.txt", "discard me too\n");
    let p2 = propose(&repo, "extra.txt");
    let p3 = propose(&repo, "other.txt");
    let id = open(&ipc, &repo)["id"].clone();
    ipc.call(
        "proposal_op",
        json!({ "id": id, "op": { "kind": "reject", "proposalIds": [p2.id, p3.id], "reason": "not needed" } }),
    )
    .unwrap();
    let after = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": false }),
        )
        .unwrap()["proposals"]["proposals"]
        .take();
    for p in [&p2.id, &p3.id] {
        assert!(
            after
                .as_array()
                .unwrap()
                .iter()
                .any(|x| &x["id"] == p && x["status"] == "rejected")
        );
    }

    let damaged = repo
        .path()
        .join(format!(".git/gitgud/proposals/{}.json", p3.id));
    std::fs::write(&damaged, "{").unwrap();
    let inbox = ipc
        .call(
            "repo_status_extras",
            json!({ "id": id, "includeStats": false }),
        )
        .unwrap()["proposals"]
        .take();
    assert_eq!(inbox["unreadable"][0]["id"], p3.id);
    ipc.call(
        "proposal_op",
        json!({ "id": id, "op": { "kind": "remove", "proposalId": p3.id } }),
    )
    .unwrap();
    assert!(!damaged.exists());
}

#[test]
fn stacks_lfs_cache_ai_and_agent_setup_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("base.txt", "base\n").commit_all("base");
    repo.git(&["remote", "add", "origin", "https://github.com/Max/boat.git"]);
    repo.git(&["branch", "-M", "main"]);
    repo.git(&["checkout", "-b", "stack/part1"]);
    repo.write("p1.txt", "one\n").commit_all("part1");
    repo.git(&["checkout", "-b", "stack/part2"]);
    repo.write("p2.txt", "two\n").commit_all("part2");
    repo.git(&["checkout", "main"]);
    repo.write("up.txt", "up\n").commit_all("advance main");
    repo.git(&["checkout", "stack/part2"]);

    let id = open(&ipc, &repo)["id"].clone();

    let stacks = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["stacks"].take();
    let arr = stacks.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["levels"][0]["needsRestack"], true);
    assert_eq!(
        arr[0]["levels"][1]["prUrl"],
        "https://github.com/Max/boat/compare/stack/part1...stack/part2?expand=1"
    );

    ipc.call(
        "branch_op",
        json!({ "id": id, "op": { "kind": "restack", "topBranch": "stack/part2", "onto": "main" } }),
    )
    .unwrap();
    let after_restack = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["stacks"].take();
    assert_eq!(after_restack[0]["levels"][0]["needsRestack"], false);

    let lfs_stats = ipc
        .call("lfs_cache", json!({ "id": id, "prune": false }))
        .unwrap();
    assert_eq!(lfs_stats["objectCount"], 0);

    let ai = ipc.call("ai_providers", json!({})).unwrap();
    assert!(ai["cliAvailable"].is_array());

    let written = ipc
        .call("agent_setup", json!({ "id": id, "target": "generic" }))
        .unwrap();
    assert_eq!(written, "GITGUD_AGENT.md");
    assert!(repo.path().join("GITGUD_AGENT.md").is_file());

    let claude = ipc
        .call(
            "agent_setup",
            json!({ "id": id, "target": "claude", "withHooks": true }),
        )
        .unwrap();
    assert_eq!(
        claude,
        ".claude/skills/gitgud/SKILL.md + .claude/settings.local.json"
    );
    assert!(repo.path().join(".claude/skills/gitgud/SKILL.md").is_file());
    assert!(repo.path().join(".claude/settings.local.json").is_file());
}

#[test]
fn stale_origin_timings_refresh_index_and_worktree_proposal_through_ipc() {
    let ipc = Ipc::new();
    let main = TestRepo::init();
    main.write("app.txt", "v1\n").commit_all("initial");
    let wt_parent = tempfile::tempdir().unwrap();
    let wt_dir = wt_parent.path().join("agent-wt");
    main.git(&[
        "worktree",
        "add",
        "-b",
        "agent/wt",
        wt_dir.to_str().unwrap(),
    ]);
    std::fs::write(wt_dir.join("app.txt"), "v2\n").unwrap();

    let id = open(&ipc, &main)["id"].clone();
    ipc.call("repo_state", json!({ "id": id })).unwrap();
    ipc.call("refresh_index", json!({ "id": id })).unwrap();

    let timings = ipc.call("recent_timings", json!({})).unwrap();
    assert!(!timings.as_array().unwrap().is_empty());

    let stale = ipc
        .call(
            "stale_origin_commits",
            json!({ "id": id, "upstream": "origin/main" }),
        )
        .unwrap();
    assert_eq!(stale.as_array().unwrap().len(), 0);

    let wts = ipc.call("repo_refs_extras", json!({ "id": id })).unwrap()["worktrees"].take();
    assert!(
        wts.as_array()
            .unwrap()
            .iter()
            .any(|w| w["isMain"] == false && w["dirtyCount"] == 1)
    );

    let prop = ipc
        .call(
            "propose_from_worktree",
            json!({
                "id": id,
                "worktreePath": wt_dir,
                "message": "feat: wt ipc",
                "why": "ipc test",
                "agent": "codex"
            }),
        )
        .unwrap();
    assert_eq!(prop["status"], "pending");
    main.git(&["worktree", "remove", "--force", wt_dir.to_str().unwrap()]);
}
