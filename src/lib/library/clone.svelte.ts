import { cancelClone, cloneRepo, type Progress } from "$lib/api";
import { failure } from "$lib/failure";
import { jobCenter } from "$lib/jobs/center.svelte";

export interface CloneRequest {
  url: string;
  dest: string;
  folderPath: string | null;
  longPaths: boolean;
  lfsPartial: boolean;
}

/** The one clone that can run at a time; it outlives the dialog that started it. */
class CloneTask {
  running = $state<CloneRequest | null>(null);
  #progress = $derived(this.running ? (jobCenter.live.find((j) => j.kind === "clone")?.progress ?? null) : null);

  get progress(): Progress | null {
    return this.#progress;
  }

  /** The cloned path, or `null` when cancelled. Throws git's message on failure. */
  async run(request: CloneRequest): Promise<string | null> {
    if (this.running) {
      throw new Error("a clone is already in progress");
    }
    this.running = request;
    try {
      return await cloneRepo(request.url, request.dest, request.folderPath, request.longPaths, request.lfsPartial);
    } catch (err) {
      if (failure(err).kind === "cancelled") {
        return null;
      }
      throw err;
    } finally {
      this.running = null;
    }
  }

  cancel() {
    return cancelClone();
  }
}

export const cloneTask = new CloneTask();
