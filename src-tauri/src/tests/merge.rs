use super::*;

#[test]
fn merge_with_conflicts_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", "1\ntheirs\n3\n").commit_all("theirs");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "1\nyours\n3\n").commit_all("yours");
    let id = open(&ipc, &repo)["id"].clone();

    assert_eq!(
        ipc.call(
            "predict_conflicts",
            json!({ "id": id, "op": { "kind": "merge", "branch": "other" } })
        )
        .unwrap(),
        json!(["a.txt"])
    );
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["merge"],
        Value::Null
    );
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "merge", "branch": "other" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["merge"],
        json!({
            "theirs": "other",
            "message": "Merge branch 'other'\n\nConflicts resolved:\n- a.txt: resolved",
            "conflicts": [{ "path": "a.txt", "kind": "code", "lfs": false, "resolved": false }],
        })
    );
    assert_eq!(
        ipc.call("conflict_text", json!({ "id": id, "path": "a.txt" }))
            .unwrap(),
        json!({
            "finalNewline": true,
            "chunks": [
                { "kind": "same", "lines": ["1"] },
                { "kind": "conflict", "yours": ["yours"], "base": ["2"], "theirs": ["theirs"] },
                { "kind": "same", "lines": ["3"] },
            ],
        })
    );

    ipc.call(
        "resolve_conflict",
        json!({ "id": id, "path": "a.txt", "how": { "kind": "with", "content": "1\nyours\ntheirs\n3\n", "how": "use both" } }),
    )
    .unwrap();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "mergeCommit", "message": "Merge branch 'other'" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["merge"],
        Value::Null
    );

    let repo2 = TestRepo::init();
    repo2.write("f.txt", "1\n").commit_all("base");
    repo2.git(&["checkout", "-q", "-b", "other"]);
    repo2.write("f.txt", "2\n").commit_all("theirs");
    repo2.git(&["checkout", "-q", "main"]);
    repo2.write("f.txt", "3\n").commit_all("yours");
    let id2 = open(&ipc, &repo2)["id"].clone();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id2, "op": { "kind": "merge", "branch": "other" } }),
    )
    .unwrap();
    let mut sides = ipc
        .call("conflict_sides", json!({ "id": id2, "path": "f.txt" }))
        .unwrap();
    assert!(sides["key"].take().is_string());
    assert_eq!(
        sides,
        json!({ "key": null, "yours": { "size": 2, "lfs": false, "hydrated": true }, "theirs": { "size": 2, "lfs": false, "hydrated": true } })
    );
    ipc.call(
        "resolve_conflict",
        json!({ "id": id2, "path": "f.txt", "how": { "kind": "side", "side": "theirs" } }),
    )
    .unwrap();
    ipc.call(
        "repo_merge_op",
        json!({ "id": id2, "op": { "kind": "mergeAbort" } }),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo2.path().join("f.txt")).unwrap(),
        "3\n"
    );
}

#[test]
fn rebase_with_conflicts_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("a.txt", "1\nF\n3\n").commit_all("f1");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "1\nM\n3\n").commit_all("m1");
    repo.git(&["checkout", "-q", "feature"]);
    let id = open(&ipc, &repo)["id"].clone();

    let plan = ipc
        .call("predict_rebase", json!({ "id": id, "onto": "main" }))
        .unwrap();
    assert_eq!(plan["commits"], 1);
    assert_eq!(plan["conflict"]["paths"], json!(["a.txt"]));
    assert_eq!(plan["conflict"]["subject"], "f1");

    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "rebase", "onto": "main" } }),
    )
    .unwrap();
    let state = ipc.call("repo_state", json!({ "id": id })).unwrap()["rebase"].take();
    assert_eq!(state["step"], 1);
    assert_eq!(state["total"], 1);
    assert_eq!(state["onto"], "main");
    assert_eq!(state["conflicts"][0]["path"], "a.txt");

    ipc.call(
        "repo_merge_op",
        json!({ "id": id, "op": { "kind": "rebaseStep", "step": "abort" } }),
    )
    .unwrap();
    assert_eq!(
        ipc.call("repo_state", json!({ "id": id })).unwrap()["rebase"],
        Value::Null
    );
}

