import type { MockContext, MockHandlers } from "./mockData";

export function mockLibraryHandlers(ctx: MockContext) {
  return {
    library_load: () => ctx.mockLib,
    library_reveal: () => null,
    library_find_repos: () => ({
      places: ["Documents\\Projects", "Documents\\GitHub", "Sourcetree"],
      repos: [
        { name: "boat", path: "C:\\Users\\max\\Documents\\Projects\\boat", shown: "Documents\\Projects\\boat" },
        { name: "hyperdash", path: "C:\\Users\\max\\Documents\\GitHub\\hyperdash", shown: "Documents\\GitHub\\hyperdash" },
        { name: "mission-z-2", path: "D:\\Work\\mission-z-2", shown: "D:\\Work\\mission-z-2" },
        { name: "old-jam", path: "C:\\Users\\max\\Documents\\Projects\\old-jam", shown: "Documents\\Projects\\old-jam" },
        { name: "playfield", path: "D:\\Work\\playfield", shown: "D:\\Work\\playfield" },
      ],
    }),
    library_summaries: () => ctx.mockLib.repos.map((r) => r.cached!).filter(Boolean),
    library_mutate: ({ op }) => {
      switch (op.kind) {
        case "addRepos":
          for (const e of op.entries) {
            ctx.mockLib = {
              ...ctx.mockLib,
              repos: [
                ...ctx.mockLib.repos,
                {
                  id: `r-${Date.now()}`,
                  name: e.name ?? e.path.split(/[\\/]/).pop() ?? e.path,
                  path: e.path,
                  folderId: null,
                  pinned: false,
                  order: ctx.mockLib.repos.length,
                  lastOpened: null,
                  cached: null,
                },
              ],
              undoAction: "Add repository",
            };
          }
          return ctx.mockLib;
        case "removeRepo":
          ctx.mockLib = { ...ctx.mockLib, repos: ctx.mockLib.repos.filter((r) => r.id !== op.id), undoAction: "Remove repository" };
          return ctx.mockLib;
        case "locateRepo":
          ctx.mockLib = {
            ...ctx.mockLib,
            repos: ctx.mockLib.repos.map((r) => (r.id === op.id ? { ...r, path: op.newPath } : r)),
            undoAction: "Locate repository",
          };
          return ctx.mockLib;
        case "moveRepo":
          ctx.mockLib = {
            ...ctx.mockLib,
            repos: ctx.mockLib.repos.map((r) => (r.id === op.id ? { ...r, folderId: op.folderId ?? null, order: op.order } : r)),
            undoAction: "Move repository",
          };
          return ctx.mockLib;
        case "pinRepo":
          ctx.mockLib = {
            ...ctx.mockLib,
            repos: ctx.mockLib.repos.map((r) => (r.id === op.id ? { ...r, pinned: op.pinned } : r)),
            undoAction: op.pinned ? "Pin" : "Unpin",
          };
          return ctx.mockLib;
        case "createFolder":
          ctx.mockLib = {
            ...ctx.mockLib,
            folders: [...ctx.mockLib.folders, { id: `f-${Date.now()}`, name: op.name, parentId: op.parentId ?? null, order: ctx.mockLib.folders.length }],
            undoAction: `Create folder ${op.name}`,
          };
          return ctx.mockLib;
        case "renameFolder":
          ctx.mockLib = {
            ...ctx.mockLib,
            folders: ctx.mockLib.folders.map((f) => (f.id === op.id ? { ...f, name: op.name } : f)),
            undoAction: `Rename folder`,
          };
          return ctx.mockLib;
        case "deleteFolder":
          ctx.mockLib = { ...ctx.mockLib, folders: ctx.mockLib.folders.filter((f) => f.id !== op.id), undoAction: "Delete folder" };
          return ctx.mockLib;
        case "moveFolder":
          ctx.mockLib = {
            ...ctx.mockLib,
            folders: ctx.mockLib.folders.map((f) => (f.id === op.id ? { ...f, parentId: op.parentId ?? null, order: op.order } : f)),
            undoAction: "Move folder",
          };
          return ctx.mockLib;
        case "applyScan":
          ctx.mockLib = { ...ctx.mockLib, repos: ctx.mockLib.repos.filter((r) => !op.removeIds.includes(r.id)), undoAction: "Rescan" };
          return ctx.mockLib;
        case "undo":
        case "redo":
          return ctx.mockLib;
      }
    },
    library_save_tabs: ({ tabs }) => {
      ctx.mockLib = { ...ctx.mockLib, tabs: { openPaths: tabs.openPaths, activePath: tabs.activePath ?? null } };
      return null;
    },
    library_scan: ({ target }) => {
      if (target.kind === "folder") {
        return {
          root: target.root,
          totalFound: 1,
          elapsedMs: 12,
          groups: [
            {
              dir: target.root,
              suggestedFolder: "Projects",
              repos: [{ name: "sample-game", path: `${target.root}/sample-game`, alreadyInLibrary: false }],
            },
          ],
          gone: [],
        };
      }
      const inFolder = ctx.mockLib.repos.filter((r) => r.folderId === target.folderId);
      return {
        root: "C:/Work",
        totalFound: 1,
        elapsedMs: 9,
        groups: [
          {
            dir: "C:/Work",
            suggestedFolder: ctx.mockLib.folders.find((f) => f.id === target.folderId)?.name ?? "Work",
            repos: [{ name: "new-jam", path: "C:/Work/new-jam", alreadyInLibrary: false }],
          },
        ],
        gone: inFolder.slice(0, 1).map((r) => ({ id: r.id, name: r.name, path: r.path })),
      };
    },
    clone_repo: ({ dest }) => dest,
    cancel_clone: () => true,
    remote_repos: ({ host, login }) => {
      if (host === "github" && login === "saved") {
        return { host, access: "signedOut", account: null, repos: [] };
      }
      const owner = host === "github" ? "max" : "j2studio";
      const names = host === "github" ? ["boat", "dotfiles", "gitgud"] : ["3d-parts", "playfield", "hyperdash", "mission-z-2", "tablet-the-vex"];
      const repos = names.map((name, i) => ({
        fullName: `${owner}/${name}`,
        httpsUrl: host === "github" ? `https://github.com/${owner}/${name}.git` : `https://max-j2@bitbucket.org/${owner}/${name}.git`,
        sshUrl: host === "github" ? `git@github.com:${owner}/${name}.git` : `git@bitbucket.org:${owner}/${name}.git`,
        description: name === "playfield" ? "Arcade playfield" : "",
        private: name !== "dotfiles",
        updated: new Date(Date.now() - (i + 1) * 86_400_000 * (host === "github" ? 3 : 1)).toISOString(),
      }));
      return { host, access: "listed", account: host === "github" ? "max" : "max-j2", repos };
    },
    fetch_many: () => ctx.mockLib.repos.map((r) => r.cached!).filter(Boolean),
  } satisfies MockHandlers;
}
