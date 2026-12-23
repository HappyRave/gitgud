import type { Row } from "$lib/api";
import { CHUNK, chunksFor, type Range } from "./window";

type Fetch = (start: number, count: number) => Promise<Row[]>;

const MAX_CHUNKS = 64;

/** Puts `chunk` last in `chunks`, and drops the first ones over the limit. */
function keep(chunks: Map<number, Row[]>, chunk: number, rows: Row[]) {
  chunks.delete(chunk);
  chunks.set(chunk, rows);
  for (const oldest of chunks.keys()) {
    if (chunks.size <= MAX_CHUNKS) {
      break;
    }
    chunks.delete(oldest);
  }
}

/** Graph rows fetched on demand in chunks; each chunk is requested once, bounded by LRU eviction. */
export class RowStore {
  #chunks = new Map<number, Row[]>();
  #stale = new Map<number, Row[]>();
  #pending = new Set<number>();
  #fetch: Fetch;
  /** Bumped when a chunk lands, so views re-read. */
  version = $state(0);
  error = $state<string | null>(null);

  constructor(fetch: Fetch) {
    this.#fetch = fetch;
  }

  get(index: number): Row | undefined {
    const chunk = Math.floor(index / CHUNK);
    const rows = this.#chunks.get(chunk);
    if (rows !== undefined) {
      this.#chunks.delete(chunk);
      this.#chunks.set(chunk, rows);
    }
    return rows?.[index % CHUNK];
  }

  /** The row to draw at `index`: until a refresh lands, the one that was there. */
  shown(index: number): Row | undefined {
    return this.get(index) ?? this.#stale.get(Math.floor(index / CHUNK))?.[index % CHUNK];
  }

  /** Requests every chunk in `range` that isn't loaded or in flight. */
  ensure(range: Range): Promise<void> {
    const wanted = chunksFor(range).filter((c) => !this.#chunks.has(c) && !this.#pending.has(c));
    return Promise.all(wanted.map((c) => this.#load(c))).then(() => undefined);
  }

  /** Drops every loaded chunk (another repo); loads in flight are ignored. */
  reset() {
    this.refresh();
    this.#stale.clear();
  }

  /** Marks every chunk out of date (a rebuilt graph, a plan preview); `shown` keeps each until its new rows land. */
  refresh() {
    this.#generation++;
    for (const [chunk, rows] of this.#chunks) {
      keep(this.#stale, chunk, rows);
    }
    this.#chunks = new Map();
    this.#pending.clear();
    this.error = null;
    this.version++;
  }

  #generation = 0;

  async #load(chunk: number) {
    const generation = this.#generation;
    this.#pending.add(chunk);
    try {
      const rows = await this.#fetch(chunk * CHUNK, CHUNK);
      if (generation === this.#generation) {
        this.error = null;
        this.#stale.delete(chunk);
        keep(this.#chunks, chunk, rows);
        this.version++;
      }
    } catch (err) {
      if (generation === this.#generation) {
        this.error = String(err);
      }
    } finally {
      if (generation === this.#generation) {
        this.#pending.delete(chunk);
      }
    }
  }
}
