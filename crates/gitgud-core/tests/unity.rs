use std::fs;

use gitgud_core::cli::GitCli;
use gitgud_core::git::locate;
use gitgud_core::repo::Error;
use gitgud_core::session::Session;
use gitgud_core::smart_merge::configure_smart_merge;
use gitgud_core::testing::TestRepo;
use gitgud_core::unity::{MetaIssueKind, check_meta_issues, detect_unity, range_touches_assets};

fn fake_merge_tool(dir: &std::path::Path) -> std::path::PathBuf {
    let exe = dir.join("fake-unity-merge.cmd");
    let script = "@echo off\r\nrem %1=merge %2=-p %3=base %4=theirs %5=ours %6=out\r\ncopy /Y \"%~5\" \"%~6\" >nul\r\nexit /b 0\r\n";
    let _ = fs::write(&exe, script);
    exe
}

#[test]
fn unity_detection_lockfile_meta_guard_and_smart_merge_setup() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("Assets/Scripts/Player.cs", "class Player {}")
    .write(
        "Assets/Scripts/Player.cs.meta",
        "fileFormatVersion: 2\nguid: 11111111111111111111111111111111\n",
    )
    .commit_all("init unity project");

    // Seed a tracked .gitattributes to prove Smart Merge setup leaves it untouched.
    repo.write(
        ".gitattributes",
        "*.png filter=lfs diff=lfs merge=lfs -text\n",
    )
    .commit_all("gitattributes");

    let info_dir = tempfile::tempdir().unwrap();
    let fake_exe = fake_merge_tool(info_dir.path());
    let git = GitCli::new(&locate().unwrap());
    let opened = gitgud_core::repo::open(repo.path()).unwrap();

    let before = detect_unity(&git, &opened).unwrap();
    assert!(before.is_unity);
    assert_eq!(before.editor_version.as_deref(), Some("6000.0.12f1"));
    assert!(!before.editor_open);
    assert!(!before.smart_merge_configured);

    // Active lockfile held by an open editor flips editor_open to true.
    repo.write("Temp/UnityLockfile", "");
    assert!(!detect_unity(&git, &opened).unwrap().editor_open);
    {
        let _lock = fs::File::open(repo.path().join("Temp/UnityLockfile")).unwrap();
        #[cfg(not(windows))]
        let _ = _lock.try_lock();
        assert!(detect_unity(&git, &opened).unwrap().editor_open);
    }

    // Smart Merge configures .git/config + .git/info/attributes ONLY.
    let configured =
        configure_smart_merge(&git, &opened, Some(fake_exe.to_str().unwrap())).unwrap();
    assert!(configured.smart_merge_configured);
    assert_eq!(
        fs::read_to_string(repo.path().join(".gitattributes")).unwrap(),
        "*.png filter=lfs diff=lfs merge=lfs -text\n"
    );
    let info_attr = fs::read_to_string(repo.path().join(".git/info/attributes")).unwrap();
    assert!(info_attr.contains("*.unity merge=unityyamlmerge"));
    assert!(info_attr.contains("*.prefab merge=unityyamlmerge"));

    // .meta guard detects missing .meta, orphan .meta, and GUID collision.
    repo.write("Assets/NoMeta.cs", "class NoMeta {}")
        .write(
            "Assets/Orphan.cs.meta",
            "fileFormatVersion: 2\nguid: 22222222222222222222222222222222\n",
        )
        .write("Assets/Duplicate.cs", "class Duplicate {}")
        .write(
            "Assets/Duplicate.cs.meta",
            "fileFormatVersion: 2\nguid: 11111111111111111111111111111111\n",
        );

    let status = opened.status().unwrap();
    let issues = check_meta_issues(&opened, &status);
    assert!(
        issues
            .iter()
            .any(|i| i.kind == MetaIssueKind::MissingMeta && i.path == "Assets/NoMeta.cs")
    );
    assert!(
        issues
            .iter()
            .any(|i| i.kind == MetaIssueKind::OrphanMeta && i.path == "Assets/Orphan.cs.meta")
    );
    assert!(issues.iter().any(|i| i.kind == MetaIssueKind::GuidCollision && i.path == "Assets/Duplicate.cs.meta"));

    // Auto-pairing on Session::stage stages Foo.cs + Foo.cs.meta together and records it.
    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    session
        .stage(sid, &["Assets/Duplicate.cs".to_owned()])
        .unwrap();
    let log = session.op_log(sid).unwrap();
    assert!(log[0].action.contains("Assets/Duplicate.cs.meta"));
    let st = session.get(sid).unwrap().repo.status().unwrap();
    assert!(
        st.entries
            .iter()
            .any(|e| e.path == "Assets/Duplicate.cs.meta" && e.index.is_some())
    );

    assert!(range_touches_assets(&git, repo.path(), "HEAD~1..HEAD").is_ok());
}

