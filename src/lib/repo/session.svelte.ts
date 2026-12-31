import { Activities } from "$lib/activities.svelte";
import { forgetRevisionFilter } from "$lib/changes/state.svelte";
import { clearDraft } from "$lib/changes/commitMessages";
import { ProposedMessages } from "$lib/changes/proposedMessages.svelte";
import { type Failure, failure } from "$lib/failure";
import { jobCenter } from "$lib/jobs/center.svelte";
import { forgetPictures } from "$lib/lfs/clayCache";
import {
  closeRepo,
  openRepo,
  refreshRepo,
  repoState,
  type Drift,
  type GraphOrder,
  type MergeState,
  type Opened,
  type Progress,
  type RebaseState,
  type RepoState,
  type SequencerState,
  type Status,
  type TaskOp,
} from "$lib/api";
import { sameData } from "$lib/util";

export interface ShowHooks {
  /** Before a read is shown; the session still holds the previous state. */
  before?: (next: Opened, state: RepoState) => void;
  /** After a read is shown. */
  after?: (next: Opened, state: RepoState) => void;
}

interface Retry {
  label: string;
  run: () => void;
}

/** What a pane shows of a repo whose status isn't read yet. */
export const EMPTY_STATUS: Status = { root: "", head: { kind: "unborn", name: "" }, entries: [] };

const opLabel: Record<TaskOp, string> = { fetch: "Fetch", pull: "Pull", push: "Push", lfs: "LFS download" };
const NOTICE_MS = 6000;

/**
 * One open repo as a tab sees it: its state reads (ordered, so an older read never overwrites a
 * newer one), the write queue, and the network task under way.
 */
