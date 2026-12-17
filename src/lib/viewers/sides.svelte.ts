import { type Failure, failure, refusal } from "$lib/failure";
import type { ModelSide } from "$lib/model/open";

/** What names a viewer's two versions: a change loads them again. */
export function versionKey(repoId: number, path: string, bust: number, before: ModelSide | null, after: ModelSide): string {
  return JSON.stringify([repoId, path, bust, before?.at ?? null, after.at, before?.path ?? null, after.path ?? null]);
}

type Settled<T> = { value: T } | { error: Failure };

/**
 * A viewer's two versions, each opened by `open`. A new `load` aborts the run before it (its
 * fetches stop, whatever it opened is released); so does `clear`, for the component's end.
 */
export class VersionPair<T> {
  before = $state.raw<T | null>(null);
  after = $state.raw<T | null>(null);
  /** Why the after version couldn't open: there is nothing to show. */
  error = $state.raw<Failure | null>(null);
  /** Why the before version couldn't open: shown in its own slot. */
  beforeError = $state.raw<Failure | null>(null);
  #open: (side: ModelSide, key: "before" | "after", signal: AbortSignal) => Promise<T>;
  readonly #release: (value: T) => void;
  #run: AbortController | null = null;

  constructor(open: (side: ModelSide, key: "before" | "after", signal: AbortSignal) => Promise<T>, release: (value: T) => void = () => {}) {
    this.#open = open;
    this.#release = release;
  }

  /** Opens `before` (when there is one) and `after`; settles once both did or failed. */
  load(before: ModelSide | null, after: ModelSide): Promise<void> {
    this.clear();
    const run = new AbortController();
    this.#run = run;
    const settle = (side: ModelSide, key: "before" | "after"): Promise<Settled<T>> =>
      this.#open(side, key, run.signal).then(
        (value) => ({ value }),
        (e) => ({ error: failure(e) }),
      );
    return Promise.all([before ? settle(before, "before") : null, settle(after, "after")]).then(([b, a]) => {
      const opened = [b, a].flatMap((s) => (s && "value" in s ? [s.value] : []));
      const releaseOpened = () => opened.forEach((v) => this.#release(v));
      if (run.signal.aborted) {
        releaseOpened();
        return;
      }
      this.#run = null;
      if ("error" in a) {
        releaseOpened();
        this.error = a.error;
        return;
      }
      this.beforeError = b && "error" in b ? b.error : null;
      this.before = b && "value" in b ? b.value : null;
      this.after = a.value;
    });
  }

  /** Aborts a load under way and releases what is shown. */
  clear() {
    this.#run?.abort();
    this.#run = null;
    for (const v of [this.before, this.after]) {
      if (v !== null) {
        this.#release(v);
      }
    }
    this.before = null;
    this.after = null;
    this.error = null;
    this.beforeError = null;
  }
}

/**
 * `url` for a player that reads it by range (the protocol's `/file`), once its first
 * byte answers: a file that can't be served shows git's reason as the error instead of
 * a silent player. Stops with `signal`.
 */
export async function streamUrl(url: string, signal: AbortSignal): Promise<string> {
  const res = await fetch(url, { signal, headers: { Range: "bytes=0-0" } });
  if (!res.ok) {
    throw await refusal(res);
  }
  await res.body?.cancel();
  return url;
}

/** The body of `url` as a blob URL, or git's reason as the error; stops with `signal`. */
export async function fetchBlobUrl(url: string, signal: AbortSignal): Promise<string> {
  const res = await fetch(url, { signal });
  if (!res.ok) {
    throw await refusal(res);
  }
  return URL.createObjectURL(await res.blob());
}

/** Single-IPC paired viewer loader (drops stale responses when a newer `load` starts). */
export class VersionLoad<T> {
  data = $state.raw<T | null>(null);
  error = $state.raw<Failure | null>(null);
  loading = $state(false);
  #seq = 0;

  load(fetchData: () => Promise<T>): Promise<T | null> {
    const token = ++this.#seq;
    this.data = null;
    this.error = null;
    this.loading = true;
    return fetchData().then(
      (value) => {
        if (token !== this.#seq) {
          return null;
        }
        this.data = value;
        this.loading = false;
        return value;
      },
      (e) => {
        if (token === this.#seq) {
          this.error = failure(e);
          this.loading = false;
        }
        return null;
      },
    );
  }

  clear() {
    this.#seq += 1;
    this.data = null;
    this.error = null;
    this.loading = false;
  }
}