#[test]
fn history_plan_preview_and_run_through_ipc() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "a\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("b.txt", "b\n").commit_all("Add b rgiht");
    repo.write("c.txt", "c\n").commit_all("Add c");
    repo.write("c.txt", "c2\n").commit_all("fixup! Add c");
    let id = open(&ipc, &repo)["id"].clone();

    let plan = ipc
        .call("history_plan", json!({ "id": id, "from": "HEAD~2" }))
        .unwrap();
    assert_eq!(plan["branch"], "feature");
    assert_eq!(plan["commits"][0]["action"], "fixup");
    assert_eq!(plan["commits"][2]["subject"], "Add b rgiht");
    let id_of = |i: usize| plan["commits"][i]["id"].clone();
    let steps = json!([
        { "id": id_of(0), "action": "fixup" },
        { "id": id_of(1), "action": "pick" },
        { "id": id_of(2), "action": "reword", "message": "Add b right" },
    ]);
    let args = json!({ "id": id, "onto": plan["base"], "base": plan["base"], "steps": steps });

    let preview = ipc.call("plan_preview", args.clone()).unwrap();
    assert_eq!(preview["rows"], 6);
    assert_eq!(preview["prediction"]["after"], 2);
    assert_eq!(preview["prediction"]["changed"], 0);
    assert_eq!(
        preview["prediction"]["steps"][2]["outcome"]["kind"],
        "clean"
    );
    let rows = ipc
        .call("preview_rows", json!({ "id": id, "start": 0, "count": 3 }))
        .unwrap();
    assert_eq!(rows[1]["subject"], "Add b right");
    assert_eq!(rows[1]["after"], "reworded");
    assert_eq!(rows[0]["layout"]["segments"][0]["stroke"], "dashed");
    assert_eq!(rows[2]["faded"], true);

    ipc.call(
        "history_edit",
        json!({
            "id": id,
            "op": { "kind": "runPlan", "onto": plan["base"], "base": plan["base"], "steps": steps, "updateRefs": false },
        }),
    )
    .unwrap();
    assert_eq!(
        repo.git(&["log", "--format=%s", "main..HEAD"]),
        "Add c\nAdd b right\n"
    );

    let tip = repo.git(&["rev-parse", "HEAD"]);
    ipc.call(
        "history_edit",
        json!({ "id": id, "op": { "kind": "rewordTip", "commit": tip.trim(), "subject": "Add c, smoothed" } }),
    )
    .unwrap();
    let tip = repo.git(&["rev-parse", "HEAD"]);
    ipc.call(
        "history_edit",
        json!({ "id": id, "op": { "kind": "quickEdit", "commit": tip.trim(), "action": "drop" } }),
    )
    .unwrap();
    assert_eq!(
        repo.git(&["log", "--format=%s", "main..HEAD"]),
        "Add b right\n"
    );
    let undone = ipc
        .call(
            "revert_op",
            json!({ "id": id, "target": { "kind": "undo" } }),
        )
        .unwrap();
    assert_eq!(undone["action"], "Drop \"Add c, smoothed\"");
}

#[test]
fn predicted_conflicts_carry_the_file_with_markers() {
    let ipc = Ipc::new();
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n2\n3\n").commit_all("base");
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("a.txt", "1\nA\n3\n").commit_all("one");
    repo.write("a.txt", "1\nB\n3\n").commit_all("two");
    let id = open(&ipc, &repo)["id"].clone();
    let plan = ipc
        .call("history_plan", json!({ "id": id, "from": "HEAD~1" }))
        .unwrap();
    let steps = json!([
        { "id": plan["commits"][1]["id"], "action": "pick" },
        { "id": plan["commits"][0]["id"], "action": "pick" },
    ]);
    let preview = ipc
        .call(
            "plan_preview",
            json!({ "id": id, "onto": "main", "base": plan["base"], "steps": steps }),
        )
        .unwrap();
    let first = &preview["prediction"]["steps"][1];
    assert_eq!(first["step"], 1);
    assert_eq!(first["outcome"]["kind"], "conflict");
    assert_eq!(first["outcome"]["paths"], json!(["a.txt"]));
    let text = ipc
        .call(
            "predicted_file",
            json!({ "id": id, "tree": first["outcome"]["tree"], "path": "a.txt" }),
        )
        .unwrap();
    assert!(text.as_str().unwrap().contains("<<<<<<<"));
    assert_eq!(
        preview["prediction"]["steps"][0]["outcome"],
        json!({ "kind": "conflict", "paths": ["a.txt"], "tree": preview["prediction"]["steps"][0]["outcome"]["tree"] })
    );
}