#[test]
fn smart_merge_setup_keeps_the_attributes_already_there_byte_for_byte() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .commit_all("init");
    let had = b"# caf\xe9\r\n*.psd binary\r\n";
    let file = repo.path().join(".git/info/attributes");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, had).unwrap();
    let tools = tempfile::tempdir().unwrap();
    let exe = fake_merge_tool(tools.path());
    let git = GitCli::new(&locate().unwrap());
    let opened = gitgud_core::repo::open(repo.path()).unwrap();

    configure_smart_merge(&git, &opened, Some(exe.to_str().unwrap())).unwrap();
    let now = fs::read(&file).unwrap();
    assert!(now.starts_with(had), "{:?}", String::from_utf8_lossy(&now));
    assert!(now.ends_with(b" merge=unityyamlmerge\r\n"));

    configure_smart_merge(&git, &opened, Some(exe.to_str().unwrap())).unwrap();
    assert_eq!(fs::read(&file).unwrap(), now, "no rule is added twice");
}

#[test]
fn smart_merge_set_up_in_a_linked_worktree_reaches_git() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .commit_all("init");
    let dir = tempfile::tempdir().unwrap();
    let linked = dir.path().join("linked");
    repo.git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
    let exe = fake_merge_tool(dir.path());
    let git = GitCli::new(&locate().unwrap());
    let opened = gitgud_core::repo::open(&linked).unwrap();

    let info = configure_smart_merge(&git, &opened, Some(exe.to_str().unwrap())).unwrap();
    assert!(info.smart_merge_configured);
    let attr = git
        .run(&linked, &["check-attr", "merge", "Main.unity"], None)
        .unwrap();
    assert_eq!(attr.trim(), "Main.unity: merge: unityyamlmerge");
}

#[test]
fn repo_setup_reads_any_encoding_and_a_package_rule_isnt_the_scene_rule() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write(
        ".gitattributes",
        "*.unitypackage filter=lfs diff=lfs merge=lfs -text\n",
    );
    fs::write(
        repo.path().join(".gitignore"),
        b"# caf\xe9\n[Ll]ibrary/\n[Tt]emp/\n",
    )
    .unwrap();
    let opened = gitgud_core::repo::open(repo.path()).unwrap();

    let status = gitgud_core::repo_setup::unity_repo_setup_status(&opened).unwrap();
    assert!(
        status
            .gitattributes_missing
            .iter()
            .any(|l| l.starts_with("*.unity ")),
        "{:?}",
        status.gitattributes_missing
    );
    assert!(
        !status
            .gitignore_missing
            .iter()
            .any(|l| l.contains("ibrary")),
        "{:?}",
        status.gitignore_missing
    );
}

#[test]
fn repo_setup_ignores_the_folders_of_a_project_in_a_subfolder() {
    let repo = TestRepo::init();
    repo.write("Client/ProjectSettings/ProjectVersion.txt", "6000\n")
        .write(
            ".gitignore",
            "/Library/\n/client/[Tt]emp/\n[Ll]ogs/\n# obj\n",
        )
        .write("Client/Library/a", "a")
        .write("Client/Obj/a", "a");
    let opened = gitgud_core::repo::open(repo.path()).unwrap();
    let status = gitgud_core::repo_setup::unity_repo_setup_status(&opened).unwrap();
    assert_eq!(
        status.gitignore_missing,
        ["/[Ll]ibrary/", "/[Oo]bj/", "/[Uu]ser[Ss]ettings/"]
    );

    let after = gitgud_core::repo_setup::apply_unity_repo_setup(&opened, true, false).unwrap();
    assert!(
        after.gitignore_missing.is_empty(),
        "{:?}",
        after.gitignore_missing
    );
    assert!(repo.git_ok(&["check-ignore", "-q", "Client/Library/a"]));
    assert!(repo.git_ok(&["check-ignore", "-q", "Client/Obj/a"]));
}

