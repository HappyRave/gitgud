import type { BinaryMeta } from "$lib/api";
import type { FetchLfs } from "$lib/lfs/fetch.svelte";
import type { ModelSide } from "$lib/model/open";

/** What `FilePreview` gives every viewer. */
export interface ViewerProps {
  repoId: number;
  /** The asset itself, never its `.meta`. */
  path: string;
  /** The earlier version, or null for a new file. */
  before?: ModelSide | null;
  after: ModelSide;
  bust?: number;
  meta?: BinaryMeta | null;
  onfetch?: FetchLfs;
}
