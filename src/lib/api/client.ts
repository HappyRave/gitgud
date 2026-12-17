import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { failure } from "$lib/failure";
import type { BackendCommands, ByteProgress_Serialize, FetchManyProgress_Serialize, Progress_Serialize } from "./bindings";
import type { RepoNews } from "./repo";

export type { ByteProgress_Serialize as ByteProgress, FetchManyProgress_Serialize as FetchManyProgress, Progress_Serialize as Progress } from "./bindings";

export type TaskOp = "fetch" | "pull" | "push" | "lfs";

export interface WindowCommands {
  "plugin:window|set_title": { args: { label: string; value: string }; result: null };
  "plugin:window|minimize": { args: { label: string }; result: null };
  "plugin:window|toggle_maximize": { args: { label: string }; result: null };
  "plugin:window|close": { args: { label: string }; result: null };
  "plugin:window|is_maximized": { args: { label: string }; result: boolean };
  "plugin:dialog|open": {
    args: { options: { directory: boolean; title: string; filters?: { name: string; extensions: string[] }[] } };
    result: string | null;
  };
}

/** Every command the frontend invokes: its arguments and its Ok value. Its errors reach callers as `Failure`s. */
export type Commands = BackendCommands & WindowCommands;

export function call<K extends keyof Commands>(cmd: K, args?: Commands[K]["args"]): Promise<Commands[K]["result"]> {
  return invoke<Commands[K]["result"]>(cmd, args).catch((err) => {
    throw failure(err);
  });
}

/** Names the open repo in the taskbar and Alt+Tab. */
export const setWindowTitle = (value: string) => call("plugin:window|set_title", { label: "main", value });
export const minimizeWindow = () => call("plugin:window|minimize", { label: "main" });
export const toggleMaximizeWindow = () => call("plugin:window|toggle_maximize", { label: "main" });
export const closeWindow = () => call("plugin:window|close", { label: "main" });
export const isWindowMaximized = () => call("plugin:window|is_maximized", { label: "main" });

/** Native folder picker; `null` when cancelled. */
export const pickFolder = (title = "Open repository") => open({ directory: true, title });

/** Native picker for a git executable; `null` when cancelled. */
export const pickGitExe = () =>
  open({ directory: false, title: "Choose git.exe", filters: [{ name: "git", extensions: ["exe"] }] });

export const openExternalUrl = (url: string) => call("open_external_url", { url });
/** A Windows notification. */
export const notify = (title: string, body: string) => call("notify", { title, body });

/**
 * Calls `handler` with a repo id when its files or refs change outside gitgud, and the working
 * copy's changed-file count when the backend read it. Resolves to an unsubscribe.
 */
export const onRepoChanged = (handler: (id: number, changes: number | null) => void) =>
  listen<{ id: number; changes: number | null }>("repo-changed", (e) => handler(e.payload.id, e.payload.changes));
/** Calls `handler` with what the backend's work on the shown repo found. Resolves to an unsubscribe. */
export const onRepoNews = (handler: (news: RepoNews) => void) => listen<RepoNews>("repo-news", (e) => handler(e.payload));
export const onFetchManyProgress = (handler: (progress: FetchManyProgress_Serialize) => void) =>
  listen<FetchManyProgress_Serialize>("fetch-many-progress", (e) => handler(e.payload));

type _CheckProgressTypes = [ByteProgress_Serialize, Progress_Serialize];
