import type { Failure, FailureKind } from "./failure";

/** `retry` runs the failed network action again, so only its host can offer it. */
export type FixId = "retry" | "pull" | "fetch" | "fetchPrune" | "stash" | "settings" | "abortMerge" | "libraryFolder";

export interface ExplainedError {
  title: string;
  explanation: string;
  concept?: string;
  fix?: { id: FixId; label: string };
}

/** The kinds that aren't here say it best in their own message. */
const EXPLAINED: Partial<Record<FailureKind, ExplainedError>> = {
  libraryDamaged: {
    title: "Your Library can't be read",
    explanation: "Its file is damaged, so no repository is listed. gitgud won't change it: repair or remove it, then restart.",
    fix: { id: "libraryFolder", label: "Open its folder" },
  },
  remoteAhead: {
    title: "Remote has newer commits",
    explanation: "The remote branch moved ahead since your last fetch. Pull to bring in those commits before pushing.",
    concept: "Push rejected",
    fix: { id: "pull", label: "Pull now" },
  },
  pushRejected: {
    title: "Push rejected by remote",
    explanation: "The remote branch doesn't match what you last fetched. Fetch updates first or use Push… with lease.",
    concept: "Push rejected",
    fix: { id: "fetch", label: "Fetch remotes" },
  },
  signIn: {
    title: "Authentication failed",
    explanation: "Git couldn't authenticate with the remote. Check your credential manager sign-in or access token.",
    concept: "Credentials",
  },
  sshAccess: {
    title: "SSH access failed",
    explanation: "The remote rejected your SSH key or doesn't know this host key yet.",
    concept: "SSH auth",
  },
  indexLocked: {
    title: "Another Git process is holding the repository lock",
    explanation: "A running Git tool (or an interrupted crash) left `.git/index.lock` behind. Wait for it to finish, or remove that stale lock file if nothing is running.",
    concept: "Lock file",
  },
  refLocked: {
    title: "Branch reference lock failed",
    explanation: "A local or remote branch name conflicts with another folder-prefixed branch or stale lock. Fetching with prune usually cleans it up.",
    concept: "Ref lock",
    fix: { id: "fetchPrune", label: "Fetch & prune" },
  },
  editsInTheWay: {
    title: "Uncommitted edits block this switch or merge",
    explanation: "Switching or merging would overwrite files you modified locally. Stash them safely first (undoable later).",
    concept: "Dirty working copy",
    fix: { id: "stash", label: "Stash changes…" },
  },
  newFilesInTheWay: {
    title: "Untracked files would be overwritten",
    explanation: "New files on disk share paths with the target branch. Stash (with untracked files) or move them aside first.",
    concept: "Untracked files",
    fix: { id: "stash", label: "Stash with untracked…" },
  },
  noIdentity: {
    title: "Git identity not configured",
    explanation: "Set your name and email so commits record an author.",
    concept: "user.name / user.email",
    fix: { id: "settings", label: "Configure identity…" },
  },
  notARepo: {
    title: "Not a Git repository",
    explanation: "That folder has no `.git` history or moved away. Check the path or locate it in the Library.",
  },
  detached: {
    title: "Detached HEAD cannot push directly",
    explanation: "You're viewing a commit rather than a branch. Create a branch first so new work isn't left unattached.",
    concept: "Detached HEAD",
  },
  conflicts: {
    title: "Unresolved merge conflicts",
    explanation: "Resolve every conflicted file in Working Copy before continuing or switching branches.",
    concept: "Merge conflict",
    fix: { id: "abortMerge", label: "Abort merge" },
  },
  noUpstream: {
    title: "No upstream branch configured",
    explanation: "This branch isn't tracking a remote branch yet. Fetch remotes or push and set upstream.",
    concept: "Tracking branch",
    fix: { id: "fetch", label: "Fetch remotes" },
  },
  unreachable: {
    title: "Can't reach the remote",
    explanation: "Check your connection or VPN.",
    fix: { id: "retry", label: "Retry" },
  },
  notFullyMerged: {
    title: "Branch has unmerged commits",
    explanation: "Deleting it normally refuses so work isn't lost; force delete if you genuinely meant to drop it.",
    concept: "Unmerged branch",
  },
  fileGone: {
    title: "That file isn't there any more",
    explanation: "It was moved, renamed or deleted since the list was read. The list now shows what's on disk: try again from there.",
  },
  unknownRevision: {
    title: "Branch or commit wasn't found",
    explanation: "That reference no longer exists or was mistyped. Fetching brings the latest list.",
    fix: { id: "fetch", label: "Fetch remotes" },
  },
  submoduleChanged: {
    title: "Submodule has local changes",
    explanation: "A nested submodule folder is dirty. Commit, stash, or discard changes inside it before switching.",
    concept: "Submodule",
  },
  lfs: {
    title: "Git LFS transfer or pointer error",
    explanation: "Git LFS couldn't download or smudge a large asset. Check network/auth and that git-lfs is installed.",
    concept: "Git LFS",
    fix: { id: "settings", label: "Check diagnostics…" },
  },
  inProgress: {
    title: "An operation is already in progress",
    explanation: "Finish or abort the active merge, rebase, cherry-pick, or revert before starting another operation.",
    fix: { id: "abortMerge", label: "Abort operation" },
  },
  nothingStaged: {
    title: "Nothing staged to commit",
    explanation: "Stage one or more files or hunks in Working Copy before committing.",
  },
  ownership: {
    title: "Repository folder ownership mismatch",
    explanation: "Git blocked access because the folder owner differs from your Windows account. Mark it as safe in global git config if you trust it.",
    concept: "safe.directory",
  },
};

export function explainError(error: Failure): ExplainedError {
  const known = EXPLAINED[error.kind];
  if (known) {
    return error.host ? { ...known, title: `Can't reach ${error.host}` } : known;
  }
  const said = error.message.trim();
  const firstLine = said.split(/\r?\n/).find((l) => l.trim())?.trim() ?? said;
  return {
    title: "Action failed",
    explanation: firstLine.length > 180 ? `${firstLine.slice(0, 177)}…` : firstLine,
  };
}
