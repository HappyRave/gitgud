import { listen } from "@tauri-apps/api/event";
import type { Job_Serialize } from "./bindings";
import { call } from "./client";

export type {
  Job_Serialize as Job,
  JobDetail_Serialize as JobDetail,
  JobFile,
  JobKind,
  JobState,
  JobStep_Serialize as JobStep,
  LogKind,
  LogLine as JobLogLine,
  StepState,
} from "./bindings";

export const jobsList = () => call("jobs_list", {});
export const jobDetail = (id: number) => call("job_detail", { id });
export const cancelJob = (id: number) => call("cancel_job", { id });
/** Forgets ended jobs `ids`, or every ended job. */
export const dismissJobs = (ids?: number[]) => call("jobs_dismiss", ids ? { ids } : {});

/** Calls `handler` with a job each time one is added or changes. Resolves to an unsubscribe. */
export const onJob = (handler: (job: Job_Serialize) => void) => listen<Job_Serialize>("job", (e) => handler(e.payload));
/** Calls `handler` with the ended jobs the backend stopped keeping (`job_history::keep`). */
export const onJobsDropped = (handler: (ids: number[]) => void) => listen<number[]>("jobs-dropped", (e) => handler(e.payload));
