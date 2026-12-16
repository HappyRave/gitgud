import { emit } from "@tauri-apps/api/event";
import type { Job, JobDetail, JobFile, JobKind, JobLogLine } from "$lib/api";
import { Failure } from "$lib/failure";

const ROOT = "C:/work/boat";
const TICK_MS = 120;

interface Run {
  job: Job;
  files: JobFile[];
  log: JobLogLine[];
  cancelled: boolean;
}

/** The browser mock's job list: runs fake fetches, pulls and pushes as the backend would show them. */
export class MockJobs {
  #runs = new Map<number, Run>();
  #next = 1;
  #tail: Promise<unknown> = Promise.resolve();

  constructor() {
    const ago = (s: number) => Date.now() - s * 1000;
    this.#seed({ kind: "fetch", title: "Auto fetch", background: true, state: "done", startedAt: ago(130), endedAt: ago(128) });
    this.#seed({
      kind: "push",
      title: "Push master",
      state: "failed",
      error: "! [rejected] master -> master (fetch first)\nhint: Updates were rejected because the remote contains work that you do not have locally.",
      startedAt: ago(70),
      endedAt: ago(66),
    });
    this.#seed({ kind: "write", title: "Commit", state: "done", startedAt: ago(40), endedAt: ago(40) + 180 });
  }

  list = (): Job[] => [...this.#runs.values()].map((r) => r.job);

  detail = ({ id }: { id: number }): JobDetail | null => {
    const r = this.#runs.get(id);
    return r ? { job: r.job, files: r.files, log: r.log, logDropped: 0 } : null;
  };

  cancel = ({ id }: { id: number }): boolean => {
    const r = this.#runs.get(id);
    if (!r || !r.job.cancellable || (r.job.state !== "running" && r.job.state !== "queued")) {
      return false;
    }
    r.cancelled = true;
    return true;
  };

  dismiss = ({ ids }: { ids?: number[] }): null => {
    for (const r of [...this.#runs.values()]) {
      const ended = r.job.state !== "running" && r.job.state !== "queued";
      if (ended && (!ids || ids.includes(r.job.id))) {
        this.#runs.delete(r.job.id);
      }
    }
    return null;
  };

  /** Runs `then` as a job of `kind`, after the repo's job ahead, with fake steps, files and git output. */
  run<T>(kind: JobKind, title: string, steps: string[], files: string[], then: () => T): Promise<T> {
    const run = this.#add({ kind, title, steps: steps.map((name) => ({ name, state: "pending", ms: null })) });
    const ahead = [...this.#runs.values()].find((r) => r !== run && r.job.state === "running");
    if (ahead) {
      this.#set(run, { state: "queued", waiting: `after ${ahead.job.title}` });
    }
    const go = this.#tail.then(() => this.#play(run, steps, files)).then(then);
    this.#tail = go.catch(() => {});
    return go;
  }

  async #play(run: Run, steps: string[], files: string[]) {
    if (run.cancelled) {
      this.#set(run, { state: "cancelled", endedAt: Date.now() });
      throw new Failure("cancelled", "cancelled");
    }
    this.#set(run, { state: "running", waiting: null, startedAt: Date.now() });
    this.#log(run, "command", `git ${run.job.kind} --progress origin`);
    const perStep = 12;
    for (const [s, name] of steps.entries()) {
      const at = Date.now();
      this.#step(run, s, "running");
      for (let i = 1; i <= perStep; i++) {
        await new Promise((r) => setTimeout(r, TICK_MS));
        if (run.cancelled) {
          this.#step(run, s, "failed");
          this.#log(run, "error", "cancelled");
          this.#set(run, { state: "cancelled", endedAt: Date.now() });
          throw new Failure("cancelled", "cancelled");
        }
        const file = name.startsWith("LFS") ? files[Math.floor(((i - 1) / perStep) * files.length)] : undefined;
        if (file) {
          const f = run.files.find((x) => x.path === file) ?? { path: file, done: 0, total: 4_800_000 };
          f.done = Math.min(f.total, f.done + f.total / 3);
          if (!run.files.includes(f)) {
            run.files.push(f);
          }
          if (f.done >= f.total) {
            this.#log(run, "out", `downloaded ${run.files.length}/${files.length}  4.8 MB  ${file}`);
          }
        } else if (i % 4 === 0) {
          this.#log(run, "out", `${name === "Fetch" ? "Receiving objects" : name}: ${Math.round((i / perStep) * 100)}%`);
        }
        this.#set(run, {
          progress: {
            phase: name,
            percent: Math.round(((s + i / perStep) / steps.length) * 100),
            done: i,
            total: perStep,
            bytes: null,
            cancellable: run.job.cancellable,
          },
        });
      }
      this.#step(run, s, "done", Date.now() - at);
    }
    this.#set(run, { state: "done", progress: null, endedAt: Date.now() });
  }

  #seed(over: Partial<Job>) {
    const run = this.#add(over, false);
    for (const [i, kind] of (["command", "out", "out"] as const).entries()) {
      run.log.push({ at: run.job.startedAt ?? 0, kind, text: i === 0 ? `git ${run.job.kind}` : "Everything up-to-date" });
    }
    if (run.job.error) {
      run.log.push({ at: run.job.endedAt ?? 0, kind: "error", text: run.job.error });
    }
  }

  #add(over: Partial<Job>, announce = true): Run {
    const id = this.#next++;
    const job: Job = {
      id,
      repo: 1,
      root: ROOT,
      kind: "write",
      title: "",
      background: false,
      cancellable: over.kind !== "write",
      state: "running",
      waiting: null,
      steps: [],
      progress: null,
      error: null,
      queuedAt: Date.now(),
      startedAt: null,
      endedAt: null,
      ...over,
    };
    const run = { job, files: [], log: [], cancelled: false };
    this.#runs.set(id, run);
    if (announce) {
      void emit("job", job);
    }
    return run;
  }

  #set(run: Run, over: Partial<Job>) {
    run.job = { ...run.job, ...over };
    void emit("job", run.job);
  }

  #step(run: Run, at: number, state: Job["steps"][number]["state"], ms: number | null = null) {
    this.#set(run, { steps: run.job.steps.map((s, i) => (i === at ? { ...s, state, ms } : s)) });
  }

  #log(run: Run, kind: JobLogLine["kind"], text: string) {
    run.log.push({ at: Date.now(), kind, text });
  }
}
