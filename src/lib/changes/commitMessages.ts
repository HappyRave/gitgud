const HISTORY_KEY = "gitgud.commit.history";
export const HISTORY_MAX = 500;

interface Sent {
  message: string;
  /** The repo's root folder it was committed in. */
  root: string;
}

const drafts = new Map<number, string>();

/** The message typed in a repo's commit box, kept while the box is closed. */
export function draftOf(repoId: number | undefined): string {
  return repoId === undefined ? "" : (drafts.get(repoId) ?? "");
}

export function keepDraft(repoId: number | undefined, message: string) {
  if (repoId === undefined) {
    return;
  }
  if (message === "") {
    drafts.delete(repoId);
  } else {
    drafts.set(repoId, message);
  }
}

export function clearDraft(repoId: number) {
  drafts.delete(repoId);
}

function readSent(): Sent[] {
  const raw = localStorage.getItem(HISTORY_KEY);
  if (raw === null) {
    return [];
  }
  try {
    const list: unknown = JSON.parse(raw);
    if (!Array.isArray(list)) {
      throw new Error("not a list");
    }
    return list.filter((s): s is Sent => typeof s?.message === "string" && typeof s?.root === "string");
  } catch (err) {
    console.error("commit message history:", err);
    return [];
  }
}

/** Messages committed through gitgud, newest first: in `root` only, or in every repo when null. */
export function sentMessages(root: string | null): string[] {
  const messages = readSent()
    .filter((s) => root === null || s.root === root)
    .map((s) => s.message);
  return [...new Set(messages)];
}

export function rememberSent(message: string, root: string) {
  if (message.trim() === "") {
    return;
  }
  const rest = readSent().filter((s) => s.message !== message || s.root !== root);
  try {
    localStorage.setItem(HISTORY_KEY, JSON.stringify([{ message, root }, ...rest].slice(0, HISTORY_MAX)));
  } catch (err) {
    // Storage full: the commit itself went through.
    console.error("commit message history:", err);
  }
}
