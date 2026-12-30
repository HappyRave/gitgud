import { cancelJob, dismissJobs, jobDetail, jobsList, notify, onJob, onJobsDropped, type Job, type JobDetail } from "$lib/api";
import { isLive, isPinned, jobLine, ordered } from "$lib/jobs/strip";
import { repoName } from "$lib/text";

/** How often the open drawer re-reads a running job's files and log. */
export const DETAIL_EVERY_MS = 500;

/** Every job gitgud runs, kept current from the backend's `job` events; the drawer's state. */
export class JobCenter {
  #byId = $state.raw<ReadonlyMap<number, Job>>(new Map());
  jobs = $derived(ordered(this.#byId.values()));
  live = $derived(this.jobs.filter(isLive));
  /** The drawer (Ctrl+J). */
  open = $state(false);
  selected = $state<number | null>(null);

  /** Listens for jobs and loads the ones already there. Resolves to an unsubscribe. */
  async follow(): Promise<() => void> {
    const unlistens = await Promise.all([onJob((job) => this.upsert(job)), onJobsDropped((ids) => this.forget(ids))]);
    const unlisten = () => unlistens.forEach((u) => u());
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
    this.forget(ids);
  }

  /** Drops ended jobs `ids` (every ended one when missing) the backend no longer keeps. */
  forget(ids?: number[]) {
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
