import { onRepoChanged, onRepoNews, type RepoNews } from "$lib/api";

export interface RepoEventHandlers {
  onChanged: (changes: number | null) => void;
  onNews: (news: RepoNews) => void;
}

const byRepo = new Map<number, Set<RepoEventHandlers>>();
let refs = 0;
let gen = 0;
let stopChanged: (() => void) | null = null;
let stopNews: (() => void) | null = null;

function subscribe() {
  const token = ++gen;
  onRepoChanged((id, changes) => {
    const handlers = byRepo.get(id);
    if (!handlers) {
      return;
    }
    for (const h of handlers) {
      h.onChanged(changes);
    }
  }).then(
    (unlisten) => {
      if (token === gen && refs > 0) {
        stopChanged = unlisten;
      } else {
        unlisten();
      }
    },
    (err) => console.error("listen repo-changed:", err),
  );
  onRepoNews((news) => {
    const handlers = byRepo.get(news.id);
    if (!handlers) {
      return;
    }
    for (const h of handlers) {
      h.onNews(news);
    }
  }).then(
    (unlisten) => {
      if (token === gen && refs > 0) {
        stopNews = unlisten;
      } else {
        unlisten();
      }
    },
    (err) => console.error("listen repo-news:", err),
  );
}

/** Keeps one app-level `repo-changed` / `repo-news` subscription shared across mounted repo tabs. */
export function acquireRepoEvents(): () => void {
  let released = false;
  if (refs === 0) {
    refs = 1;
    subscribe();
  } else {
    refs += 1;
  }
  return () => {
    if (released) {
      return;
    }
    released = true;
    refs = Math.max(0, refs - 1);
    if (refs === 0) {
      gen += 1;
      stopChanged?.();
      stopChanged = null;
      stopNews?.();
      stopNews = null;
    }
  };
}

/** Routes `repo-changed` and `repo-news` events for `id` to `handlers` until the returned cleanup runs. */
export function registerRepo(id: number, handlers: RepoEventHandlers): () => void {
  let set = byRepo.get(id);
  if (!set) {
    set = new Set();
    byRepo.set(id, set);
  }
  set.add(handlers);
  return () => {
    const current = byRepo.get(id);
    if (!current) {
      return;
    }
    current.delete(handlers);
    if (current.size === 0) {
      byRepo.delete(id);
    }
  };
}