#[test]
fn open_assets_check_reads_the_editor_lockfile_live() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("Assets/A.prefab", "a")
    .write("Temp/UnityLockfile", "")
    .commit_all("init");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("Assets/A.prefab", "b")
        .commit_all("change asset");
    repo.git(&["checkout", "-q", "-"]);
    let session = Session::default();
    let id = session.open(repo.path()).unwrap().id;
    assert!(!session.unity_check_open_assets(id, "HEAD..other").unwrap());

    // Unity started after the repo opened: no refresh happened, the check still sees it.
    let _lock = fs::File::open(repo.path().join("Temp/UnityLockfile")).unwrap();
    #[cfg(not(windows))]
    let _ = _lock.try_lock();
    assert!(session.unity_check_open_assets(id, "HEAD..other").unwrap());
    assert!(!session.unity_check_open_assets(id, "HEAD..HEAD").unwrap());
}

#[test]
fn guid_collisions_in_a_nested_project_name_repo_paths() {
    let repo = TestRepo::init();
    repo.write(
        "Game/ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.1f1\n",
    )
    .write("Game/Assets/A.cs", "class A {}")
    .write(
        "Game/Assets/A.cs.meta",
        "fileFormatVersion: 2\nguid: 0000000000000000000000000000000a\n",
    )
    .commit_all("project");
    repo.write("Game/Assets/B.cs", "class B {}").write(
        "Game/Assets/B.cs.meta",
        "fileFormatVersion: 2\nguid: 0000000000000000000000000000000a\n",
    );
    let opened = gitgud_core::repo::open(repo.path()).unwrap();
    let issues = check_meta_issues(&opened, &opened.status().unwrap());
    let collision = issues
        .iter()
        .find(|i| i.kind == MetaIssueKind::GuidCollision)
        .unwrap_or_else(|| panic!("{issues:?}"));
    assert_eq!(collision.path, "Game/Assets/B.cs.meta");
    assert!(
        collision
            .detail
            .ends_with("collides with Game/Assets/A.cs.meta"),
        "{}",
        collision.detail
    );
}

#[test]
fn smart_merge_remerge_and_v1_property_verification_gate() {
    let repo = TestRepo::init();
    let doc = |x: &str, speed: &str| {
        format!(
            "--- !u!4 &100\nTransform:\n  m_Name: Ship\n  m_LocalPosition: {{x: {x}, y: 0, z: 0}}\n--- !u!114 &200\nMonoBehaviour:\n  m_Name: Engine\n  speed: {speed}\n"
        )
    };
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("Assets/Ship.prefab", &doc("0", "10"))
    .commit_all("base prefab");

    repo.git(&["checkout", "-b", "theirs"]);
    repo.write("Assets/Ship.prefab", &doc("0", "30"))
        .commit_all("theirs speed");

    repo.git(&["checkout", "main"]);
    repo.write("Assets/Ship.prefab", &doc("1", "20"))
        .commit_all("ours move + speed");

    // Set up a simple Unity YAML merge driver that merges transform pos=1 and speed=30 cleanly without markers.
    let tool_dir = tempfile::tempdir().unwrap();
    let tool = tool_dir.path().join("smart-merge-sim.cmd");
    let merged_out = doc("1", "30");
    let merged_file = tool_dir.path().join("merged_fixture.prefab");
    fs::write(&merged_file, &merged_out).unwrap();
    fs::write(
        &tool,
        format!(
            "@echo off\r\ncopy /Y \"{}\" \"%~6\" >nul\r\nexit /b 0\r\n",
            merged_file.to_string_lossy()
        ),
    )
    .unwrap();

    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;

    // Force a real conflict first (Smart Merge not configured yet).
    session.merge(sid, "theirs").unwrap();
    let st = session.merge_state(sid).unwrap().unwrap();
    assert_eq!(st.conflicts[0].path, "Assets/Ship.prefab");

    // Configure Smart Merge and remerge the conflicted prefab.
    let remerged = session
        .unity_setup_and_remerge(sid, Some(tool.to_str().unwrap()))
        .unwrap();
    assert!(remerged.unity.smart_merge_configured);

    let st2 = remerged.opened.state.unwrap().merge.unwrap();
    assert!(st2.conflicts[0].resolved);
    assert_eq!(st2.unity_verify.len(), 1);
    assert_eq!(st2.unity_verify[0].auto_merged.len(), 1);
    assert_eq!(st2.unity_verify[0].verify.len(), 1);
    assert_eq!(st2.unity_verify[0].verify[0].property, "speed");

    // Committing merge is refused until the verify item is confirmed.
    let err = session.merge_commit(sid, "Merge theirs").unwrap_err();
    assert!(matches!(err, Error::Refused(_)));

    // Confirming makes merge_commit succeed.
    session
        .unity_confirm_verify(sid, "Assets/Ship.prefab", Some("200"), Some("speed"), true)
        .unwrap();
    session.merge_commit(sid, "Merge theirs").unwrap();
    assert!(session.merge_state(sid).unwrap().is_none());
}

