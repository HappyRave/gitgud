import type { ProposalSummary } from "$lib/api";
import { Failure } from "$lib/failure";
import { withScene } from "$lib/lfs/partial";
import { mockChangeStats } from "./mockAgent";
import { MOCK_LFS_BUILD, MOCK_LOCKS, normPartial, share, sleep, type MockContext, type MockHandlers } from "./mockData";

export function mockRepoHandlers(ctx: MockContext) {
  const updateLfs = async (state: Parameters<typeof normPartial>[0], limit: number | null) => {
    ctx.mockLfsState = state ? normPartial(state) : ctx.mockLfsState;
    const before = ctx.lfsPlan(ctx.mockLfsState ?? MOCK_LFS_BUILD);
    const newPacks = before.packs.filter((p) => p.new).map((p) => p.path);
    if (limit != null && before.toDownload.bytes > limit) {
      return { downloaded: share(0), waiting: before.toDownload, newPacks, plan: before };
    }
    await sleep(before.toDownload.files ? 1200 : 150);
    before.files.filter((f) => f.part !== "cloud").forEach((f) => ctx.mockLfsDisk.add(f.path));
    return { downloaded: before.toDownload, waiting: share(0), newPacks, plan: ctx.lfsPlan(ctx.mockLfsState ?? MOCK_LFS_BUILD) };
  };

  return {
    open_repo: () => ctx.opened(),
    close_repo: () => null,
    refresh_repo: () => ctx.opened(),
    set_repo_shown: ({ id, shown }) => {
      if (shown) {
        clearTimeout(ctx.keeping);
        ctx.keeping = setTimeout(() => ctx.keep(id), 1500);
      }
      return null;
    },
    refresh_locks: ({ id }) => {
      ctx.tell({ id, kind: "locks", locks: MOCK_LOCKS });
      return null;
    },
    set_graph_order: () => null,
    repo_state: () => {
      const done = ctx.log.findIndex((e) => !e.undone);
      const undone = done < 0 ? ctx.log : ctx.log.slice(0, done);
      return {
        read: 0,
        status: ctx.status,
        statusPending: false,
        merge: ctx.merge,
        rebase: ctx.rebaseState,
        sequencer: null,
        undo: done < 0 ? null : ctx.log[done].action,
        undoDrift: done < 0 ? null : ctx.log[done].drift,
        redo: undone.at(-1)?.action ?? null,
      };
    },
    op_log: () => ctx.log,
    graph_rows: ({ start, count }) => ctx.rows.slice(start, start + count),
    graph_find: ({ query, inFiles }) =>
      inFiles
        ? query.trim().length > 2 && "engine.cs".includes(query.trim().toLowerCase())
          ? [3, 5]
          : []
        : ctx.rows.flatMap((r, i) => (!r.wip && `${r.subject} ${r.author}`.toLowerCase().includes(query.toLowerCase()) ? [i] : [])),
    graph_row_of: ({ commit }) => {
      const i = ctx.rows.findIndex((r) => r.id === commit);
      return i < 0 ? null : i;
    },
    repo_refs_extras: () => ({
      unity: {
        isUnity: true,
        projectRoot: ctx.opened().root,
        editorOpen: false,
        editorVersion: "6000.0.12f1",
        smartMergeConfigured: false,
        smartMergeToolPath: "C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe",
        detectedEditors: ["C:/Program Files/Unity/Hub/Editor/6000.0.12f1/Editor/Data/Tools/UnityYAMLMerge.exe"],
      },
      unityError: null,
      branches: {
        local: [
          { name: ctx.merge ? "conflict/ours" : "master", current: true, upstream: "origin/master", ahead: 1, behind: 0 },
          { name: "conflict/theirs", current: false, upstream: null, ahead: 0, behind: 0 },
          { name: "feature/stack", current: false, upstream: "origin/feature/stack", ahead: 3, behind: 0 },
          { name: "hotfix/buoyancy", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/master", "origin/feature/stack"] }],
        fetched: ctx.now - 720,
      },
      branchError: null,
      stashes: ctx.stashed
        ? [{ index: 0, id: "5".repeat(40), shortId: "5555555", message: "before switching to hotfix/buoyancy", branch: "master", time: ctx.now, parentId: ctx.rows[2].id, leftFor: "hotfix/buoyancy" }]
        : [],
      stashError: null,
      lfs: {
        installed: true,
        version: "git-lfs/3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      },
      lfsError: null,
      tags: [...ctx.mockTags],
      tagsError: null,
      stacks: [
        {
          root: "master",
          levels: [
            {
              branch: "feature/camera-rig",
              base: "master",
              commits: 1,
              current: false,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/master...feature/camera-rig?expand=1",
            },
            {
              branch: "feature/stack",
              base: "feature/camera-rig",
              commits: 2,
              current: false,
              needsRestack: true,
              prUrl: "https://github.com/Max/boat/compare/feature/camera-rig...feature/stack?expand=1",
            },
          ],
        },
      ],
      stacksError: null,
      worktrees: [
        {
          path: "C:/Users/Max/Documents/Projects/boat-agent",
          branch: "agent/steering",
          head: "95e25c8000000000000000000000000000000000",
          dirtyCount: 2,
          isMain: false,
        },
      ],
      worktreesError: null,
    }),
    repo_status_extras: ({ includeStats }) => ({
      changeStats: includeStats === false ? null : mockChangeStats(ctx.status.entries),
      changeStatsError: null,
      proposals: { proposals: ctx.mockProposals.map((p) => ({ ...p, comments: [...p.comments] })), unreadable: ctx.mockUnreadable },
      proposalsError: null,
    }),
    branch_times: () => ({
      "refs/heads/conflict/theirs": ctx.now - 9000,
      "refs/heads/feature/stack": ctx.now - 4 * 86400,
      "refs/heads/hotfix/buoyancy": ctx.now - 40 * 86400,
    }),
    file_diff: ({ target, path }) => {
      if (target.kind === "worktree") {
        return {
          path,
          binary: path.endsWith(".png"),
          hunks: [
            {
              oldStart: 3,
              oldLines: 4,
              newStart: 3,
              newLines: 5,
              lines: [
                { kind: "context", old: 3, new: 3, text: "using Unity.Collections;" },
                { kind: "context", old: 4, new: 4, text: "using Unity.Mathematics;" },
                { kind: "removed", old: 5, new: null, text: "using WaterSystem.Legacy;" },
                { kind: "added", old: null, new: 5, text: "using WaterSystem;" },
                { kind: "added", old: null, new: 6, text: "// engine uses power curve" },
                { kind: "context", old: 6, new: 7, text: "" },
              ],
            },
          ],
        };
      }
      if (target.kind === "commit") {
        return {
          path,
          binary: false,
          hunks: [
            {
              oldStart: 117,
              oldLines: 2,
              newStart: 117,
              newLines: 2,
              lines: [
                { kind: "context", old: 117, new: 117, text: "  m_GameObject: {fileID: 2671655050577180351}" },
                { kind: "removed", old: 118, new: null, text: "  m_LocalPosition: {x: 4.409273, y: 38.868496, z: 72.38463}" },
                { kind: "added", old: null, new: 118, text: "  m_LocalPosition: {x: 5.0, y: 38.868496, z: 72.38463}" },
              ],
            },
          ],
        };
      }
      if (target.kind === "stash") {
        return { path, binary: false, hunks: [] };
      }
      if (target.kind === "proposal") {
        return {
          path,
          binary: false,
          hunks: [
            {
              oldStart: 12,
              oldLines: 4,
              newStart: 12,
              newLines: 5,
              lines: [
                { kind: "context", old: 12, new: 12, text: "    float rudder = Input.GetAxis(\"Horizontal\");" },
                { kind: "removed", old: 13, new: null, text: "    float damping = 0.8f;" },
                { kind: "added", old: null, new: 13, text: "    float damping = 1.4f;" },
                { kind: "added", old: null, new: 14, text: "    rudder *= Mathf.Clamp01(1f - speed * 0.02f);" },
                { kind: "context", old: 14, new: 15, text: "    ApplySteer(rudder, damping);" },
              ],
            },
          ],
        };
      }
      return {
        path,
        binary: false,
        hunks: [
          {
            oldStart: 10,
            oldLines: 2,
            newStart: 10,
            newLines: 2,
            lines: [
              { kind: "context", old: 10, new: 10, text: "    public float thrust = 4f;" },
              { kind: "removed", old: 11, new: null, text: "    public float drag = 0.2f;" },
              { kind: "added", old: null, new: 11, text: "    public float drag = 0.35f;" },
            ],
          },
        ],
      };
    },
    commit_detail: ({ commit }) => ({
      id: commit,
      shortId: commit.slice(0, 7),
      subject: ctx.rows.find((r) => r.id === commit)?.subject ?? "",
      body: "Moves the rig up so the camera clears the pier.",
      author: { name: "Max", email: "max@example.invalid", time: ctx.now - 120 },
      committer: { name: "Max", email: "max@example.invalid", time: ctx.now - 120 },
      parents: ["a1b2c3d".padEnd(40, "0")],
      files: ctx.commitFiles,
    }),
    diff_stats: ({ target }) => {
      if (target.kind === "commit") {
        return ctx.commitStats();
      }
      if (target.kind === "stash") {
        return [];
      }
      return [
        { path: "Assets/Prefabs/ReplayCameras.prefab", added: 42, removed: 18, binary: false, eolOnly: false },
        { path: "Assets/Scripts/Camera/ClearShot.cs", added: 64, removed: 0, binary: false, eolOnly: false },
        { path: "Assets/Scripts/Boat/Engine.cs", added: 7, removed: 3, binary: false, eolOnly: false },
        { path: "Assets/Scripts/Boat/Buoyancy.cs", added: 0, removed: 71, binary: false, eolOnly: false },
        { path: "Assets/scenes/_levels/level_Island.unity", added: 18, removed: 0, binary: false, eolOnly: false },
      ];
    },
    worktree_mutate: ({ action }) => {
      if (action.kind === "stage") {
        ctx.moveSide(action.paths, true);
      } else if (action.kind === "unstage") {
        ctx.moveSide(action.paths, false);
      }
      return ctx.opened();
    },
    commit: ({ undoCommits }) => {
      if (!undoCommits) {
        const { id: commit, shortId, subject, author } = ctx.rows[5];
        const reversions = [{ commit, shortId, subject, author, paths: ["Assets/Scripts/Boat/Engine.cs"] }];
        throw new Failure(`this commit would undo ${shortId} "${subject}" by ${author}`, "undoesCommits", { reversions });
      }
      return ctx.opened();
    },
    branch_op: ({ op }) => {
      if (op.kind === "checkout" && op.branch === "hotfix/buoyancy") {
        throw new Failure("error: Your local changes to the following files would be overwritten by checkout:\n\tAssets/Scripts/Boat/Engine.cs\nAborting", "editsInTheWay", {
          files: ["Assets/Scripts/Boat/Engine.cs"],
        });
      }
      if (op.kind === "stashAndCheckout") {
        ctx.stashed = true;
      }
      if (op.kind === "restack") {
        ctx.graphVersion += 1;
      }
      return ctx.opened();
    },
    revert_op: ({ target }) => ({ opened: ctx.opened(), action: target.kind === "to" ? ctx.log[1].action : ctx.log[0].action }),
    restore_files: () => ctx.opened(),
    fetch: () => ctx.jobs.run("fetch", "Fetch", ["Fetch", "Update view"], [], ctx.opened),
    cancel_task: () => true,
    jobs_list: ctx.jobs.list,
    job_detail: ctx.jobs.detail,
    cancel_job: ctx.jobs.cancel,
    jobs_dismiss: ({ ids }) => ctx.jobs.dismiss(ids ? { ids } : {}),
    pull: () =>
      ctx.jobs.run(
        "pull",
        "Pull origin/master",
        ["Fetch", "LFS files", "Update files", "Update view"],
        ["Assets/Art/Boat/hull_albedo.png", "Assets/Art/Boat/hull_normal.png", "Assets/Art/Sky/clouds.psd", "Assets/Models/boat.fbx"],
        () => ({ opened: ctx.opened(), outcome: { kind: "fastForwarded" as const }, lfs: null }),
      ),
    push_info: () => ({
      branch: "master",
      remote: "origin",
      remoteBranch: "master",
      upstream: "origin/master",
      upstreamId: "d".repeat(40),
      ahead: 1,
      behind: 0,
      needsForce: false,
      commits: [{ shortId: "95e25c8", subject: "Raise ClearShot camera rig" }],
      remotes: ["origin"],
      prUrl: "https://github.com/Max/boat/pull/new/master",
    }),
    push: () => ctx.jobs.run("push", "Push master", ["Push", "Update view"], [], () => ({ opened: ctx.opened(), stillLocked: [] })),
    checkout_options: ({ commit }) => [
      { kind: "switch", branch: "main" },
      { kind: "detach", commit },
    ],
    head_commit_message: () => ({ id: "95e25c8".padEnd(40, "0"), message: "Raise ClearShot camera rig" }),
    staged_reversions: () => [
      {
        commit: ctx.rows[5].id,
        shortId: ctx.rows[5].shortId,
        subject: ctx.rows[5].subject,
        author: ctx.rows[5].author,
        paths: ["Assets/Scripts/Boat/Engine.cs"],
      },
    ],
    head_distance: ({ commit }) => {
      const at = ctx.rows.findIndex((r) => r.id === commit);
      return ctx.rows[at]?.layout.node === 1 ? { ahead: 2, behind: 3 } : { ahead: at - 2, behind: 0 };
    },
    reset: () => ctx.opened(),
    fast_forward: () => ctx.opened(),
    stash_detail: () => ({
      id: "0".repeat(40),
      shortId: "0000000",
      subject: "WIP on master",
      body: "",
      author: { name: "Max", email: "max@example.invalid", time: ctx.now - 300 },
      committer: { name: "Max", email: "max@example.invalid", time: ctx.now - 300 },
      parents: [],
      files: [],
    }),
    stash_op: () => ctx.opened(),
    ignore_path: () => ctx.opened(),
    unity_meta_issues: () => [],
    unity_check_open_assets: () => false,
    unity_repo_setup: ({ apply }) => ({
      isUnity: true,
      hasGitignore: true,
      gitignoreMissing: [],
      hasGitattributes: true,
      gitattributesMissing: apply ? [] : ["*.png filter=lfs diff=lfs merge=lfs -text"],
      forceTextOk: true,
      serializationMode: 2,
    }),
    lfs_set_lock: () => null,
    lfs_locks_in_push: () => MOCK_LOCKS,
    lfs_fetch_object: () => true,
    tag_op: ({ op }) => {
      if (op.kind === "create") {
        const hex = (op.target ?? "c000000000000000000000000000000000000000").padEnd(40, "0");
        ctx.mockTags = [
          {
            name: op.name,
            target: hex,
            shortTarget: hex.slice(0, 7),
            annotated: Boolean(op.message?.trim()),
            message: op.message?.trim() || null,
            time: Math.floor(Date.now() / 1000),
          },
          ...ctx.mockTags.filter((t) => t.name !== op.name),
        ];
      } else {
        ctx.mockTags = ctx.mockTags.filter((t) => t.name !== op.name);
      }
      ctx.graphVersion += 1;
      return ctx.opened();
    },
    remote_tag_op: () => null,
    file_history: ({ path }) => [
      { id: "c000000000000000000000000000000000000000", shortId: "c000000", subject: `Refine ${path}`, author: "Max", time: ctx.now - 3600 * 4, change: "modified", path },
      { id: "b000000000000000000000000000000000000000", shortId: "b000000", subject: `Add ${path}`, author: "Max", time: ctx.now - 3600 * 48, change: "added", path },
    ],
    blame_file: ({ path }) => [
      { lineNo: 1, commit: "b000000000000000000000000000000000000000", shortCommit: "b000000", author: "Max", time: ctx.now - 3600 * 48, summary: `Add ${path}`, text: "using UnityEngine;" },
      { lineNo: 2, commit: "b000000000000000000000000000000000000000", shortCommit: "b000000", author: "Max", time: ctx.now - 3600 * 48, summary: `Add ${path}`, text: "" },
      { lineNo: 3, commit: "c000000000000000000000000000000000000000", shortCommit: "c000000", author: "Max", time: ctx.now - 3600 * 4, summary: `Refine ${path}`, text: "public sealed class BoatController : MonoBehaviour {}" },
    ],
    op_log_maintenance: () => ({
      entryCount: ctx.log.length,
      totalBytes: ctx.log.length * 512,
      prunableCount: 0,
      reclaimableBytes: 0,
    }),
    outside_reflog: () => [
      { id: "c000000000000000000000000000000000000000", shortId: "c000000", selector: "HEAD@{0}", action: "commit: Polish physics dampening", time: ctx.now - 1800 },
    ],
    has_commit_graph: () => ctx.commitGraphBuilt,
    write_commit_graph: () => {
      ctx.commitGraphBuilt = true;
      return null;
    },
    proposal_op: ({ op }) => {
      if (op.kind === "remove") {
        ctx.mockUnreadable = ctx.mockUnreadable.filter((u) => u.id !== op.proposalId);
        return ctx.opened();
      }
      if (op.kind === "approve") {
        if (!op.commit) {
          ctx.moveSide(op.selectedPaths, true);
        }
        ctx.mockProposals = ctx.mockProposals.map((p) =>
          p.id === op.proposalId ? { ...p, status: "approved", staged: !op.commit, updatedAt: ctx.now } : p,
        );
        ctx.graphVersion += 1;
        return ctx.opened();
      }
      ctx.mockProposals = ctx.mockProposals.map((p) => (op.proposalIds.includes(p.id) ? { ...p, status: "rejected", updatedAt: ctx.now } : p));
      ctx.graphVersion += 1;
      return ctx.opened();
    },
    proposal_request_changes: ({ proposalId, comment, path }) => {
      let updated: ProposalSummary | null = null;
      ctx.mockProposals = ctx.mockProposals.map((p) => {
        if (p.id !== proposalId) {
          return p;
        }
        updated = {
          ...p,
          status: "changesRequested",
          updatedAt: ctx.now,
          comments: [...p.comments, { id: `c-${p.comments.length + 1}`, author: "Max", text: comment, path: path ?? null, time: ctx.now }],
        };
        return updated;
      });
      if (!updated) {
        throw `Unknown proposal ${proposalId}`;
      }
      return updated;
    },
    pr_url: ({ branch }) => `https://github.com/Max/boat/pull/new/${branch}`,
    stale_origin_commits: () => ["4592a21000000000000000000000000000000000"],
    refresh_index: () => ctx.opened(),
    propose_from_worktree: ({ worktreePath, message, why, agent }) => {
      const created: ProposalSummary = {
        id: `p-wt-${ctx.mockProposals.length + 1}`,
        commitId: "e".repeat(40),
        shortCommit: "eeeeeee",
        baseId: "95e25c8000000000000000000000000000000000",
        message,
        why: why ?? `Imported from ${worktreePath}`,
        agent: agent ?? "worktree",
        status: "pending",
        createdAt: ctx.now,
        updatedAt: ctx.now,
        files: ["Assets/Scripts/Boat/Steering.cs"],
        riskFlags: [],
        comments: [],
        headMoved: false,
        staged: false,
      };
      ctx.mockProposals = [created, ...ctx.mockProposals];
      ctx.graphVersion += 1;
      return created;
    },
    compare: ({ a, b, mode }) => {
      const merged = b.kind === "rev" && b.rev === "hotfix/buoyancy" && mode === "brings";
      const files = merged
        ? []
        : [
            { path: "Assets/Prefabs/ReplayCameras.prefab", change: "modified" as const },
            { path: "Assets/Scripts/Camera/ClearShot.cs", change: "added" as const },
            { path: "Assets/Scripts/Boat/Engine.cs", change: "modified" as const },
            { path: "Assets/Scripts/Boat/Buoyancy.cs", change: "deleted" as const },
            { path: "Assets/Art/Trees/Maps/TreeBillBoards_albedo.png", change: "modified" as const },
            { path: "Assets/scenes/_levels/level_Island.unity", change: "modified" as const },
            ...(mode === "snapshot" ? [{ path: "ProjectSettings/TagManager.asset", change: "modified" as const }] : []),
          ];
      const commit = (i: number, subject: string, author: string) => ({
        id: `${i}`.padStart(40, "c"),
        shortId: `${i}`.padStart(7, "c"),
        subject,
        author,
        time: ctx.now - i * 3600,
      });
      return {
        a: "a".repeat(40),
        b: "b".repeat(40),
        base: "c".repeat(40),
        mode: a.kind === "worktree" ? "snapshot" : mode,
        from: mode === "brings" ? "c".repeat(40) : "a".repeat(40),
        onlyA: { count: 1, commits: [commit(9, "Tune foam shader falloff", "Lea")] },
        onlyB: merged
          ? { count: 0, commits: [] }
          : {
              count: 3,
              commits: [
                commit(1, "Raise ClearShot camera rig", "Max"),
                commit(2, "Move blimp camera right", "Lea"),
                commit(3, "WIP engine thrust tweak", "Max"),
              ],
            },
        files,
      };
    },
    take_version: () => ctx.opened(),
    overlap_main_check: ({ set }) => set ?? true,
    lfs_partial_plan: ({ state }) => ctx.lfsPlan(state ? normPartial(state) : (ctx.mockLfsState ?? MOCK_LFS_BUILD)),
    lfs_partial_apply: async ({ state }) => {
      await sleep(600);
      const next = state ? normPartial(state) : null;
      ctx.mockLfsState = next;
      const plan = ctx.lfsPlan(next ?? MOCK_LFS_BUILD);
      ctx.mockLfsDisk = new Set(plan.files.filter((f) => !next || f.part !== "cloud").map((f) => f.path));
      return ctx.lfsPlan(next ?? MOCK_LFS_BUILD);
    },
    lfs_partial_update: ({ state, limit }) => updateLfs(state, limit ?? null),
    lfs_follow_scene: ({ scene }) => updateLfs(withScene(ctx.mockLfsState ?? MOCK_LFS_BUILD, scene, true), null),
    lfs_partial_save_seen: ({ seen }) => {
      if (ctx.mockLfsState) {
        const next = [...ctx.mockLfsState.seen];
        for (const p of seen) {
          if (!next.includes(p)) {
            next.push(p);
          }
        }
        ctx.mockLfsState = { ...ctx.mockLfsState, seen: next };
      }
      return null;
    },
  } satisfies MockHandlers;
}
