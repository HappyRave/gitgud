import { cancelJob, dismissJobs, jobDetail, jobsList, notify, onJob, type Job, type JobDetail } from "$lib/api";
import { isLive, isPinned, jobLine, ordered } from "$lib/jobs/strip";
import { repoName } from "$lib/text";

/** The backend's keep rule (`job_history::keep`): pinned failures, then the newest of each kind within a week. */
export const KEEP_MS = 7 * 24 * 60 * 60 * 1000;
export const KEEP_USER = 200;
export const KEEP_BACKGROUND = 50;
/** How often the open drawer re-reads a running job's files and log. */
export const DETAIL_EVERY_MS = 500;

/** Which ended jobs (newest first) stay, as the backend keeps them. */
export function keep(ended: Job[], now: number): boolean[] {
  let user = 0;
  let background = 0;
  return ended.map((job) => {
    if (isPinned(job)) {
      return true;
    }
    if (job.endedAt === null || now - job.endedAt > KEEP_MS) {
      return false;
    }
    return job.background ? ++background <= KEEP_BACKGROUND : ++user <= KEEP_USER;
  });
}

/** Every job gitgud runs, kept current from the backend's `job` events; the drawer's state. */
export class JobCenter {
  #byId = $state(new Map<number, Job>());
  jobs = $derived(ordered(this.#byId.values()));
  live = $derived(this.jobs.filter(isLive));
  /** The drawer (Ctrl+J). */
  open = $state(false);
  selected = $state<number | null>(null);

  /** Listens for jobs and loads the ones already there. Resolves to an unsubscribe. */
  async follow(): Promise<() => void> {
    const unlisten = await onJob((job) => this.upsert(job));
    try {
      for (const job of await jobsList()) {
        if (!this.#byId.has(job.id)) {
          this.upsert(job);
        }
      }
    } catch (err) {
      console.error("gitgud: cannot list jobs", err);
    }
    return unlisten;
  }

  upsert(job: Job) {
    const before = this.#byId.get(job.id);
    const next = new Map(this.#byId);
    next.set(job.id, job);
    if (!isLive(job)) {
      const ended = ordered([...next.values()].filter((j) => !isLive(j)));
      const kept = keep(ended, Date.now());
      ended.forEach((j, i) => kept[i] || next.delete(j.id));
    }
    this.#byId = next;
    if (this.open && this.get(this.selected) === undefined) {
      this.selected = job.id;
    }
    // Seen live first: a failure loaded from the history isn't news.
    if (isPinned(job) && before && isLive(before)) {
      this.#failed(job);
    }
  }

  /** A failure of yours while you look elsewhere: a Windows notification. */
  #failed(job: Job) {
    if (document.hasFocus()) {
      return;
    }
    const title = job.root ? `gitgud · ${repoName(job.root)}` : "gitgud";
    notify(title, jobLine(job)).catch((err) => console.error("job notification:", err));
  }

  get(id: number | null): Job | undefined {
    return id === null ? undefined : this.#byId.get(id);
  }

  toggle(open = !this.open) {
    this.open = open;
    if (open && this.get(this.selected) === undefined) {
      this.selected = this.jobs[0]?.id ?? null;
    }
  }

  /** Opens the drawer on job `id`. */
  show(id: number) {
    this.selected = id;
    this.open = true;
  }

  cancel(id: number): Promise<boolean> {
    return cancelJob(id);
  }

  /** Forgets ended jobs `ids`, or every ended one. */
  async dismiss(ids?: number[]) {
    await dismissJobs(ids);
    const next = new Map(this.#byId);
    for (const job of this.#byId.values()) {
      if (!isLive(job) && (ids === undefined || ids.includes(job.id))) {
        next.delete(job.id);
      }
    }
    this.#byId = next;
    if (this.get(this.selected) === undefined) {
      this.selected = this.jobs[0]?.id ?? null;
    }
  }

  detail(id: number): Promise<JobDetail | null> {
    return jobDetail(id);
  }
}

export const jobCenter = new JobCenter();
