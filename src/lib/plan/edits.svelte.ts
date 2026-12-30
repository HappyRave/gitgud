import {
  commitDetail,
  historyPlan,
  planPreviewEnd,
  quickEdit,
  rewordTip,
  runPlan,
  type Branch,
  type HistoryPlan,
  type PlanAction,
  type PlanPrediction,
  type Row,
} from "$lib/api";
import { failure } from "$lib/failure";
import type { RepoSession } from "$lib/repo/session.svelte";
import { describe, steps, type PlanResult, type PlanRow } from "./plan";

export interface EditHooks {
  /** The checked-out branch, for the Done panel after a quick edit. */
  currentBranch: () => Branch | null;
  /** Closes whatever the inspector shows, for the plan to take its place. */
  closeDetail: () => void;
  focusGraph: () => void;
}

export type RowEdit = "reword" | "fixup" | "drop" | "plan";

/** The row is the checked-out branch's tip. */
export const isTip = (row: Row) => row.labels.some((l) => l.kind === "branch" && l.current);

/** Why `edit` can't rewrite `row`, `null` when it can. The tip is reworded in place, wherever it stands. */
export function cantEdit(row: Row, edit: RowEdit): string | null {
  if (edit === "reword" && isTip(row)) {
    return null;
  }
  const intoParent = edit === "fixup" && row.place === "straight";
  switch (intoParent ? row.parentPlace : row.place) {
    case "first":
      return intoParent ? "its parent is the first commit" : "first commit";
    case "behindMerge":
      return "a merge is in the way";
    case "elsewhere":
      return "not on the current branch";
    default:
      return null;
  }
}

const EDIT_VERB: Record<RowEdit, string> = { reword: "reword", fixup: "fix up", drop: "drop", plan: "edit history from" };

/**
 * History edits of a repo tab (R2-A): the plan being edited and its graph preview, the Done panel
 * after a rewrite, and the single-commit quick edits (inline reword of the tip, fixup, drop).
 */
export class HistoryEdits {
  planning = $state.raw<{ plan: HistoryPlan; preset?: { id: string; action: PlanAction } } | null>(null);
  /** The plan's ghost rows in the graph; `version` bumps on every change. */
  preview = $state.raw<{ rows: number; version: number } | null>(null);
  done = $state.raw<PlanResult | null>(null);
  /** Id of the tip commit being reworded inline. */
  renaming = $state<string | null>(null);
  #session: RepoSession;
  #hooks: EditHooks;
  #openSeq = 0;

  constructor(session: RepoSession, hooks: EditHooks) {
    this.#session = session;
    this.#hooks = hooks;
  }

  async open(from: string, preset?: { id: string; action: PlanAction }) {
    const s = this.#session;
    if (!s.opened || s.busy) {
      return;
    }
    const id = s.opened.id;
    const mine = ++this.#openSeq;
    s.error = null;
    try {
      const plan = await s.activity("Building history plan…", () => historyPlan(id, from));
      if (mine !== this.#openSeq || !s.current(id)) {
        return;
      }
      this.#hooks.closeDetail();
      this.done = null;
      this.planning = { plan, preset };
    } catch (err) {
      if (mine === this.#openSeq && s.current(id)) {
        s.error = failure(err);
      }
    }
  }

  close() {
    this.#openSeq += 1;
    const s = this.#session;
    if (this.planning && s.opened) {
      // The ghost graph is a second copy of the history in Rust.
      planPreviewEnd(s.opened.id).catch(s.reportError);
    }
    this.planning = null;
    this.preview = null;
    this.#hooks.focusGraph();
  }

  showPreview(rows: number) {
    this.preview = { rows, version: (this.preview?.version ?? 0) + 1 };
  }

