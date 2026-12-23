import type { GitInventory, RepoCache } from "$lib/api";
import { APP_VERSION } from "$lib/updates/version";
import type { MockContext, MockHandlers } from "./mockData";

export function mockSettingsHandlers(ctx: MockContext) {
  const mockCache = (root: string, gb: number): RepoCache => ({
    root,
    previewBytes: Math.round(gb * 1024 ** 3),
    previewModels: Math.round(gb * 2900),
    previewTextures: Math.round(gb * 520),
    previewGeometry: 0,
    unityBytes: gb ? 14.6e6 : 0,
    metaFiles: gb ? 31204 : 0,
  });

  const gitInv = (): GitInventory => {
    const system = {
      path: "C:/Program Files/Git/cmd/git.exe",
      version: "2.55.0.windows.2",
      error: null,
      lfsVersion: "3.7.0",
      lfsOk: true,
      credentialHelpers: ["manager"],
      credentialManager: "2.8.0",
    };
    const embedded = {
      path: "C:/Users/Max/AppData/Local/gitgud/resources/git/cmd/git.exe",
      version: "2.56.1.windows.1",
      error: null,
      lfsVersion: "3.8.1",
      lfsOk: true,
      credentialHelpers: ["manager"],
      credentialManager: "2.9.1",
    };
    const custom =
      ctx.gitChoice.mode === "custom" ? { ...system, path: ctx.gitChoice.path, version: "2.47.1", credentialManager: null } : null;
    const pick = ctx.gitChoice.mode === "embedded" ? embedded : (custom ?? system);
    const source = ctx.gitChoice.mode === "embedded" ? "bundled" : ctx.gitChoice.mode === "custom" ? "custom" : "system";
    return {
      choice: ctx.gitChoice,
      active: { path: pick.path, version: pick.version!.split(".windows")[0], source },
      activeError: null,
      system,
      embedded,
      custom,
      minGit: "2.45.2",
      settingsPath: "C:/Users/Max/AppData/Roaming/com.happyrave.gitgud/git.json",
    };
  };

  return {
    git_info: () => ({ path: "C:/Program Files/Git/cmd/git.exe", version: "2.56.1", source: "system" }),
    launch_path: () => (ctx.manyTabs > 1 ? null : ctx.opened().root),
    set_text_size: () => null,
    config_get_identity: ({ id }) => ({
      userName: id != null ? "Max Local" : "Max",
      userEmail: "max@example.invalid",
    }),
    config_set_identity: () => null,
    git_inventory: () => gitInv(),
    git_set_choice: ({ choice }) => {
      ctx.gitChoice = choice;
      return gitInv();
    },
    git_latest: () => ({ version: "2.56.1.windows.1", systemBehind: true }),
    git_update_system: () => ({ kind: "installerStarted", message: "" }),
    git_install_system: () => null,
    git_config_compare: () => [
      { scope: "system", key: "http.sslbackend", system: ["openssl"], embedded: ["schannel"], differs: true },
      { scope: "system", key: "core.editor", system: ["code --wait"], embedded: [], differs: true },
      { scope: "system", key: "core.autocrlf", system: ["true"], embedded: ["true"], differs: false },
      { scope: "global", key: "user.name", system: ["Max"], embedded: ["Max"], differs: false },
    ],
    git_check_remote: () => ({
      remote: "origin",
      url: "git@github.com:j2studio/boat.git",
      ok: true,
      elapsedMs: 412,
      message: null,
    }),
    remote_list: () => [
      {
        name: "origin",
        url: "https://github.com/j2studio/boat.git",
        pushUrl: null,
        transport: "https",
        swapped: "git@github.com:j2studio/boat.git",
        web: "https://github.com/j2studio/boat",
      },
    ],
    remote_mutate: ({ op }) => {
      if (op.kind === "setUrl") {
        return [{ name: op.name, url: op.url, pushUrl: null, transport: op.url.includes("://") ? "https" : "ssh", swapped: null, web: null }];
      }
      if (op.kind === "add") {
        return [{ name: op.name, url: op.url, pushUrl: null, transport: "ssh", swapped: null, web: null }];
      }
      if (op.kind === "rename") {
        return [{ name: op.to, url: "git@github.com:j2studio/boat.git", pushUrl: null, transport: "ssh", swapped: null, web: null }];
      }
      return [];
    },
    ssh_overview: () => ({
      client: "C:/Program Files/Git/usr/bin/ssh.exe",
      version: "OpenSSH_10.6p1, OpenSSL 3.5.9",
      dir: "C:/Users/max/.ssh",
      agent: false,
      keys: ["bitbucket_work", "github_2024"].map((name) => ({
        name,
        path: `C:/Users/max/.ssh/${name}`,
        kind: "ED25519",
        bits: 256,
        fingerprint: `SHA256:${name}`,
        comment: "max@example.invalid",
        passphrase: false,
        loaded: false,
        publicKey: `ssh-ed25519 AAAAC3Nza ${name}`,
      })),
      hosts: [
        { target: { user: "git", host: "ssh.bitbucket.org", port: null }, remotes: ["origin"], keys: [], configured: false, known: true },
        { target: { user: null, host: "github.com", port: null }, remotes: [], keys: ["github_2024"], configured: true, known: true },
      ],
    }),
    ssh_test: ({ key }) =>
      key === "bitbucket_work"
        ? { ok: true, unknownHost: false, message: "authenticated via ssh key." }
        : { ok: false, unknownHost: false, message: "git@ssh.bitbucket.org: Permission denied (publickey)." },
    ssh_scan_host: ({ target }) => [{ line: `${target.host} ssh-ed25519 AAAA`, kind: "ED25519", fingerprint: "SHA256:mockhost" }],
    ssh_configure: () => null,
    ssh_generate: ({ name, comment }) => ({
      name,
      path: `C:/Users/max/.ssh/${name}`,
      kind: "ED25519",
      bits: 256,
      fingerprint: `SHA256:${name}`,
      comment,
      passphrase: false,
      loaded: false,
      publicKey: `ssh-ed25519 AAAAC3Nza ${comment}`,
    }),
    app_stats: () => {
      ctx.mockTick += 1;
      const spike = ctx.mockTick % 25 > 18 ? 55 + ((ctx.mockTick * 37) % 40) : 0;
      return {
        cpu: Math.min(100, 1 + ((ctx.mockTick * 7) % 4) + spike),
        appBytes: 138e6,
        viewBytes: 296e6 + spike * 4e6,
        gitBytes: spike ? 24e6 : 0,
      };
    },
    repo_caches: ({ roots }) => roots.map((root) => ctx.mockCaches.get(root) ?? mockCache(root, 0.6 + (root.length % 7) / 10)),
    clear_repo_caches: ({ root }) => {
      ctx.mockCaches.set(root, mockCache(root, 0));
      return ctx.mockCaches.get(root)!;
    },
    cache_stats: () => ({
      guidIndexFile: "D:/Work/boat/.git/gitgud/guid-index",
      guidIndexBytes: 1_400_000,
      metaFiles: 5_210,
      commitScans: 3,
      metaBlobs: 5_302,
      modelInfos: 12,
      commitGraphPath: "D:/Work/boat/.git/objects/info/commit-graphs",
      commitGraphBytes: 620_000,
      lfsObjectsPath: "D:/Work/boat/.git/lfs/objects",
      previewCachePath: "D:/Work/boat/.git/gitgud/cache",
      previewModels: 18,
      previewTextures: 64,
      previewGeometry: 22,
      previewBytes: 212_000_000,
    }),
    clear_cache: () => ({
      guidIndexFile: "D:/Work/boat/.git/gitgud/guid-index",
      guidIndexBytes: 0,
      metaFiles: 0,
      commitScans: 0,
      metaBlobs: 0,
      modelInfos: 0,
      commitGraphPath: "D:/Work/boat/.git/objects/info/commit-graphs",
      commitGraphBytes: null,
      lfsObjectsPath: "D:/Work/boat/.git/lfs/objects",
      previewCachePath: "D:/Work/boat/.git/gitgud/cache",
      previewModels: 0,
      previewTextures: 0,
      previewGeometry: 0,
      previewBytes: 0,
    }),
    lfs_cache: ({ prune }) =>
      prune
        ? { objectCount: 2, totalBytes: 8_300_000, prunableCount: 0, prunableBytes: 0 }
        : { objectCount: 4, totalBytes: 12_500_000, prunableCount: 2, prunableBytes: 4_200_000 },
    ai_providers: () => ({ cliAvailable: ["claude"], configuredEnvKey: false }),
    ai_draft_commit_message: () => "Tune engine torque curve for rough waves",
    agent_setup: ({ target, withHooks }) => {
      const base =
        target === "claude"
          ? ".claude/skills/gitgud/SKILL.md"
          : target === "codex"
            ? ".codex/skills/gitgud/SKILL.md"
            : target === "cursor"
              ? ".cursor/rules/gitgud.mdc"
              : "GITGUD_AGENT.md";
      return target === "claude" && withHooks ? `${base} + .claude/settings.local.json` : base;
    },
    repo_config_health: () => ({
      configBytes: 1200,
      staleLfsVerifyEntries: 0,
      bitbucketLfsHost: null,
      bitbucketAccessConfigured: false,
      manyFilesEnabled: false,
      fsmonitorEnabled: false,
      untrackedCacheEnabled: false,
      indexVersion: 2,
    }),
    fix_repo_config: ({ fix }) => ({
      configBytes: 1200,
      staleLfsVerifyEntries: 0,
      bitbucketLfsHost: null,
      bitbucketAccessConfigured: false,
      manyFilesEnabled: fix.kind === "optimize" ? (fix.manyFiles ?? false) : false,
      fsmonitorEnabled: fix.kind === "optimize" ? (fix.fsmonitor ?? false) : false,
      untrackedCacheEnabled: fix.kind === "optimize" ? (fix.manyFiles ?? false) : false,
      indexVersion: fix.kind === "optimize" && fix.manyFiles ? 4 : 2,
    }),
    recent_timings: () => [
      { op: "status", elapsedMs: 14, at: ctx.now - 10 },
      { op: "graph_rows", elapsedMs: 6, at: ctx.now - 20 },
      { op: "open", elapsedMs: 42, at: ctx.now - 60 },
    ],
    launch_tools: () => ({ windowsTerminal: true, gitBash: true, vsCode: true, rider: false, visualStudio: true }),
    launch_in_repo: ({ target }) => {
      if (target.kind === "editor" && target.editor.kind === "rider") {
        throw "Rider isn't installed; pick another editor in Settings › Tools";
      }
      return null;
    },
    open_external_url: () => null,
    notify: () => null,
    update_check: ({ manual, channel, older }) =>
      manual
        ? {
            version: older ? "0.9.1" : channel === "dev" ? "0.9.2-dev.360" : "9.9.9",
            current: APP_VERSION,
            notes: channel === "dev" ? "- Fake dev build from the mock backend" : "A fake release from the mock backend.",
            portable: false,
            page: "https://github.com/HappyRave/gitgud/releases",
            channel,
            older,
          }
        : null,
    update_channels: () => ({
      release: { version: "0.9.1", date: Date.UTC(2026, 11, 11) / 1000, notes: null, error: null },
      dev: { version: "0.9.2-dev.360", date: Date.UTC(2026, 11, 14) / 1000, notes: null, error: null },
      portable: false,
    }),
    update_install: () => new Promise(() => {}),
  } satisfies MockHandlers;
}