export class RepoSession {
  opened = $state.raw<Opened | null>(null);
  status = $state.raw<Status | null>(null);
  /** The repo just opened and its files aren't read yet: `status` only names the branch. */
  reading = $state(false);
  merging = $state.raw<MergeState | null>(null);
  rebasing = $state.raw<RebaseState | null>(null);
  sequencer = $state.raw<SequencerState | null>(null);
  /** A merge, rebase or cherry-pick is under way. */
  readonly midway = $derived(!!(this.merging || this.rebasing || this.sequencer));
  /** What stands in the way of a checkout, merge or history edit, as a menu's reason. */
  readonly stopped = $derived.by(() => {
    const op = this.merging ? "merge" : this.rebasing ? "rebase" : this.sequencer ? (this.sequencer.kind === "revert" ? "revert" : "cherry-pick") : null;
    return op && `a ${op} is in progress`;
  });
  lastAction = $state<string | null>(null);
  /** What happened to the repo since `lastAction`, when undoing it would lose that. */
  undoDrift = $state.raw<Drift | null>(null);
  nextRedo = $state<string | null>(null);
  readonly proposed = new ProposedMessages();
  /** Bumped on every status read, so what shows the repo's state reloads with it. */
  revision = $state(0);
  /** Bumped on ref/HEAD/graph changes (skipped on index-only stage/unstage updates). */
  refsRevision = $state(0);
  error = $state.raw<Failure | null>(null);
  #notice = $state<string | null>(null);
  #noticeTimer: ReturnType<typeof setTimeout> | undefined;
  loading = $state(false);
  refreshing = $state(false);
  /** The fetches, pulls and pushes asked for here and not ended: the backend runs or queues them. */
  #networks = $state<{ key: number; op: TaskOp; progress: Progress | null }[]>([]);
  #networkSeq = 0;
  /** The first of them, with its last progress line. */
  fetching = $derived.by(() => {
    const head = this.#networks[0];
    if (!head) {
      return null;
    }
    if (head.progress) {
      return head;
    }
    const repo = this.opened?.id;
    const job = repo != null ? jobCenter.live.find((j) => j.repo === repo && j.kind === head.op) : undefined;
    return job?.progress ? { ...head, progress: job.progress } : head;
  });
  /** What the queue is doing, for the status strip. */
  working = $state("Working…");
  /** What the strip shows a bar for until the graph is rebuilt, set by `awaitRebuild`. */
  rebuilding = $state<string | null>(null);
  #pending = $state(0);
  readonly #activities = new Activities();
  #failed = $state.raw<{ error: Failure; retry: Retry } | null>(null);
  #rebuildFrom = 0;
  #rebuildTarget: GraphOrder | null = null;
  /** A write runs or waits. */
  readonly writing = $derived(this.#pending > 0);
  /** A write or a pull, which moves the branch and its files too: nothing else that writes may start. */
  readonly busy = $derived(this.writing || this.#networks.some((n) => n.op === "pull"));
  /** The first read of the files failed, and nothing reads them now. */
  readonly unread = $derived(this.reading && !this.loading && !this.refreshing && !this.busy);
  readonly id = $derived(this.opened?.id ?? null);
  readonly root = $derived(this.opened?.root ?? "");
  readonly branchName = $derived.by(() => {
    const head = this.status?.head;
    return !head ? "" : head.kind === "detached" ? head.id.slice(0, 7) : head.name;
  });

  #hooks: ShowHooks;
  #queue: Promise<unknown> = Promise.resolve();
  #shownRead = 0;
  #refreshing = false;
  #refreshAgain = false;
  #refreshAfterBusy = false;
  #refreshWhenShown = false;
  #destroyed = false;

  constructor(hooks: ShowHooks = {}) {
    this.#hooks = hooks;
  }

  get notice(): string | null {
    return this.#notice;
  }

  set notice(value: string | null) {
    clearTimeout(this.#noticeTimer);
    this.#noticeTimer = undefined;
    this.#notice = value;
    if (value !== null && !this.#destroyed) {
      this.#noticeTimer = setTimeout(() => {
        this.#noticeTimer = undefined;
        if (!this.#destroyed && this.#notice === value) {
          this.#notice = null;
        }
      }, NOTICE_MS);
    }
  }

  reportError = (err: unknown) => {
    this.error = failure(err);
  };

  /** Runs a non-queue-blocking read or helper while showing `label` in the status strip if it takes >120ms. */
  activity<T>(label: string, run: () => Promise<T>): Promise<T> {
    return this.#destroyed ? run() : this.#activities.run(label, run);
  }

  get activeActivity(): string | null {
    return this.#activities.label;
  }

  /** Shows what an open, write or refresh answered with, unless something newer is shown. */
  async present(next: Opened, statusOnly = false): Promise<void> {
    if (this.#destroyed) {
      return;
    }
    const state = next.state ?? (await repoState(next.id));
    if (this.#destroyed || state.read < this.#shownRead) {
      return;
    }
    // The graph's version also moves when another read (a fetch) saw the refs move first.
    const refsMoved =
      !statusOnly || Boolean(next.refsMoved) || (this.opened !== null && next.graphVersion !== this.opened.graphVersion);
    // A fetch showed a newer graph meanwhile: that graph stays, with this status.
    if (this.opened && next.id === this.opened.id && next.graphVersion < this.opened.graphVersion) {
      next = this.opened;
    }
    this.#shownRead = state.read;
    this.#hooks.before?.(next, state);
    this.opened = next;
    // The lists redraw for a new object, and most saves are of a file already listed.
    if (!sameData(this.status, state.status)) {
      this.status = state.status;
    }
    this.reading = state.statusPending;
    this.merging = state.merge;
    this.rebasing = state.rebase;
    this.sequencer = state.sequencer;
    this.lastAction = state.undo;
    this.undoDrift = state.undoDrift;
    this.nextRedo = state.redo;
    if (!state.statusPending) {
      this.revision++;
    }
    if (refsMoved) {
      this.refsRevision++;
    }
    this.#endRebuild(next);
    this.#hooks.after?.(next, state);
  }

  /** Updates ref/graph state without re-fetching working-copy status (for fetch/push/up-to-date pull). */
  async presentRefs(next: Opened): Promise<void> {
    if (this.#destroyed) {
      return;
    }
    if (!this.status || !this.opened || next.id !== this.opened.id) {
      return this.present(next);
    }
    if (next.graphVersion < this.opened.graphVersion) {
      return;
    }
    const state: RepoState = {
      read: this.#shownRead,
      status: this.status,
      statusPending: this.reading,
      merge: this.merging,
      rebase: this.rebasing,
      sequencer: this.sequencer,
      undo: this.lastAction,
      undoDrift: this.undoDrift,
      redo: this.nextRedo,
    };
    this.#hooks.before?.(next, state);
    this.opened = next;
    this.refsRevision++;
    this.#endRebuild(next);
    this.#hooks.after?.(next, state);
  }

  /** The rebuild waited for ends once `next` holds its graph. */
  #endRebuild(next: Opened) {
    if (next.graphVersion > this.#rebuildFrom || (this.#rebuildTarget !== null && next.graphOrder === this.#rebuildTarget)) {
      this.clearRebuild();
    }
  }

