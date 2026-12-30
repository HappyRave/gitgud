import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { type ComponentProps, tick } from "svelte";
import { BufferAttribute, BufferGeometry, Group, Mesh, MeshBasicMaterial } from "three";
import { describe, expect, it, vi } from "vitest";
import type { CacheStats } from "$lib/api";
import { modelCache } from "$lib/model/cache";
import { previewTexture } from "$lib/model/previewTexture";
import {
  AUTO_3D_DEFAULT,
  prefs,
  setAuto3dLimit,
  setEditor,
  setTerminal,
  setUpdateEvery,
  setTextureMax,
  TEXTURE_MAX_DEFAULT,
  storeTextSize,
} from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { mountLive } from "$lib/test/liveProps.svelte";
import { SETTINGS } from "$lib/test/settings";
import SettingsModal from "./SettingsModal.svelte";

const stats = (over: Partial<CacheStats> = {}): CacheStats => ({
  guidIndexFile: "C:/work/boat/.git/gitgud/guid-index",
  guidIndexBytes: 0,
  metaFiles: 0,
  commitScans: 0,
  metaBlobs: 0,
  modelInfos: 0,
  commitGraphPath: "C:/work/boat/.git/objects/info/commit-graph",
  commitGraphBytes: null,
  lfsObjectsPath: "C:/work/boat/.git/lfs/objects",
  previewCachePath: "C:/work/boat/.git/gitgud/cache",
  previewModels: 0,
  previewTextures: 0,
  previewBytes: 0,
  ...over,
  previewGeometry: over.previewGeometry ?? 0,
});

