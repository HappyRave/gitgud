import type { CommitDetail, Job, MergeRow, ModelMaterial, Opened, RepoState, Row } from "$lib/api";
import { jobCenter } from "$lib/jobs/center.svelte";
import type { ModelSide } from "$lib/model/open";

/** The two versions a viewer of an uncommitted change compares. */
export const HEAD: ModelSide = { label: "HEAD", at: { at: "head" } };
export const DISK: ModelSide = { label: "On disk", at: { at: "worktree" } };

/** What `commit_detail` answers for `row`: by Ada, with no files. */
export function commitDetail(row: Pick<Row, "id" | "shortId" | "subject">, over: Partial<CommitDetail> = {}): CommitDetail {
  const ada = { name: "Ada", email: "ada@example.com", time: 1_700_000_000 };
  const { id, shortId, subject } = row;
  return { id, shortId, subject, body: "", author: ada, committer: ada, parents: [], files: [], ...over };
}

export const mkOpened = (over: Partial<Opened> = {}): Opened => ({
  id: 1,
  root: "C:/work/repo",
  rows: 1,
  graphVersion: 0,
  graphOrder: "date",
  state: null,
  refsMoved: false,
  ...over,
});

/** A repo on `main` with nothing changed and nothing in progress. */
export const repoState = (over: Partial<RepoState> = {}): RepoState => ({
  read: 0,
  status: { root: "C:/work/repo", head: { kind: "branch", name: "main" }, entries: [] },
  statusPending: false,
  merge: null,
  rebase: null,
  sequencer: null,
  undo: null,
  undoDrift: null,
  redo: null,
  ...over,
});

export function job(over: Partial<Job> & Pick<Job, "id" | "title">): Job {
  return {
    repo: 1,
    root: "C:/work/repo",
    kind: "fetch",
    background: false,
    cancellable: true,
    state: "running",
    waiting: null,
    steps: [],
    progress: null,
    error: null,
    queuedAt: 0,
    startedAt: 0,
    endedAt: null,
    ...over,
  };
}

/** Ends the jobs still running in the app's job store, which outlives each test. */
export function endLiveJobs() {
  for (const j of jobCenter.live) {
    jobCenter.upsert({ ...j, state: "done", endedAt: 1 });
  }
}

export function mergeRow(over: Partial<MergeRow> & Pick<MergeRow, "id" | "source">): MergeRow {
  return {
    kind: "value",
    fileId: over.id.split("/")[0],
    objectPath: "Ship / Engine",
    component: "Thruster.cs",
    property: "speed",
    base: null,
    yours: null,
    theirs: null,
    yoursRaw: null,
    theirsRaw: null,
    editable: true,
    yoursDetail: [],
    theirsDetail: [],
    ...over,
  };
}

/** A plain white Standard material without textures. */
export const modelMaterial = (over: Partial<ModelMaterial> = {}): ModelMaterial => ({
  name: "Hull",
  path: null,
  shader: "Standard",
  approximated: false,
  unlit: false,
  transparent: false,
  color: [1, 1, 1, 1],
  baseMap: null,
  normalMap: null,
  baseMapKey: null,
  normalMapKey: null,
  tiling: [1, 1],
  offset: [0, 0],
  metallic: 0,
  smoothness: 0.5,
  missing: false,
  textures: [],
  baseProperty: null,
  baseCandidates: [],
  ...over,
});
