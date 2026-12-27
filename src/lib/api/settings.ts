import type {
  AgentTarget,
  Editor,
  GitChoice,
  Host,
  Login,
  SshTarget,
  Terminal,
  UpdateChannel,
} from "./bindings";
import { call } from "./client";

export type {
  AgentTarget,
  AiProviderStatus,
  CacheKind,
  CacheStats,
  ChannelHead,
  ChannelHeads,
  Composition,
  CompositionShare,
  ConfigFix,
  ConfigRow,
  DiskFolder,
  DiskSpace,
  Editor,
  GitChoice,
  GitInfo,
  GitInstall,
  GitInventory,
  GitSource,
  HostKey,
  HostRepos,
  IdentityConfig,
  KindTraffic,
  LatestGit,
  LaunchTarget,
  LaunchTools,
  LfsCacheStats,
  Login as HostLogin,
  Host as RepoHost,
  Moved,
  RemoteCheck,
  RemoteInfo,
  RemoteOp,
  RemoteRepo,
  RepoCache,
  RepoConfigHealth,
  RepoTraffic,
  SshConfigOp,
  SshHost,
  SshKey,
  SshOverview,
  SshTarget,
  SshTest,
  SystemUpdate,
  Terminal,
  TimingSample,
  UpdateChannel,
  UpdateInfo,
  VitalsNews,
  VitalsSample,
} from "./bindings";

export const configGetIdentity = (id: number | null = null) => call("config_get_identity", { id });
export const configSetIdentity = (id: number | null, name: string, email: string) =>
  call("config_set_identity", { id, name, email });
export const gitInventory = () => call("git_inventory");
export const gitSetChoice = (choice: GitChoice) => call("git_set_choice", { choice });
export const gitLatest = () => call("git_latest");
export const remoteRepos = (host: Host, login: Login) => call("remote_repos", { host, login });
export const gitUpdateSystem = () => call("git_update_system");
export const gitInstallSystem = () => call("git_install_system");
export const gitConfigCompare = () => call("git_config_compare");
export const gitCheckRemote = (id: number) => call("git_check_remote", { id });
export const remoteList = (id: number) => call("remote_list", { id });
export const remoteSetUrl = (id: number, name: string, url: string, push = false) =>
  call("remote_mutate", { id, op: { kind: "setUrl", name, url, push } });
export const remoteAdd = (id: number, name: string, url: string) =>
  call("remote_mutate", { id, op: { kind: "add", name, url } });
export const remoteRename = (id: number, from: string, to: string) =>
  call("remote_mutate", { id, op: { kind: "rename", from, to } });
export const remoteRemove = (id: number, name: string) =>
  call("remote_mutate", { id, op: { kind: "remove", name } });
export const sshOverview = (id: number | null) => call("ssh_overview", { id });
export const sshTest = (target: SshTarget, key: string | null = null) => call("ssh_test", { target, key });
export const sshScanHost = (target: SshTarget) => call("ssh_scan_host", { target });
export const sshTrustHost = (target: SshTarget, lines: string[]) =>
  call("ssh_configure", { op: { kind: "trustHost", target, lines } });
export const sshUseKey = (host: string, key: string) =>
  call("ssh_configure", { op: { kind: "useKey", host, key } });
export const sshGenerate = (name: string, comment: string) => call("ssh_generate", { name, comment });
/** gitgud's load since the sample taken at `since` (Unix ms; 0 for the last hour), and what it moved. */
export const vitals = (since: number) => call("vitals", { since });
export const repoComposition = (id: number) => call("repo_composition", { id });
/** Walks the ignored folders: seconds on big ones. */
export const repoDiskSpace = (id: number) => call("repo_disk_space", { id });
export const repoCaches = (roots: string[]) => call("repo_caches", { roots });
export const clearRepoCaches = (root: string) => call("clear_repo_caches", { root });
export const hasCommitGraph = (id: number) => call("has_commit_graph", { id });
export const cacheStats = (id: number) => call("cache_stats", { id });
export const clearUnityCaches = (id: number) => call("clear_cache", { id, kind: "unity" });
export const clearPreviewCache = (id: number) => call("clear_cache", { id, kind: "preview" });
export const writeCommitGraph = (id: number) => call("write_commit_graph", { id });
export const lfsCacheStats = (id: number) => call("lfs_cache", { id, prune: false });
export const lfsPrune = (id: number) => call("lfs_cache", { id, prune: true });
export const launchTools = () => call("launch_tools", {});
/** Explorer with repo-relative `path` selected (null: the repo folder). */
export const revealPath = (root: string, path: string | null) =>
  call("launch_in_repo", { root, path, target: { kind: "reveal" } });
/** A terminal in `path`'s folder (null: the repo folder). */
export const openTerminal = (root: string, path: string | null, terminal: Terminal) =>
  call("launch_in_repo", { root, path, target: { kind: "terminal", terminal } });
export const openInEditor = (root: string, path: string | null, editor: Editor) =>
  call("launch_in_repo", { root, path, target: { kind: "editor", editor } });
export const aiProviders = () => call("ai_providers", {});
export const aiDraftCommitMessage = (id: number, provider: string | null = null) =>
  call("ai_draft_commit_message", { id, provider });
export const agentSetup = (id: number, target: AgentTarget, withHooks = false) =>
  call("agent_setup", withHooks ? { id, target, withHooks: true } : { id, target });
export const recentTimings = () => call("recent_timings", {});
export const repoConfigHealth = (id: number) => call("repo_config_health", { id });
export const cleanRepoConfig = (id: number, setBitbucketAccess = true) =>
  call("fix_repo_config", { id, fix: { kind: "clean", setBitbucketAccess } });
export const optimizeRepoGitConfig = (
  id: number,
  opts: { manyFiles?: boolean; fsmonitor?: boolean },
) =>
  call("fix_repo_config", {
    id,
    fix: {
      kind: "optimize",
      manyFiles: opts.manyFiles ?? null,
      fsmonitor: opts.fsmonitor ?? null,
    },
  });
export const updateCheck = (manual: boolean, channel: UpdateChannel, older = false) =>
  call("update_check", { manual, channel, older });
export const updateChannels = (manual: boolean) => call("update_channels", { manual });
export const updateInstall = () => call("update_install", {});
