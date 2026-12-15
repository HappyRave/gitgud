import { listen } from "@tauri-apps/api/event";
import { call } from "./client";

export interface GitInfo {
  path: string;
  version: string;
  source?: GitSource;
}

export type GitSource = "system" | "bundled" | "custom";

export type GitChoice = { mode: "auto" } | { mode: "system" } | { mode: "embedded" } | { mode: "custom"; path: string };

export interface GitInstall {
  path: string;
  version: string | null;
  error: string | null;
  lfsVersion: string | null;
  lfsOk: boolean;
  credentialHelpers: string[];
  credentialManager: string | null;
}

export interface GitInventory {
  choice: GitChoice;
  active: GitInfo | null;
  activeError: string | null;
  system: GitInstall | null;
  embedded: GitInstall | null;
  custom: GitInstall | null;
  minGit: string;
  settingsPath: string | null;
}

export interface LatestGit {
  version: string;
  systemBehind: boolean;
}

export type RepoHost = "github" | "bitbucket";

/** saved: only a login git's credential helper already has; ask: else its sign-in; replace: forget the refused one, then sign in. */
export type HostLogin = "saved" | "ask" | "replace";

export interface RemoteRepo {
  fullName: string;
  httpsUrl: string;
  sshUrl: string;
  description: string;
  private: boolean;
  updated: string;
}

export interface HostRepos {
  host: RepoHost;
  access: "listed" | "signedOut" | "refused";
  account: string | null;
  repos: RemoteRepo[];
}

export type SystemUpdate = { kind: "upToDate"; message: string } | { kind: "installerStarted"; message: string };

export interface ConfigRow {
  scope: "system" | "global";
  key: string;
  system: string[];
  embedded: string[];
  differs: boolean;
}

export interface AppStats {
  /** Share of the whole machine, 0–100. */
  cpu: number;
  appBytes: number;
  viewBytes: number;
  gitBytes: number;
}

export interface RepoCache {
  root: string;
  previewBytes: number;
  previewModels: number;
  previewTextures: number;
  previewGeometry?: number;
  unityBytes: number;
  metaFiles: number;
}

export interface RemoteCheck {
  remote: string;
  url: string;
  ok: boolean;
  elapsedMs: number;
  message: string | null;
}

export interface RemoteInfo {
  name: string;
  url: string;
  pushUrl: string | null;
  transport: "https" | "ssh" | "other";
  /** The URL over the other protocol (HTTPS ⇄ SSH), when it can be told. */
  swapped: string | null;
  /** Its page in a browser, when the URL names one. */
  web: string | null;
}

export interface SshTarget {
  user: string | null;
  host: string;
  port: number | null;
}

export interface SshKey {
  name: string;
  path: string;
  kind: string;
  bits: number;
  fingerprint: string;
  comment: string;
  passphrase: boolean;
  loaded: boolean;
  publicKey: string;
}

export interface SshHost {
  target: SshTarget;
  remotes: string[];
  /** Names of the keys ssh offers this host, in order. */
  keys: string[];
  configured: boolean;
  known: boolean;
}

export interface SshOverview {
  client: string;
  version: string;
  dir: string;
  agent: boolean;
  keys: SshKey[];
  hosts: SshHost[];
}

export interface SshTest {
  ok: boolean;
  unknownHost: boolean;
  message: string;
}

export interface HostKey {
  line: string;
  kind: string;
  fingerprint: string;
}

export interface IdentityConfig {
  userName: string | null;
  userEmail: string | null;
}

export interface ToolDiagnostics {
  gitPath: string;
  gitVersion: string;
  lfsVersion: string | null;
  gitSource?: GitSource;
  lfsOk?: boolean;
}

export interface RepoConfigHealth {
  configBytes: number;
  staleLfsVerifyEntries: number;
  bitbucketLfsHost: string | null;
  bitbucketAccessConfigured: boolean;
  manyFilesEnabled: boolean;
  fsmonitorEnabled: boolean;
  untrackedCacheEnabled: boolean;
  indexVersion: number;
}

/** The terminal "Open terminal here" starts. */
export type Terminal = "windowsTerminal" | "powerShell" | "gitBash" | "cmd";
/** The editor "Open in editor" starts. */
export type Editor = { kind: "vsCode" } | { kind: "rider" } | { kind: "visualStudio" } | { kind: "custom"; program: string };

/** Which terminals and editors this machine has. */
export interface LaunchTools {
  windowsTerminal: boolean;
  gitBash: boolean;
  vsCode: boolean;
  rider: boolean;
  visualStudio: boolean;
}

export interface LfsCacheStats {
  objectCount: number;
  totalBytes: number;
  prunableCount: number;
  prunableBytes: number;
}