  /** The backend rebuilds the graph (a new order): the strip shows `label` until a rebuilt graph is shown. */
  awaitRebuild(label: string, targetOrder?: GraphOrder) {
    if (!this.opened || (targetOrder !== undefined && this.opened.graphOrder === targetOrder)) {
      return;
    }
    this.#rebuildFrom = this.opened.graphVersion;
    this.#rebuildTarget = targetOrder ?? null;
    this.rebuilding = label;
  }

  clearRebuild() {
    this.rebuilding = null;
    this.#rebuildTarget = null;
  }

  /** Runs `job` after every job queued before it. */
  enqueue<T>(job: () => Promise<T>, label: string): Promise<T> {
    if (this.#pending === 0) {
      this.working = label;
    }
    this.#pending++;
    const run = this.#queue
      .then(() => {
        if (!this.#destroyed) {
          this.working = label;
        }
        return job();
      })
      .finally(() => {
        this.#pending--;
        if (this.#pending === 0) {
          this.working = "Working…";
          this.#drainDeferredRefresh();
        }
      });
    this.#queue = run.catch(() => {});
    return run;
  }

  /**
   * Queues `run` on the open repo: its error goes to the banner, the notice it returns to the
   * strip. Resolves whether it succeeded.
   */
  task(label: string, run: (id: number) => Promise<string | null | void>): Promise<boolean> {
    return this.enqueue(() => this.#report(run), label);
  }

  /**
   * `task` for work that moves no file, index or branch (an AI draft, an LFS lock, a cache
   * write): shown on the strip, never queued, so the tab's writes go on meanwhile.
   */
  call(label: string, run: (id: number) => Promise<string | null | void>): Promise<boolean> {
    return this.activity(label, () => this.#report(run));
  }

  async #report(run: (id: number) => Promise<string | null | void>): Promise<boolean> {
    if (this.#destroyed || !this.opened) {
      return false;
    }
    this.error = null;
    try {
      const done = await run(this.opened.id);
      if (this.#destroyed) {
        return false;
      }
      if (done !== undefined) {
        this.notice = done;
      }
      return true;
    } catch (err) {
      if (!this.#destroyed) {
        this.error = failure(err);
      }
      return false;
    }
  }

  /** A queued write: `run` returns the repo after it, which is then shown. */
  write(run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> {
    return this.task(label, async (id) => {
      await this.present(await run(id));
      return done ?? null;
    });
  }

  /** A queued index/working-tree write whose refs/tags/LFS/Unity metadata don't need refetching. */
  writeStatus(run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> {
    return this.task(label, async (id) => {
      await this.present(await run(id), true);
      return done ?? null;
    });
  }

  /** A network run's entry while `run` goes: the backend queues it behind the repo's other one. */
  async #network<T>(op: TaskOp, run: () => Promise<T>): Promise<T> {
    const key = ++this.#networkSeq;
    this.#networks = [...this.#networks, { key, op, progress: null }];
    try {
      return await run();
    } finally {
      this.#networks = this.#networks.filter((e) => e.key !== key);
    }
  }

  /**
   * A fetch, pull or push: outside the write queue, cancellable, queued by the backend behind
   * the repo's running one. `run` returns the notice, or `null` when the repo changed meanwhile.
   * `name`: what its Retry button and its cancelled notice call it.
   */
  async network(op: TaskOp, run: (id: number) => Promise<string | null>, name = opLabel[op]): Promise<boolean> {
    if (this.#destroyed || !this.opened) {
      return false;
    }
    const id = this.opened.id;
    this.error = null;
    try {
      const done = await this.#network(op, () => run(id));
      if (this.#destroyed) {
        return false;
      }
      if (done !== null) {
        this.notice = done;
      }
      return true;
    } catch (err) {
      this.failed(op, err, () => void this.network(op, run, name), name);
      return false;
    } finally {
      this.#drainDeferredRefresh();
    }
  }

  /** Shows a network run's error with a way to `retry` it; a cancelled one only says so. */
  failed(op: TaskOp, err: unknown, retry: () => void, name = opLabel[op]) {
    const error = this.#showStopped(name, err);
    if (error) {
      this.#failed = { error, retry: { label: op === "lfs" ? "Retry download" : `Retry ${name.toLowerCase()}`, run: retry } };
    }
  }

  /** The error now in the banner; null when the run was cancelled, or the tab is gone. */
  #showStopped(name: string, err: unknown): Failure | null {
    if (this.#destroyed) {
      return null;
    }
    const error = failure(err);
    if (error.kind === "cancelled") {
      this.notice = `${name} cancelled`;
      return null;
    }
    this.error = error;
    return error;
  }

  /** Runs the network action behind the shown error again; null when it came from something else. */
  get retry(): Retry | null {
    return this.#failed && this.#failed.error === this.error ? this.#failed.retry : null;
  }

  /** Runs an LFS download a pane waits for under `fetching`, and rethrows its failure to the pane. */
  async runLfs<T>(run: () => Promise<T>): Promise<T> {
    if (this.#destroyed || !this.opened) {
      throw new Error("no repository open");
    }
    this.error = null;
    try {
      return await this.#network("lfs", run);
    } catch (err) {
      this.#showStopped(opLabel.lfs, err);
      throw err;
    } finally {
      this.#drainDeferredRefresh();
    }
  }

  #drainDeferredRefresh() {
    if (!this.busy && this.#refreshAfterBusy && !this.#destroyed && this.opened) {
      this.#refreshAfterBusy = false;
      void this.outsideChange(this.opened.id);
    }
  }

