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
    explanation: "library.json is damaged and was left unchanged. Repair or delete it, then restart gitgud.",
    fix: { id: "libraryFolder", label: "Open its folder" },
  },
  remoteAhead: {
    title: "Remote has newer commits",
    explanation: "The remote branch has commits not in the local branch. Pull before pushing.",
    concept: "Push rejected",
    fix: { id: "pull", label: "Pull now" },
  },
  pushRejected: {
    title: "Push rejected by remote",
    explanation: "The remote branch changed since the last fetch. Fetch, or force push with lease.",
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
    explanation: "`.git/index.lock` exists. Wait for the running Git process to finish, or delete the file if none is running.",
    concept: "Lock file",
  },
  refLocked: {
    title: "Branch reference lock failed",
    explanation: "The branch name conflicts with another branch or a stale lock. Fetch with prune to remove stale references.",
    concept: "Ref lock",
    fix: { id: "fetchPrune", label: "Fetch & prune" },
  },
  editsInTheWay: {
    title: "Uncommitted edits block this switch or merge",
    explanation: "Local changes to these files would be overwritten. Commit or stash them first.",
    concept: "Dirty working copy",
    fix: { id: "stash", label: "Stash changes…" },
  },
  newFilesInTheWay: {
    title: "Untracked files would be overwritten",
    explanation: "Untracked files share paths with the target branch. Stash or move them first.",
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
    explanation: "No `.git` folder at this path. Check the path or locate the repository in the Library.",
  },
  detached: {
    title: "Detached HEAD cannot push directly",
    explanation: "HEAD is not on a branch. Create a branch before pushing.",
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
    explanation: "Git refuses to delete a branch with unmerged commits. Use Force delete to remove it.",
    concept: "Unmerged branch",
  },
  fileGone: {
    title: "File not found",
    explanation: "It was moved, renamed or deleted. The list has been refreshed.",
  },
  unknownRevision: {
    title: "Branch or commit wasn't found",
    explanation: "The reference doesn't exist. Fetch to update the list.",
    fix: { id: "fetch", label: "Fetch remotes" },
  },
  submoduleChanged: {
    title: "Submodule has local changes",
    explanation: "Commit, stash or discard the submodule's changes before switching.",
    concept: "Submodule",
  },
  lfs: {
    title: "Git LFS transfer or pointer error",
    explanation: "Download or smudge failed. Check the network, credentials and git-lfs installation.",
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
    explanation: "The folder belongs to another Windows account. Add it to safe.directory to allow access.",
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