describe("SettingsModal", () => {
  it("finds settings by the words in their section, Esc first clearing the search", async () => {
    mockCommands({ ...SETTINGS, config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }) });
    const onclose = vi.fn();
    const { container } = render(SettingsModal, { onclose });
    const shown = () => [...container.querySelectorAll<HTMLElement>(".sec:not([hidden])")].map((s) => s.id);
    const all = shown().length;
    const field = screen.getByRole("searchbox", { name: "Find a setting" });

    await fireEvent.input(field, { target: { value: "check UPDATES" } });
    expect(shown()).toEqual(["sec-updates", "sec-tools"]);
    await fireEvent.input(field, { target: { value: "nonsense words" } });
    expect(shown()).toEqual([]);
    expect(screen.getByText("No setting mentions “nonsense words”.")).toBeInTheDocument();

    await fireEvent.keyDown(field, { key: "Escape" });
    expect(field).toHaveValue("");
    expect(onclose).not.toHaveBeenCalled();
    expect(shown()).toHaveLength(all);

    await fireEvent.input(field, { target: { value: "nonsense" } });
    await fireEvent.click(screen.getByRole("button", { name: /^Tools/ }));
    expect(field).toHaveValue("");
    await fireEvent.keyDown(field, { key: "f", ctrlKey: true });
    expect(field).toHaveFocus();
  });

  it("keeps the clicked section on the rail for as long as the scroll to it lasts", async () => {
    vi.useFakeTimers();
    mockCommands({ ...SETTINGS, config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }) });
    const { container } = render(SettingsModal, { onclose: vi.fn() });
    // Without a layout every scroll is at the last section.
    const first = container.querySelector(".rail-btn")!;
    const scroller = container.querySelector(".sec")!.parentElement!;
    await fireEvent.click(first);
    for (let ms = 0; ms < 1500; ms += 100) {
      await vi.advanceTimersByTimeAsync(100);
      await fireEvent.scroll(scroller);
    }
    expect(first).toHaveClass("on");

    // Nothing scrolls any more: the next scroll is the user's.
    await vi.advanceTimersByTimeAsync(1000);
    await fireEvent.scroll(scroller);
    expect(first).not.toHaveClass("on");
  });

  it("checks for updates on request and says when gitgud is up to date", async () => {
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      update_check: () => null,
    });
    const { container } = render(SettingsModal, { onclose: () => {} });
    await fireEvent.click(within(container.querySelector<HTMLElement>("#sec-updates")!).getByRole("button", { name: "Check now" }));
    expect(await screen.findByText("gitgud is up to date.")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "update_check")?.args).toEqual({ manual: true, channel: "release", older: false });
  });

  it("sets how often updates are checked, remembered", async () => {
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
    });
    render(SettingsModal, { onclose: () => {} });
    const select = screen.getByRole("combobox", { name: "Check for updates" });
    expect(select).toHaveValue("6h");
    await fireEvent.change(select, { target: { value: "15m" } });
    expect(prefs.updateEvery).toBe("15m");
    expect(localStorage.getItem("gitgud.update.every")).toBe("15m");
    setUpdateEvery("6h");
  });

  it("sets the 3D object limit and texture size, remembered", async () => {
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
    });
    render(SettingsModal, { onclose: () => {} });
    const size = (await screen.findByLabelText("Texture size in 3D")) as HTMLSelectElement;
    expect([...size.options].map((o) => o.textContent)).toEqual(["Native", "4096 px", "2048 px", "1024 px"]);
    expect(size.value).toBe("1024");
    await fireEvent.change(size, { target: { value: "0" } });
    expect(prefs.textureMax).toBe(0);
    expect(localStorage.getItem("gitgud.preview.textureMax")).toBe("0");
    expect(previewTexture("http://gitgud.localhost/image?path=a.png")).toBe("http://gitgud.localhost/image?path=a.png");
    await fireEvent.change(size, { target: { value: "2048" } });
    expect(previewTexture("http://gitgud.localhost/image?path=a.png")).toBe("http://gitgud.localhost/image?path=a.png&max=2048");
    await fireEvent.change(screen.getByLabelText("Open 3D automatically up to this many objects"), { target: { value: "5000" } });
    expect(prefs.auto3dLimit).toBe(5000);
    setTextureMax(TEXTURE_MAX_DEFAULT);
    setAuto3dLimit(AUTO_3D_DEFAULT);
  });

  it("turns the overlap radar's Windows notification off and on, on by default", async () => {
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
    });
    render(SettingsModal, { onclose: () => {} });
    const box = (await screen.findByLabelText(/Windows notification when a file you're changing won't merge/)) as HTMLInputElement;
    expect(box.checked).toBe(true);
    await fireEvent.click(box);
    expect(prefs.overlapNotify).toBe(false);
    expect(localStorage.getItem("gitgud.overlap.notify")).toBe("0");
    await fireEvent.click(box);
    expect(prefs.overlapNotify).toBe(true);
    expect(localStorage.getItem("gitgud.overlap.notify")).toBe("1");
    localStorage.removeItem("gitgud.overlap.notify");
  });

  it("turns the background LFS download off and on, on by default", async () => {
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
    });
    render(SettingsModal, { onclose: () => {} });
    const box = (await screen.findByLabelText(/Also download the LFS files your branch's upstream brings/)) as HTMLInputElement;
    expect(box.checked).toBe(true);
    await fireEvent.click(box);
    expect(prefs.lfsPrefetch).toBe(false);
    expect(localStorage.getItem("gitgud.fetch.lfs")).toBe("0");
    await fireEvent.click(box);
    expect(prefs.lfsPrefetch).toBe(true);
    expect(localStorage.getItem("gitgud.fetch.lfs")).toBe("1");
    localStorage.removeItem("gitgud.fetch.lfs");
  });

  it("turns the radar's main-branch check off and on for the active repo, on by default", async () => {
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      has_commit_graph: () => true,
      cache_stats: () => stats(),
      overlap_main_check: ({ set }) => set ?? true,
    });
    render(SettingsModal, { activeRepoId: 7, activeRepoName: "escape1", onclose: vi.fn() });
    const box = (await screen.findByLabelText("Also check the main branch's last week in escape1")) as HTMLInputElement;
    expect(box.checked).toBe(true);
    await fireEvent.click(box);
    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "overlap_main_check" && "set" in (c.args as object))?.args).toEqual({ id: 7, set: false }));
    expect(box.checked).toBe(false);
  });

  it("puts the radar's main-branch box back when saving it fails", async () => {
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      overlap_main_check: ({ set }) => {
        if (set != null) {
          throw "config is locked";
        }
        return true;
      },
    });
    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });
    const box = await screen.findByRole("checkbox", { name: /Also check the main branch/ });
    await fireEvent.click(box);
    expect(await screen.findByText(/config is locked/)).toBeInTheDocument();
    expect(box).toBeChecked();
  });

  it("won't save an identity before the picked scope's own is read", async () => {
    mockCommands({ ...SETTINGS, config_get_identity: ({ id }) => (id === null ? { userName: "Max", userEmail: "m@x" } : new Promise<never>(() => {})) });
    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });
    const save = screen.getByRole("button", { name: "Save identity" });
    await vi.waitFor(() => expect(save).toBeEnabled());
    await fireEvent.click(screen.getByRole("radio", { name: "boat" }));
    expect(save).toBeDisabled();
  });

  it("holds each loading section's place with a skeleton until its data arrives", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const later =
      <T,>(value: T) =>
      () =>
        gate.then(() => value);
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      git_inventory: later({
        choice: { mode: "auto", path: null },
        active: null,
        activeError: "none",
        system: null,
        embedded: null,
        custom: null,
        minGit: "2.45.2",
        settingsPath: null,
      }),
      ssh_overview: later({ client: "ssh", version: "OpenSSH_9.9", agent: true, dir: "C:/Users/max/.ssh", hosts: [], keys: [] }),
      remote_list: later([]),
      has_commit_graph: later(true),
      lfs_cache: later({ objectCount: 0, totalBytes: 0, prunableCount: 0, prunableBytes: 0 }),
      cache_stats: later(stats()),
      overlap_main_check: later(true),
      unity_repo_setup: later({
        isUnity: false,
        hasGitignore: true,
        gitignoreMissing: [],
        hasGitattributes: true,
        gitattributesMissing: [],
        forceTextOk: true,
        serializationMode: null,
      }),
    });
    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });

    for (const name of ["Looking for git", "Reading SSH setup", "Reading remotes", "Measuring caches"]) {
      expect(await screen.findByLabelText(name)).toHaveAttribute("aria-busy", "true");
    }
    expect(screen.getByRole("region", { name: "Unity Setup" })).toHaveAttribute("aria-busy", "true");
    expect(screen.getByRole("button", { name: "Unity Setup" })).toBeInTheDocument();

    release();
    await vi.waitFor(() => expect(document.querySelector("[aria-busy]")).toBeNull());
    expect(screen.getByLabelText("Also check the main branch's last week in boat")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Unity Setup" })).not.toBeInTheDocument();
  });

  it("reads the remotes again on each opening, and those of the repo then active", async () => {
    let url = "one";
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      remote_list: ({ id }) => [{ name: "origin", url: `${id}-${url}`, pushUrl: null, transport: "https", swapped: null, web: null }],
    });
    const view = mountLive(SettingsModal, { onclose: () => {}, open: true, activeRepoId: 1 } as ComponentProps<typeof SettingsModal>);
    const reads = () => calls.filter((c) => c.cmd === "remote_list").length;
    expect(await screen.findByDisplayValue("1-one")).toBeInTheDocument();
    expect(reads()).toBe(1);
    url = "two";
    view.props.open = false;
    await tick();
    view.props.open = true;
    expect(await screen.findByDisplayValue("1-two")).toBeInTheDocument();
    view.props.open = false;
    await tick();
    view.props.activeRepoId = 2;
    view.props.open = true;
    expect(await screen.findByDisplayValue("2-two")).toBeInTheDocument();
    expect(reads()).toBe(3);
    view.destroy();
  });

  it("reads once when first opened after it was mounted closed", async () => {
    const calls = mockCommands({
      ...SETTINGS,
      remote_list: () => [{ name: "origin", url: "one", pushUrl: null, transport: "https", swapped: null, web: null }],
    });
    const view = mountLive(SettingsModal, { onclose: () => {}, open: false, activeRepoId: 1 } as ComponentProps<typeof SettingsModal>);
    await tick();
    expect(calls).toEqual([]);
    view.props.open = true;
    expect(await screen.findByDisplayValue("one")).toBeInTheDocument();
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "cache_stats")).toBe(true));
    for (const cmd of ["remote_list", "git_inventory", "unity_repo_setup"]) {
      expect(calls.filter((c) => c.cmd === cmd), cmd).toHaveLength(1);
    }
    view.destroy();
  });

  it("hides the main-branch check without a repo", async () => {
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
    });
    render(SettingsModal, { onclose: () => {} });
    await screen.findByLabelText(/Windows notification when a file you're changing/);
    expect(screen.queryByLabelText(/Also check the main branch/)).not.toBeInTheDocument();
  });

  it("picks the terminal and editor, says which aren't installed, and takes a custom program", async () => {
    mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      launch_tools: () => ({ windowsTerminal: false, gitBash: true, vsCode: true, rider: false, visualStudio: true }),
    });
    render(SettingsModal, { onclose: () => {} });
    const terminal = (await screen.findByLabelText("Open terminal with")) as HTMLSelectElement;
    await vi.waitFor(() =>
      expect([...terminal.options].map((o) => o.textContent)).toEqual([
        "Windows Terminal (not found: PowerShell instead)",
        "PowerShell",
        "Git Bash",
        "Command Prompt",
      ]),
    );
    const editor = screen.getByLabelText("Open in editor with") as HTMLSelectElement;
    expect([...editor.options].map((o) => o.textContent)).toEqual(["VS Code", "Rider (not found)", "Visual Studio", "Another program…"]);

    await fireEvent.change(terminal, { target: { value: "gitBash" } });
    expect(prefs.terminal).toBe("gitBash");
    await fireEvent.change(editor, { target: { value: "custom" } });
    await fireEvent.change(await screen.findByLabelText("Program"), { target: { value: "C:\\npp\\notepad++.exe" } });
    expect(prefs.editor).toBe("custom");
    expect(localStorage.getItem("gitgud.tools.editorProgram")).toBe("C:\\npp\\notepad++.exe");
    setTerminal("windowsTerminal");
    setEditor("vsCode", "");
  });

  it("loads diagnostics and identity and saves repo-local or global config", async () => {
    let graph: number | null = null;
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: ({ id }) =>
        id != null ? { userName: "Local Max", userEmail: "local@example.com" } : { userName: "Global Max", userEmail: "global@example.com" },
      config_set_identity: () => null,
      has_commit_graph: () => false,
      overlap_main_check: () => true,
      write_commit_graph: () => {
        graph = 4096;
        return null;
      },
      cache_stats: () => stats({ commitGraphBytes: graph }),
      set_text_size: () => null,
      git_inventory: () => ({
        choice: { mode: "auto" },
        active: { path: "C:/Git/cmd/git.exe", version: "2.56.1", source: "system" },
        activeError: null,
        system: null,
        embedded: null,
        custom: null,
        minGit: "2.45.2",
        settingsPath: null,
      }),
    });

    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });

    expect(await screen.findByText("2.56.1")).toBeInTheDocument();
    expect((screen.getByLabelText("user.name") as HTMLInputElement).value).toBe("Global Max");

    await fireEvent.click(screen.getByRole("radio", { name: "boat" }));
    expect((await screen.findByDisplayValue("Local Max")) as HTMLInputElement).toBeInTheDocument();

    await fireEvent.input(screen.getByLabelText("user.name"), { target: { value: "New Name" } });
    await fireEvent.click(screen.getByRole("button", { name: "Save identity" }));
    expect(await screen.findByText("Saved for boat")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "config_set_identity")).toEqual({
      cmd: "config_set_identity",
      args: { id: 7, name: "New Name", email: "local@example.com" },
    });

    await fireEvent.change(screen.getByLabelText("Theme"), { target: { value: "dark" } });
    expect(prefs.theme).toBe("dark");
    await fireEvent.change(screen.getByLabelText("Density"), { target: { value: "compact" } });
    expect(prefs.density).toBe("compact");
    await fireEvent.change(screen.getByLabelText("Text size"), { target: { value: "120" } });
    expect(calls.at(-1)).toEqual({ cmd: "set_text_size", args: { percent: 120 } });
    storeTextSize(100);

    expect(await screen.findByText("Not built")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Build" }));
    expect(await screen.findByText("4.0 KB")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Rebuild" })).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "write_commit_graph")).toBe(true);
  });

  it("shows where each cache lives and clears the Unity and 3D caches", async () => {
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      has_commit_graph: () => true,
      overlap_main_check: () => true,
      cache_stats: () => stats({ metaFiles: 20654, commitScans: 3, modelInfos: 12, guidIndexBytes: 2 * 1024 * 1024, commitGraphBytes: 512 }),
      clear_cache: () => stats(),
    });
    const geo = new BufferGeometry();
    geo.setAttribute("position", new BufferAttribute(new Float32Array(3 * 1024), 3));
    const root = new Group();
    root.add(new Mesh(geo, new MeshBasicMaterial()));
    await modelCache.model("boat", async () => ({ root, clips: [], approximated: [], missing: [] }));
    const dispose = vi.spyOn(geo, "dispose");

    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });
    const rail = within(screen.getByRole("navigation", { name: "Settings sections" }));
    expect(rail.getByText("App")).toBeInTheDocument();
    expect(rail.getByText("boat")).toBeInTheDocument();
    const railText = screen.getByRole("navigation", { name: "Settings sections" }).textContent ?? "";
    expect(railText.indexOf("Tools")).toBeLessThan(railText.indexOf("Repository"));
    expect(railText.indexOf("Repository")).toBeLessThan(railText.indexOf("Caches"));
    const section = await screen.findByRole("region", { name: "Caches" });
    const caches = within(section);
    expect(await caches.findByText(/20,654 \.meta files · 3 commits scanned · 12 models read/)).toBeInTheDocument();
    expect(caches.getByText("C:/work/boat/.git/gitgud/guid-index")).toBeInTheDocument();
    expect(caches.getByText(/\(2\.0 MB\)/)).toBeInTheDocument();
    expect(caches.getByText("C:/work/boat/.git/objects/info/commit-graph")).toBeInTheDocument();
    expect(caches.getByText(/1 model · 0 materials · ~12 KB/)).toBeInTheDocument();

    const [clearUnity, clear3d] = caches.getAllByRole("button", { name: "Clear" });
    await fireEvent.click(clearUnity);
    expect(await caches.findByText(/0 \.meta files/)).toBeInTheDocument();
    expect(caches.getByText("(not written yet)", { exact: false })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "clear_cache")?.args).toEqual({ id: 7, kind: "unity" });

    await fireEvent.click(clear3d);
    expect(dispose).toHaveBeenCalled();
    expect(caches.getByText(/0 models · 0 materials · ~0 B/)).toBeInTheDocument();
    expect(clear3d).toBeDisabled();
  });

  it("shows the 3D preview cache on disk and clears it", async () => {
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      has_commit_graph: () => true,
      overlap_main_check: () => true,
      cache_stats: () => stats({ previewModels: 2, previewTextures: 112, previewBytes: 48 * 1024 * 1024 }),
      clear_cache: () => stats(),
    });
    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });
    const caches = within(await screen.findByRole("region", { name: "Caches" }));
    expect(await caches.findByText(/2 scenes & prefabs · 112 textures · 48 MB/)).toBeInTheDocument();
    expect(caches.getByText("C:/work/boat/.git/gitgud/cache")).toBeInTheDocument();
    const clear = caches.getAllByRole("button", { name: "Clear" })[2];
    await fireEvent.click(clear);
    expect(await caches.findByText(/0 scenes & prefabs · 0 textures · 0 B/)).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "clear_cache")?.args).toEqual({ id: 7, kind: "preview" });
    expect(clear).toBeDisabled();
  });

  it("displays AI providers, prunes LFS cache, writes agent instructions, refreshes index, and shows latency", async () => {
    let pruned = false;
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      git_inventory: () => ({
        choice: { mode: "auto" },
        active: { path: "C:/Git/cmd/git.exe", version: "2.56.1", source: "system" },
        activeError: null,
        system: {
          path: "C:/Git/cmd/git.exe",
          version: "2.56.1",
          error: null,
          lfsVersion: "git-lfs/3.6.0",
          lfsOk: true,
          credentialHelpers: [],
          credentialManager: null,
        },
        embedded: null,
        custom: null,
        minGit: "2.45.2",
        settingsPath: null,
      }),
      has_commit_graph: () => true,
      overlap_main_check: () => true,
      ai_providers: () => ({ cliAvailable: ["claude", "codex"], configuredEnvKey: false }),
      lfs_cache: ({ prune }) => {
        if (prune) {
          pruned = true;
        }
        return pruned
          ? { objectCount: 1, totalBytes: 2048, prunableCount: 0, prunableBytes: 0 }
          : { objectCount: 3, totalBytes: 4096, prunableCount: 2, prunableBytes: 2048 };
      },
      agent_setup: ({ target, withHooks }) => {
        const base = target === "cursor" ? ".cursor/rules/gitgud.mdc" : ".claude/skills/gitgud/SKILL.md";
        return target === "claude" && withHooks ? `${base} + .claude/settings.local.json` : base;
      },
      refresh_index: () => ({ id: 7, root: "C:/work/boat", rows: 1, graphVersion: 0, graphOrder: "date", state: null, refsMoved: false }),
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
      fix_repo_config: ({ fix }) => {
        const manyFiles = fix.kind === "optimize" ? fix.manyFiles : false;
        const fsmonitor = fix.kind === "optimize" ? fix.fsmonitor : false;
        return {
          configBytes: 1200,
          staleLfsVerifyEntries: 0,
          bitbucketLfsHost: null,
          bitbucketAccessConfigured: false,
          manyFilesEnabled: manyFiles ?? false,
          fsmonitorEnabled: fsmonitor ?? false,
          untrackedCacheEnabled: manyFiles ?? false,
          indexVersion: manyFiles ? 4 : 2,
        };
      },
      recent_timings: () => [{ op: "status", elapsedMs: 12, at: 1_700_000_000 }],
      cache_stats: () => stats(),
    });

    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });

    expect(await screen.findByText("claude, codex")).toBeInTheDocument();
    expect(await screen.findByText(/3 objects · 4\.0 KB · 2 prunable/)).toBeInTheDocument();

    expect(screen.getByText("C:/work/boat/.git/lfs/objects")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Prune" }));
    expect(await screen.findByText(/1 object · 2\.0 KB/)).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "lfs_cache" && (c.args as { prune: boolean }).prune)?.args).toEqual({ id: 7, prune: true });

    await fireEvent.change(screen.getByLabelText("Agent target"), { target: { value: "cursor" } });
    expect(screen.queryByRole("checkbox", { name: /Install Claude Stop hook/ })).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Write agent instructions" }));
    expect(await screen.findByText("Wrote .cursor/rules/gitgud.mdc")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "agent_setup")?.args).toEqual({ id: 7, target: "cursor" });

    await fireEvent.change(screen.getByLabelText("Agent target"), { target: { value: "claude" } });
    await fireEvent.click(screen.getByRole("checkbox", { name: /Install Claude Stop hook/ }));
    await fireEvent.click(screen.getByRole("button", { name: "Write agent instructions" }));
    expect(await screen.findByText("Wrote .claude/skills/gitgud/SKILL.md + .claude/settings.local.json")).toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "agent_setup").map((c) => c.args)).toEqual([
      { id: 7, target: "cursor" },
      { id: 7, target: "claude", withHooks: true },
    ]);

    await fireEvent.click(screen.getByRole("button", { name: "Refresh index" }));
    expect(await screen.findByText("Refreshed")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "refresh_index")?.args).toEqual({ id: 7 });

    expect(await screen.findByText(/Local latency \(1 recent ops\)/)).toBeInTheDocument();
    expect(screen.getByText("12 ms")).toBeInTheDocument();
  });

  it("surfaces stale Bitbucket LFS config entries and cleans them from ToolsSection", async () => {
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      git_inventory: () => ({
        choice: { mode: "auto" },
        active: { path: "C:/Git/cmd/git.exe", version: "2.48.1", source: "system" },
        activeError: null,
        system: null,
        embedded: null,
        custom: null,
        minGit: "2.45.2",
        settingsPath: null,
      }),
      unity_repo_setup: () => ({
        isUnity: false,
        hasGitignore: false,
        gitignoreMissing: [],
        hasGitattributes: false,
        gitattributesMissing: [],
        forceTextOk: false,
        serializationMode: null,
      }),
      ai_providers: () => ({ cliAvailable: [], configuredEnvKey: false }),
      recent_timings: () => [],
      repo_config_health: () => ({
        configBytes: 1_118_208,
        staleLfsVerifyEntries: 42,
        bitbucketLfsHost: "https://bitbucket.org",
        bitbucketAccessConfigured: false,
        manyFilesEnabled: false,
        fsmonitorEnabled: false,
        untrackedCacheEnabled: false,
        indexVersion: 2,
      }),
      fix_repo_config: () => ({
        configBytes: 2048,
        staleLfsVerifyEntries: 0,
        bitbucketLfsHost: "https://bitbucket.org",
        bitbucketAccessConfigured: true,
        manyFilesEnabled: false,
        fsmonitorEnabled: false,
        untrackedCacheEnabled: false,
        indexVersion: 2,
      }),
    });

    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });

    expect(await screen.findByText(/42 stale LFS entries/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Clean config" }));
    expect(await screen.findByText("Cleaned · Bitbucket LFS access set")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "fix_repo_config")?.args).toEqual({
      id: 7,
      fix: { kind: "clean", setBitbucketAccess: true },
    });
  });

  it("toggles manyFiles and fsmonitor repo optimizations from ToolsSection", async () => {
    let manyFiles = false;
    let fsmonitor = false;
    const calls = mockCommands({
      ...SETTINGS,
      config_get_identity: () => ({ userName: "Max", userEmail: "max@example.com" }),
      git_inventory: () => ({
        choice: { mode: "auto" },
        active: { path: "C:/Git/cmd/git.exe", version: "2.48.1", source: "system" },
        activeError: null,
        system: null,
        embedded: null,
        custom: null,
        minGit: "2.45.2",
        settingsPath: null,
      }),
      unity_repo_setup: () => ({
        isUnity: false,
        hasGitignore: false,
        gitignoreMissing: [],
        hasGitattributes: false,
        gitattributesMissing: [],
        forceTextOk: false,
        serializationMode: null,
      }),
      ai_providers: () => ({ cliAvailable: [], configuredEnvKey: false }),
      recent_timings: () => [],
      repo_config_health: () => ({
        configBytes: 1200,
        staleLfsVerifyEntries: 0,
        bitbucketLfsHost: null,
        bitbucketAccessConfigured: false,
        manyFilesEnabled: manyFiles,
        fsmonitorEnabled: fsmonitor,
        untrackedCacheEnabled: manyFiles,
        indexVersion: manyFiles ? 4 : 2,
      }),
      fix_repo_config: ({ fix }) => {
        if (fix.kind === "optimize") {
          if (fix.manyFiles !== null && fix.manyFiles !== undefined) {
            manyFiles = fix.manyFiles;
          }
          if (fix.fsmonitor !== null && fix.fsmonitor !== undefined) {
            fsmonitor = fix.fsmonitor;
          }
        }
        return {
          configBytes: 1200,
          staleLfsVerifyEntries: 0,
          bitbucketLfsHost: null,
          bitbucketAccessConfigured: false,
          manyFilesEnabled: manyFiles,
          fsmonitorEnabled: fsmonitor,
          untrackedCacheEnabled: manyFiles,
          indexVersion: manyFiles ? 4 : 2,
        };
      },
    });

    render(SettingsModal, { activeRepoId: 7, activeRepoName: "boat", onclose: vi.fn() });

    const manyFilesBox = await screen.findByRole("checkbox", { name: /manyFiles \(index v2\)/ });
    await fireEvent.click(manyFilesBox);
    expect(await screen.findByText("Saved")).toBeInTheDocument();
    expect(await screen.findByRole("checkbox", { name: /manyFiles \(index v4\)/ })).toBeChecked();

    await fireEvent.click(screen.getByRole("checkbox", { name: "fsmonitor" }));
    expect(screen.getByRole("checkbox", { name: "fsmonitor" })).toBeChecked();
    expect(
      calls
        .filter((c) => c.cmd === "fix_repo_config")
        .map((c) => c.args),
    ).toEqual([
      { id: 7, fix: { kind: "optimize", manyFiles: true, fsmonitor: null } },
      { id: 7, fix: { kind: "optimize", manyFiles: null, fsmonitor: true } },
    ]);
  });
});
