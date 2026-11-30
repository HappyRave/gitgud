import type { Change } from "$lib/api";

/** The one-letter mark of a file change, as git prints it. */
export const CHANGE_LETTER: Record<Change, string> = { added: "A", modified: "M", deleted: "D", typeChange: "T" };