#[test]
fn meta_pairing_respects_operation_side_and_preserves_drafts_on_config_reload() {
    let repo = TestRepo::init();
    repo.write(
        "ProjectSettings/ProjectVersion.txt",
        "m_EditorVersion: 6000.0.12f1\n",
    )
    .write("Assets/A.cs", "class A {}\n")
    .write(
        "Assets/A.cs.meta",
        "fileFormatVersion: 2\nguid: 0000000000000000000000000000000a\n",
    )
    .commit_all("base");

    // Modified tracked asset + untracked unrelated asset meta.
    repo.write("Assets/A.cs", "class A { int x; }\n")
        .git(&["add", "Assets/A.cs"]);
    repo.write("Assets/A.cs", "class A { int y; }\n")
        .write("Assets/B.cs", "class B {}\n")
        .write(
            "Assets/B.cs.meta",
            "fileFormatVersion: 2\nguid: 0000000000000000000000000000000b\n",
        );

    let session = Session::default();
    let sid = session.open(repo.path()).unwrap().id;
    // Empty paths is a no-op.
    session.stage(sid, &[]).unwrap();
    assert!(session.op_log(sid).unwrap().is_empty());

    // Bare ".meta" never pairs an empty path.
    let raw_status = session.get(sid).unwrap().repo.status().unwrap();
    assert_eq!(
        gitgud_core::unity::expand_meta_pairs_for(
            &raw_status,
            &[".meta".to_owned()],
            gitgud_core::unity::MetaPairMode::Stage
        ),
        (vec![".meta".to_owned()], Vec::new())
    );

    // Discarding or unstaging tracked C.cs leaves untracked C.cs.meta untouched on disk.
    repo.write("Assets/C.cs", "class C {}\n").commit_all("c");
    repo.write("Assets/C.cs", "class C { int x; }\n")
        .git(&["add", "Assets/C.cs"]);
    repo.write("Assets/C.cs", "class C { int y; }\n").write(
        "Assets/C.cs.meta",
        "fileFormatVersion: 2\nguid: 0000000000000000000000000000000c\n",
    );
    session.refresh(sid).unwrap();
    session.discard(sid, &["Assets/C.cs".to_owned()]).unwrap();
    assert!(repo.path().join("Assets/C.cs.meta").exists());
    session.unstage(sid, &["Assets/C.cs".to_owned()]).unwrap();
    assert!(repo.path().join("Assets/C.cs.meta").exists());

    // A new file is staged with its .meta, and unstaged with it from either one.
    repo.write("Assets/D.cs", "class D {}\n").write(
        "Assets/D.cs.meta",
        "fileFormatVersion: 2\nguid: 0000000000000000000000000000000d\n",
    );
    session.refresh(sid).unwrap();
    let staged = || repo.git(&["diff", "--cached", "--name-only"]);
    for unstaged in ["Assets/D.cs.meta", "Assets/D.cs"] {
        session.stage(sid, &["Assets/D.cs".to_owned()]).unwrap();
        assert_eq!(staged(), "Assets/D.cs\nAssets/D.cs.meta\n");
        session.unstage(sid, &[unstaged.to_owned()]).unwrap();
        assert_eq!(staged(), "", "unstaging {unstaged}");
    }
    assert!(repo.path().join("Assets/D.cs.meta").exists());

    // Draft survives .git/config reload and failed resolve_property_merge.
    let asset = "Assets/Cube.mat";
    repo.write(
        asset,
        "%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n  m_Name: Cube\n",
    )
    .commit_all("mat");
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write(
        asset,
        "%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n  m_Name: Other\n",
    )
    .commit_all("other");
    repo.git(&["checkout", "-q", "main"]);
    repo.write(
        asset,
        "%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n  m_Name: Ours\n",
    )
    .commit_all("ours");
    session.merge(sid, "theirs_missing").unwrap_err();
    session.merge(sid, "other").unwrap();
    let check = session.property_merge_draft(sid, asset, &[]).unwrap();
    assert!(check.unresolved > 0);

    // Trigger config reload; draft must still resolve into Version::Draft / failed resolve keeps it.
    repo.git(&[
        "config",
        "--local",
        "user.name",
        "Reloaded Config Identity Name",
    ]);
    session.refresh(sid).unwrap();
    let err = session.resolve_property_merge(sid, asset, &[]).unwrap_err();
    assert!(matches!(err, Error::Refused(_)));
    let preview = session
        .file_bytes(sid, asset, &gitgud_core::image::Version::Draft, false)
        .unwrap();
    assert!(!preview.is_empty());
}
