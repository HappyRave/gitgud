import { cancelClone, cloneRepo, onCloneProgress, type Progress } from "$lib/api";
import { failure } from "$lib/failure";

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
  progress = $state<Progress | null>(null);

  /** The cloned path, or `null` when cancelled. Throws git's message on failure. */
  async run(request: CloneRequest): Promise<string | null> {
    if (this.running) {
      throw new Error("a clone is already in progress");
    }
    this.running = request;
    this.progress = null;
    let stop: (() => void) | undefined;
    try {
      stop = await onCloneProgress((p) => (this.progress = p));
      return await cloneRepo(request.url, request.dest, request.folderPath, request.longPaths, request.lfsPartial);
    } catch (err) {
      if (failure(err).kind === "cancelled") {
        return null;
      }
      throw err;
    } finally {
      stop?.();
      this.running = null;
      this.progress = null;
    }
  }

  cancel() {
    return cancelClone();
  }
}

export const cloneTask = new CloneTask();
