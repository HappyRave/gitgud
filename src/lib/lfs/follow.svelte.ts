import { lfsFollowCheck, notify, type Followed, type FollowCheck, type SceneShare, type Share } from "$lib/api";
import { formatBytes, repoName } from "$lib/text";
import { stem } from "./partial";

export interface FollowStep {
  /** Download now (under the limit), ask first (above it), or nothing to get. */
  download: "auto" | "ask" | null;
  /** Unity's open scenes not offered before. */
  offers: SceneShare[];
}

const downloadKey = (s: Share) => `dl:${s.files}:${s.bytes}`;
const offerKey = (s: SceneShare) => `scene:${s.path}`;

/** What a follow check asks for, each download and offer told once (`told` is updated). */
export function followStep(check: FollowCheck, told: Set<string>): FollowStep {
  let download: FollowStep["download"] = null;
  if (check.partial && check.toDownload.files > 0 && !told.has(downloadKey(check.toDownload))) {
    told.add(downloadKey(check.toDownload));
    download = check.toDownload.bytes <= check.askAbove ? "auto" : "ask";
  }
  const offers = check.offers.filter((o) => !told.has(offerKey(o)) && o.alone.files > 0);
  for (const o of offers) {
    told.add(offerKey(o));
  }
  return { download, offers };
}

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
    out.push(n === 1 ? `new pack ${f.newPacks[0].split("/").pop()}` : `${n} new packs`);
  }
  return out.length ? out.join(" · ") : null;
}

/**
 * A partial repo's follow (R17-B1/B4/B6): after each settled status read it asks the backend what
 * the followed scenes now miss. Under the limit it downloads at once; above it, and for scenes
 * open in Unity that aren't followed, it shows a heads-up.
 */
export class LfsFollow {
  /** A download above the limit, waiting for an OK. */
  waiting = $state.raw<Share | null>(null);
  /** Unfollowed scenes Unity has open, first one told. */
  offers = $state.raw<SceneShare[]>([]);
  #told = new Set<string>();
  #repo: number | null = null;
  #seq = 0;

  /** Checks repo `id`; `download` runs an automatic download under the limit it's given. Returns the cancel. */
  check(
    id: number,
    root: () => string | null,
    download: (limit: number) => Promise<boolean> | boolean | void,
    runCheck: (id: number) => Promise<FollowCheck> = lfsFollowCheck,
  ): () => void {
    if (this.#repo !== id) {
      this.#repo = id;
      this.#told = new Set();
      this.waiting = null;
      this.offers = [];
    }
    let stale = false;
    const mine = ++this.#seq;
    runCheck(id).then(
      (check) => {
        if (stale || mine !== this.#seq || this.#repo !== id) {
          return;
        }
        this.#take(check, root(), download);
      },
      (err) => {
        if (!stale && mine === this.#seq) {
          console.error("LFS follow check:", err);
        }
      },
    );
    return () => {
      stale = true;
      if (mine === this.#seq) {
        this.#seq += 1;
      }
    };
  }

  destroy() {
    this.#seq += 1;
  }

  /** A pull's own follow left `waiting` above the limit. */
  pulled(f: Followed) {
    if (f.waiting.files) {
      this.#told.add(downloadKey(f.waiting));
      this.waiting = f.waiting;
    }
  }

  dismissWaiting() {
    this.waiting = null;
  }

  dismissOffer() {
    this.offers = this.offers.slice(1);
  }

  #take(
    check: FollowCheck,
    root: string | null,
    download: (limit: number) => Promise<boolean> | boolean | void,
  ) {
    if (!check.partial) {
      this.waiting = null;
      this.offers = [];
      return;
    }
    const dlKey = downloadKey(check.toDownload);
    const step = followStep(check, this.#told);
    if (!check.toDownload.files) {
      this.waiting = null;
    }
    if (step.download === "auto") {
      Promise.resolve(download(check.askAbove)).then(
        (ok) => {
          if (ok === false) {
            this.#told.delete(dlKey);
          }
        },
        () => {
          this.#told.delete(dlKey);
        },
      );
    } else if (step.download === "ask") {
      this.waiting = check.toDownload;
      this.#notify(root, `Your scenes now use ${formatBytes(check.toDownload.bytes)} that isn't downloaded`);
    }
    const open = new Set(check.offers.map((o) => o.path));
    this.offers = [...this.offers.filter((o) => open.has(o.path)), ...step.offers];
    if (step.offers.length) {
      this.#notify(root, `You opened ${stem(step.offers[0].path)} in Unity: ${formatBytes(step.offers[0].alone.bytes)} isn't downloaded`);
    }
  }

  #notify(root: string | null, body: string) {
    if (root !== null && !document.hasFocus()) {
      notify(`gitgud · ${repoName(root)}`, body).catch((err) => console.error("LFS notification:", err));
    }
  }
}
