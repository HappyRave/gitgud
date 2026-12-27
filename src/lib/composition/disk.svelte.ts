import { repoDiskSpace, type DiskSpace } from "$lib/api";

export interface DiskReading {
  measuring: boolean;
  space: DiskSpace | null;
  error: string | null;
}

const NONE: DiskReading = { measuring: false, space: null, error: null };

/** What repos take on disk, each measured only when asked and kept under its own id. */
export class DiskReadings {
  #byRepo = $state.raw<ReadonlyMap<number, DiskReading>>(new Map());

  of(repoId: number): DiskReading {
    return this.#byRepo.get(repoId) ?? NONE;
  }

  async measure(repoId: number) {
    const before = this.of(repoId);
    if (before.measuring) {
      return;
    }
    this.#set(repoId, { ...before, measuring: true, error: null });
    try {
      this.#set(repoId, { measuring: false, space: await repoDiskSpace(repoId), error: null });
    } catch (e) {
      this.#set(repoId, { measuring: false, space: before.space, error: String(e) });
    }
  }

  #set(repoId: number, reading: DiskReading) {
    this.#byRepo = new Map(this.#byRepo).set(repoId, reading);
  }
}
