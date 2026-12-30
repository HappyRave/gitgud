import {
  cancelTask,
  lfsPartialApply,
  lfsPartialPlan,
  lfsPartialSaveSeen,
  lfsPartialUpdate,
  type Level,
  type LfsPlan,
  type Pack,
  type PartialState,
  type SceneShare,
} from "$lib/api";
import { failure } from "$lib/failure";
import { jobCenter } from "$lib/jobs/center.svelte";
import type { RepoProgressContext } from "$lib/repo/activity";
import { levelIn, packName, raises, stem, withKept, withLevel, withScene, withSeen, withoutScene } from "./partial";

/** Edits made in a row are planned once. */
const PLAN_AFTER_MS = 250;

/** What a download is for: one pack, or the whole repo (null). */
interface Work {
  label: string;
  pack: string | null;
}

/** Which LFS files a repo downloads: the plan shown, the choices made on it, and the download they start. */
export class PartialDownloads {
  // Raw: every LFS file of the repo, replaced whole, never edited in place.
  plan = $state.raw<LfsPlan | null>(null);
  /** The state as chosen; ahead of `plan` while a download or a preview is on its way. */
  draft = $state.raw<PartialState | null>(null);
  planning = $state(true);
  working = $state.raw<Work | null>(null);
  cancelling = $state(false);
  error = $state<string | null>(null);

  readonly partial = $derived(!!this.plan?.partial);
  /** A download for the whole repo: nothing can be chosen until it ends. */
  readonly locked = $derived(this.working?.pack === null);
  readonly progress = $derived.by(() =>
    this.working ? (jobCenter.live.find((j) => j.repo === this.#repoId && j.kind === "lfs")?.progress ?? null) : null,
  );

  readonly #repoId: number;
  readonly #progress: RepoProgressContext;
  /** A change made while a download runs: sent when it ends. */
  #queued: Work | null = null;
  /** The newest read or download; the answer to an older one is dropped. */
  #seq = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(repoId: number, progress: RepoProgressContext) {
    this.#repoId = repoId;
    this.#progress = progress;
    void this.#replan(null);
  }

  /** Drops whatever is still on its way. */
  stop() {
    this.#seq++;
    clearTimeout(this.#timer);
  }

  async #replan(state: PartialState | null) {
    const mine = ++this.#seq;
    this.planning = true;
    this.error = null;
    try {
      const plan = await this.#progress.activity("Planning LFS downloads…", () => lfsPartialPlan(this.#repoId, state));
      if (mine === this.#seq) {
        this.plan = plan;
        this.draft ??= plan.state;
        this.planning = false;
      }
    } catch (e) {
      if (mine === this.#seq) {
        this.error = String(e);
        this.planning = false;
      }
    }
  }

  /** A partial repo gets a change at once (downloading what it adds); a whole one previews it. */
  #choose(next: PartialState, label: string, pack: string | null = null) {
    if (this.locked) {
      return;
    }
    this.draft = next;
    if (!this.partial) {
      this.planning = true;
      clearTimeout(this.#timer);
      this.#timer = setTimeout(() => void this.#replan(next), PLAN_AFTER_MS);
    } else if (this.working) {
      this.#queued = { label, pack };
    } else {
      void this.#send({ label, pack });
    }
  }

  #send(work: Work): Promise<void> {
    return this.#download(work, async () => {
      const { plan } = await lfsPartialUpdate(this.#repoId, this.draft, null);
      return { plan };
    });
  }

  async #apply(label: string, state: PartialState | null) {
    if (this.working) {
      return;
    }
    this.#queued = null;
    clearTimeout(this.#timer);
    await this.#download({ label, pack: null }, async () => {
      const plan = await lfsPartialApply(this.#repoId, state);
      return { plan, draft: plan.state };
    });
  }

  /** Runs one download, then the change made meanwhile; one that stopped shows what was saved. */
  async #download(work: Work, run: () => Promise<{ plan: LfsPlan | null; draft?: PartialState }>): Promise<void> {
    const mine = ++this.#seq;
    this.working = work;
    this.cancelling = false;
    this.error = null;
    let stopped = false;
    try {
      const done = await this.#progress.runLfs(run);
      if (mine === this.#seq) {
        this.plan = done.plan ?? this.plan;
        this.draft = done.draft ?? this.draft;
      }
    } catch (e) {
      stopped = true;
      if (mine === this.#seq) {
        const { kind, message } = failure(e);
        this.error = kind === "cancelled" ? null : message;
      }
    }
    if (mine !== this.#seq) {
      return;
    }
    this.working = null;
    this.cancelling = false;
    this.planning = false;
    const next = this.#queued;
    this.#queued = null;
    if (next) {
      await this.#send(next);
    } else if (stopped) {
      await this.#showSaved();
    }
  }

  /** The choice was saved before its download stopped: show it, so it can be taken back. */
  async #showSaved() {
    const mine = this.#seq;
    try {
      const saved = await lfsPartialPlan(this.#repoId, null);
      if (mine === this.#seq) {
        this.plan = saved;
        this.draft = saved.state;
      }
    } catch (e) {
      if (mine === this.#seq) {
        this.error ??= String(e);
      }
    }
  }

  cancel() {
    if (this.cancelling) {
      return;
    }
    this.cancelling = true;
    cancelTask(this.#repoId).catch((e) => {
      this.cancelling = false;
      this.error = String(e);
    });
  }

  setLevel(pack: Pack, level: Level) {
    if (!this.draft) {
      return;
    }
    const now = levelIn(this.draft, pack.path);
    if (now !== level) {
      const verb = raises(now, level) ? "Downloading" : "Saving";
      this.#choose(withLevel(this.draft, pack.path, level), `${verb} ${packName(pack)}…`, pack.path);
    }
  }

  switchScene({ path, build }: Pick<SceneShare, "path" | "build">, on: boolean) {
    if (this.draft) {
      this.#choose(withScene(this.draft, path, on, build), on ? `Downloading what ${stem(path)} uses…` : "Saving…");
    }
  }

  removeScene(path: string) {
    if (this.draft) {
      this.#choose(withoutScene(this.draft, path), "Saving…");
    }
  }

  /** Keeps a file or folder of `pack` on this PC. */
  keep(path: string, pack: string | null) {
    if (this.draft) {
      this.#choose(withKept(this.draft, path), `Downloading ${path}…`, pack);
    }
  }

  downloadScenes() {
    if (this.draft) {
      this.#choose(this.draft, "Downloading files for followed scenes…");
    }
  }

  free() {
    if (this.draft) {
      void this.#apply("Freeing space…", this.draft);
    }
  }

  makePartial() {
    if (this.draft) {
      void this.#apply("Removing unused files…", this.draft);
    }
  }

  downloadAll() {
    void this.#apply("Downloading every LFS file…", null);
  }

  /** Packs shown now are no longer new next time. */
  saveSeen() {
    if (!this.plan?.partial || !this.draft) {
      return;
    }
    const seen = withSeen(this.draft, this.plan);
    if (seen !== this.draft) {
      lfsPartialSaveSeen(this.#repoId, seen.seen).catch((e) => console.error("LFS downloads: saving seen packs:", e));
    }
  }
}
