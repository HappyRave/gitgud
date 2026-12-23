import { onRepoChanged, onRepoNews, type RepoNews } from "$lib/api";

export interface RepoEventHandlers {
  onChanged: (changes: number | null) => void;
  onNews: (news: RepoNews) => void;
}

const byRepo = new Map<number, Set<RepoEventHandlers>>();

/** Hands `repo-changed` events to the repos registered; one subscription serves every tab. */
export const followRepoChanges = () => onRepoChanged((id, changes) => byRepo.get(id)?.forEach((h) => h.onChanged(changes)));

/** Hands `repo-news` events to the repos registered; one subscription serves every tab. */
export const followRepoNews = () => onRepoNews((news) => byRepo.get(news.id)?.forEach((h) => h.onNews(news)));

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
