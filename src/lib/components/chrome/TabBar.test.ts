import { fireEvent, render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Failure } from "$lib/failure";
import { mockCommands } from "$lib/test/ipc";
import TabBar from "./TabBar.svelte";

const mkTab = (i: number) => ({
  path: `C:/work/repo-${i}`,
  name: `repo-${i}`,
  dirtyCount: i === 0 ? 3 : 0,
  locksHeld: i === 1 ? 2 : 0,
});

beforeEach(() => {
  mockCommands({ "plugin:window|is_maximized": () => false });
});

describe("TabBar", () => {
  it("always keeps Library first, shows dirty dot and lock badge, and handles select/close/add/quick", async () => {
    const onselect = vi.fn();
    const onclose = vi.fn();
    const onadd = vi.fn();
    const onquickswitch = vi.fn();

    render(TabBar, {
      tabs: [mkTab(0), mkTab(1)],
      activePath: "C:/work/repo-0",
      onselect,
      onclose,
      onadd,
      onquickswitch,
    });

    expect(screen.getByRole("tab", { name: "Library" })).toHaveAttribute("aria-selected", "false");
    expect(screen.getByRole("tab", { name: /repo-0/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("3 uncommitted")).toBeInTheDocument();
    expect(screen.getByLabelText("2 locks held")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("tab", { name: "Library" }));
    expect(onselect).toHaveBeenCalledWith(null);

    await fireEvent.click(screen.getByRole("button", { name: "Close repo-1" }));
    expect(onclose).toHaveBeenCalledWith("C:/work/repo-1");

    await fireEvent.click(screen.getByRole("button", { name: "New tab" }));
    expect(onadd).toHaveBeenCalled();

    await fireEvent.click(screen.getByRole("button", { name: /Ctrl\+P/ }));
    expect(onquickswitch).toHaveBeenCalled();
  });

  it("folds tabs that don't fit whole into the overflow menu, and shortens the hints first", async () => {
    // jsdom has no layout: 600 px of room beside 200 px word hints (100 px as icons), 100 px tabs.
    const widths: Record<string, number> = { tabwrap: 100, lib: 80, add: 20, chip: 40, wide: 200, compact: 100, hints: 200 };
    const offset = vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (this: HTMLElement) {
      const cls = [...this.classList].find((c) => c in widths);
      return cls ? widths[cls] : 0;
    });
    const client = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("area") ? 600 : 0;
    });
    const onselect = vi.fn();
    render(TabBar, {
      tabs: Array.from({ length: 10 }, (_, i) => mkTab(i)),
      activePath: "C:/work/repo-8",
      onselect,
      onclose: vi.fn(),
      onadd: vi.fn(),
      onquickswitch: vi.fn(),
      onpalette: vi.fn(),
    });
    offset.mockRestore();
    client.mockRestore();

    // 700 px for the row: Library, chip, "+" and repo-8 (selected) leave room for four more tabs.
    expect(screen.getAllByRole("tab").map((t) => t.textContent?.trim())).toEqual(["Library", "repo-0", "repo-1", "repo-2", "repo-3", "repo-8"]);
    expect(screen.getByRole("button", { name: "Go to repository (Ctrl+P)" })).not.toHaveTextContent("Repos");
    expect(screen.getByRole("button", { name: "Command palette (Ctrl+K)" })).toHaveTextContent("Ctrl K");

    // Folded tabs stay in the row, closed to no width, out of reach of keys and screen readers.
    const foldedTab = screen.getByRole("tab", { name: "repo-9", hidden: true }).closest<HTMLElement>(".fold")!;
    expect(foldedTab).toHaveClass("out");
    expect(foldedTab.inert).toBe(true);
    expect(foldedTab).toHaveAttribute("aria-hidden", "true");

    const more = screen.getByRole("button", { name: "5 more open tabs" });
    expect(more).toHaveTextContent("+5");
    await fireEvent.click(more);
    await fireEvent.click(screen.getByRole("menuitem", { name: /repo-9/ }));
    expect(onselect).toHaveBeenCalledWith("C:/work/repo-9");

    // Reopen and verify Escape and outside click dismiss the overflow menu.
    await fireEvent.click(more);
    expect(screen.getByRole("menu", { name: "More open tabs" })).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "More open tabs" })).not.toBeInTheDocument();

    await fireEvent.click(more);
    expect(screen.getByRole("menu", { name: "More open tabs" })).toBeInTheDocument();
    await fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("menu", { name: "More open tabs" })).not.toBeInTheDocument();
  });

  it("right-click on a repo tab opens it in Explorer, a terminal or the editor, and reports a failure", async () => {
    const calls = mockCommands({
      "plugin:window|is_maximized": () => false,
      launch_in_repo: ({ target }) => {
        if (target.kind === "editor") {
          throw "VS Code isn't installed; pick another editor in Settings › Tools";
        }
        return null;
      },
    });
    const onclose = vi.fn();
    const onerror = vi.fn();
    render(TabBar, { tabs: [mkTab(0)], activePath: null, onselect: vi.fn(), onclose, onadd: vi.fn(), onquickswitch: vi.fn(), onerror });

    await fireEvent.contextMenu(screen.getByRole("tab", { name: /repo-0/ }), { clientX: 5, clientY: 5 });
    expect(screen.getAllByRole("menuitem").map((i) => i.textContent?.trim())).toEqual([
      "Open in VS Code",
      "Show in Explorer",
      "Open Windows Terminal here",
      "Close tab Ctrl+W",
    ]);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Show in Explorer" }));
    expect(calls.filter((c) => c.cmd === "launch_in_repo")).toEqual([
      { cmd: "launch_in_repo", args: { root: "C:/work/repo-0", path: null, target: { kind: "reveal" } } },
    ]);

    await fireEvent.contextMenu(screen.getByRole("tab", { name: /repo-0/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Open in VS Code" }));
    await vi.waitFor(() => expect(onerror).toHaveBeenCalledWith(new Failure("VS Code isn't installed; pick another editor in Settings › Tools")));

    await fireEvent.contextMenu(screen.getByRole("tab", { name: /repo-0/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: /Close tab/ }));
    expect(onclose).toHaveBeenCalledWith("C:/work/repo-0");
  });
});