/** What gitgud keeps for a repo to go faster (Settings › Caches). */
export interface CacheStats {
  guidIndexFile: string;
  guidIndexBytes: number;
  metaFiles: number;
  commitScans: number;
  metaBlobs: number;
  modelInfos: number;
  commitGraphPath: string;
  commitGraphBytes: number | null;
  lfsObjectsPath: string;
  previewCachePath: string;
  previewModels: number;
  previewTextures: number;
  previewGeometry?: number;
  previewBytes: number;
}

export interface AiProviderStatus {
  cliAvailable: string[];
  configuredEnvKey: boolean;
}

export interface TimingSample {
  op: string;
  elapsedMs: number;
  at: number;
}

export type UpdateChannel = "release" | "dev";

/** A newer gitgud build (or, `older`, the release to go back to); `portable` copies get its release `page` instead of the installer. */
export interface UpdateInfo {
  version: string;
  current: string;
  notes: string | null;
  portable: boolean;
  page: string;
  channel: UpdateChannel;
  older: boolean;
}

/** The newest build a channel serves, or why it can't say. `date` is in Unix seconds. */
export interface ChannelHead {
  version: string | null;
  date: number | null;
  notes: string | null;
  error: string | null;
}

export interface ChannelHeads {
  release: ChannelHead;
  dev: ChannelHead;
  /** A portable copy can't install; going back opens the release page. */
  portable: boolean;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

export interface SettingsCommands {
  config_get_identity: { args: { id?: number | null }; result: IdentityConfig };
  config_set_identity: { args: { id?: number | null; name: string; email: string }; result: null };
  tool_diagnostics: { args: Record<string, never>; result: ToolDiagnostics };
  git_inventory: { args: Record<string, never>; result: GitInventory };
  git_set_choice: { args: { choice: GitChoice }; result: GitInventory };
  git_latest: { args: Record<string, never>; result: LatestGit };
  remote_repos: { args: { host: RepoHost; login: HostLogin }; result: HostRepos };
  git_update_system: { args: Record<string, never>; result: SystemUpdate };
  git_install_system: { args: Record<string, never>; result: null };
  git_config_compare: { args: Record<string, never>; result: ConfigRow[] };
  git_check_remote: { args: { id: number }; result: RemoteCheck };
  remote_list: { args: { id: number }; result: RemoteInfo[] };
  remote_set_url: { args: { id: number; name: string; url: string; push: boolean }; result: RemoteInfo[] };
  remote_add: { args: { id: number; name: string; url: string }; result: RemoteInfo[] };
  remote_rename: { args: { id: number; from: string; to: string }; result: RemoteInfo[] };
  remote_remove: { args: { id: number; name: string }; result: RemoteInfo[] };
  ssh_overview: { args: { id: number | null }; result: SshOverview };
  ssh_test: { args: { target: SshTarget; key: string | null }; result: SshTest };
  ssh_scan_host: { args: { host: string; port: number | null }; result: HostKey[] };
  ssh_trust_host: { args: { host: string; port: number | null; lines: string[] }; result: null };
  ssh_use_key: { args: { host: string; key: string }; result: null };
  ssh_generate: { args: { name: string; comment: string }; result: SshKey };
  app_stats: { args: Record<string, never>; result: AppStats };
  repo_caches: { args: { roots: string[] }; result: RepoCache[] };
  clear_repo_caches: { args: { root: string }; result: RepoCache };
  has_commit_graph: { args: { id: number }; result: boolean };
  cache_stats: { args: { id: number }; result: CacheStats };
  clear_unity_caches: { args: { id: number }; result: CacheStats };
  clear_preview_cache: { args: { id: number }; result: CacheStats };
  write_commit_graph: { args: { id: number }; result: null };
  lfs_cache_stats: { args: { id: number }; result: LfsCacheStats };
  lfs_prune: { args: { id: number }; result: LfsCacheStats };
  launch_tools: { args: Record<string, never>; result: LaunchTools };
  reveal_path: { args: { root: string; path: string | null }; result: null };
  open_terminal: { args: { root: string; path: string | null; terminal: Terminal }; result: null };
  open_in_editor: { args: { root: string; path: string | null; editor: Editor }; result: null };
  ai_providers: { args: Record<string, never>; result: AiProviderStatus };
  ai_draft_commit_message: { args: { id: number; provider?: string | null }; result: string };
  agent_setup: { args: { id: number; target: string; withHooks?: boolean }; result: string };
  recent_timings: { args: Record<string, never>; result: TimingSample[] };
  repo_config_health: { args: { id: number }; result: RepoConfigHealth };
  clean_repo_config: { args: { id: number; setBitbucketAccess?: boolean }; result: RepoConfigHealth };
  optimize_repo_git_config: {
    args: { id: number; manyFiles?: boolean | null; fsmonitor?: boolean | null };
    result: RepoConfigHealth;
  };
  update_check: { args: { manual: boolean; channel: UpdateChannel; older: boolean }; result: UpdateInfo | null };
  update_channels: { args: { manual: boolean }; result: ChannelHeads | null };
  update_install: { args: Record<string, never>; result: null };
}

export const configGetIdentity = (id: number | null = null) => call("config_get_identity", { id });
export const configSetIdentity = (id: number | null, name: string, email: string) =>
  call("config_set_identity", { id, name, email });
export const toolDiagnostics = () => call("tool_diagnostics");
export const gitInventory = () => call("git_inventory");
export const gitSetChoice = (choice: GitChoice) => call("git_set_choice", { choice });
export const gitLatest = () => call("git_latest");
export const remoteRepos = (host: RepoHost, login: HostLogin) => call("remote_repos", { host, login });
export const gitUpdateSystem = () => call("git_update_system");
export const gitInstallSystem = () => call("git_install_system");
export const gitConfigCompare = () => call("git_config_compare");
export const gitCheckRemote = (id: number) => call("git_check_remote", { id });
export const remoteList = (id: number) => call("remote_list", { id });
export const remoteSetUrl = (id: number, name: string, url: string, push = false) =>
  call("remote_set_url", { id, name, url, push });
export const remoteAdd = (id: number, name: string, url: string) => call("remote_add", { id, name, url });
export const remoteRename = (id: number, from: string, to: string) => call("remote_rename", { id, from, to });
export const remoteRemove = (id: number, name: string) => call("remote_remove", { id, name });
export const sshOverview = (id: number | null) => call("ssh_overview", { id });
export const sshTest = (target: SshTarget, key: string | null = null) => call("ssh_test", { target, key });
export const sshScanHost = (host: string, port: number | null) => call("ssh_scan_host", { host, port });
export const sshTrustHost = (host: string, port: number | null, lines: string[]) =>
  call("ssh_trust_host", { host, port, lines });
export const sshUseKey = (host: string, key: string) => call("ssh_use_key", { host, key });
export const sshGenerate = (name: string, comment: string) => call("ssh_generate", { name, comment });
export const appStats = () => call("app_stats");
export const repoCaches = (roots: string[]) => call("repo_caches", { roots });
export const clearRepoCaches = (root: string) => call("clear_repo_caches", { root });
export const hasCommitGraph = (id: number) => call("has_commit_graph", { id });
export const cacheStats = (id: number) => call("cache_stats", { id });
export const clearUnityCaches = (id: number) => call("clear_unity_caches", { id });
export const clearPreviewCache = (id: number) => call("clear_preview_cache", { id });
export const writeCommitGraph = (id: number) => call("write_commit_graph", { id });
export const lfsCacheStats = (id: number) => call("lfs_cache_stats", { id });
export const lfsPrune = (id: number) => call("lfs_prune", { id });
export const launchTools = () => call("launch_tools", {});
/** Explorer with repo-relative `path` selected (null: the repo folder). */
export const revealPath = (root: string, path: string | null) => call("reveal_path", { root, path });
/** A terminal in `path`'s folder (null: the repo folder). */
export const openTerminal = (root: string, path: string | null, terminal: Terminal) =>
  call("open_terminal", { root, path, terminal });
export const openInEditor = (root: string, path: string | null, editor: Editor) =>
  call("open_in_editor", { root, path, editor });
export const aiProviders = () => call("ai_providers", {});
export const aiDraftCommitMessage = (id: number, provider: string | null = null) =>
  call("ai_draft_commit_message", { id, provider });
export const agentSetup = (id: number, target: string, withHooks = false) =>
  call("agent_setup", withHooks ? { id, target, withHooks: true } : { id, target });
export const recentTimings = () => call("recent_timings", {});
export const repoConfigHealth = (id: number) => call("repo_config_health", { id });
export const cleanRepoConfig = (id: number, setBitbucketAccess = true) =>
  call("clean_repo_config", { id, setBitbucketAccess });
export const optimizeRepoGitConfig = (
  id: number,
  opts: { manyFiles?: boolean; fsmonitor?: boolean },
) =>
  call("optimize_repo_git_config", {
    id,
    manyFiles: opts.manyFiles ?? null,
    fsmonitor: opts.fsmonitor ?? null,
  });
export const updateCheck = (manual: boolean, channel: UpdateChannel, older = false) =>
  call("update_check", { manual, channel, older });
export const updateChannels = (manual: boolean) => call("update_channels", { manual });
export const updateInstall = () => call("update_install", {});
export const onUpdateProgress = (handler: (p: UpdateProgress) => void) =>
  listen<UpdateProgress>("update-progress", (e) => handler(e.payload));
