import { listen } from "@tauri-apps/api/event";
import { call, type Progress } from "./client";

export type JobKind = "fetch" | "pull" | "push" | "lfs" | "clone" | "write" | "maintenance" | "update";
export type JobState = "queued" | "running" | "done" | "failed" | "cancelled";
export type StepState = "pending" | "running" | "done" | "failed" | "skipped";

export interface JobStep {
  name: string;
  state: StepState;
  /** How long it ran, once it ended. */
  ms: number | null;
}

/** A job as the strip and the drawer's list show it (core's `jobs::Job`). */
export interface Job {
  id: number;
  repo: number | null;
  root: string | null;
  kind: JobKind;
  title: string;
  background: boolean;
  cancellable: boolean;
  state: JobState;
  /** Why a queued job waits: "after Pull origin/main", "waiting for a slot". */
  waiting: string | null;
  steps: JobStep[];
  progress: Progress | null;
  /** The failure, or why it was skipped. */
  error: string | null;
  /** Unix milliseconds. */
  queuedAt: number;
  startedAt: number | null;
  endedAt: number | null;
}

export interface JobLogLine {
  at: number;
  kind: "command" | "out" | "error";
  text: string;
}

export interface JobFile {
  path: string;
  done: number;
  total: number;
}

export interface JobDetail {
  job: Job;
  files: JobFile[];
  log: JobLogLine[];
  logDropped: number;
}

export interface JobCommands {
  jobs_list: { args: Record<string, never>; result: Job[] };
  job_detail: { args: { id: number }; result: JobDetail | null };
  cancel_job: { args: { id: number }; result: boolean };
  jobs_dismiss: { args: { ids?: number[] }; result: null };
}

export const jobsList = () => call("jobs_list", {});
export const jobDetail = (id: number) => call("job_detail", { id });
export const cancelJob = (id: number) => call("cancel_job", { id });
/** Forgets ended jobs `ids`, or every ended job. */
export const dismissJobs = (ids?: number[]) => call("jobs_dismiss", ids ? { ids } : {});

/** Calls `handler` with a job each time one is added or changes. Resolves to an unsubscribe. */
export const onJob = (handler: (job: Job) => void) => listen<Job>("job", (e) => handler(e.payload));
/** Calls `handler` with the ended jobs the backend stopped keeping (`job_history::keep`). */
export const onJobsDropped = (handler: (ids: number[]) => void) => listen<number[]>("jobs-dropped", (e) => handler(e.payload));
