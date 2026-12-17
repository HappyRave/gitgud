import type { Component } from "svelte";
import { type Failure, failure } from "./failure";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type AnyComponent = Component<any, any, any>;

const loaded = new Map<string, AnyComponent>();
const pending = new Map<string, Promise<AnyComponent>>();

function loadOnce<T extends AnyComponent>(key: string, loader: () => Promise<{ default: T }>): Promise<T> {
  const hit = loaded.get(key);
  if (hit) {
    return Promise.resolve(hit as T);
  }
  let p = pending.get(key);
  if (!p) {
    p = loader()
      .then((mod) => {
        loaded.set(key, mod.default);
        return mod.default;
      })
      .finally(() => {
        pending.delete(key);
      });
    pending.set(key, p);
  }
  return p as Promise<T>;
}

/** Caches dynamically imported Svelte components across mounts and reopens without async flicker. */
export class LazyComponent<T extends AnyComponent = AnyComponent> {
  private ready = $state.raw<T | null>(null);
  error = $state.raw<Failure | null>(null);
  private readonly key: string;
  private readonly loader: () => Promise<{ default: T }>;

  constructor(key: string, loader: () => Promise<{ default: T }>) {
    this.key = key;
    this.loader = loader;
  }

  get current(): T | null {
    return (loaded.get(this.key) as T | undefined) ?? this.ready;
  }

  load() {
    const hit = loaded.get(this.key) as T | undefined;
    if (hit) {
      this.ready = hit;
      this.error = null;
      return;
    }
    this.error = null;
    loadOnce(this.key, this.loader).then(
      (comp) => {
        this.ready = comp;
      },
      (err) => {
        this.error = failure(err);
      },
    );
  }
}

export function peekLazyComponent<T extends AnyComponent = AnyComponent>(key: string): T | null {
  return (loaded.get(key) as T | undefined) ?? null;
}

export { loadOnce as loadLazyComponent };
