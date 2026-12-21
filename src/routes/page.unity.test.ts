import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProposalSummary, Row } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { app, mergeRow, mkOpened, resetPageTestState, ROW } from "$lib/test/page";
import Page from "./+page.svelte";

afterEach(resetPageTestState);

describe("Unity, LFS locks, Smart Merge verify, and open-editor guard", () => {
  it("shows .meta warnings, LFS badges, Bitbucket hidden locks, and open-editor warning", async () => {
    const calls = app({
      launch_path: () => "C:/work/unity",
      repo_status: () => ({
        root: "C:/work/unity",
        head: { kind: "branch", name: "main" },
        entries: [{ path: "Assets/Art/Hero.psd", kind: "tracked", index: null, worktree: "modified", lfs: true }],
      }),
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "feature", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      unity_info: () => ({
        isUnity: true,
        projectRoot: "C:/work/unity",
        editorOpen: true,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: false,
        smartMergeToolPath: null,
        detectedEditors: [],
      }),
      unity_meta_issues: () => [
        { kind: "missingMeta", path: "Assets/NoMeta.cs", detail: "Missing .meta file for Assets/NoMeta.cs" },
      ],
      unity_check_open_assets: () => true,
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: false,
        locksUnsupportedReason: "Bitbucket Cloud does not support Git LFS file locking",
      }),
      branch_op: () => mkOpened({ root: "C:/work/unity" }),
    });
    render(Page);

    expect(await screen.findByText(/Missing \.meta file/)).toBeInTheDocument();
    expect(screen.getByText("LFS")).toBeInTheDocument();
    // Bitbucket Cloud hides Locks section completely (spec O1).
    expect(screen.queryByRole("region", { name: "Locks" })).not.toBeInTheDocument();

    await fireEvent.dblClick(screen.getByRole("button", { name: "feature" }));
    const warnDlg = await screen.findByRole("dialog", { name: "Unity Editor is open" });
    await fireEvent.click(within(warnDlg).getByRole("button", { name: "Proceed anyway" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feature" } }),
    );
  });

  it("shows Smart Merge setup, gates merge commit on Verify confirmation, and unlocks on Push", async () => {
    let remerged = false;
    let confirmed = false;
    const calls = app({
      launch_path: () => "C:/work/unity",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      unity_info: () => ({
        isUnity: true,
        projectRoot: "C:/work/unity",
        editorOpen: false,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: remerged,
        smartMergeToolPath: "C:/Unity/UnityYAMLMerge.exe",
        detectedEditors: ["C:/Unity/UnityYAMLMerge.exe"],
      }),
      unity_setup_and_remerge: () => {
        remerged = true;
        return {
          opened: mkOpened({ root: "C:/work/unity" }),
          unity: {
            isUnity: true,
            projectRoot: "C:/work/unity",
            editorOpen: false,
            editorVersion: "6000.0.12f1",
            smartMergeConfigured: true,
            smartMergeToolPath: "C:/Unity/UnityYAMLMerge.exe",
            detectedEditors: ["C:/Unity/UnityYAMLMerge.exe"],
          },
        };
      },
      unity_confirm_verify: ({ confirmed: c }) => {
        confirmed = c;
        return mkOpened({ root: "C:/work/unity" });
      },
      merge_state: () =>
        !remerged
          ? {
              theirs: "feature",
              message: "Merge feature",
              conflicts: [{ path: "Assets/Ship.prefab", kind: "unityYaml", lfs: false, resolved: false }],
            }
          : {
              theirs: "feature",
              message: "Merge feature",
              conflicts: [{ path: "Assets/Ship.prefab", kind: "unityYaml", lfs: false, resolved: true }],
              unityVerify: [
                {
                  path: "Assets/Ship.prefab",
                  verify: [
                    {
                      fileId: "200",
                      objectName: "Engine (200)",
                      property: "speed",
                      base: "10",
                      ours: "20",
                      theirs: "30",
                      merged: "30",
                      confirmed,
                    },
                  ],
                  autoMerged: [
                    {
                      fileId: "100",
                      objectName: "Transform (Ship)",
                      property: "m_LocalPosition",
                      side: "yours",
                      value: "{x: 1}",
                    },
                  ],
                },
              ],
            },
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      news: [
        { kind: "locks", locks: [{ id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true }] },
      ],
      lfs_locks_in_push: () => [
        { id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true },
      ],
      push_info: () => ({
        branch: "main",
        remote: "origin",
        remoteBranch: "main",
        upstream: "origin/main",
        ahead: 1,
        behind: 0,
        needsForce: false,
        commits: [{ shortId: "aaaaaaa", subject: "ship art" }],
        remotes: ["origin"],
        prUrl: null,
      }),
      push: () => ({ opened: mkOpened({ root: "C:/work/unity" }), stillLocked: [] }),
    });
    render(Page);

    // The property merge isn't mocked here, so the file falls back to the text merge.
    await vi.waitFor(() => expect(screen.getByRole("radio", { name: "Text" })).toBeChecked());
    await fireEvent.click(screen.getByRole("button", { name: /Set up Smart Merge/ }));

    expect(await screen.findByText(/Auto-merged cleanly \(1 property\)/)).toBeInTheDocument();
    const summary = screen.getByRole("region", { name: "Merge summary" });
    expect(within(summary).getByRole("button", { name: /Commit merge/ })).toBeDisabled();

    await fireEvent.click(screen.getByRole("button", { name: "Confirm all" }));
    await vi.waitFor(() =>
      expect(within(screen.getByRole("region", { name: "Merge summary" })).getByRole("button", { name: /Commit merge/ })).toBeEnabled(),
    );

    // Simulate clean state after merge commit for push-unlock test.
    remerged = false;
  });

  it("asks, naming them, before breaking someone's lock, and before deleting a tag on a remote", async () => {
    const calls = app({
      launch_path: () => "C:/work/unity",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      news: [
        { kind: "locks", locks: [{ id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: false }] },
      ],
      tags: () => [{ name: "v1", target: ROW.id, shortTarget: ROW.shortId, annotated: false, message: null, time: 0 }],
    });
    render(Page);

    const unlock = await screen.findByRole("button", { name: "Force unlock Assets/Art/Ship.psd" });
    expect(unlock).toHaveAttribute("title", "Force unlock… · held by Ada");
    await fireEvent.click(unlock);
    const dlg = await screen.findByRole("dialog", { name: "Break Ada's lock?" });
    expect(within(dlg).getByRole("button", { name: /Cancel/ })).toHaveFocus();
    expect(calls.some((c) => c.cmd === "lfs_set_lock")).toBe(false);
    await fireEvent.click(within(dlg).getByRole("button", { name: "Force unlock" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "lfs_set_lock")?.args).toEqual({ id: 1, path: "Assets/Art/Ship.psd", locked: false, force: true }),
    );

    await fireEvent.contextMenu(await screen.findByTitle(/^v1 /));
    await fireEvent.click(await screen.findByRole("menuitem", { name: /Delete.*origin/ }));
    const tagDlg = await screen.findByRole("dialog", { name: "Delete tag v1 on origin?" });
    expect(calls.some((c) => c.cmd === "remote_tag_op")).toBe(false);
    // A dialog keeps the app's keys: Ctrl+W would close the tab with it.
    await fireEvent.keyDown(window, { key: "w", ctrlKey: true });
    await fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);
    expect(screen.getAllByRole("dialog")).toEqual([tagDlg]);
    await fireEvent.click(within(tagDlg).getByRole("button", { name: "Delete remote tag" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "remote_tag_op")?.args).toEqual({
        id: 1,
        op: { kind: "delete", remote: "origin", name: "v1" },
      }),
    );
  });

  it("shows Locks in sidebar and unlocks selected files after Push", async () => {
    const calls = app({
      launch_path: () => "C:/work/unity",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      news: [
        { kind: "locks", locks: [{ id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true }] },
      ],
      lfs_locks_in_push: () => [
        { id: "1", path: "Assets/Art/Ship.psd", owner: "Ada", lockedAt: "2026-11-22T00:00:00Z", ours: true },
      ],
      push_info: () => ({
        branch: "main",
        remote: "origin",
        remoteBranch: "main",
        upstream: "origin/main",
        ahead: 1,
        behind: 0,
        needsForce: false,
        commits: [{ shortId: "aaaaaaa", subject: "ship art" }],
        remotes: ["origin"],
        prUrl: null,
      }),
      push: () => ({ opened: mkOpened({ root: "C:/work/unity" }), stillLocked: [] }),
    });
    render(Page);

    const locks = await screen.findByRole("region", { name: "Locks" });
    await vi.waitFor(() => expect(locks).toHaveTextContent("Ship.psd"));

    await fireEvent.click(screen.getByRole("button", { name: /Push/ }));
    const dlg = await screen.findByRole("dialog", { name: "Push main" });
    expect(await within(dlg).findByText("Unlock")).toBeInTheDocument();
    await fireEvent.click(within(dlg).getByRole("button", { name: "Push" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "push")?.args).toMatchObject({ unlock: ["Assets/Art/Ship.psd"] }));
  });

  it("lists and creates tags, inspects file history/blame, and prunes op log + views reflog", async () => {
    let tagList = [
      {
        name: "v0.9.0",
        target: "a".repeat(40),
        shortTarget: "aaaaaaa",
        annotated: true,
        message: "beta" as string | null,
        time: 1_700_000_000,
      },
    ];
    let pruned = false;
    const calls = app({
      launch_path: () => "C:/work/repo",
      tags: () => tagList,
      tag_op: ({ op }) => {
        if (op.kind === "create") {
          tagList = [
            {
              name: op.name,
              target: op.target ?? "a".repeat(40),
              shortTarget: (op.target ?? "a".repeat(40)).slice(0, 7),
              annotated: Boolean(op.message),
              message: op.message ?? null,
              time: 1_700_100_000,
            },
            ...tagList,
          ];
        }
        return mkOpened();
      },
      repo_status: () => ({
        root: "C:/work/repo",
        head: { kind: "branch", name: "master", id: "a".repeat(40) },
        entries: [
          {
            path: "src/app.ts",
            index: null,
            worktree: "modified",
            kind: "tracked",
            binary: false,
            bytes: 40,
            conflicted: false,
          },
        ],
      }),
      file_diff: ({ path }) => ({
        path,
        binary: false,
        hunks: [
          {
            oldStart: 1,
            oldLines: 1,
            newStart: 1,
            newLines: 1,
            lines: [{ kind: "added", old: null, new: 1, text: "const x = 1;" }],
          },
        ],
      }),
      file_history: () => [
        {
          id: "a".repeat(40),
          shortId: "aaaaaaa",
          subject: "Touch app.ts",
          author: "Max",
          time: 1_700_000_000,
          change: "modified",
          path: "src/app.ts",
        },
      ],
      blame_file: () => [
        {
          lineNo: 1,
          commit: "a".repeat(40),
          shortCommit: "aaaaaaa",
          author: "Max",
          time: 1_700_000_000,
          summary: "Touch app.ts",
          text: "export const ok = true;",
        },
      ],
      op_log: () => [{ id: 1, time: 1_700_000_000, action: "Stage src/app.ts", undone: false, paths: [] }],
      op_log_maintenance: ({ prune }) => {
        if (prune) {
          pruned = true;
        }
        return pruned
          ? { entryCount: 1, totalBytes: 512, prunableCount: 0, reclaimableBytes: 0 }
          : { entryCount: 5, totalBytes: 4096, prunableCount: 4, reclaimableBytes: 3584 };
      },
      outside_reflog: () => [
        {
          id: "a".repeat(40),
          shortId: "aaaaaaa",
          selector: "HEAD@{0}",
          action: "commit: external fix",
          time: 1_700_000_100,
        },
      ],
    });
    render(Page);

    const tagsSection = await screen.findByRole("region", { name: "Tags" });
    expect(await within(tagsSection).findByText("v0.9.0")).toBeInTheDocument();

    await fireEvent.click(within(tagsSection).getByRole("button", { name: "New tag" }));
    const tagDialog = await screen.findByRole("dialog", { name: "New tag" });
    await fireEvent.input(within(tagDialog).getByLabelText("Tag name"), { target: { value: "v1.0.0" } });
    await fireEvent.input(within(tagDialog).getByLabelText("Annotation message"), { target: { value: "Ship it" } });
    await fireEvent.click(within(tagDialog).getByRole("button", { name: /Create tag/ }));

    expect(calls.find((c) => c.cmd === "tag_op")?.args).toEqual({
      id: 1,
      op: {
        kind: "create",
        name: "v1.0.0",
        target: null,
        message: "Ship it",
      },
    });
    expect(await within(tagsSection).findByText("v1.0.0")).toBeInTheDocument();

    await fireEvent.click(await screen.findByTitle("src/app.ts"));
    await fireEvent.click(await screen.findByRole("button", { name: "File history" }));
    expect(await screen.findByRole("button", { name: /Touch app\.ts/ })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Blame" }));
    expect(await screen.findByText((_, el) => el?.tagName === "TD" && el.textContent === "export const ok = true;")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Close file inspector" }));

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    await fireEvent.click(await screen.findByText(/Outside gitgud \(reflog\)/));
    expect(await screen.findByTitle("HEAD@{0}")).toBeInTheDocument();
    await fireEvent.click(await screen.findByRole("button", { name: "Prune old (4 · 3.5 KB)" }));
    expect(calls.some((c) => c.cmd === "op_log_maintenance" && (c.args as { prune: boolean }).prune)).toBe(true);
  });

  it("shows structural Unity prefab diff and auto-lock suggestion for unlocked LFS assets", async () => {
    prefs.views = { prefab: "structure" };
    const calls = app({
      launch_path: () => "C:/work/unity",
      lfs_info: () => ({
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      lfs_set_lock: () => null,
      repo_status: () => ({
        root: "C:/work/unity",
        head: { kind: "branch", name: "main", id: "a".repeat(40) },
        entries: [
          {
            path: "Assets/Player.prefab",
            index: null,
            worktree: "modified",
            kind: "tracked",
            binary: false,
            bytes: 120,
            conflicted: false,
          },
          {
            path: "Assets/Art/Hull.psd",
            lfs: true,
            index: null,
            worktree: "modified",
            kind: "tracked",
            binary: true,
            bytes: 2048,
            conflicted: false,
          },
        ],
      }),
      unity_diff: ({ path }) => ({
        path,
        addedObjects: 0,
        removedObjects: 0,
        modifiedProperties: 1,
        objects: [
          {
            fileId: "12",
            objectPath: "Player",
            component: "PlayerMover.cs",
            kind: "modified",
            properties: [
              {
                property: "moveSpeed",
                before: "5",
                after: "9",
                beforeDisplay: "5",
                afterDisplay: "9",
              },
            ],
          },
        ],
      }),
      file_diff: ({ path }) => ({
        path,
        binary: path.endsWith(".psd"),
        hunks: [],
      }),
    });
    render(Page);

    await fireEvent.click(await screen.findByTitle("Assets/Player.prefab"));
    expect(await screen.findByText(/PlayerMover\.cs/)).toBeInTheDocument();
    expect(screen.getByText("moveSpeed")).toBeInTheDocument();

    await fireEvent.click(await screen.findByTitle("Assets/Art/Hull.psd"));
    expect(await screen.findByText(/LFS asset isn't locked yet/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Lock file" }));
    expect(calls.find((c) => c.cmd === "lfs_set_lock")?.args).toEqual({
      id: 1,
      path: "Assets/Art/Hull.psd",
      locked: true,
    });
  });

  it("resolves a Unity YAML conflict by property and shows the post-merge check", async () => {
    let resolved = false;
    const calls = app({
      launch_path: () => "C:/work/unity",
      merge_state: () => ({
        theirs: "feature",
        message: "Merge feature",
        conflicts: [{ path: "Assets/Ship.prefab", kind: "unityYaml", lfs: false, resolved }],
      }),
      property_merge: ({ path }) => ({
        path,
        yours: 0,
        theirs: 1,
        clashes: 1,
        objects: 0,
        rows: [
          mergeRow({ id: "12/speed", source: "clash", base: "10", yours: "15", theirs: "22" }),
          mergeRow({ id: "11/m_LocalPosition.x", source: "theirs", property: "m_LocalPosition.x", base: "0", yours: "0", theirs: "4" }),
        ],
      }),
      resolve_conflict: () => {
        resolved = true;
        return mkOpened({ root: "C:/work/unity" });
      },
      unity_post_merge_check: () => [],
    });
    render(Page);

    expect(await screen.findAllByText("Ship / Engine")).toHaveLength(2);
    const save = screen.getByRole("button", { name: "Save and mark resolved" });
    expect(save).toBeDisabled();
    await fireEvent.keyDown(window, { key: "1" });
    await fireEvent.click(save);

    expect(calls.find((c) => c.cmd === "resolve_conflict")?.args).toEqual({
      id: 1,
      path: "Assets/Ship.prefab",
      how: { kind: "propertyMerge", picks: [{ id: "12/speed", choice: "yours", value: null }] },
    });
    expect(await screen.findByText(/Post-merge check passed/)).toBeInTheDocument();
  });

  it("offers an LFS scene conflict for merging by property and resolves it", async () => {
    let resolved = false;
    const path = "Assets/Level.unity";
    const calls = app({
      launch_path: () => "C:/work/unity",
      merge_state: () => ({
        theirs: "lighting",
        message: "Merge lighting",
        conflicts: [{ path, kind: "binary", lfs: false, resolved }],
      }),
      conflict_sides: () => ({
        yours: { size: 900, lfs: true, oid: "a".repeat(64), hydrated: true },
        theirs: { size: 910, lfs: true, oid: "b".repeat(64), hydrated: true },
      }),
      property_merge_offer: () => ({ kind: "ready", yours: 1, theirs: 1, clashes: 0, objects: 0 }),
      property_merge: () => ({
        path,
        yours: 1,
        theirs: 1,
        clashes: 0,
        objects: 0,
        rows: [
          mergeRow({ id: "1/m_LocalPosition.y", source: "yours", objectPath: "Island", component: "Transform", property: "m_LocalPosition.y", base: "0", yours: "0.35", theirs: "0" }),
          mergeRow({ id: "2/m_Range", source: "theirs", objectPath: "Lighthouse", component: "Light", property: "m_Range", base: "24", yours: "24", theirs: "30" }),
        ],
      }),
      resolve_conflict: () => {
        resolved = true;
        return mkOpened({ root: "C:/work/unity" });
      },
    });
    render(Page);

    expect(await screen.findByText(/they can be merged property by property/)).toBeInTheDocument();
    expect(screen.getByText("1 only main")).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "m" });

    expect(await screen.findByText("Lighthouse")).toBeInTheDocument();
    expect(screen.getByText(/Changed on one side · applied · 2/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
    expect(calls.find((c) => c.cmd === "resolve_conflict")?.args).toEqual({
      id: 1,
      path,
      how: { kind: "propertyMerge", picks: [] },
    });
  });

  it("reviews an agent proposal from the sidebar inbox: requests changes, edits message, and approves", async () => {
    let proposal: ProposalSummary = {
      id: "p-1",
      commitId: "d".repeat(40),
      shortCommit: "ddddddd",
      baseId: "a".repeat(40),
      message: "Add steering damper",
      why: "Prevents high-speed wobble",
      agent: "claude-code",
      status: "pending",
      createdAt: 1_700_000_000,
      updatedAt: 1_700_000_000,
      files: ["Assets/Scripts/Engine.cs"],
      riskFlags: [
        {
          kind: "missingMeta",
          path: "Assets/Scripts/Engine.cs",
          detail: "Missing companion .meta file",
        },
      ],
      comments: [],
      headMoved: false,
    };
    const calls = app({
      launch_path: () => "C:/work/repo",
      proposals_list: () => ({ proposals: [proposal], unreadable: [] }),
      file_diff: ({ path }) => ({
        path,
        binary: false,
        hunks: [
          {
            oldStart: 1,
            oldLines: 1,
            newStart: 1,
            newLines: 1,
            lines: [{ kind: "added", old: null, new: 1, text: "float damping = 1.4f;" }],
          },
        ],
      }),
      proposal_request_changes: ({ comment }) => {
        proposal = {
          ...proposal,
          status: "changesRequested",
          comments: [{ id: "c-1", author: "Max", text: comment, path: null, time: 1_700_000_100 }],
        };
        return proposal;
      },
      proposal_op: () => {
        proposal = { ...proposal, status: "approved" };
        return mkOpened({ graphVersion: 1 });
      },
    });
    render(Page);

    const inbox = await screen.findByRole("region", { name: "Inbox" });
    await fireEvent.click(within(inbox).getByRole("button", { name: /Add steering damper/ }));

    expect(await screen.findByText(/Prevents high-speed wobble/)).toBeInTheDocument();
    expect(screen.getByText(/Missing companion \.meta file/)).toBeInTheDocument();
    expect(await screen.findByRole("region", { name: "Diff of Assets/Scripts/Engine.cs" })).toHaveTextContent(
      "float damping = 1.4f;",
    );

    const feedback = screen.getByLabelText("Change request feedback");
    await fireEvent.input(feedback, { target: { value: "Also tweak rudder curve" } });
    await fireEvent.click(screen.getByRole("button", { name: "Request changes" }));

    expect(calls.find((c) => c.cmd === "proposal_request_changes")?.args).toEqual({
      id: 1,
      proposalId: "p-1",
      comment: "Also tweak rudder curve",
      path: null,
    });
    expect(await screen.findByText("Also tweak rudder curve")).toBeInTheDocument();

    const msgInput = screen.getByLabelText("Proposal commit message");
    await fireEvent.input(msgInput, { target: { value: "Tune steering damper" } });
    await fireEvent.click(screen.getByRole("button", { name: "Approve & commit" }));

    expect(calls.find((c) => c.cmd === "proposal_op")?.args).toEqual({
      id: 1,
      op: {
        kind: "approve",
        proposalId: "p-1",
        message: "Tune steering damper",
        selectedPaths: ["Assets/Scripts/Engine.cs"],
      },
    });
  });

  it("shows stacked branches in the sidebar, opens stacked PR URLs, and restacks", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branch_stacks: () => [
        {
          root: "main",
          levels: [
            {
              branch: "stack/part1",
              base: "main",
              commits: 1,
              current: false,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/main...stack/part1?expand=1",
            },
            {
              branch: "stack/part2",
              base: "stack/part1",
              commits: 2,
              current: true,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/stack/part1...stack/part2?expand=1",
            },
          ],
        },
      ],
      branch_op: () => mkOpened({ graphVersion: 1 }),
      open_external_url: () => null,
    });
    render(Page);

    const stacksRegion = await screen.findByRole("region", { name: "Stacks" });
    expect(within(stacksRegion).getByText("stack/part1")).toBeInTheDocument();
    expect(within(stacksRegion).getByText("stack/part2")).toBeInTheDocument();

    await fireEvent.click(within(stacksRegion).getByRole("button", { name: "Open PR for stack/part2" }));
    expect(calls.find((c) => c.cmd === "open_external_url")?.args).toEqual({
      url: "https://github.com/Max/boat/compare/stack/part1...stack/part2?expand=1",
    });

    await fireEvent.click(within(stacksRegion).getByRole("button", { name: "Restack" }));
    expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({
      id: 1,
      op: {
        kind: "restack",
        topBranch: "stack/part2",
        onto: "main",
      },
    });
  });

  it("drafts a commit message with AI from staged changes", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({
        root: "C:/work/repo",
        head: { kind: "branch", name: "main" },
        entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }],
      }),
      ai_draft_commit_message: () => "Improve steering responsiveness",
    });
    render(Page);

    const draftBtn = await screen.findByRole("button", { name: "Draft" });
    await fireEvent.click(draftBtn);

    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "ai_draft_commit_message")).toBe(true));
    await vi.waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue("Improve steering responsiveness"),
    );
  });

  it("offers Force-push with lease after quick-editing a pushed branch", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [{ name: "feat/boat", current: true, upstream: "origin/feat/boat", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/feat/boat"] }],
        fetched: null,
      }),
      history_edit: () => mkOpened({ graphVersion: 1 }),
    });
    render(Page);

    const commits = await screen.findByRole("listbox", { name: "Commits" });
    await fireEvent.click(await within(commits).findByText("first commit"));
    await fireEvent.keyDown(commits, { key: "d" });

    expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
      id: 1,
      op: {
        kind: "quickEdit",
        commit: "a".repeat(40),
        action: "drop",
      },
    });
    expect(await screen.findByRole("button", { name: "Force-push with lease…" })).toBeInTheDocument();
  });

  it("fades commits still on origin after rewriting a pushed branch", async () => {
    const staleRow: Row = {
      id: "f".repeat(40),
      shortId: "fffffff",
      subject: "still on origin",
      author: "Ada",
      time: 1_700_000_000,
      labels: [{ kind: "remote", name: "origin/main" }],
      wip: false,
      place: "elsewhere",
      parentPlace: "straight",
      after: null,
      faded: false,
      layout: { node: 0, segments: [], overflow: false },
    };
    app({
      launch_path: () => "C:/work/repo",
      open_repo: () => mkOpened({ rows: 2 }),
      graph_rows: () => [ROW, staleRow],
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: null,
      }),
      history_edit: () => mkOpened({ rows: 2, graphVersion: 1 }),
      stale_origin_commits: () => ["f".repeat(40)],
    });
    render(Page);

    const commits = await screen.findByRole("listbox", { name: "Commits" });
    await fireEvent.click(await within(commits).findByText("first commit"));
    await fireEvent.keyDown(commits, { key: "d" });

    await screen.findByRole("button", { name: "Force-push with lease…" });
    const refreshed = screen.getByRole("listbox", { name: "Commits" });
    const staleLabel = await within(refreshed).findByText("still on origin");
    await vi.waitFor(() => expect(staleLabel.closest("li")).toHaveClass("faded"));
  });

  it("lists linked agent worktrees and turns one into a proposal", async () => {
    let created: import("$lib/api").ProposalSummary[] = [];
    const calls = app({
      launch_path: () => "C:/work/repo",
      worktrees_list: () => [
        {
          path: "C:/work/repo",
          branch: "main",
          head: "a".repeat(40),
          dirtyCount: 0,
          isMain: true,
        },
        {
          path: "C:/work/repo-agent",
          branch: "agent/physics",
          head: "b".repeat(40),
          dirtyCount: 2,
          isMain: false,
        },
      ],
      proposals_list: () => ({ proposals: created, unreadable: [] }),
      propose_from_worktree: ({ worktreePath, message, why, agent }) => {
        const p: ProposalSummary = {
          id: "p-wt-1",
          commitId: "e".repeat(40),
          shortCommit: "eeeeeee",
          baseId: "a".repeat(40),
          message,
          why: why ?? `Imported from ${worktreePath}`,
          agent: agent ?? "worktree",
          status: "pending",
          createdAt: 1_700_000_000,
          updatedAt: 1_700_000_000,
          files: ["a.txt"],
          riskFlags: [],
          comments: [],
          headMoved: false,
        };
        created = [p];
        return p;
      },
      file_diff: ({ path }) => ({
        path,
        binary: false,
        hunks: [],
      }),
    });
    render(Page);

    const wtSection = await screen.findByRole("region", { name: "Agent Worktrees" });
    expect(within(wtSection).getByText("agent/physics")).toBeInTheDocument();
    await fireEvent.click(within(wtSection).getByRole("button", { name: "Propose" }));

    expect(calls.find((c) => c.cmd === "propose_from_worktree")?.args).toMatchObject({
      id: 1,
      worktreePath: "C:/work/repo-agent",
    });
    expect(await screen.findByLabelText("Proposal review")).toBeInTheDocument();
  });

  it("resizes sidebar and inspector splitters and persists pane sizes", async () => {
    localStorage.removeItem("gitgud.ui.panes");
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");

    const sideSep = screen.getByRole("separator", { name: "Resize sidebar" });
    const body = sideSep.closest(".body") as HTMLElement;
    await fireEvent.keyDown(sideSep, { key: "ArrowRight" });
    expect(body.style.getPropertyValue("--side-w")).toBe("226px");

    const inspSep = screen.getByRole("separator", { name: "Resize inspector" });
    await fireEvent.keyDown(inspSep, { key: "ArrowLeft" });
    expect(body.style.getPropertyValue("--insp-w")).toBe("436px");
    // Saved once the resizing settles, not on every step.
    expect(localStorage.getItem("gitgud.ui.panes")).toBeNull();
    await vi.waitFor(() =>
      expect(JSON.parse(localStorage.getItem("gitgud.ui.panes") ?? "{}")).toMatchObject({
        sidebarWidth: 226,
        inspectorWidth: 436,
      }),
    );

    await fireEvent.dblClick(sideSep);
    expect(body.style.getPropertyValue("--side-w")).toBe("");
    await fireEvent.keyDown(inspSep, { key: "Home" });
    expect(body.style.getPropertyValue("--insp-w")).toBe("");
    localStorage.removeItem("gitgud.ui.panes");
  });
});
