import { notify, type Followed, type NewsOf, type SceneShare, type Share } from "$lib/api";
import { fileName, formatBytes, repoName } from "$lib/text";
import { stem } from "./partial";

/** The strip's line after following: what came down, what waits, which packs are new. */
export function followedNotice(f: Followed): string | null {
  const out: string[] = [];
  if (f.downloaded.files) {
    out.push(`Downloaded ${formatBytes(f.downloaded.bytes)} of LFS files for your scenes`);
  }
  if (f.waiting.files) {
    out.push(`${formatBytes(f.waiting.bytes)} waits for your OK`);
  }
  if (f.newPacks.length) {
    const n = f.newPacks.length;
    out.push(n === 1 ? `new pack ${fileName(f.newPacks[0])}` : `${n} new packs`);
  }
  return out.length ? out.join(" · ") : null;
}

/**
 * A partial repo's heads-ups (R17-B1/B4/B6): a download above the limit, and scenes open in Unity
 * that aren't followed. The backend says what is new; small downloads it does by itself.
 */
export class LfsFollow {
  /** A download above the limit, waiting for an OK. */
  waiting = $state.raw<Share | null>(null);
  /** Unfollowed scenes Unity has open, first one told. */
  offers = $state.raw<SceneShare[]>([]);

  take(news: NewsOf<"follow">, root: string) {
    if (news.ask) {
      this.waiting = news.toDownload;
      this.#notify(root, `Your scenes now use ${formatBytes(news.toDownload.bytes)} that isn't downloaded`);
    } else if (!news.toDownload.files) {
      this.waiting = null;
    }
    const open = new Set(news.offers.map((o) => o.path));
    this.offers = [...this.offers.filter((o) => open.has(o.path)), ...news.fresh];
    if (news.fresh.length) {
      this.#notify(root, `You opened ${stem(news.fresh[0].path)} in Unity: ${formatBytes(news.fresh[0].alone.bytes)} isn't downloaded`);
    }
  }

  dismissWaiting() {
    this.waiting = null;
  }

  dismissOffer() {
    this.offers = this.offers.slice(1);
  }

  #notify(root: string, body: string) {
    if (!document.hasFocus()) {
      notify(`gitgud · ${repoName(root)}`, body).catch((err) => console.error("LFS notification:", err));
    }
  }
}
