import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import FileHistoryBlame from "./FileHistoryBlame.svelte";

describe("FileHistoryBlame", () => {
  it("loads file history, selects commits, and switches to blame", async () => {
    const calls = mockCommands({
      file_history: () => [
        {
          id: "c".repeat(40),
          shortId: "ccccccc",
          subject: "Rename player script",
          author: "Max",
          time: 1_700_100_000,
          change: "renamed",
          path: "Assets/Player.cs",
        },
        {
          id: "b".repeat(40),
          shortId: "bbbbbbb",
          subject: "Initial player script",
          author: "Ada",
          time: 1_700_000_000,
          change: "added",
          path: "Assets/Hero.cs",
        },
      ],
      file_diff: ({ path }) => ({ path, binary: false, hunks: [] }),
      blame_file: () => [
        {
          lineNo: 1,
          commit: "b".repeat(40),
          shortCommit: "bbbbbbb",
          author: "Ada",
          time: 1_700_000_000,
          summary: "Initial player script",
          text: "line one",
        },
        {
          lineNo: 2,
          commit: "c".repeat(40),
          shortCommit: "ccccccc",
          author: "Max",
          time: 1_700_100_000,
          summary: "Rename player script",
          text: "line two",
        },
      ],
    });
    const onselectcommit = vi.fn();
    const onclose = vi.fn();

    render(FileHistoryBlame, {
      repoId: 3,
      path: "Assets/Player.cs",
      onselectcommit,
      onclose,
    });

    await screen.findByRole("button", { name: /Rename player script/ });
    expect(calls[0]).toEqual({ cmd: "file_history", args: { id: 3, path: "Assets/Player.cs", limit: 200 } });

    // The newest version's changes first; Down walks to the older one, under the name it had.
    const diffed = () => {
      const args = calls.filter((c) => c.cmd === "file_diff").at(-1)?.args as { target?: { commit?: string }; path?: string } | undefined;
      return args ? { commit: args.target?.commit, path: args.path } : undefined;
    };
    await vi.waitFor(() => expect(diffed()).toMatchObject({ commit: "c".repeat(40), path: "Assets/Player.cs" }));
    const versions = screen.getByRole("group", { name: "Versions" });
    expect(versions).toHaveFocus();
    await fireEvent.keyDown(versions, { key: "ArrowDown" });
    await vi.waitFor(() => expect(diffed()).toMatchObject({ commit: "b".repeat(40), path: "Assets/Hero.cs" }));
    await fireEvent.click(screen.getByRole("button", { name: /Rename player script/ }));
    await vi.waitFor(() => expect(diffed()).toMatchObject({ commit: "c".repeat(40) }));
    expect(onselectcommit).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Open commit" }));
    expect(onselectcommit).toHaveBeenCalledWith("c".repeat(40));

    await fireEvent.click(screen.getByRole("button", { name: "Blame" }));
    await screen.findByText("line two");
    expect(calls.some((c) => c.cmd === "blame_file")).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: /bbbbbbb/ }));
    expect(onselectcommit).toHaveBeenCalledWith("b".repeat(40));

    await fireEvent.click(screen.getByRole("button", { name: "Close file inspector" }));
    expect(onclose).toHaveBeenCalled();
  });

  it("doesn't open a commit for a line that isn't committed yet", async () => {
    mockCommands({
      blame_file: () => [
        {
          lineNo: 1,
          commit: "0".repeat(40),
          shortCommit: "0000000",
          author: "Not Committed Yet",
          time: 1_700_100_000,
          summary: "Version of Player.cs from Player.cs",
          text: "int speed;",
        },
      ],
    });
    render(FileHistoryBlame, { repoId: 3, path: "Player.cs", initialMode: "blame", onclose: vi.fn() });

    const own = await screen.findByText("Not committed yet");
    expect(own.closest("button")).toBeNull();
    expect(screen.queryByText("0000000")).toBeNull();
    expect(screen.getByText("int")).toHaveClass("tok-kw");
  });

  it("displays backend errors cleanly", async () => {
    mockCommands({
      file_history: () => {
        throw "fatal: bad path";
      },
    });

    render(FileHistoryBlame, { repoId: 1, path: "missing.txt", onclose: vi.fn() });
    expect(await screen.findByRole("alert")).toHaveTextContent("fatal: bad path");
  });
});
