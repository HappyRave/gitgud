import {
  fetchMany,
  launchPath,
  libraryAddRepos,
  libraryApplyScan,
  libraryLoad,
  libraryLocateRepo,
  libraryRescanFolder,
  librarySaveTabs,
  librarySummaries,
  onFetchManyProgress,
  pickFolder,
  scanFolder,
  type AddRepoEntry,
  type LibraryRepo,
  type LibrarySnapshot,
  type RepoSummary,
  type ScanResult,
} from "$lib/api";
import { Activities } from "$lib/activities.svelte";
import { type Failure, failure } from "$lib/failure";
import { repoName } from "$lib/text";
import { whatsNew } from "$lib/updates/whatsNew.svelte";
import { cloneTask, type CloneRequest } from "./clone.svelte";
import { folderPathLabel, pathKey, samePath } from "./filter";
import { OpenTabs } from "./openTabs.svelte";

const EMPTY: LibrarySnapshot = {
  version: 1,
  folders: [],
  repos: [],
  tabs: { openPaths: [], activePath: null },
  undoAction: null,
  redoAction: null,
};

/** The most repos whose status one read asks for. */
const SUMMARIES_AT_ONCE = 30;
const FETCH_ERRORS_TOLD = 3;

/** The Library as the app sees it: its folders and repos, the open tabs, and what runs on them. */
export class Library {
  snapshot = $state.raw<LibrarySnapshot>(EMPTY);
  /** It was read: before that, none listed isn't an empty one. */
  ready = $state(false);
  /** Why its file couldn't be read; the file stays as it is until the app restarts. */
  unreadable = $state.raw<Failure | null>(null);
  /** The last thing that failed outside a repo tab. */
  error = $state.raw<Failure | null>(null);
  readonly tabs = new OpenTabs(
    () => this.snapshot.repos,
    () => this.#saveTabs(),
  );
  scanning = $state(false);
  fetching = $state(false);
  /** What a scan found, to pick from; `rescanOf` is the Library folder it was a rescan of. */
  scanned = $state.raw<{ found: ScanResult; rescanOf: string | null } | null>(null);
  /** The clone dialog, while open. */
  cloning = $state.raw<{ error: string | null } | null>(null);

  readonly #activities = new Activities();
  readonly #beforeOpen: () => void;
  #fetchErrors: string[] = [];
  /** Repos whose first status was asked for, by path key. */
  readonly #asked = new Set<string>();

  /** `beforeOpen` runs before a repo opens or a folder to scan is picked. */
  constructor(beforeOpen: () => void = () => {}) {
    this.#beforeOpen = beforeOpen;
  }

  /** What the status strip shows a bar for. */
  get busy(): string | null {
    return this.#activities.label;
  }

  report = (err: unknown) => {
    this.error = failure(err);
  };

  activity = <T>(label: string, run: () => Promise<T>): Promise<T> => this.#activities.run(label, run);

  /** Reads the Library, then opens the repo gitgud was started on, else the last run's tabs. */
  async load() {
    const [launch, saved] = await Promise.allSettled([launchPath(), libraryLoad()]);
    if (saved.status === "fulfilled") {
      this.snapshot = saved.value;
    } else {
      this.unreadable = failure(saved.reason);
    }
    this.ready = true;
    if (launch.status === "fulfilled" && launch.value) {
      this.open(launch.value);
    } else if (this.snapshot.tabs.openPaths.length > 0) {
      this.tabs.restore(this.snapshot.tabs);
    }
  }

  /** Ends with the returned function. */
  follow(): Promise<() => void> {
    return onFetchManyProgress((p) => {
      if (this.fetching && p.error) {
        this.#fetchErrors.push(`${repoName(p.path)}: ${p.error}`);
      }
    });
  }

  /** Shows what `run`, a change to the Library, answers with. */
  async change(run: () => Promise<LibrarySnapshot>, label?: string) {
    try {
      this.snapshot = await (label ? this.activity(label, run) : run());
    } catch (err) {
      this.report(err);
    }
  }

  open = (path: string) => {
    this.#beforeOpen();
    this.error = null;
    whatsNew.shown = false;
    this.tabs.open(path);
  };

  openFailed(path: string, error: Failure) {
    if (!this.tabs.isActive(path)) {
      console.error(`open ${path} behind the shown tab:`, error);
      this.tabs.unload(path);
      return;
    }
    this.error = error;
    this.tabs.drop(path);
  }

  /** Asks for a repo's folder, opens it, and lists it under `folderId`. */
  async add(folderId: string | null = null) {
    const path = await pickFolder();
    if (!path) {
      return;
    }
    this.open(path);
    if (!this.unreadable && !this.snapshot.repos.some((r) => samePath(r.path, path))) {
      const folderPath = folderId ? folderPathLabel(this.snapshot.folders, folderId) : null;
      await this.change(() => libraryAddRepos([{ path, folderPath }]));
    }
  }