  /** Whether `id` is still the open repo, for replies that arrive later. */
  current(id: number): boolean {
    return this.opened?.id === id;
  }

  /** A progress line for the run of kind `op` (the first run when `null`). */
  progress(id: number, op: TaskOp | null, progress: Progress) {
    if (this.opened?.id !== id) {
      return;
    }
    const at = op === null ? 0 : this.#networks.findIndex((e) => e.op === op);
    if (at >= 0 && at < this.#networks.length) {
      this.#networks[at] = { ...this.#networks[at], progress };
    }
  }

  /** Something changed outside gitgud while the tab is hidden: read once it shows. */
  changedWhileHidden(id: number) {
    if (this.current(id)) {
      this.#refreshWhenShown = true;
    }
  }

  /** The tab shows: reads what changed while it was hidden. */
  shown() {
    if (this.#refreshWhenShown && this.opened && !this.#destroyed) {
      this.#refreshWhenShown = false;
      void this.outsideChange(this.opened.id);
    }
  }

  /** Something changed outside gitgud: refresh, coalescing a storm into back-to-back reads. */
  async outsideChange(id: number) {
    if (this.#destroyed || this.opened?.id !== id) {
      return;
    }
    // A fetch or push moves no file: edits saved meanwhile show at once. A pull waits.
    if (this.busy) {
      this.#refreshAfterBusy = true;
      return;
    }
    if (this.#refreshing) {
      this.#refreshAgain = true;
      return;
    }
    this.#refreshing = true;
    this.refreshing = true;
    try {
      do {
        this.#refreshAgain = false;
        if (this.#destroyed || !this.current(id)) {
          break;
        }
        const next = await refreshRepo(id);
        if (this.#destroyed || !this.current(id)) {
          break;
        }
        await this.present(next, true);
      } while (this.#refreshAgain && !this.#destroyed && this.current(id));
    } catch (err) {
      if (!this.#destroyed) {
        this.error = failure(err);
        this.rebuilding = null;
      }
    } finally {
      this.#refreshing = false;
      this.refreshing = false;
    }
  }

  /** Opens the repo at `path` and shows its history, then reads its files. */
  async load(path: string, onfail?: (error: Failure) => void) {
    this.loading = true;
    this.error = null;
    let openedNext: Opened | null = null;
    try {
      const next = await openRepo(path);
      openedNext = next;
      if (this.#destroyed) {
        this.#close(next.id);
        return;
      }
      await this.present(next);
      if (this.#destroyed) {
        this.#close(next.id);
        return;
      }
    } catch (err) {
      if (openedNext && this.opened?.id !== openedNext.id) {
        this.#close(openedNext.id);
      }
      if (!this.#destroyed) {
        const error = failure(err);
        if (!this.opened && onfail) {
          onfail(error);
        } else {
          this.error = error;
        }
      }
    } finally {
      if (!this.#destroyed) {
        this.loading = false;
      }
    }
    await this.readFiles();
  }

  /** Reads the files of a repo that opened without them. */
  readFiles = async () => {
    if (this.reading && this.opened) {
      this.error = null;
      await this.outsideChange(this.opened.id);
    }
  };

  destroy() {
    this.#destroyed = true;
    clearTimeout(this.#noticeTimer);
    this.#noticeTimer = undefined;
    this.#activities.clear();
    this.rebuilding = null;
    if (this.opened) {
      clearDraft(this.opened.id);
      this.#close(this.opened.id);
    }
  }

  #close(id: number) {
    forgetRevisionFilter(id);
    forgetPictures(id);
    closeRepo(id).catch((err) => console.error("close repo:", err));
  }
}
