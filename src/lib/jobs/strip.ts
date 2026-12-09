import type { Job } from "$lib/api";
import type { IconName } from "$lib/icons";
import { taskFraction, taskText } from "$lib/taskProgress";

const KIND_ICON: Record<Job["kind"], IconName> = {
  fetch: "kDown",
  pull: "pull",
  push: "push",
  lfs: "cloud",
  clone: "repo",
  write: "edit",
  maintenance: "gear",
  update: "refresh",
};

/** The icon for a job: what it does while live, how it ended after. */
export function jobIcon(job: Job): IconName {
  switch (job.state) {
    case "queued":
      return "clock";
    case "done":
      return "check";
    case "failed":
      return "warning";
    case "cancelled":
      return "remove";
    case "running":
      return KIND_ICON[job.kind];
  }
}

/** Bars the strip stacks at most. */
export const MAX_BARS = 3;

export function isLive(job: Job): boolean {
  return job.state === "queued" || job.state === "running";
}

/** A failure that stays in the strip until dismissed: yours, not a background job's. */
export function isPinned(job: Job): boolean {
  return job.state === "failed" && !job.background;
}

/** Live jobs in the order they were added, then ended ones, newest first. */
export function ordered(jobs: Iterable<Job>): Job[] {
  const all = [...jobs];
  const live = all.filter(isLive).sort((a, b) => a.id - b.id);
  const ended = all.filter((j) => !isLive(j)).sort((a, b) => (b.endedAt ?? 0) - (a.endedAt ?? 0) || b.id - a.id);
  return [...live, ...ended];
}

export interface StripView {
  /** The job the line describes. */
  lead: Job;
  /** One per running job, lead first: 0–1 filled, `null` sweeping. */
  bars: (number | null)[];
  /** Every other job the strip counts: live ones and pinned failures. */
  others: number;
  /** A pinned failure is among them (or is the lead). */
  failed: boolean;
}

/**
 * What the strip's job indicator shows, or `null` when there's nothing to show. The lead is a
 * running job of the shown repo first (yours before background ones), then any running job,
 * then a queued one, then the newest pinned failure.
 */
export function stripView(jobs: Job[], repo: number | null): StripView | null {
  const live = jobs.filter(isLive);
  const pinned = jobs.filter(isPinned).sort((a, b) => (b.endedAt ?? 0) - (a.endedAt ?? 0));
  const running = live.filter((j) => j.state === "running").sort((a, b) => b.id - a.id);
  const rank = (j: Job) => (j.repo === repo && repo !== null ? 0 : 2) + (j.background ? 1 : 0);
  const lead =
    [...running].sort((a, b) => rank(a) - rank(b))[0] ??
    live.find((j) => j.state === "queued") ??
    pinned[0];
  if (!lead) {
    return null;
  }
  const bars = [lead, ...running.filter((j) => j !== lead)]
    .filter((j) => j.state === "running")
    .slice(0, MAX_BARS)
    .map((j) => taskFraction(j.progress));
  return {
    lead,
    bars: lead.state === "failed" ? [1] : bars,
    others: live.length + pinned.length - 1,
    failed: pinned.length > 0,
  };
}

/** The line for a job: its title with what it does now. */
export function jobLine(job: Job): string {
  switch (job.state) {
    case "queued":
      return `${job.title} · ${job.waiting ?? "queued"}`;
    case "running":
      return taskText(job.title, job.progress, false);
    case "failed":
      return `${job.title} failed${job.error ? ` · ${firstLine(job.error)}` : ""}`;
    case "cancelled":
      return `${job.title} · ${job.error ?? "cancelled"}`;
    case "done":
      return job.title;
  }
}

/** "36%", or "" while the bar sweeps. */
export function percentText(job: Job): string {
  const f = job.state === "running" ? taskFraction(job.progress) : null;
  return f === null ? "" : `${Math.round(f * 100)}%`;
}

/** "0:42", "12:05", "1:02:03". */
export function clock(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}

/** "4.1 s", "820 ms", "2 min 5 s". */
export function duration(ms: number): string {
  if (ms < 1000) {
    return `${Math.round(ms)} ms`;
  }
  if (ms < 60_000) {
    return `${(ms / 1000).toFixed(1)} s`;
  }
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)} min ${s % 60} s`;
}

function firstLine(text: string): string {
  return text.split("\n").find((l) => l.trim())?.trim() ?? text;
}