  async scan() {
    if (this.scanning) {
      return;
    }
    this.#beforeOpen();
    const root = await pickFolder("Scan folder for Git repositories");
    if (root) {
      await this.#scan("Scanning folder…", () => scanFolder(root));
    }
  }

  /** Scans the disk folder behind Library folder `folderId`: new repos, repos gone from disk. */
  async rescan(folderId: string) {
    if (!this.scanning) {
      await this.#scan("Rescanning folder…", () => libraryRescanFolder(folderId), folderId);
    }
  }

  async applyScan(entries: AddRepoEntry[], removeIds: string[]) {
    this.scanned = null;
    await this.change(
      () => (removeIds.length > 0 ? libraryApplyScan(entries, removeIds) : libraryAddRepos(entries)),
      "Updating library…",
    );
  }

  /** Asks where a repo gone from disk is now. */
  async locate(id: string) {
    const picked = await pickFolder("Locate moved repository");
    if (picked) {
      await this.change(() => libraryLocateRepo(id, picked), "Locating repository…");
    }
  }

  /** Reads the status of those of `repos` that never had one, once each unless it fails. */
  async readMissing(repos: LibraryRepo[]) {
    const listed = new Set(this.snapshot.repos.map((r) => pathKey(r.path)));
    for (const key of this.#asked) {
      if (!listed.has(key)) {
        this.#asked.delete(key);
      }
    }
    const paths = repos
      .filter((r) => !r.cached && !this.#asked.has(pathKey(r.path)))
      .slice(0, SUMMARIES_AT_ONCE)
      .map((r) => r.path);
    if (paths.length === 0) {
      return;
    }
    paths.forEach((p) => this.#asked.add(pathKey(p)));
    try {
      this.#applySummaries(await this.activity("Refreshing visible statuses…", () => librarySummaries(paths)));
    } catch (err) {
      paths.forEach((p) => this.#asked.delete(pathKey(p)));
      this.report(err);
    }
  }

  async fetch(paths: string[]) {
    if (paths.length === 0 || this.fetching) {
      return;
    }
    this.error = null;
    this.#fetchErrors = [];
    this.fetching = true;
    try {
      this.#applySummaries(await fetchMany(paths));
    } catch (err) {
      const error = failure(err);
      if (error.kind !== "cancelled") {
        this.error = error;
      }
    } finally {
      this.fetching = false;
      const errors = this.#fetchErrors;
      if (errors.length > 0 && !this.error) {
        const extra = errors.length > FETCH_ERRORS_TOLD ? ` (+${errors.length - FETCH_ERRORS_TOLD} more)` : "";
        this.report(`Fetch failed for ${errors.slice(0, FETCH_ERRORS_TOLD).join("; ")}${extra}`);
      }
    }
  }

  openClone() {
    this.cloning = { error: null };
  }

  closeClone() {
    this.cloning = null;
  }

  async clone(request: CloneRequest) {
    this.openClone();
    try {
      const cloned = await cloneTask.run(request);
      if (cloned === null) {
        return;
      }
      this.closeClone();
      // Opened first: opening clears the error a Library that can't be read again tells.
      this.open(cloned);
      await this.change(libraryLoad);
    } catch (err) {
      if (this.cloning) {
        this.cloning = { error: String(err) };
      } else {
        this.report(err);
      }
    }
  }

  async #scan(label: string, run: () => Promise<ScanResult>, folderId: string | null = null) {
    this.scanning = true;
    try {
      const found = await this.activity(label, run);
      this.scanned = { found, rescanOf: folderId && folderPathLabel(this.snapshot.folders, folderId) };
    } catch (err) {
      this.report(err);
    } finally {
      this.scanning = false;
    }
  }

  #applySummaries(summaries: RepoSummary[]) {
    if (summaries.length === 0) {
      return;
    }
    const byKey = new Map(summaries.map((s) => [pathKey(s.path), s]));
    this.snapshot = {
      ...this.snapshot,
      repos: this.snapshot.repos.map((r) => {
        const cached = byKey.get(pathKey(r.path));
        return cached ? { ...r, cached } : r;
      }),
    };
    this.tabs.applySummaries(byKey);
  }

  #saveTabs() {
    if (!this.ready || this.unreadable) {
      return;
    }
    librarySaveTabs({ openPaths: this.tabs.list.map((t) => t.path), activePath: this.tabs.activePath }).catch((err) =>
      console.error("save tabs:", err),
    );
  }
}