  async start(run: { onto: string; rows: PlanRow[]; updateRefs: boolean; prediction: PlanPrediction | null }) {
    if (!this.planning) {
      return;
    }
    const s = this.#session;
    const plan = this.planning.plan;
    const ok = await s.write((id) => runPlan(id, run.onto, plan.base, steps(run.rows), run.updateRefs), undefined, "Rewriting history…");
    if (!ok) {
      return;
    }
    this.planning = null;
    this.preview = null;
    if (!s.rebasing) {
      this.done = {
        branch: plan.branch,
        time: Math.floor(Date.now() / 1000),
        before: run.rows.length,
        after: run.prediction?.after ?? run.rows.filter((r) => r.action !== "drop" && r.action !== "squash" && r.action !== "fixup").length,
        changed: run.prediction?.changed ?? null,
        summary: describe(run.rows),
        pushed: plan.pushed,
      };
      s.notice = `Rebased ${plan.branch} · Ctrl+Z undoes it`;
    }
  }

  /** Why `edit` can't run on `row` now, `null` when it can. */
  blocked(row: Row, edit: RowEdit): string | null {
    const s = this.#session;
    return s.stopped ?? (s.status?.head.kind === "detached" ? "no branch checked out" : cantEdit(row, edit));
  }

  /** A history edit on `row` from the graph (keys R / F / D / Shift+E, or its menu). */
  async edit(row: Row, edit: RowEdit) {
    if (this.#session.busy || this.planning) {
      return;
    }
    const why = this.blocked(row, edit);
    if (why) {
      this.#session.notice = `Can't ${EDIT_VERB[edit]} ${row.shortId}: ${why}`;
      return;
    }
    if (edit === "plan") {
      await this.open(row.id);
    } else if (edit === "reword") {
      if (isTip(row)) {
        this.renaming = row.id;
      } else {
        await this.open(row.id, { id: row.id, action: "reword" });
      }
    } else {
      const done = edit === "fixup" ? `Folded "${row.subject}" into its parent` : `Dropped "${row.subject}"`;
      const branch = this.#hooks.currentBranch();
      const ok = await this.#session.write(
        (id) => quickEdit(id, row.id, edit),
        `${done} · Ctrl+Z undoes it`,
        edit === "fixup" ? `Folding "${row.subject}" into its parent…` : `Dropping "${row.subject}"…`,
      );
      if (ok && !this.#session.rebasing) {
        this.#quickDone(branch, edit === "drop" ? 0 : 1, edit === "drop" ? 1 : 2, done);
      } else if (ok && this.#session.rebasing) {
        this.#session.notice = `${done} stopped on a conflict · resolve it to finish`;
      }
    }
  }

  /** The inline rename of the tip ended: `subject` is the new one, `null` cancelled. */
  async rename(subject: string | null) {
    const s = this.#session;
    const target = this.renaming;
    this.renaming = null;
    if (!target || subject === null || !s.opened) {
      return;
    }
    if (!subject.trim()) {
      s.error = failure("A commit needs a subject");
      this.#hooks.focusGraph();
      return;
    }
    const repoId = s.opened.id;
    try {
      const detail = await commitDetail(repoId, target);
      if (!s.current(repoId)) {
        return;
      }
      if (detail.subject === subject) {
        this.#hooks.focusGraph();
        return;
      }
      const branch = this.#hooks.currentBranch();
      if (await s.write((id) => rewordTip(id, target, subject), "Reworded · Ctrl+Z undoes it", "Rewording…")) {
        this.#quickDone(branch, 1, 1, `Reworded "${detail.subject}" → "${subject}"`);
      }
    } catch (err) {
      if (s.current(repoId)) {
        s.error = failure(err);
      }
    }
    this.#hooks.focusGraph();
  }

  /** A quick edit of a pushed branch: the Done panel, for its force-push. */
  #quickDone(branch: Branch | null, after: number, before: number, summary: string) {
    if (!branch?.upstream) {
      return;
    }
    this.done = {
      branch: branch.name,
      time: Math.floor(Date.now() / 1000),
      before,
      after,
      changed: null,
      summary,
      pushed: branch.upstream,
    };
  }
}
