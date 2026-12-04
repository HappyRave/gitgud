import {
  closeRepo,
  openRepo,
  refreshRepo,
  repoState,
  type MergeState,
  type Opened,
  type Progress,
  type RebaseState,
  type RepoState,
  type SequencerState,
  type Status,
  type TaskOp,
} from "$lib/api";

export interface ShowHooks {
  /** Before a read is shown; the session still holds the previous state. */
  before?: (next: Opened, state: RepoState) => void;
  /** After a read is shown. */
  after?: (next: Opened, state: RepoState) => void;
}

const opLabel: Record<TaskOp, string> = { fetch: "Fetch", pull: "Pull", push: "Push", lfs: "LFS download" };

/**
 * One open repo as a tab sees it: its state reads (ordered, so an older read never overwrites a
 * newer one), the write queue, and the network task under way.
 */
export class RepoSession {
  opened = $state.raw<Opened | null>(null);
  status = $state.raw<Status | null>(null);
  merging = $state.raw<MergeState | null>(null);
  rebasing = $state.raw<RebaseState | null>(null);
  sequencer = $state.raw<SequencerState | null>(null);
  lastAction = $state<string | null>(null);
  nextRedo = $state<string | null>(null);
  /** Bumped on every status read, so what shows the repo's state reloads with it. */
  revision = $state(0);
  error = $state<string | null>(null);
  notice = $state<string | null>(null);
  loading = $state(false);
  /** The fetch, pull or push under way, with its last progress line. */
  fetching = $state<{ op: TaskOp; progress: Progress | null } | null>(null);
  /** What the queue is doing, for the status strip. */
  working = $state("Working…");
  /** What the strip shows a bar for until the graph is rebuilt, set by `awaitRebuild`. */
  rebuilding = $state<string | null>(null);
  #pending = $state(0);
  #rebuildFrom = 0;
  readonly busy = $derived(this.#pending > 0);
  readonly id = $derived(this.opened?.id ?? null);

  #hooks: ShowHooks;
  #queue: Promise<unknown> = Promise.resolve();
  #readSeq = 0;
  #shownSeq = 0;
  #refreshing = false;
  #refreshAgain = false;
  #destroyed = false;

  constructor(hooks: ShowHooks = {}) {
    this.#hooks = hooks;
  }

  /** Reads the repo's state after `next` (an open, write or refresh) and shows it. */
  async present(next: Opened): Promise<void> {
    const seq = ++this.#readSeq;
    const state = await repoState(next.id);
    if (this.#destroyed || seq < this.#shownSeq) {
      return;
    }
    this.#shownSeq = seq;
    this.#hooks.before?.(next, state);
    this.opened = next;
    this.status = state.status;
    this.merging = state.merge;
    this.rebasing = state.rebase;
    this.sequencer = state.sequencer;
    this.lastAction = state.undo;
    this.nextRedo = state.redo;
    this.revision++;
    if (next.graphVersion > this.#rebuildFrom) {
      this.rebuilding = null;
    }
    this.#hooks.after?.(next, state);
  }

  /** The backend rebuilds the graph (a new order): the strip shows `label` until a rebuilt graph is shown. */
  awaitRebuild(label: string) {
    if (!this.opened) {
      return;
    }
    this.#rebuildFrom = this.opened.graphVersion;
    this.rebuilding = label;
  }

  /** Runs `job` after every job queued before it. */
  enqueue<T>(job: () => Promise<T>, label: string): Promise<T> {
    this.#pending++;
    const run = this.#queue
      .then(() => {
        this.working = label;
        return job();
      })
      .finally(() => this.#pending--);
    this.#queue = run.catch(() => {});
    return run;
  }

  /**
   * Queues `run` on the open repo: its error goes to the banner, the notice it returns to the
   * strip. Resolves whether it succeeded.
   */
  task(label: string, run: (id: number) => Promise<string | null | void>): Promise<boolean> {
    return this.enqueue(async () => {
      if (!this.opened) {
        return false;
      }
      this.error = null;
      try {
        const done = await run(this.opened.id);
        if (done !== undefined) {
          this.notice = done;
        }
        return true;
      } catch (err) {
        this.error = String(err);
        return false;
      }
    }, label);
  }

  /** A queued write: `run` returns the repo after it, which is then shown. */
  write(run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> {
    return this.task(label, async (id) => {
      await this.present(await run(id));
      return done ?? null;
    });
  }

  /**
   * A fetch, pull or push: one at a time, outside the write queue, cancellable. `run` returns
   * the notice, or `null` when the repo changed meanwhile.
   */
  async network(op: TaskOp, run: (id: number) => Promise<string | null>): Promise<void> {
    if (!this.opened || this.fetching) {
      return;
    }
    const id = this.opened.id;
    this.fetching = { op, progress: null };
    this.error = null;
    try {
      const done = await run(id);
      if (done !== null) {
        this.notice = done;
      }
    } catch (err) {
      if (String(err) === "cancelled") {
        this.notice = `${opLabel[op]} cancelled`;
      } else {
        this.error = String(err);
      }
    } finally {
      this.fetching = null;
    }
  }

  /** Whether `id` is still the open repo, for replies that arrive later. */
  current(id: number): boolean {
    return this.opened?.id === id;
  }

  progress(id: number, op: TaskOp | null, progress: Progress) {
    if (this.fetching && this.opened?.id === id) {
      this.fetching = { op: op ?? this.fetching.op, progress };
    }
  }

  /** Something changed outside gitgud: refresh, coalescing a storm into back-to-back reads. */
  async outsideChange(id: number) {
    if (this.opened?.id !== id || this.busy) {
      return;
    }
    if (this.#refreshing) {
      this.#refreshAgain = true;
      return;
    }
    this.#refreshing = true;
    try {
      do {
        this.#refreshAgain = false;
        await this.present(await refreshRepo(id));
      } while (this.#refreshAgain);
    } catch (err) {
      this.error = String(err);
      this.rebuilding = null;
    } finally {
      this.#refreshing = false;
    }
  }

  async load(path: string, onfail?: (message: string) => void) {
    this.loading = true;
    this.error = null;
    try {
      const next = await openRepo(path);
      if (!this.#destroyed) {
        await this.present(next);
      }
      // Gone while opening: nothing shows it, so destroy() didn't close it.
      if (this.#destroyed && !this.opened) {
        closeRepo(next.id).catch((err) => console.error("close repo:", err));
      }
    } catch (err) {
      const msg = String(err);
      if (!this.opened && onfail) {
        onfail(msg);
      } else {
        this.error = msg;
      }
    } finally {
      this.loading = false;
    }
  }

  destroy() {
    this.#destroyed = true;
    if (this.opened) {
      closeRepo(this.opened.id).catch((err) => console.error("close repo:", err));
    }
  }
}
