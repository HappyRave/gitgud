import type { Job } from "$lib/api";
import { repoName } from "$lib/text";
import { rootKey } from "./traffic";
import type { Span } from "./series";

/** A background job shorter than this leaves no mark. */
export const BACKGROUND_MS = 2000;
/** A job shorter than the time between two samples still answers for the one after it. */
const REACH_MS = 2000;

/** What gitgud was doing, under the charts. */
export interface Mark extends Span {
  id: number;
  name: string;
  /** A CSS colour. */
  color: string;
  live: boolean;
}

const COLOR: Record<Job["kind"], string> = {
  fetch: "var(--c-blue)",
  pull: "var(--c-blue)",
  lfs: "var(--c-blue)",
  clone: "var(--c-blue)",
  update: "var(--c-blue)",
  push: "var(--c-pink)",
  write: "var(--l2)",
  maintenance: "var(--l2)",
};

/** The jobs that ran during `span`, oldest first. Those of a repo other than `root` say which. */
export function marksOf(jobs: Job[], span: Span, root: string | null): Mark[] {
  const marks: Mark[] = [];
  for (const job of jobs) {
    if (job.startedAt === null) {
      continue;
    }
    const live = job.endedAt === null;
    const to = job.endedAt ?? span.to;
    if (to < span.from || job.startedAt > span.to || (job.background && to - job.startedAt < BACKGROUND_MS)) {
      continue;
    }
    const elsewhere = job.root !== null && (root === null || rootKey(job.root) !== rootKey(root));
    marks.push({
      id: job.id,
      name: elsewhere ? `${job.title} · ${repoName(job.root!)}` : job.title,
      color: COLOR[job.kind],
      from: job.startedAt,
      to,
      live,
    });
  }
  return marks.sort((a, b) => a.from - b.from);
}

/** The mark at `at`, the last one started when several ran. */
export function markAt(marks: Mark[], at: number): Mark | null {
  return marks.findLast((m) => m.from <= at && at <= m.to + REACH_MS) ?? null;
}
