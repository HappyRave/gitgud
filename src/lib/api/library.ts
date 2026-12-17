import type { AddRepoEntry_Deserialize, OpenTabState_Serialize } from "./bindings";
import { call } from "./client";

export type {
  AddRepoEntry_Deserialize as AddRepoEntry,
  FoundRepos,
  GoneRepo,
  HostKind,
  LibraryFolder_Serialize as LibraryFolder,
  LibraryOp_Deserialize as LibraryOp,
  LibraryRepo_Serialize as LibraryRepo,
  LibrarySnapshot_Serialize as LibrarySnapshot,
  OpenTabState_Serialize as OpenTabState,
  RepoSummary_Serialize as RepoSummary,
  ScanGroup,
  ScanResult_Serialize as ScanResult,
  ScanTarget,
  ScannedRepo,
} from "./bindings";

export const libraryLoad = () => call("library_load", {});
/** Shows the Library's file in Explorer. */
export const libraryReveal = () => call("library_reveal", {});
/** The repositories already on this PC, for an empty Library. */
export const libraryFindRepos = () => call("library_find_repos", {});
export const librarySummaries = (paths: string[]) => call("library_summaries", { paths });
export const libraryAddRepos = (entries: AddRepoEntry_Deserialize[]) =>
  call("library_mutate", { op: { kind: "addRepos", entries } });
export const libraryRemoveRepo = (id: string) =>
  call("library_mutate", { op: { kind: "removeRepo", id } });
export const libraryLocateRepo = (id: string, newPath: string) =>
  call("library_mutate", { op: { kind: "locateRepo", id, newPath } });
export const libraryMoveRepo = (id: string, folderId: string | null, order: number) =>
  call("library_mutate", { op: { kind: "moveRepo", id, folderId, order } });
export const libraryPinRepo = (id: string, pinned: boolean) =>
  call("library_mutate", { op: { kind: "pinRepo", id, pinned } });
export const libraryCreateFolder = (name: string, parentId: string | null) =>
  call("library_mutate", { op: { kind: "createFolder", name, parentId } });
export const libraryRenameFolder = (id: string, name: string) =>
  call("library_mutate", { op: { kind: "renameFolder", id, name } });
export const libraryDeleteFolder = (id: string) =>
  call("library_mutate", { op: { kind: "deleteFolder", id } });
export const libraryMoveFolder = (id: string, parentId: string | null, order: number) =>
  call("library_mutate", { op: { kind: "moveFolder", id, parentId, order } });
export const librarySaveTabs = (tabs: OpenTabState_Serialize) => call("library_save_tabs", { tabs });
export const libraryUndo = () => call("library_mutate", { op: { kind: "undo" } });
export const libraryRedo = () => call("library_mutate", { op: { kind: "redo" } });
export const scanFolder = (root: string) => call("library_scan", { target: { kind: "folder", root } });
export const libraryRescanFolder = (folderId: string) =>
  call("library_scan", { target: { kind: "rescan", folderId } });
export const libraryApplyScan = (entries: AddRepoEntry_Deserialize[], removeIds: string[]) =>
  call("library_mutate", { op: { kind: "applyScan", entries, removeIds } });
export const cloneRepo = (url: string, dest: string, folderPath: string | null, longPaths: boolean, lfsPartial = false) =>
  call("clone_repo", { url, dest, folderPath, longPaths, lfsPartial });
export const cancelClone = () => call("cancel_clone", {});
export const fetchMany = (paths: string[]) => call("fetch_many", { paths });
