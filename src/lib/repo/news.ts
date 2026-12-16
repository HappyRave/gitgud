import type { RepoNews } from "$lib/api";
import { followedNotice, type LfsFollow } from "$lib/lfs/follow.svelte";
import type { OverlapWatch } from "$lib/overlap/watch.svelte";
import type { RepoExtras } from "./extras.svelte";
import type { RepoSession } from "./session.svelte";

interface Shown {
  session: RepoSession;
  extras: RepoExtras;
  watch: OverlapWatch;
  follow: LfsFollow;
  /** Downloads what the scenes miss, for a failed download's Retry. */
  download: () => void;
}

/** Shows what the backend's work on the open repo found. */
export function showNews(news: RepoNews, { session, extras, watch, follow, download }: Shown) {
  const opened = session.opened;
  if (news.id !== opened?.id) {
    return;
  }
  switch (news.kind) {
    case "refs":
      session.presentRefs(news.opened).catch((err) => console.error("background fetch:", err));
      break;
    case "overlap":
      watch.take(news, opened.root);
      break;
    case "follow":
      follow.take(news, opened.root);
      break;
    case "followed":
      session.notice = followedNotice(news.followed) ?? session.notice;
      break;
    case "followFailed":
      session.failed("lfs", news.error, download);
      break;
    case "checkingLocks":
      extras.refreshingLocks = true;
      break;
    case "locks":
      extras.refreshingLocks = false;
      extras.lockList = news.locks ?? extras.lockList;
      break;
  }
}
