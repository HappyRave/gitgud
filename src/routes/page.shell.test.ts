import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Failure } from "$lib/failure";
import { jobCenter } from "$lib/jobs/center.svelte";
import { prefs } from "$lib/prefs.svelte";
import { mkOpened } from "$lib/test/fixtures";
import { app, GIT, type Handlers, resetPageTestState, type StateParts } from "$lib/test/page";
import Page from "./+page.svelte";

afterEach(resetPageTestState);

describe("start page: git and app stats", () => {
  it("shows gitgud's CPU, RAM and caches instead of the git path", async () => {
    app();
    render(Page);

    const stats = await screen.findByTestId("app-stats");
    expect(await within(stats).findByText("3%")).toBeInTheDocument();
    expect(within(stats).getByText("391 MB")).toBeInTheDocument();
    expect(screen.queryByText(/C:\/git\/git\.exe/)).not.toBeInTheDocument();
  });

  it("shows the error when git is unusable", async () => {
    app({
      git_info: () => {
        throw "git 2.30.0 is too old; gitgud needs 2.45.2 or newer";
      },
    });
    render(Page);

    expect(await screen.findByRole("alert")).toHaveTextContent("git 2.30.0 is too old; gitgud needs 2.45.2 or newer");
  });
});

describe("updates", () => {
  it("checks at startup and offers a newer release; Skip closes it", async () => {
    const calls = app({
      update_check: () => ({
        version: "0.2.0",
        current: "0.1.3",
        notes: null,
        portable: false,
        page: "https://x/v0.2.0",
        channel: "release",
        older: false,
      }),
    });
    render(Page);

    expect(await screen.findByRole("heading", { name: "gitgud 0.2.0 available" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "update_check")?.args).toEqual({ manual: false, channel: "release", older: false });
    await fireEvent.click(screen.getByRole("button", { name: "Skip this version" }));
    expect(screen.queryByRole("heading", { name: "gitgud 0.2.0 available" })).toBeNull();
    expect(prefs.skippedUpdate).toBe("0.2.0");
  });

  it("doesn't check at startup when set to Never", async () => {
    prefs.updateEvery = "never";
    try {
      const calls = app({ update_check: () => null });
      render(Page);
      await screen.findByRole("tab", { name: /Library/ });
      expect(calls.some((c) => c.cmd === "update_check")).toBe(false);
    } finally {
      prefs.updateEvery = "6h";
    }
  });

  it("checks Git for Windows only once the app has shown", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const calls = app();
      render(Page);
      await vi.waitFor(() => expect(calls.some((c) => c.cmd === "library_load")).toBe(true));
      expect(calls.some((c) => c.cmd === "git_latest")).toBe(false);
      await vi.advanceTimersByTimeAsync(3000);
      expect(calls.some((c) => c.cmd === "git_latest")).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("narrow windows (R14 Reflow)", () => {
  async function openAt(width: number, height: number, extra: Handlers & StateParts = {}) {
    const was = { width: window.innerWidth, height: window.innerHeight };
    Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
    Object.defineProperty(window, "innerHeight", { configurable: true, value: height });
    app({ launch_path: () => "C:/work/repo", ...extra });
    render(Page);
    expect(await screen.findByText("first commit")).toBeInTheDocument();
    const body = document.querySelector<HTMLElement>(".body[data-layout]")!;
    return {
      body,
      restore: () => {
        Object.defineProperty(window, "innerWidth", { configurable: true, value: was.width });
        Object.defineProperty(window, "innerHeight", { configurable: true, value: was.height });
      },
    };
  }

  it.each([
    [1280, 800, true],
    [700, 800, true],
    [500, 800, false],
  ])("opens the jobs beside the inspector at %i × %i: %s", async (width, height, docked) => {
    const { body, restore } = await openAt(width, height);
    try {
      jobCenter.toggle(true);
      const drawer = await screen.findByRole("region", { name: "Jobs" });
      expect(body.contains(drawer)).toBe(docked);
      expect(body.classList.contains("docked")).toBe(docked);
      jobCenter.toggle(false);
      await vi.waitFor(() => expect(screen.queryByRole("region", { name: "Jobs" })).toBeNull());
      expect(body).not.toHaveClass("docked");
    } finally {
      jobCenter.toggle(false);
      restore();
    }
  });

  it("keeps three panes on a wide window, with no sidebar button", async () => {
    const { body, restore } = await openAt(1280, 800);
    try {
      expect(body.dataset.layout).toBe("full");
      expect(screen.queryByRole("button", { name: "Sidebar" })).not.toBeInTheDocument();
      await fireEvent.keyDown(window, { key: "B", ctrlKey: true, shiftKey: true });
      expect(body).not.toHaveClass("side-open");
    } finally {
      restore();
    }
  });

  it("opens the sidebar as a drawer from the toolbar or Ctrl+Shift+B; Esc closes it", async () => {
    const { body, restore } = await openAt(700, 800);
    try {
      expect(body.dataset.layout).toBe("drawer");
      await fireEvent.click(screen.getByRole("button", { name: "Sidebar" }));
      expect(body).toHaveClass("side-open");
      await fireEvent.keyDown(window, { key: "Escape" });
      expect(body).not.toHaveClass("side-open");
      await fireEvent.keyDown(window, { key: "B", ctrlKey: true, shiftKey: true });
      expect(body).toHaveClass("side-open");
      await fireEvent.click(screen.getByRole("button", { name: "Close sidebar" }));
      expect(body).not.toHaveClass("side-open");
    } finally {
      restore();
    }
  });

  it("stacks history over the working copy on a narrow, tall window", async () => {
    const { body, restore } = await openAt(500, 800);
    try {
      expect(body.dataset.layout).toBe("stack");
      expect(screen.getByRole("separator", { name: "Resize history" })).toBeInTheDocument();
      expect(screen.queryByRole("tablist", { name: "Pane" })).not.toBeInTheDocument();
    } finally {
      restore();
    }
  });

  it("glides the panes into the stacked layout while the op log fills the inspector", async () => {
    const { body, restore } = await openAt(1280, 800, { op_log: () => [] });
    const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const stacked = body.dataset.layout === "stack";
      const y = this.classList.contains("inspector") && stacked ? 400 : 0;
      return new DOMRect(0, y, stacked ? 500 : 400, 400);
    });
    const shown = vi.spyOn(HTMLElement.prototype, "getClientRects").mockImplementation(function (this: HTMLElement) {
      return [this.getBoundingClientRect()] as unknown as DOMRectList;
    });
    try {
      await fireEvent.keyDown(window, { key: "3", ctrlKey: true });
      expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();

      Object.defineProperty(window, "innerWidth", { configurable: true, value: 500 });
      await fireEvent(window, new Event("resize"));

      expect(body.dataset.layout).toBe("stack");
      expect(body).toHaveAttribute("data-morph-clip");
    } finally {
      rect.mockRestore();
      shown.mockRestore();
      restore();
    }
  });

  it("shows one pane on a narrow, short window: a clicked commit opens its details, Esc goes back", async () => {
    const { body, restore } = await openAt(500, 300);
    try {
      expect(body.dataset.layout).toBe("switch");
      const tabs = screen.getByRole("tablist", { name: "Pane" });
      expect(within(tabs).getByRole("tab", { name: "History" })).toHaveAttribute("aria-selected", "true");

      await fireEvent.click(screen.getByText("first commit"));
      expect(body.dataset.shown).toBe("inspector");
      expect(within(tabs).getByRole("tab", { name: "Details" })).toHaveAttribute("aria-selected", "true");

      await fireEvent.keyDown(window, { key: "Escape" });
      expect(body.dataset.shown).toBe("history");
      expect(within(tabs).getByRole("tab", { name: /Changes/ })).toBeInTheDocument();
    } finally {
      restore();
    }
  });
});

describe("command palette, shortcut sheet, settings, and error fixes", () => {
  it("opens Ctrl+K palette, ? shortcut sheet, and Ctrl+, settings", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "feat/palette", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      branch_op: () => mkOpened(),
      config_set_identity: () => null,
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const pal = await screen.findByRole("dialog", { name: "Command palette" });
    await fireEvent.click(within(pal).getByRole("option", { name: /Checkout branch/ }));
    await fireEvent.click(within(pal).getByRole("option", { name: "feat/palette" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feat/palette" } }),
    );

    await fireEvent.keyDown(window, { key: "?" });
    expect(await screen.findByRole("dialog", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    await fireEvent.keyDown(screen.getByRole("dialog", { name: "Keyboard shortcuts" }), { key: "Escape" });

    await fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    const settings = await screen.findByRole("dialog", { name: "Settings" });
    await fireEvent.click(within(settings).getByRole("radio", { name: "repo" }));
    await fireEvent.click(within(settings).getByRole("button", { name: "Save identity" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "config_set_identity")?.args).toEqual({ id: 1, name: "Ada", email: "ada@example.com" }),
    );
  });

  it("keeps Settings loaded between openings on the same repo", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      git_inventory: () => ({
        choice: { mode: "auto" },
        active: { path: GIT.path, version: GIT.version, source: "system" },
        activeError: null,
        system: {
          path: GIT.path,
          version: GIT.version,
          error: null,
          lfsVersion: null,
          lfsOk: false,
          credentialHelpers: [],
          credentialManager: null,
        },
        embedded: null,
        custom: null,
        minGit: "2.45.2",
        settingsPath: null,
      }),
    });
    render(Page);
    await screen.findByText("first commit");
    const reads = () => calls.filter((c) => c.cmd === "git_inventory").length;

    await fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    const settings = await screen.findByRole("dialog", { name: "Settings" });
    await vi.waitFor(() => expect(reads()).toBe(1));
    await fireEvent.keyDown(settings, { key: "Escape" });
    expect(settings.parentElement).toHaveClass("shut");

    await fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    expect(settings.parentElement).not.toHaveClass("shut");
    expect(screen.getByRole("dialog", { name: "Settings" })).toBe(settings);
    expect(reads()).toBe(1);
  });

  it("closes with Esc a panel that a shortcut swapped in for Settings", async () => {
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    const settings = await screen.findByRole("dialog", { name: "Settings" });
    await fireEvent.keyDown(settings, { key: "p", ctrlKey: true });
    const quick = await screen.findByRole("dialog", { name: "Go to repository" });
    expect(settings.parentElement).toHaveClass("shut");
    await fireEvent.keyDown(quick, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Go to repository" })).toBeNull();
  });

  it("explains push rejections and runs 1-click Pull fix", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 1 }],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: 1_700_000_000,
      }),
      push_info: () => ({
        branch: "main",
        remote: "origin",
        remoteBranch: "main",
        upstream: "origin/main",
        upstreamId: "d".repeat(40),
        ahead: 1,
        behind: 1,
        needsForce: false,
        commits: [],
        remotes: ["origin"],
        prUrl: null,
      }),
      push: () => {
        throw new Failure("! [rejected] main -> main (non-fast-forward)", "remoteAhead");
      },
      pull: () => ({
        opened: mkOpened(),
        outcome: { kind: "fastForwarded" },
        lfs: null,
      }),
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: /Push/ }));
    const dlg = await screen.findByRole("dialog", { name: "Push main" });
    await fireEvent.click(within(dlg).getByRole("button", { name: "Push" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Remote has newer commits");
    await fireEvent.click(within(alert).getByRole("button", { name: "Pull now" }));
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "pull")).toBe(true));
  });
});

describe("UpdateDialog modal isolation", () => {
  it("blocks Ctrl+K and repo shortcuts while an update offer is open", async () => {
    const prevSkipped = prefs.skippedUpdate;
    prefs.skippedUpdate = null;
    try {
      const calls = app({
        launch_path: () => "C:/work/repo",
        update_check: () => ({
          version: "0.3.0",
          current: "0.1.3",
          notes: null,
          portable: false,
          page: "https://x/v0.3.0",
          channel: "release",
          older: false,
        }),
      });
      render(Page);

      expect(await screen.findByRole("heading", { name: "gitgud 0.3.0 available" })).toBeInTheDocument();
      await screen.findByText("first commit");

      await fireEvent.keyDown(window, { key: "k", ctrlKey: true });
      expect(screen.queryByPlaceholderText("Type a command or search branches…")).toBeNull();

      await fireEvent.keyDown(window, { key: "a" });
      expect(calls.some((c) => c.cmd === "worktree_mutate")).toBe(false);

      await fireEvent.keyDown(window, { key: "Escape" });
      expect(screen.queryByRole("heading", { name: "gitgud 0.3.0 available" })).toBeNull();
    } finally {
      prefs.skippedUpdate = prevSkipped;
    }
  });
});
