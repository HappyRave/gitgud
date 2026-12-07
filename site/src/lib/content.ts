import type { RailRow } from "./rail";

export type Row = RailRow & { id: string; title: string; hash: string; refs?: [name: string, lane: number][] };

export const SUB =
  "gitgud is a free, open-source Git client for Windows. A clear history, easy staging and real git underneath, with a few things under the hood you'll be glad of.";

/** The home page's History pane, top to bottom. Lane 1 is the Unity branch. */
export const HOME_ROWS: Row[] = [
  { id: "download", title: "Get gitgud", hash: "", wip: true },
  { id: "intro", title: "Git, at a glance", hash: "a1f3c09", refs: [["main", 0]] },
  { id: "simple", title: "Everything you do every day", hash: "3b8dcd2" },
  { id: "fast", title: "Fast, and we measured it", hash: "8eae4aa" },
  { id: "intuitive", title: "Knows what you mean", hash: "419e085" },
  { id: "hood", title: "And a lot under the hood", hash: "5aec60b" },
  { id: "unity", title: "Making games in Unity?", hash: "c4e2a71", lane: 1, refs: [["unity", 1]] },
  { id: "initial", title: "Initial commit", hash: "0f15101" },
];

export const SIMPLE = [
  { title: "See the history", text: "Branches, tags and every commit in one graph. Find by message, author, hash or file.", shot: "history" },
  { title: "Stage and commit", text: "Files, hunks or single lines. Amend or sign off right from the commit box.", shot: "commit" },
  { title: "Sync", text: "Fetch, pull and push with real progress, speed and a cancel button.", shot: "sync" },
];

export const FAST: [string, string][] = [
  ["< 300 ms", "to open a 10,000-commit repo and draw it"],
  ["< 300 ms", "for an edit made in another tool to show up"],
  ["2 s", "to stage 9,000 files"],
  ["Lean LFS", "big LFS repos download only the files you use"],
];

export const INTUITIVE: [string, string][] = [
  ["Ctrl+K does anything", "and shows the git command behind each action."],
  ["Conflicts, predicted", "before a merge, rebase or cherry-pick runs."],
  ["Errors in plain English", "instead of git's wall of text."],
  ["Real git underneath", "hooks, signing and credentials work as in your terminal."],
];

export const HOOD: [string, string][] = [
  ["History", "history editing plan, compare any two, file history and blame, tags, stacked branches"],
  ["Merging", "three-column resolve, an arrow per hunk, every step undoable"],
  ["Previews", "images (PSD, EXR, DDS…), 3D models, audio, video, PDF, fonts, CSV / JSON"],
  ["Many repos", "a Library with folders and smart filters; your GitHub and Bitbucket repos in Clone"],
  ["Remotes", "overlap radar, SSH keys managed, PR links"],
  ["Safety", "Ctrl+Z for every local action, discarded files included"],
  ["Agents", "coding agents propose changes over CLI / MCP; you approve"],
];

export const UNITY = [
  "Prefabs and scenes merged property by property",
  "Prefabs, scenes and models previewed in 3D",
  "Partial LFS: only what your scenes use",
  ".meta files kept with their assets",
  "Smart Merge set up for you",
  "LFS locks",
];
